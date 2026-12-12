//! Los compresores de flujo: lo que tar enchufa con
//! `--use-compress-program`, y lo que abre un archivo suelto (.gz, .xz).
//!
//! Cuando hay una versión paralela del mismo compresor (`pigz` por `gzip`,
//! `pbzip2` por `bzip2`) se usa esa, que es idéntica en formato y aprovecha
//! las vCPU del servidor.

use super::entorno::{Entorno, GIB, KIB, MIB, potencias, sufijo, sufijo_corto, tamano_legible};
use super::parametros::{self, Parametro, Valor, Valores};
use crate::shell::citar;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compresor {
    Sin,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    Lz4,
    Lzop,
    Lzip,
    Brotli,
}

pub const TODOS: [Compresor; 9] = [
    Compresor::Sin,
    Compresor::Gzip,
    Compresor::Bzip2,
    Compresor::Xz,
    Compresor::Zstd,
    Compresor::Lz4,
    Compresor::Lzop,
    Compresor::Lzip,
    Compresor::Brotli,
];

/// Diccionario que usa cada preajuste de xz, para estimar la memoria
/// cuando el usuario no elige uno a mano.
const DICCIONARIO_XZ: [u64; 10] =
    [256 * KIB, MIB, 2 * MIB, 4 * MIB, 4 * MIB, 8 * MIB, 8 * MIB, 16 * MIB, 32 * MIB, 64 * MIB];

fn opcion(etiqueta: &str, valor: Valor) -> (String, Valor) {
    (etiqueta.to_owned(), valor)
}

fn limite_memoria(limites: Vec<u64>, ayuda: &str) -> Parametro {
    let mut opciones = vec![opcion("Sin límite", Valor::Nada)];
    opciones.extend(limites.into_iter().map(|v| (tamano_legible(v), Valor::Entero(v))));
    Parametro::eleccion("memoria", "Límite de memoria:", opciones, Valor::Nada).con_ayuda(ayuda)
}

