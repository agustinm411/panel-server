//! Bases de datos del servidor: validación y lo que se muestra.

use super::motor::{Base, Motor, validar_nombre};

/// Segundos que se espera a la detección de los motores.
pub const TIEMPO_DETECCION: u64 = 30;

pub const SIN_MOTORES: &str = "No hay ningún motor de base de datos disponible en el servidor.\n\nPara usar esta característica \
    instale uno (MySQL, MariaDB o PostgreSQL), por ejemplo desde el Administrador de programas.";

pub fn con_aviso(aviso: &str, texto: &str) -> String {
    if aviso.is_empty() { texto.to_owned() } else { format!("{aviso} {texto}") }
}

/// El texto con que se pide la contraseña de root del motor. `fallo` es
/// que ya se había dado una y no sirvió.
pub fn pedido_clave(motor: &Motor, fallo: bool) -> String {
    let nombre = &motor.nombre;
    if fallo {
        format!("La contraseña no es correcta.\n\nContraseña del usuario root de {nombre}:")
    } else {
        format!("{nombre} no permite entrar a root sin contraseña.\n\nContraseña del usuario root de {nombre}:")
    }
}

pub fn titulo_clave(motor: &Motor) -> String {
    format!("Contraseña de {}", motor.nombre)
}

pub fn nombres_bases(bases: &[Base]) -> Vec<String> {
    bases.iter().map(|b| b.nombre.clone()).collect()
}

pub fn resumen_bases(bases: &[Base], aviso: &str) -> String {
    let texto = match bases.len() {
        0 => "No hay bases de datos.".to_owned(),
        1 => "1 base de datos.".to_owned(),
        cantidad => format!("{cantidad} bases de datos."),
    };
    con_aviso(aviso, &texto)
}

/// El error que impide crear la base, o `None`.
pub fn validar_base_nueva(motor: &Motor, nombre: &str, existentes: &[String]) -> Option<String> {
    validar_nombre(nombre, "La base de datos", motor.max_nombre())
        .or_else(|| existentes.iter().any(|e| e == nombre).then(|| format!("Ya existe una base de datos llamada «{nombre}».")))
}

pub fn pregunta_eliminar(nombre: &str) -> String {
    format!(
        "¿Está seguro de que desea eliminar la base de datos «{nombre}»?\n\nSe borrarán todas sus tablas y datos. Esta acción \
         no se puede deshacer."
    )
}

// --- Exportar e importar ---------------------------------------------------
//
// El volcado viaja por el canal SSH, sin pasar por el disco del servidor: al
// exportar, lo que escribe la herramienta del motor llega aquí y se guarda en
// el archivo que eligió el usuario; al importar, el archivo elegido se manda
// tal cual a la entrada del cliente del motor. Comprimir y descomprimir se
// hace de este lado, así el servidor no necesita gzip.

pub const GZIP_MAGICO: [u8; 2] = [0x1f, 0x8b];

pub const ARCHIVO_VACIO: &str = "El archivo está vacío.";

/// El rechazo de un volcado que, en la línea `linea`, cambia de base.
pub fn cambia_de_base(linea: usize, sentencia: &str) -> String {
    format!(
        "El archivo no se puede importar a una base nueva: en la línea {linea} cambia de base de datos ({sentencia}).\n\nEso \
         pasa con los volcados de varias bases o de todo el servidor (mysqldump --databases o --all-databases, pg_dumpall). \
         Genere un volcado de una sola base, por ejemplo con Exportar base de datos."
    )
}

/// Lo que se cita de una línea de volcado: sin blancos alrededor y recortada.
pub fn sentencia_citada(linea: &[u8]) -> String {
    let recortada = linea.trim_ascii();
    String::from_utf8_lossy(&recortada[..recortada.len().min(60)]).into_owned()
}

pub fn texto_tamano(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut valor = bytes as f64 / 1024.0;
    for unidad in ["KB", "MB"] {
        if valor < 1024.0 {
            return format!("{valor:.1} {unidad}").replace('.', ",");
        }
        valor /= 1024.0;
    }
    format!("{valor:.1} GB").replace('.', ",")
}

/// La fecha (AAAA-MM-DD, en UTC) de un instante dado en segundos desde 1970.
pub fn fecha_iso(segundos: u64) -> String {
    // De días a fecha civil (algoritmo de Howard Hinnant).
    let dias = (segundos / 86_400) as i64 + 719_468;
    let era = dias.div_euclid(146_097);
    let dia_era = dias.rem_euclid(146_097);
    let anio_era = (dia_era - dia_era / 1_460 + dia_era / 36_524 - dia_era / 146_096) / 365;
    let dia_anio = dia_era - (365 * anio_era + anio_era / 4 - anio_era / 100);
    let mes_marzo = (5 * dia_anio + 2) / 153;
    let dia = dia_anio - (153 * mes_marzo + 2) / 5 + 1;
    let mes = if mes_marzo < 10 { mes_marzo + 3 } else { mes_marzo - 9 };
    let anio = anio_era + era * 400 + i64::from(mes <= 2);
    format!("{anio:04}-{mes:02}-{dia:02}")
}

