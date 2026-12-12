//! Rutas del servidor remoto: siempre con «/», sea cual sea el sistema local.

/// La ruta de `nombre` dentro de `carpeta`.
pub fn unir(carpeta: &str, nombre: &str) -> String {
    if carpeta.ends_with('/') { format!("{carpeta}{nombre}") } else { format!("{carpeta}/{nombre}") }
}

/// La carpeta que contiene la ruta; «/» si ya es la raíz.
pub fn padre(ruta: &str) -> String {
    match ruta.trim_end_matches('/').rfind('/') {
        Some(corte) if corte > 0 => ruta[..corte].to_owned(),
        _ => "/".to_owned(),
    }
}

/// El último tramo de la ruta, sin las barras finales.
pub fn nombre(ruta: &str) -> &str {
    let limpia = ruta.trim_end_matches('/');
    limpia.rsplit('/').next().unwrap_or(limpia)
}

/// Lo que va antes del último tramo, como `dirname`: vacío si la ruta no
/// tiene barras.
pub fn carpeta_de(ruta: &str) -> &str {
    let Some(corte) = ruta.rfind('/') else {
        return "";
    };
    let cabeza = &ruta[..=corte];
    let sin_barras = cabeza.trim_end_matches('/');
    if sin_barras.is_empty() { "/" } else { sin_barras }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unir_no_duplica_la_barra() {
        assert_eq!(unir("/", "etc"), "/etc");
        assert_eq!(unir("/home/ana", "a b"), "/home/ana/a b");
        assert_eq!(unir("/home/ana/", "x"), "/home/ana/x");
    }

    #[test]
    fn padre_de_una_ruta() {
        assert_eq!(padre("/home/ana"), "/home");
        assert_eq!(padre("/home/ana/"), "/home");
        assert_eq!(padre("/home"), "/");
        assert_eq!(padre("/"), "/");
    }

    #[test]
    fn nombre_de_una_ruta() {
        assert_eq!(nombre("/home/ana/notas.txt"), "notas.txt");
        assert_eq!(nombre("/home/ana/"), "ana");
        assert_eq!(nombre("suelto"), "suelto");
        assert_eq!(nombre("/"), "");
    }

    #[test]
    fn carpeta_de_como_dirname() {
        assert_eq!(carpeta_de("/a/b"), "/a");
        assert_eq!(carpeta_de("/b"), "/");
        assert_eq!(carpeta_de("b"), "");
        assert_eq!(carpeta_de("/a//b"), "/a");
    }
}
