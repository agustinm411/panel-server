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
