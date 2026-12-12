//! Lógica del panel sin red ni interfaz: arma comandos, lee lo que el
//! servidor contesta, valida y redacta los textos.

pub mod archivos;
pub mod comando;
pub mod conexion;
pub mod discos;
pub mod listado;
pub mod marcadores;
pub mod resultado;
pub mod servidor;
pub mod shell;

pub use resultado::ResultadoComando;
