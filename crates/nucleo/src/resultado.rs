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
        Self { stdout: stdout.to_string(), stderr: stderr.to_string(), estado }
    }

    /// El comando terminó sin error.
    pub fn ok(&self) -> bool {
        self.estado == 0
    }
}
