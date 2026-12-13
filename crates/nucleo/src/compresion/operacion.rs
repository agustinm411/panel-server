//! La operación completa a partir de lo que eligió el usuario: qué comando
//! corresponde, si se puede ejecutar y cómo se cuenta lo que pasó.

use super::avance::Medicion;
use super::entorno::{Entorno, tamano_legible};
use super::formatos::{self, Formato};
use super::parametros::Valores;
use crate::rutas;

#[cfg(test)]
mod tests;

pub const SIN_MOTORES: &str = "No hay ningún motor de compresión disponible en el servidor.\n\nPara usar esta \
                               característica instale alguno (tar con gzip, xz, zstd, 7-Zip o zip), por ejemplo \
                               desde el Administrador de programas.";

/// Lo que se va a hacer. La contraseña no forma parte: viaja aparte y
/// nunca entra en un comando.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Datos {
    pub comprimiendo: bool,
    pub formato: Formato,
    /// Lo que se comprime o, al descomprimir, el archivo (solo el primero).
    pub elementos: Vec<String>,
    /// El archivo de salida al comprimir; la carpeta al extraer.
    pub destino: String,
    pub valores: Valores,
    /// Se usa una contraseña.
    pub cifrar: bool,
}

impl Datos {
    fn base_y_nombres(&self) -> (String, Vec<String>) {
        let base = formatos::carpeta_comun(&self.elementos);
        let nombres = formatos::nombres_relativos(&self.elementos, &base);
        (base, nombres)
    }
}

/// El comando a ejecutar, o vacío si todavía falta algo.
pub fn comando(entorno: &Entorno, datos: &Datos) -> String {
    let Some(primero) = datos.elementos.first() else {
        return String::new();
    };
    if datos.destino.is_empty() {
        return String::new();
    }
    if datos.comprimiendo {
        let (base, nombres) = datos.base_y_nombres();
        datos.formato.comando(entorno, &base, &nombres, &destino_real(datos), &datos.valores, datos.cifrar)
    } else {
        datos.formato.comando_extraer(entorno, primero, &datos.destino, &datos.valores, datos.cifrar)
    }
}

/// Dónde queda de verdad lo que se pidió. zip, 7-Zip y rar le agregan su
/// extensión a un nombre de archivo que no trae ninguna: se la pone uno
/// antes, y así lo que se revisa, se reemplaza y se anuncia es lo mismo
/// que se crea.
pub fn destino_real(datos: &Datos) -> String {
    let agrega = matches!(datos.formato, Formato::Zip | Formato::SieteZ | Formato::Rar);
    let nombre = rutas::nombre(&datos.destino);
    if datos.comprimiendo && agrega && !nombre.is_empty() && !nombre.contains('.') {
        format!("{}{}", datos.destino, datos.formato.extension())
    } else {
        datos.destino.clone()
    }
}

/// Cómo se va a medir el avance de lo que está por ejecutarse.
pub fn medicion(entorno: &Entorno, datos: &Datos) -> Option<Medicion> {
    if datos.comprimiendo {
        let (base, nombres) = datos.base_y_nombres();
        datos.formato.medicion(entorno, &base, &nombres, datos.cifrar)
    } else {
        datos.formato.medicion_extraer(entorno, datos.elementos.first()?, datos.cifrar)
    }
}

/// El archivo de salida (al comprimir) o la carpeta (al extraer) que se
/// propone. `elementos` no puede estar vacío.
pub fn destino_propuesto(elementos: &[String], formato: Formato, entorno: &Entorno, comprimiendo: bool) -> String {
    if comprimiendo {
        rutas::unir(&formatos::carpeta_comun(elementos), &formatos::nombre_propuesto(elementos, formato, entorno))
    } else {
        formatos::carpeta_propuesta(elementos.first().map_or("", String::as_str))
    }
}

/// Carpeta y nombre con que abrir el selector de guardar.
pub fn partes_guardar_como(
    actual: &str,
    ultima_carpeta: &str,
    elementos: &[String],
    formato: Formato,
    entorno: &Entorno,
) -> (String, String) {
    let carpeta = match rutas::carpeta_de(actual) {
        "" => ultima_carpeta.to_owned(),
        carpeta => carpeta.to_owned(),
    };
    let nombre = match actual.rsplit('/').next().unwrap_or("") {
        "" => formatos::nombre_propuesto(elementos, formato, entorno),
        nombre => nombre.to_owned(),
    };
    (carpeta, nombre)
}

fn memoria_estimada(entorno: &Entorno, datos: &Datos) -> u64 {
    if datos.comprimiendo { datos.formato.memoria_estimada(&datos.valores, entorno) } else { 0 }
}

