//! El formulario del asistente de Compose: un control por cada campo del
//! esquema (`nucleo::compose::esquema`). Lo rellenado se lee como un
//! `Crudo`, que es también el borrador que se puede retomar; qué vale y
//! cómo queda el archivo lo decide `nucleo::compose`.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use nucleo::compose::esquema::{self, Campo, Fuente, Tipo};
use nucleo::compose::formulario::{self as logica, Crudo, ErrorCampo, SIN_ESPECIFICAR};
use nucleo::compose::yaml;
use nucleo::contenedores::{Sugerencias, partir_imagen};
use remoto::operaciones::contenedores::Asistente;
use wxdragon::prelude::*;

use crate::anuncio::Anunciador;

mod coleccion;
mod controles;
#[cfg(test)]
mod tests;

// ---- Lo que no depende de la ventana ----

/// Junta las listas sin repetir, en el orden en que aparecen.
pub fn sin_repetir(listas: &[&[String]]) -> Vec<String> {
    let mut todas: Vec<String> = Vec::new();
    for texto in listas.iter().flat_map(|lista| lista.iter()) {
        if !todas.contains(texto) {
            todas.push(texto.clone());
        }
    }
    todas
}

fn nombres_en(raiz: &Crudo, clave: &str) -> Vec<String> {
    let nombres = raiz.obtener(clave).elementos().iter().map(|elemento| elemento.obtener("_nombre").texto().to_string());
    nombres.filter(|nombre| !nombre.is_empty()).collect()
}

/// Las opciones que salen del proyecto que se está armando (`raiz`) o del
/// servidor. El servicio que se edita no puede depender de sí mismo.
pub fn opciones_fuente(fuente: Fuente, raiz: &Crudo, servidor: &Sugerencias, servicio_actual: Option<&str>) -> Vec<String> {
    let servicios = || {
        let mut servicios = nombres_en(raiz, "services");
        servicios.retain(|servicio| Some(servicio.as_str()) != servicio_actual);
        servicios
    };
    match fuente {
        Fuente::Servicios => servicios(),
        Fuente::Redes => sin_repetir(&[&nombres_en(raiz, "networks"), &["default".to_string()]]),
        Fuente::Volumenes => nombres_en(raiz, "volumes"),
        Fuente::Secretos => nombres_en(raiz, "secrets"),
        Fuente::Configs => nombres_en(raiz, "configs"),
        Fuente::ModosRed => ["bridge", "host", "none"]
            .iter()
            .map(|modo| modo.to_string())
            .chain(servicios().iter().map(|servicio| format!("service:{servicio}")))
            .collect(),
        Fuente::RedesServidor => servidor.redes.clone(),
        Fuente::VolumenesServidor => servidor.volumenes.clone(),
    }
}

/// «web-copia», o «web-copia2», «web-copia3»… si ese ya está.
pub fn nombre_copia(nombre: &str, existentes: &[String]) -> String {
    let base = format!("{}-copia", nombre.trim());
    let mut copia = base.clone();
    let mut numero = 2;
    while existentes.contains(&copia) {
        copia = format!("{base}{numero}");
        numero += 1;
    }
    copia
}

/// La copia de un elemento: igual, con otro nombre si lo lleva.
pub fn duplicado(crudo: &Crudo, existentes: &[String]) -> Crudo {
    let mut copia = crudo.clone();
    if let Crudo::Texto(nombre) = crudo.obtener("_nombre") {
        copia.poner("_nombre", Crudo::Texto(nombre_copia(nombre, existentes)));
    }
    copia
}

fn convertido(coleccion: &Campo, crudo: &Crudo) -> nucleo::compose::Valor {
    logica::convertir_formulario(&logica::describir(coleccion).campos, crudo)
}

/// Las celdas de un elemento en la lista de su colección.
pub fn fila(coleccion: &Campo, crudo: &Crudo) -> Vec<String> {
    logica::celdas(coleccion, &convertido(coleccion, crudo))
}

