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
}

pub struct Servidor {
    runtime: Option<tokio::runtime::Runtime>,
    puerto: u16,
    conexiones: Arc<Mutex<Vec<std::net::TcpStream>>>,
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
        let escucha = std::net::TcpListener::bind(("127.0.0.1", puerto)).expect("puerto de prueba");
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
                tokio::spawn(async move {
                    if opciones.mudo {
                        let _flujo = flujo;
                        std::future::pending::<()>().await;
                        return;
                    }
                    let cliente = Cliente { opciones, canales: HashMap::new() };
                    if let Ok(sesion) = server::run_stream(config, flujo, cliente).await {
                        let _ = sesion.await;
                    }
                });
            }
        });
        Servidor { runtime: Some(runtime), puerto, conexiones }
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
    canales: HashMap<ChannelId, Canal>,
}

fn misma_llave(a: &str, b: &str) -> bool {
    let partes = |t: &str| t.split_whitespace().take(2).map(str::to_owned).collect::<Vec<_>>();
    partes(a) == partes(b)
}

impl server::Handler for Cliente {
    type Error = russh::Error;

    async fn auth_password(&mut self, _usuario: &str, clave: &str) -> Result<Auth, Self::Error> {
        if self.opciones.clave.as_deref() == Some(clave) {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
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
        let comando = String::from_utf8_lossy(datos).into_owned();
        let (envio, mut recibo) = mpsc::unbounded_channel::<Vec<u8>>();
        let asa = sesion.handle();
        sesion.channel_success(canal)?;
        let tarea = tokio::spawn(async move {
            let hijo = tokio::process::Command::new("sh")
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

impl Drop for Cliente {
    fn drop(&mut self) {
        for (_, c) in self.canales.drain() {
            if let Some(proceso) = c.proceso {
                proceso.abort();
            }
        }
    }
}
