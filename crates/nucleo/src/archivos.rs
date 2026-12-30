//! Administrador de archivos: los comandos y los textos que se le muestran
//! al usuario.

use crate::ResultadoComando;
use crate::listado::Entrada;
use crate::shell::citar;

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
    let carpetas = entradas.iter().filter(|e| e.tipo == "d").count();
    let que = match entradas {
        [unica] if carpetas == 1 => format!("la carpeta '{}'", unica.nombre),
        [unica] => format!("el archivo '{}'", unica.nombre),
        _ if carpetas == 0 => format!("{} archivos", entradas.len()),
        _ if carpetas == entradas.len() => format!("{carpetas} carpetas"),
        _ => format!("{} elementos", entradas.len()),
    };
    let contenido = match (carpetas, entradas.len()) {
        (0, _) => "",
        (1, 1) => "Se eliminará también todo su contenido. ",
        (1, _) => "Hay una carpeta: se eliminará también todo su contenido. ",
        _ => "Se eliminará también todo el contenido de las carpetas. ",
    };
    format!("¿Eliminar {que}?\n\n{contenido}Esta acción no se puede deshacer.")
}

fn citadas(rutas: &[String]) -> String {
    rutas.iter().map(|r| citar(r)).collect::<Vec<_>>().join(" ")
}

/// Lo que se le dice al usuario cuando el comando falló.
pub fn mensaje_fallo(resultado: &ResultadoComando, herramienta: Option<&str>) -> String {
    let mensaje = resultado.mensaje();
    if !mensaje.is_empty() {
        return mensaje;
    }
    match herramienta {
        Some(herramienta) => format!("{herramienta} devolvió el código {}", resultado.estado),
        None => format!("El comando devolvió el código {}", resultado.estado),
    }
}

pub fn validar_rutas(rutas: &[String]) -> Result<(), String> {
    if rutas.is_empty() {
        return Err("Seleccione al menos un archivo o carpeta".to_owned());
    }
    if rutas.iter().any(|r| r.is_empty() || r.contains('\0')) {
        return Err("Hay una ruta vacía o inválida".to_owned());
    }
    Ok(())
}

/// Los tramos de la ruta relativa de algo que se sube («fotos/2024/a.jpg»).
/// Se rechaza todo lo que pueda salirse de la carpeta de destino.
pub fn partes_relativas(relativa: &str) -> Result<Vec<String>, String> {
    let partes: Vec<String> = relativa
        .replace('\\', "/")
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .map(str::to_owned)
        .collect();
    if partes.is_empty() || partes.iter().any(|p| p == ".." || p.contains('\0')) {
        return Err(format!("Nombre de archivo inválido: '{relativa}'"));
    }
    Ok(partes)
}

/// Para saber si el destino de una subida existe y es una carpeta: contesta
/// `carpeta`, `otro` o nada.
pub fn cmd_es_carpeta(destino: &str) -> String {
    let ruta = citar(destino);
    format!("if [ -d {ruta} ]; then echo carpeta; elif [ -e {ruta} ]; then echo otro; fi")
}

// --- Copiar, cortar y pegar ------------------------------------------------------

/// `cp -a` conserva permisos, propietario y fechas; sin ella una copia
/// hecha como root dejaría todo con el modo por defecto.
pub fn cmd_pegar(origenes: &[String], destino: &str, cortar: bool) -> String {
    let base = if cortar { "mv -- " } else { "cp -a -- " };
    format!("{base}{} {}", citadas(origenes), citar(destino))
}

pub fn error_pegar(cortar: bool) -> &'static str {
    if cortar { "No se pudieron mover los elementos" } else { "No se pudieron copiar los elementos" }
}

pub fn aviso_pegado(cantidad: usize, cortar: bool, destino: &str) -> String {
    format!("{} a {destino}", elementos(cantidad, if cortar { "movido" } else { "copiado" }))
}

// --- Renombrar -------------------------------------------------------------------

/// Lo que contesta [`cmd_renombrar`] si el nombre nuevo está ocupado.
pub const YA_EXISTE: &str = "existe";

