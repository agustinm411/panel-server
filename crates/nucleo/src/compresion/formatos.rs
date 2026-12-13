//! Los formatos de archivo comprimido: qué parámetros tiene cada uno y con
//! qué comando se crea y se abre.
//!
//! Un formato aparece en la lista solo si están todas sus piezas: `.tar.zst`
//! necesita `tar` y `zstd`, `.zip` necesita `zip` o 7-Zip. Y lo mismo por
//! separado para descomprimir, porque hay formatos que el servidor puede
//! abrir pero no crear: `unrar` sin `rar` es el caso habitual.
//!
//! Ningún comando lleva la contraseña: 7-Zip y rar la piden y la leen de
//! su entrada. `zip` y `unzip` no saben hacerlo, así que un zip cifrado se
//! crea y se abre con 7-Zip (que además cifra con AES-256 y no con el
//! cifrado clásico de PKZIP, que está roto).

use super::compresores::{Compresor, TODOS};
use super::entorno::{Entorno, GIB, KIB, MIB, sufijo_corto};
use super::parametros::{self, Parametro, Tipo, Valor, Valores};
use crate::rutas;
use crate::shell::citar;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Formato {
    /// tar con un compresor de flujo enchufado, o sin ninguno.
    Tar(Compresor),
    /// Un archivo suelto comprimido (.gz, .xz, .zst): solo se descomprime.
    Flujo(Compresor),
    SieteZ,
    Zip,
    Rar,
}

/// Palabra con la que tar marca sus puntos de control. La elegimos
/// nosotros para que el mensaje no dependa del idioma del servidor.
pub const MARCA_TAR: &str = "avance";

/// Cada cuántos registros informa tar. Un registro son 10 KiB, así que el
/// avance llega cada 5 MiB.
const REGISTROS_CHECKPOINT: u32 = 500;

const SOBRESCRIBIR: &str = "Sobrescribir los archivos que ya existan";

const NIVELES_7Z: [(u64, &str); 6] = [
    (0, "sin comprimir, solo empaqueta"),
    (1, "la más rápida"),
    (3, "rápida"),
    (5, "normal, predeterminado"),
    (7, "máxima"),
    (9, "ultra, la más alta"),
];

const NIVELES_RAR: [(u64, &str); 6] = [
    (0, "sin comprimir, solo empaqueta"),
    (1, "la más rápida"),
    (2, "rápida"),
    (3, "normal, predeterminado"),
    (4, "buena"),
    (5, "la más alta"),
];

/// Con qué formato conviene abrir la pantalla, de más a menos compatible.
const PREFERIDOS: [&str; 7] = [".tar.gz", ".tar.zst", ".tar.xz", ".7z", ".zip", ".tar.bz2", ".tar"];

const MIMES: [(&str, &str); 16] = [
    ("application/gzip", ".gz"),
    ("application/x-gzip", ".gz"),
    ("application/x-bzip2", ".bz2"),
    ("application/x-xz", ".xz"),
    ("application/zstd", ".zst"),
    ("application/x-zstd", ".zst"),
    ("application/x-lz4", ".lz4"),
    ("application/x-lzop", ".lzo"),
    ("application/x-lzip", ".lz"),
    ("application/x-brotli", ".br"),
    ("application/x-tar", ".tar"),
    ("application/zip", ".zip"),
    ("application/x-7z-compressed", ".7z"),
    ("application/vnd.rar", ".rar"),
    ("application/x-rar", ".rar"),
    ("application/x-rar-compressed", ".rar"),
];

fn opcion(etiqueta: &str, valor: Valor) -> (String, Valor) {
    (etiqueta.to_owned(), valor)
}

fn texto(valor: &str) -> Valor {
    Valor::Texto(valor.to_owned())
}

fn niveles(lista: &[(u64, &str)], predeterminado: u64) -> Parametro {
    let opciones = lista.iter().map(|(n, nota)| (format!("{n} - {nota}"), Valor::Entero(*n))).collect();
    Parametro::eleccion("nivel", "Nivel de compresión:", opciones, Valor::Entero(predeterminado))
}

fn sobrescribir(etiqueta: &str, marcada: bool) -> Parametro {
    Parametro::casilla("sobrescribir", etiqueta, marcada)
}

fn binario_7z(entorno: &Entorno) -> Option<&'static str> {
    entorno.alguna(&["7zz", "7z", "7za"])
}