/// Cuánta memoria va a necesitar la compresión, o vacío si no aplica.
pub fn texto_memoria(entorno: &Entorno, datos: &Datos) -> String {
    let estimada = memoria_estimada(entorno, datos);
    if estimada == 0 {
        return String::new();
    }
    let disponible = entorno.memoria_util();
    let mut texto = format!("Memoria estimada para comprimir: {}", tamano_legible(estimada));
    if disponible > 0 {
        texto += &format!(" de {} disponibles en el servidor", tamano_legible(disponible));
        if estimada > disponible {
            texto += ". Con estos parámetros la compresión puede quedarse sin memoria: baje el diccionario o la \
                      cantidad de hilos.";
        }
    }
    texto
}

/// La pregunta si la compresión no cabe en memoria, o `None` si cabe.
pub fn aviso_memoria(entorno: &Entorno, datos: &Datos) -> Option<String> {
    let estimada = memoria_estimada(entorno, datos);
    let disponible = entorno.memoria_util();
    (estimada > 0 && disponible > 0 && estimada > disponible).then(|| {
        format!(
            "Con estos parámetros la compresión necesita alrededor de {} y el servidor tiene {} disponibles.\n\n\
             Es probable que el sistema corte el proceso por falta de memoria.\n\n¿Desea ejecutarla igual?",
            tamano_legible(estimada),
            tamano_legible(disponible)
        )
    })
}

/// Texto del error, o `None` si se puede ejecutar. `repetida` es la
/// contraseña repetida, o `None` si no se pide repetirla.
pub fn validar(datos: &Datos, clave: &str, repetida: Option<&str>) -> Option<String> {
    // Un destino relativo se entendería distinto en cada paso (los
    // permisos, lo que ya existe, la herramienta).
    if !datos.destino.starts_with('/') {
        return Some("El destino tiene que ser una ruta completa, que empiece con «/».".to_owned());
    }
    if datos.comprimiendo && datos.destino.ends_with('/') {
        return Some("El destino tiene que ser un archivo, no una carpeta.".to_owned());
    }
    if datos.cifrar {
        if clave.is_empty() {
            return Some("Escriba la contraseña.".to_owned());
        }
        // La contraseña va por la entrada del comando, un renglón por vez.
        if clave.contains(['\n', '\r']) {
            return Some("La contraseña no puede tener saltos de línea.".to_owned());
        }
        if repetida.is_some_and(|repetida| repetida != clave) {
            return Some(
                "Las dos contraseñas no coinciden. Si se escribe mal, el archivo queda cifrado con una clave que \
                 usted no conoce."
                    .to_owned(),
            );
        }
    }
    datos.formato.validar(&datos.valores, datos.cifrar && !clave.is_empty())
}

pub fn mensaje_exito(datos: &Datos) -> String {
    if datos.comprimiendo {
        format!("Se creó '{}'.", destino_real(datos))
    } else {
        format!("Se extrajo el contenido en '{}'.", datos.destino)
    }
}

pub fn titulo(datos: &Datos) -> String {
    format!("{} en {}", if datos.comprimiendo { "Comprimir" } else { "Descomprimir" }, destino_real(datos))
}

/// Lo que recibe el comando por su entrada: la contraseña, que la
/// herramienta pide al empezar. Al comprimir va dos veces, porque algunas
/// versiones piden repetirla; un renglón de más no molesta.
pub fn entrada_clave(datos: &Datos, clave: &str) -> Option<String> {
    (datos.cifrar && !clave.is_empty())
        .then(|| if datos.comprimiendo { format!("{clave}\n{clave}\n") } else { format!("{clave}\n") })
}

/// Cómo terminó una operación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desenlace {
    Exito,
    /// Terminar con avisos no es fracasar: el archivo está hecho; lo que
    /// hay que decir es qué faltó.
    ConAvisos,
    /// El servidor negó el permiso, y se puede reintentar como root.
    SinPermiso,
    Fallo,
}

impl Desenlace {
    pub fn clave(self) -> &'static str {
        match self {
            Self::Exito => "exito",
            Self::ConAvisos => "avisos",
            Self::SinPermiso => "sin_permiso",
            Self::Fallo => "fallo",
        }
    }

    pub fn desde(clave: &str) -> Self {
        match clave {
            "exito" => Self::Exito,
            "avisos" => Self::ConAvisos,
            "sin_permiso" => Self::SinPermiso,
            _ => Self::Fallo,
        }
    }
}

const PISTAS_PERMISO: [&str; 4] =
    ["permission denied", "permiso denegado", "operation not permitted", "operación no permitida"];

/// `problemas` es lo que dijo la herramienta.
pub fn desenlace(ok: bool, codigo: Option<i32>, formato: Formato, como_root: bool, problemas: &str) -> Desenlace {
    if ok {
        return Desenlace::Exito;
    }
    if codigo.is_some_and(|codigo| formato.codigos_aviso().contains(&codigo)) {
        return Desenlace::ConAvisos;
    }
    let texto = problemas.to_lowercase();
    if !como_root && PISTAS_PERMISO.iter().any(|pista| texto.contains(pista)) {
        return Desenlace::SinPermiso;
    }
    Desenlace::Fallo
}
