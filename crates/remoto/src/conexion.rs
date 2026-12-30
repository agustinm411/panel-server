//! La conexión SSH con el servidor. `russh` es asíncrono; aquí queda
//! detrás de una interfaz bloqueante: cada llamada corre en el hilo de
//! quien llama, que nunca es el de la interfaz.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use nucleo::ResultadoComando;
use nucleo::comando::{Contenedor, TIEMPO_COMANDO, destino, envolver_sudo, mensaje_contenedor_perdido};
use nucleo::contenedores::{Fila, Motor, contenedor_para_entrar, mensaje_dentro, mensaje_fuera};
use nucleo::conexion::{
    Autenticacion, DatosConexion, FalloConexion, LLAVE_FRASE_INCORRECTA, LLAVE_NO_RECONOCIDA, LLAVE_PROTEGIDA,
    nombre_perfil,
};
use russh::client::{self, AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::MethodKind;
use russh::keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use zeroize::{Zeroize, Zeroizing};

use crate::cancelacion::Cancelacion;
use crate::error::{ErrorConexion, ErrorRemoto};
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
    /// La huella de la llave que presentó el servidor, y si no se recordaba
    /// ninguna de antes.
    huella: Option<String>,
    primera_vez: bool,
    estado: Mutex<Estado>,
    cache: Mutex<HashMap<String, serde_json::Value>>,
}

/// Lo que cambia mientras la conexión vive.
#[derive(Default)]
struct Estado {
    es_root: bool,
    /// La contraseña de sudo: solo en memoria, y se borra al olvidarla.
    clave_sudo: Option<Zeroizing<String>>,
    contenedor: Option<Contenedor>,
    /// Docker dijo que el contenedor ya no está en marcha.
    contenedor_perdido: bool,
}

impl Estado {
    fn soltar_contenedor(&mut self) {
        if let Some(mut contenedor) = self.contenedor.take()
            && let Some(clave) = contenedor.clave.as_mut()
        {
            clave.zeroize();
        }
        self.contenedor_perdido = false;
    }
}

/// Cómo correr un comando.
#[derive(Debug, Clone, Copy)]
pub struct Opciones<'a> {
    /// Como root: con sudo en el servidor, con `-u 0` en un contenedor.
    pub como_root: bool,
    /// Texto que recibe el comando por su entrada.
    pub entrada: Option<&'a str>,
    /// Segundos que el comando puede estar sin dar nada; `None`, sin límite.
    pub tiempo: Option<u64>,
}

impl Default for Opciones<'_> {
    fn default() -> Self {
        Opciones { como_root: false, entrada: None, tiempo: Some(TIEMPO_COMANDO) }
    }
}

/// Líneas que se recuerdan de un comando en vivo, para explicar un fallo.
const LINEAS_RECORDADAS: usize = 400;
const LINEAS_RECORDADAS_ROOT: usize = 40;

/// El comando y su entrada, listos para mandar. La entrada puede llevar
/// la contraseña de sudo: se borra de la memoria al soltarla.
type Listo = (String, Option<Zeroizing<String>>);