/// Los nombres de los elementos que lo llevan.
pub fn nombres(coleccion: &Campo, elementos: &[Crudo]) -> Vec<String> {
    elementos.iter().filter_map(|crudo| logica::nombre_elemento(coleccion, &convertido(coleccion, crudo))).collect()
}

/// (valor, texto) de cada renglón de una lista cerrada. Lo que no es
/// obligatorio se puede dejar sin especificar, y lo ya elegido sigue
/// aunque no esté entre las opciones.
pub fn opciones_lista(opciones: &[String], actual: &str, requerido: bool) -> Vec<(String, String)> {
    let mut lista: Vec<(String, String)> = Vec::new();
    if !requerido {
        lista.push((String::new(), SIN_ESPECIFICAR.to_string()));
    }
    lista.extend(opciones.iter().map(|opcion| (opcion.clone(), opcion.clone())));
    if !actual.is_empty() && !opciones.iter().any(|opcion| opcion == actual) {
        lista.push((actual.to_string(), actual.to_string()));
    }
    lista
}

/// La imagen, sin la versión que pueda traer escrita.
pub fn imagen_para_versiones(texto: &str) -> Option<String> {
    Some(partir_imagen(texto.trim()).0).filter(|nombre| !nombre.is_empty())
}

/// La versión que se propone si no se escribió ninguna.
pub fn version_propuesta(versiones: &[String]) -> Option<&str> {
    versiones.iter().find(|version| *version == "latest").or(versiones.first()).map(String::as_str)
}

/// Por qué no se puede guardar el proyecto.
#[derive(Debug, Clone, PartialEq)]
pub enum Rechazo {
    /// Un campo no vale: se sabe cuál.
    Campo(ErrorCampo),
    /// Lo que un campo solo no puede ver.
    Proyecto(Vec<String>),
}

fn campos_raiz() -> &'static [Campo] {
    std::slice::from_ref(esquema::proyecto())
}

fn modelo(crudo: &Crudo) -> nucleo::compose::Valor {
    logica::convertir_formulario(campos_raiz(), crudo)
}

/// El archivo tal como va quedando, valga o no todavía.
pub fn vista_previa(crudo: &Crudo) -> String {
    yaml::a_yaml(&modelo(crudo))
}

/// El archivo del proyecto, si todo vale.
pub fn comprobar(crudo: &Crudo) -> Result<String, Rechazo> {
    if let Some(error) = logica::validar_formulario(campos_raiz(), crudo) {
        return Err(Rechazo::Campo(error));
    }
    let modelo = modelo(crudo);
    let errores = yaml::validar(&modelo);
    if !errores.is_empty() {
        return Err(Rechazo::Proyecto(errores));
    }
    Ok(yaml::a_yaml(&modelo))
}

/// El título y el texto con que se explica un rechazo.
pub fn texto_rechazo(rechazo: &Rechazo) -> (&'static str, String) {
    match rechazo {
        Rechazo::Campo(error) => ("Revise los datos", error.mensaje.clone()),
        Rechazo::Proyecto(errores) => {
            let lista: Vec<String> = errores.iter().map(|error| format!("• {error}")).collect();
            ("Revise el proyecto", format!("Hay que corregir lo siguiente antes de guardar:\n\n{}", lista.join("\n")))
        }
    }
}

pub fn nombre_proyecto(crudo: &Crudo) -> String {
    crudo.obtener("name").texto().to_string()
}

// ---- El formulario ----

/// Lo que comparten todos los controles de un asistente abierto.
pub struct Entorno {
    pub anunciador: Anunciador,
    pub asistente: Asistente,
    /// El formulario del proyecto: de él salen los nombres de servicios,
    /// redes, volúmenes… que se ofrecen en los demás.
    raiz: RefCell<Weak<Formulario>>,
    servicio_actual: RefCell<Option<String>>,
}

impl Entorno {
    pub fn nuevo(anunciador: Anunciador, asistente: Asistente) -> Rc<Self> {
        Rc::new(Self { anunciador, asistente, raiz: RefCell::new(Weak::new()), servicio_actual: RefCell::new(None) })
    }

