//! Motores de bases de datos del servidor: detección y SQL de cada uno.
//!
//! Aquí no hay red ni interfaz: se arma el comando y el SQL de cada
//! operación y se lee lo que el servidor contesta. Todo corre como root en
//! el servidor, con el cliente de línea de comandos de cada motor:
//! MySQL/MariaDB como su root (si pide contraseña, se le pregunta al
//! usuario) y PostgreSQL como el usuario del sistema `postgres`.
//!
//! El SQL viaja siempre por la entrada estándar y nunca en la línea de
//! comandos: lo que se escribe (una contraseña, el contenido de una fila)
//! no queda a la vista en la lista de procesos del servidor.
//!
//! Las consultas devuelven una fila JSON por línea (`JSON_ARRAY` en MySQL,
//! `json_build_array` en PostgreSQL): un valor puede tener tabuladores,
//! saltos de línea o decir "NULL", y en JSON todo eso llega escapado y
//! distinguible.

pub mod bases;
pub mod filas;
pub mod json;
pub mod motor;
mod mysql;
mod postgres;
pub mod privilegios;
pub mod tablas;

pub use json::Dato;
pub use motor::*;
