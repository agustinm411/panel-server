//! Imágenes oficiales de Docker y sus versiones, desde las fuentes oficiales.
//!
//! Se consulta desde este equipo, no desde el servidor: así no hace falta
//! que el servidor tenga curl ni salida a estas direcciones. Es lo único
//! que el programa pide a internet, y solo envía nombres de imágenes.
//!
//! La lista de imágenes oficiales sale del repositorio donde Docker las
//! define, docker-library/official-images: su carpeta `library/` tiene un
//! archivo por cada imagen oficial mantenida. La API de Docker Hub también
//! lista las oficiales, pero sin iniciar sesión no deja pasar de las
//! primeras 100, y además incluye las retiradas.
//!
//! Las versiones (etiquetas) de una imagen sí salen de Docker Hub. Sin
//! sesión solo se puede leer la primera página, que son las 100 etiquetas
//! más recientes: para elegir una versión es lo que interesa.
//!
//! Todo queda guardado en memoria: cada cosa se pide una sola vez. Los
//! digests de una etiqueta sirven para saber si salió una versión nueva,
//! así que se guardan solo unos minutos. Las funciones bloquean: se llaman
//! desde hilos de trabajo, nunca desde el de la interfaz.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

const URL_OFICIALES: &str = "https://api.github.com/repos/docker-library/official-images/contents/library";
const URL_HUB: &str = "https://hub.docker.com";
/// Segundos que se espera una respuesta.
pub const TIEMPO: u64 = 15;
const AGENTE: &str = "cliente-ssh";

/// Lo que dura un digest guardado: comprobar dos veces seguidas no vuelve
/// a preguntar, pero una versión publicada hace un rato sí se ve.
const DURACION_DIGESTS: Duration = Duration::from_secs(5 * 60);
/// Las etiquetas cambian poco, pero sin vencimiento una versión publicada
/// después de arrancar no aparecería nunca.
const DURACION_ETIQUETAS: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorHub {
    /// La etiqueta no existe, o la imagen es privada.
    NoExiste,
    /// No es una imagen de Docker Hub.
    OtroRegistro(String),
    /// No se pudo consultar, o la respuesta no se entiende.
    Fallo(String),
}

impl std::fmt::Display for ErrorHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ErrorHub::NoExiste => write!(f, "no existe"),
            ErrorHub::OtroRegistro(nombre) => write!(f, "{nombre} no es una imagen de Docker Hub"),
            ErrorHub::Fallo(mensaje) => write!(f, "{mensaje}"),
        }
    }
}

/// Lo que dura el recuerdo de que un servicio no contestó: comprobar
/// veinte imágenes con internet caído espera una vez, no veinte.
const DURACION_CAIDO: Duration = Duration::from_secs(60);
/// Lo que se dice mientras dura ese recuerdo.
pub const SIN_RESPUESTA: &str = "el servicio no contestó hace un momento; se volverá a intentar en un minuto";

#[derive(Default)]
struct Guardado {
    /// Cuándo dejó de contestar cada servicio (por el comienzo de su
    /// dirección).
    caidos: HashMap<String, Instant>,
    oficiales: Option<Vec<String>>,
    etiquetas: HashMap<String, (Instant, Vec<String>)>,
    digests: HashMap<(String, String), (Instant, BTreeSet<String>)>,
}

pub struct Hub {
    url_oficiales: String,
    url_hub: String,
    agente: ureq::Agent,
    guardado: Mutex<Guardado>,
}

/// Etiquetas que no son versiones: firmas y metadatos que algunos
/// repositorios publican junto a las imágenes.
fn es_ruido(etiqueta: &str) -> bool {
    etiqueta.starts_with("sha256-")
        || [".sig", ".att", ".sbom", "-metadata"].iter().any(|final_| etiqueta.ends_with(final_))
}

