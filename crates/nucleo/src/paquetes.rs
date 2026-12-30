//! Gestores de paquetes del servidor: detección y órdenes de cada uno.
//!
//! Este módulo solo sabe qué comando hay que mandar al servidor para cada
//! operación y cómo leer lo que contesta. El gestor depende de la
//! distribución: apt-get en Debian y derivados, dnf (yum en las versiones
//! anteriores) en RedHat y derivados, pacman en Arch y derivados.
//!
//! Todos los comandos van con `LC_ALL=C` por delante: sin eso, un servidor
//! en español contesta los campos traducidos y la lectura deja de
//! encontrarlos.

use std::collections::BTreeMap;

use crate::shell::citar;

#[cfg(test)]
mod tests;

/// «Solo configuración» es propio de dpkg: el paquete se desinstaló pero
/// sus archivos de configuración siguen ahí, que es lo que purgar se lleva.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    Instalado,
    Disponible,
    SoloConfig,
}

impl Estado {
    pub fn texto(self) -> &'static str {
        match self {
            Estado::Instalado => "Instalado",
            Estado::Disponible => "Disponible",
            Estado::SoloConfig => "Solo configuración",
        }
    }
}

/// Una fila de la lista de paquetes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paquete {
    pub nombre: String,
    pub version: String,
    pub estado: Estado,
    pub origen: String,
}

impl Paquete {
    fn nuevo(nombre: &str, version: &str, estado: Estado, origen: &str) -> Self {
        Paquete { nombre: nombre.to_owned(), version: version.to_owned(), estado, origen: origen.to_owned() }
    }

    pub fn celdas(&self) -> [String; 4] {
        [self.nombre.clone(), self.version.clone(), self.estado.texto().to_owned(), self.origen.clone()]
    }
}

/// ID (o ID_LIKE) de /etc/os-release → familia del gestor.
const FAMILIAS: &[(&str, Familia)] = &[
    ("debian", Familia::Apt),
    ("ubuntu", Familia::Apt),
    ("linuxmint", Familia::Apt),
    ("raspbian", Familia::Apt),
    ("pop", Familia::Apt),
    ("elementary", Familia::Apt),
    ("kali", Familia::Apt),
    ("devuan", Familia::Apt),
    ("zorin", Familia::Apt),
    ("mx", Familia::Apt),
    ("deepin", Familia::Apt),
    ("rhel", Familia::Dnf),
    ("fedora", Familia::Dnf),
    ("centos", Familia::Dnf),
    ("rocky", Familia::Dnf),
    ("almalinux", Familia::Dnf),
    ("ol", Familia::Dnf),
    ("oracle", Familia::Dnf),
    ("amzn", Familia::Dnf),
    ("scientific", Familia::Dnf),
    ("arch", Familia::Pacman),
    ("manjaro", Familia::Pacman),
    ("endeavouros", Familia::Pacman),
    ("garuda", Familia::Pacman),
    ("artix", Familia::Pacman),
    ("cachyos", Familia::Pacman),
];

/// Nombre, versión y arquitectura de lo que ofrecen los repositorios de
/// apt. Lo de otra arquitectura solo cuenta si no existe en la propia.
const CMD_DISPONIBLES_APT: &str = "LC_ALL=C apt-cache dumpavail | LC_ALL=C awk -v n=\"$(dpkg --print-architecture)\" '\
function f() { if (p != \"\") { l = p \"\\t\" v \"\\t\" a; if (a == n || a == \"all\") { s[p]; print l } else o[p] = l }; p = v = a = \"\" } \
/^Package: / { p = $2 } /^Version: / { v = $2 } /^Architecture: / { a = $2 } /^$/ { f() } \
END { f(); for (k in o) if (!(k in s)) print o[k] }'";

