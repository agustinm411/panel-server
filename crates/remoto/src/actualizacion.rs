//! Actualizar contenedores: saber si hay una versión nueva y aplicarla.
//!
//! Un contenedor no se puede cambiar de imagen: hay que crear otro igual
//! con la imagen nueva. Cómo se hace depende de dónde salió:
//!
//! - De un proyecto Compose: Compose sabe recrearlo (`up -d` del servicio).
//!   Si el servicio tiene `build:`, la imagen se reconstruye en vez de
//!   descargarse.
//! - De un `docker run`: hay que volver a armar su `docker run` a partir de
//!   lo que dice `docker inspect` (ver `recrear::argumentos_crear`).
//!
//! Para saber si hay versión nueva sin descargar nada se compara el digest
//! con el que el servidor descargó la imagen (sus RepoDigests) con el que
//! el registro tiene ahora para esa etiqueta. Las imágenes de Docker Hub se
//! consultan desde este equipo; las de otros registros, desde el servidor
//! con `docker buildx imagetools`, que usa las credenciales que allí haya.
//!
//! Este módulo arma los comandos y lee las respuestas; cuándo ejecutarlos
//! lo decide `operaciones::contenedores`.

use std::collections::{BTreeSet, HashMap};

use nucleo::contenedores::{Motor, partir_imagen};
use nucleo::shell::citar;
use serde_json::Value;

use crate::docker_hub::{ErrorHub, Hub, repositorio_hub};

pub mod recrear;
pub mod yaml;

pub const TIEMPO_INSPECCION: u64 = 60;
/// Una consulta al registro por imagen, una detrás de otra.
pub const TIEMPO_REGISTROS: u64 = 300;
pub const TIEMPO_LEER: u64 = 60;
pub const TIEMPO_COMPOSE: u64 = 120;
/// Descargar o construir una imagen grande lleva minutos.
pub const TIEMPO_DESCARGA: u64 = 1800;
/// Detener (hasta 10 s), crear, arrancar y esperar a ver que siga en marcha.
pub const TIEMPO_RECREAR: u64 = 300;

pub(crate) const MARCA: &str = "@@contenedor-ssh@@";

// ---- Lectura de JSON al modo de Python ----

/// Tiene algo: ni nulo, ni falso, ni cero, ni vacío.
pub(crate) fn cierto(valor: &Value) -> bool {
    match valor {
        Value::Null => false,
        Value::Bool(valor) => *valor,
        Value::Number(numero) => numero.as_f64() != Some(0.0),
        Value::String(texto) => !texto.is_empty(),
        Value::Array(lista) => !lista.is_empty(),
        Value::Object(mapa) => !mapa.is_empty(),
    }
}

/// El texto de una clave; vacío si no está o no es texto.
pub(crate) fn texto<'a>(valor: &'a Value, clave: &str) -> &'a str {
    valor[clave].as_str().unwrap_or_default()
}

/// Los elementos de una lista; ninguno si no está o no es una lista.
pub(crate) fn lista<'a>(valor: &'a Value, clave: &str) -> &'a [Value] {
    valor[clave].as_array().map(Vec::as_slice).unwrap_or_default()
}

/// Los pares de un objeto, ordenados por clave.
pub(crate) fn pares<'a>(valor: &'a Value, clave: &str) -> Vec<(&'a str, &'a Value)> {
    let mut pares: Vec<_> =
        valor[clave].as_object().map(|mapa| mapa.iter().map(|(k, v)| (k.as_str(), v)).collect()).unwrap_or_default();
    pares.sort_by_key(|(clave, _)| *clave);
    pares
}

/// Un valor suelto escrito como lo escribiría Python con `str()`.
pub(crate) fn suelto(valor: &Value) -> String {
    match valor {
        Value::String(texto) => texto.clone(),
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        otro => otro.to_string(),
    }
}

// ---- Referencias a imágenes ----

/// Lo que el contenedor tiene como imagen (`nginx:1.27`, `app@sha256:…`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Referencia {
    pub texto: String,
    pub nombre: String,
    pub etiqueta: String,
    /// Fijada por digest: esa versión no cambia nunca.
    pub fijada: bool,
    /// Solo se sabe el ID de la imagen.
    pub por_id: bool,
}

