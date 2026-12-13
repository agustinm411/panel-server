//! Cambiar la etiqueta de la imagen en el archivo Compose.
//!
//! No hay un analizador de YAML entre las dependencias, y reescribir el
//! archivo entero perdería los comentarios y el formato. Se cambia solo la
//! línea `image:` del servicio, y si el archivo hace algo que esta lectura
//! sencilla no entiende, no se toca y se explica por qué.

use nucleo::rutas;

/// El archivo no se puede editar con seguridad; el texto dice por qué.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoEditable(pub String);

/// Una línea `clave: resto`.
struct Linea<'a> {
    sangria: &'a str,
    /// La clave tal como está escrita, con sus comillas si las tiene.
    clave: &'a str,
    /// Lo que sigue a los dos puntos.
    resto: &'a str,
}

impl Linea<'_> {
    fn nombre(&self) -> &str {
        match self.clave.as_bytes().first() {
            Some(b'"' | b'\'') => &self.clave[1..self.clave.len() - 1],
            _ => self.clave,
        }
    }
}

/// Lee una línea sin su fin de línea. Nada si no es `clave: valor`: la
/// clave no puede empezar por espacio, comilla suelta, `#` ni `-`, ni tener
/// `#`, y tras los dos puntos va un espacio o nada.
fn leer_linea(linea: &str) -> Option<Linea<'_>> {
    let cuerpo = linea.trim_start_matches(' ');
    let sangria = &linea[..linea.len() - cuerpo.len()];
    let primera = cuerpo.chars().next()?;
    let (clave, tras_clave) = if matches!(primera, '"' | '\'') {
        let cierre = cuerpo[1..].find(primera)? + 1;
        if primera == '"' && cuerpo[1..cierre].contains('"') {
            return None;
        }
        cuerpo.split_at(cierre + 1)
    } else {
        if primera.is_whitespace() || matches!(primera, '#' | '-') {
            return None;
        }
        let corte = primera.len_utf8() + cuerpo[primera.len_utf8()..].find(':')?;
        if cuerpo[primera.len_utf8()..corte].contains('#') {
            return None;
        }
        (cuerpo[..corte].trim_end(), &cuerpo[corte..])
    };
    let resto = tras_clave.trim_start().strip_prefix(':')?;
    (resto.is_empty() || resto.starts_with(char::is_whitespace)).then_some(Linea { sangria, clave, resto })
}

/// Las líneas con su fin de línea.
fn partir(texto: &str) -> Vec<&str> {
    let mut lineas = Vec::new();
    let mut resto = texto;
    while !resto.is_empty() {
        let fin = match resto.find(['\n', '\r']) {
            Some(lugar) if resto[lugar..].starts_with("\r\n") => lugar + 2,
            Some(lugar) => lugar + 1,
            None => resto.len(),
        };
        lineas.push(&resto[..fin]);
        resto = &resto[fin..];
    }
    lineas
}

fn sin_fin(linea: &str) -> &str {
    linea.trim_end_matches(['\r', '\n'])
}

fn significativa(linea: &str) -> bool {
    let texto = linea.trim();
    !texto.is_empty() && !texto.starts_with('#') && texto != "---" && texto != "..."
}

fn sangria(linea: &str) -> usize {
    linea.len() - linea.trim_start_matches(' ').len()
}

fn sin_comentario(resto: &str) -> &str {
    let resto = resto.trim();
    if resto.starts_with('#') { "" } else { resto }
}

/// Las líneas de un bloque: las que siguen a `desde` con más sangría.
fn bloque(lineas: &[&str], desde: usize, nivel: usize) -> std::ops::Range<usize> {
    let mut fin = desde + 1;
    while fin < lineas.len() && !(significativa(lineas[fin]) && sangria(lineas[fin]) <= nivel) {
        fin += 1;
    }
    desde + 1..fin
}

/// Las líneas `clave: valor` del primer nivel de un bloque.
fn hijos<'a>(lineas: &[&'a str], rango: std::ops::Range<usize>) -> Vec<(usize, Linea<'a>)> {
    let mut nivel = None;
    let mut encontrados = Vec::new();
    for i in rango {
        if !significativa(lineas[i]) {
            continue;
        }
        if sangria(lineas[i]) != *nivel.get_or_insert(sangria(lineas[i])) {
            continue;
        }
        if let Some(linea) = leer_linea(sin_fin(lineas[i])) {
            encontrados.push((i, linea));
        }
    }
    encontrados
}

/// Lo que va tras `image:`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Valor {
    pub valor: String,
    /// La comilla con la que está escrito, si la tiene.
    pub comillas: String,
    /// El comentario, con los espacios que lo separaban.
    pub comentario: String,
}