/// Todo corre dentro de la carpeta de origen: así el archivo queda con
/// rutas relativas y no con el árbol entero desde la raíz.
fn en_carpeta(base: &str, resto: &str) -> String {
    format!("{}{resto}", entrar(base))
}

/// Los pasos previos fallan con el código 2 y no con el 1, que en varias
/// herramientas es «terminó con avisos»: que no se pueda entrar a una
/// carpeta o crearla no es un aviso.
fn entrar(carpeta: &str) -> String {
    format!("cd -- {} || exit 2; ", citar(carpeta))
}

fn crear_carpeta(carpeta: &str) -> String {
    format!("mkdir -p -- {} || exit 2; ", citar(carpeta))
}

/// zip, 7-Zip y rar no reemplazan un archivo que ya existe: le agregan.
/// Quien llegó hasta aquí ya aceptó reemplazarlo, así que se quita antes.
fn quitar_destino(destino: &str) -> String {
    let citado = citar(destino);
    // También las partes de cuando se creó en volúmenes: mezcladas con
    // las nuevas darían un archivo roto.
    let mut partes = format!("{citado} {citado}.[0-9][0-9][0-9]");
    if let Some(base) = destino.strip_suffix(".zip") {
        partes.push_str(&format!(" {}.z[0-9][0-9]", citar(base)));
    }
    if let Some(base) = destino.strip_suffix(".rar") {
        partes.push_str(&format!(" {}.part[0-9]*.rar", citar(base)));
    }
    format!("rm -f -- {partes} || exit 2; ")
}

fn citados(nombres: &[String]) -> impl Iterator<Item = String> + '_ {
    nombres.iter().map(|n| citar(n))
}

/// El volumen pedido: "100m", "4g", "1500k" o un número de bytes.
fn volumen_valido(volumen: &str) -> bool {
    let digitos = volumen.strip_suffix(['k', 'm', 'g', 'K', 'M', 'G']).unwrap_or(volumen);
    !digitos.is_empty() && digitos.bytes().all(|b| b.is_ascii_digit())
}

/// Los parámetros de 7-Zip al crear un `.7z`.
fn parametros_7z(entorno: &Entorno) -> Vec<Parametro> {
    let mut palabras = vec![opcion("El del nivel elegido", Valor::Nada)];
    palabras.extend([32, 64, 128, 273].map(|v| (v.to_string(), Valor::Entero(v))));
    vec![
        niveles(&NIVELES_7Z, 5),
        Parametro::eleccion(
            "metodo",
            "Método:",
            vec![
                opcion("LZMA2 (predeterminado)", texto("LZMA2")),
                opcion("LZMA", texto("LZMA")),
                opcion("PPMd (texto)", texto("PPMd")),
                opcion("BZip2", texto("BZip2")),
                opcion("Deflate (compatible con zip)", texto("Deflate")),
            ],
            texto("LZMA2"),
        ),
        parametros::hilos(entorno),
        parametros::diccionario(64 * KIB, GIB),
        Parametro::eleccion("palabras", "Palabras (fast bytes):", palabras, Valor::Nada)
            .con_ayuda("Cuánto mira el buscador de coincidencias. Más alto comprime algo mejor y tarda más."),
        parametros::solido(),
        parametros::volumen(),
    ]
}

fn parametros_extraer_7z(entorno: &Entorno) -> Vec<Parametro> {
    vec![parametros::hilos(entorno), sobrescribir(SOBRESCRIBIR, true)]
}

/// Las opciones de 7-Zip al crear un archivo; `zip` es si escribe un .zip.
fn opciones_7z(valores: &Valores, entorno: &Entorno, zip: bool, cifrado: bool) -> Vec<String> {
    let mut opciones = vec![
        if zip { "-tzip".to_owned() } else { "-t7z".to_owned() },
        format!("-mx={}", valores.entero_o("nivel", 5)),
        format!("-mmt={}", valores.entero_o("hilos", entorno.cpus)),
    ];
    let metodo = valores.texto("metodo");
    if zip {
        // El formato zip no tiene diccionario configurable ni bloque
        // sólido, y el método se elige con -mm= y no con -m0=.
        let metodo = match metodo {
            "deflate" | "Deflate" | "LZMA2" => "Deflate",
            "store" => "Copy",
            "bzip2" | "BZip2" => "BZip2",
            "LZMA" => "LZMA",
            "PPMd" => "PPMd",
            _ => "",
        };
        if !metodo.is_empty() {
            opciones.push(format!("-mm={metodo}"));
        }
    } else {
        if !metodo.is_empty() {
            opciones.push(format!("-m0={metodo}"));
        }
        if let Some(diccionario) = valores.entero("diccionario").filter(|d| *d > 0) {
            opciones.push(format!("-md={}", sufijo_corto(diccionario)));
        }
        if let Some(palabras) = valores.entero("palabras").filter(|p| *p > 0) {
            opciones.push(format!("-mfb={palabras}"));
        }
        opciones.push(if valores.si("solido", true) { "-ms=on".to_owned() } else { "-ms=off".to_owned() });
    }
    let volumen = valores.texto("volumen").trim();
    if !volumen.is_empty() {
        opciones.push(format!("-v{volumen}"));
    }
    if cifrado {
        // -p sin nada más: 7-Zip pide la contraseña y la lee de la entrada.
        opciones.push("-p".to_owned());
        // En 7z se cifra también la lista de archivos: sin esto, los
        // nombres se leen sin la contraseña.
        opciones.push(if zip { "-mem=AES256".to_owned() } else { "-mhe=on".to_owned() });
    }
    opciones
}

