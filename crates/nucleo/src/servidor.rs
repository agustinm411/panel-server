//! Información del sistema: lo que se le pide al servidor y cómo leerlo.
//!
//! Todo sale de un solo comando, con un marcador antes de cada parte, para
//! no hacer una ida y vuelta por dato. Las fuentes son las estándar de
//! Linux (`/proc`, `/etc/os-release`, `df`) y ninguna necesita root. Lo que
//! falta en el servidor (`lscpu` en Alpine, por ejemplo) se muestra como
//! «No disponible» en vez de hacer fallar el resto.

use std::collections::HashMap;

use crate::listado::tamano_bytes;
use crate::marcadores;

/// Segundos que puede tardar la consulta.
pub const TIEMPO: u64 = 30;

pub const NO_DISPONIBLE: &str = "No disponible";

/// `df -P -k` en vez de `-B1`: el df de busybox no conoce -B. Con -P la
/// fila de cada sistema de archivos nunca se parte en dos líneas.
pub const COMANDO: &str = concat!(
    "echo '==CPUINFO=='; cat /proc/cpuinfo 2>/dev/null; ",
    "echo '==NPROC=='; nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null; ",
    "echo '==LSCPU=='; LC_ALL=C lscpu 2>/dev/null; ",
    "echo '==OS=='; cat /etc/os-release 2>/dev/null; ",
    "echo '==KERNEL=='; uname -r 2>/dev/null; ",
    "echo '==ARQUITECTURA=='; uname -m 2>/dev/null; ",
    "echo '==MEMINFO=='; cat /proc/meminfo 2>/dev/null; ",
    "echo '==DF=='; LC_ALL=C df -P -k / 2>/dev/null; ",
    "echo '==UPTIME=='; cat /proc/uptime 2>/dev/null; ",
    "echo '==LOADAVG=='; cat /proc/loadavg 2>/dev/null; ",
    "exit 0"
);

pub fn aviso_contenedor(nombre: &str) -> String {
    format!(
        "Está dentro del contenedor {nombre}. El procesador, la memoria, el tiempo encendido y la carga que se \
         muestran son los del servidor anfitrión, que el contenedor comparte. El disco es el sistema de \
         archivos raíz del contenedor."
    )
}

// --- Lectura ----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sistema {
    pub nombre: Option<String>,
    pub kernel: Option<String>,
    pub arquitectura: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Actividad {
    pub segundos: Option<u64>,
    /// La carga de los últimos 1, 5 y 15 minutos, como la da el servidor.
    pub carga: Option<[String; 3]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Procesador {
    pub modelo: Option<String>,
    pub fisicos: Option<u64>,
    pub logicos: Option<u64>,
}

/// Memoria RAM, en bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ram {
    pub total: u64,
    pub usado: u64,
    pub disponible: u64,
}

/// Memoria swap, en bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Swap {
    pub total: u64,
    pub usado: u64,
    pub libre: u64,
}

/// El sistema de archivos raíz, en bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disco {
    pub dispositivo: String,
    pub total: u64,
    pub usado: u64,
    pub disponible: u64,
}

/// Todo lo que se pudo leer, con `None` en lo que no.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Info {
    pub sistema: Sistema,
    pub actividad: Actividad,
    pub procesador: Procesador,
    pub ram: Option<Ram>,
    pub swap: Option<Swap>,
    pub disco: Option<Disco>,
}

/// Líneas «clave: valor» como diccionario (la primera aparición gana).
fn pares(texto: &str) -> HashMap<&str, &str> {
    let mut datos = HashMap::new();
    for linea in texto.lines() {
        if let Some((clave, valor)) = linea.split_once(':') {
            datos.entry(clave.trim()).or_insert(valor.trim());
        }
    }
    datos
}

/// El número con que empieza el texto («8000000 kB» → 8000000).
fn entero(texto: &str) -> Option<u64> {
    texto.split_whitespace().next()?.parse().ok()
}

