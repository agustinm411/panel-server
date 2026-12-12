//! Administración de discos: lo que se le pide al servidor y cómo leerlo.
//!
//! La lista sale de un solo comando, con un marcador antes de cada parte,
//! como la información del sistema:
//!
//! - `lsblk -P`: discos, particiones, sistemas de archivos y dónde están
//!   montados. Se usa el formato de pares y no `-J` porque el JSON llegó
//!   recién en util-linux 2.27; la jerarquía se arma con PKNAME.
//! - `/sys/class/block/*/partition`: número, inicio y tamaño de cada
//!   partición, para saber cuánto espacio libre queda detrás.
//! - `df`: el uso de lo montado.
//! - `/etc/fstab`: qué se monta al arrancar.
//! - Qué herramientas hay (growpart, resize2fs, xfs_growfs…).
//!
//! Las operaciones son cinco: reconocer cambios (que el kernel vuelva a
//! leer el tamaño de los discos después de agrandarlos en la consola de la
//! nube), ampliar (partición y sistema de archivos, solo hacia arriba),
//! montar y desmontar, con su línea de `/etc/fstab` si se pide, y formatear
//! (un disco o una partición que nadie usa, fuera del disco del sistema).
//!
//! La interfaz solo dice qué dispositivo se eligió y con qué opciones. Todo
//! se vuelve a comprobar contra una lectura recién hecha antes de ejecutar,
//! y los comandos se arman aquí, con cada valor entre comillas.

pub mod fstab;
pub mod lectura;
pub mod planes;
#[cfg(test)]
mod pruebas;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_planes;

use std::collections::{BTreeSet, HashMap, HashSet};

use lectura::{Dispositivo, Particion, Uso};

use crate::listado::tamano_bytes;
use crate::marcadores;

pub const TIEMPO: u64 = 30;
pub const TIEMPO_RECONOCER: u64 = 60;
pub const TIEMPO_AMPLIAR: u64 = 60 * 60;

const SECTOR: u64 = 512;

/// Menos que esto detrás de una partición no se cuenta como espacio libre:
/// la alineación y la copia de la tabla GPT al final siempre dejan un poco.
const UMBRAL_LIBRE: u64 = 16 * 1024 * 1024;

/// Sectores que la copia de la tabla GPT ocupa al final del disco. En MBR
/// no existe, pero 17 KB de diferencia no cambian nada.
const FINAL_GPT: u64 = 34;

pub const HERRAMIENTAS: [&str; 12] = [
    "growpart",
    "resize2fs",
    "e2fsck",
    "xfs_growfs",
    "btrfs",
    "fuser",
    "findmnt",
    "wipefs",
    "mkfs.ext4",
    "mkfs.xfs",
    "mkfs.btrfs",
    "mkfs.vfat",
];

/// Lo que, aunque nadie lo esté usando ahora, guarda datos de otro sistema
/// (un grupo de LVM, un RAID): formatearlo rompe más que ese dispositivo.
const NO_FORMATEABLES: [(&str, &str); 4] = [
    ("LVM2_member", "Es parte de un grupo de LVM: no se formatea desde aquí."),
    ("crypto_LUKS", "Está cifrado con LUKS: no se formatea desde aquí."),
    ("linux_raid_member", "Es parte de un RAID: no se formatea desde aquí."),
    ("zfs_member", "Es parte de un pool de ZFS: no se formatea desde aquí."),
];

/// Más chico que esto no es un disco de datos: suele ser la partición
/// extendida de MBR (1 KB) o la de arranque de BIOS (1 MB).
const MINIMO_FORMATEAR: u64 = 16 * 1024 * 1024;

pub(crate) const EXT: [&str; 3] = ["ext2", "ext3", "ext4"];
const AMPLIABLES: [&str; 5] = ["ext2", "ext3", "ext4", "xfs", "btrfs"];

/// Lo que tiene un «sistema de archivos» según lsblk pero no se monta como
/// carpeta.
const NO_MONTABLES: [(&str, &str); 5] = [
    ("swap", "Es espacio de intercambio (swap): no se monta como carpeta."),
    ("LVM2_member", "Es parte de un grupo de LVM: se montan sus volúmenes, no el disco."),
    ("crypto_LUKS", "Está cifrado con LUKS: hay que abrirlo antes de montarlo."),
    ("linux_raid_member", "Es parte de un RAID: se monta el RAID, no el disco."),
    ("zfs_member", "Es parte de un pool de ZFS: lo monta ZFS."),
];