/// El texto listo para ir en una dirección; `barra` deja pasar las «/».
fn para_url(texto: &str, barra: bool) -> String {
    let mut salida = String::new();
    for byte in texto.bytes() {
        if byte.is_ascii_alphanumeric() || b"_.-~".contains(&byte) || (barra && byte == b'/') {
            salida.push(byte as char);
        } else {
            salida.push_str(&format!("%{byte:02X}"));
        }
    }
    salida
}

/// El servicio de una dirección: esquema y equipo, sin la ruta.
fn servicio_de(url: &str) -> String {
    let desde = url.find("://").map_or(0, |i| i + 3);
    let hasta = url[desde..].find('/').map_or(url.len(), |i| desde + i);
    url[..hasta].to_owned()
}

/// El repositorio de Docker Hub de una imagen, o nada si es de otro registro.
///
/// `nginx` es `library/nginx`; `usuario/app` queda igual; `ghcr.io/org/app`
/// o `registro:5000/app` no están en Docker Hub.
pub fn repositorio_hub(nombre: &str) -> Option<String> {
    let mut partes: Vec<&str> = nombre.split('/').collect();
    if partes.len() > 1 && (partes[0].contains('.') || partes[0].contains(':') || partes[0] == "localhost") {
        if !matches!(partes[0], "docker.io" | "index.docker.io") {
            return None;
        }
        partes.remove(0);
    }
    match partes.len() {
        1 => Some(format!("library/{}", partes[0])),
        2 => Some(partes.join("/")),
        _ => None,
    }
}

