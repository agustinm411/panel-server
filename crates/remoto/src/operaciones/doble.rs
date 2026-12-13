//! Un servidor de mentira para probar las operaciones sin conexión.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::{Read, Write};

use nucleo::ResultadoComando;
use nucleo::comando::Contenedor;

use super::Remoto;
use crate::cancelacion::Cancelacion;
use crate::error::ErrorRemoto;

/// Lo que se le pidió al servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pedido {
    pub comando: String,
    pub como_root: bool,
    pub entrada: Option<String>,
    pub tiempo: u64,
    /// Los datos que recibió un comando binario por su entrada.
    pub recibido: Option<Vec<u8>>,
    /// Se pidió para el servidor, fuera del contenedor.
    pub en_servidor: bool,
}

pub struct Doble {
    /// Respuestas por comienzo de comando; la última de cada lista se repite.
    reglas: RefCell<Vec<(String, VecDeque<ResultadoComando>)>>,
    /// Lo que devuelven por su salida los comandos binarios.
    datos: RefCell<Vec<(String, Vec<u8>)>>,
    /// Comandos que no llegan a responder, con su error.
    caidas: RefCell<Vec<(String, String)>>,
    pub pedidos: RefCell<Vec<Pedido>>,
    pub root: Cell<bool>,
    pub contenedor: Option<String>,
    /// El contenedor con sus datos, para lo que los necesita.
    pub dentro: Option<Contenedor>,
}

impl Doble {
    pub fn nuevo() -> Self {
        Doble { reglas: RefCell::new(Vec::new()), datos: RefCell::new(Vec::new()), caidas: RefCell::new(Vec::new()), pedidos: RefCell::new(Vec::new()), root: Cell::new(true), contenedor: None, dentro: None }
    }

    /// A los comandos que empiezan con `comienzo` se les responde, en orden,
    /// con `respuestas`.
    pub fn con(self, comienzo: &str, respuestas: &[ResultadoComando]) -> Self {
        self.reglas.borrow_mut().push((comienzo.to_owned(), respuestas.iter().cloned().collect()));
        self
    }

    /// Los comandos binarios que empiezan con `comienzo` devuelven `datos`.
    pub fn con_datos(self, comienzo: &str, datos: &[u8]) -> Self {
        self.datos.borrow_mut().push((comienzo.to_owned(), datos.to_vec()));
        self
    }

    /// Los comandos que empiezan con `comienzo` fallan sin responder.
    pub fn con_error(self, comienzo: &str, error: &str) -> Self {
        self.caidas.borrow_mut().push((comienzo.to_owned(), error.to_owned()));
        self
    }

    pub fn sin_root(self) -> Self {
        self.root.set(false);
        self
    }

    pub fn en_contenedor(mut self, nombre: &str) -> Self {
        self.contenedor = Some(nombre.to_owned());
        self
    }

    /// Dentro de un contenedor, con todo lo que se sabe de él.
    pub fn en_contenedor_de(mut self, contenedor: Contenedor) -> Self {
        self.contenedor = Some(contenedor.nombre.clone());
        self.dentro = Some(contenedor);
        self
    }

    fn responder(&self, pedido: Pedido) -> ResultadoComando {
        let mut reglas = self.reglas.borrow_mut();
        let respuesta = reglas.iter_mut().find(|(comienzo, _)| pedido.comando.starts_with(comienzo.as_str())).map(
            |(_, cola)| if cola.len() > 1 { cola.pop_front().unwrap() } else { cola.front().cloned().unwrap_or_default() },
        );
        self.pedidos.borrow_mut().push(pedido);
        respuesta.unwrap_or_default()
    }

    /// Los comandos pedidos como root, en orden.
    pub fn como_root(&self) -> Vec<String> {
        self.pedidos.borrow().iter().filter(|p| p.como_root).map(|p| p.comando.clone()).collect()
    }

    pub fn pedido(&self, comienzo: &str) -> Pedido {
        self.pedidos.borrow().iter().find(|p| p.comando.starts_with(comienzo)).cloned().expect("no se pidió")
    }
}

impl Remoto for Doble {
    fn correr(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&str>,
        tiempo: u64,
    ) -> Result<ResultadoComando, ErrorRemoto> {
        if como_root && !self.root.get() {
            return Err(ErrorRemoto::NecesitaRoot);
        }
        if let Some((_, error)) = self.caidas.borrow().iter().find(|(comienzo, _)| comando.starts_with(comienzo.as_str())) {
            return Err(ErrorRemoto::Otro(error.clone()));
        }
        Ok(self.responder(Pedido { comando: comando.to_owned(), como_root, entrada: entrada.map(str::to_owned), tiempo, recibido: None, en_servidor: false }))
    }