fn listo((comando, entrada): (String, Option<String>)) -> Listo {
    (comando, entrada.map(Zeroizing::new))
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

/// Cuántas preguntas seguidas se le contestan al servidor.
const PREGUNTAS_MAXIMAS: usize = 4;

/// Autentica contestando con la contraseña a la pregunta del servidor
/// («keyboard-interactive»). Solo contesta a una pregunta única y sin
/// eco, que es la de la contraseña; cualquier otra cosa no se adivina.
async fn clave_por_teclado<H: client::Handler>(
    sesion: &mut Handle<H>,
    usuario: &str,
    clave: &str,
) -> Result<bool, FalloConexion> {
    let mut respuesta =
        sesion.authenticate_keyboard_interactive_start(usuario, None::<String>).await.map_err(fallo_de_ssh)?;
    for _ in 0..PREGUNTAS_MAXIMAS {
        let contestar = match respuesta {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => match prompts.as_slice() {
                [] => Vec::new(),
                [pregunta] if !pregunta.echo => vec![clave.to_owned()],
                _ => return Ok(false),
            },
        };
        respuesta = sesion.authenticate_keyboard_interactive_respond(contestar).await.map_err(fallo_de_ssh)?;
    }
    Ok(false)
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

        let con_clave = llave.is_none();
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
            let entro = match resultado {
                AuthResult::Success => true,
                // Hay servidores (PAM con `PasswordAuthentication no`) que solo
                // reciben la contraseña como respuesta a una pregunta.
                AuthResult::Failure { remaining_methods, .. }
                    if con_clave && remaining_methods.contains(&MethodKind::KeyboardInteractive) =>
                {
                    clave_por_teclado(&mut sesion, &usuario, &clave).await?
                }
                AuthResult::Failure { .. } => false,
            };
            if entro { Ok(sesion) } else { Err(FalloConexion::Autenticacion) }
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
        if let Some(huella) = &vista.huella
            && recordada.as_ref() != Some(huella)
        {
            // Si no se puede anotar, la próxima vez se vuelve a confiar: no es
            // motivo para negar la conexión.
            let _ = hosts.recordar(&servidor, puerto, huella);
        }
        Ok(Arc::new(Conexion {
            runtime,
            sesion,
            descripcion: nombre_perfil(&usuario, &servidor, puerto),
            usuario,
            huella: vista.huella,
            primera_vez: recordada.is_none(),
            estado: Mutex::default(),
            cache: Mutex::default(),
        }))
    }

    /// `usuario@servidor:puerto`, como el nombre del perfil.
    pub fn descripcion(&self) -> &str {
        &self.descripcion
    }

    /// El usuario con el que se entró.
    pub fn usuario_remoto(&self) -> &str {
        &self.usuario
    }

    /// La huella de la llave del servidor (`SHA256:…`).
    pub fn huella(&self) -> Option<&str> {
        self.huella.as_deref()
    }

    /// No había una llave recordada de este servidor: se confió en la que
    /// presentó.
    pub fn primera_vez(&self) -> bool {
        self.primera_vez
    }

    /// Falso en cuanto la conexión se cerró o se perdió.
    pub fn activa(&self) -> bool {
        !self.sesion.is_closed()
    }

    /// Cierra la conexión y olvida la elevación. Se puede llamar más de
    /// una vez.
    pub fn cerrar(&self) {
        self.olvidar_elevacion();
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
        self.estado().soltar_contenedor();
    }
}

// ---- Punto único de ejecución remota ----

impl Conexion {
    fn estado(&self) -> MutexGuard<'_, Estado> {
        self.estado.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Arma el comando según dónde se esté trabajando. Si hace falta root
    /// y la sesión no está elevada no pregunta: devuelve `NecesitaRoot`, y
    /// quien pregunta es la interfaz.
    fn preparar(&self, comando: &str, opciones: &Opciones) -> Result<Listo, ErrorRemoto> {
        let estado = self.estado();
        if let Some(contenedor) = &estado.contenedor {
            if estado.contenedor_perdido {
                return Err(ErrorRemoto::ContenedorPerdido(mensaje_contenedor_perdido(contenedor)));
            }
            return Ok(listo(destino(Some(contenedor), comando, opciones.entrada, opciones.como_root)));
        }
        if !opciones.como_root {
            return Ok((comando.to_owned(), opciones.entrada.map(|e| Zeroizing::new(e.to_owned()))));
        }
        if !estado.es_root {
            return Err(ErrorRemoto::NecesitaRoot);
        }
        Ok(listo(envolver_sudo(comando, estado.clave_sudo.as_ref().map(|c| c.as_str()), opciones.entrada)))
    }

