//! Lo que devuelve un comando ejecutado en el servidor.

/// Salida, errores y código de salida de un comando remoto.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResultadoComando {
    pub stdout: String,
    pub stderr: String,
    pub estado: i32,
}

impl ResultadoComando {
    pub fn nuevo(stdout: &str, stderr: &str, estado: i32) -> Self {
        Self {
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            estado,
        }
    }

    /// El comando terminó sin error.
    pub fn ok(&self) -> bool {
        self.estado == 0
    }

    /// Texto para mostrar: la salida, o el error si no hubo salida.
    pub fn mensaje(&self) -> String {
        let texto = if self.stdout.is_empty() {
            &self.stderr
        } else {
            &self.stdout
        };
        texto.trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_mensaje_es_la_salida_o_si_no_el_error() {
        assert_eq!(
            ResultadoComando::nuevo(" hola\n", "err", 0).mensaje(),
            "hola"
        );
        assert_eq!(ResultadoComando::nuevo("", " err ", 1).mensaje(), "err");
    }
}
