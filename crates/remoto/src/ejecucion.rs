//! Correr un comando en el servidor: normal, en vivo (línea a línea) y
//! binario. Un canal de sesión por comando.

use std::cell::RefCell;
use std::io::{Read, Write};
use std::time::Duration;

use nucleo::ResultadoComando;
use nucleo::comando::{BLOQUE_LECTURA, CorteLineas, TIEMPO_COMANDO};
use russh::ChannelMsg;
use tokio::time::Instant;

use crate::cancelacion::Cancelacion;
use crate::conexion::Conexion;
use crate::error::ErrorRemoto;

/// Cuánto se espera el código de salida de un comando que cerró su
/// entrada antes de leerla toda.
const ESPERA_TRAS_ENVIO_FALLIDO: Duration = Duration::from_secs(5);
/// Cuánto se espera a que la conexión se dé por cerrada antes de decidir
/// que el fallo fue de otra cosa.
const ESPERA_CIERRE: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, PartialEq)]
enum Flujo {
    Salida,
    Errores,
}

/// Recibe cada bloque que llega; si devuelve error, el comando se corta.
type AlRecibir<'a> = dyn FnMut(Flujo, &[u8]) -> Result<(), String> + 'a;

/// Cómo terminó mal el canal, antes de traducirlo para quien llama.
enum Corte {
    Cancelada,
    Tiempo,
    /// Falló el canal o la conexión.
    Canal(String),
    /// Falló algo de este lado (leer la entrada, escribir la salida).
    Local(String),
}

struct Pedido<'a, 'b> {
    comando: &'a str,
    /// Texto que va primero por la entrada del comando.
    previo: Option<&'a str>,
    /// Datos que van después del texto.
    entrada: Option<&'a mut (dyn Read + 'b)>,
    tiempo: Option<u64>,
    cancelacion: Option<&'a Cancelacion>,
}

async fn cancelado(cancelacion: Option<&Cancelacion>) {
    match cancelacion {
        Some(cancelacion) => cancelacion.esperar().await,
        None => std::future::pending().await,
    }
}

impl Conexion {
    /// Abre un canal, corre el comando y entrega cada bloque recibido a
    /// `al_recibir`. `al_enviar` recibe cuántos bytes de `entrada` se
    /// mandaron con cada bloque. Devuelve el código de salida.
    async fn canal(
        &self,
        pedido: Pedido<'_, '_>,
        al_recibir: &mut AlRecibir<'_>,
        al_enviar: &dyn Fn(u64),
    ) -> Result<i32, Corte> {
        let Pedido {
            comando,
            previo,
            entrada,
            tiempo,
            cancelacion,
        } = pedido;
        let tiempo = tiempo.map(Duration::from_secs);
        let canal = tokio::select! {
            biased;
            _ = cancelado(cancelacion) => return Err(Corte::Cancelada),
            abierto = tokio::time::timeout(Duration::from_secs(TIEMPO_COMANDO), self.sesion.channel_open_session()) => {
                match abierto {
                    Ok(Ok(canal)) => canal,
                    Ok(Err(error)) => return Err(Corte::Canal(format!("Fallo al abrir la sesión remota: {error}"))),
                    Err(_) => return Err(Corte::Canal("Fallo al abrir la sesión remota: no hubo respuesta".into())),
                }
            }
        };
        let (mut lectura, escritura) = canal.split();
        let resultado = async {
            escritura
                .exec(true, comando)
                .await
                .map_err(|e| Corte::Canal(format!("Fallo al ejecutar el comando: {e}")))?;

            // La última vez que hubo movimiento, en un sentido o en el otro.
            let ultimo = RefCell::new(Instant::now());
            let envio = async {
                if let Some(previo) = previo.filter(|p| !p.is_empty()) {
                    escritura.data_bytes(previo.as_bytes().to_vec()).await.map_err(|e| Corte::Canal(e.to_string()))?;
                }
                if let Some(entrada) = entrada {
                    let mut bloque = vec![0u8; BLOQUE_LECTURA];
                    loop {
                        let n = entrada.read(&mut bloque).map_err(|e| Corte::Local(e.to_string()))?;
                        if n == 0 {
                            break;
                        }
                        escritura.data_bytes(bloque[..n].to_vec()).await.map_err(|e| Corte::Canal(e.to_string()))?;
                        *ultimo.borrow_mut() = Instant::now();
                        al_enviar(n as u64);
                    }
                }
                let _ = escritura.eof().await;
                Ok::<(), Corte>(())
            };
            tokio::pin!(envio);
            let mut enviando = true;
            // Si el envío falló, hasta cuándo se espera lo que diga el comando.
            let mut limite_envio: Option<(Instant, String)> = None;
            let mut estado: Option<i32> = None;

            loop {
                let limite_silencio = tiempo.map(|t| *ultimo.borrow() + t);
                tokio::select! {
                    biased;
                    _ = cancelado(cancelacion) => return Err(Corte::Cancelada),
                    enviado = &mut envio, if enviando => {
                        enviando = false;
                        match enviado {
                            Ok(()) => {}
                            Err(Corte::Canal(mensaje)) => {
                                // El comando puede terminar sin leer toda la
                                // entrada (un cliente SQL que se detiene en el
                                // primer error): lo que importa es lo que dijo.
                                limite_envio = Some((Instant::now() + ESPERA_TRAS_ENVIO_FALLIDO, mensaje));
                            }
                            Err(otro) => return Err(otro),
                        }
                    }
                    mensaje = lectura.wait() => {
                        *ultimo.borrow_mut() = Instant::now();
                        match mensaje {
                            Some(ChannelMsg::Data { data }) => {
                                al_recibir(Flujo::Salida, &data).map_err(Corte::Local)?;
                            }
                            Some(ChannelMsg::ExtendedData { data, ext: 1 }) => {
                                al_recibir(Flujo::Errores, &data).map_err(Corte::Local)?;
                            }
                            Some(ChannelMsg::ExitStatus { exit_status }) => estado = Some(exit_status as i32),
                            Some(ChannelMsg::ExitSignal { .. }) => estado = estado.or(Some(-1)),
                            Some(ChannelMsg::Close) | None => break,
                            Some(_) => {}
                        }
                    }
                    _ = async { tokio::time::sleep_until(limite_envio.as_ref().map(|l| l.0).unwrap_or_else(Instant::now)).await },
                        if limite_envio.is_some() && estado.is_none() => {
                        return Err(Corte::Canal(limite_envio.take().map(|l| l.1).unwrap_or_default()));
                    }
                    _ = async { tokio::time::sleep_until(limite_silencio.unwrap_or_else(Instant::now)).await },
                        if limite_silencio.is_some() => {
                        // Pudo haber movimiento de envío mientras se dormía.
                        if tiempo.is_some_and(|t| *ultimo.borrow() + t <= Instant::now()) {
                            return Err(Corte::Tiempo);
                        }
                    }
                }
            }
            estado.ok_or_else(|| Corte::Canal("el canal se cerró sin código de salida".into()))
        }
        .await;
        let _ = tokio::time::timeout(Duration::from_secs(2), escritura.close()).await;
        resultado
    }