/// Un nombre para algo dentro de una carpeta, no una ruta.
pub fn validar_nombre(nombre: &str) -> Result<(), String> {
    if nombre.trim().is_empty() {
        return Err("Escriba el nombre nuevo.".to_owned());
    }
    if matches!(nombre, "." | "..") {
        return Err(format!("'{nombre}' no se puede usar como nombre."));
    }
    if nombre.contains(['/', '\0']) {
        return Err("El nombre no puede tener el carácter «/».".to_owned());
    }
    Ok(())
}

pub fn texto_ocupado(nombre: &str) -> String {
    format!("Ya existe '{nombre}' en esta carpeta. Elija otro nombre.")
}

/// No reemplaza nada: `mv` pisaría un archivo, o metería lo renombrado
/// dentro de una carpeta. `-L` ve también los enlaces rotos.
pub fn cmd_renombrar(origen: &str, destino: &str) -> String {
    let (o, d) = (citar(origen), citar(destino));
    format!("if [ -e {d} ] || [ -L {d} ]; then echo {YA_EXISTE}; else mv -- {o} {d}; fi")
}

/// Si `ruta` es `origen` o algo de dentro.
pub fn alcanza(origen: &str, ruta: &str) -> bool {
    ruta.strip_prefix(origen).is_some_and(|resto| resto.is_empty() || resto.starts_with('/'))
}

// --- Eliminar --------------------------------------------------------------------

pub fn cmd_eliminar(rutas: &[String]) -> String {
    format!("rm -rf -- {}", citadas(rutas))
}

// --- Permisos y propietario ------------------------------------------------------

/// Un número octal de 3 o 4 cifras.
pub fn modo_valido(modo: &str) -> bool {
    (3..=4).contains(&modo.len()) && modo.bytes().all(|b| (b'0'..=b'7').contains(&b))
}

pub fn cmd_permisos(modo: &str, recursivo: bool, rutas: &[String]) -> String {
    format!("{}{modo} -- {}", if recursivo { "chmod -R " } else { "chmod " }, citadas(rutas))
}

/// El modo como lo muestra el diálogo de permisos: «0644  (rw-r--r--)».
pub fn texto_modo(modo: u32) -> String {
    let rwx: String =
        (0..9).map(|i| if modo & (0o400 >> i) != 0 { ['r', 'w', 'x'][i % 3] } else { '-' }).collect();
    format!("{:04o}  ({rwx})", modo & 0o7777)
}

/// El argumento de chown, ya citado: `usuario`, `:grupo` o `usuario:grupo`.
/// `None` si no se indicó ni propietario ni grupo.
pub fn especificacion_propietario(usuario: &str, grupo: &str) -> Option<String> {
    match (usuario.trim(), grupo.trim()) {
        ("", "") => None,
        (usuario, "") => Some(citar(usuario)),
        ("", grupo) => Some(citar(&format!(":{grupo}"))),
        (usuario, grupo) => Some(citar(&format!("{usuario}:{grupo}"))),
    }
}

pub fn cmd_propietario(especificacion: &str, recursivo: bool, rutas: &[String]) -> String {
    format!("{}{especificacion} -- {}", if recursivo { "chown -R " } else { "chown " }, citadas(rutas))
}

/// Cuentas (`passwd`) o grupos (`group`) del servidor.
pub fn cmd_nombres(base: &str) -> String {
    format!("getent {base} 2>/dev/null || cat /etc/{base}")
}