    /// Lo que hay que mirar después de cada comando: una conexión caída se
    /// lleva la elevación, y un contenedor detenido deja de usarse.
    fn revisar(&self, resultado: Result<ResultadoComando, ErrorRemoto>) -> Result<ResultadoComando, ErrorRemoto> {
        match resultado {
            Err(ErrorRemoto::ConexionPerdida) => {
                self.olvidar_elevacion();
                Err(ErrorRemoto::ConexionPerdida)
            }
            Ok(resultado) => {
                let mut estado = self.estado();
                if let Some(contenedor) = &estado.contenedor
                    && nucleo::comando::contenedor_perdido(&resultado)
                {
                    let mensaje = mensaje_contenedor_perdido(contenedor);
                    estado.contenedor_perdido = true;
                    return Err(ErrorRemoto::ContenedorPerdido(mensaje));
                }
                Ok(resultado)
            }
            otro => otro,
        }
    }

    fn sin_contenedor(&self, resultado: Result<ResultadoComando, ErrorRemoto>) -> Result<ResultadoComando, ErrorRemoto> {
        if resultado == Err(ErrorRemoto::ConexionPerdida) {
            self.olvidar_elevacion();
        }
        resultado
    }

    /// Corre un comando donde se esté trabajando (el servidor, o el
    /// contenedor al que se entró) y devuelve salida, errores y estado.
    pub fn correr(&self, comando: &str, opciones: Opciones) -> Result<ResultadoComando, ErrorRemoto> {
        let (comando, entrada) = self.preparar(comando, &opciones)?;
        self.revisar(self.ejecutar(&comando, entrada.as_ref().map(|e| e.as_str()), opciones.tiempo))
    }

    /// Como `correr`, entregando la salida línea a línea mientras llega.
    /// `opciones.tiempo` es el máximo sin recibir nada, no la duración.
    pub fn correr_en_vivo(
        &self,
        comando: &str,
        opciones: Opciones,
        cancelacion: Option<&Cancelacion>,
        al_llegar: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        let (comando, entrada) = self.preparar(comando, &opciones)?;
        let recordadas = if opciones.como_root { LINEAS_RECORDADAS_ROOT } else { LINEAS_RECORDADAS };
        self.revisar(self.ejecutar_en_vivo(
            &comando,
            entrada.as_ref().map(|e| e.as_str()),
            opciones.tiempo,
            recordadas,
            cancelacion,
            al_llegar,
        ))
    }