/// El primero de los valores que no está vacío.
fn primero<'a>(valores: &[Option<&'a str>]) -> Option<&'a str> {
    valores.iter().flatten().copied().find(|v| !v.is_empty())
}

fn procesador(cpuinfo: &str, nproc: &str, lscpu: &str) -> Procesador {
    let info = pares(cpuinfo);
    let tabla_lscpu = pares(lscpu);
    // En x86 es «model name»; en ARM suele faltar y lo dice lscpu, o
    // cpuinfo como «Hardware» o «Processor».
    let modelo = primero(&[
        info.get("model name").copied(),
        tabla_lscpu.get("Model name").copied(),
        info.get("Hardware").copied(),
        info.get("Processor").copied(),
        info.get("cpu model").copied(),
    ]);

    let logicos = entero(nproc).or_else(|| {
        let cuenta =
            cpuinfo.lines().filter(|l| l.split(':').next().is_some_and(|c| c.trim() == "processor")).count();
        (cuenta > 0).then_some(cuenta as u64)
    });

    // Físicos: los pares (zócalo, núcleo) distintos de cpuinfo; si no
    // están, lo que cuenta lscpu.
    let mut nucleos = std::collections::HashSet::new();
    let mut zocalo: Option<&str> = None;
    for linea in cpuinfo.lines() {
        let (clave, valor) = linea.split_once(':').unwrap_or((linea, ""));
        match clave.trim() {
            "physical id" => zocalo = Some(valor.trim()),
            "core id" => {
                nucleos.insert((zocalo, valor.trim()));
            }
            _ => {}
        }
    }
    let fisicos = if nucleos.is_empty() {
        let por_zocalo = tabla_lscpu.get("Core(s) per socket").and_then(|v| entero(v)).unwrap_or(0);
        let zocalos = tabla_lscpu.get("Socket(s)").and_then(|v| entero(v)).unwrap_or(0);
        (por_zocalo > 0 && zocalos > 0).then_some(por_zocalo * zocalos)
    } else {
        Some(nucleos.len() as u64)
    };

    Procesador { modelo: modelo.map(str::to_owned), fisicos, logicos }
}

fn sin_comillas(valor: &str) -> &str {
    valor.trim().trim_matches('"').trim_matches('\'')
}

fn no_vacio(texto: &str) -> Option<String> {
    (!texto.is_empty()).then(|| texto.to_owned())
}

fn sistema(os_release: &str, kernel: &str, arquitectura: &str) -> Sistema {
    let mut datos = HashMap::new();
    for linea in os_release.lines() {
        let (clave, valor) = linea.split_once('=').unwrap_or((linea, ""));
        datos.insert(clave.trim(), sin_comillas(valor));
    }
    let nombre = match datos.get("PRETTY_NAME").filter(|v| !v.is_empty()) {
        Some(nombre) => (*nombre).to_owned(),
        None => ["NAME", "VERSION"]
            .iter()
            .filter_map(|c| datos.get(c).copied().filter(|v| !v.is_empty()))
            .collect::<Vec<_>>()
            .join(" "),
    };
    Sistema { nombre: no_vacio(&nombre), kernel: no_vacio(kernel), arquitectura: no_vacio(arquitectura) }
}

/// RAM y swap en bytes (`/proc/meminfo` cuenta en kB).
fn memoria(meminfo: &str) -> (Option<Ram>, Option<Swap>) {
    let datos: HashMap<&str, u64> = pares(meminfo)
        .into_iter()
        .filter_map(|(clave, valor)| Some((clave, entero(valor)?.saturating_mul(1024))))
        .collect();
    let total = datos.get("MemTotal").copied();
    // Kernels anteriores a 3.14 no tienen MemAvailable.
    let disponible = datos.get("MemAvailable").copied().or_else(|| {
        total.map(|_| ["MemFree", "Buffers", "Cached"].iter().filter_map(|c| datos.get(c)).sum())
    });
    let ram = match (total, disponible) {
        (Some(total), Some(disponible)) => {
            Some(Ram { total, usado: total.saturating_sub(disponible), disponible })
        }
        _ => None,
    };
    let swap = match (datos.get("SwapTotal"), datos.get("SwapFree")) {
        (Some(&total), Some(&libre)) => Some(Swap { total, usado: total.saturating_sub(libre), libre }),
        _ => None,
    };
    (ram, swap)
}

