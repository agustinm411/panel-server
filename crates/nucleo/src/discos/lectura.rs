//! Lectura de las partes de la salida: `lsblk -P`, las particiones de
//! `/sys`, `df` y la lista de herramientas.

use std::collections::{BTreeSet, HashMap};

/// Un dispositivo como lo da `lsblk -P`, con los nombres de sus columnas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dispositivo {
    pub name: String,
    pub kname: String,
    pub pkname: String,
    pub tipo: String,
    pub size: String,
    pub fstype: String,
    pub mountpoint: String,
    pub label: String,
    pub uuid: String,
    pub ro: Option<String>,
}

fn hexadecimal(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|d| d as u8)
}

/// Un valor de `lsblk -P`, que escapa lo no imprimible como `\xNN`.
pub fn decodificar(valor: &str) -> String {
    let crudo = valor.as_bytes();
    let mut salida = Vec::with_capacity(crudo.len());
    let mut i = 0;
    while i < crudo.len() {
        if crudo[i] == b'\\'
            && crudo.get(i + 1) == Some(&b'x')
            && let (Some(alto), Some(bajo)) =
                (crudo.get(i + 2).copied().and_then(hexadecimal), crudo.get(i + 3).copied().and_then(hexadecimal))
        {
            salida.push(alto * 16 + bajo);
            i += 4;
        } else {
            salida.push(crudo[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&salida).into_owned()
}

/// Los pares `CLAVE="valor"` de una línea. La clave son mayúsculas y dos
/// puntos; dentro del valor, una barra invertida escapa lo que sigue (y
/// queda tal cual: de los escapes se ocupa [`decodificar`]).
fn pares(linea: &str) -> Vec<(&str, &str)> {
    let bytes = linea.as_bytes();
    let de_clave = |b: u8| b.is_ascii_uppercase() || b == b':';
    let mut resultado = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !de_clave(bytes[i]) {
            i += 1;
            continue;
        }
        let inicio = i;
        while i < bytes.len() && de_clave(bytes[i]) {
            i += 1;
        }
        if !(bytes.get(i) == Some(&b'=') && bytes.get(i + 1) == Some(&b'"')) {
            // No era una clave: se sigue mirando desde la letra siguiente.
            i = inicio + 1;
            continue;
        }
        let comienzo = i + 2;
        let mut j = comienzo;
        let mut cerrado = false;
        while j < bytes.len() {
            match bytes[j] {
                b'\\' if j + 1 < bytes.len() => j += 2,
                b'"' => {
                    cerrado = true;
                    break;
                }
                _ => j += 1,
            }
        }
        if !cerrado {
            i = inicio + 1;
            continue;
        }
        // Los cortes caen en caracteres ASCII: son límites válidos.
        resultado.push((&linea[inicio..i], &linea[comienzo..j]));
        i = j + 1;
    }
    resultado
}

/// Los dispositivos de `lsblk -P`, en el orden del árbol.
pub fn leer_lsblk(texto: &str) -> Vec<Dispositivo> {
    let mut dispositivos = Vec::new();
    for linea in texto.lines() {
        let mut d = Dispositivo::default();
        for (clave, valor) in pares(linea) {
            let valor = decodificar(valor);
            match clave {
                "NAME" => d.name = valor,
                "KNAME" => d.kname = valor,
                "PKNAME" => d.pkname = valor,
                "TYPE" => d.tipo = valor,
                "SIZE" => d.size = valor,
                "FSTYPE" => d.fstype = valor,
                "MOUNTPOINT" => d.mountpoint = valor,
                "LABEL" => d.label = valor,
                "UUID" => d.uuid = valor,
                "RO" => d.ro = Some(valor),
                _ => {}
            }
        }
        if !d.kname.is_empty() {
            dispositivos.push(d);
        }
    }
    dispositivos
}

/// Número, inicio y tamaño de una partición, en sectores de 512 bytes.
pub type Particion = (u64, u64, u64);

/// `{kname: (número, inicio, tamaño)}`.
pub fn leer_particiones(texto: &str) -> HashMap<String, Particion> {
    let mut resultado = HashMap::new();
    for linea in texto.lines() {
        let trozos: Vec<&str> = linea.split_whitespace().collect();
        let [nombre, numero, inicio, tamano] = trozos.as_slice() else {
            continue;
        };
        let leer = |t: &str| t.bytes().all(|b| b.is_ascii_digit()).then(|| t.parse::<u64>().ok()).flatten();
        if let (Some(numero), Some(inicio), Some(tamano)) = (leer(numero), leer(inicio), leer(tamano)) {
            resultado.insert((*nombre).to_owned(), (numero, inicio, tamano));
        }
    }
    resultado
}

/// Total, usado y libre en bytes, y el porcentaje como lo da `df`.
pub type Uso = (u64, u64, u64, String);

/// `{punto de montaje: uso}`.
pub fn leer_df(texto: &str) -> HashMap<String, Uso> {
    let mut resultado = HashMap::new();
    for linea in texto.lines().skip(1) {
        let trozos: Vec<&str> = linea.split_whitespace().collect();
        if trozos.len() < 6 {
            continue;
        }
        // El punto de montaje puede tener espacios: es todo lo que sigue.
        let punto = trozos[5..].join(" ");
        let bytes = |t: &str| entero(t).saturating_mul(1024);
        resultado.insert(punto, (bytes(trozos[1]), bytes(trozos[2]), bytes(trozos[3]), trozos[4].to_owned()));
    }
    resultado
}

pub fn leer_herramientas(texto: &str) -> BTreeSet<String> {
    texto.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect()
}

/// El número del texto, o 0 si no lo es.
pub fn entero(texto: &str) -> u64 {
    texto.trim().parse().unwrap_or(0)
}