fn comando_7z(
    entorno: &Entorno,
    base: &str,
    nombres: &[String],
    destino: &str,
    valores: &Valores,
    zip: bool,
    cifrado: bool,
) -> String {
    let mut partes = vec![binario_7z(entorno).unwrap_or("7z").to_owned(), "a".to_owned()];
    partes.extend(opciones_7z(valores, entorno, zip, cifrado).iter().map(|o| citar(o)));
    // -bb1 nombra cada archivo y -bsp1 manda el porcentaje a la salida
    // normal: las dos cosas alimentan el avance en pantalla.
    // -spd: los nombres van al pie de la letra. Sin eso, un «*» o un «?»
    // en un nombre se toma como comodín, también después de «--».
    partes.extend(["-bb1", "-bsp1", "-y", "-spd", "--"].map(str::to_owned));
    partes.push(citar(destino));
    partes.extend(citados(nombres));
    en_carpeta(base, &format!("{}{}", quitar_destino(destino), partes.join(" ")))
}

/// Extraer con 7-Zip. No lleva -p: si el archivo está cifrado, 7-Zip pide
/// la contraseña y la lee de la entrada.
fn comando_extraer_7z(entorno: &Entorno, archivo: &str, destino: &str, valores: &Valores) -> String {
    format!(
        "{}{} x -mmt={} {} -bb1 -bsp1 -y -spd -o{destino} -- {}",
        crear_carpeta(destino),
        binario_7z(entorno).unwrap_or("7z"),
        valores.entero_o("hilos", entorno.cpus),
        if valores.si("sobrescribir", true) { "-aoa" } else { "-aos" },
        citar(archivo),
        destino = citar(destino),
    )
}

