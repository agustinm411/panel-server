//! La carpeta donde el programa guarda sus datos, según el sistema.

use std::path::PathBuf;

/// Variable que, si está definida, manda sobre todo lo demás (pruebas).
pub const VARIABLE: &str = "PANEL_ADMIN_DATOS";

/// La carpeta de datos del programa. No la crea.
pub fn carpeta() -> PathBuf {
    carpeta_con(|nombre| std::env::var_os(nombre).map(PathBuf::from))
}

fn definida(variable: impl Fn(&str) -> Option<PathBuf>, nombre: &str) -> Option<PathBuf> {
    variable(nombre).filter(|v| !v.as_os_str().is_empty())
}

fn carpeta_con(variable: impl Fn(&str) -> Option<PathBuf>) -> PathBuf {
    if let Some(forzada) = definida(&variable, VARIABLE) {
        return forzada;
    }
    let casa = || definida(&variable, "HOME").unwrap_or_else(|| PathBuf::from("."));
    if cfg!(windows) {
        // La misma carpeta que usaba el programa original.
        let base = definida(&variable, "APPDATA")
            .or_else(|| definida(&variable, "USERPROFILE"))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("cliente-ssh")
    } else if cfg!(target_os = "macos") {
        casa()
            .join("Library")
            .join("Application Support")
            .join("panel-admin")
    } else {
        definida(&variable, "XDG_CONFIG_HOME")
            .unwrap_or_else(|| casa().join(".config"))
            .join("panel-admin")
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn entorno<'a>(pares: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<PathBuf> + 'a {
        move |nombre| {
            pares
                .iter()
                .find(|(n, _)| *n == nombre)
                .map(|(_, v)| PathBuf::from(v))
        }
    }

    #[test]
    fn la_variable_de_pruebas_manda() {
        let e = entorno(&[
            (VARIABLE, "/tmp/datos"),
            ("HOME", "/home/ana"),
            ("APPDATA", "C:\\x"),
        ]);
        assert_eq!(carpeta_con(e), PathBuf::from("/tmp/datos"));
    }

    #[test]
    fn una_variable_vacia_no_cuenta() {
        let con = carpeta_con(entorno(&[(VARIABLE, ""), ("HOME", "/home/ana")]));
        let sin = carpeta_con(entorno(&[("HOME", "/home/ana")]));
        assert_eq!(con, sin);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn en_linux_sigue_a_xdg() {
        assert_eq!(
            carpeta_con(entorno(&[("HOME", "/home/ana")])),
            PathBuf::from("/home/ana/.config/panel-admin")
        );
        assert_eq!(
            carpeta_con(entorno(&[
                ("HOME", "/home/ana"),
                ("XDG_CONFIG_HOME", "/cfg")
            ])),
            PathBuf::from("/cfg/panel-admin")
        );
    }
}
