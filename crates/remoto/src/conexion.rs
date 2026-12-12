//! La conexión SSH con el servidor. `russh` es asíncrono; aquí queda
//! detrás de una interfaz bloqueante: cada llamada corre en el hilo de
//! quien llama, que nunca es el de la interfaz.

use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nucleo::conexion::{
    Autenticacion, DatosConexion, FalloConexion, LLAVE_FRASE_INCORRECTA, LLAVE_NO_RECONOCIDA, LLAVE_PROTEGIDA,
    nombre_perfil,
};
use russh::client::{self, Handle};
use russh::keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use zeroize::Zeroizing;

use crate::error::ErrorConexion;
use crate::hosts::Hosts;

/// Tiempo máximo para conectar y autenticarse.
pub const TIEMPO_CONEXION: Duration = Duration::from_secs(20);
/// Cada cuánto se comprueba que el servidor sigue ahí.
pub const INTERVALO_KEEPALIVE: Duration = Duration::from_secs(30);
/// Una llave privada más grande que esto no es una llave privada.
const TAMANO_MAXIMO_LLAVE: u64 = 64 * 1024;

/// Lo que pasó con la llave del servidor durante el saludo.
#[derive(Default)]
struct LlaveVista {
    /// La huella que presentó el servidor.
    huella: Option<String>,
    /// Se rechazó porque no era la recordada.
    rechazada: bool,
}

pub(crate) struct Manejador {
    recordada: Option<String>,
    aceptar: Option<String>,
    vista: Arc<Mutex<LlaveVista>>,
}

impl client::Handler for Manejador {
    type Error = russh::Error;

    async fn check_server_key(&mut self, llave: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let huella = match llave {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.fingerprint(HashAlg::Sha256).to_string(),
            PublicKeyOrCertificate::Certificate(certificado) => {
                certificado.public_key().fingerprint(HashAlg::Sha256).to_string()
            }
        };
        let vale = match &self.recordada {
            None => true,
            Some(recordada) => *recordada == huella || self.aceptar.as_deref() == Some(huella.as_str()),
        };
        let mut vista = self.vista.lock().unwrap_or_else(|e| e.into_inner());
        vista.huella = Some(huella);
        vista.rechazada = !vale;
        Ok(vale)
    }
}

/// Una conexión abierta. Se comparte con `Arc`.
pub struct Conexion {
    pub(crate) runtime: tokio::runtime::Runtime,
    pub(crate) sesion: Handle<Manejador>,
    descripcion: String,
    usuario: String,
}

fn fallo_de_red(error: &io::Error) -> FalloConexion {
    match error.kind() {
        io::ErrorKind::ConnectionRefused => FalloConexion::Rechazada,
        io::ErrorKind::TimedOut => FalloConexion::SinRespuesta,
        io::ErrorKind::HostUnreachable | io::ErrorKind::NetworkUnreachable => FalloConexion::SinRuta,
        _ => FalloConexion::Otro(error.to_string()),
    }
}

fn fallo_de_ssh(error: russh::Error) -> FalloConexion {
    match error {
        russh::Error::IO(e) => fallo_de_red(&e),
        russh::Error::ConnectionTimeout | russh::Error::KeepaliveTimeout => FalloConexion::SinRespuesta,
        otro => FalloConexion::Otro(otro.to_string()),
    }
}

/// Lee la llave privada del archivo. Los tres textos siguen a `leer_llave`
/// del original.
fn leer_llave(ruta: &str, frase: &str) -> Result<PrivateKey, ErrorConexion> {
    let no_reconocida = || ErrorConexion::Llave(LLAVE_NO_RECONOCIDA);
    let tamano = std::fs::metadata(ruta).map_err(|_| no_reconocida())?.len();
    if tamano > TAMANO_MAXIMO_LLAVE {
        return Err(no_reconocida());
    }
    let texto = Zeroizing::new(std::fs::read_to_string(ruta).map_err(|_| no_reconocida())?);
    let frase = (!frase.is_empty()).then_some(frase);
    match russh::keys::decode_secret_key(&texto, frase) {
        Ok(llave) => Ok(llave),
        Err(_) if frase.is_some() => Err(ErrorConexion::Llave(LLAVE_FRASE_INCORRECTA)),
        Err(russh::keys::Error::KeyIsEncrypted) => Err(ErrorConexion::Llave(LLAVE_PROTEGIDA)),
        // Los formatos PEM antiguos dicen en la cabecera que van cifrados.
        Err(_) if texto.contains("ENCRYPTED") => Err(ErrorConexion::Llave(LLAVE_PROTEGIDA)),
        Err(_) => Err(no_reconocida()),
    }
}

async fn resolver(servidor: &str, puerto: u16) -> Result<Vec<SocketAddr>, FalloConexion> {
    match tokio::net::lookup_host((servidor, puerto)).await {
        Ok(direcciones) => {
            let direcciones: Vec<SocketAddr> = direcciones.collect();
            if direcciones.is_empty() { Err(FalloConexion::ServidorDesconocido) } else { Ok(direcciones) }
        }
        Err(_) => Err(FalloConexion::ServidorDesconocido),
    }
}

async fn abrir_tcp(direcciones: &[SocketAddr]) -> Result<tokio::net::TcpStream, FalloConexion> {
    let mut ultimo = FalloConexion::ServidorDesconocido;
    for direccion in direcciones {
        match tokio::net::TcpStream::connect(direccion).await {
            Ok(flujo) => return Ok(flujo),
            Err(error) => ultimo = fallo_de_red(&error),
        }
    }
    Err(ultimo)
}