impl Formato {
    /// La primera es la que se propone al guardar.
    pub fn extensiones(self) -> Vec<&'static str> {
        match self {
            Self::Tar(compresor) => match compresor {
                Compresor::Sin => vec![".tar"],
                Compresor::Gzip => vec![".tar.gz", ".tgz"],
                Compresor::Bzip2 => vec![".tar.bz2", ".tbz2", ".tbz"],
                Compresor::Xz => vec![".tar.xz", ".txz"],
                Compresor::Zstd => vec![".tar.zst", ".tzst"],
                Compresor::Lz4 => vec![".tar.lz4"],
                Compresor::Lzop => vec![".tar.lzo", ".tzo"],
                Compresor::Lzip => vec![".tar.lz", ".tlz"],
                Compresor::Brotli => vec![".tar.br"],
            },
            Self::Flujo(compresor) => vec![compresor.extension()],
            Self::SieteZ => vec![".7z"],
            Self::Zip => vec![".zip"],
            Self::Rar => vec![".rar"],
        }
    }

    pub fn extension(self) -> &'static str {
        self.extensiones()[0]
    }

    pub fn etiqueta(self, entorno: &Entorno) -> String {
        match self {
            Self::Tar(Compresor::Sin) => "tar sin comprimir (.tar)".to_owned(),
            Self::Tar(compresor) => format!("tar + {} ({})", compresor.etiqueta(entorno), self.extension()),
            Self::Flujo(compresor) => format!("{} ({})", compresor.etiqueta(entorno), self.extension()),
            Self::SieteZ => "7-Zip (.7z)".to_owned(),
            Self::Zip => "zip (.zip)".to_owned(),
            Self::Rar if !entorno.tiene(&["rar"]) => "rar (.rar, solo para descomprimir)".to_owned(),
            Self::Rar => "rar (.rar)".to_owned(),
        }
    }

    /// Se puede crear un archivo de este formato.
    pub fn disponible(self, entorno: &Entorno) -> bool {
        match self {
            Self::Tar(compresor) => entorno.tiene(&["tar"]) && compresor.disponible(entorno),
            Self::Flujo(_) => false,
            Self::SieteZ => binario_7z(entorno).is_some(),
            Self::Zip => entorno.tiene(&["zip"]) || binario_7z(entorno).is_some(),
            Self::Rar => entorno.tiene(&["rar"]),
        }
    }

    pub fn disponible_extraer(self, entorno: &Entorno) -> bool {
        match self {
            Self::Flujo(compresor) => compresor.disponible(entorno),
            Self::Zip => entorno.tiene(&["unzip"]) || binario_7z(entorno).is_some(),
            Self::Rar => entorno.alguna(&["unrar", "rar"]).is_some(),
            _ => self.disponible(entorno),
        }
    }

    /// Se puede usar una contraseña con este formato en este servidor.
    pub fn cifrado(self, entorno: &Entorno, _comprimiendo: bool) -> bool {
        match self {
            Self::SieteZ | Self::Rar => true,
            // zip y unzip no leen la contraseña de la entrada.
            Self::Zip => binario_7z(entorno).is_some(),
            Self::Tar(_) | Self::Flujo(_) => false,
        }
    }

    /// El zip se hace con 7-Zip: porque no hay `zip` o porque va cifrado.
    pub(super) fn zip_con_7z(entorno: &Entorno, propio: &str, cifrado: bool) -> bool {
        !entorno.tiene(&[propio]) || (cifrado && binario_7z(entorno).is_some())
    }

    pub fn parametros(self, entorno: &Entorno) -> Vec<Parametro> {
        match self {
            Self::Tar(compresor) => {
                let mut lista = compresor.parametros(entorno);
                lista.push(
                    Parametro::casilla("seguir_errores", "Seguir aunque algún archivo no se pueda leer", false).con_ayuda(
                        "Sin esto, un archivo sin permiso de lectura corta la compresión. Con esto queda afuera y el \
                         resto se comprime igual.",
                    ),
                );
                lista
            }
            Self::Flujo(_) => Vec::new(),
            Self::SieteZ => parametros_7z(entorno),
            Self::Zip if !entorno.tiene(&["zip"]) => parametros_7z(entorno)
                .into_iter()
                .filter(|p| !["diccionario", "solido", "palabras", "metodo"].contains(&p.clave))
                .collect(),
            Self::Zip => vec![
                parametros::nivel(0, 9, 6, &[(0, "sin comprimir, solo empaqueta")]),
                Parametro::eleccion(
                    "metodo",
                    "Método:",
                    vec![
                        opcion("Deflate (compatible con todo)", texto("deflate")),
                        opcion("Almacenar sin comprimir", texto("store")),
                        opcion("BZip2 (mejor, menos compatible)", texto("bzip2")),
                    ],
                    texto("deflate"),
                ),
                parametros::volumen(),
            ],
            Self::Rar => {
                let mut recuperacion = vec![opcion("Sin registro", Valor::Nada)];
                recuperacion.extend([1, 3, 5, 10].map(|v| (format!("{v} %"), Valor::Entero(v))));
                vec![
                    niveles(&NIVELES_RAR, 3),
                    Parametro {
                        minimo: 1,
                        maximo: entorno.cpus.clamp(1, 32),
                        ..Parametro::nuevo("hilos", "Hilos de vCPU:", Tipo::Entero, Valor::Entero(entorno.cpus.min(32)))
                    }
                    .con_ayuda(&format!(
                        "El servidor tiene {} vCPU disponibles; rar admite hasta 32.",
                        entorno.cpus
                    )),
                    parametros::diccionario(MIB, GIB),
                    parametros::solido(),
                    Parametro::eleccion("recuperacion", "Registro de recuperación (%):", recuperacion, Valor::Nada)
                        .con_ayuda("Ocupa ese porcentaje de más y permite reparar el archivo si se daña."),
                    parametros::volumen(),
                ]
            }
        }
    }

    pub fn parametros_extraer(self, entorno: &Entorno) -> Vec<Parametro> {
        // Los del compresor, con hilos y la casilla de sobrescribir.
        let del_compresor = |compresor: Compresor, etiqueta: &str, marcada: bool| {
            let mut lista = compresor.parametros_extraer(entorno);
            if compresor.bandera_hilos(entorno).is_some() && !lista.iter().any(|p| p.clave == "hilos") {
                lista.insert(0, parametros::hilos(entorno));
            }
            lista.push(sobrescribir(etiqueta, marcada));
            lista
        };
        match self {
            Self::Tar(compresor) => del_compresor(compresor, SOBRESCRIBIR, true),
            Self::Flujo(compresor) => del_compresor(compresor, "Sobrescribir el archivo si ya existe", false),
            Self::SieteZ => parametros_extraer_7z(entorno),
            Self::Zip if !entorno.tiene(&["unzip"]) => parametros_extraer_7z(entorno),
            Self::Zip | Self::Rar => vec![sobrescribir(SOBRESCRIBIR, true)],
        }
    }

    /// Memoria aproximada que va a usar la compresión, en bytes.
    pub fn memoria_estimada(self, valores: &Valores, entorno: &Entorno) -> u64 {
        let hilos = valores.entero_o("hilos", 1).max(1);
        match self {
            Self::Tar(compresor) => compresor.memoria_estimada(valores, entorno),
            // 7-Zip consume alrededor de once veces el diccionario por hilo
            // con LZMA2.
            Self::SieteZ => {
                let diccionario = valores.entero("diccionario").filter(|d| *d > 0).unwrap_or_else(|| {
                    match valores.entero_o("nivel", 5) {
                        0 => 0,
                        1 => MIB,
                        3 => 4 * MIB,
                        7 => 32 * MIB,
                        9 => 64 * MIB,
                        _ => 16 * MIB,
                    }
                });
                (diccionario * 11).saturating_mul(hilos)
            }
            Self::Rar => {
                let diccionario = valores.entero("diccionario").filter(|d| *d > 0).unwrap_or(32 * MIB);
                (diccionario * 4).saturating_mul(hilos)
            }
            Self::Flujo(_) | Self::Zip => 0,
        }
    }

    /// Códigos de salida con los que la herramienta dice «terminé, pero no
    /// todo salió como esperaba». En tar es el de los archivos que
    /// cambiaron mientras se los leía; en 7-Zip y rar, el de los que
    /// quedaron afuera. El archivo quedó hecho y sirve.
    /// En un archivo suelto no hay avisos: con 1 el compresor no creó nada.
    pub fn codigos_aviso(self) -> &'static [i32] {
        match self {
            Self::Flujo(_) => &[],
            _ => &[1],
        }
    }

    /// Texto del error, o `None` si los parámetros sirven.
    pub fn validar(self, valores: &Valores, hay_clave: bool) -> Option<String> {
        let volumen = valores.texto("volumen").trim();
        if !volumen.is_empty() && !volumen_valido(volumen) {
            return Some(
                "El tamaño de volumen no es válido. Escriba un número con k, m o g al final, por ejemplo 100m."
                    .to_owned(),
            );
        }
        if valores.si("cifrar", false) && !hay_clave {
            return Some("Escriba la contraseña con la que se va a cifrar el archivo.".to_owned());
        }
        None
    }

    /// El comando que crea el archivo `destino` con `nombres`, que están
    /// en la carpeta `base`. Con `cifrado`, la herramienta va a pedir la
    /// contraseña por su entrada. Vacío si el formato no se puede crear.
    pub fn comando(
        self,
        entorno: &Entorno,
        base: &str,
        nombres: &[String],
        destino: &str,
        valores: &Valores,
        cifrado: bool,
    ) -> String {
        match self {
            Self::Tar(compresor) => {
                let mut partes = vec![
                    "tar".to_owned(),
                    "--create".to_owned(),
                    "--verbose".to_owned(),
                    // tar no informa avance por sí solo. Con un punto de
                    // control cada tantos registros imprime los bytes
                    // procesados.
                    format!("--checkpoint={REGISTROS_CHECKPOINT}"),
                    citar(&format!("--checkpoint-action=echo={MARCA_TAR} %{{r}}T")),
                ];
                if valores.si("seguir_errores", false) {
                    partes.push("--ignore-failed-read".to_owned());
                }
                let filtro = compresor.filtro(valores, entorno);
                if !filtro.is_empty() {
                    partes.extend(["--use-compress-program".to_owned(), citar(&filtro)]);
                }
                partes.extend(["--file".to_owned(), citar(destino), "--".to_owned()]);
                partes.extend(citados(nombres));
                en_carpeta(base, &partes.join(" "))
            }
            Self::Flujo(_) => String::new(),
            Self::SieteZ => comando_7z(entorno, base, nombres, destino, valores, false, cifrado),
            Self::Zip if Self::zip_con_7z(entorno, "zip", cifrado) => {
                comando_7z(entorno, base, nombres, destino, valores, true, cifrado)
            }
            Self::Zip => {
                let mut partes =
                    vec!["zip".to_owned(), "--recurse-paths".to_owned(), format!("-{}", valores.entero_o("nivel", 6))];
                let metodo = valores.texto("metodo");
                if !metodo.is_empty() && metodo != "deflate" {
                    partes.extend(["-Z".to_owned(), citar(metodo)]);
                }
                let volumen = valores.texto("volumen").trim();
                if !volumen.is_empty() {
                    partes.extend(["-s".to_owned(), citar(volumen)]);
                }
                partes.push(citar(destino));
                // zip no reconoce «--» para cerrar las opciones, así que los
                // nombres van con «./» delante: si no, uno que empiece con
                // guion se leería como una opción.
                partes.extend(nombres.iter().map(|n| citar(&format!("./{n}"))));
                en_carpeta(base, &format!("{}{}", quitar_destino(destino), partes.join(" ")))
            }
            Self::Rar => {
                let mut partes = vec![
                    "rar".to_owned(),
                    "a".to_owned(),
                    format!("-m{}", valores.entero_o("nivel", 3)),
                    format!("-mt{}", valores.entero_o("hilos", 1)),
                ];
                if let Some(diccionario) = valores.entero("diccionario").filter(|d| *d > 0) {
                    partes.push(format!("-md{}", sufijo_corto(diccionario)));
                }
                partes.push(if valores.si("solido", true) { "-s".to_owned() } else { "-s-".to_owned() });
                if let Some(recuperacion) = valores.entero("recuperacion").filter(|r| *r > 0) {
                    partes.push(format!("-rr{recuperacion}p"));
                }
                let volumen = valores.texto("volumen").trim();
                if !volumen.is_empty() {
                    partes.push(citar(&format!("-v{volumen}")));
                }
                if cifrado {
                    // -hp cifra también los nombres; sin nada más, rar pide
                    // la contraseña y la lee de la entrada.
                    partes.push("-hp".to_owned());
                }
                partes.extend(["-y".to_owned(), "--".to_owned(), citar(destino)]);
                partes.extend(citados(nombres));
                en_carpeta(base, &format!("{}{}", quitar_destino(destino), partes.join(" ")))
            }
        }
    }

    /// `dd` delante del comando para contar lo que se lleva leído: el
    /// trozo de tubería y el argumento con que la herramienta recibe el
    /// archivo (por la entrada si se puede medir).
    fn lectura_medida(entorno: &Entorno, archivo: &str) -> (String, String) {
        if entorno.dd_progreso() {
            (format!("dd if={} bs=1M status=progress | ", citar(archivo)), "-".to_owned())
        } else {
            (String::new(), citar(archivo))
        }
    }

    /// El comando que extrae `archivo` en la carpeta `destino`. Con
    /// `cifrado` el usuario dio una contraseña, que va a ir por la entrada.
    pub fn comando_extraer(
        self,
        entorno: &Entorno,
        archivo: &str,
        destino: &str,
        valores: &Valores,
        cifrado: bool,
    ) -> String {
        match self {
            Self::Tar(compresor) => {
                let mut partes = vec!["tar".to_owned(), "--extract".to_owned(), "--verbose".to_owned()];
                let filtro = compresor.filtro_extraer(valores, entorno);
                if !filtro.is_empty() {
                    partes.extend(["--use-compress-program".to_owned(), citar(&filtro)]);
                }
                if !valores.si("sobrescribir", true) {
                    partes.push("--keep-old-files".to_owned());
                }
                let (lectura, entrada) = Self::lectura_medida(entorno, archivo);
                partes.extend(["--file".to_owned(), entrada]);
                format!("{}{}{lectura}{}", crear_carpeta(destino), entrar(destino), partes.join(" "))
            }
            Self::Flujo(compresor) => {
                let nombre = rutas::nombre(archivo);
                let extension = compresor.extension();
                let nombre = if nombre.to_lowercase().ends_with(extension) && nombre.len() > extension.len() {
                    nombre[..nombre.len() - extension.len()].to_owned()
                } else {
                    format!("{nombre}.sin_comprimir")
                };
                let salida = rutas::unir(destino, &nombre);
                let (lectura, _) = Self::lectura_medida(entorno, archivo);
                let mut descomprimir =
                    format!("{lectura}{}", compresor.comando_suelto(valores, entorno, archivo, &salida, !lectura.is_empty()));
                if !valores.si("sobrescribir", false) {
                    // noclobber hace que la redirección falle en vez de
                    // pisar lo que haya. Va entre llaves para que solo
                    // afecte a esto.
                    descomprimir = format!("{{ set -C; {descomprimir}; }}");
                }
                format!("{}{descomprimir}", crear_carpeta(destino))
            }
            Self::SieteZ => comando_extraer_7z(entorno, archivo, destino, valores),
            Self::Zip if Self::zip_con_7z(entorno, "unzip", cifrado) => {
                comando_extraer_7z(entorno, archivo, destino, valores)
            }
            Self::Zip => format!(
                "unzip {} {} -d {}",
                if valores.si("sobrescribir", true) { "-o" } else { "-n" },
                citar(archivo),
                citar(destino)
            ),
            Self::Rar => {
                let mut partes = vec![
                    entorno.alguna(&["unrar", "rar"]).unwrap_or("unrar").to_owned(),
                    "x".to_owned(),
                    if valores.si("sobrescribir", true) { "-o+".to_owned() } else { "-o-".to_owned() },
                    "-y".to_owned(),
                ];
                if !cifrado {
                    // Sin contraseña hay que decírselo igual: si el archivo
                    // está cifrado, rar se queda esperando que alguien la
                    // escriba.
                    partes.push("-p-".to_owned());
                }
                partes.extend([
                    "--".to_owned(),
                    citar(archivo),
                    citar(&format!("{}/", destino.trim_end_matches('/'))),
                ]);
                format!("{}{}", crear_carpeta(destino), partes.join(" "))
            }
        }
    }
}

