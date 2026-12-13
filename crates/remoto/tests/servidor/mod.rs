//! Servidor SSH de prueba dentro del proceso. Corre cada `exec` con el
//! `sh` local y reenvía entrada, salida, errores y código de salida.
#![cfg(unix)]
#![allow(dead_code)]

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
use russh::keys::PrivateKey;
use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;


#[derive(Clone, Default)]
pub struct Opciones {
    /// Contraseña que se acepta; `None` rechaza toda contraseña.
    pub clave: Option<String>,
    /// Llave pública (formato OpenSSH) que se acepta.
    pub llave_publica: Option<String>,
    /// Acepta la conexión TCP y no manda nunca nada.
    pub mudo: bool,
    /// De ella sale la llave del servidor: otra semilla, otra huella.
    pub semilla_llave: u8,
    /// Si está, los comandos ven un `sudo` de mentira que acepta esta
    /// contraseña (vacía: no pide ninguna).
    pub sudo: Option<String>,
    /// La contraseña no se acepta con el método «password», solo
    /// contestando a la pregunta de «keyboard-interactive» (como un
    /// servidor con PAM y `PasswordAuthentication no`).
    pub solo_teclado: bool,
}

pub struct Servidor {
    runtime: Option<tokio::runtime::Runtime>,
    puerto: u16,
    conexiones: Arc<Mutex<Vec<std::net::TcpStream>>>,
    _caja: Option<tempfile::TempDir>,
}

const SUDO_FALSO: &str = r#"#!/bin/sh
# sudo de mentira para las pruebas: -n -v | [-k] -S -p '' -- comando...
aqui=$(dirname "$0")
clave=$(cat "$aqui/clave")
if [ "$1" = "-n" ]; then
    [ -z "$clave" ] && exit 0
    echo "sudo: a password is required" >&2
    exit 1
fi
[ "$1" = "-k" ] && shift
shift 4
if [ -n "$clave" ]; then
    IFS= read -r dada
    if [ "$dada" != "$clave" ]; then
        echo "Sorry, try again." >&2
        exit 1
    fi
fi
PANEL_FALSO_ROOT=1
export PANEL_FALSO_ROOT
exec "$@"
"#;

const ID_FALSO: &str = r#"#!/bin/sh
if [ "$1" = "-un" ]; then
    if [ -n "$PANEL_FALSO_ROOT" ]; then echo root; else echo ana; fi
    exit 0
fi
exec /usr/bin/id "$@"
"#;

fn caja_de_sudo(clave: &str) -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let caja = tempfile::tempdir().expect("carpeta del sudo de mentira");
    std::fs::write(caja.path().join("clave"), clave).expect("clave");
    for (nombre, texto) in [("sudo", SUDO_FALSO), ("id", ID_FALSO)] {
        let ruta = caja.path().join(nombre);
        std::fs::write(&ruta, texto).expect("guion");
        std::fs::set_permissions(&ruta, std::fs::Permissions::from_mode(0o755)).expect("permisos");
    }
    caja
}

impl Servidor {
    pub fn iniciar(opciones: Opciones) -> Servidor {
        Servidor::iniciar_en(0, opciones)
    }