fn valor(resto: &str) -> Result<Valor, NoEditable> {
    let resto = resto.trim();
    if let Some(comilla) = resto.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let cierre = resto[1..]
            .find(comilla)
            .ok_or_else(|| NoEditable("la línea image: tiene unas comillas sin cerrar.".into()))?
            + 1;
        return Ok(Valor { valor: resto[1..cierre].into(), comillas: comilla.into(), comentario: resto[cierre + 1..].into() });
    }
    let (escrito, comentario) = match resto.find(" #") {
        Some(lugar) => {
            let escrito = &resto[..lugar];
            (escrito, format!("{}{}", &escrito[escrito.trim_end().len()..], &resto[lugar..]))
        }
        None => (resto, String::new()),
    };
    Ok(Valor { valor: escrito.trim().into(), comillas: String::new(), comentario })
}

/// El número de línea y el valor de la línea `image:` del servicio.
///
/// Nada si el servicio no está o no tiene `image:` en este archivo; falla
/// si está, pero de una forma que no se puede editar sin riesgo.
pub fn buscar_imagen(texto: &str, servicio: &str) -> Result<Option<(usize, Valor)>, NoEditable> {
    let lineas = partir(texto);
    let mut servicios = None;
    for (i, linea) in lineas.iter().enumerate() {
        if !significativa(linea) || sangria(linea) > 0 {
            continue;
        }
        if let Some(leida) = leer_linea(sin_fin(linea))
            && leida.nombre() == "services"
        {
            if !sin_comentario(leida.resto).is_empty() {
                return Err(NoEditable("los servicios están escritos en una sola línea ({…}).".into()));
            }
            servicios = Some(i);
            break;
        }
    }
    let Some(servicios) = servicios else {
        return Ok(None);
    };

    for (i, leida) in hijos(&lineas, bloque(&lineas, servicios, 0)) {
        if leida.nombre() != servicio {
            continue;
        }
        let resto = sin_comentario(leida.resto);
        if !resto.is_empty() && !resto.starts_with('&') {
            return Err(NoEditable(format!(
                "el servicio «{servicio}» está escrito en una sola línea o es una referencia YAML (*)."
            )));
        }
        let propios = hijos(&lineas, bloque(&lineas, i, sangria(lineas[i])));
        if let Some((j, imagen)) = propios.iter().find(|(_, hijo)| hijo.nombre() == "image") {
            return Ok(Some((*j, valor(imagen.resto)?)));
        }
        if propios.iter().any(|(_, hijo)| hijo.nombre() == "<<") {
            return Err(NoEditable(format!("el servicio «{servicio}» toma su configuración de una plantilla YAML (<<).")));
        }
        return Ok(None);
    }
    Ok(None)
}

fn comprobar_valor(valor: &str) -> Result<(), NoEditable> {
    let primera = valor.chars().next();
    if matches!(primera, None | Some('|' | '>')) {
        return Err(NoEditable("la imagen no está escrita en la misma línea que image:.".into()));
    }
    if valor.contains('$') {
        return Err(NoEditable(format!(
            "la imagen usa una variable ({valor}). Cambie su valor en el archivo .env del proyecto o en el entorno."
        )));
    }
    if matches!(primera, Some('*' | '&' | '!')) {
        return Err(NoEditable("la imagen es una referencia YAML.".into()));
    }
    Ok(())
}

/// El texto con la imagen del servicio cambiada.
pub fn cambiar_imagen(texto: &str, servicio: &str, imagen: &str) -> Result<String, NoEditable> {
    let Some((numero, actual)) = buscar_imagen(texto, servicio)? else {
        return Err(NoEditable(format!("el servicio «{servicio}» no tiene una línea image:.")));
    };
    comprobar_valor(&actual.valor)?;
    let mut lineas: Vec<String> = partir(texto).into_iter().map(str::to_string).collect();
    let linea = lineas[numero].clone();
    let cuerpo = sin_fin(&linea);
    let fin = &linea[cuerpo.len()..];
    let Some(leida) = leer_linea(cuerpo) else {
        return Err(NoEditable(format!("el servicio «{servicio}» no tiene una línea image:.")));
    };
    let separacion = match &leida.resto[..leida.resto.len() - leida.resto.trim_start().len()] {
        "" => " ",
        separacion => separacion,
    };
    let Valor { comillas, comentario, .. } = actual;
    lineas[numero] = format!("{}{}:{separacion}{comillas}{imagen}{comillas}{comentario}{fin}", leida.sangria, leida.clave);
    Ok(lineas.concat())
}

/// De los archivos del proyecto, el que define la imagen del servicio.
///
/// `textos` son pares (ruta, texto) en el orden de `-f`: el último que la
/// define es el que manda. Devuelve la ruta.
pub fn archivo_editable(textos: &[(String, String)], servicio: &str) -> Result<String, NoEditable> {
    for (ruta, texto) in textos.iter().rev() {
        let en_archivo = |NoEditable(motivo)| NoEditable(format!("{}: {motivo}", rutas::nombre(ruta)));
        if let Some((_, encontrada)) = buscar_imagen(texto, servicio).map_err(en_archivo)? {
            comprobar_valor(&encontrada.valor).map_err(en_archivo)?;
            return Ok(ruta.clone());
        }
    }
    Err(NoEditable(format!("ningún archivo del proyecto tiene una línea image: para el servicio «{servicio}».")))
}