/// Todos los formatos, en el orden en que se ofrecen.
pub fn catalogo() -> Vec<Formato> {
    let mut formatos: Vec<Formato> = TODOS.iter().map(|c| Formato::Tar(*c)).collect();
    formatos.extend(TODOS.iter().filter(|c| **c != Compresor::Sin).map(|c| Formato::Flujo(*c)));
    formatos.extend([Formato::SieteZ, Formato::Zip, Formato::Rar]);
    formatos
}

pub fn formatos_comprimir(entorno: &Entorno) -> Vec<Formato> {
    catalogo().into_iter().filter(|f| f.disponible(entorno)).collect()
}

pub fn formatos_descomprimir(entorno: &Entorno) -> Vec<Formato> {
    catalogo().into_iter().filter(|f| f.disponible_extraer(entorno)).collect()
}

/// Cuál de `formatos` conviene proponer: uno que cualquier máquina pueda
/// abrir, no el que mejor comprime.
pub fn preferido(formatos: &[Formato]) -> Option<usize> {
    PREFERIDOS
        .iter()
        .find_map(|extension| formatos.iter().position(|f| f.extension() == *extension))
        .or((!formatos.is_empty()).then_some(0))
}

pub fn hay_motores(entorno: &Entorno) -> bool {
    !formatos_comprimir(entorno).is_empty() || !formatos_descomprimir(entorno).is_empty()
}

