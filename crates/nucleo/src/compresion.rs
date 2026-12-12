//! Compresión y descompresión en el servidor: qué hay instalado, qué
//! parámetros admite cada formato, qué comando corresponde y cómo se lee el
//! avance. Nada de esto toca la red ni la interfaz.
//!
//! Las contraseñas de los archivos cifrados nunca forman parte de un
//! comando: cada herramienta la pide y la lee de su entrada.

pub mod entorno;
pub mod parametros;
