//! El SFTP de verdad: un canal `sftp` sobre la conexión SSH.

use std::io::{Read, Write};
use std::time::Duration;

use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{Atributos, ErrorSftp, Sftp, TIEMPO_DATOS};
use crate::cancelacion::Cancelacion;
use crate::conexion::{Conexion, TIEMPO_CONEXION};

/// Lo que se manda o se pide de una vez.
const BLOQUE: usize = 32 * 1024;
/// Cuánto se espera a que la conexión se dé por cerrada antes de decidir
/// que el fallo fue de otra cosa.
const ESPERA_CIERRE: Duration = Duration::from_millis(300);

pub(crate) struct Real<'a> {
    conexion: &'a Conexion,
    sesion: SftpSession,
}

fn atributos(datos: &FileAttributes, nombre: String) -> Atributos {
    Atributos {
        modo: datos.permissions.unwrap_or(0),
        tamano: datos.size.unwrap_or(0),
        fecha: u64::from(datos.mtime.unwrap_or(0)),
        nombre,
    }
}

impl<'a> Real<'a> {
    pub(crate) fn abrir(conexion: &'a Conexion) -> Result<Self, ErrorSftp> {
        let abrir = async {
            let canal = conexion.sesion.channel_open_session().await.map_err(|e| e.to_string())?;
            canal.request_subsystem(true, "sftp").await.map_err(|e| e.to_string())?;
            let sesion = SftpSession::new(canal.into_stream()).await.map_err(|e| e.to_string())?;
            sesion.set_timeout(TIEMPO_DATOS);
            Ok::<_, String>(sesion)
        };
        let resultado = conexion.runtime.block_on(async { tokio::time::timeout(TIEMPO_CONEXION, abrir).await });
        match resultado {
            Ok(Ok(sesion)) => Ok(Real { conexion, sesion }),
            Ok(Err(detalle)) => Err(Real::fallo(conexion, format!("No se pudo abrir SFTP en el servidor: {detalle}"))),
            Err(_) => Err(Real::fallo(conexion, "El servidor no respondió al abrir SFTP".to_owned())),
        }
    }

    /// Un fallo que no es respuesta del servidor: si la conexión se cayó,
    /// es eso.
    fn fallo(conexion: &Conexion, detalle: String) -> ErrorSftp {
        let limite = std::time::Instant::now() + ESPERA_CIERRE;
        while conexion.activa() && std::time::Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(20));
        }
        if conexion.activa() {
            ErrorSftp::Otro(detalle)
        } else {
            conexion.olvidar_elevacion();
            ErrorSftp::ConexionPerdida
        }
    }

    fn traducir(&self, error: Error, ruta: &str) -> ErrorSftp {
        match error {
            Error::Status(estado) => {
                let texto = match estado.error_message.trim() {
                    "" => format!("{ruta}: {}", estado.status_code),
                    mensaje => format!("{ruta}: {mensaje}"),
                };
                match estado.status_code {
                    StatusCode::NoSuchFile => ErrorSftp::NoExiste(texto),
                    StatusCode::PermissionDenied => ErrorSftp::SinPermiso(texto),
                    StatusCode::NoConnection | StatusCode::ConnectionLost => Real::fallo(self.conexion, texto),
                    _ => ErrorSftp::Otro(texto),
                }
            }
            Error::Timeout => Real::fallo(self.conexion, "El servidor no respondió a tiempo".to_owned()),
            otro => Real::fallo(self.conexion, otro.to_string()),
        }
    }

    fn io(&self, error: std::io::Error, ruta: &str) -> ErrorSftp {
        self.traducir(Error::from(error), ruta)
    }

    fn correr<T>(&self, ruta: &str, pedido: impl Future<Output = Result<T, Error>>) -> Result<T, ErrorSftp> {
        self.conexion.runtime.block_on(pedido).map_err(|e| self.traducir(e, ruta))
    }
}

fn cancelada(cancelacion: Option<&Cancelacion>) -> bool {
    cancelacion.is_some_and(Cancelacion::cancelada)
}

impl Sftp for Real<'_> {
    fn stat(&self, ruta: &str) -> Result<Atributos, ErrorSftp> {
        let datos = self.correr(ruta, self.sesion.metadata(ruta))?;
        Ok(atributos(&datos, String::new()))
    }

    fn normalizar(&self, ruta: &str) -> Result<String, ErrorSftp> {
        let real = self.correr(ruta, self.sesion.canonicalize(ruta))?;
        Ok(real)
    }

    fn listar(&self, ruta: &str) -> Result<Vec<Atributos>, ErrorSftp> {
        let entradas = self.correr(ruta, self.sesion.read_dir(ruta))?;
        Ok(entradas
            .map(|entrada| atributos(&entrada.metadata(), entrada.file_name()))
            .filter(|a| a.nombre != "." && a.nombre != "..")
            .collect())
    }

    fn crear_carpeta(&self, ruta: &str) -> Result<(), ErrorSftp> {
        self.correr(ruta, self.sesion.create_dir(ruta))
    }

    fn quitar(&self, ruta: &str) -> Result<(), ErrorSftp> {
        self.correr(ruta, self.sesion.remove_file(ruta))
    }

    fn subir(
        &self,
        origen: &mut dyn Read,
        remoto: &str,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<(), ErrorSftp> {
        let modo = OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE;
        let mut archivo = self.correr(remoto, self.sesion.open_with_flags(remoto, modo))?;
        let mut bloque = vec![0u8; BLOQUE];
        let mut hechos = 0u64;
        loop {
            if cancelada(cancelacion) {
                return Err(ErrorSftp::Cancelada);
            }
            let leidos = origen.read(&mut bloque).map_err(|e| ErrorSftp::Otro(format!("No se pudo leer: {e}")))?;
            if leidos == 0 {
                break;
            }
            self.conexion.runtime.block_on(archivo.write_all(&bloque[..leidos])).map_err(|e| self.io(e, remoto))?;
            hechos += leidos as u64;
            al_avanzar(hechos);
        }
        self.conexion.runtime.block_on(archivo.shutdown()).map_err(|e| self.io(e, remoto))
    }

    fn bajar(
        &self,
        remoto: &str,
        destino: &mut dyn Write,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<(), ErrorSftp> {
        let mut archivo = self.correr(remoto, self.sesion.open(remoto))?;
        let mut bloque = vec![0u8; BLOQUE];
        let mut hechos = 0u64;
        loop {
            if cancelada(cancelacion) {
                return Err(ErrorSftp::Cancelada);
            }
            let leidos = self.conexion.runtime.block_on(archivo.read(&mut bloque)).map_err(|e| self.io(e, remoto))?;
            if leidos == 0 {
                return Ok(());
            }
            destino.write_all(&bloque[..leidos]).map_err(|e| ErrorSftp::Otro(format!("No se pudo escribir: {e}")))?;
            hechos += leidos as u64;
            al_avanzar(hechos);
        }
    }
}