/// El formato que corresponde a un nombre de archivo. Las extensiones
/// largas se prueban primero: `.tar.gz` antes que `.gz`.
pub fn reconocer(nombre: &str, entorno: Option<&Entorno>) -> Option<Formato> {
    let minusculas = nombre.to_lowercase();
    let mut candidatos: Vec<(usize, Formato)> = Vec::new();
    for formato in catalogo() {
        for extension in formato.extensiones() {
            if !extension.is_empty() && minusculas.ends_with(extension) {
                candidatos.push((extension.len(), formato));
            }
        }
    }
    candidatos.sort_by_key(|c| std::cmp::Reverse(c.0));
    candidatos.into_iter().map(|(_, f)| f).find(|f| entorno.is_none_or(|e| f.disponible_extraer(e)))
}

/// Tipo real del archivo y si es un tar por dentro. `head -n 1` corta a
/// tar apenas nombra la primera entrada: sin eso, comprobarlo
/// descomprimiría el archivo entero.
pub fn comando_identificar(ruta: &str) -> String {
    let citada = citar(ruta);
    format!(
        "file -b --mime-type -- {citada} 2>/dev/null; if tar -tf {citada} 2>/dev/null | head -n 1 | grep -q .; \
         then echo 'tar|si'; else echo 'tar|no'; fi"
    )
}

