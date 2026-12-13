//! SFTP: el canal de datos para mover contenido entre las dos máquinas.
//!
//! SFTP actúa siempre con la identidad del usuario con el que se inició
//! sesión, y no puede entrar en un contenedor. Por eso hay dos: el de
//! verdad, sobre la conexión SSH, y uno hecho con comandos (`stat`,
//! `readlink`, `mkdir`, `rm` y `cat`), que sirve dentro de un contenedor y
//! para leer como root.

use std::fmt;
use std::io::{Read, Write};

use crate::cancelacion::Cancelacion;
use crate::conexion::Conexion;

mod comandos;
#[cfg(test)]
pub(crate) mod memoria;
mod real;

pub use comandos::PorComandos;

/// Hasta cuánto se espera sin recibir nada en una transferencia.
pub const TIEMPO_DATOS: u64 = 120;

const TIPO: u32 = 0o170000;
const CARPETA: u32 = 0o040000;
const ENLACE: u32 = 0o120000;
const ARCHIVO: u32 = 0o100000;

/// Lo que el panel usa de los atributos de un archivo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Atributos {
    /// Tipo y permisos, como `st_mode`.
    pub modo: u32,
    pub tamano: u64,
    /// Segundos desde 1970.
    pub fecha: u64,
    /// Solo al listar una carpeta.
    pub nombre: String,
}

impl Atributos {
    pub fn es_carpeta(&self) -> bool {
        self.modo & TIPO == CARPETA
    }

    /// Un archivo común: ni carpeta, ni enlace, ni dispositivo, tubería
    /// o zócalo.
    pub fn es_archivo(&self) -> bool {
        self.modo & TIPO == ARCHIVO
    }

    pub fn es_enlace(&self) -> bool {
        self.modo & TIPO == ENLACE
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorSftp {
    SinPermiso(String),
    NoExiste(String),
    Cancelada,
    ConexionPerdida,
    Otro(String),
}

impl fmt::Display for ErrorSftp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorSftp::SinPermiso(texto) | ErrorSftp::NoExiste(texto) | ErrorSftp::Otro(texto) => f.write_str(texto),
            ErrorSftp::Cancelada => f.write_str("La operación se canceló"),
            ErrorSftp::ConexionPerdida => f.write_str(nucleo::comando::CONEXION_PERDIDA),
        }
    }
}

impl std::error::Error for ErrorSftp {}

/// Las operaciones de SFTP que usa el panel.
pub trait Sftp {
    /// Los atributos de lo que hay en la ruta, siguiendo los enlaces.
    fn stat(&self, ruta: &str) -> Result<Atributos, ErrorSftp>;

    /// La ruta real, sin enlaces.
    fn normalizar(&self, ruta: &str) -> Result<String, ErrorSftp>;

    /// Lo que hay en una carpeta. Un enlace se describe como enlace, no
    /// como lo que hay del otro lado.
    fn listar(&self, ruta: &str) -> Result<Vec<Atributos>, ErrorSftp>;

    fn crear_carpeta(&self, ruta: &str) -> Result<(), ErrorSftp>;

    /// Quita un archivo.
    fn quitar(&self, ruta: &str) -> Result<(), ErrorSftp>;

    /// Escribe en `remoto` lo que se lea de `origen`. `al_avanzar` recibe
    /// los bytes mandados hasta el momento.
    fn subir(
        &self,
        origen: &mut dyn Read,
        remoto: &str,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<(), ErrorSftp>;

    /// Escribe en `destino` el contenido de `remoto`.
    fn bajar(
        &self,
        remoto: &str,
        destino: &mut dyn Write,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<(), ErrorSftp>;
}

impl Conexion {
    /// El SFTP que corresponde: el de verdad, o el de comandos si se está
    /// dentro de un contenedor.
    pub fn abrir_sftp(&self) -> Result<Box<dyn Sftp + '_>, ErrorSftp> {
        if self.contenedor().is_some() {
            return Ok(Box::new(PorComandos::nuevo(self, false)));
        }
        Ok(Box::new(real::Real::abrir(self)?))
    }
}