fn es_id(texto: &str) -> bool {
    let hex = texto.strip_prefix("sha256:").unwrap_or(texto);
    (12..=64).contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn referencia(texto: &str) -> Referencia {
    let texto = texto.trim();
    let nueva = |nombre: String, etiqueta: String, fijada, por_id| Referencia { texto: texto.to_string(), nombre, etiqueta, fijada, por_id };
    if es_id(texto) {
        return nueva(String::new(), String::new(), false, true);
    }
    if let Some((nombre, _)) = texto.split_once('@') {
        return nueva(partir_imagen(nombre).0, String::new(), true, false);
    }
    let (nombre, etiqueta) = partir_imagen(texto);
    nueva(nombre, if etiqueta.is_empty() { "latest".into() } else { etiqueta }, false, false)
}

pub fn con_etiqueta(referencia: &Referencia, etiqueta: &str) -> String {
    format!("{}:{etiqueta}", referencia.nombre)
}

/// El mismo nombre de repositorio se escribe de varias formas: `nginx`,
/// `library/nginx` y `docker.io/library/nginx` son la misma.
pub fn repo_normal(nombre: &str) -> String {
    let mut nombre = nombre.trim().to_lowercase();
    for prefijo in ["docker.io/", "index.docker.io/"] {
        if let Some(resto) = nombre.strip_prefix(prefijo) {
            nombre = resto.to_string();
        }
    }
    match nombre.strip_prefix("library/") {
        Some(resto) if !resto.contains('/') => resto.to_string(),
        _ => nombre,
    }
}

pub fn clave_ref(nombre: &str, etiqueta: &str) -> String {
    format!("{}:{}", repo_normal(nombre), if etiqueta.is_empty() { "latest" } else { etiqueta })
}

/// De dónde sale una imagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fuente {
    /// Imagen oficial de Docker Hub (un nombre sin «/»).
    Oficial,
    Hub,
    /// Otro registro.
    Registro,
}

pub fn fuente(referencia: &Referencia) -> Fuente {
    if repositorio_hub(&referencia.nombre).is_none() {
        Fuente::Registro
    } else if repo_normal(&referencia.nombre).contains('/') {
        Fuente::Hub
    } else {
        Fuente::Oficial
    }
}

// ---- Inspección ----

fn citados(textos: &[String]) -> String {
    textos.iter().map(|texto| citar(texto)).collect::<Vec<_>>().join(" ")
}

pub fn cmd_inspeccionar(motor: &Motor, ids: &[String]) -> String {
    format!("{} inspect --type container {}", citar(&motor.binario), citados(ids))
}

/// Las que no existen dan error, pero las demás salen igual.
pub fn cmd_inspeccionar_imagenes(motor: &Motor, refs: &[String]) -> String {
    format!("{} image inspect {}", citar(&motor.binario), citados(refs))
}

/// La lista que devuelve `docker inspect`; vacía si no se entiende.
pub fn leer_json(salida: &str) -> Vec<Value> {
    match serde_json::from_str(if salida.trim().is_empty() { "[]" } else { salida }) {
        Ok(Value::Array(lista)) => lista,
        _ => Vec::new(),
    }
}

/// Las imágenes inspeccionadas por su ID y por cada una de sus etiquetas.
pub fn indexar_imagenes(imagenes: &[Value]) -> HashMap<String, Value> {
    let mut indice = HashMap::new();
    for imagen in imagenes {
        indice.insert(texto(imagen, "Id").to_string(), imagen.clone());
        for etiqueta in lista(imagen, "RepoTags").iter().filter_map(Value::as_str) {
            let (nombre, tag) = partir_imagen(etiqueta);
            indice.insert(clave_ref(&nombre, &tag), imagen.clone());
        }
    }
    indice
}

fn imagen_configurada(contenedor: &Value) -> Referencia {
    referencia(texto(&contenedor["Config"], "Image"))
}

/// Las imágenes de los contenedores: la de su etiqueta y la que usan.
pub fn refs_a_inspeccionar(contenedores: &[Value]) -> Vec<String> {
    let mut refs = BTreeSet::new();
    for contenedor in contenedores {
        let referencia = imagen_configurada(contenedor);
        if !referencia.por_id && !referencia.fijada {
            refs.insert(referencia.texto);
        }
        refs.insert(texto(contenedor, "Image").to_string());
    }
    refs.into_iter().filter(|r| !r.is_empty()).collect()
}

/// Lo que se sabe de la imagen de un contenedor.
#[derive(Debug, Clone, PartialEq)]
pub struct Analisis {
    pub referencia: Referencia,
    /// La imagen que usa el contenedor.
    pub imagen_contenedor: Option<Value>,
    /// La imagen que el servidor tiene ahora con esa etiqueta.
    pub imagen_etiqueta: Option<Value>,
    /// Los digests con los que el servidor descargó la imagen.
    pub propios: BTreeSet<String>,
}