impl Hub {
    /// El que consulta las direcciones reales; uno solo para todo el programa.
    pub fn global() -> &'static Hub {
        static HUB: OnceLock<Hub> = OnceLock::new();
        HUB.get_or_init(|| Hub::con_bases(URL_OFICIALES, URL_HUB))
    }

    /// Con otras direcciones, para las pruebas.
    pub fn con_bases(url_oficiales: &str, url_hub: &str) -> Hub {
        Hub::con_tiempo(url_oficiales, url_hub, Duration::from_secs(TIEMPO))
    }

    fn con_tiempo(url_oficiales: &str, url_hub: &str, tiempo: Duration) -> Hub {
        // El proveedor de rustls es `ring`, el mismo que usa russh: no pide
        // herramientas de C ni añade licencias. Rustls lo marca obsoleto
        // por no tener algoritmos poscuánticos, que estas consultas de
        // datos públicos no necesitan.
        #[allow(deprecated)]
        let proveedor = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(proveedor))
            .build();
        let agente = ureq::Agent::config_builder()
            .timeout_global(Some(tiempo))
            .user_agent(AGENTE)
            .tls_config(tls)
            .build()
            .into();
        Hub { url_oficiales: url_oficiales.to_string(), url_hub: url_hub.to_string(), agente, guardado: Mutex::default() }
    }

    fn guardado(&self) -> std::sync::MutexGuard<'_, Guardado> {
        self.guardado.lock().unwrap_or_else(|envenenado| envenenado.into_inner())
    }

    fn leer_json(&self, url: &str) -> Result<Value, ErrorHub> {
        let servicio = servicio_de(url);
        if self.guardado().caidos.get(&servicio).is_some_and(|cuando| cuando.elapsed() < DURACION_CAIDO) {
            return Err(ErrorHub::Fallo(SIN_RESPUESTA.to_owned()));
        }
        let mut respuesta = match self.agente.get(url).header("Accept", "application/json").call() {
            Ok(respuesta) => respuesta,
            Err(ureq::Error::StatusCode(404)) => return Err(ErrorHub::NoExiste),
            // Contestó, aunque sea con un error: no está caído.
            Err(error @ ureq::Error::StatusCode(_)) => return Err(ErrorHub::Fallo(error.to_string())),
            Err(error) => {
                self.guardado().caidos.insert(servicio, Instant::now());
                return Err(ErrorHub::Fallo(error.to_string()));
            }
        };
        self.guardado().caidos.remove(&servicio);
        let texto = respuesta.body_mut().read_to_string().map_err(|error| ErrorHub::Fallo(error.to_string()))?;
        serde_json::from_str(&texto).map_err(|error| ErrorHub::Fallo(error.to_string()))
    }

    /// Los nombres de las imágenes oficiales, en orden alfabético.
    pub fn imagenes_oficiales(&self) -> Result<Vec<String>, ErrorHub> {
        if let Some(nombres) = &self.guardado().oficiales {
            return Ok(nombres.clone());
        }
        let entradas = self.leer_json(&self.url_oficiales)?;
        let entradas = entradas.as_array().ok_or_else(|| ErrorHub::Fallo("la lista de imágenes no es una lista".into()))?;
        let mut nombres: Vec<String> = entradas
            .iter()
            .filter(|entrada| entrada["type"] == "file")
            .filter_map(|entrada| entrada["name"].as_str())
            .filter(|nombre| !nombre.starts_with('.'))
            .map(str::to_string)
            .collect();
        nombres.sort();
        self.guardado().oficiales = Some(nombres.clone());
        Ok(nombres)
    }

    /// Las etiquetas más recientes de una imagen de Docker Hub, «latest»
    /// la primera. Vacía si la imagen no es de Docker Hub.
    pub fn etiquetas(&self, nombre: &str) -> Result<Vec<String>, ErrorHub> {
        let Some(repositorio) = repositorio_hub(nombre) else {
            return Ok(Vec::new());
        };
        if let Some((cuando, lista)) = self.guardado().etiquetas.get(&repositorio)
            && cuando.elapsed() < DURACION_ETIQUETAS
        {
            return Ok(lista.clone());
        }
        let datos =
            self.leer_json(&format!("{}/v2/repositories/{}/tags?page_size=100", self.url_hub, para_url(&repositorio, true)))?;
        let mut lista: Vec<String> = datos["results"]
            .as_array()
            .map(|resultados| resultados.iter().filter_map(|r| r["name"].as_str()).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .filter(|etiqueta| !es_ruido(etiqueta))
            .map(str::to_string)
            .collect();
        // «latest» primero: es la que se propone si no se elige otra.
        if let Some(lugar) = lista.iter().position(|etiqueta| etiqueta == "latest") {
            let ultima = lista.remove(lugar);
            lista.insert(0, ultima);
        }
        self.guardado().etiquetas.insert(repositorio, (Instant::now(), lista.clone()));
        Ok(lista)
    }

    /// Los digests que Docker Hub tiene ahora para `nombre:etiqueta`.
    ///
    /// Una imagen para varias arquitecturas tiene el digest de su índice y
    /// uno por arquitectura; se devuelven todos, porque el servidor puede
    /// haber guardado cualquiera de ellos.
    pub fn digests(&self, nombre: &str, etiqueta: &str) -> Result<BTreeSet<String>, ErrorHub> {
        let repositorio = repositorio_hub(nombre).ok_or_else(|| ErrorHub::OtroRegistro(nombre.to_string()))?;
        let clave = (repositorio.clone(), etiqueta.to_string());
        if let Some((cuando, encontrados)) = self.guardado().digests.get(&clave)
            && cuando.elapsed() < DURACION_DIGESTS
        {
            return Ok(encontrados.clone());
        }
        let datos = self.leer_json(&format!(
            "{}/v2/repositories/{}/tags/{}",
            self.url_hub,
            para_url(&repositorio, true),
            para_url(etiqueta, false)
        ))?;
        let imagenes = datos["images"].as_array().map(Vec::as_slice).unwrap_or_default();
        let encontrados: BTreeSet<String> = std::iter::once(&datos["digest"])
            .chain(imagenes.iter().map(|imagen| &imagen["digest"]))
            .filter_map(Value::as_str)
            .filter(|digest| !digest.is_empty())
            .map(str::to_string)
            .collect();
        let mut guardado = self.guardado();
        guardado.digests.retain(|_, (cuando, _)| cuando.elapsed() < DURACION_DIGESTS);
        guardado.digests.insert(clave, (Instant::now(), encontrados.clone()));
        Ok(encontrados)
    }
}

#[cfg(test)]
mod tests;
