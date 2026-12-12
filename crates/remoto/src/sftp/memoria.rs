//! Un SFTP en memoria para las pruebas. Responde como OpenSSH: `stat` y
//! `normalizar` siguen los enlaces, `listar` los describe como enlaces, y
//! leer una carpeta o resolver un enlace en bucle da «Failure».

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};

use nucleo::rutas;

use super::{Atributos, ErrorSftp, Sftp};
use crate::cancelacion::Cancelacion;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nodo {
    Carpeta,
    Archivo(Vec<u8>),
    Enlace(String),
    /// Un dispositivo, una tubería o un zócalo: dice medir 0 y leerlo no
    /// termina nunca.
    Especial,
    /// Un archivo común que dice medir 0 y no termina nunca.
    SinFin,
}

#[derive(Default)]
pub struct EnMemoria {
    pub arbol: RefCell<BTreeMap<String, Nodo>>,
    pub sin_permiso: HashSet<String>,
    /// Las carpetas que se pidió crear, en orden.
    pub creadas: RefCell<Vec<String>>,
    /// La fecha que tienen todos los archivos; sube con cada escritura.
    pub fecha: RefCell<u64>,
    /// Cortar la transferencia después de tantos archivos.
    pub cancelar_tras: Option<(usize, Cancelacion)>,
    transferidos: RefCell<usize>,
    /// Cuántos bytes se entregaron de lo que no termina nunca.
    pub escritos: RefCell<u64>,
}

impl EnMemoria {
    pub fn con(nodos: &[(&str, Nodo)]) -> Self {
        let sftp = EnMemoria::default();
        sftp.arbol.borrow_mut().insert("/".to_owned(), Nodo::Carpeta);
        for (ruta, nodo) in nodos {
            sftp.poner(ruta, nodo.clone());
        }
        sftp
    }

    pub fn poner(&self, ruta: &str, nodo: Nodo) {
        self.arbol.borrow_mut().insert(ruta.to_owned(), nodo);
    }

    pub fn sin_permiso(mut self, rutas: &[&str]) -> Self {
        self.sin_permiso = rutas.iter().map(|r| (*r).to_owned()).collect();
        self
    }

    pub fn contenido(&self, ruta: &str) -> Option<Vec<u8>> {
        match self.arbol.borrow().get(ruta) {
            Some(Nodo::Archivo(datos)) => Some(datos.clone()),
            _ => None,
        }
    }

    fn padre(ruta: &str) -> String {
        rutas::padre(ruta)
    }

    fn lstat(&self, ruta: &str, nombre: &str) -> Atributos {
        let fecha = *self.fecha.borrow();
        let (modo, tamano) = match &self.arbol.borrow()[ruta] {
            Nodo::Carpeta => (0o040755, 0),
            Nodo::Archivo(datos) => (0o100644, datos.len() as u64),
            Nodo::Enlace(_) => (0o120777, 0),
            Nodo::Especial => (0o020666, 0),
            Nodo::SinFin => (0o100444, 0),
        };
        Atributos { modo, tamano, fecha, nombre: nombre.to_owned() }
    }

    fn contar(&self) {
        *self.transferidos.borrow_mut() += 1;
        if let Some((cuantos, cancelacion)) = &self.cancelar_tras
            && *self.transferidos.borrow() >= *cuantos
        {
            cancelacion.cancelar();
        }
    }
}

fn no_existe(ruta: &str) -> ErrorSftp {
    ErrorSftp::NoExiste(format!("{ruta}: No such file"))
}

impl Sftp for EnMemoria {
    fn stat(&self, ruta: &str) -> Result<Atributos, ErrorSftp> {
        let real = self.normalizar(ruta)?;
        if self.sin_permiso.contains(&real) {
            return Err(ErrorSftp::SinPermiso(format!("{ruta}: Permission denied")));
        }
        Ok(self.lstat(&real, ""))
    }