/// Los digests con los que el servidor descargó la imagen de ese repo.
pub fn digests_propios(imagen: Option<&Value>, nombre: &str) -> BTreeSet<String> {
    let Some(imagen) = imagen.filter(|imagen| cierto(imagen)) else {
        return BTreeSet::new();
    };
    lista(imagen, "RepoDigests")
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|entrada| entrada.split_once('@'))
        .filter(|(repo, digest)| !digest.is_empty() && repo_normal(repo) == repo_normal(nombre))
        .map(|(_, digest)| digest.to_string())
        .collect()
}

pub fn analizar(contenedor: &Value, indice: &HashMap<String, Value>) -> Analisis {
    let referencia = imagen_configurada(contenedor);
    let imagen_contenedor = indice.get(texto(contenedor, "Image")).cloned();
    let imagen_etiqueta = (!referencia.por_id && !referencia.fijada)
        .then(|| indice.get(&clave_ref(&referencia.nombre, &referencia.etiqueta)).cloned())
        .flatten();
    let base = imagen_etiqueta.as_ref().filter(|imagen| cierto(imagen)).or(imagen_contenedor.as_ref());
    let propios = digests_propios(base, &referencia.nombre);
    Analisis { referencia, imagen_contenedor, imagen_etiqueta, propios }
}

/// La referencia que hay que preguntar al registro, si hace falta.
pub fn consulta_remota(analisis: &Analisis) -> Option<String> {
    let referencia = &analisis.referencia;
    (!referencia.por_id && !referencia.fijada && !analisis.propios.is_empty())
        .then(|| con_etiqueta(referencia, &referencia.etiqueta))
}

// ---- Estado ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    AlDia,
    Disponible,
    Pendiente,
    Local,
    Fijada,
    Desconocido,
}

impl Estado {
    pub fn texto(self) -> &'static str {
        match self {
            Estado::AlDia => "Al día",
            Estado::Disponible => "Hay actualización",
            Estado::Pendiente => "Descargada, falta aplicarla",
            Estado::Local => "Imagen local",
            Estado::Fijada => "Fijada por digest",
            Estado::Desconocido => "No se puede comprobar",
        }
    }

    pub fn detalle(self) -> &'static str {
        match self {
            Estado::AlDia => "El registro no tiene una versión más nueva de esta etiqueta.",
            Estado::Disponible => "El registro tiene una versión más nueva de esta etiqueta.",
            Estado::Pendiente => {
                "El servidor ya tiene una versión más nueva de la imagen, pero el contenedor sigue usando la anterior."
            }
            Estado::Local => {
                "La imagen se construyó en el servidor: no hay un registro con el que comparar. Se sabrá al reconstruirla."
            }
            Estado::Fijada => "El contenedor usa una versión exacta de la imagen (por digest): esa versión no cambia nunca.",
            Estado::Desconocido => "No se pudo consultar el registro; se sabrá al actualizar.",
        }
    }
}

/// Lo que un registro contestó sobre una etiqueta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnRegistro {
    /// Los digests que tiene ahora.
    Digests(BTreeSet<String>),
    /// Docker Hub dice que una imagen oficial (un nombre sin «/») no
    /// existe. Las oficiales son públicas, así que es una imagen construida
    /// en el servidor. Hace falta saberlo así porque con el almacén de
    /// containerd las imágenes construidas también tienen digest.
    NoExiste,
}

/// Lo que contestaron los registros, por referencia.
pub type Remotos = HashMap<String, EnRegistro>;

/// La imagen se construyó en el servidor (no está en un registro).
pub fn es_local(analisis: &Analisis, remotos: &Remotos) -> bool {
    analisis.propios.is_empty()
        || consulta_remota(analisis).and_then(|consulta| remotos.get(&consulta)) == Some(&EnRegistro::NoExiste)
}

/// El estado de actualización de un contenedor. `remoto` es lo que el
/// registro tiene ahora para la etiqueta; nada si no se pudo consultar o no
/// hacía falta.
pub fn estado(analisis: &Analisis, remoto: Option<&EnRegistro>) -> Estado {
    let referencia = &analisis.referencia;
    if referencia.por_id {
        return Estado::Desconocido;
    }
    if referencia.fijada {
        return Estado::Fijada;
    }
    let pendiente = match (&analisis.imagen_etiqueta, &analisis.imagen_contenedor) {
        (Some(etiqueta), Some(contenedor)) => etiqueta.get("Id") != contenedor.get("Id"),
        _ => false,
    };
    let si_no_pendiente = |otro| if pendiente { Estado::Pendiente } else { otro };
    match remoto {
        _ if analisis.propios.is_empty() => si_no_pendiente(Estado::Local),
        Some(EnRegistro::NoExiste) => si_no_pendiente(Estado::Local),
        None => si_no_pendiente(Estado::Desconocido),
        Some(EnRegistro::Digests(digests)) if !digests.is_disjoint(&analisis.propios) => si_no_pendiente(Estado::AlDia),
        Some(EnRegistro::Digests(_)) => Estado::Disponible,
    }
}

