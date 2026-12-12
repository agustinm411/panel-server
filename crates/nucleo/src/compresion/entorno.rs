//! Qué puede hacer el servidor: herramientas instaladas, vCPU y memoria.

use std::collections::{BTreeMap, BTreeSet};

use crate::shell::citar;

#[cfg(test)]
mod tests;

pub const KIB: u64 = 1024;
pub const MIB: u64 = 1024 * 1024;
pub const GIB: u64 = 1024 * 1024 * 1024;

/// Binarios que se buscan en el servidor. `dd` no comprime nada: mide
/// cuánto se lleva leído del archivo al descomprimir.
pub const BINARIOS: [&str; 21] = [
    "tar", "gzip", "pigz", "bzip2", "pbzip2", "lbzip2", "xz", "zstd", "lz4", "lzop", "lzip", "plzip", "brotli",
    "7zz", "7z", "7za", "zip", "unzip", "rar", "unrar", "dd",
];

// Una sola ida y vuelta. Sale una línea por binario encontrado, más las
// vCPU y la memoria del servidor, que son los dos límites reales de lo que
// el usuario puede pedir.
const SCRIPT_DETECCION: &str = r#"
export PATH="$PATH:/usr/sbin:/sbin:/usr/local/bin:/usr/local/sbin:/opt/bin"
for b in BINARIOS; do
  p=$(command -v "$b" 2>/dev/null) || continue
  [ -n "$p" ] || continue
  # bzip2 no entiende --version: comprime la entrada y escupe binario. Se
  # deja solo texto imprimible, sin la barra que separa los campos, y
  # acotado: de esta línea únicamente se lee el número de versión.
  v=$("$b" --version </dev/null 2>&1 | head -n 1 | tr -cd '[:print:]' | tr -d '|' | cut -c1-120)
  echo "bin|$b|$p|$v"
done
echo "cpus|$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null \
  || grep -c '^processor' /proc/cpuinfo 2>/dev/null || echo 1)"
echo "mem|$(awk '/^MemTotal:/{print $2*1024}' /proc/meminfo 2>/dev/null)|$(awk '/^MemAvailable:/{print $2*1024}' /proc/meminfo 2>/dev/null)"
tar --version </dev/null 2>/dev/null | head -n 1 | grep -qi 'gnu tar' && echo "cap|tar-gnu"
dd if=/dev/null of=/dev/null status=progress >/dev/null 2>&1 && echo "cap|dd-progreso"
true
"#;

/// El comando que averigua todo lo que guarda un `Entorno`.
pub fn cmd_deteccion() -> String {
    format!("sh -c {}", citar(&SCRIPT_DETECCION.replace("BINARIOS", &BINARIOS.join(" "))))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Herramienta {
    pub clave: String,
    pub ruta: String,
    pub version: String,
}

impl Herramienta {
    /// La versión como números, para poder comparar: el primer grupo de
    /// dígitos separados por puntos que aparezca.
    pub fn numero_version(&self) -> Vec<u64> {
        let bytes = self.version.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if !bytes[i].is_ascii_digit() {
                i += 1;
                continue;
            }
            let mut fin = i;
            let mut puntos = 0;
            loop {
                while fin < bytes.len() && bytes[fin].is_ascii_digit() {
                    fin += 1;
                }
                let sigue = fin + 1 < bytes.len() && bytes[fin] == b'.' && bytes[fin + 1].is_ascii_digit();
                if !sigue {
                    break;
                }
                puntos += 1;
                fin += 1;
            }
            if puntos > 0 {
                return self.version[i..fin].split('.').map(|p| p.parse().unwrap_or(u64::MAX)).collect();
            }
            i = fin;
        }
        Vec::new()
    }
}

/// Lo que el servidor puede hacer: herramientas, vCPU y memoria.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entorno {
    pub herramientas: BTreeMap<String, Herramienta>,
    pub cpus: u64,
    pub memoria_total: u64,
    pub memoria_disponible: u64,
    pub capacidades: BTreeSet<String>,
}

impl Default for Entorno {
    fn default() -> Self {
        Self {
            herramientas: BTreeMap::new(),
            cpus: 1,
            memoria_total: 0,
            memoria_disponible: 0,
            capacidades: BTreeSet::new(),
        }
    }
}

