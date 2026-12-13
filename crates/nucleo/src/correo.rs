//! Correo: la configuración de Postfix y Dovecot y sus certificados TLS.

pub mod certificados;
pub mod esquema;
pub mod estado;
pub mod formatos;
pub mod lectura;
pub mod plan;
pub mod validacion;
pub mod valores;

#[cfg(test)]
pub(crate) mod ejemplo;
#[cfg(test)]
mod tests_esquema;
#[cfg(test)]
mod tests_lectura;
#[cfg(test)]
mod tests_plan;
#[cfg(test)]
mod tests_validacion;

/// Una salida de la detección de ejemplo (Debian, Postfix 3.8, Dovecot
/// 2.3): para las pruebas y para la autoprueba de la interfaz.
pub const EJEMPLO: &str = include_str!("correo/ejemplo.txt");
