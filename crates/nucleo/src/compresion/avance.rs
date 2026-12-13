//! Cómo se sigue el avance de una compresión o una extracción.
//!
//! Ningún motor informa lo mismo: unos imprimen el porcentaje, de otros
//! hay que contar bytes o archivos contra un total que se averigua antes.

use super::entorno::{Entorno, tamano_legible};
use super::formatos::{Formato, MARCA_TAR};
use crate::shell::citar;

#[cfg(test)]
mod tests;

/// De dónde sale el porcentaje.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    /// La propia herramienta lo imprime (7-Zip, rar).
    Porcentaje,
    /// Bytes procesados contra un total conocido.
    Bytes,
    /// Archivos procesados contra un total conocido.
    Entradas,
}

/// Qué se busca en cada línea de la salida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patron {
    /// Un número de hasta tres cifras seguido de `%`.
    Porcentaje,
    /// La marca de los puntos de control de tar y los bytes que siguen.
    Tar,
    /// Lo que `dd status=progress` lleva copiado: un número y «bytes».
    Dd,
    /// zip y unzip nombran cada entrada sangrada: «  adding: x». La sangría
    /// es lo que la distingue del encabezado «Archive:  x».
    Entrada,
}

fn numero(digitos: &str) -> Option<u64> {
    digitos.parse().ok()
}

impl Patron {
    /// El número que trae la línea, si es una línea de avance. En las
    /// entradas, que no traen número, es 1.
    pub fn leer(self, linea: &str) -> Option<u64> {
        let bytes = linea.as_bytes();
        match self {
            Self::Porcentaje => linea.match_indices('%').find_map(|(posicion, _)| {
                let antes = linea[..posicion].trim_end();
                let digitos = antes.bytes().rev().take_while(u8::is_ascii_digit).take(3).count();
                numero(&antes[antes.len() - digitos..])
            }),
            Self::Tar => {
                // Con --verbose, entre los avisos van los nombres de los
                // archivos, y alguno puede decir «avance»: solo vale la
                // línea que escribe el propio tar.
                let tras_programa = linea
                    .split_once(": ")
                    .filter(|(programa, _)| programa.ends_with("tar") && !programa.contains(char::is_whitespace))
                    .map(|(_, resto)| resto);
                let resto = match tras_programa {
                    Some(resto) => resto.strip_prefix(MARCA_TAR).filter(|r| r.starts_with(' '))?,
                    None => linea.strip_prefix(MARCA_TAR).filter(|r| r.starts_with(" R: "))?,
                };
                let resto = resto.trim_start_matches(|c: char| !c.is_ascii_digit());
                let digitos = resto.bytes().take_while(u8::is_ascii_digit).count();
                numero(&resto[..digitos])
            }
            Self::Dd => {
                let mut i = 0;
                while i < bytes.len() {
                    if !bytes[i].is_ascii_digit() {
                        i += 1;
                        continue;
                    }
                    let fin = i + bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
                    let resto = &linea[fin..];
                    let sin_espacios = resto.trim_start();
                    if sin_espacios.len() < resto.len() && sin_espacios.starts_with("bytes") {
                        return numero(&linea[i..fin]);
                    }
                    i = fin;
                }
                None
            }
            Self::Entrada => {
                let sin_sangria = linea.trim_start();
                if sin_sangria.len() == linea.len() {
                    return None;
                }
                let (palabra, resto) = sin_sangria.split_once(char::is_whitespace)?;
                (palabra.len() > 1 && palabra.ends_with(':') && !resto.trim().is_empty()).then_some(1)
            }
        }
    }
}

/// Cómo seguir el avance de una operación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Medicion {
    pub tipo: Tipo,
    pub patron: Patron,
    /// Comando remoto que imprime el total; vacío si no hace falta.
    pub comando_total: String,
    /// Cómo se cuenta lo hecho, para el texto.
    pub unidad: &'static str,
}

impl Medicion {
    fn porcentaje() -> Self {
        Self { tipo: Tipo::Porcentaje, patron: Patron::Porcentaje, comando_total: String::new(), unidad: "" }
    }

    /// Lo que `dd` lleva leído del archivo: del contenido no se sabe el
    /// tamaño (está comprimido), pero del archivo sí.
    fn lectura(entorno: &Entorno, archivo: &str) -> Option<Self> {
        let citada = citar(archivo);
        entorno.dd_progreso().then(|| Self {
            tipo: Tipo::Bytes,
            patron: Patron::Dd,
            comando_total: format!("stat -c %s -- {citada} 2>/dev/null || wc -c < {citada}"),
            unidad: "bytes",
        })
    }
}