/// El formato a partir de la salida de `comando_identificar`.
pub fn reconocer_por_tipo(salida: &str, entorno: &Entorno) -> Option<Formato> {
    let lineas: Vec<&str> = salida.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mime = lineas.first()?;
    let extension = MIMES.iter().find(|(m, _)| m == mime)?.1;
    let es_tar = lineas.contains(&"tar|si");
    let nombre = if es_tar && extension != ".tar" { format!("archivo.tar{extension}") } else { format!("archivo{extension}") };
    reconocer(&nombre, Some(entorno))
}

/// La carpeta desde la que se van a nombrar los elementos elegidos:
/// el ancestro común. Si se comprimiera desde la raíz, un `/home/ana/docs`
/// entraría como `home/ana/docs` y al extraerlo recrearía todo ese árbol.
pub fn carpeta_comun(rutas_elegidas: &[String]) -> String {
    let carpeta = |ruta: &String| {
        let carpeta = rutas::carpeta_de(ruta.trim_end_matches('/'));
        if carpeta.is_empty() { "/".to_owned() } else { carpeta.to_owned() }
    };
    let mut carpetas = rutas_elegidas.iter().map(carpeta);
    let Some(mut comun) = carpetas.next() else {
        return "/".to_owned();
    };
    for carpeta in carpetas {
        while comun != "/" && !(carpeta == comun || carpeta.starts_with(&format!("{comun}/"))) {
            comun = match rutas::carpeta_de(&comun) {
                "" => "/".to_owned(),
                padre => padre.to_owned(),
            };
        }
    }
    comun
}