    /// Como `iniciar`, en un puerto dado (0 = cualquiera libre).
    pub fn iniciar_en(puerto: u16, opciones: Opciones) -> Servidor {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime del servidor de prueba");
        // Un puerto que otro servidor de prueba acaba de soltar puede tardar
        // un momento en quedar libre.
        let limite = std::time::Instant::now() + Duration::from_secs(5);
        let escucha = loop {
            match std::net::TcpListener::bind(("127.0.0.1", puerto)) {
                Ok(escucha) => break escucha,
                Err(error) if puerto != 0 && std::time::Instant::now() < limite => {
                    let _ = error;
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(error) => panic!("puerto de prueba: {error:?}"),
            }
        };
        escucha.set_nonblocking(true).expect("no bloqueante");
        let puerto = escucha.local_addr().expect("dirección").port();
        let llave = PrivateKey::new(
            KeypairData::Ed25519(Ed25519Keypair::from_seed(&[opciones.semilla_llave; 32])),
            "",
        )
        .expect("llave del servidor");
        let config = Arc::new(server::Config {
            auth_rejection_time: Duration::from_millis(0),
            auth_rejection_time_initial: Some(Duration::from_millis(0)),
            keys: vec![llave],
            ..Default::default()
        });
        let caja = opciones.sudo.as_deref().map(caja_de_sudo);
        let ruta_extra: Option<std::path::PathBuf> = caja.as_ref().map(|c| c.path().to_owned());
        let conexiones: Arc<Mutex<Vec<std::net::TcpStream>>> = Arc::default();
        let lista = conexiones.clone();
        let opciones = Arc::new(opciones);
        runtime.spawn(async move {
            let escucha = tokio::net::TcpListener::from_std(escucha).expect("escucha");
            loop {
                let Ok((flujo, _)) = escucha.accept().await else { break };
                // Una copia del enchufe, para poder cortarlo desde fuera.
                let Ok(flujo) = flujo.into_std() else { continue };
                if let Ok(copia) = flujo.try_clone() {
                    lista.lock().unwrap().push(copia);
                }
                let Ok(flujo) = tokio::net::TcpStream::from_std(flujo) else { continue };
                let config = config.clone();
                let opciones = opciones.clone();
                let ruta_extra = ruta_extra.clone();
                tokio::spawn(async move {
                    if opciones.mudo {
                        let _flujo = flujo;
                        std::future::pending::<()>().await;
                        return;
                    }
                    let cliente = Cliente { opciones, ruta_extra, canales: HashMap::new() };
                    if let Ok(sesion) = server::run_stream(config, flujo, cliente).await {
                        let _ = sesion.await;
                    }
                });
            }
        });
        Servidor { runtime: Some(runtime), puerto, conexiones, _caja: caja }
    }

    pub fn puerto(&self) -> u16 {
        self.puerto
    }

    /// Cierra de golpe todas las conexiones abiertas.
    pub fn cortar(&self) {
        for enchufe in self.conexiones.lock().unwrap().drain(..) {
            let _ = enchufe.shutdown(std::net::Shutdown::Both);
        }
    }
}

impl Drop for Servidor {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_secs(2));
        }
    }
}

struct Canal {
    entrada: Option<mpsc::UnboundedSender<Vec<u8>>>,
    proceso: Option<AbortHandle>,
}

struct Cliente {
    opciones: Arc<Opciones>,
    /// Carpeta que va delante del PATH de los comandos.
    ruta_extra: Option<std::path::PathBuf>,
    canales: HashMap<ChannelId, Canal>,
}

fn misma_llave(a: &str, b: &str) -> bool {
    let partes = |t: &str| t.split_whitespace().take(2).map(str::to_owned).collect::<Vec<_>>();
    partes(a) == partes(b)
}

impl server::Handler for Cliente {
    type Error = russh::Error;

    async fn auth_password(&mut self, _usuario: &str, clave: &str) -> Result<Auth, Self::Error> {
        if !self.opciones.solo_teclado && self.opciones.clave.as_deref() == Some(clave) {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _usuario: &str,
        _submetodos: &str,
        respuesta: Option<server::Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        if !self.opciones.solo_teclado {
            return Ok(Auth::reject());
        }
        match respuesta {
            None => Ok(Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Password: ".into(), false)].into(),
            }),
            Some(mut respuesta) => {
                let dada = respuesta.next().map(|b| String::from_utf8_lossy(&b).into_owned());
                if dada.is_some() && dada == self.opciones.clave { Ok(Auth::Accept) } else { Ok(Auth::reject()) }
            }
        }
    }

    async fn auth_publickey(
        &mut self,
        _usuario: &str,
        llave: server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        let ofrecida = llave.public_key.to_openssh().unwrap_or_default();
        match &self.opciones.llave_publica {
            Some(aceptada) if misma_llave(aceptada, &ofrecida) => Ok(Auth::Accept),
            _ => Ok(Auth::reject()),
        }
    }

    async fn channel_open_session(
        &mut self,
        canal: Channel<Msg>,
        respuesta: server::ChannelOpenHandle,
        _sesion: &mut Session,
    ) -> Result<(), Self::Error> {
        self.canales.insert(canal.id(), Canal { entrada: None, proceso: None });
        respuesta.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        canal: ChannelId,
        datos: &[u8],
        sesion: &mut Session,
    ) -> Result<(), Self::Error> {
        self.lanzar(canal, String::from_utf8_lossy(datos).into_owned(), sesion)
    }

