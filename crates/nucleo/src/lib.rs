//! Lógica del panel sin red ni interfaz: arma comandos, lee lo que el
//! servidor contesta, valida y redacta los textos.

pub mod archivos;
pub mod listado;
pub mod resultado;
pub mod shell;

pub use resultado::ResultadoComando;