/// Los digests de Docker Hub de cada referencia que se pudo consultar.
///
/// Las que no (privadas, de otro registro, sin internet) quedan fuera:
/// quien llama las pregunta al servidor. Las oficiales que no existen
/// quedan con `NoExiste`. Se consultan hasta cuatro a la vez.
pub fn consultar_hub(hub: &Hub, refs: &[String]) -> Remotos {
    let una = |texto: &String| {
        let referencia = referencia(texto);
        match hub.digests(&referencia.nombre, &referencia.etiqueta) {
            Ok(digests) if !digests.is_empty() => Some(EnRegistro::Digests(digests)),
            Err(ErrorHub::NoExiste) if fuente(&referencia) == Fuente::Oficial => Some(EnRegistro::NoExiste),
            _ => None,
        }
    };
    let en_hub: Vec<&String> = refs.iter().filter(|texto| repositorio_hub(&referencia(texto).nombre).is_some()).collect();
    let mut remotos = Remotos::new();
    for grupo in en_hub.chunks(4) {
        let respuestas: Vec<Option<EnRegistro>> = std::thread::scope(|hilos| {
            let pedidos: Vec<_> = grupo.iter().map(|texto| hilos.spawn(|| una(texto))).collect();
            pedidos.into_iter().map(|pedido| pedido.join().unwrap_or(None)).collect()
        });
        for (texto, respuesta) in grupo.iter().zip(respuestas) {
            if let Some(respuesta) = respuesta {
                remotos.insert((*texto).clone(), respuesta);
            }
        }
    }
    remotos
}

/// Pregunta al registro por cada imagen, sin descargarla.
pub fn cmd_consultar_registros(motor: &Motor, refs: &[String]) -> String {
    let guion = format!(
        "for r in \"$@\"; do echo \"{MARCA} $r\"; \"$0\" buildx imagetools inspect --format \"{{{{json .Manifest}}}}\" \"$r\" 2>&1; done; true"
    );
    format!("sh -c {} {} {}", citar(&guion), citar(&motor.binario), citados(refs))
}

/// Los digests de las referencias que el registro contestó.
pub fn leer_registros(salida: &str) -> Remotos {
    let mut encontrados = Remotos::new();
    for bloque in salida.split(&format!("{MARCA} ")).skip(1) {
        let (referencia, resto) = bloque.split_once('\n').unwrap_or((bloque, ""));
        let Ok(manifiesto) = serde_json::from_str::<Value>(resto) else {
            continue;
        };
        let digests: BTreeSet<String> = std::iter::once(&manifiesto["digest"])
            .chain(lista(&manifiesto, "manifests").iter().map(|m| &m["digest"]))
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        if !digests.is_empty() {
            encontrados.insert(referencia.trim().to_string(), EnRegistro::Digests(digests));
        }
    }
    encontrados
}

// ---- Origen del contenedor ----

/// De dónde salió un contenedor: de un proyecto Compose o de un `docker run`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Origen {
    pub compose: bool,
    pub proyecto: String,
    pub servicio: String,
    pub archivos: Vec<String>,
    pub carpeta: String,
}

const ET_PROYECTO: &str = "com.docker.compose.project";
const ET_SERVICIO: &str = "com.docker.compose.service";
const ET_ARCHIVOS: &str = "com.docker.compose.project.config_files";
const ET_CARPETA: &str = "com.docker.compose.project.working_dir";

pub fn origen(contenedor: &Value) -> Origen {
    let etiquetas = &contenedor["Config"]["Labels"];
    let (proyecto, servicio) = (texto(etiquetas, ET_PROYECTO), texto(etiquetas, ET_SERVICIO));
    if proyecto.is_empty() || servicio.is_empty() {
        return Origen::default();
    }
    Origen {
        compose: true,
        proyecto: proyecto.to_string(),
        servicio: servicio.to_string(),
        archivos: texto(etiquetas, ET_ARCHIVOS).split(',').filter(|a| !a.is_empty()).map(str::to_string).collect(),
        carpeta: texto(etiquetas, ET_CARPETA).to_string(),
    }
}