impl Compresor {
    pub fn nombre(self) -> &'static str {
        match self {
            Self::Sin => "Sin compresión",
            Self::Gzip => "gzip",
            Self::Bzip2 => "bzip2",
            Self::Xz => "xz (LZMA2)",
            Self::Zstd => "zstd",
            Self::Lz4 => "lz4",
            Self::Lzop => "lzop",
            Self::Lzip => "lzip",
            Self::Brotli => "brotli",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Sin => "",
            Self::Gzip => ".gz",
            Self::Bzip2 => ".bz2",
            Self::Xz => ".xz",
            Self::Zstd => ".zst",
            Self::Lz4 => ".lz4",
            Self::Lzop => ".lzo",
            Self::Lzip => ".lz",
            Self::Brotli => ".br",
        }
    }

    /// En orden de preferencia: primero los paralelos.
    fn binarios(self) -> &'static [&'static str] {
        match self {
            Self::Sin => &["tar"],
            Self::Gzip => &["pigz", "gzip"],
            Self::Bzip2 => &["pbzip2", "lbzip2", "bzip2"],
            Self::Xz => &["xz"],
            Self::Zstd => &["zstd"],
            Self::Lz4 => &["lz4"],
            Self::Lzop => &["lzop"],
            Self::Lzip => &["plzip", "lzip"],
            Self::Brotli => &["brotli"],
        }
    }

    /// Nivel mínimo, máximo y predeterminado.
    fn niveles(self) -> (u64, u64, u64) {
        match self {
            Self::Bzip2 => (1, 9, 9),
            Self::Xz | Self::Lzip => (0, 9, 6),
            Self::Zstd => (1, 22, 3),
            Self::Lz4 => (1, 12, 1),
            Self::Lzop => (1, 9, 3),
            Self::Brotli => (0, 11, 11),
            Self::Sin | Self::Gzip => (1, 9, 6),
        }
    }

    fn notas_nivel(self) -> &'static [(u64, &'static str)] {
        match self {
            Self::Bzip2 => &[(1, "bloques de 100 kB, la más rápida"), (9, "bloques de 900 kB, la más alta")],
            Self::Zstd => &[(19, "la más alta sin --ultra"), (20, "ultra"), (21, "ultra"), (22, "ultra, la más alta")],
            Self::Lz4 => &[(9, "a partir de aquí usa el modo de alta compresión"), (12, "la más alta")],
            _ => &[],
        }
    }

    pub fn binario(self, entorno: &Entorno) -> Option<&'static str> {
        entorno.alguna(self.binarios())
    }

    pub fn disponible(self, entorno: &Entorno) -> bool {
        self.binario(entorno).is_some()
    }

    pub fn etiqueta(self, entorno: &Entorno) -> String {
        match self.binario(entorno) {
            Some(binario) if self != Self::Sin && Some(&binario) != self.binarios().last() => {
                format!("{} ({binario}, multihilo)", self.nombre())
            }
            _ => self.nombre().to_owned(),
        }
    }

    /// La bandera con que este compresor recibe la cantidad de hilos, si
    /// el binario del servidor trabaja en paralelo.
    pub fn bandera_hilos(self, entorno: &Entorno) -> Option<&'static str> {
        match self {
            Self::Xz => entorno.xz_mt().then_some("--threads="),
            Self::Zstd => entorno.zstd_mt().then_some("-T"),
            _ => match self.binario(entorno) {
                Some("pigz" | "pbzip2") => Some("-p"),
                Some("lbzip2" | "plzip") => Some("-n"),
                _ => None,
            },
        }
    }

    pub fn parametros(self, entorno: &Entorno) -> Vec<Parametro> {
        if self == Self::Sin {
            return Vec::new();
        }
        let (minimo, maximo, predeterminado) = self.niveles();
        let mut lista = vec![parametros::nivel(minimo, maximo, predeterminado, self.notas_nivel())];
        if self.bandera_hilos(entorno).is_some() {
            lista.push(parametros::hilos(entorno));
        }
        match self {
            Self::Gzip => {
                if self.binario(entorno) == Some("pigz") {
                    // pigz agrega el nivel 11, que usa zopfli: comprime algo
                    // más y tarda muchísimo.
                    lista[0].opciones.push(opcion("11 - zopfli, extremadamente lento", Valor::Entero(11)));
                }
                lista.push(Parametro::casilla("rsyncable", "Compatible con rsync (--rsyncable)", false).con_ayuda(
                    "Comprime un poco menos, pero al cambiar una parte del contenido rsync solo transfiere esa parte.",
                ));
            }
            Self::Xz => {
                lista.push(
                    Parametro::casilla("extremo", "Compresión extrema (-e)", false).con_ayuda(
                        "Aprieta más sin cambiar el diccionario. Tarda bastante más y no siempre mejora.",
                    ),
                );
                lista.push(parametros::diccionario(64 * KIB, 512 * MIB));
                lista.push(limite_memoria(
                    Self::limites_xz(entorno),
                    "Si la compresión necesitara más, xz baja los parámetros en vez de fallar.",
                ));
            }
            Self::Zstd => {
                lista.push(parametros::diccionario_con(
                    4 * MIB,
                    2 * GIB,
                    "Ventana (--long):",
                    "Cuánto contenido anterior mira zstd para encontrar repeticiones. Para descomprimir hace falta \
                     la misma memoria.",
                ));
                lista.push(
                    Parametro::casilla("adaptativo", "Ajustar el nivel al vuelo (--adapt)", false)
                        .con_ayuda("Baja el nivel si el disco o la red no dan abasto."),
                );
            }
            Self::Lz4 => {
                lista.push(Parametro::eleccion(
                    "bloque",
                    "Tamaño de bloque:",
                    vec![
                        opcion("Predeterminado", Valor::Nada),
                        opcion("64 KiB (-B4)", Valor::Entero(4)),
                        opcion("256 KiB (-B5)", Valor::Entero(5)),
                        opcion("1 MiB (-B6)", Valor::Entero(6)),
                        opcion("4 MiB (-B7)", Valor::Entero(7)),
                    ],
                    Valor::Nada,
                ));
                lista.push(Parametro::casilla("descompresion", "Favorecer la velocidad al descomprimir", false));
            }
            Self::Brotli => {
                lista[0].etiqueta = "Calidad:".to_owned();
                let mut opciones = vec![opcion("Predeterminada (4 MiB)", Valor::Nada)];
                opciones.extend((16..=30).map(|n| (tamano_legible(1 << n), Valor::Entero(n))));
                lista.push(Parametro::eleccion("ventana", "Ventana:", opciones, Valor::Nada).con_ayuda(
                    "Por encima de 16 MiB usa --large_window, que solo entienden las versiones nuevas de brotli.",
                ));
            }
            _ => {}
        }
        lista
    }

    pub fn parametros_extraer(self, entorno: &Entorno) -> Vec<Parametro> {
        match self {
            Self::Xz => vec![limite_memoria(Self::limites_xz(entorno), "")],
            Self::Zstd => {
                let mut lista = Vec::new();
                if entorno.zstd_mt() {
                    lista.push(parametros::hilos(entorno));
                }
                lista.push(limite_memoria(
                    potencias(64 * MIB, 2 * GIB),
                    "Un archivo creado con ventana grande necesita esa misma memoria para abrirse.",
                ));
                lista
            }
            _ => Vec::new(),
        }
    }

    fn limites_xz(entorno: &Entorno) -> Vec<u64> {
        let tope = if entorno.memoria_total > 0 { entorno.memoria_total } else { 4 * GIB };
        potencias(64 * MIB, 64 * GIB).into_iter().filter(|v| *v <= tope).collect()
    }

    fn con_hilos(self, valores: &Valores, entorno: &Entorno) -> Option<String> {
        let hilos = valores.entero_o("hilos", 1);
        self.bandera_hilos(entorno).filter(|_| hilos > 0).map(|bandera| format!("{bandera}{hilos}"))
    }

    fn opciones(self, valores: &Valores, entorno: &Entorno) -> Vec<String> {
        let nivel = valores.entero_o("nivel", self.niveles().2);
        let mut opciones = Vec::new();
        match self {
            Self::Xz => {
                let extremo = if valores.si("extremo", false) { "e" } else { "" };
                // El diccionario a medida reemplaza al preajuste: hay que
                // darle los dos datos a --lzma2 en la misma opción.
                match valores.entero("diccionario").filter(|d| *d > 0) {
                    Some(diccionario) => {
                        opciones.push(format!("--lzma2=preset={nivel}{extremo},dict={}", sufijo(diccionario)))
                    }
                    None => opciones.push(format!("-{nivel}{extremo}")),
                }
                if entorno.xz_mt() {
                    opciones.push(format!("--threads={}", valores.entero_o("hilos", 1)));
                }
                if let Some(limite) = valores.entero("memoria").filter(|l| *l > 0) {
                    opciones.push(format!("--memlimit-compress={}", sufijo(limite)));
                }
            }
            Self::Zstd => {
                if nivel > 19 {
                    // Sin --ultra, zstd rechaza los niveles 20 a 22.
                    opciones.push("--ultra".to_owned());
                }
                opciones.push(format!("-{nivel}"));
                if entorno.zstd_mt() {
                    opciones.push(format!("-T{}", valores.entero_o("hilos", 1)));
                }
                if let Some(ventana) = valores.entero("diccionario").filter(|v| *v > 0) {
                    opciones.push(format!("--long={}", ventana.ilog2()));
                }
                if valores.si("adaptativo", false) {
                    opciones.push("--adapt".to_owned());
                }
            }
            Self::Brotli => {
                opciones.push(format!("-q{nivel}"));
                if let Some(ventana) = valores.entero("ventana").filter(|v| *v > 0) {
                    opciones.push(if ventana > 24 {
                        format!("--large_window={ventana}")
                    } else {
                        format!("--lgwin={ventana}")
                    });
                }
            }
            _ => {
                opciones.push(format!("-{nivel}"));
                opciones.extend(self.con_hilos(valores, entorno));
                if self == Self::Gzip && valores.si("rsyncable", false) {
                    opciones.push("--rsyncable".to_owned());
                }
                if self == Self::Lz4 {
                    if let Some(bloque) = valores.entero("bloque").filter(|b| *b > 0) {
                        opciones.push(format!("-B{bloque}"));
                    }
                    if valores.si("descompresion", false) {
                        opciones.push("--favor-decSpeed".to_owned());
                    }
                }
            }
        }
        opciones
    }

    fn opciones_extraer(self, valores: &Valores, entorno: &Entorno) -> Vec<String> {
        let mut opciones = Vec::new();
        match self {
            Self::Xz => {
                if entorno.xz_mt() {
                    opciones.push(format!("--threads={}", valores.entero_o("hilos", 1)));
                }
                if let Some(limite) = valores.entero("memoria").filter(|l| *l > 0) {
                    opciones.push(format!("--memlimit-decompress={}", sufijo(limite)));
                }
            }
            Self::Zstd => {
                if entorno.zstd_mt() {
                    opciones.push(format!("-T{}", valores.entero_o("hilos", 1)));
                }
                if let Some(limite) = valores.entero("memoria").filter(|l| *l > 0) {
                    opciones.push(format!("--memory={}", sufijo_corto(limite)));
                }
            }
            _ => opciones.extend(self.con_hilos(valores, entorno)),
        }
        opciones
    }

    fn con_binario(self, entorno: &Entorno, opciones: Vec<String>) -> String {
        let mut partes = vec![self.binario(entorno).unwrap_or(self.binarios()[self.binarios().len() - 1]).to_owned()];
        partes.extend(opciones);
        partes.join(" ")
    }

    /// Lo que va en `tar --use-compress-program`: el binario con sus
    /// opciones. Vacío si no hay compresión.
    pub fn filtro(self, valores: &Valores, entorno: &Entorno) -> String {
        if self == Self::Sin {
            return String::new();
        }
        self.con_binario(entorno, self.opciones(valores, entorno))
    }

    pub fn filtro_extraer(self, valores: &Valores, entorno: &Entorno) -> String {
        if self == Self::Sin {
            return String::new();
        }
        self.con_binario(entorno, self.opciones_extraer(valores, entorno))
    }

    /// Descomprimir un archivo que no es un tar, sino un solo archivo.
    /// `por_tuberia` deja que el contenido entre por la entrada estándar,
    /// que es como se lo pasa `dd` cuando hay que medir el avance.
    pub fn comando_suelto(
        self,
        valores: &Valores,
        entorno: &Entorno,
        origen: &str,
        destino: &str,
        por_tuberia: bool,
    ) -> String {
        let mut opciones = vec!["-d".to_owned(), "-c".to_owned()];
        opciones.extend(self.opciones_extraer(valores, entorno));
        if !por_tuberia {
            opciones.extend(["--".to_owned(), citar(origen)]);
        }
        format!("{} > {}", self.con_binario(entorno, opciones), citar(destino))
    }

    /// Memoria aproximada que va a usar la compresión, en bytes.
    pub fn memoria_estimada(self, valores: &Valores, _entorno: &Entorno) -> u64 {
        let hilos = valores.entero_o("hilos", 1).max(1);
        let nivel = valores.entero_o("nivel", self.niveles().2);
        match self {
            // bzip2 necesita unas 7,6 veces el tamaño de bloque por hilo.
            Self::Bzip2 => (nivel * 100_000 * 76 / 10).saturating_mul(hilos),
            // xz documenta algo más de 10 veces el diccionario por hilo.
            Self::Xz => {
                let diccionario = valores
                    .entero("diccionario")
                    .filter(|d| *d > 0)
                    .unwrap_or_else(|| DICCIONARIO_XZ.get(nivel as usize).copied().unwrap_or(8 * MIB));
                (diccionario * 21 / 2).saturating_mul(hilos)
            }
            Self::Zstd => {
                let ventana = valores
                    .entero("diccionario")
                    .filter(|v| *v > 0)
                    .unwrap_or_else(|| (1u64 << (17 + nivel / 2).min(27)).min(128 * MIB));
                (ventana * 9 / 2).saturating_mul(hilos)
            }
            _ => 0,
        }
    }
}