/// Carpetas del sistema: no se monta nada encima ni se desmontan.
const SISTEMA: [&str; 14] = [
    "/bin", "/boot", "/dev", "/etc", "/lib", "/lib32", "/lib64", "/libx32", "/proc", "/root", "/run", "/sbin",
    "/sys", "/usr",
];
const SISTEMA_EXACTO: [&str; 2] = ["/", "/var"];

/// `-e 1,7,11`: sin discos en RAM, loops (los snaps de Ubuntu llenan la
/// lista) ni lectoras de CD.
pub const COMANDO: &str = concat!(
    "echo '==LSBLK=='; ",
    "LC_ALL=C lsblk -P -b -e 1,7,11 ",
    "-o NAME,KNAME,PKNAME,TYPE,SIZE,FSTYPE,MOUNTPOINT,LABEL,UUID,RO 2>&1; ",
    "echo '==PARTICIONES=='; ",
    "for p in /sys/class/block/*/partition; do d=${p%/partition}; ",
    "echo \"${d##*/} $(cat \"$p\") $(cat \"$d/start\") $(cat \"$d/size\")\"; ",
    "done 2>/dev/null; ",
    "echo '==DF=='; LC_ALL=C df -P -k 2>/dev/null; ",
    "echo '==FSTAB=='; cat /etc/fstab 2>/dev/null; ",
    "echo '==HERRAMIENTAS=='; ",
    "for h in growpart resize2fs e2fsck xfs_growfs btrfs fuser findmnt wipefs mkfs.ext4 mkfs.xfs mkfs.btrfs ",
    "mkfs.vfat; do ",
    "PATH=\"$PATH:/usr/sbin:/sbin\" command -v \"$h\" >/dev/null 2>&1 ",
    "&& echo \"$h\"; done; ",
    "exit 0"
);

/// Que el kernel vuelva a preguntar el tamaño de cada disco SCSI (los de
/// GCP en casi todas las máquinas), busque discos nuevos y, en las máquinas
/// con NVMe (C3, N4…), vuelva a leer los namespaces. Cada línea dice lo que
/// hizo.
pub const RECONOCER: &str = concat!(
    "for f in /sys/class/block/*/device/rescan; do ",
    "[ -e \"$f\" ] || continue; n=${f#/sys/class/block/}; n=${n%%/*}; ",
    "echo 1 > \"$f\" 2>/dev/null && echo \"Releído el tamaño de $n\"; done; ",
    "for f in /sys/class/scsi_host/host*/scan; do ",
    "[ -e \"$f\" ] || continue; ",
    "echo '- - -' > \"$f\" 2>/dev/null; done; ",
    "echo 'Buscados discos nuevos'; ",
    "for f in /sys/class/nvme/nvme*/rescan_controller; do ",
    "[ -e \"$f\" ] || continue; n=${f#/sys/class/nvme/}; n=${n%%/*}; ",
    "echo 1 > \"$f\" 2>/dev/null && echo \"Releído el controlador $n\"; done; ",
    "if command -v udevadm >/dev/null 2>&1; then ",
    "udevadm settle --timeout=15; fi; ",
    "exit 0"
);

pub fn aviso_contenedor(nombre: &str) -> String {
    format!(
        "Está dentro del contenedor {nombre}. Los discos son del servidor anfitrión: salga del contenedor para \
         administrarlos."
    )
}

// --- Filas --------------------------------------------------------------------

/// Lo que se puede hacer con un dispositivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accion {
    Ampliar,
    Montar,
    Desmontar,
    Formatear,
}

impl Accion {
    pub const TODAS: [Accion; 4] = [Accion::Ampliar, Accion::Montar, Accion::Desmontar, Accion::Formatear];

    /// El verbo, para «No se puede …».
    pub fn verbo(self) -> &'static str {
        match self {
            Accion::Ampliar => "ampliar",
            Accion::Montar => "montar",
            Accion::Desmontar => "desmontar",
            Accion::Formatear => "formatear",
        }
    }
}

/// Por qué no se puede cada acción; `None` si se puede.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Acciones {
    pub ampliar: Option<String>,
    pub montar: Option<String>,
    pub desmontar: Option<String>,
    pub formatear: Option<String>,
}

impl Acciones {
    pub fn motivo(&self, accion: Accion) -> Option<&str> {
        match accion {
            Accion::Ampliar => self.ampliar.as_deref(),
            Accion::Montar => self.montar.as_deref(),
            Accion::Desmontar => self.desmontar.as_deref(),
            Accion::Formatear => self.formatear.as_deref(),
        }
    }
}