/// Paquetes que no se pueden quitar sin consecuencias: quedarse sin el
/// servidor de SSH, sin sudo, sin la libc o sin el propio gestor deja el
/// servidor perdido.
const CRITICOS: &[&str] = &[
    "openssh-server",
    "openssh",
    "openssh-clients",
    "openssh-server-common",
    "systemd",
    "systemd-sysv",
    "init",
    "sysvinit-core",
    "sudo",
    "bash",
    "sh",
    "dash",
    "glibc",
    "libc6",
    "libc-bin",
    "coreutils",
    "util-linux",
    "dpkg",
    "apt",
    "apt-utils",
    "rpm",
    "dnf",
    "yum",
    "pacman",
    "passwd",
    "shadow",
    "login",
    "openssl",
    "libssl3",
    "perl-base",
    "python3",
    "python3-minimal",
    "grub2-common",
    "grub-common",
    "linux",
    "linux-firmware",
    "filesystem",
    "base",
    "base-files",
];

const PREFIJOS_CRITICOS: &[&str] = &["linux-image", "linux-headers", "kernel-", "linux-lts", "grub-pc", "grub-efi"];

pub const MARCA_BINARIOS: &str = "---binarios---";

/// Una sola ida y vuelta: la distribución y, por si el ID no dice nada,
/// qué gestores hay instalados de verdad.
pub const CMD_DETECCION: &str = "cat /etc/os-release 2>/dev/null; echo '---binarios---'; \
for b in apt-get dnf yum pacman; do command -v \"$b\" >/dev/null 2>&1 && echo \"$b\"; done; true";

/// Si quitar ese paquete puede dejar el servidor inservible.
pub fn es_critico(nombre: &str) -> bool {
    // dpkg añade la arquitectura: libc6:i386.
    let base = nombre.split(':').next().unwrap_or(nombre);
    CRITICOS.contains(&base) || PREFIJOS_CRITICOS.iter().any(|prefijo| base.starts_with(prefijo))
}

/// Un nombre que puede ir a un comando: lo que diga el servidor no se toma
/// por una opción ni por dos argumentos.
pub fn nombre_valido(nombre: &str) -> bool {
    !nombre.is_empty() && !nombre.starts_with('-') && !nombre.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Una sola entrada por paquete: lo instalado manda sobre lo del
/// repositorio, que aporta el origen si al instalado le falta.
pub fn combinar(instalados: Vec<Paquete>, disponibles: Vec<Paquete>) -> Vec<Paquete> {
    let mut registros: BTreeMap<String, Paquete> = BTreeMap::new();
    for entrada in disponibles {
        registros.insert(entrada.nombre.clone(), entrada);
    }
    for mut entrada in instalados {
        if entrada.origen.is_empty()
            && let Some(previo) = registros.get(&entrada.nombre)
        {
            entrada.origen = previo.origen.clone();
        }
        registros.insert(entrada.nombre.clone(), entrada);
    }
    let mut todos: Vec<Paquete> = registros.into_values().collect();
    todos.sort_by_cached_key(|p| p.nombre.to_lowercase());
    todos
}

// --- Detección ---------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Familia {
    Apt,
    Dnf,
    Pacman,
}

impl Familia {
    fn gestor(self, binarios: &[&str]) -> Option<Gestor> {
        let hay = |binario: &str| binarios.contains(&binario);
        match self {
            Familia::Apt => hay("apt-get").then_some(Gestor::Apt),
            Familia::Dnf if hay("dnf") => Some(Gestor::Dnf),
            Familia::Dnf => hay("yum").then_some(Gestor::Yum),
            Familia::Pacman => hay("pacman").then_some(Gestor::Pacman),
        }
    }
}

/// El valor de `clave` en un os-release, sin las comillas.
fn valor_os_release<'a>(texto: &'a str, clave: &str) -> &'a str {
    let mut valor = "";
    for linea in texto.lines() {
        if let Some((c, v)) = linea.split_once('=')
            && c.trim() == clave
        {
            valor = v.trim().trim_matches(['"', '\'']);
        }
    }
    valor
}