/// El sistema de archivos raíz. Se lee desde el final de la fila: el nombre
/// del dispositivo podría tener espacios.
fn disco(df: &str) -> Option<Disco> {
    let lineas: Vec<&str> = df.lines().filter(|l| !l.trim().is_empty()).collect();
    if lineas.len() < 2 {
        return None;
    }
    let campos: Vec<&str> = lineas.last()?.split_whitespace().collect();
    if campos.len() < 6 {
        return None;
    }
    let n = campos.len();
    let numero = |i: usize| campos[i].parse::<u64>().ok().map(|v| v.saturating_mul(1024));
    Some(Disco {
        dispositivo: campos[..n - 5].join(" "),
        total: numero(n - 5)?,
        usado: numero(n - 4)?,
        disponible: numero(n - 3)?,
    })
}

fn actividad(uptime: &str, loadavg: &str) -> Actividad {
    let segundos = uptime
        .split_whitespace()
        .next()
        .and_then(|t| t.parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s >= 0.0)
        .map(|s| s as u64);
    let mut carga = loadavg.split_whitespace().map(str::to_owned);
    let carga = match (carga.next(), carga.next(), carga.next()) {
        (Some(a), Some(b), Some(c)) => Some([a, b, c]),
        _ => None,
    };
    Actividad { segundos, carga }
}

/// Lee la salida de [`COMANDO`].
pub fn interpretar(salida: &str) -> Info {
    let partes = marcadores::partes(salida);
    let parte = |clave: &str| partes.get(clave).map(|t| t.trim()).unwrap_or("");
    let (ram, swap) = memoria(parte("MEMINFO"));
    Info {
        sistema: sistema(parte("OS"), parte("KERNEL"), parte("ARQUITECTURA")),
        actividad: actividad(parte("UPTIME"), parte("LOADAVG")),
        procesador: procesador(parte("CPUINFO"), parte("NPROC"), parte("LSCPU")),
        ram,
        swap,
        disco: disco(parte("DF")),
    }
}

// --- Textos -----------------------------------------------------------------

fn plural(cantidad: u64, singular: &str, varios: &str) -> String {
    format!("{cantidad} {}", if cantidad == 1 { singular } else { varios })
}

/// «3 días, 4 horas y 12 minutos».
pub fn duracion(segundos: Option<u64>) -> String {
    let Some(segundos) = segundos else {
        return NO_DISPONIBLE.to_owned();
    };
    let (dias, resto) = (segundos / 86400, segundos % 86400);
    let (horas, minutos) = (resto / 3600, resto % 3600 / 60);
    let mut trozos = Vec::new();
    if dias > 0 {
        trozos.push(plural(dias, "día", "días"));
    }
    if horas > 0 {
        trozos.push(plural(horas, "hora", "horas"));
    }
    if minutos > 0 || trozos.is_empty() {
        trozos.push(plural(minutos, "minuto", "minutos"));
    }
    match trozos.split_last() {
        Some((ultimo, antes)) if !antes.is_empty() => format!("{} y {ultimo}", antes.join(", ")),
        _ => trozos.concat(),
    }
}

fn con_porcentaje(parte: u64, total: u64) -> String {
    if total == 0 {
        return tamano_bytes(parte);
    }
    format!("{} ({:.0} %)", tamano_bytes(parte), parte as f64 * 100.0 / total as f64)
}

fn o_no_disponible(valor: Option<String>) -> String {
    valor.filter(|v| !v.is_empty()).unwrap_or_else(|| NO_DISPONIBLE.to_owned())
}

/// Un grupo de datos con su título.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bloque {
    pub titulo: &'static str,
    /// Pares etiqueta y valor.
    pub datos: Vec<(&'static str, String)>,
}

