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

/// La variable de entorno que marca los procesos de una operación.
const MARCA: &str = "PANEL_OPERACION";

/// `comando`, de modo que todos los procesos que lance lleven la marca
/// `id` en su entorno: así se los puede encontrar para detenerlos. `id`
/// solo puede tener letras y dígitos.
pub fn marcar(comando: &str, id: &str) -> String {
    format!("exec env {MARCA}={id} sh -c {}", citar(comando))
}

/// El comando que detiene los procesos marcados con `id`: primero les
/// pide que terminen y, a los que no hagan caso, los corta.
pub fn detener(id: &str) -> String {
    format!(
        "m() {{ for p in /proc/[0-9]*; do if tr '\\0' '\\n' 2>/dev/null < \"$p/environ\" | grep -qx '{MARCA}={id}'; \
         then kill -\"$1\" \"${{p#/proc/}}\" 2>/dev/null; fi; done; }}; m TERM; sleep 1; m KILL; true"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_comando_marcado_va_citado_entero() {
        assert_eq!(marcar("cd /a && tar c 'x y'", "ab12"), "exec env PANEL_OPERACION=ab12 sh -c 'cd /a && tar c '\"'\"'x y'\"'\"''");
    }

    #[test]
    fn detener_busca_la_marca_exacta() {
        let comando = detener("ab12");
        assert!(comando.contains("grep -qx 'PANEL_OPERACION=ab12'"), "{comando}");
        // El 2>/dev/null va antes: si no, no calla el aviso de un
        // environ que no se puede abrir.
        assert!(comando.starts_with("m() { for p in /proc/[0-9]*; do if tr '\\0' '\\n' 2>/dev/null < \"$p/environ\" | grep"), "{comando}");
        assert!(comando.ends_with("m TERM; sleep 1; m KILL; true"), "{comando}");
    }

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
