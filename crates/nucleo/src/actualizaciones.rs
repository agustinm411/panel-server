//! Actualizaciones de paquetes y del kernel: las órdenes de cada gestor,
//! la lectura de lo que contestan y los textos que se muestran.
//!
//! Siempre se actualiza todo junto: en Arch, actualizar por partes deja el
//! sistema roto.

use std::collections::BTreeMap;

use crate::ResultadoComando;
use crate::paquetes::{Gestor, es_critico, nombre_valido};

#[cfg(test)]
mod tests;

pub const TITULO_BUSQUEDA: &str = "Buscar actualizaciones";
pub const TITULO_TAREA: &str = "Actualización de paquetes";

/// Un paquete que cambiaría. Sin versión actual, es uno que se agrega.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cambio {
    pub nombre: String,
    pub actual: String,
    pub nueva: String,
}

impl Cambio {
    fn nuevo(nombre: &str, actual: &str, nueva: &str) -> Self {
        Cambio { nombre: nombre.to_owned(), actual: actual.to_owned(), nueva: nueva.to_owned() }
    }

    /// Con palabras y no con una flecha, que los lectores de pantalla
    /// suelen saltarse.
    fn texto(&self) -> String {
        if self.actual.is_empty() {
            format!("{}: se agrega, versión {}", self.nombre, self.nueva)
        } else {
            format!("{}: de {} a {}", self.nombre, self.actual, self.nueva)
        }
    }
}

/// El kernel que está corriendo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Kernel {
    pub en_uso: String,
    /// El sistema ya pedía un reinicio antes de actualizar nada.
    pub reinicio: bool,
}

/// Lo que se encontró al buscar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actualizaciones {
    pub gestor: Gestor,
    pub cambios: Vec<Cambio>,
    pub quitados: Vec<String>,
    /// `None` dentro de un contenedor: el kernel es el del servidor.
    pub kernel: Option<Kernel>,
    pub avisos: Vec<String>,
    /// Por qué el gestor no puede hacer la actualización, si no puede.
    pub impedimento: Option<String>,
}

/// Lo que se leyó de un gestor.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Lectura {
    pub cambios: Vec<Cambio>,
    pub quitados: Vec<String>,
    pub impedimento: Option<String>,
}

// --- Kernel ----------------------------------------------------------------------

pub const CMD_KERNEL: &str = "uname -r; \
if [ -e /run/reboot-required ] || [ -e /var/run/reboot-required ]; then echo reinicio; fi";

pub fn leer_kernel(salida: &str) -> Kernel {
    let mut lineas = salida.lines().map(str::trim);
    Kernel { en_uso: lineas.next().unwrap_or_default().to_owned(), reinicio: lineas.any(|l| l == "reinicio") }
}

/// Si el paquete trae un kernel (no sus cabeceras ni sus herramientas).
pub fn es_kernel(gestor: Gestor, nombre: &str) -> bool {
    let base = nombre.split(':').next().unwrap_or(nombre);
    match gestor {
        Gestor::Apt => {
            ["linux-image-", "proxmox-kernel-", "pve-kernel-"].iter().any(|p| base.starts_with(p))
                || base == "raspberrypi-kernel"
        }
        Gestor::Dnf | Gestor::Yum => {
            let base = base.strip_suffix("-core").unwrap_or(base);
            // Amazon Linux lleva la versión en el nombre: kernel6.12.
            matches!(base, "kernel" | "kernel-uek" | "kernel-rt" | "kernel-lt" | "kernel-ml")
                || base.strip_prefix("kernel").is_some_and(solo_version)
        }
        Gestor::Pacman => {
            matches!(base, "linux" | "linux-lts" | "linux-zen" | "linux-hardened" | "linux-rt" | "linux-rt-lts")
                || matches!(base, "linux-cachyos" | "linux-cachyos-lts")
                // Manjaro lleva la versión en el nombre: linux612.
                || base.strip_prefix("linux").is_some_and(solo_version)
        }
    }
}

fn solo_version(texto: &str) -> bool {
    !texto.is_empty() && texto.chars().all(|c| c.is_ascii_digit() || c == '.')
}

// --- Órdenes ---------------------------------------------------------------------

const PENDIENTES: &str = "---pendientes---";
const TRANSACCION: &str = "---transaccion---";