/// Un disco, una partición o un volumen, con lo que se puede hacer con él.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fila {
    /// El nombre que le da el kernel (`sda1`): identifica a la fila.
    pub id: String,
    pub nombre: String,
    pub ruta: String,
    /// `disk`, `part`, `lvm`…
    pub tipo: String,
    /// El `id` del dispositivo que lo contiene, o vacío.
    pub padre: String,
    pub nivel: usize,
    pub tamano: u64,
    pub tamano_texto: String,
    pub fs: String,
    /// Dónde está montado, o vacío.
    pub punto: String,
    pub etiqueta: String,
    pub uuid: String,
    pub solo_lectura: bool,
    /// El número de partición dentro de su disco.
    pub particion: Option<u64>,
    pub uso: String,
    /// Bytes libres detrás, hasta la partición siguiente o el fin del disco.
    pub libre: u64,
    pub libre_texto: String,
    /// Cuántos dispositivos tiene encima.
    pub hijos: usize,
    pub en_fstab: bool,
    pub acciones: Acciones,
}

/// Una ruta POSIX sin `.`, `..` ni barras repetidas. A diferencia de
/// `posixpath.normpath`, dos barras al principio también se juntan: `//etc`
/// es `/etc`.
pub(crate) fn normalizar(ruta: &str) -> String {
    let absoluta = ruta.starts_with('/');
    let mut partes: Vec<&str> = Vec::new();
    for parte in ruta.split('/') {
        match parte {
            "" | "." => {}
            ".." => {
                if partes.last().is_some_and(|ultima| *ultima != "..") {
                    partes.pop();
                } else if !absoluta {
                    partes.push("..");
                }
            }
            otra => partes.push(otra),
        }
    }
    let cuerpo = partes.join("/");
    match (absoluta, cuerpo.is_empty()) {
        (true, _) => format!("/{cuerpo}"),
        (false, true) => ".".to_owned(),
        (false, false) => cuerpo,
    }
}

/// Si el punto de montaje es una carpeta del sistema o está dentro de una.
pub fn es_del_sistema(punto: &str) -> bool {
    let punto = normalizar(punto);
    SISTEMA_EXACTO.contains(&punto.as_str())
        || SISTEMA.iter().any(|s| punto == *s || punto.strip_prefix(s).is_some_and(|resto| resto.starts_with('/')))
}

/// `{kname: bytes libres detrás}` de cada partición y de cada disco.
fn libre_de_particiones(dispositivos: &[Dispositivo], particiones: &HashMap<String, Particion>) -> HashMap<String, u64> {
    let mut por_disco: HashMap<&str, Vec<(u64, u64, &str)>> = HashMap::new();
    for (kname, (_, inicio, tamano)) in particiones {
        let padre = dispositivos.iter().find(|d| d.kname == *kname).map_or("", |d| d.pkname.as_str());
        por_disco.entry(padre).or_default().push((*inicio, inicio.saturating_add(*tamano), kname.as_str()));
    }

    let mut libre: HashMap<String, u64> = HashMap::new();
    for disco in dispositivos {
        let Some(tramos) = por_disco.get_mut(disco.kname.as_str()) else {
            continue;
        };
        tramos.sort();
        let sectores = lectura::entero(&disco.size) / SECTOR;
        let fin_util = sectores.saturating_sub(FINAL_GPT);
        for (i, (_, fin, kname)) in tramos.iter().enumerate() {
            let siguiente = tramos.get(i + 1).map_or(fin_util, |t| t.0);
            libre.insert((*kname).to_owned(), siguiente.saturating_sub(*fin) * SECTOR);
        }
        let ultimo_fin = tramos.last().map_or(0, |t| t.1);
        libre.insert(disco.kname.clone(), fin_util.saturating_sub(ultimo_fin) * SECTOR);
    }
    libre.into_iter().map(|(k, v)| (k, if v >= UMBRAL_LIBRE { v } else { 0 })).collect()
}

fn texto_uso(uso: Option<&Uso>) -> String {
    match uso {
        Some((total, usado, _, porcentaje)) => {
            format!("{} de {} ({porcentaje})", tamano_bytes(*usado), tamano_bytes(*total))
        }
        None => String::new(),
    }
}

