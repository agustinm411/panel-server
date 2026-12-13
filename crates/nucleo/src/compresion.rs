//! Compresión y descompresión en el servidor: qué hay instalado, qué
//! parámetros admite cada formato, qué comando corresponde y cómo se lee el
//! avance. Nada de esto toca la red ni la interfaz.
//!
//! Las contraseñas de los archivos cifrados nunca forman parte de un
//! comando: cada herramienta la pide y la lee de su entrada.

pub mod avance;
pub mod compresores;
pub mod entorno;
pub mod formatos;
pub mod operacion;
pub mod parametros;

/// Entornos y valores de ejemplo para las pruebas de este módulo.
#[cfg(test)]
pub(crate) mod ejemplos {
    use super::entorno::{Entorno, detectar};
    use super::parametros::{Valor, Valores};

    /// Un servidor bien provisto: 8 vCPU, 16 GiB y casi todas las herramientas.
    pub fn e8() -> Entorno {
        detectar(
            "bin|tar|/usr/bin/tar|tar (GNU tar) 1.35\nbin|gzip|/usr/bin/gzip|gzip 1.12\n\
             bin|pigz|/usr/bin/pigz|pigz 2.8\nbin|bzip2|/usr/bin/bzip2|bzip2 1.0.8\n\
             bin|xz|/usr/bin/xz|xz (XZ Utils) 5.4.5\n\
             bin|zstd|/usr/bin/zstd|*** Zstandard CLI (64-bit) v1.5.5 *** multi-threaded\n\
             bin|lz4|/usr/bin/lz4|lz4 1.9\nbin|brotli|/usr/bin/brotli|brotli 1.1.0\n\
             bin|7z|/usr/bin/7z|\nbin|zip|/usr/bin/zip|zip 3.0\nbin|unzip|/usr/bin/unzip|UnZip 6.00\n\
             bin|unrar|/usr/bin/unrar|UNRAR 7.00\nbin|dd|/usr/bin/dd|dd (coreutils) 9.4\n\
             cpus|8\nmem|17179869184|17179869184\ncap|tar-gnu\ncap|dd-progreso",
        )
    }

    /// Lo mínimo: tar y gzip.
    pub fn e_min() -> Entorno {
        detectar("bin|tar|/usr/bin/tar|tar (GNU tar) 1.35\nbin|gzip|/usr/bin/gzip|gzip 1.12\ncpus|2\nmem|1073741824|1073741824")
    }

    /// `e8` sin las herramientas indicadas.
    pub fn sin(claves: &[&str]) -> Entorno {
        let mut entorno = e8();
        for clave in claves {
            entorno.herramientas.remove(*clave);
        }
        entorno
    }

    pub fn n(numero: u64) -> Valor {
        Valor::Entero(numero)
    }

    pub fn si() -> Valor {
        Valor::Si(true)
    }

    pub fn no() -> Valor {
        Valor::Si(false)
    }

    pub fn t(texto: &str) -> Valor {
        Valor::Texto(texto.to_owned())
    }

    pub fn v(pares: &[(&'static str, Valor)]) -> Valores {
        Valores(pares.iter().cloned().collect())
    }
}
