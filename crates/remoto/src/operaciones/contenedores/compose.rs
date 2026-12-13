//! Lo que el asistente de Compose le pide al servidor y a Docker Hub.

use nucleo::contenedores::{self as logica, Motor, Sugerencias, TIEMPO_ESCRIBIR, TIEMPO_LISTA, TIEMPO_VALIDAR, YA_EXISTE, partir_imagen};

use super::{docker, error_motor, exigir};
use crate::docker_hub::{ErrorHub, Hub, repositorio_hub};
use crate::operaciones::{ErrorOperacion, Remoto};

/// Lo que se puede sugerir en los campos del asistente.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Asistente {
    /// Las imágenes, redes y volúmenes del servidor.
    pub servidor: Sugerencias,
    /// Las imágenes oficiales de Docker; vacía si no se pudo obtener.
    pub oficiales: Vec<String>,
    pub nombres_imagen: Vec<String>,
    /// Lo que no se pudo consultar. Sin sugerencias funciona igual.
    pub aviso: String,
}

/// Primero las imágenes que ya están en el servidor, después las oficiales.
pub fn nombres_imagen(locales: &[String], oficiales: &[String]) -> Vec<String> {
    let mut lista: Vec<String> = Vec::new();
    for nombre in locales.iter().map(|imagen| partir_imagen(imagen).0).chain(oficiales.iter().cloned()) {
        if !lista.contains(&nombre) {
            lista.push(nombre);
        }
    }
    lista
}

pub fn asistente(r: &dyn Remoto, hub: &Hub, motor: &Motor) -> Result<Asistente, ErrorOperacion> {
    exigir(r, motor)?;
    // Mientras se consulta el servidor, en paralelo se pide la lista de
    // imágenes oficiales.
    let (resultado, oficiales) = std::thread::scope(|hilos| {
        let pedido = hilos.spawn(|| hub.imagenes_oficiales().ok());
        let resultado = docker(r, &logica::cmd_sugerencias(motor), TIEMPO_LISTA, None, logica::sin_permiso);
        (resultado, pedido.join().unwrap_or(None))
    });
    let resultado = resultado?;
    let servidor = if resultado.ok() { logica::leer_sugerencias(&resultado.stdout) } else { Sugerencias::default() };
    let aviso = logica::aviso_asistente(resultado.ok(), oficiales.is_some());
    let oficiales = oficiales.unwrap_or_default();
    let nombres_imagen = nombres_imagen(&servidor.imagenes, &oficiales);
    Ok(Asistente { servidor, oficiales, nombres_imagen, aviso })
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Versiones {
    pub versiones: Vec<String>,
    pub aviso: String,
}

/// Las versiones de una imagen: las del servidor y las de Docker Hub.
pub fn versiones(hub: &Hub, imagenes: &[String], oficiales: &[String], nombre: &str) -> Versiones {
    let nombre = partir_imagen(nombre).0;
    let locales: Vec<String> = imagenes
        .iter()
        .map(|imagen| partir_imagen(imagen))
        .filter(|(n, etiqueta)| *n == nombre && !etiqueta.is_empty())
        .map(|(_, etiqueta)| etiqueta)
        .collect();
    // Un nombre suelto como "mi-app" solo está en Docker Hub si es una
    // imagen oficial; si no, es una imagen local del servidor.
    let suelto_no_oficial = !nombre.contains('/') && !oficiales.is_empty() && !oficiales.contains(&nombre);
    if nombre.is_empty() || repositorio_hub(&nombre).is_none() || suelto_no_oficial {
        return Versiones { versiones: locales, aviso: String::new() };
    }
    let en_hub = match hub.etiquetas(&nombre) {
        Ok(lista) => lista,
        // La imagen no está en Docker Hub; no es un fallo.
        Err(ErrorHub::NoExiste) => Vec::new(),
        Err(_) => {
            return Versiones {
                versiones: locales,
                aviso: "No se pudo consultar Docker Hub; escriba la versión si la conoce.".to_owned(),
            };
        }
    };
    let aviso = if en_hub.is_empty() { "Docker Hub no tiene versiones de esta imagen." } else { "" }.to_owned();
    let mut lista = locales;
    for version in en_hub {
        if !lista.contains(&version) {
            lista.push(version);
        }
    }
    Versiones { versiones: lista, aviso }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Guardado {
    /// El archivo ya existe y no se pidió pisarlo: no se tocó.
    YaExiste,
    /// Se guardó en esa ruta.
    Hecho(String),
}

/// Escribe el archivo Compose. El texto va por la entrada del comando.
pub fn guardar_compose(r: &dyn Remoto, motor: &Motor, ruta: &str, yaml: &str, sobrescribir: bool) -> Result<Guardado, ErrorOperacion> {
    exigir(r, motor)?;
    let ruta = ruta.trim();
    let resultado =
        docker(r, &logica::cmd_escribir(ruta, sobrescribir), TIEMPO_ESCRIBIR, Some(yaml), logica::sin_permiso_archivo)?;
    if resultado.estado == YA_EXISTE {
        return Ok(Guardado::YaExiste);
    }
    if !resultado.ok() {
        return Err(error_motor(&format!("No se pudo guardar {ruta}"), &resultado));
    }
    Ok(Guardado::Hecho(ruta.to_owned()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validacion {
    pub valido: bool,
    /// El servidor no tiene el plugin compose: no se pudo validar.
    pub sin_compose: bool,
    pub mensaje: String,
}

/// `docker compose config`: dice si Compose entiende el archivo.
pub fn validar_compose(r: &dyn Remoto, motor: &Motor, ruta: &str) -> Result<Validacion, ErrorOperacion> {
    exigir(r, motor)?;
    let ruta = ruta.trim();
    let resultado = docker(r, &logica::cmd_validar(motor, ruta), TIEMPO_VALIDAR, None, logica::sin_permiso_compose)?;
    if resultado.ok() {
        return Ok(Validacion {
            valido: true,
            sin_compose: false,
            mensaje: format!("Archivo guardado en {ruta} y validado por Docker Compose."),
        });
    }
    if logica::falta_compose(&resultado) {
        return Ok(Validacion {
            valido: false,
            sin_compose: true,
            mensaje: format!(
                "Archivo guardado en {ruta}. No se pudo validar: el servidor no tiene el plugin compose de Docker."
            ),
        });
    }
    let dicho = resultado.mensaje();
    Ok(Validacion {
        valido: false,
        sin_compose: false,
        mensaje: format!(
            "El archivo se guardó en {ruta}, pero Docker Compose dice:\n\n{}",
            if dicho.is_empty() { "El comando terminó con un error." } else { &dicho }
        ),
    })
}