    fn correr_binario(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&mut dyn Read>,
        salida: Option<&mut dyn Write>,
        _cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        if como_root && !self.root.get() {
            return Err(ErrorRemoto::NecesitaRoot);
        }
        let mut recibido = None;
        if let Some(entrada) = entrada {
            let mut datos = Vec::new();
            entrada.read_to_end(&mut datos).map_err(|e| ErrorRemoto::Otro(e.to_string()))?;
            al_avanzar(datos.len() as u64);
            recibido = Some(datos);
        }
        let respuesta =
            self.responder(Pedido { comando: comando.to_owned(), como_root, entrada: None, tiempo: 0, recibido, en_servidor: false });
        if let Some(salida) = salida
            && respuesta.ok()
        {
            let datos = self.datos.borrow();
            if let Some((_, datos)) = datos.iter().find(|(comienzo, _)| comando.starts_with(comienzo.as_str())) {
                salida.write_all(datos).map_err(|e| ErrorRemoto::Otro(e.to_string()))?;
                al_avanzar(datos.len() as u64);
            }
        }
        Ok(respuesta)
    }

    fn correr_en_vivo(
        &self,
        comando: &str,
        como_root: bool,
        tiempo: u64,
        al_llegar: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        let resultado = self.correr(comando, como_root, None, tiempo)?;
        resultado.stdout.lines().for_each(al_llegar);
        Ok(resultado)
    }

    fn correr_seguido(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&str>,
        tiempo: u64,
        cancelacion: Option<&Cancelacion>,
        al_llegar: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        if cancelacion.is_some_and(Cancelacion::cancelada) {
            return Err(ErrorRemoto::Cancelada);
        }
        // En vivo la salida y los errores llegan mezclados, y el resultado
        // trae las últimas líneas de las dos cosas.
        let resultado = self.correr(comando, como_root, entrada, tiempo)?;
        let todo = format!("{}{}", resultado.stdout, resultado.stderr);
        todo.lines().for_each(al_llegar);
        Ok(ResultadoComando { stdout: todo, stderr: String::new(), estado: resultado.estado })
    }

    fn exigir_root(&self) -> Result<(), ErrorRemoto> {
        if self.root.get() { Ok(()) } else { Err(ErrorRemoto::NecesitaRoot) }
    }

    fn es_root(&self) -> bool {
        self.root.get()
    }

    fn nombre_contenedor(&self) -> Option<String> {
        self.contenedor.clone()
    }

    fn correr_en_servidor(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&str>,
        tiempo: u64,
    ) -> Result<ResultadoComando, ErrorRemoto> {
        let resultado = self.correr(comando, como_root, entrada, tiempo)?;
        if let Some(pedido) = self.pedidos.borrow_mut().last_mut() {
            pedido.en_servidor = true;
        }
        Ok(resultado)
    }

    fn contenedor(&self) -> Option<Contenedor> {
        self.dentro.clone()
    }
}

pub fn bien(stdout: &str) -> ResultadoComando {
    ResultadoComando::nuevo(stdout, "", 0)
}

pub fn mal(stderr: &str, estado: i32) -> ResultadoComando {
    ResultadoComando::nuevo("", stderr, estado)
}

// --- Discos de ejemplo: los de las pruebas de `nucleo` ---------------------------

pub const LSBLK: &str = concat!(
    r#"NAME="sda" KNAME="sda" PKNAME="" TYPE="disk" SIZE="21474836480" FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="0""#,
    "\n",
    r#"NAME="sda1" KNAME="sda1" PKNAME="sda" TYPE="part" SIZE="10630446592" FSTYPE="ext4" MOUNTPOINT="/" "#,
    r#"LABEL="cloudimg-rootfs" UUID="1111-aaaa" RO="0""#,
    "\n",
    r#"NAME="sdb" KNAME="sdb" PKNAME="" TYPE="disk" SIZE="53687091200" FSTYPE="ext4" MOUNTPOINT="" LABEL="datos" "#,
    r#"UUID="3333-cccc" RO="0""#,
    "\n",
    r#"NAME="sdc" KNAME="sdc" PKNAME="" TYPE="disk" SIZE="10737418240" FSTYPE="xfs" MOUNTPOINT="/srv/web" LABEL="" "#,
    r#"UUID="4444-dddd" RO="0""#,
    "\n",
);

pub const FSTAB: &str = "# /etc/fstab\n\
LABEL=cloudimg-rootfs / ext4 discard,errors=remount-ro 0 1\n\
UUID=4444-dddd /srv/web xfs defaults,nofail 0 0\n";

pub fn discos_con(lsblk: &str, fstab: &str) -> ResultadoComando {
    bien(&format!(
        "==LSBLK==\n{lsblk}==PARTICIONES==\nsda1 1 227328 20762591\n==DF==\n==FSTAB==\n{fstab}==HERRAMIENTAS==\n\
         growpart\nresize2fs\ne2fsck\nxfs_growfs\nfuser\nfindmnt\nwipefs\nmkfs.ext4\nmkfs.xfs\n"
    ))
}

pub fn discos() -> ResultadoComando {
    discos_con(LSBLK, FSTAB)
}
