//! Los fallos de la conexión, con su texto para el usuario.

use std::fmt;

use nucleo::comando::CONEXION_PERDIDA;
use nucleo::conexion::{FalloConexion, mensaje_fallo};

use crate::tareas::ErrorTarea;

/// Por qué falló un comando remoto (no el comando en sí: eso lo dice su
/// código de salida).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorRemoto {
    /// No hay ninguna conexión abierta.
    SinSesion,
    /// La conexión se cortó.
    ConexionPerdida,
    /// El usuario canceló la operación.
    Cancelada,
    /// El contenedor en el que se trabajaba ya no está.
    ContenedorPerdido(String),
    /// Hace falta elevar privilegios antes.
    NecesitaRoot,
    Otro(String),
}

impl fmt::Display for ErrorRemoto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ErrorRemoto::SinSesion => "No hay una sesión SSH activa",
            ErrorRemoto::ConexionPerdida => CONEXION_PERDIDA,
            ErrorRemoto::Cancelada => "La operación se canceló",
            ErrorRemoto::NecesitaRoot => "Se necesitan privilegios de root",
            ErrorRemoto::ContenedorPerdido(mensaje) | ErrorRemoto::Otro(mensaje) => mensaje,
        })
    }
}

impl std::error::Error for ErrorRemoto {}

impl From<ErrorRemoto> for ErrorTarea {
    fn from(error: ErrorRemoto) -> Self {
        let texto = error.to_string();
        match error {
            ErrorRemoto::Cancelada => ErrorTarea::Cancelada(texto),
            ErrorRemoto::ConexionPerdida => ErrorTarea::ConexionPerdida(texto),
            _ => ErrorTarea::Otro(texto),
        }
    }
}

/// Por qué no se pudo abrir la conexión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorConexion {
    /// Fallo de red o de autenticación.
    Fallo(FalloConexion),
    /// La llave privada no se pudo leer; el texto es uno de `LLAVE_*`.
    Llave(&'static str),
    /// El servidor presenta una llave distinta de la recordada. Nada se
    /// cambia hasta que el usuario acepte la nueva.
    LlaveDeServidorCambiada { anterior: String, nueva: String },
    /// Algo del propio programa (no se pudo arrancar el motor de red…).
    Interno(String),
}

impl ErrorConexion {
    /// El texto que se le muestra al usuario.
    pub fn mensaje(&self, servidor: &str, puerto: u16, con_llave: bool) -> String {
        match self {
            ErrorConexion::Fallo(fallo) => mensaje_fallo(fallo, servidor, puerto, con_llave),
            ErrorConexion::Llave(texto) => (*texto).to_owned(),
            ErrorConexion::LlaveDeServidorCambiada { anterior, nueva } => format!(
                "La llave del servidor {servidor}:{puerto} no es la que se recordaba de la \
                 última conexión.\nRecordada: {anterior}\nPresentada ahora: {nueva}"
            ),
            ErrorConexion::Interno(texto) => texto.clone(),
        }
    }
}
