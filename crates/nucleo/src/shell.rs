//! Citado de argumentos para el shell del servidor.

/// Deja `texto` como un único argumento para un shell POSIX.
///
/// Lo que solo tiene letras, dígitos y `_@%+=:,./-` va tal cual. Todo lo
/// demás va entre comillas simples; una comilla simple dentro del texto se
/// escribe cerrando las comillas, poniéndola entre comillas dobles y
/// volviendo a abrir.
pub fn citar(texto: &str) -> String {
    if texto.is_empty() {
        return "''".to_string();
    }
    let seguro = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    if texto.chars().all(seguro) {
        return texto.to_string();
    }
    format!("'{}'", texto.replace('\'', "'\"'\"'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vacio_va_entre_comillas() {
        assert_eq!(citar(""), "''");
    }

    #[test]
    fn caracteres_seguros_quedan_tal_cual() {
        assert_eq!(citar("abc_@%+=:,./-9"), "abc_@%+=:,./-9");
    }

    #[test]
    fn espacio_obliga_a_citar() {
        assert_eq!(citar("a b"), "'a b'");
    }

    #[test]
    fn comilla_simple_se_cierra_y_se_reabre() {
        assert_eq!(citar("it's"), "'it'\"'\"'s'");
    }

    #[test]
    fn no_ascii_se_cita() {
        assert_eq!(citar("ñ"), "'ñ'");
    }

    #[test]
    fn salto_de_linea_se_cita() {
        assert_eq!(citar("a\nb"), "'a\nb'");
    }
}