    /// Como `correr`, pasando datos sin convertirlos a texto: `entrada`
    /// va al comando (después de `opciones.entrada`) y lo que devuelva se
    /// escribe en `salida`. `opciones.tiempo` es cuánto se espera sin
    /// que se mueva ningún dato; sin él no hay límite.
    pub fn correr_binario(
        &self,
        comando: &str,
        opciones: Opciones,
        entrada: Option<&mut (dyn Read + '_)>,
        salida: Option<&mut dyn Write>,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        let (comando, previo) = self.preparar(comando, &opciones)?;
        self.revisar(self.ejecutar_binario(
            &comando,
            previo.as_ref().map(|e| e.as_str()),
            entrada,
            salida,
            opciones.tiempo,
            cancelacion,
            al_avanzar,
        ))
    }

    /// Corre en el servidor aunque se haya entrado a un contenedor: hay
    /// cosas que solo existen fuera (quién ocupa un puerto, los otros
    /// contenedores). Dentro de un contenedor, root en el servidor se
    /// consigue con la contraseña de sudo que usa Docker; si Docker no
    /// necesita sudo no se tiene, y no hay que pedir `como_root`.
    pub fn correr_en_servidor(&self, comando: &str, opciones: Opciones) -> Result<ResultadoComando, ErrorRemoto> {
        let (comando, entrada) = {
            let estado = self.estado();
            match &estado.contenedor {
                None => {
                    drop(estado);
                    return self.correr(comando, opciones);
                }
                Some(contenedor) if opciones.como_root => {
                    listo(envolver_sudo(comando, contenedor.clave.as_deref(), opciones.entrada))
                }
                Some(_) => (comando.to_owned(), opciones.entrada.map(|e| Zeroizing::new(e.to_owned()))),
            }
        };
        self.sin_contenedor(self.ejecutar(&comando, entrada.as_ref().map(|e| e.as_str()), opciones.tiempo))
    }

    // ---- Elevación ----

    /// Dentro de un contenedor lo que pide root va con `docker exec -u 0`.
    pub fn es_root(&self) -> bool {
        let estado = self.estado();
        estado.es_root || estado.contenedor.is_some()
    }

    /// Se comprueba antes de lanzar una tarea: desde su hilo ya no se le
    /// puede pedir la contraseña a nadie.
    pub fn exigir_root(&self) -> Result<(), ErrorRemoto> {
        if self.es_root() { Ok(()) } else { Err(ErrorRemoto::NecesitaRoot) }
    }

    /// Si el usuario puede usar sudo sin que le pidan la contraseña.
    pub fn sudo_sin_clave(&self) -> Result<bool, ErrorRemoto> {
        Ok(self.correr("sudo -n -v", Opciones::default())?.ok())
    }

    /// Comprueba que sudo funciona preguntando quién somos y, si funciona,
    /// deja la sesión elevada. Devuelve si quedó elevada.
    pub fn elevar(&self, clave: Option<&str>) -> Result<bool, ErrorRemoto> {
        if self.es_root() {
            return Ok(true);
        }
        let clave = clave.filter(|c| !c.is_empty()).map(|c| Zeroizing::new(c.to_owned()));
        let (comando, entrada) = listo(envolver_sudo("id -un", clave.as_ref().map(|c| c.as_str()), None));
        let resultado =
            self.sin_contenedor(self.ejecutar(&comando, entrada.as_ref().map(|e| e.as_str()), Some(TIEMPO_COMANDO)))?;
        if !(resultado.ok() && resultado.stdout.trim() == "root") {
            return Ok(false);
        }
        let mut estado = self.estado();
        estado.clave_sudo = clave;
        estado.es_root = true;
        Ok(true)
    }

    /// Deja la sesión sin elevar y borra la contraseña de sudo.
    pub fn olvidar_elevacion(&self) {
        let mut estado = self.estado();
        estado.es_root = false;
        estado.clave_sudo = None;
    }

    // ---- Contenedor ----

    /// El contenedor dentro del cual se está trabajando, si hay.
    pub fn contenedor(&self) -> Option<Contenedor> {
        self.estado().contenedor.clone()
    }

    /// A partir de ahora los comandos corren dentro de ese contenedor.
    pub fn entrar_contenedor(&self, contenedor: Contenedor) {
        let mut estado = self.estado();
        estado.soltar_contenedor();
        estado.contenedor = Some(contenedor);
    }

    /// Entra al contenedor de `fila`, con el que `usuario` es quien corre
    /// dentro. Si la sesión está elevada, Docker va con sudo y con la
    /// contraseña de la sesión, que no sale de aquí. Devuelve lo que se
    /// anuncia.
    pub fn entrar_en(&self, fila: &Fila, motor: &Motor, usuario: &str) -> String {
        let mut estado = self.estado();
        let clave = estado.clave_sudo.as_ref().map(|clave| clave.as_str());
        let contenedor = contenedor_para_entrar(fila, motor, estado.es_root, clave, usuario);
        let mensaje = mensaje_dentro(&contenedor);
        estado.soltar_contenedor();
        estado.contenedor = Some(contenedor);
        mensaje
    }

    /// Sale del contenedor y devuelve lo que se anuncia; nada si no se
    /// estaba dentro de ninguno.
    pub fn salir_de(&self) -> Option<String> {
        let mut estado = self.estado();
        let mensaje = estado.contenedor.as_ref().map(mensaje_fuera);
        estado.soltar_contenedor();
        mensaje
    }

    /// Vuelve a trabajar en el servidor.
    pub fn salir_contenedor(&self) {
        self.estado().soltar_contenedor();
    }

    /// Docker dijo que el contenedor ya no está en marcha: no se le mandan
    /// más comandos hasta salir de él.
    pub fn contenedor_perdido(&self) -> bool {
        self.estado().contenedor_perdido
    }

    /// Lo que conviene no volver a pedirle al servidor cada vez, como la
    /// lista de paquetes. Es de esta conexión: una nueva empieza vacía.
    pub fn cache(&self) -> MutexGuard<'_, HashMap<String, serde_json::Value>> {
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }
}
