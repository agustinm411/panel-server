//! Correo: la configuración de Postfix y Dovecot y sus certificados TLS.

pub mod certificados;
pub mod esquema;
pub mod formatos;
pub mod valores;

#[cfg(test)]
mod tests_esquema;