    fn normalizar(&self, ruta: &str) -> Result<String, ErrorSftp> {
        let mut partes: Vec<String> = ruta.split('/').filter(|p| !p.is_empty()).map(str::to_owned).collect();
        partes.reverse();
        let mut actual = "/".to_owned();
        let mut saltos = 0;
        while let Some(parte) = partes.pop() {
            match parte.as_str() {
                ".." => actual = Self::padre(&actual),
                "." => {}
                _ => {
                    actual = rutas::unir(&actual, &parte);
                    let nodo = self.arbol.borrow().get(&actual).cloned().ok_or_else(|| no_existe(ruta))?;
                    if let Nodo::Enlace(destino) = nodo {
                        saltos += 1;
                        if saltos > 40 {
                            return Err(ErrorSftp::Otro("Failure".to_owned()));
                        }
                        partes.extend(destino.split('/').filter(|p| !p.is_empty()).rev().map(str::to_owned));
                        actual = if destino.starts_with('/') { "/".to_owned() } else { Self::padre(&actual) };
                    }
                }
            }
        }
        Ok(actual)
    }

    fn listar(&self, ruta: &str) -> Result<Vec<Atributos>, ErrorSftp> {
        let real = self.normalizar(ruta)?;
        if self.sin_permiso.contains(&real) {
            return Err(ErrorSftp::SinPermiso(format!("{ruta}: Permission denied")));
        }
        let rutas_: Vec<String> = self.arbol.borrow().keys().cloned().collect();
        Ok(rutas_
            .iter()
            .filter(|otra| otra.as_str() != "/" && Self::padre(otra) == real)
            .map(|otra| self.lstat(otra, rutas::nombre(otra)))
            .collect())
    }

    fn crear_carpeta(&self, ruta: &str) -> Result<(), ErrorSftp> {
        self.creadas.borrow_mut().push(ruta.to_owned());
        if self.sin_permiso.contains(ruta) {
            return Err(ErrorSftp::SinPermiso(format!("{ruta}: Permission denied")));
        }
        if self.arbol.borrow().contains_key(ruta) {
            return Err(ErrorSftp::Otro("Failure".to_owned()));
        }
        self.poner(ruta, Nodo::Carpeta);
        Ok(())
    }

    fn quitar(&self, ruta: &str) -> Result<(), ErrorSftp> {
        self.arbol.borrow_mut().remove(ruta).map(|_| ()).ok_or_else(|| no_existe(ruta))
    }

    fn subir(
        &self,
        origen: &mut dyn Read,
        remoto: &str,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<(), ErrorSftp> {
        if cancelacion.is_some_and(Cancelacion::cancelada) {
            return Err(ErrorSftp::Cancelada);
        }
        if self.sin_permiso.contains(remoto) {
            return Err(ErrorSftp::SinPermiso(format!("{remoto}: Permission denied")));
        }
        if self.arbol.borrow().get(&Self::padre(remoto)) != Some(&Nodo::Carpeta) {
            return Err(no_existe(remoto));
        }
        let mut datos = Vec::new();
        origen.read_to_end(&mut datos).map_err(|e| ErrorSftp::Otro(e.to_string()))?;
        al_avanzar(datos.len() as u64);
        self.poner(remoto, Nodo::Archivo(datos));
        *self.fecha.borrow_mut() += 1;
        self.contar();
        Ok(())
    }

    fn bajar(
        &self,
        remoto: &str,
        destino: &mut dyn Write,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<(), ErrorSftp> {
        if cancelacion.is_some_and(Cancelacion::cancelada) {
            return Err(ErrorSftp::Cancelada);
        }
        let real = self.normalizar(remoto)?;
        if self.sin_permiso.contains(&real) {
            return Err(ErrorSftp::SinPermiso(format!("{remoto}: Permission denied")));
        }
        let nodo = self.arbol.borrow()[&real].clone();
        if matches!(nodo, Nodo::Especial | Nodo::SinFin) {
            // "Sin fin" para una prueba: mucho más de lo que nadie debería leer.
            let bloque = [0u8; 32 * 1024];
            for _ in 0..4096 {
                destino.write_all(&bloque).map_err(|e| ErrorSftp::Otro(e.to_string()))?;
                *self.escritos.borrow_mut() += bloque.len() as u64;
            }
            return Ok(());
        }
        let Nodo::Archivo(datos) = nodo else {
            return Err(ErrorSftp::Otro("Failure".to_owned()));
        };
        destino.write_all(&datos).map_err(|e| ErrorSftp::Otro(e.to_string()))?;
        al_avanzar(datos.len() as u64);
        self.contar();
        Ok(())
    }
}
