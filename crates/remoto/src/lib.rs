//! La conexión con el servidor: ejecución de comandos, transferencias y
//! tareas en segundo plano.

pub mod cancelacion;
pub mod tareas;
pub mod actualizacion;
pub mod almacen;
pub mod conexion;
pub mod credenciales;
pub mod datos;
pub mod docker_hub;
mod ejecucion;
pub mod error;
pub mod hosts;
pub mod operaciones;
pub mod sftp;
pub mod transferencia;