fn citados(nombres: &[String], prefijo: &str) -> String {
    nombres.iter().map(|n| citar(&format!("{prefijo}{n}"))).collect::<Vec<_>>().join(" ")
}

impl Formato {
    /// Cómo seguir el avance al comprimir, o `None` si no se puede medir.
    pub fn medicion(self, entorno: &Entorno, base: &str, nombres: &[String], cifrado: bool) -> Option<Medicion> {
        match self {
            Self::Tar(_) => Some(Medicion {
                tipo: Tipo::Bytes,
                patron: Patron::Tar,
                comando_total: format!(
                    "cd {} && du -sb -- {} 2>/dev/null | awk '{{s+=$1}} END {{print s+0}}'",
                    citar(base),
                    citados(nombres, "")
                ),
                unidad: "bytes",
            }),
            Self::Flujo(_) => None,
            // -bsp1, que ya va en el comando, imprime el porcentaje.
            Self::SieteZ | Self::Rar => Some(Medicion::porcentaje()),
            Self::Zip if Self::zip_con_7z(entorno, "zip", cifrado) => Some(Medicion::porcentaje()),
            // zip no dice cuánto lleva del total: solo nombra cada entrada,
            // así que el avance se cuenta en archivos.
            Self::Zip => Some(Medicion {
                tipo: Tipo::Entradas,
                patron: Patron::Entrada,
                comando_total: format!("cd {} && find {} 2>/dev/null | wc -l", citar(base), citados(nombres, "./")),
                unidad: "archivos",
            }),
        }
    }

    pub fn medicion_extraer(self, entorno: &Entorno, archivo: &str, cifrado: bool) -> Option<Medicion> {
        match self {
            Self::Tar(_) | Self::Flujo(_) => Medicion::lectura(entorno, archivo),
            Self::SieteZ | Self::Rar => Some(Medicion::porcentaje()),
            Self::Zip if Self::zip_con_7z(entorno, "unzip", cifrado) => Some(Medicion::porcentaje()),
            Self::Zip => Some(Medicion {
                tipo: Tipo::Entradas,
                patron: Patron::Entrada,
                // -Z -1 lee solo el índice del zip: no descomprime nada.
                comando_total: format!("unzip -Z -1 {} 2>/dev/null | wc -l", citar(archivo)),
                unidad: "archivos",
            }),
        }
    }
}

/// El número que devolvió el comando de medición, o 0 si no hubo.
pub fn leer_total(salida: &str) -> u64 {
    salida
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_digit()))
        .and_then(numero)
        .unwrap_or(0)
}

/// Palabras con las que las herramientas avisan de un problema, en inglés
/// y en español. Una línea que no lleve ninguna es trabajo normal, aunque
/// venga con el prefijo del programa.
const PALABRAS_PROBLEMA: [&str; 28] = [
    "error", "cannot", "can't", "unable", "failed", "failure", "denied", "not permitted", "no such file",
    "removed before", "changed as we read", "ignored", "skipping", "warning", "no se puede", "no se pudo",
    "imposible", "falló", "fallo", "denegado", "no permitido", "no existe", "eliminado antes", "cambió",
    "ignorado", "omitiendo", "aviso", "advertencia",
];

/// La línea es un aviso o un error de la herramienta.
pub fn parece_problema(linea: &str) -> bool {
    let minusculas = linea.to_lowercase();
    PALABRAS_PROBLEMA.iter().any(|palabra| minusculas.contains(palabra))
}

/// La línea tiene forma de mensaje: empieza con el nombre del programa y
/// dos puntos («tar: …», «gzip: …») o con «ERROR».
pub fn es_diagnostico(linea: &str) -> bool {
    let texto = linea.trim_start();
    if texto.starts_with("ERROR") {
        return true;
    }
    let de_palabra = |c: char| c.is_alphanumeric() || "_.+-".contains(c);
    let largo = texto.chars().take_while(|c| de_palabra(*c)).count();
    let resto: String = texto.chars().skip(largo).take(2).collect();
    (1..=24).contains(&largo) && resto.starts_with(':') && resto.chars().nth(1).is_some_and(char::is_whitespace)
}

/// Segundos entre avisos de avance: un `tar -v` sobre una carpeta grande
/// escupe miles de líneas por segundo.
const INTERVALO: f64 = 0.3;

/// Cuántos mensajes de problema se guardan. Con uno por archivo de una
/// carpeta entera no se gana nada: los primeros ya dicen qué pasó.
const MAX_DIAGNOSTICOS: usize = 50;