/// El gestor que corresponde al servidor, si se reconoce.
///
/// Primero manda la distribución. Solo si el ID no figura en la tabla (o su
/// gestor no está) se mira qué binarios hay.
pub fn detectar(salida: &str) -> Option<Gestor> {
    let (texto, binarios) = salida.split_once(MARCA_BINARIOS).unwrap_or((salida, ""));
    let binarios: Vec<&str> = binarios.lines().map(str::trim).filter(|l| !l.is_empty()).collect();

    let id = valor_os_release(texto, "ID").to_lowercase();
    let parecidas = valor_os_release(texto, "ID_LIKE").to_lowercase();
    let por_distribucion = std::iter::once(id.as_str())
        .chain(parecidas.split_whitespace())
        .filter_map(|identificador| FAMILIAS.iter().find(|(nombre, _)| *nombre == identificador))
        .find_map(|(_, familia)| familia.gestor(&binarios));

    por_distribucion
        .or_else(|| [Familia::Apt, Familia::Dnf, Familia::Pacman].into_iter().find_map(|f| f.gestor(&binarios)))
}

// --- Detalles ------------------------------------------------------------------

/// Parte «Campo : valor» si la línea empieza con un nombre de campo.
fn campo(linea: &str) -> Option<(&str, &str)> {
    let (clave, valor) = linea.split_once(':')?;
    let clave = clave.trim_end();
    let primera = clave.chars().next()?;
    let valida = primera.is_ascii_alphabetic() && clave.chars().all(|c| c.is_ascii_alphanumeric() || " ()/_-".contains(c));
    valida.then(|| (clave, valor.trim()))
}

/// Convierte una salida de «Campo : valor» en pares (campo, valor).
///
/// Los tres gestores describen un paquete con campos y continuaciones
/// sangradas. dnf marca además cada continuación con dos puntos.
pub fn leer_campos(salida: &str) -> Vec<(String, String)> {
    let mut campos: Vec<(String, String)> = Vec::new();
    for linea in salida.lines() {
        if linea.trim().is_empty() {
            continue;
        }
        if linea.starts_with(char::is_whitespace) {
            if let Some((_, valor)) = campos.last_mut() {
                let continuacion = linea.trim().trim_start_matches(':').trim();
                // apt separa los párrafos de la descripción con un punto solo.
                if continuacion == "." {
                    valor.push('\n');
                } else if valor.ends_with('\n') {
                    valor.push_str(continuacion);
                } else {
                    valor.push(' ');
                    valor.push_str(continuacion);
                }
            }
            continue;
        }
        if let Some((clave, valor)) = campo(linea) {
            campos.push((clave.to_owned(), valor.to_owned()));
        } else if let Some((_, valor)) = campos.last_mut() {
            valor.push(' ');
            valor.push_str(linea.trim());
        }
    }
    campos.into_iter().map(|(clave, valor)| (clave, valor.trim().to_owned())).collect()
}

// --- Gestores --------------------------------------------------------------------

/// Lo que hay que saber de un gestor para manejarlo a distancia.
///
/// Las listas de comandos son alternativas en orden de preferencia: se
/// prueba la siguiente cuando la anterior falla o no devuelve nada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gestor {
    Apt,
    Dnf,
    /// RedHat 7 y anteriores: las órdenes de dnf con otro binario.
    Yum,
    Pacman,
}

// dpkg-query con formato explícito: la salida legible de dpkg -l corta los
// nombres largos. ${db:Status-Abbrev} es deseo/estado/error ("ii ", "rc ").
const FORMATO_DPKG: &str = r"${db:Status-Abbrev}\t${binary:Package}\t${Version}\t${Architecture}\n";
const FORMATO_REPOQUERY: &str = r"%{name}\t%{version}-%{release}\t%{reponame}";
const FORMATO_RPM: &str = r"%{NAME}\t%{VERSION}-%{RELEASE}\t%{ARCH}\n";