/// Lo que se muestra: bloques con pares etiqueta y valor.
pub fn secciones(info: &Info) -> Vec<Bloque> {
    let nada = || NO_DISPONIBLE.to_owned();
    let carga = info.actividad.carga.as_ref().map(|c| format!("{} (últimos 1, 5 y 15 minutos)", c.join(", ")));

    let datos_ram = match &info.ram {
        Some(ram) => vec![
            ("Total", tamano_bytes(ram.total)),
            ("En uso", con_porcentaje(ram.usado, ram.total)),
            ("Disponible", con_porcentaje(ram.disponible, ram.total)),
        ],
        None => vec![("Total", nada()), ("En uso", nada()), ("Disponible", nada())],
    };
    let datos_swap = match &info.swap {
        Some(swap) if swap.total > 0 => vec![
            ("Total", tamano_bytes(swap.total)),
            ("En uso", con_porcentaje(swap.usado, swap.total)),
            ("Libre", con_porcentaje(swap.libre, swap.total)),
        ],
        Some(_) => vec![("Total", "Sin memoria swap configurada".to_owned())],
        None => vec![("Total", nada())],
    };
    let datos_disco = match &info.disco {
        Some(raiz) => vec![
            ("Sistema de archivos", o_no_disponible(Some(raiz.dispositivo.clone()))),
            ("Tamaño total", tamano_bytes(raiz.total)),
            ("Espacio utilizado", con_porcentaje(raiz.usado, raiz.total)),
            ("Espacio disponible", con_porcentaje(raiz.disponible, raiz.total)),
        ],
        None => vec![("Tamaño total", nada()), ("Espacio utilizado", nada()), ("Espacio disponible", nada())],
    };

    vec![
        Bloque {
            titulo: "Sistema operativo",
            datos: vec![
                ("Sistema operativo", o_no_disponible(info.sistema.nombre.clone())),
                ("Kernel", o_no_disponible(info.sistema.kernel.clone())),
                ("Arquitectura", o_no_disponible(info.sistema.arquitectura.clone())),
            ],
        },
        Bloque {
            titulo: "Actividad",
            datos: vec![
                ("Tiempo encendido", duracion(info.actividad.segundos)),
                ("Carga promedio", o_no_disponible(carga)),
            ],
        },
        Bloque {
            titulo: "Procesador",
            datos: vec![
                ("Modelo", o_no_disponible(info.procesador.modelo.clone())),
                ("Núcleos físicos", o_no_disponible(info.procesador.fisicos.map(|n| n.to_string()))),
                ("Núcleos lógicos (hilos)", o_no_disponible(info.procesador.logicos.map(|n| n.to_string()))),
            ],
        },
        Bloque { titulo: "Memoria RAM", datos: datos_ram },
        Bloque { titulo: "Memoria swap", datos: datos_swap },
        Bloque { titulo: "Disco (raíz /)", datos: datos_disco },
    ]
}