/// Lee el avance de la salida del comando.
///
/// Los avisos y errores se guardan aparte del avance. Si no, en una
/// compresión de miles de archivos quedarían sepultados bajo el listado.
pub struct Seguidor {
    medicion: Option<Medicion>,
    total: u64,
    diagnosticos: Vec<String>,
    lineas: u64,
    /// Bytes o archivos, según la medición.
    hechas: u64,
    porcentaje: Option<u8>,
    ultimo_aviso: f64,
}

impl Seguidor {
    pub fn nuevo(medicion: Option<Medicion>, total: u64) -> Self {
        Self { medicion, total, diagnosticos: Vec::new(), lineas: 0, hechas: 0, porcentaje: None, ultimo_aviso: 0.0 }
    }

    /// Recibe una línea de la salida. `transcurrido` son los segundos desde
    /// que empezó la operación. Devuelve el porcentaje y el detalle cuando
    /// toca avisar: como mucho unas tres veces por segundo.
    pub fn recibir(&mut self, linea: &str, transcurrido: f64) -> Option<(Option<u8>, String)> {
        let texto = linea.trim();
        if !texto.is_empty() {
            self.lineas += 1;
            // La línea va sin recortar: en zip y unzip la sangría es lo que
            // distingue una entrada del encabezado.
            if !self.leer(linea) {
                self.anotar(texto);
            }
        }
        if transcurrido - self.ultimo_aviso < INTERVALO {
            return None;
        }
        self.ultimo_aviso = transcurrido;
        Some((self.porcentaje, self.detalle(transcurrido)))
    }

    /// Actualiza lo hecho con lo que diga la línea. Dice si era avance: lo
    /// que no lo es puede ser un aviso.
    fn leer(&mut self, linea: &str) -> bool {
        let Some(medicion) = &self.medicion else {
            return false;
        };
        let encontrado = medicion.patron.leer(linea);
        match (medicion.tipo, encontrado) {
            (Tipo::Porcentaje, Some(valor)) => {
                self.porcentaje = Some(valor.min(100) as u8);
                return true;
            }
            (Tipo::Porcentaje, None) => return false,
            (Tipo::Entradas, Some(_)) => self.hechas += 1,
            // Los bytes son acumulados: si una línea llegara cortada y diera
            // un número menor, retroceder sería peor que ignorarlo.
            (Tipo::Bytes, Some(valor)) => self.hechas = self.hechas.max(valor),
            (_, None) => {}
        }
        if let Some(porcentaje) = self.hechas.saturating_mul(100).checked_div(self.total) {
            self.porcentaje = Some(porcentaje.min(100) as u8);
        }
        encontrado.is_some()
    }

    fn anotar(&mut self, linea: &str) {
        if self.diagnosticos.len() < MAX_DIAGNOSTICOS && es_diagnostico(linea) && parece_problema(linea) {
            self.diagnosticos.push(linea.to_owned());
        }
    }

    /// Los avisos y errores que dio la herramienta, uno por renglón.
    pub fn problemas(&self) -> String {
        self.diagnosticos.join("\n")
    }

    /// El avance en palabras, que es lo que lee el lector de pantalla.
    pub fn detalle(&self, transcurrido: f64) -> String {
        let Some(porcentaje) = self.porcentaje else {
            return format!("{} línea{} de avance", self.lineas, if self.lineas == 1 { "" } else { "s" });
        };
        let mut partes = vec![format!("{porcentaje} %")];
        if let Some(medicion) = self.medicion.as_ref().filter(|_| self.total > 0) {
            partes.push(if medicion.unidad == "bytes" {
                format!("{} de {}", tamano_legible(self.hechas), tamano_legible(self.total))
            } else {
                // Alguna línea suelta puede parecerse a una entrada; lo que
                // se muestra no puede pasarse del total.
                format!("{} de {} {}", self.hechas.min(self.total), self.total, medicion.unidad)
            });
        }
        let restante = self.restante(transcurrido);
        if !restante.is_empty() {
            partes.push(restante);
        }
        partes.join(" — ")
    }

    /// Cuánto falta, calculado con el ritmo que lleva hasta ahora.
    fn restante(&self, transcurrido: f64) -> String {
        let porcentaje = match self.porcentaje {
            Some(p) if p > 0 && p < 100 => f64::from(p),
            _ => return String::new(),
        };
        // Los primeros segundos no dicen nada del ritmo real.
        if transcurrido < 5.0 {
            return String::new();
        }
        let segundos = (transcurrido * (100.0 - porcentaje) / porcentaje) as u64;
        if segundos < 60 {
            "queda menos de un minuto".to_owned()
        } else if segundos < 3600 {
            format!("quedan unos {} min", segundos / 60)
        } else {
            format!("quedan unas {} h {} min", segundos / 3600, segundos / 60 % 60)
        }
    }
}