    pub fn poner_raiz(&self, raiz: &Rc<Formulario>) {
        self.raiz.replace(Rc::downgrade(raiz));
    }

    /// Las opciones de un campo: las fijas y las de su fuente, ahora.
    pub fn opciones(&self, fijas: &[&'static str], fuente: Option<Fuente>) -> Vec<String> {
        let fijas: Vec<String> = fijas.iter().map(|opcion| opcion.to_string()).collect();
        let Some(fuente) = fuente else {
            return fijas;
        };
        let raiz = self.raiz.borrow().upgrade().map(|raiz| raiz.leer()).unwrap_or_default();
        let actual = self.servicio_actual.borrow();
        sin_repetir(&[&fijas, &opciones_fuente(fuente, &raiz, &self.asistente.servidor, actual.as_deref())])
    }

    /// Mientras se edita un servicio, ese no se ofrece a sí mismo.
    /// Devuelve el anterior, para reponerlo al terminar.
    pub fn editar_servicio(&self, nombre: Option<String>) -> Option<String> {
        self.servicio_actual.replace(nombre)
    }
}

/// Un control del formulario.
pub trait Control {
    fn leer(&self) -> Crudo;
    fn poner(&self, crudo: &Crudo);
    /// Lleva el foco al control: `ruta` son las claves que faltan por
    /// recorrer dentro de él y `parte`, cuál de sus cuadros.
    fn enfocar(&self, ruta: &[&str], parte: Option<&str>);
    /// Las pestañas del control, si las tiene.
    fn cuaderno(&self) -> Option<Notebook> {
        None
    }
}

pub struct Formulario {
    campos: Vec<Campo>,
    controles: Vec<Box<dyn Control>>,
}

impl Formulario {
    /// Crea los controles de `campos` dentro de `padre`, uno debajo de
    /// otro en `caja`.
    pub fn crear(padre: &impl WxWidget, caja: &BoxSizer, campos: &[Campo], entorno: &Rc<Entorno>) -> Rc<Self> {
        let controles = campos.iter().map(|campo| controles::crear(padre, caja, campo, entorno)).collect();
        Rc::new(Self { campos: campos.to_vec(), controles })
    }

    pub fn leer(&self) -> Crudo {
        let mut crudo = Crudo::Mapa(Default::default());
        for (campo, control) in self.campos.iter().zip(&self.controles) {
            let valor = control.leer();
            match valor {
                // Las pestañas no añaden nivel: sus campos son de este.
                Crudo::Mapa(pares) if campo.clave.is_empty() => {
                    for (clave, valor) in pares {
                        crudo.poner(&clave, valor);
                    }
                }
                valor => crudo.poner(campo.clave, valor),
            }
        }
        crudo
    }

    pub fn poner(&self, crudo: &Crudo) {
        for (campo, control) in self.campos.iter().zip(&self.controles) {
            control.poner(if campo.clave.is_empty() { crudo } else { crudo.obtener(campo.clave) });
        }
    }

    /// Lleva el foco al campo de esa ruta (ver `ErrorCampo::ruta`); sin
    /// ruta, al primero.
    pub fn enfocar(&self, ruta: &[&str], parte: Option<&str>) {
        let Some((primera, resto)) = ruta.split_first() else {
            if let Some(control) = self.controles.first() {
                control.enfocar(&[], None);
            }
            return;
        };
        if let Some(lugar) = self.campos.iter().position(|campo| campo.clave == *primera) {
            self.controles[lugar].enfocar(resto, parte);
        }
    }

    /// Las pestañas del formulario, si las trae.
    pub fn cuaderno(&self) -> Option<Notebook> {
        self.controles.iter().find_map(|control| control.cuaderno())
    }

    /// Si entre sus campos está el de esa clave.
    pub fn tiene(&self, clave: &str) -> bool {
        self.campos.iter().any(|campo| campo.clave == clave)
    }
}

/// Si un formulario con estos campos trae sus propias pestañas.
pub fn con_pestanas(campos: &[Campo]) -> bool {
    campos.iter().any(|campo| matches!(campo.tipo, Tipo::Pestanas(_)))
}