const AVISO_PURGA_RPM: &str = "RPM no tiene una operación equivalente a purgar. Al desinstalar \
conserva la configuración que se haya modificado, renombrada con la \
extensión .rpmsave, y no existe una orden que le pida borrarla: hay \
que buscar esos archivos y eliminarlos a mano.";

impl Gestor {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Gestor::Apt => "apt (Debian y derivados)",
            Gestor::Dnf => "dnf (RedHat y derivados)",
            Gestor::Yum => "yum (RedHat y derivados)",
            Gestor::Pacman => "pacman (Arch y derivados)",
        }
    }

    /// Qué dice la columna de origen.
    pub fn etiqueta_origen(self) -> &'static str {
        if self == Gestor::Apt { "Arquitectura" } else { "Repositorio" }
    }

    pub fn soporta_purga(self) -> bool {
        !self.es_rpm()
    }

    pub fn aviso_purga(self) -> &'static str {
        if self.es_rpm() { AVISO_PURGA_RPM } else { "" }
    }

    fn es_rpm(self) -> bool {
        matches!(self, Gestor::Dnf | Gestor::Yum)
    }

    fn binario(self) -> &'static str {
        match self {
            Gestor::Apt => "apt-get",
            Gestor::Dnf => "dnf",
            Gestor::Yum => "yum",
            Gestor::Pacman => "pacman",
        }
    }

    /// Campos que el gestor imprime pero que no le dicen nada al usuario.
    fn campos_ruido(self) -> &'static [&'static str] {
        match self {
            Gestor::Apt => {
                &["MD5sum", "SHA1", "SHA256", "SHA512", "Filename", "Description-md5", "Tag", "Size", "Supported"]
            }
            Gestor::Dnf | Gestor::Yum => {
                &["From repo", "Signature", "Source RPM", "Build Date", "Build Host", "Packager", "Buildtime"]
            }
            Gestor::Pacman => {
                &["Validated By", "MD5 Sum", "SHA-256 Sum", "Signatures", "Packager", "Build Date", "Install Script"]
            }
        }
    }

    pub fn cmds_instalados(self) -> Vec<String> {
        match self {
            Gestor::Apt => vec![format!("LC_ALL=C dpkg-query -W -f='{FORMATO_DPKG}'")],
            // rpm en vez de dnf: pregunta a la base local y no toca la red.
            Gestor::Dnf | Gestor::Yum => vec![format!("LC_ALL=C rpm -qa --qf '{FORMATO_RPM}'")],
            Gestor::Pacman => vec!["LC_ALL=C pacman -Q".to_owned()],
        }
    }

    pub fn cmds_disponibles(self) -> Vec<String> {
        match self {
            // La ficha completa de cada paquete son cien megabytes: el
            // servidor la reduce a nombre, versión y arquitectura. Si no
            // puede, quedan los nombres solos.
            Gestor::Apt => vec![CMD_DISPONIBLES_APT.to_owned(), "LC_ALL=C apt-cache pkgnames".to_owned()],
            // Primero con la caché ya descargada, que responde al momento;
            // si está vacía o vencida, la segunda forma la renueva.
            Gestor::Dnf => {
                let consulta = format!(" repoquery --available --qf '{FORMATO_REPOQUERY}'");
                vec![
                    format!("LC_ALL=C dnf -q --cacheonly{consulta}"),
                    format!("LC_ALL=C dnf -q{consulta}"),
                    "LC_ALL=C dnf -q list available".to_owned(),
                ]
            }
            // yum no trae repoquery como subcomando.
            Gestor::Yum => {
                vec!["LC_ALL=C yum -q --cacheonly list available".to_owned(), "LC_ALL=C yum -q list available".to_owned()]
            }
            Gestor::Pacman => vec!["LC_ALL=C pacman -Sl".to_owned()],
        }
    }

    pub fn leer_instalados(self, salida: &str) -> Vec<Paquete> {
        let lineas = salida.lines();
        let leidos: Vec<Paquete> = match self {
            Gestor::Apt => lineas.filter_map(instalado_dpkg).collect(),
            Gestor::Dnf | Gestor::Yum => lineas
                .filter_map(|linea| {
                    let campos: Vec<&str> = linea.split('\t').collect();
                    (campos.len() >= 3).then(|| Paquete::nuevo(campos[0], campos[1], Estado::Instalado, ""))
                })
                .collect(),
            Gestor::Pacman => lineas
                .filter_map(|linea| {
                    let mut campos = linea.split_whitespace();
                    Some(Paquete::nuevo(campos.next()?, campos.next()?, Estado::Instalado, ""))
                })
                .collect(),
        };
        validos(leidos)
    }

    pub fn leer_disponibles(self, salida: &str) -> Vec<Paquete> {
        let lineas = salida.lines();
        let leidos: Vec<Paquete> = match self {
            // «nombre TAB versión TAB arquitectura», o el nombre solo. Lo
            // que traiga un espacio no es un nombre.
            Gestor::Apt => lineas
                .map(|linea| {
                    let mut campos = linea.split('\t').map(str::trim);
                    let mut campo = || campos.next().unwrap_or_default();
                    Paquete::nuevo(campo(), campo(), Estado::Disponible, campo())
                })
                .collect(),
            Gestor::Dnf | Gestor::Yum => lineas.filter_map(disponible_rpm).collect(),
            // pacman -Sl: «repositorio nombre versión [installed]».
            Gestor::Pacman => lineas
                .filter_map(|linea| {
                    let campos: Vec<&str> = linea.split_whitespace().collect();
                    let [repositorio, nombre, version, ..] = campos[..] else {
                        return None;
                    };
                    let marcado = campos.get(3).is_some_and(|marca| marca.starts_with("[installed"));
                    let estado = if marcado { Estado::Instalado } else { Estado::Disponible };
                    Some(Paquete::nuevo(nombre, version, estado, repositorio))
                })
                .collect(),
        };
        validos(leidos)
    }

    pub fn cmd_detalle(self, nombre: &str) -> String {
        let objetivo = citar(nombre);
        match self {
            // Un paquete instalado que desapareció del repositorio no está en
            // la caché de apt, pero dpkg sigue sabiendo de él.
            Gestor::Apt => format!(
                "LC_ALL=C apt-cache show --no-all-versions {objetivo} 2>/dev/null || LC_ALL=C dpkg-query -s {objetivo}"
            ),
            Gestor::Dnf | Gestor::Yum => {
                let binario = self.binario();
                format!(
                    "LC_ALL=C {binario} -q --cacheonly info {objetivo} 2>/dev/null || LC_ALL=C {binario} -q info {objetivo}"
                )
            }
            // -Qi describe lo instalado y -Si lo del repositorio; un paquete
            // del AUR solo está en la base local.
            Gestor::Pacman => format!("LC_ALL=C pacman -Qi {objetivo} 2>/dev/null || LC_ALL=C pacman -Si {objetivo}"),
        }
    }

    pub fn leer_detalle(self, salida: &str) -> Vec<(String, String)> {
        let ruido = self.campos_ruido();
        leer_campos(salida).into_iter().filter(|(clave, _)| !ruido.contains(&clave.as_str())).collect()
    }

    pub fn cmd_instalar(self, nombre: &str) -> String {
        let objetivo = citar(nombre);
        match self {
            // Sin DEBIAN_FRONTEND un paquete puede abrir su diálogo de
            // configuración, y al otro lado no hay terminal que lo conteste.
            Gestor::Apt => format!("DEBIAN_FRONTEND=noninteractive LC_ALL=C apt-get install -y -q {objetivo}"),
            Gestor::Dnf | Gestor::Yum => format!("LC_ALL=C {} install -y {objetivo}", self.binario()),
            Gestor::Pacman => format!("LC_ALL=C pacman -S --noconfirm {objetivo}"),
        }
    }

    pub fn cmd_desinstalar(self, nombre: &str, purgar: bool) -> String {
        let objetivo = citar(nombre);
        match self {
            Gestor::Apt => {
                let accion = if purgar { "purge" } else { "remove" };
                format!("DEBIAN_FRONTEND=noninteractive LC_ALL=C apt-get {accion} -y -q {objetivo}")
            }
            Gestor::Dnf | Gestor::Yum => format!("LC_ALL=C {} remove -y {objetivo}", self.binario()),
            // -Rns se lleva también la configuración y las dependencias que
            // queden huérfanas: lo más parecido a purgar que hay aquí.
            Gestor::Pacman => format!("LC_ALL=C pacman {} --noconfirm {objetivo}", if purgar { "-Rns" } else { "-R" }),
        }
    }

    /// El comando que dice qué pasaría, sin hacerlo, si el gestor tiene uno.
    pub fn cmd_simular(self, nombre: &str, purgar: bool) -> Option<String> {
        let objetivo = citar(nombre);
        match self {
            Gestor::Apt => Some(format!("LC_ALL=C apt-get -s {} {objetivo}", if purgar { "purge" } else { "remove" })),
            Gestor::Dnf | Gestor::Yum => None,
            Gestor::Pacman => Some(format!(
                "LC_ALL=C pacman {} --print --print-format '%n' {objetivo}",
                if purgar { "-Rns" } else { "-R" }
            )),
        }
    }

    /// Los paquetes que la desinstalación se llevaría por delante.
    pub fn leer_simulacion(self, salida: &str) -> Vec<String> {
        let lineas = salida.lines();
        let nombres: Vec<&str> = match self {
            // apt lista una línea por paquete afectado: "Remv nombre
            // [versión]" para desinstalar y "Purg nombre" para purgar.
            Gestor::Apt => lineas
                .filter_map(|linea| {
                    let mut partes = linea.split_whitespace();
                    matches!(partes.next()?, "Remv" | "Purg").then(|| partes.next()).flatten()
                })
                .collect(),
            Gestor::Dnf | Gestor::Yum => Vec::new(),
            Gestor::Pacman => lineas.map(str::trim).collect(),
        };
        nombres.into_iter().filter(|nombre| nombre_valido(nombre)).map(str::to_owned).collect()
    }
}

