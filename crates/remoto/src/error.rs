//! Los fallos de la conexión, con su texto para el usuario.

use nucleo::conexion::{FalloConexion, mensaje_fallo};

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