/// Como `checkupdates`: con una copia aparte de la base de datos. Un
/// `pacman -Sy` suelto dejaría el sistema a medio actualizar. La carpeta se
/// abre a los demás porque pacman descarga con otro usuario.
const CMD_PACMAN: &str = r#"(export LC_ALL=C
d=$(mktemp -d) || exit 1
trap 'rm -rf "$d"' EXIT
chmod 755 "$d"
b=$(pacman-conf DBPath 2>/dev/null)
ln -s "${b:-/var/lib/pacman/}/local" "$d/local" || exit 1
pacman -Sy --dbpath "$d" --logfile /dev/null >&2 || exit 1
echo '---pendientes---'
pacman -Qu --dbpath "$d"
echo '---transaccion---'
pacman -Su --print --print-format '%n %v' --dbpath "$d" --logfile /dev/null)"#;

impl Gestor {
    /// Pone al día los índices del repositorio, si es un paso aparte.
    pub fn cmd_refrescar(self) -> Option<&'static str> {
        (self == Gestor::Apt).then_some("LC_ALL=C apt-get update -q")
    }

    /// Dice qué hay para actualizar, sin instalar nada.
    pub fn cmd_buscar_actualizaciones(self) -> &'static str {
        match self {
            Gestor::Apt => "LC_ALL=C apt-get -s dist-upgrade",
            Gestor::Dnf => "LC_ALL=C dnf -q --refresh check-update",
            // yum no conoce --refresh.
            Gestor::Yum => "LC_ALL=C yum -q clean expire-cache >/dev/null; LC_ALL=C yum -q check-update",
            Gestor::Pacman => CMD_PACMAN,
        }
    }

    /// Qué haría la actualización completa, si la búsqueda no lo dice.
    pub fn cmd_simular_actualizacion(self) -> Option<&'static str> {
        match self {
            Gestor::Apt | Gestor::Pacman => None,
            Gestor::Dnf => Some("LC_ALL=C dnf --assumeno upgrade"),
            Gestor::Yum => Some("LC_ALL=C yum --assumeno upgrade"),
        }
    }

    pub fn cmd_actualizar(self) -> &'static str {
        match self {
            // Sin terminal nadie puede contestar qué hacer con un archivo
            // de configuración modificado: se conserva el que está.
            Gestor::Apt => {
                "DEBIAN_FRONTEND=noninteractive LC_ALL=C apt-get dist-upgrade -y -q \
                 -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold"
            }
            Gestor::Dnf => "LC_ALL=C dnf upgrade -y",
            Gestor::Yum => "LC_ALL=C yum upgrade -y",
            Gestor::Pacman => "LC_ALL=C pacman -Syu --noconfirm",
        }
    }
}

// --- Lectura ---------------------------------------------------------------------

/// Los problemas con algún repositorio, de lo que dijo el gestor. Otros
/// avisos (llaves en un formato viejo, por ejemplo) no importan aquí.
pub fn fallos_repositorio<'a>(lineas: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut fallos: Vec<String> = Vec::new();
    for linea in lineas.map(str::trim) {
        let es_fallo = ["E:", "Error:", "error:"].iter().any(|p| linea.starts_with(p)) || linea.contains("Failed to ");
        if es_fallo && !fallos.iter().any(|f| f == linea) {
            fallos.push(linea.to_owned());
        }
    }
    fallos
}

fn motivo(resultado: &ResultadoComando) -> String {
    let texto = if resultado.stderr.trim().is_empty() { &resultado.stdout } else { &resultado.stderr };
    let texto = texto.trim();
    if texto.is_empty() { format!("el comando devolvió el código {}", resultado.estado) } else { texto.to_owned() }
}

/// Lee `apt-get -s dist-upgrade`: «Inst nombre [actual] (nueva origen)» y
/// «Remv nombre [actual]».
pub fn leer_apt(resultado: &ResultadoComando) -> Lectura {
    if !resultado.ok() {
        return Lectura { impedimento: Some(motivo(resultado)), ..Lectura::default() };
    }
    let mut lectura = Lectura::default();
    for linea in resultado.stdout.lines() {
        let mut partes = linea.split_whitespace();
        let (Some(accion), Some(nombre)) = (partes.next(), partes.next()) else {
            continue;
        };
        if !nombre_valido(nombre) {
            continue;
        }
        if accion == "Remv" {
            lectura.quitados.push(nombre.to_owned());
        } else if accion == "Inst" {
            let mut resto = partes.peekable();
            let actual = resto.next_if(|p| p.starts_with('[')).map_or("", |p| p.trim_matches(['[', ']']));
            let nueva = resto.next().map_or("", |p| p.trim_matches(['(', ')']));
            lectura.cambios.push(Cambio::nuevo(nombre, actual, nueva));
        }
    }
    lectura
}