/// El nombre que se propone para guardar el volcado. `fecha`: AAAA-MM-DD.
pub fn nombre_exportacion(bd: &str, comprimido: bool, fecha: &str) -> String {
    let limpio: String = bd.chars().map(|c| if "\\/:*?\"<>|".contains(c) || (c as u32) < 0x20 { '_' } else { c }).collect();
    let limpio = limpio.trim_matches(['.', ' ']);
    let limpio = if limpio.is_empty() { "base" } else { limpio };
    format!("{limpio}-{fecha}{}", if comprimido { ".sql.gz" } else { ".sql" })
}

fn sin_sufijo<'a>(texto: &'a str, sufijo: &str) -> &'a str {
    let corte = texto.len().saturating_sub(sufijo.len());
    if texto.is_char_boundary(corte) && texto[corte..].eq_ignore_ascii_case(sufijo) { &texto[..corte] } else { texto }
}

/// `texto` sin la fecha que pone Exportar al final (-AAAA-MM-DD).
fn sin_fecha(texto: &str) -> &str {
    let bytes = texto.as_bytes();
    if bytes.len() < 11 {
        return texto;
    }
    let cola = &bytes[bytes.len() - 11..];
    let forma = cola.iter().enumerate().all(|(i, b)| if matches!(i, 0 | 5 | 8) { *b == b'-' } else { b.is_ascii_digit() });
    if forma { &texto[..texto.len() - 11] } else { texto }
}

/// Un nombre válido para la base nueva, a partir del nombre del archivo.
/// mi-base-2026-10-01.sql.gz se propone como mi_base: sin extensiones, sin
/// la fecha que pone Exportar, y con lo que no vale cambiado por _.
pub fn nombre_propuesto(archivo: &str, motor: &Motor) -> String {
    let nombre = sin_fecha(sin_sufijo(sin_sufijo(archivo, ".gz"), ".sql"));
    let nombre: String = nombre.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    let nombre = nombre.trim_matches('_');
    if nombre.is_empty() {
        return String::new();
    }
    let nombre = if nombre.starts_with(|c: char| c.is_ascii_digit()) { format!("_{nombre}") } else { nombre.to_owned() };
    nombre.chars().take(motor.max_nombre()).collect()
}

pub fn mensaje_exportada(bd: &str, destino: &str, tamano: u64) -> String {
    format!("La base de datos «{bd}» se exportó ({}). Se guardó en {destino}.", texto_tamano(tamano))
}

pub fn mensaje_importada(bd: &str) -> String {
    format!("El archivo se importó en la nueva base de datos «{bd}».")
}

fn a_medio_cargar(bd: &str, para_que: &str) -> String {
    format!("La base de datos «{bd}» que se había creado{para_que} no se pudo eliminar y quedó a medio cargar: elimínela desde la lista.")
}

/// `eliminada`: si se pudo eliminar la base `bd`, creada para importar.
pub fn mensaje_fallo_importar(error: &str, bd: &str, eliminada: bool) -> String {
    let cola = if eliminada {
        "La base de datos que se había creado para la importación se eliminó, para no dejarla a medio cargar.".to_owned()
    } else {
        a_medio_cargar(bd, " para la importación")
    };
    format!("No se pudo importar el archivo.\n\n{error}\n\n{cola}")
}