/// Los bloques como texto: el título y una línea «Etiqueta: valor» por
/// dato, con una línea en blanco entre bloques.
pub fn texto(bloques: &[Bloque]) -> String {
    bloques
        .iter()
        .map(|bloque| {
            let mut lineas = vec![bloque.titulo.to_owned()];
            lineas.extend(bloque.datos.iter().map(|(etiqueta, valor)| format!("{etiqueta}: {valor}")));
            lineas.join("\n")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEBIAN: &str = "==CPUINFO==
processor\t: 0
model name\t: Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz
physical id\t: 0
core id\t\t: 0

processor\t: 1
model name\t: Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz
physical id\t: 0
core id\t\t: 0

processor\t: 2
model name\t: Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz
physical id\t: 0
core id\t\t: 1

processor\t: 3
model name\t: Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz
physical id\t: 0
core id\t\t: 1
==NPROC==
4
==LSCPU==
Architecture:        x86_64
Model name:          Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz
==OS==
PRETTY_NAME=\"Debian GNU/Linux 12 (bookworm)\"
NAME=\"Debian GNU/Linux\"
==KERNEL==
6.1.0-18-amd64
==ARQUITECTURA==
x86_64
==MEMINFO==
MemTotal:        8000000 kB
MemFree:         1000000 kB
MemAvailable:    6000000 kB
SwapTotal:       2000000 kB
SwapFree:        1500000 kB
==DF==
Filesystem     1024-blocks     Used Available Capacity Mounted on
/dev/sda1         51475068 20590028  28237364      43% /
==UPTIME==
273600.52 1000000.00
==LOADAVG==
0.15 0.10 0.05 1/234 5678
";

    // Alpine dentro de un contenedor: sin lscpu ni swap, df de busybox.
    const ALPINE: &str = "==CPUINFO==
processor\t: 0
==NPROC==
2
==LSCPU==
==OS==
NAME=\"Alpine Linux\"
VERSION_ID=3.19.1
PRETTY_NAME=\"Alpine Linux v3.19\"
==KERNEL==
6.1.0-18-amd64
==ARQUITECTURA==
x86_64
==MEMINFO==
MemTotal:        2048000 kB
MemAvailable:    1024000 kB
SwapTotal:             0 kB
SwapFree:              0 kB
==DF==
Filesystem           1024-blocks    Used Available Capacity Mounted on
overlay               51475068  20590028  28237364  43% /
==UPTIME==
59.9 100.0
==LOADAVG==
0.00 0.01 0.05 1/20 30
";

    fn valor(salida: &str, titulo: &str, etiqueta: &str) -> String {
        secciones(&interpretar(salida))
            .into_iter()
            .find(|b| b.titulo == titulo)
            .and_then(|b| b.datos.into_iter().find(|(e, _)| *e == etiqueta))
            .map(|(_, v)| v)
            .unwrap_or_else(|| panic!("no hay {titulo} / {etiqueta}"))
    }

    #[test]
    fn debian_completo() {
        let info = interpretar(DEBIAN);
        assert_eq!(
            info.procesador,
            Procesador {
                modelo: Some("Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz".into()),
                fisicos: Some(2),
                logicos: Some(4)
            }
        );
        assert_eq!(info.sistema.nombre.as_deref(), Some("Debian GNU/Linux 12 (bookworm)"));
        assert_eq!(
            info.ram,
            Some(Ram { total: 8000000 * 1024, usado: 2000000 * 1024, disponible: 6000000 * 1024 })
        );
        assert_eq!(info.swap.unwrap().usado, 500000 * 1024);
        let disco = info.disco.unwrap();
        assert_eq!(disco.dispositivo, "/dev/sda1");
        assert_eq!(disco.total, 51475068 * 1024);
        assert_eq!(info.actividad.segundos, Some(273600));
    }

    #[test]
    fn textos() {
        assert_eq!(valor(DEBIAN, "Actividad", "Tiempo encendido"), "3 días y 4 horas");
        assert_eq!(
            valor(DEBIAN, "Actividad", "Carga promedio"),
            "0.15, 0.10, 0.05 (últimos 1, 5 y 15 minutos)"
        );
        assert_eq!(valor(DEBIAN, "Memoria RAM", "En uso"), "1.9 GB (25 %)");
        assert_eq!(valor(DEBIAN, "Disco (raíz /)", "Espacio disponible"), "26.9 GB (55 %)");
        assert_eq!(valor(DEBIAN, "Disco (raíz /)", "Sistema de archivos"), "/dev/sda1");
    }

    #[test]
    fn alpine_sin_lscpu_ni_swap() {
        assert_eq!(valor(ALPINE, "Procesador", "Modelo"), NO_DISPONIBLE);
        assert_eq!(valor(ALPINE, "Procesador", "Núcleos físicos"), NO_DISPONIBLE);
        assert_eq!(valor(ALPINE, "Procesador", "Núcleos lógicos (hilos)"), "2");
        assert_eq!(valor(ALPINE, "Memoria swap", "Total"), "Sin memoria swap configurada");
        assert_eq!(valor(ALPINE, "Sistema operativo", "Sistema operativo"), "Alpine Linux v3.19");
        assert_eq!(valor(ALPINE, "Actividad", "Tiempo encendido"), "0 minutos");
    }

    #[test]
    fn salida_vacia_no_falla() {
        let bloques = secciones(&interpretar(""));
        assert_eq!(bloques.len(), 6);
        assert!(bloques.iter().flat_map(|b| &b.datos).all(|(_, v)| v == NO_DISPONIBLE));
    }

    #[test]
    fn formas_de_la_duracion() {
        assert_eq!(duracion(Some(60)), "1 minuto");
        assert_eq!(duracion(Some(3600 + 120)), "1 hora y 2 minutos");
        assert_eq!(duracion(Some(86400 * 2 + 3600 * 3 + 60 * 4)), "2 días, 3 horas y 4 minutos");
        assert_eq!(duracion(Some(0)), "0 minutos");
        assert_eq!(duracion(Some(90061)), "1 día, 1 hora y 1 minuto");
        assert_eq!(duracion(None), NO_DISPONIBLE);
    }

    #[test]
    fn sin_nproc_cuenta_los_procesadores_de_cpuinfo_y_los_nucleos_de_lscpu() {
        let salida = "==CPUINFO==\nprocessor : 0\nprocessor : 1\nHardware : BCM2835\n==NPROC==\n==LSCPU==\n\
                      Core(s) per socket: 4\nSocket(s): 2\n";
        let cpu = interpretar(salida).procesador;
        assert_eq!(cpu, Procesador { modelo: Some("BCM2835".into()), fisicos: Some(8), logicos: Some(2) });
    }

    #[test]
    fn sin_memavailable_suma_libre_buffers_y_cache() {
        let salida = "==MEMINFO==\nMemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 250 kB\n";
        let info = interpretar(salida);
        assert_eq!(info.ram, Some(Ram { total: 1000 * 1024, usado: 600 * 1024, disponible: 400 * 1024 }));
        assert_eq!(info.swap, None);
    }

    #[test]
    fn sin_pretty_name_usa_nombre_y_version() {
        let info = interpretar("==OS==\nNAME='Mi Linux'\nVERSION=\"7 (Siete)\"\n");
        assert_eq!(info.sistema.nombre.as_deref(), Some("Mi Linux 7 (Siete)"));
    }

    #[test]
    fn el_dispositivo_de_df_puede_tener_espacios() {
        let info = interpretar("==DF==\nFilesystem 1024-blocks Used Available Capacity Mounted on\nmi disco 100 40 60 40% /\n");
        let disco = info.disco.unwrap();
        assert_eq!(disco.dispositivo, "mi disco");
        assert_eq!((disco.total, disco.usado, disco.disponible), (102400, 40960, 61440));
    }

    #[test]
    fn el_texto_tiene_un_bloque_por_parrafo() {
        let bloques = vec![
            Bloque { titulo: "Uno", datos: vec![("A", "1".into()), ("B", "2".into())] },
            Bloque { titulo: "Dos", datos: vec![("C", "3".into())] },
        ];
        assert_eq!(texto(&bloques), "Uno\nA: 1\nB: 2\n\nDos\nC: 3");
    }

    #[test]
    fn el_comando_y_el_aviso_son_los_del_original() {
        assert!(COMANDO.starts_with("echo '==CPUINFO=='; cat /proc/cpuinfo 2>/dev/null; echo '==NPROC=='; nproc"));
        assert!(COMANDO.ends_with("echo '==LOADAVG=='; cat /proc/loadavg 2>/dev/null; exit 0"));
        assert!(COMANDO.contains("echo '==DF=='; LC_ALL=C df -P -k / 2>/dev/null; "));
        assert_eq!(
            aviso_contenedor("web"),
            "Está dentro del contenedor web. El procesador, la memoria, el tiempo encendido y la carga que se \
             muestran son los del servidor anfitrión, que el contenedor comparte. El disco es el sistema de \
             archivos raíz del contenedor."
        );
    }
}