pub fn nombre_contenedor(contenedor: &Value) -> String {
    texto(contenedor, "Name").trim_start_matches('/').to_string()
}

// ---- Docker Compose ----

fn compose(motor: &Motor, origen: &Origen) -> String {
    let mut partes = vec![citar(&motor.binario), "compose".into(), "-p".into(), citar(&origen.proyecto)];
    if !origen.carpeta.is_empty() {
        partes.extend(["--project-directory".into(), citar(&origen.carpeta)]);
    }
    for archivo in &origen.archivos {
        partes.extend(["-f".into(), citar(archivo)]);
    }
    partes.join(" ")
}

pub fn cmd_compose_config(motor: &Motor, origen: &Origen) -> String {
    format!("{} config --format json", compose(motor, origen))
}

pub fn cmd_compose_pull(motor: &Motor, origen: &Origen) -> String {
    format!("{} pull {}", compose(motor, origen), citar(&origen.servicio))
}

pub fn cmd_compose_build(motor: &Motor, origen: &Origen) -> String {
    format!("{} build --pull {}", compose(motor, origen), citar(&origen.servicio))
}

pub fn cmd_compose_up(motor: &Motor, origen: &Origen, forzar: bool) -> String {
    format!("{} up -d --no-deps {}{}", compose(motor, origen), if forzar { "--force-recreate " } else { "" }, citar(&origen.servicio))
}

/// El servicio tal como lo entiende Compose, si está.
pub fn servicio_config(salida: &str, servicio: &str) -> Option<Value> {
    let datos: Value = serde_json::from_str(salida).ok()?;
    datos["services"].get(servicio).filter(|valor| !valor.is_null()).cloned()
}

pub fn cmd_leer(ruta: &str) -> String {
    format!("LC_ALL=C cat -- {}", citar(ruta))
}

/// Guarda una copia en `.bak` y escribe lo que llegue por la entrada.
///
/// `cat >` en vez de mover un archivo nuevo encima: así se conservan el
/// propietario y los permisos del original.
pub fn cmd_reemplazar(ruta: &str) -> String {
    let (archivo, copia) = (citar(ruta), citar(&format!("{ruta}.bak")));
    format!("LC_ALL=C sh -c {}", citar(&format!("cp -p -- {archivo} {copia} && cat > {archivo}")))
}

pub fn cmd_restaurar(ruta: &str) -> String {
    let (archivo, copia) = (citar(ruta), citar(&format!("{ruta}.bak")));
    format!("LC_ALL=C sh -c {}", citar(&format!("cat -- {copia} > {archivo}")))
}

// ---- Imágenes ----

pub fn cmd_descargar(motor: &Motor, imagen: &str) -> String {
    format!("{} pull {}", citar(&motor.binario), citar(imagen))
}

pub fn cmd_construir(motor: &Motor, imagen: &str, dockerfile: &str, contexto: &str) -> String {
    format!("{} build --pull -t {} -f {} -- {}", citar(&motor.binario), citar(imagen), citar(dockerfile), citar(contexto))
}

/// Las capas y la configuración de una imagen inspeccionada.
///
/// Con el almacén de containerd, construir dos veces lo mismo da dos IDs
/// distintos (cambian los metadatos de procedencia), aunque la imagen sea
/// idéntica. Si coinciden capas y configuración, no hay nada que actualizar.
pub fn huella(imagen: &Value) -> String {
    Value::Array(vec![imagen["RootFS"]["Layers"].clone(), imagen["Config"].clone()]).to_string()
}

/// Sin `-f`: si otro contenedor la usa, Docker se niega y lo dice.
pub fn cmd_eliminar_imagen(motor: &Motor, id: &str) -> String {
    format!("{} image rm {}", citar(&motor.binario), citar(id))
}

/// `nginx:1.26 (abc123…)`, para mostrar la imagen anterior.
pub fn describir_imagen(imagen: Option<&Value>) -> String {
    let Some(imagen) = imagen.filter(|imagen| cierto(imagen)) else {
        return String::new();
    };
    let corto: String = texto(imagen, "Id").replace("sha256:", "").chars().take(12).collect();
    let etiquetas: Vec<&str> = lista(imagen, "RepoTags").iter().filter_map(Value::as_str).collect();
    if etiquetas.is_empty() { corto } else { format!("{} ({corto})", etiquetas.join(", ")) }
}

#[cfg(test)]
mod tests;