fn validos(paquetes: Vec<Paquete>) -> Vec<Paquete> {
    paquetes.into_iter().filter(|p| nombre_valido(&p.nombre)).collect()
}

fn instalado_dpkg(linea: &str) -> Option<Paquete> {
    let campos: Vec<&str> = linea.split('\t').collect();
    let [marca, nombre, version, arquitectura, ..] = campos[..] else {
        return None;
    };
    match marca.chars().nth(1)? {
        'i' => Some(Paquete::nuevo(nombre, version, Estado::Instalado, arquitectura)),
        // Ya no hay paquete, solo su configuración.
        'c' => Some(Paquete::nuevo(nombre, "", Estado::SoloConfig, arquitectura)),
        // A medio instalar o a medio desempaquetar.
        _ => None,
    }
}

/// Lee tanto la salida de repoquery (campos separados por tabulador) como
/// la de «list available» (espacios, y el nombre con su arquitectura
/// pegada: bash.x86_64).
fn disponible_rpm(linea: &str) -> Option<Paquete> {
    if linea.contains('\t') {
        let campos: Vec<&str> = linea.split('\t').collect();
        return (campos.len() >= 3).then(|| Paquete::nuevo(campos[0], campos[1], Estado::Disponible, campos[2]));
    }
    // El encabezado "Available Packages" tiene dos columnas; las entradas,
    // tres: nombre.arquitectura, versión y repositorio.
    let campos: Vec<&str> = linea.split_whitespace().collect();
    let [nombre, version, repositorio] = campos[..] else {
        return None;
    };
    let (nombre, _) = nombre.rsplit_once('.')?;
    Some(Paquete::nuevo(nombre, version, Estado::Disponible, repositorio))
}