/// Los elementos elegidos, nombrados desde la carpeta común.
pub fn nombres_relativos(rutas_elegidas: &[String], base: &str) -> Vec<String> {
    rutas_elegidas
        .iter()
        .map(|ruta| {
            let limpia = ruta.trim_end_matches('/');
            if base == "/" {
                limpia.trim_start_matches('/').to_owned()
            } else if let Some(resto) = limpia.strip_prefix(&format!("{base}/")) {
                resto.to_owned()
            } else {
                rutas::nombre(limpia).to_owned()
            }
        })
        .collect()
}

/// Nombre de archivo que se propone según lo que se eligió comprimir.
pub fn nombre_propuesto(rutas_elegidas: &[String], formato: Formato, _entorno: &Entorno) -> String {
    let base = match rutas_elegidas {
        [] => "archivo".to_owned(),
        [unica] => match rutas::nombre(unica) {
            "" => "raiz".to_owned(),
            nombre => nombre.to_owned(),
        },
        varias => match rutas::nombre(&carpeta_comun(varias)) {
            "" => "archivos".to_owned(),
            nombre => nombre.to_owned(),
        },
    };
    format!("{base}{}", formato.extension())
}

/// Dónde extraer: una subcarpeta con el nombre del archivo. Un archivo que
/// no tiene una sola carpeta adentro desparrama su contenido sobre el
/// destino.
pub fn carpeta_propuesta(archivo: &str) -> String {
    let mut nombre = rutas::nombre(archivo).to_owned();
    let mut extensiones: Vec<&str> = catalogo().into_iter().flat_map(Formato::extensiones).filter(|e| !e.is_empty()).collect();
    extensiones.sort_by_key(|e| std::cmp::Reverse(e.len()));
    if let Some(extension) = extensiones.into_iter().find(|e| nombre.to_lowercase().ends_with(e)) {
        nombre.truncate(nombre.len() - extension.len());
    }
    let carpeta = match rutas::carpeta_de(archivo) {
        "" => "/",
        carpeta => carpeta,
    };
    rutas::unir(carpeta, if nombre.is_empty() { "extraido" } else { &nombre })
}

/// Comprueba si algo ocupa ya esa ruta en el servidor.
/// Con volúmenes el archivo no queda con ese nombre sino con el de su
/// primera parte, que también cuenta.
pub fn comando_existe(ruta: &str) -> String {
    let mut rutas = vec![ruta.to_owned(), format!("{ruta}.001")];
    if let Some(base) = ruta.strip_suffix(".zip") {
        rutas.push(format!("{base}.z01"));
    }
    if let Some(base) = ruta.strip_suffix(".rar") {
        rutas.extend(["1", "01", "001"].map(|parte| format!("{base}.part{parte}.rar")));
    }
    let pruebas: Vec<String> = rutas.iter().map(|r| format!("test -e {}", citar(r))).collect();
    format!("{} && echo existe || echo libre", pruebas.join(" || "))
}