fn de_tabla(tabla: &[(&str, &'static str)], fs: &str) -> Option<&'static str> {
    tabla.iter().find(|(nombre, _)| *nombre == fs).map(|(_, motivo)| *motivo)
}

fn motivo_montar(fila: &Fila) -> Option<String> {
    if fila.hijos > 0 {
        return Some("Tiene particiones: elija una de ellas.".into());
    }
    if fila.fs.is_empty() {
        return Some("No tiene un sistema de archivos (está sin formatear).".into());
    }
    if let Some(motivo) = de_tabla(&NO_MONTABLES, &fila.fs) {
        return Some(motivo.into());
    }
    if !fila.punto.is_empty() {
        return Some(format!("Ya está montado en {}.", fila.punto));
    }
    None
}

fn motivo_desmontar(fila: &Fila) -> Option<String> {
    if fila.punto.is_empty() {
        return Some("No está montado.".into());
    }
    if fila.fs == "swap" || fila.punto == "[SWAP]" {
        return Some("Es espacio de intercambio (swap): no se desmonta.".into());
    }
    if es_del_sistema(&fila.punto) {
        return Some(format!("{} es parte del sistema: no se puede desmontar desde aquí.", fila.punto));
    }
    None
}

fn motivo_ampliar(fila: &Fila, tipo_padre: &str) -> Option<String> {
    if fila.hijos > 0 {
        return Some("Tiene particiones: elija la partición que quiere ampliar.".into());
    }
    if fila.fs.is_empty() {
        return Some("No tiene un sistema de archivos que ampliar.".into());
    }
    if fila.fs == "LVM2_member" {
        return Some("Es parte de un grupo de LVM: LVM no se amplía desde aquí.".into());
    }
    if !AMPLIABLES.contains(&fila.fs.as_str()) {
        return Some(format!("Un sistema de archivos {} no se amplía desde aquí.", fila.fs));
    }
    if fila.tipo != "part" && fila.tipo != "disk" {
        return Some("Solo se amplían particiones y discos enteros.".into());
    }
    if fila.tipo == "part" && tipo_padre != "disk" {
        return Some("La partición no está en un disco común.".into());
    }
    if (fila.fs == "xfs" || fila.fs == "btrfs") && fila.punto.is_empty() {
        return Some(format!("Un sistema {} solo se amplía montado: móntelo primero.", fila.fs));
    }
    None
}

/// `disco_del_sistema`: el disco de la fila (o ella misma) tiene montado
/// algo del sistema o swap.
fn motivo_formatear(fila: &Fila, disco_del_sistema: &str) -> Option<String> {
    if fila.hijos > 0 {
        return Some("Tiene particiones u otros dispositivos encima: elija una partición que nadie use.".into());
    }
    if fila.punto == "[SWAP]" || (fila.fs == "swap" && !fila.punto.is_empty()) {
        return Some("Es espacio de intercambio (swap) en uso.".into());
    }
    if !fila.punto.is_empty() {
        return Some(format!("Está montado en {}: desmóntelo primero.", fila.punto));
    }
    if fila.tipo != "part" && fila.tipo != "disk" {
        return Some("Solo se formatean discos enteros y particiones.".into());
    }
    if fila.solo_lectura {
        return Some("Es de solo lectura.".into());
    }
    if let Some(motivo) = de_tabla(&NO_FORMATEABLES, &fila.fs) {
        return Some(motivo.into());
    }
    if !disco_del_sistema.is_empty() {
        return Some(format!("Está en el disco del sistema (/dev/{disco_del_sistema}): no se formatea desde aquí."));
    }
    if fila.tamano < MINIMO_FORMATEAR {
        return Some("Es demasiado chico para formatearlo.".into());
    }
    None
}

/// El dispositivo del que cuelga `kname`, subiendo de padre en padre.
fn raiz<'a>(padres: &HashMap<&'a str, &'a str>, mut kname: &'a str) -> &'a str {
    let mut vistos = HashSet::new();
    while let Some(padre) = padres.get(kname).copied().filter(|p| !p.is_empty()) {
        if !vistos.insert(kname) {
            break;
        }
        kname = padre;
    }
    kname
}

/// `{kname: disco del sistema al que pertenece, o ""}`. Un disco es del
/// sistema si algo suyo está montado en una carpeta del sistema o es swap.
fn discos_del_sistema(dispositivos: &[Dispositivo]) -> HashMap<&str, &str> {
    let padres: HashMap<&str, &str> = dispositivos.iter().map(|d| (d.kname.as_str(), d.pkname.as_str())).collect();
    let del_sistema: HashSet<&str> = dispositivos
        .iter()
        .filter(|d| !d.mountpoint.is_empty() && (d.mountpoint == "[SWAP]" || es_del_sistema(&d.mountpoint)))
        .map(|d| raiz(&padres, d.kname.as_str()))
        .collect();
    dispositivos
        .iter()
        .map(|d| {
            let r = raiz(&padres, d.kname.as_str());
            (d.kname.as_str(), if del_sistema.contains(r) { r } else { "" })
        })
        .collect()
}

/// Las filas de la tabla, con lo que se puede hacer con cada una.
fn filas(partes: &HashMap<String, String>) -> Vec<Fila> {
    let parte = |clave: &str| partes.get(clave).map_or("", String::as_str);
    let dispositivos = lectura::leer_lsblk(parte("LSBLK"));
    let particiones = lectura::leer_particiones(parte("PARTICIONES"));
    let uso = lectura::leer_df(parte("DF"));
    let fstab = parte("FSTAB");
    let libre = libre_de_particiones(&dispositivos, &particiones);
    let sistema = discos_del_sistema(&dispositivos);

    let tipos: HashMap<&str, &str> = dispositivos.iter().map(|d| (d.kname.as_str(), d.tipo.as_str())).collect();
    let padres: HashMap<&str, &str> = dispositivos.iter().map(|d| (d.kname.as_str(), d.pkname.as_str())).collect();
    let mut hijos: HashMap<&str, usize> = HashMap::new();
    for d in dispositivos.iter().filter(|d| !d.pkname.is_empty()) {
        *hijos.entry(d.pkname.as_str()).or_default() += 1;
    }

    let mut resultado = Vec::new();
    let mut vistos = HashSet::new();
    for d in &dispositivos {
        // Un volumen sobre varios discos (RAID, LVM) sale una vez por padre.
        if !vistos.insert(d.kname.as_str()) {
            continue;
        }
        let mut nivel = 0;
        let mut padre = d.pkname.as_str();
        while !padre.is_empty() && nivel < 5 {
            nivel += 1;
            padre = padres.get(padre).copied().unwrap_or("");
        }
        let tamano = lectura::entero(&d.size);
        let libre_detras = libre.get(&d.kname).copied().unwrap_or(0);
        let mut fila = Fila {
            id: d.kname.clone(),
            nombre: if d.name.is_empty() { d.kname.clone() } else { d.name.clone() },
            ruta: format!("/dev/{}", d.kname),
            tipo: d.tipo.clone(),
            padre: d.pkname.clone(),
            nivel,
            tamano,
            tamano_texto: tamano_bytes(tamano),
            fs: d.fstype.clone(),
            punto: d.mountpoint.clone(),
            etiqueta: d.label.clone(),
            uuid: d.uuid.clone(),
            solo_lectura: matches!(d.ro.as_deref(), Some("1" | "true")),
            particion: particiones.get(&d.kname).map(|p| p.0),
            uso: if d.mountpoint.is_empty() { String::new() } else { texto_uso(uso.get(&d.mountpoint)) },
            libre: libre_detras,
            libre_texto: if libre_detras > 0 { tamano_bytes(libre_detras) } else { String::new() },
            hijos: hijos.get(d.kname.as_str()).copied().unwrap_or(0),
            en_fstab: false,
            acciones: Acciones::default(),
        };
        fila.en_fstab = fstab::en_fstab(fstab, &fila);
        fila.acciones = Acciones {
            ampliar: motivo_ampliar(&fila, tipos.get(fila.padre.as_str()).copied().unwrap_or("")),
            montar: motivo_montar(&fila),
            desmontar: motivo_desmontar(&fila),
            formatear: motivo_formatear(&fila, sistema.get(d.kname.as_str()).copied().unwrap_or("")),
        };
        resultado.push(fila);
    }
    resultado
}

/// Filas, fstab y herramientas de una lectura.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lectura {
    pub filas: Vec<Fila>,
    pub fstab: String,
    pub herramientas: BTreeSet<String>,
    /// `lsblk` no dio ningún dispositivo.
    pub lsblk_falla: bool,
    /// Lo que escribió `lsblk`, para decir por qué falló.
    pub lsblk: String,
}