/// Lee `check-update` («nombre.arquitectura versión repositorio») junto con
/// lo instalado (la salida de `cmds_instalados`). `Err` si no pudo buscar.
pub fn leer_check_update(resultado: &ResultadoComando, instalados: &str) -> Result<Vec<Cambio>, String> {
    // 100 es «hay actualizaciones»; 0, que no hay.
    if resultado.estado != 0 && resultado.estado != 100 {
        return Err(motivo(resultado));
    }
    // De un kernel hay varias versiones instaladas a la vez.
    let mut versiones: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for linea in instalados.lines() {
        if let [nombre, version, arquitectura] = linea.split('\t').collect::<Vec<_>>()[..] {
            versiones.entry(format!("{nombre}.{arquitectura}")).or_default().push(version);
        }
    }
    let mut cambios: Vec<Cambio> = Vec::new();
    // Lo que no es obsoleto ya está todo dicho antes de ese título.
    let lineas = resultado.stdout.lines().take_while(|l| !l.starts_with("Obsoleting"));
    for fila in filas(lineas) {
        let [completo, version, _] = fila[..] else {
            continue;
        };
        let Some((nombre, _)) = completo.rsplit_once('.') else {
            continue;
        };
        let actual = versiones.get(completo).map_or(String::new(), |v| v.join(" y "));
        let cambio = Cambio::nuevo(nombre, &actual, version);
        if nombre_valido(nombre) && !cambios.contains(&cambio) {
            cambios.push(cambio);
        }
    }
    Ok(cambios)
}

/// Junta las filas que el gestor partió porque el nombre no entraba en su
/// columna: el resto sigue en el renglón de abajo, sangrado.
fn filas<'a>(lineas: impl Iterator<Item = &'a str>) -> Vec<Vec<&'a str>> {
    let mut filas: Vec<Vec<&str>> = Vec::new();
    for linea in lineas {
        let campos: Vec<&str> = linea.split_whitespace().collect();
        let sigue = linea.starts_with("  ");
        match filas.last_mut() {
            Some(previa) if sigue && previa.len() < 3 => previa.extend(campos),
            _ => filas.push(campos),
        }
    }
    filas
}

/// Completa lo de `check-update` con la tabla de `--assumeno upgrade`: lo
/// que se agrega por dependencia y lo que se quita. Ese comando termina
/// siempre con error (se le contesta que no), así que su código no dice nada.
pub fn leer_transaccion(resultado: &ResultadoComando, cambios: Vec<Cambio>) -> Lectura {
    let mut lectura = Lectura { cambios, ..Lectura::default() };
    let salida = &resultado.stdout;
    if !salida.contains("Transaction Summary") {
        if !lectura.cambios.is_empty() {
            lectura.impedimento = Some(motivo(resultado));
        }
        return lectura;
    }
    let mut seccion = "";
    let mut tabla: Vec<(&str, Vec<&str>)> = Vec::new();
    for linea in salida.lines() {
        if linea.starts_with("Transaction Summary") {
            break;
        }
        let campos: Vec<&str> = linea.split_whitespace().collect();
        if campos.is_empty() {
            continue;
        }
        if !linea.starts_with(' ') {
            seccion = linea.trim_end();
        } else if campos[0] == "replacing" {
            tabla.push(("replacing", campos[1..].to_vec()));
        } else if linea.starts_with("  ") {
            if let Some((_, fila)) = tabla.last_mut().filter(|(_, fila)| fila.len() < 3) {
                fila.extend(campos);
            }
        } else {
            tabla.push((seccion, campos));
        }
    }
    for (seccion, fila) in &tabla {
        if seccion.starts_with("Installing")
            && let [nombre, _, version, ..] = fila[..]
            && nombre_valido(nombre)
            && !lectura.cambios.iter().any(|c| c.nombre == nombre)
        {
            lectura.cambios.push(Cambio::nuevo(nombre, "", version));
        }
    }
    for (seccion, fila) in &tabla {
        let Some(nombre) = fila.first().copied() else {
            continue;
        };
        let nombre = if *seccion == "replacing" {
            let nombre = sin_arquitectura(nombre);
            // dnf 5 lo dice también de la versión anterior de lo que actualiza.
            if lectura.cambios.iter().any(|c| c.nombre == nombre) {
                continue;
            }
            nombre
        } else if seccion.starts_with("Removing") {
            nombre
        } else {
            continue;
        };
        if nombre_valido(nombre) && !lectura.quitados.iter().any(|q| q == nombre) {
            lectura.quitados.push(nombre.to_owned());
        }
    }
    lectura
}

