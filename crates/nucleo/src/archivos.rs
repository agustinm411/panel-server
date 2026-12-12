//! Administrador de archivos: los textos que se le muestran al usuario.

use crate::listado::Entrada;

/// La «s» del plural, o nada si es uno solo.
pub fn plural(cantidad: usize) -> &'static str {
    if cantidad == 1 { "" } else { "s" }
}

/// «3 elementos copiados», «1 elemento eliminado»…
pub fn elementos(cantidad: usize, participio: &str) -> String {
    let s = plural(cantidad);
    format!("{cantidad} elemento{s} {participio}{s}")
}

/// Sobre qué se va a operar, para el encabezado de un diálogo.
pub fn descripcion(entradas: &[&Entrada]) -> String {
    match entradas {
        [unica] => format!("Elemento: {}", unica.nombre),
        _ => format!("{} elementos seleccionados", entradas.len()),
    }
}

/// La pregunta antes de eliminar lo elegido. `entradas` no está vacío.
pub fn mensaje_supresion(entradas: &[&Entrada]) -> String {
    let mut mensaje = match entradas {
        [unica] if unica.tipo == "d" => {
            format!("¿Confirma la supresión de la carpeta '{}'?", unica.nombre)
        }
        [unica] => format!("¿Confirma la supresión del archivo '{}'?", unica.nombre),
        _ => "¿Confirma la supresión de múltiples archivos?".to_string(),
    };
    if entradas.iter().any(|e| e.tipo == "d") {
        mensaje.push_str("\n\nSe eliminará también todo su contenido.");
    }
    mensaje
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entrada(nombre: &str, tipo: &str) -> Entrada {
        Entrada {
            nombre: nombre.into(),
            tipo: tipo.into(),
            destino: tipo.into(),
            ..Entrada::default()
        }
    }

    #[test]
    fn plurales() {
        assert_eq!(plural(1), "");
        assert_eq!(plural(0), "s");
        assert_eq!(plural(2), "s");
        assert_eq!(elementos(1, "eliminado"), "1 elemento eliminado");
        assert_eq!(elementos(3, "copiado"), "3 elementos copiados");
    }

    #[test]
    fn supresion_de_un_archivo() {
        assert_eq!(
            mensaje_supresion(&[&entrada("notas.txt", "f")]),
            "¿Confirma la supresión del archivo 'notas.txt'?"
        );
    }

    #[test]
    fn supresion_de_una_carpeta_avisa_del_contenido() {
        assert_eq!(
            mensaje_supresion(&[&entrada("www", "d")]),
            "¿Confirma la supresión de la carpeta 'www'?\n\nSe eliminará también todo su contenido."
        );
    }

    #[test]
    fn supresion_de_varios() {
        assert_eq!(
            mensaje_supresion(&[&entrada("a", "f"), &entrada("b", "l")]),
            "¿Confirma la supresión de múltiples archivos?"
        );
        assert_eq!(
            mensaje_supresion(&[&entrada("a", "f"), &entrada("b", "d")]),
            "¿Confirma la supresión de múltiples archivos?\n\nSe eliminará también todo su contenido."
        );
    }

    #[test]
    fn descripcion_de_lo_elegido() {
        assert_eq!(descripcion(&[&entrada("a", "f")]), "Elemento: a");
        assert_eq!(
            descripcion(&[&entrada("a", "f"), &entrada("b", "d")]),
            "2 elementos seleccionados"
        );
    }
}
