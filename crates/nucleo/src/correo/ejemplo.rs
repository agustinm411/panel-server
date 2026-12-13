//! Una salida de la detección de ejemplo (Debian, Postfix 3.8, Dovecot
//! 2.3) y cómo variarla, para las pruebas.

use super::estado::Estado;
use super::formatos::secciones;

/// También la usan las pruebas de `remoto`.
pub const BASE: &str = include_str!("ejemplo.txt");

/// La salida de ejemplo con unas secciones reemplazadas (o agregadas).
pub fn salida(cambios: &[(&str, &str)]) -> String {
    let mut todas = secciones(BASE);
    for (nombre, texto) in cambios {
        match todas.iter_mut().find(|(n, _)| n == nombre) {
            Some(par) => par.1 = texto.to_string(),
            None => todas.push((nombre.to_string(), texto.to_string())),
        }
    }
    todas.iter().map(|(nombre, texto)| format!("@@{nombre}@@\n{texto}\n")).collect()
}

/// La salida de ejemplo con unos parámetros de `postconf` cambiados, y
/// además unas secciones.
pub fn salida_con(parametros: &[(&str, &str)], cambios: &[(&str, &str)]) -> String {
    let todas = secciones(BASE);
    let mut lineas: Vec<String> = super::formatos::seccion(&todas, "postconf").lines().map(str::to_owned).collect();
    for (clave, valor) in parametros {
        let nueva = format!("{clave} = {valor}").trim_end().to_owned();
        match lineas.iter_mut().find(|l| l.split(" =").next() == Some(clave)) {
            Some(linea) => *linea = nueva,
            None => lineas.push(nueva),
        }
    }
    let postconf = lineas.join("\n");
    let mut todos = vec![("postconf", postconf.as_str())];
    todos.extend_from_slice(cambios);
    salida(&todos)
}

pub fn estado() -> Estado {
    Estado::leer(BASE, None)
}

pub fn estado_con(parametros: &[(&str, &str)], cambios: &[(&str, &str)]) -> Estado {
    Estado::leer(&salida_con(parametros, cambios), None)
}