fn sin_arquitectura(nombre: &str) -> &str {
    match nombre.rsplit_once('.') {
        Some((base, "x86_64" | "noarch" | "aarch64" | "i686" | "i386" | "ppc64le" | "s390x" | "armv7hl")) => base,
        _ => nombre,
    }
}

/// Lee la búsqueda de pacman. `Err` si no pudo ni descargar los índices.
pub fn leer_pacman(resultado: &ResultadoComando) -> Result<Lectura, String> {
    let Some((_, resto)) = resultado.stdout.split_once(PENDIENTES) else {
        return Err(motivo(resultado));
    };
    let (pendientes, transaccion) = resto.split_once(TRANSACCION).unwrap_or((resto, ""));
    let mut lectura = Lectura::default();
    for linea in pendientes.lines() {
        // Lo marcado con [ignored] tiene un campo más, y no se actualiza.
        if let [nombre, actual, "->", nueva] = linea.split_whitespace().collect::<Vec<_>>()[..]
            && nombre_valido(nombre)
        {
            lectura.cambios.push(Cambio::nuevo(nombre, actual, nueva));
        }
    }
    for linea in transaccion.lines() {
        if let [nombre, version] = linea.split_whitespace().collect::<Vec<_>>()[..]
            && nombre_valido(nombre)
            && !lectura.cambios.iter().any(|c| c.nombre == nombre)
        {
            lectura.cambios.push(Cambio::nuevo(nombre, "", version));
        }
    }
    if !resultado.ok() {
        lectura.impedimento = Some(motivo(resultado));
    }
    Ok(lectura)
}

// --- Textos ----------------------------------------------------------------------

fn cuantos(cantidad: usize) -> String {
    if cantidad == 1 { "1 paquete".to_owned() } else { format!("{cantidad} paquetes") }
}

impl Actualizaciones {
    pub fn hay(&self) -> bool {
        !self.cambios.is_empty() || !self.quitados.is_empty()
    }

    /// Si hay algo para instalar y el gestor puede hacerlo.
    pub fn se_puede(&self) -> bool {
        self.hay() && self.impedimento.is_none()
    }

    pub fn trae_kernel(&self) -> bool {
        self.kernel.is_some() && self.cambios.iter().any(|c| es_kernel(self.gestor, &c.nombre))
    }

    /// En una frase, para anunciar y como encabezado del resultado.
    pub fn resumen(&self) -> String {
        if self.impedimento.is_some() {
            return "El gestor no pudo calcular la actualización, así que no se puede hacer desde aquí.".to_owned();
        }
        if !self.hay() {
            return if self.avisos.is_empty() {
                "No hay actualizaciones disponibles.".to_owned()
            } else {
                "No se encontraron actualizaciones, pero la búsqueda no fue completa.".to_owned()
            };
        }
        let kernel = match &self.kernel {
            None => "",
            Some(_) if self.trae_kernel() => " Incluye un kernel nuevo.",
            Some(_) => " No hay un kernel nuevo.",
        };
        format!("Actualizaciones encontradas: {}.{kernel}", cuantos(self.cambios.len()))
    }