/// Los nombres, ordenados, de la salida de [`cmd_nombres`].
pub fn leer_nombres(salida: &str) -> Vec<String> {
    let mut nombres: Vec<String> =
        salida.lines().filter_map(|linea| linea.split_once(':')).map(|(nombre, _)| nombre.to_owned()).collect();
    nombres.sort();
    nombres
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entrada(nombre: &str, tipo: &str) -> Entrada {
        Entrada { nombre: nombre.into(), tipo: tipo.into(), destino: tipo.into(), ..Entrada::default() }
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
            "¿Eliminar el archivo 'notas.txt'?\n\nEsta acción no se puede deshacer."
        );
    }

    #[test]
    fn supresion_de_una_carpeta_avisa_del_contenido() {
        assert_eq!(
            mensaje_supresion(&[&entrada("www", "d")]),
            "¿Eliminar la carpeta 'www'?\n\nSe eliminará también todo su contenido. Esta acción no se puede deshacer."
        );
    }

    #[test]
    fn supresion_de_varios() {
        assert_eq!(
            mensaje_supresion(&[&entrada("a", "f"), &entrada("b", "l")]),
            "¿Eliminar 2 archivos?\n\nEsta acción no se puede deshacer."
        );
        assert_eq!(
            mensaje_supresion(&[&entrada("a", "f"), &entrada("b", "d")]),
            "¿Eliminar 2 elementos?\n\nHay una carpeta: se eliminará también todo su contenido. Esta acción no se puede deshacer."
        );
        assert_eq!(
            mensaje_supresion(&[&entrada("a", "d"), &entrada("b", "d")]),
            "¿Eliminar 2 carpetas?\n\nSe eliminará también todo el contenido de las carpetas. Esta acción no se puede deshacer."
        );
    }

    #[test]
    fn descripcion_de_lo_elegido() {
        assert_eq!(descripcion(&[&entrada("a", "f")]), "Elemento: a");
        assert_eq!(descripcion(&[&entrada("a", "f"), &entrada("b", "d")]), "2 elementos seleccionados");
    }

    fn rutas(lista: &[&str]) -> Vec<String> {
        lista.iter().map(|r| (*r).to_owned()).collect()
    }

    #[test]
    fn comandos_de_pegar_y_eliminar() {
        assert_eq!(cmd_pegar(&rutas(&["/a b", "/c"]), "/dst", false), "cp -a -- '/a b' /c /dst");
        assert_eq!(cmd_pegar(&rutas(&["-x"]), "/d'e", true), "mv -- -x '/d'\"'\"'e'");
        assert_eq!(cmd_eliminar(&rutas(&["/a\nb", "-rf"])), "rm -rf -- '/a\nb' -rf");
        assert_eq!(error_pegar(true), "No se pudieron mover los elementos");
        assert_eq!(error_pegar(false), "No se pudieron copiar los elementos");
        assert_eq!(aviso_pegado(2, false, "/dst"), "2 elementos copiados a /dst");
        assert_eq!(aviso_pegado(1, true, "/dst"), "1 elemento movido a /dst");
    }

    #[test]
    fn nombres_para_renombrar() {
        for bueno in ["b.txt", ".oculto", "a b", "-rf", "..."] {
            assert_eq!(validar_nombre(bueno), Ok(()), "{bueno}");
        }
        for malo in ["", "  ", ".", "..", "a/b", "/", "a\0b"] {
            assert!(validar_nombre(malo).is_err(), "{malo:?}");
        }
    }

    #[test]
    fn que_rutas_deja_viejas_un_renombre() {
        assert!(alcanza("/a/fotos", "/a/fotos"));
        assert!(alcanza("/a/fotos", "/a/fotos/x.jpg"));
        assert!(!alcanza("/a/fotos", "/a/fotos2"));
        assert!(!alcanza("/a/fotos", "/a"));
    }

    #[cfg(unix)]
    #[test]
    fn renombrar_no_reemplaza_nada() {
        use std::fs;
        let carpeta = std::env::temp_dir().join(format!("panel-renombrar-{}", std::process::id()));
        fs::create_dir_all(carpeta.join("carpeta")).unwrap();
        fs::write(carpeta.join("-a 'b'"), "uno").unwrap();
        fs::write(carpeta.join("ocupado"), "dos").unwrap();
        std::os::unix::fs::symlink("nada", carpeta.join("roto")).unwrap();
        let renombrar = |de: &str, a: &str| {
            let ruta = |nombre: &str| carpeta.join(nombre).to_str().unwrap().to_owned();
            let salida =
                std::process::Command::new("sh").args(["-c", &cmd_renombrar(&ruta(de), &ruta(a))]).output().unwrap();
            assert!(salida.status.success(), "{salida:?}");
            String::from_utf8(salida.stdout).unwrap().trim().to_owned()
        };
        for ocupado in ["ocupado", "carpeta", "roto"] {
            assert_eq!(renombrar("-a 'b'", ocupado), YA_EXISTE);
        }
        assert_eq!(fs::read_to_string(carpeta.join("ocupado")).unwrap(), "dos");
        assert_eq!(renombrar("-a 'b'", "$nuevo"), "");
        assert_eq!(fs::read_to_string(carpeta.join("$nuevo")).unwrap(), "uno");
        assert_eq!(renombrar("carpeta", "otra"), "");
        assert!(carpeta.join("otra").is_dir() && !carpeta.join("carpeta").exists());
        fs::remove_dir_all(&carpeta).unwrap();
    }

    #[test]
    fn comandos_de_permisos_y_propietario() {
        assert_eq!(cmd_permisos("0755", true, &rutas(&["/a b"])), "chmod -R 0755 -- '/a b'");
        assert_eq!(cmd_permisos("644", false, &rutas(&["/a", "/b"])), "chmod 644 -- /a /b");
        assert!(modo_valido("644") && modo_valido("0755") && modo_valido("7777"));
        assert!(!modo_valido("64") && !modo_valido("0888") && !modo_valido("07555") && !modo_valido("u+x"));
        assert_eq!(especificacion_propietario(" ana ", " web "), Some("ana:web".to_owned()));
        assert_eq!(especificacion_propietario("ana", ""), Some("ana".to_owned()));
        assert_eq!(especificacion_propietario("", "los web"), Some("':los web'".to_owned()));
        assert_eq!(especificacion_propietario(" ", ""), None);
        assert_eq!(cmd_propietario("ana:web", true, &rutas(&["/a"])), "chown -R ana:web -- /a");
        assert_eq!(cmd_propietario(":web", false, &rutas(&["/a", "/b c"])), "chown :web -- /a '/b c'");
    }

    #[test]
    fn nombres_de_cuentas() {
        assert_eq!(cmd_nombres("passwd"), "getent passwd 2>/dev/null || cat /etc/passwd");
        assert_eq!(leer_nombres("root:x:0:0\nsin dos puntos\nana:x:1000\n"), ["ana", "root"]);
    }

    #[test]
    fn mensaje_de_un_fallo() {
        assert_eq!(mensaje_fallo(&ResultadoComando::nuevo("", "rm: no\n", 1), Some("rm")), "rm: no");
        assert_eq!(mensaje_fallo(&ResultadoComando::nuevo("", "", 2), Some("rm")), "rm devolvió el código 2");
        assert_eq!(mensaje_fallo(&ResultadoComando::nuevo("", "", 3), None), "El comando devolvió el código 3");
    }

    #[test]
    fn rutas_validas() {
        assert_eq!(validar_rutas(&[]), Err("Seleccione al menos un archivo o carpeta".to_owned()));
        assert_eq!(validar_rutas(&rutas(&["/a", ""])), Err("Hay una ruta vacía o inválida".to_owned()));
        assert_eq!(validar_rutas(&rutas(&["/a\0b"])), Err("Hay una ruta vacía o inválida".to_owned()));
        assert_eq!(validar_rutas(&rutas(&["/a"])), Ok(()));
    }

    #[test]
    fn partes_de_una_ruta_relativa() {
        assert_eq!(partes_relativas("fotos/2024/a.jpg").unwrap(), ["fotos", "2024", "a.jpg"]);
        assert_eq!(partes_relativas("a\\b/./c//d").unwrap(), ["a", "b", "c", "d"]);
        assert_eq!(partes_relativas("../x"), Err("Nombre de archivo inválido: '../x'".to_owned()));
        assert!(partes_relativas("a/../b").is_err());
        assert!(partes_relativas("").is_err());
        assert!(partes_relativas("./").is_err());
        assert!(partes_relativas("a\0b").is_err());
    }

    #[test]
    fn texto_de_un_modo() {
        assert_eq!(texto_modo(0o644), "0644  (rw-r--r--)");
        assert_eq!(texto_modo(0o4755), "4755  (rwxr-xr-x)");
        assert_eq!(texto_modo(0), "0000  (---------)");
    }

    #[test]
    fn comando_para_saber_si_es_carpeta() {
        assert_eq!(
            cmd_es_carpeta("/a b"),
            "if [ -d '/a b' ]; then echo carpeta; elif [ -e '/a b' ]; then echo otro; fi"
        );
    }
}