impl Entorno {
    /// Están todas las herramientas indicadas.
    pub fn tiene(&self, claves: &[&str]) -> bool {
        claves.iter().all(|clave| self.herramientas.contains_key(*clave))
    }

    /// La primera herramienta presente, en orden de preferencia.
    pub fn alguna(&self, claves: &[&'static str]) -> Option<&'static str> {
        claves.iter().copied().find(|clave| self.herramientas.contains_key(*clave))
    }

    pub fn version(&self, clave: &str) -> Vec<u64> {
        self.herramientas.get(clave).map(Herramienta::numero_version).unwrap_or_default()
    }

    /// zstd solo comprime en paralelo si se compiló con multihilo, y lo
    /// dice su propio cartel de versión.
    pub fn zstd_mt(&self) -> bool {
        self.herramientas.get("zstd").is_some_and(|h| h.version.to_lowercase().contains("multi-thread"))
    }

    /// xz comprime en paralelo desde la versión 5.2.
    pub fn xz_mt(&self) -> bool {
        self.version("xz") >= vec![5, 2]
    }

    /// El `dd` del servidor sabe informar lo que lleva copiado. Es la única
    /// forma portátil de saber cuánto se lleva descomprimido.
    pub fn dd_progreso(&self) -> bool {
        self.capacidades.contains("dd-progreso")
    }

    /// Con cuánta memoria se puede contar.
    pub fn memoria_util(&self) -> u64 {
        if self.memoria_disponible > 0 { self.memoria_disponible } else { self.memoria_total }
    }
}

fn entero(texto: &str, respaldo: u64) -> u64 {
    match texto.trim().parse::<f64>() {
        Ok(valor) if valor.is_finite() && valor >= 0.0 => valor as u64,
        _ => respaldo,
    }
}

/// Arma el `Entorno` con la salida de `cmd_deteccion`.
pub fn detectar(salida: &str) -> Entorno {
    let mut entorno = Entorno::default();
    for linea in salida.lines() {
        let partes: Vec<&str> = linea.split('|').collect();
        match partes[0] {
            "bin" if partes.len() >= 4 && !partes[2].is_empty() => {
                let herramienta = Herramienta {
                    clave: partes[1].to_owned(),
                    ruta: partes[2].to_owned(),
                    version: partes[3..].join("|").trim().to_owned(),
                };
                entorno.herramientas.insert(herramienta.clave.clone(), herramienta);
            }
            "cpus" if partes.len() >= 2 => entorno.cpus = entero(partes[1], 1).max(1),
            "mem" if partes.len() >= 3 => {
                entorno.memoria_total = entero(partes[1], 0);
                entorno.memoria_disponible = entero(partes[2], 0);
            }
            "cap" if partes.len() >= 2 => {
                entorno.capacidades.insert(partes[1].to_owned());
            }
            _ => {}
        }
    }
    entorno
}

pub fn tamano_legible(bytes: u64) -> String {
    let mut valor = bytes as f64;
    for unidad in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if valor < 1024.0 || unidad == "TiB" {
            return if unidad == "B" || valor == valor.trunc() {
                format!("{valor:.0} {unidad}")
            } else {
                format!("{valor:.1} {unidad}")
            };
        }
        valor /= 1024.0;
    }
    unreachable!()
}

fn con_sufijo(bytes: u64, sufijos: [&str; 3]) -> String {
    if bytes >= GIB && bytes.is_multiple_of(GIB) {
        format!("{}{}", bytes / GIB, sufijos[0])
    } else if bytes >= MIB && bytes.is_multiple_of(MIB) {
        format!("{}{}", bytes / MIB, sufijos[1])
    } else {
        format!("{}{}", bytes / KIB, sufijos[2])
    }
}

/// El tamaño como lo escriben los compresores: 64MiB, 256KiB, 1GiB.
pub fn sufijo(bytes: u64) -> String {
    con_sufijo(bytes, ["GiB", "MiB", "KiB"])
}

/// El mismo tamaño en la notación de 7-Zip y rar: 64m, 256k, 1g.
pub fn sufijo_corto(bytes: u64) -> String {
    con_sufijo(bytes, ["g", "m", "k"])
}

/// Las potencias de dos entre los dos tamaños, ambos incluidos.
pub fn potencias(minimo: u64, maximo: u64) -> Vec<u64> {
    std::iter::successors(Some(minimo), |v| v.checked_mul(2)).take_while(|v| *v <= maximo).collect()
}