    /// El subsistema `sftp` es el `sftp-server` del sistema, si está.
    async fn subsystem_request(
        &mut self,
        canal: ChannelId,
        nombre: &str,
        sesion: &mut Session,
    ) -> Result<(), Self::Error> {
        match (nombre, sftp_server()) {
            ("sftp", Some(programa)) => self.lanzar(canal, format!("exec {programa}"), sesion),
            _ => {
                sesion.channel_failure(canal)?;
                Ok(())
            }
        }
    }
    async fn data(&mut self, canal: ChannelId, datos: &[u8], _sesion: &mut Session) -> Result<(), Self::Error> {
        if let Some(Some(entrada)) = self.canales.get(&canal).map(|c| &c.entrada) {
            let _ = entrada.send(datos.to_vec());
        }
        Ok(())
    }

    async fn channel_eof(&mut self, canal: ChannelId, _sesion: &mut Session) -> Result<(), Self::Error> {
        if let Some(c) = self.canales.get_mut(&canal) {
            c.entrada = None;
        }
        Ok(())
    }

    async fn channel_close(&mut self, canal: ChannelId, _sesion: &mut Session) -> Result<(), Self::Error> {
        if let Some(c) = self.canales.remove(&canal)
            && let Some(proceso) = c.proceso
        {
            proceso.abort();
        }
        Ok(())
    }
}

impl Cliente {
    /// Corre `comando` con `sh` y lo conecta al canal.
    fn lanzar(&mut self, canal: ChannelId, comando: String, sesion: &mut Session) -> Result<(), russh::Error> {
        let (envio, mut recibo) = mpsc::unbounded_channel::<Vec<u8>>();
        let asa = sesion.handle();
        let ruta_extra = self.ruta_extra.clone();
        sesion.channel_success(canal)?;
        let tarea = tokio::spawn(async move {
            let mut orden = tokio::process::Command::new("sh");
            if let Some(extra) = ruta_extra {
                let actual = std::env::var("PATH").unwrap_or_default();
                orden.env("PATH", format!("{}:{actual}", extra.display()));
            }
            let hijo = orden
                .arg("-c")
                .arg(&comando)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .spawn();
            let Ok(mut hijo) = hijo else {
                let _ = asa.exit_status_request(canal, 127).await;
                let _ = asa.close(canal).await;
                return;
            };
            let mut entrada = hijo.stdin.take().expect("stdin");
            let mut salida = hijo.stdout.take().expect("stdout");
            let mut errores = hijo.stderr.take().expect("stderr");
            let escribir = async move {
                while let Some(bloque) = recibo.recv().await {
                    if entrada.write_all(&bloque).await.is_err() {
                        break;
                    }
                }
                drop(entrada);
            };
            let asa_salida = asa.clone();
            let leer_salida = async move {
                let mut bloque = vec![0u8; 8192];
                while let Ok(n) = salida.read(&mut bloque).await {
                    if n == 0 || asa_salida.data(canal, bloque[..n].to_vec()).await.is_err() {
                        break;
                    }
                }
            };
            let asa_errores = asa.clone();
            let leer_errores = async move {
                let mut bloque = vec![0u8; 8192];
                while let Ok(n) = errores.read(&mut bloque).await {
                    if n == 0 || asa_errores.extended_data(canal, 1, bloque[..n].to_vec()).await.is_err() {
                        break;
                    }
                }
            };
            let escritor = tokio::spawn(escribir);
            tokio::join!(leer_salida, leer_errores);
            escritor.abort();
            let codigo = match hijo.wait().await {
                Ok(estado) => estado.code().unwrap_or(255) as u32,
                Err(_) => 255,
            };
            let _ = asa.exit_status_request(canal, codigo).await;
            let _ = asa.eof(canal).await;
            let _ = asa.close(canal).await;
        });
        if let Some(c) = self.canales.get_mut(&canal) {
            c.entrada = Some(envio);
            c.proceso = Some(tarea.abort_handle());
        }
        Ok(())
    }
}

/// Dónde está el servidor de SFTP de OpenSSH en este sistema.
pub fn sftp_server() -> Option<&'static str> {
    ["/usr/lib/openssh/sftp-server", "/usr/libexec/sftp-server", "/usr/libexec/openssh/sftp-server", "/usr/lib/ssh/sftp-server"]
        .into_iter()
        .find(|ruta| std::path::Path::new(ruta).exists())
}

impl Drop for Cliente {
    fn drop(&mut self) {
        for (_, c) in self.canales.drain() {
            if let Some(proceso) = c.proceso {
                proceso.abort();
            }
        }
    }
}