    /// El resultado completo, línea por línea.
    pub fn texto(&self) -> String {
        let (kernels, paquetes): (Vec<&Cambio>, Vec<&Cambio>) =
            self.cambios.iter().partition(|c| self.kernel.is_some() && es_kernel(self.gestor, &c.nombre));
        let mut partes: Vec<String> = Vec::new();
        let mut parte = |titulo: String, lineas: Vec<String>| {
            partes.push(std::iter::once(titulo).chain(lineas.into_iter().map(|l| format!("  {l}"))).collect::<Vec<_>>().join("\n"));
        };
        if let Some(motivo) = &self.impedimento {
            parte("Lo que respondió el gestor:".to_owned(), motivo.lines().map(str::to_owned).collect());
        }
        if !self.avisos.is_empty() {
            parte("Avisos:".to_owned(), self.avisos.clone());
        }
        if let Some(kernel) = &self.kernel {
            let mut titulo = format!("Kernel en uso: {}.", kernel.en_uso);
            if kernel.reinicio {
                titulo += " El sistema ya tiene pendiente un reinicio.";
            }
            titulo += if kernels.is_empty() { " No hay un kernel nuevo." } else { " Kernel nuevo:" };
            parte(titulo, kernels.iter().map(|c| c.texto()).collect());
        }
        if !paquetes.is_empty() {
            parte(format!("Paquetes ({}):", paquetes.len()), paquetes.iter().map(|c| c.texto()).collect());
        }
        if !self.quitados.is_empty() {
            parte(format!("Se quitan ({}):", self.quitados.len()), self.quitados.clone());
        }
        partes.join("\n\n")
    }

    /// Lo que se dice cuando no hay nada para instalar: el resumen y, si
    /// los hay, los problemas de la búsqueda y el reinicio pendiente.
    pub fn sin_novedades(&self) -> String {
        let mut mensaje = self.resumen();
        if !self.avisos.is_empty() {
            mensaje += &format!("\n\n{}", self.avisos.join("\n"));
        }
        if self.kernel.as_ref().is_some_and(|k| k.reinicio) {
            mensaje += "\n\nEl sistema tiene pendiente un reinicio.";
        }
        mensaje
    }

    /// La pregunta que se hace si se puede actualizar.
    pub fn pregunta(&self) -> String {
        format!("{} ¿Desea actualizar todo?", self.resumen())
    }

    /// Lo que acompaña a la pregunta: primero lo que hay que saber antes de
    /// contestar y después la lista.
    pub fn detalle(&self) -> String {
        let mut partes = self.advertencias();
        partes.push(self.texto());
        partes.join("\n\n")
    }

    fn advertencias(&self) -> Vec<String> {
        let nuevos = self.cambios.iter().filter(|c| c.actual.is_empty()).count();
        let mut partes = Vec::new();
        if nuevos > 0 {
            partes.push(format!("De ellos, {nuevos} {} al sistema.", if nuevos == 1 { "se agrega" } else { "se agregan" }));
        }
        if !self.quitados.is_empty() {
            let primeros: Vec<&str> = self.quitados.iter().take(10).map(String::as_str).collect();
            let resto = self.quitados.len() - primeros.len();
            let resto = if resto > 0 { format!(" y {resto} más") } else { String::new() };
            let verbo = if self.quitados.len() == 1 { "Se quita" } else { "Se quitan" };
            partes.push(format!("{verbo} {}: {}{resto}.", cuantos(self.quitados.len()), primeros.join(", ")));
        }
        // Una versión vieja que se va porque entra la nueva no es un riesgo.
        let criticos: Vec<&str> = self
            .quitados
            .iter()
            .map(String::as_str)
            .filter(|q| es_critico(q) && !self.cambios.iter().any(|c| c.nombre == *q))
            .take(5)
            .collect();
        if !criticos.is_empty() {
            let atencion = format!(
                "ATENCIÓN: entre los que se quitan hay paquetes del sistema ({}). Puede dejar el servidor sin \
                 arrancar o sin acceso por SSH.",
                criticos.join(", ")
            );
            partes.insert(0, atencion);
        }
        if self.gestor == Gestor::Pacman {
            partes.push(
                "Se instala lo último que haya en el repositorio al empezar. pacman no informa de antemano si \
                 reemplaza algún paquete por otro."
                    .to_owned(),
            );
        }
        if self.trae_kernel() {
            partes.push(
                "El kernel nuevo se usará cuando se reinicie el servidor. El programa no lo reinicia.".to_owned(),
            );
        }
        partes
    }
}

/// Lo que se agrega al resultado de una actualización que trajo un kernel.
pub const AVISO_REINICIO: &str = "Reinicie el servidor cuando pueda para usar el kernel nuevo.";