/// `creada`: la base que ya se había creado y si se pudo eliminar.
pub fn importacion_cancelada(creada: Option<(&str, bool)>) -> String {
    let cola = match creada {
        None => String::new(),
        Some((_, true)) => " La base de datos que se había creado se eliminó.".to_owned(),
        Some((bd, false)) => format!(" {}", a_medio_cargar(bd, "")),
    };
    format!("La importación se canceló.{cola}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fecha_de_un_instante() {
        assert_eq!(fecha_iso(0), "1970-01-01");
        assert_eq!(fecha_iso(951_782_400), "2000-02-29");
        assert_eq!(fecha_iso(1_797_119_999), "2026-12-12");
        assert_eq!(fecha_iso(1_797_120_000), "2026-12-13");
        assert_eq!(fecha_iso(1_709_251_199), "2024-02-29");
        assert_eq!(fecha_iso(1_709_251_200), "2024-03-01");
    }
    use crate::bd::motor::tests::{mariadb, pg};

    fn base(nombre: &str) -> Base {
        Base { nombre: nombre.into(), codificacion: String::new(), intercalacion: String::new() }
    }

    #[test]
    fn resumenes() {
        assert_eq!(resumen_bases(&[], ""), "No hay bases de datos.");
        assert_eq!(resumen_bases(&[base("a")], ""), "1 base de datos.");
        assert_eq!(resumen_bases(&[base("a"), base("b")], "Servicio iniciado."), "Servicio iniciado. 2 bases de datos.");
        assert_eq!(nombres_bases(&[base("a"), base("b")]), ["a", "b"]);
    }

    #[test]
    fn pedido_de_la_clave() {
        let m = mariadb();
        assert_eq!(
            pedido_clave(&m, false),
            "MariaDB no permite entrar a root sin contraseña.\n\nContraseña del usuario root de MariaDB:"
        );
        assert_eq!(pedido_clave(&m, true), "La contraseña no es correcta.\n\nContraseña del usuario root de MariaDB:");
        assert_eq!(titulo_clave(&m), "Contraseña de MariaDB");
    }

    #[test]
    fn base_nueva() {
        let m = pg();
        let existentes = ["tienda".to_string()];
        assert_eq!(validar_base_nueva(&m, "", &existentes).unwrap(), "La base de datos necesita un nombre.");
        assert_eq!(validar_base_nueva(&m, &"a".repeat(64), &existentes).unwrap(), "El nombre no puede tener más de 63 caracteres.");
        assert_eq!(validar_base_nueva(&m, "tienda", &existentes).unwrap(), "Ya existe una base de datos llamada «tienda».");
        assert_eq!(validar_base_nueva(&m, "otra", &existentes), None);
        assert_eq!(
            pregunta_eliminar("tienda"),
            "¿Está seguro de que desea eliminar la base de datos «tienda»?\n\nSe borrarán todas sus tablas y datos. Esta acción no se puede deshacer."
        );
    }

    #[test]
    fn tamanos() {
        assert_eq!(texto_tamano(0), "0 bytes");
        assert_eq!(texto_tamano(1023), "1023 bytes");
        assert_eq!(texto_tamano(1536), "1,5 KB");
        assert_eq!(texto_tamano(5 * 1024 * 1024), "5,0 MB");
        assert_eq!(texto_tamano(3 * 1024 * 1024 * 1024), "3,0 GB");
        assert_eq!(texto_tamano(5000 * 1024 * 1024 * 1024), "5000,0 GB");
    }

    #[test]
    fn nombres_de_archivo() {
        assert_eq!(nombre_exportacion("tienda", true, "2026-12-13"), "tienda-2026-12-13.sql.gz");
        assert_eq!(nombre_exportacion("a/b:c", false, "2026-12-13"), "a_b_c-2026-12-13.sql");
        assert_eq!(nombre_exportacion(" .. ", false, "2026-12-13"), "base-2026-12-13.sql");
        let m = pg();
        assert_eq!(nombre_propuesto("mi-base-2026-10-01.sql.gz", &m), "mi_base");
        assert_eq!(nombre_propuesto("Copia.SQL", &m), "Copia");
        assert_eq!(nombre_propuesto("2024 ventas.sql.GZ", &m), "_2024_ventas");
        assert_eq!(nombre_propuesto("---.sql", &m), "");
        assert_eq!(nombre_propuesto("año.gz", &m), "a_o");
        assert_eq!(nombre_propuesto(&format!("{}.sql", "a".repeat(80)), &m).len(), 63);
    }

    #[test]
    fn mensajes() {
        assert_eq!(
            mensaje_exportada("tienda", "/home/ana/tienda.sql.gz", 1536),
            "La base de datos «tienda» se exportó (1,5 KB). Se guardó en /home/ana/tienda.sql.gz."
        );
        assert_eq!(mensaje_importada("t"), "El archivo se importó en la nueva base de datos «t».");
        assert_eq!(
            mensaje_fallo_importar("ERROR x", "t", false),
            "No se pudo importar el archivo.\n\nERROR x\n\nLa base de datos «t» que se había creado para la importación no se pudo eliminar y quedó a medio cargar: elimínela desde la lista."
        );
        assert_eq!(
            mensaje_fallo_importar("ERROR x", "t", true),
            "No se pudo importar el archivo.\n\nERROR x\n\nLa base de datos que se había creado para la importación se eliminó, para no dejarla a medio cargar."
        );
        assert_eq!(importacion_cancelada(None), "La importación se canceló.");
        assert_eq!(
            importacion_cancelada(Some(("t", true))),
            "La importación se canceló. La base de datos que se había creado se eliminó."
        );
        assert_eq!(
            importacion_cancelada(Some(("t", false))),
            "La importación se canceló. La base de datos «t» que se había creado no se pudo eliminar y quedó a medio cargar: elimínela desde la lista."
        );
        assert!(cambia_de_base(7, "USE otra;").starts_with(
            "El archivo no se puede importar a una base nueva: en la línea 7 cambia de base de datos (USE otra;).\n\nEso pasa"
        ));
        assert_eq!(sentencia_citada(b"  USE otra;\r\n"), "USE otra;");
        assert_eq!(sentencia_citada(&[b'a'; 100]).len(), 60);
    }
}