/// Lee la salida de [`COMANDO`].
pub fn leer(salida: &str) -> Lectura {
    let partes = marcadores::partes(salida);
    let parte = |clave: &str| partes.get(clave).map_or("", String::as_str);
    let filas = filas(&partes);
    // Las partes llegan sin el salto final, y un fstab sin él deja pegada
    // la línea siguiente al escribirlo de vuelta.
    let mut fstab = parte("FSTAB").to_owned();
    if !fstab.is_empty() && !fstab.ends_with('\n') {
        fstab.push('\n');
    }
    Lectura {
        lsblk_falla: filas.is_empty(),
        filas,
        fstab,
        herramientas: lectura::leer_herramientas(parte("HERRAMIENTAS")),
        lsblk: parte("LSBLK").trim().to_owned(),
    }
}

pub fn buscar<'a>(lectura: &'a Lectura, identificador: &str) -> Result<&'a Fila, String> {
    lectura
        .filas
        .iter()
        .find(|fila| fila.id == identificador)
        .ok_or_else(|| format!("El dispositivo «{identificador}» ya no está. Actualice la lista."))
}

/// Falla, con el motivo, si la acción no se puede con esa fila.
pub fn exigir(fila: &Fila, accion: Accion) -> Result<(), String> {
    match fila.acciones.motivo(accion) {
        Some(motivo) => Err(motivo.to_owned()),
        None => Ok(()),
    }
}

