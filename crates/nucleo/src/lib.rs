//! Lógica del panel sin red ni interfaz: arma comandos, lee lo que el
//! servidor contesta, valida y redacta los textos.

pub mod actualizaciones;
pub mod archivos;
pub mod bd;
pub mod comando;
pub mod compose;
pub mod compresion;
pub mod conexion;
pub mod contenedores;
pub mod correo;
pub mod discos;
pub mod edicion;
pub mod formularios_cuentas;
pub mod listado;
pub mod marcadores;
pub mod paquetes;
pub mod permisos;
pub mod programas;
pub mod resultado;
pub mod rutas;
pub mod secreto;
pub mod servidor;
pub mod shell;
pub mod usuarios;

pub use resultado::ResultadoComando;
