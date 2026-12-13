//! Las operaciones del programa sobre el servidor: qué se le pide y en qué
//! orden. Los comandos y la lectura de sus salidas son de `nucleo`.

use std::fmt;
use std::io::{Read, Write};

use nucleo::ResultadoComando;
use nucleo::comando::Contenedor;

use crate::cancelacion::Cancelacion;
use crate::conexion::{Conexion, Opciones};
use crate::error::ErrorRemoto;

pub mod archivos;
pub mod bd;
pub mod compresion;
pub mod contenedores;
pub mod correo;
pub mod discos;
#[cfg(test)]
pub(crate) mod doble;
pub mod editor;
pub mod programas;
pub mod servidor;
pub mod usuarios;

/// Lo mínimo de una conexión que usan las operaciones.
pub trait Remoto {
    /// Corre un comando donde se esté trabajando. `tiempo`, en segundos.
    fn correr(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&str>,
        tiempo: u64,
    ) -> Result<ResultadoComando, ErrorRemoto>;

    /// Como `correr`, entregando la salida línea a línea mientras llega.
    fn correr_en_vivo(
        &self,
        comando: &str,
        como_root: bool,
        tiempo: u64,
        al_llegar: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorRemoto>;

    /// Como `correr_en_vivo`, para algo que puede tardar horas: el comando
    /// recibe `entrada` y se puede cancelar. `tiempo` es cuánto puede estar
    /// sin dar nada, no la duración total.
    fn correr_seguido(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&str>,
        tiempo: u64,
        cancelacion: Option<&Cancelacion>,
        al_llegar: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorRemoto>;

    /// Como `correr`, pasando datos sin convertirlos a texto: `entrada` va
    /// al comando y lo que devuelva se escribe en `salida`. `al_avanzar`
    /// recibe los bytes pasados hasta el momento.
    fn correr_binario(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&mut dyn Read>,
        salida: Option<&mut dyn Write>,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<ResultadoComando, ErrorRemoto>;

    fn exigir_root(&self) -> Result<(), ErrorRemoto>;

    /// La sesión ya tiene privilegios de root.
    fn es_root(&self) -> bool;

    /// El contenedor dentro del cual se está trabajando, si hay.
    fn nombre_contenedor(&self) -> Option<String>;

    /// Corre en el servidor aunque se haya entrado a un contenedor: hay
    /// cosas que solo existen fuera (quién ocupa un puerto, los otros
    /// contenedores, cron). Fuera de un contenedor es `correr`.
    fn correr_en_servidor(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&str>,
        tiempo: u64,
    ) -> Result<ResultadoComando, ErrorRemoto> {
        self.correr(comando, como_root, entrada, tiempo)
    }

    /// El contenedor dentro del cual se está trabajando, con cómo se llega
    /// a él desde el servidor.
    fn contenedor(&self) -> Option<Contenedor> {
        None
    }
}

/// Segundos que se espera a que se detengan los procesos de una operación.
const TIEMPO_DETENER: u64 = 30;

/// Una marca que no se repite, para los procesos de una operación.
fn marca_nueva() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static CUENTA: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("{:x}x{:x}x{:x}", std::process::id(), nanos, CUENTA.fetch_add(1, Ordering::Relaxed))
}

impl Remoto for Conexion {
    fn correr(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&str>,
        tiempo: u64,
    ) -> Result<ResultadoComando, ErrorRemoto> {
        Conexion::correr(self, comando, Opciones { como_root, entrada, tiempo: Some(tiempo) })
    }

    fn correr_en_vivo(
        &self,
        comando: &str,
        como_root: bool,
        tiempo: u64,
        al_llegar: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        Conexion::correr_en_vivo(self, comando, Opciones { como_root, entrada: None, tiempo: Some(tiempo) }, None, al_llegar)
    }

    fn correr_seguido(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&str>,
        tiempo: u64,
        cancelacion: Option<&Cancelacion>,
        al_llegar: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        // Cortar el canal no detiene lo que el comando dejó corriendo en
        // el servidor: sus procesos van marcados y, si la operación no
        // termina sola, se los detiene.
        let marca = marca_nueva();
        let marcado = nucleo::shell::marcar(comando, &marca);
        let opciones = Opciones { como_root, entrada, tiempo: Some(tiempo) };
        let resultado = Conexion::correr_en_vivo(self, &marcado, opciones, cancelacion, al_llegar);
        if matches!(resultado, Err(ErrorRemoto::Cancelada | ErrorRemoto::Otro(_))) {
            let opciones = Opciones { como_root, entrada: None, tiempo: Some(TIEMPO_DETENER) };
            let _ = Conexion::correr(self, &nucleo::shell::detener(&marca), opciones);
        }
        resultado
    }

    fn correr_binario(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&mut dyn Read>,
        salida: Option<&mut dyn Write>,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        // Sin datos durante ese tiempo, la transferencia se da por colgada.
        let opciones = Opciones { como_root, entrada: None, tiempo: Some(crate::sftp::TIEMPO_DATOS) };
        Conexion::correr_binario(self, comando, opciones, entrada, salida, cancelacion, al_avanzar)
    }

    fn exigir_root(&self) -> Result<(), ErrorRemoto> {
        Conexion::exigir_root(self)
    }

    fn es_root(&self) -> bool {
        Conexion::es_root(self)
    }

    fn nombre_contenedor(&self) -> Option<String> {
        Conexion::contenedor(self).map(|contenedor| contenedor.nombre)
    }

    fn correr_en_servidor(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&str>,
        tiempo: u64,
    ) -> Result<ResultadoComando, ErrorRemoto> {
        Conexion::correr_en_servidor(self, comando, Opciones { como_root, entrada, tiempo: Some(tiempo) })
    }

    fn contenedor(&self) -> Option<Contenedor> {
        Conexion::contenedor(self)
    }
}

/// Por qué no se hizo una operación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorOperacion {
    /// Falló la conexión, o falta elevar.
    Remoto(ErrorRemoto),
    /// Lo que se pidió no se puede: el texto dice por qué.
    Validacion(String),
    /// No se hace dentro de un contenedor.
    EnContenedor(String),
    /// El servidor no pudo; `salida` es lo que se ejecutó y lo que respondió.
    Fallo { mensaje: String, salida: String },
    /// Ya hay otra operación del mismo grupo en curso.
    Ocupado(String),
    /// Sin root no se puede. La interfaz muestra el mensaje y la pregunta,
    /// y si se acepta lo repite como root.
    FaltaPermiso { mensaje: String, pregunta: String },
    /// El archivo cambió en el servidor desde que se abrió: el texto es la
    /// pregunta antes de pisarlo.
    Conflicto(String),
    /// Aquello sobre lo que se iba a operar ya no está en el servidor.
    NoExiste(String),
}

impl ErrorOperacion {
    pub(crate) fn fallo(mensaje: impl Into<String>) -> Self {
        ErrorOperacion::Fallo { mensaje: mensaje.into(), salida: String::new() }
    }
}

impl fmt::Display for ErrorOperacion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorOperacion::Remoto(error) => error.fmt(f),
            ErrorOperacion::Validacion(mensaje)
            | ErrorOperacion::EnContenedor(mensaje)
            | ErrorOperacion::Ocupado(mensaje)
            | ErrorOperacion::Conflicto(mensaje)
            | ErrorOperacion::NoExiste(mensaje)
            | ErrorOperacion::FaltaPermiso { mensaje, .. }
            | ErrorOperacion::Fallo { mensaje, .. } => f.write_str(mensaje),
        }
    }
}

impl std::error::Error for ErrorOperacion {}

/// Para el trabajo de una tarea: la cancelación y la conexión perdida
/// siguen siendo lo que son; lo demás queda como su texto.
impl From<ErrorOperacion> for crate::tareas::ErrorTarea {
    fn from(error: ErrorOperacion) -> Self {
        match error {
            ErrorOperacion::Remoto(error) => error.into(),
            otro => crate::tareas::ErrorTarea::Otro(otro.to_string()),
        }
    }
}

impl From<ErrorRemoto> for ErrorOperacion {
    fn from(error: ErrorRemoto) -> Self {
        ErrorOperacion::Remoto(error)
    }
}

/// El mensaje del comando, o «error desconocido» si no dijo nada.
pub(crate) fn motivo(resultado: &ResultadoComando) -> String {
    let mensaje = resultado.mensaje();
    if mensaje.is_empty() { "error desconocido".to_owned() } else { mensaje }
}