// --- Reconocer cambios ---------------------------------------------------------

/// Lo que cambió entre dos listas de filas, en frases.
pub fn diferencias(antes: &[Fila], despues: &[Fila]) -> Vec<String> {
    let mut cambios = Vec::new();
    for fila in despues {
        match antes.iter().find(|v| v.id == fila.id) {
            None => cambios.push(format!("Nuevo: {} ({})", fila.ruta, fila.tamano_texto)),
            Some(vieja) if vieja.tamano != fila.tamano => {
                cambios.push(format!("{}: {} → {}", fila.ruta, vieja.tamano_texto, fila.tamano_texto));
            }
            Some(_) => {}
        }
    }
    for fila in antes {
        if !despues.iter().any(|n| n.id == fila.id) {
            cambios.push(format!("Ya no está: {}", fila.ruta));
        }
    }
    cambios
}

// --- Lo que muestra la tabla ---------------------------------------------------

/// El nombre de un tipo de dispositivo; lo desconocido queda como llega.
pub fn nombre_tipo(tipo: &str) -> &str {
    match tipo {
        "disk" => "Disco",
        "part" => "Partición",
        "lvm" => "Volumen LVM",
        "crypt" => "Cifrado",
        "raid1" => "RAID 1",
        "raid0" => "RAID 0",
        "raid5" => "RAID 5",
        "raid10" => "RAID 10",
        otro => otro,
    }
}

/// Los títulos de las columnas, en el orden de [`Fila::celdas`].
pub const COLUMNAS: [&str; 8] =
    ["Dispositivo", "Tipo", "Tamaño", "Sistema de archivos", "Montado en", "Uso", "Libre detrás", "Etiqueta"];

impl Fila {
    /// Lo que se muestra en cada columna. Una partición dice de qué disco
    /// es: la sangría sola no la oye el lector de pantalla.
    pub fn celdas(&self) -> [String; 8] {
        let o_raya = |texto: &str| if texto.is_empty() { "—".to_owned() } else { texto.to_owned() };
        let dispositivo =
            if self.padre.is_empty() { self.ruta.clone() } else { format!("{}, de /dev/{}", self.ruta, self.padre) };
        let punto = match (self.punto.is_empty(), self.en_fstab) {
            (true, _) => "—".to_owned(),
            (false, true) => format!("{} (al arrancar)", self.punto),
            (false, false) => self.punto.clone(),
        };
        [
            dispositivo,
            nombre_tipo(&self.tipo).to_owned(),
            self.tamano_texto.clone(),
            o_raya(&self.fs),
            punto,
            o_raya(&self.uso),
            o_raya(&self.libre_texto),
            o_raya(&self.etiqueta),
        ]
    }
}

/// Qué fila está elegida y por qué no se puede lo que no se puede.
pub fn detalle(fila: Option<&Fila>) -> String {
    let Some(fila) = fila else {
        return "Elija un disco o una partición de la tabla.".to_owned();
    };
    let motivos: Vec<String> = Accion::TODAS
        .iter()
        .filter_map(|accion| {
            fila.acciones.motivo(*accion).map(|motivo| format!("No se puede {}: {motivo}", accion.verbo()))
        })
        .collect();
    if motivos.is_empty() { format!("{}.", fila.ruta) } else { format!("{}. {}", fila.ruta, motivos.join(" ")) }
}