impl Conexion {
    /// Abre la conexión y se autentica con lo que digan los datos, y con
    /// nada más: ni el agente SSH ni las llaves de `~/.ssh`. Bloquea.
    ///
    /// `aceptar_huella` es la huella nueva que el usuario aceptó después
    /// de un `LlaveDeServidorCambiada`.
    pub fn conectar(
        datos: &DatosConexion,
        hosts: &Hosts,
        aceptar_huella: Option<&str>,
    ) -> Result<Arc<Conexion>, ErrorConexion> {
        Conexion::conectar_con_tiempo(datos, hosts, aceptar_huella, TIEMPO_CONEXION)
    }

    /// Como `conectar`, con otro tiempo máximo (para pruebas).
    pub fn conectar_con_tiempo(
        datos: &DatosConexion,
        hosts: &Hosts,
        aceptar_huella: Option<&str>,
        tiempo: Duration,
    ) -> Result<Arc<Conexion>, ErrorConexion> {
        let servidor = datos.servidor.trim().to_owned();
        let usuario = datos.usuario.trim().to_owned();
        let puerto = u16::try_from(datos.puerto)
            .map_err(|_| ErrorConexion::Interno(format!("El puerto {} no es válido", datos.puerto)))?;
        // La llave se lee antes de tocar la red: si no sirve, no se intenta.
        let llave = match datos.autenticacion {
            Autenticacion::Llave => Some(leer_llave(&datos.ruta_llave, &datos.frase)?),
            Autenticacion::Clave => None,
        };
        let clave = Zeroizing::new(datos.clave.clone());
        let recordada = hosts.huella(&servidor, puerto);
        let vista: Arc<Mutex<LlaveVista>> = Arc::default();
        let manejador =
            Manejador { recordada: recordada.clone(), aceptar: aceptar_huella.map(str::to_owned), vista: vista.clone() };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("panel-red")
            .enable_all()
            .build()
            .map_err(|e| ErrorConexion::Interno(format!("No se pudo iniciar la red: {e}")))?;
        let config = Arc::new(client::Config {
            inactivity_timeout: None,
            keepalive_interval: Some(INTERVALO_KEEPALIVE),
            ..Default::default()
        });

        let pasos = async {
            let direcciones = resolver(&servidor, puerto).await?;
            let flujo = abrir_tcp(&direcciones).await?;
            let _ = flujo.set_nodelay(true);
            let mut sesion = client::connect_stream(config, flujo, manejador).await.map_err(fallo_de_ssh)?;
            let resultado = match llave {
                Some(llave) => {
                    let hash = sesion.best_supported_rsa_hash().await.map_err(fallo_de_ssh)?.flatten();
                    sesion
                        .authenticate_publickey(usuario.as_str(), PrivateKeyWithHashAlg::new(Arc::new(llave), hash))
                        .await
                }
                None => sesion.authenticate_password(usuario.as_str(), clave.as_str()).await,
            }
            .map_err(fallo_de_ssh)?;
            if resultado.success() { Ok(sesion) } else { Err(FalloConexion::Autenticacion) }
        };
        let resultado = runtime.block_on(async {
            match tokio::time::timeout(tiempo, pasos).await {
                Ok(resultado) => resultado,
                Err(_) => Err(FalloConexion::SinRespuesta),
            }
        });

        let vista = std::mem::take(&mut *vista.lock().unwrap_or_else(|e| e.into_inner()));
        let sesion = match resultado {
            Ok(sesion) => sesion,
            Err(fallo) => {
                // Soltar el motor de red desde aquí, no desde una tarea suya.
                runtime.shutdown_background();
                return Err(match (vista.rechazada, recordada, vista.huella) {
                    (true, Some(anterior), Some(nueva)) => ErrorConexion::LlaveDeServidorCambiada { anterior, nueva },
                    _ => ErrorConexion::Fallo(fallo),
                });
            }
        };
        // Solo se recuerda la llave de un servidor en el que se pudo entrar.
        if let Some(huella) = vista.huella
            && recordada.as_deref() != Some(huella.as_str())
        {
            // Si no se puede anotar, la próxima vez se vuelve a confiar: no es
            // motivo para negar la conexión.
            let _ = hosts.recordar(&servidor, puerto, &huella);
        }
        Ok(Arc::new(Conexion { runtime, sesion, descripcion: nombre_perfil(&usuario, &servidor, puerto), usuario }))
    }

    /// `usuario@servidor:puerto`, como el nombre del perfil.
    pub fn descripcion(&self) -> &str {
        &self.descripcion
    }

    /// El usuario con el que se entró.
    pub fn usuario_remoto(&self) -> &str {
        &self.usuario
    }

    /// Falso en cuanto la conexión se cerró o se perdió.
    pub fn activa(&self) -> bool {
        !self.sesion.is_closed()
    }

    /// Cierra la conexión. Se puede llamar más de una vez.
    pub fn cerrar(&self) {
        if self.sesion.is_closed() {
            return;
        }
        self.runtime.block_on(async {
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                self.sesion.disconnect(russh::Disconnect::ByApplication, "", "es"),
            )
            .await;
            // El cierre se nota cuando la tarea de la sesión termina.
            for _ in 0..40 {
                if self.sesion.is_closed() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        });
    }
}

impl Drop for Conexion {
    fn drop(&mut self) {
        self.cerrar();
    }
}