    /// Espera un momento a que la conexión se dé por cerrada.
    async fn se_cerro(&self) -> bool {
        let limite = Instant::now() + ESPERA_CIERRE;
        while Instant::now() < limite {
            if !self.activa() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        !self.activa()
    }

    /// Corre el pedido y traduce el fallo. `sin_respuesta` arma el texto
    /// cuando se pasa el tiempo.
    fn correr_canal(
        &self,
        pedido: Pedido<'_, '_>,
        sin_respuesta: fn(u64) -> String,
        al_recibir: &mut AlRecibir<'_>,
        al_enviar: &dyn Fn(u64),
    ) -> Result<i32, ErrorRemoto> {
        let cancelacion = pedido.cancelacion;
        let tiempo = pedido.tiempo;
        let pedida = || cancelacion.is_some_and(Cancelacion::cancelada);
        if pedida() {
            return Err(ErrorRemoto::Cancelada);
        }
        if !self.activa() {
            return Err(ErrorRemoto::ConexionPerdida);
        }
        self.runtime.block_on(async {
            let resultado = self.canal(pedido, al_recibir, al_enviar).await;
            // La cancelación pedida gana sobre cualquier otro desenlace.
            if pedida() {
                return Err(ErrorRemoto::Cancelada);
            }
            match resultado {
                Ok(estado) => Ok(estado),
                Err(Corte::Cancelada) => Err(ErrorRemoto::Cancelada),
                Err(Corte::Tiempo) => Err(ErrorRemoto::Otro(sin_respuesta(tiempo.unwrap_or(0)))),
                Err(Corte::Local(mensaje)) => Err(ErrorRemoto::Otro(mensaje)),
                Err(Corte::Canal(mensaje)) => {
                    if self.se_cerro().await {
                        Err(ErrorRemoto::ConexionPerdida)
                    } else if mensaje.starts_with("Fallo al ") {
                        Err(ErrorRemoto::Otro(mensaje))
                    } else {
                        Err(ErrorRemoto::Otro(format!(
                            "Fallo al ejecutar el comando: {mensaje}"
                        )))
                    }
                }
            }
        })
    }

    /// Corre un comando y devuelve su salida, sus errores y su estado.
    /// `tiempo` son los segundos que puede estar sin dar nada.
    pub(crate) fn ejecutar(
        &self,
        comando: &str,
        entrada: Option<&str>,
        tiempo: Option<u64>,
    ) -> Result<ResultadoComando, ErrorRemoto> {
        let mut salida: Vec<u8> = Vec::new();
        let mut errores: Vec<u8> = Vec::new();
        let estado = self.correr_canal(
            Pedido {
                comando,
                previo: entrada,
                entrada: None,
                tiempo,
                cancelacion: None,
            },
            |t| format!("El comando superó el tiempo límite de {t}s"),
            &mut |flujo, datos| {
                match flujo {
                    Flujo::Salida => salida.extend_from_slice(datos),
                    Flujo::Errores => errores.extend_from_slice(datos),
                }
                Ok(())
            },
            &|_| {},
        )?;
        Ok(ResultadoComando {
            stdout: String::from_utf8_lossy(&salida).into_owned(),
            stderr: String::from_utf8_lossy(&errores).into_owned(),
            estado,
        })
    }

    /// Corre un comando entregando cada línea en cuanto llega, con la
    /// salida y los errores mezclados. El resultado trae en `stdout` las
    /// últimas `recordadas` líneas. `tiempo` es el máximo sin recibir
    /// nada, no la duración total.
    pub(crate) fn ejecutar_en_vivo(
        &self,
        comando: &str,
        entrada: Option<&str>,
        tiempo: Option<u64>,
        recordadas: usize,
        cancelacion: Option<&Cancelacion>,
        al_llegar: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        let mut corte = CorteLineas::nuevo(recordadas);
        let resultado = self.correr_canal(
            Pedido {
                comando,
                previo: entrada,
                entrada: None,
                tiempo,
                cancelacion,
            },
            |t| format!("El comando estuvo {t}s sin dar señales de vida"),
            &mut |_, datos| {
                for linea in corte.agregar(datos) {
                    al_llegar(&linea);
                }
                Ok(())
            },
            &|_| {},
        );
        let estado = resultado?;
        if let Some(linea) = corte.terminar() {
            al_llegar(&linea);
        }
        Ok(ResultadoComando {
            stdout: corte.ultimas(),
            stderr: String::new(),
            estado,
        })
    }

    /// Corre un comando pasando datos sin convertirlos a texto: `previo`
    /// y luego `entrada` van a su entrada, y lo que devuelva se escribe en
    /// `salida`. `al_avanzar` recibe los bytes movidos hasta el momento
    /// (enviados más recibidos). El resultado trae solo los errores.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ejecutar_binario(
        &self,
        comando: &str,
        previo: Option<&str>,
        entrada: Option<&mut (dyn Read + '_)>,
        mut salida: Option<&mut dyn Write>,
        tiempo: Option<u64>,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        let avance = RefCell::new((0u64, al_avanzar));
        let sumar = |bytes: u64| {
            let mut avance = avance.borrow_mut();
            avance.0 += bytes;
            let hechos = avance.0;
            (avance.1)(hechos);
        };
        let mut errores: Vec<u8> = Vec::new();
        let estado = self.correr_canal(
            Pedido {
                comando,
                previo,
                entrada,
                tiempo,
                cancelacion,
            },
            |t| format!("El comando estuvo {t}s sin dar señales de vida"),
            &mut |flujo, datos| {
                match flujo {
                    Flujo::Salida => {
                        if let Some(salida) = salida.as_mut() {
                            salida.write_all(datos).map_err(|e| e.to_string())?;
                        }
                        sumar(datos.len() as u64);
                    }
                    Flujo::Errores => errores.extend_from_slice(datos),
                }
                Ok(())
            },
            &sumar,
        )?;
        if let Some(salida) = salida.as_mut() {
            salida
                .flush()
                .map_err(|e| ErrorRemoto::Otro(e.to_string()))?;
        }
        Ok(ResultadoComando {
            stdout: String::new(),
            stderr: String::from_utf8_lossy(&errores).into_owned(),
            estado,
        })
    }
}

/// Puertas para las pruebas de integración, que no ven lo interno.
#[cfg(feature = "pruebas")]
#[doc(hidden)]
impl Conexion {
    pub fn prueba_ejecutar(
        &self,
        comando: &str,
        entrada: Option<&str>,
        tiempo: Option<u64>,
    ) -> Result<ResultadoComando, ErrorRemoto> {
        self.ejecutar(comando, entrada, tiempo)
    }

    pub fn prueba_ejecutar_en_vivo(
        &self,
        comando: &str,
        entrada: Option<&str>,
        tiempo: Option<u64>,
        recordadas: usize,
        cancelacion: Option<&Cancelacion>,
        al_llegar: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        self.ejecutar_en_vivo(comando, entrada, tiempo, recordadas, cancelacion, al_llegar)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prueba_ejecutar_binario(
        &self,
        comando: &str,
        previo: Option<&str>,
        entrada: Option<&mut (dyn Read + '_)>,
        salida: Option<&mut dyn Write>,
        tiempo: Option<u64>,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        self.ejecutar_binario(
            comando,
            previo,
            entrada,
            salida,
            tiempo,
            cancelacion,
            al_avanzar,
        )
    }
}
