//! MySQL y MariaDB.

use std::collections::BTreeSet;

use super::json::Dato;
use super::motor::{CORRE, Columna, ErrorBd, Motor, Pred, Privilegios, SIN_SERVICIO, SIN_SYSTEMD, Tabla, Usuario, dato, dos_palabras, numero_con_puntos, palabra, saltar_blancos};
use crate::shell::citar;

const BASES_SISTEMA: [&str; 4] = ["mysql", "information_schema", "performance_schema", "sys"];
const CUENTAS_INTERNAS: [&str; 4] = ["mysql.sys", "mysql.session", "mysql.infoschema", "mariadb.sys"];

pub(super) const TIPOS: &[&str] = &[
    "INT", "INT UNSIGNED", "BIGINT", "SMALLINT", "TINYINT", "DECIMAL(10,2)", "FLOAT", "DOUBLE", "BOOLEAN", "VARCHAR(255)",
    "CHAR(10)", "TEXT", "MEDIUMTEXT", "LONGTEXT", "DATE", "DATETIME", "TIMESTAMP", "TIME", "YEAR", "JSON", "BLOB",
    "VARBINARY(255)",
];

/// Tipos que no son texto. Se leen y se escriben en hexadecimal (0x...),
/// porque su contenido no tiene por qué ser texto válido.
pub(super) const BINARIOS: &[&str] = &[
    "binary", "varbinary", "tinyblob", "blob", "mediumblob", "longblob", "bit", "geometry", "point", "linestring", "polygon",
    "multipoint", "multilinestring", "multipolygon", "geometrycollection", "geomcollection",
];

pub(super) const PRIVILEGIOS: &[(&str, &str)] = &[
    ("SELECT", "leer datos"),
    ("INSERT", "agregar filas"),
    ("UPDATE", "modificar filas"),
    ("DELETE", "eliminar filas"),
    ("CREATE", "crear tablas"),
    ("DROP", "eliminar tablas"),
    ("ALTER", "modificar la estructura de las tablas"),
    ("INDEX", "crear y eliminar índices"),
    ("REFERENCES", "crear claves foráneas"),
    ("CREATE TEMPORARY TABLES", "crear tablas temporales"),
    ("LOCK TABLES", "bloquear tablas"),
    ("CREATE VIEW", "crear vistas"),
    ("SHOW VIEW", "ver la definición de las vistas"),
    ("CREATE ROUTINE", "crear procedimientos y funciones"),
    ("ALTER ROUTINE", "modificar procedimientos y funciones"),
    ("EXECUTE", "ejecutar procedimientos y funciones"),
    ("EVENT", "programar eventos"),
    ("TRIGGER", "crear disparadores"),
];

pub(super) const NOTA_PRIVILEGIOS: &str = "Los privilegios se otorgan sobre todas las tablas de la base de datos.";

pub(super) fn cmd_iniciar() -> String {
    format!(
        "{CORRE}\ncorre mariadbd mysqld && exit 0\n{SIN_SYSTEMD}{}",
        r#"
for s in mariadb mysql mysqld; do
  systemctl start "$s" 2>/dev/null && break
done
for i in 1 2 3 4 5 6 7 8 9 10; do
  corre mariadbd mysqld && exit 0
  sleep 1
done
echo "No se pudo iniciar el servicio. Revise systemctl status mariadb (o mysql)." >&2
exit 1
"#
    )
}

/// El número de versión: el que sigue a «Ver», o el primero que haya.
pub(super) fn version(linea: &str) -> Option<&str> {
    let mut resto = linea;
    let mut base = 0;
    while let Some(posicion) = resto.find("Ver") {
        let tras = &linea[base + posicion + 3..];
        let sin_blancos = tras.trim_start();
        if sin_blancos.len() < tras.len()
            && let Some(numero) = numero_con_puntos(sin_blancos)
            && sin_blancos.starts_with(numero)
        {
            return Some(numero);
        }
        base += posicion + 3;
        resto = &linea[base..];
    }
    numero_con_puntos(linea)
}

const CON_CLAVE: &str = "IFS= read -r MYSQL_PWD; export MYSQL_PWD; exec ";

/// Los literales se escriben con la barra invertida doblada, así que la
/// sesión no puede estar en el modo que la toma al pie de la letra: ahí
/// se guardarían dos barras donde había una.
pub(super) const SIN_BARRA_LITERAL: &str = "SET SESSION sql_mode = TRIM(BOTH ',' FROM REPLACE(CONCAT(',', @@SESSION.sql_mode, ','), \
    ',NO_BACKSLASH_ESCAPES,', ','))";

pub(super) fn preparar(m: &Motor, sql: &str, bd: Option<&str>, con_clave: bool) -> super::Comando {
    let cmd = format!(
        "{} --batch --raw --skip-column-names --default-character-set=utf8mb4 --init-command={}",
        citar(&m.cliente),
        citar(SIN_BARRA_LITERAL)
    );
    let entrada = match bd {
        Some(bd) if !bd.is_empty() => format!("USE {};\n{sql}", m.ident(bd)),
        _ => sql.to_owned(),
    };
    // La contraseña llega como primera línea de la entrada y pasa al
    // cliente por el entorno, no por la línea de comandos.
    let texto = if con_clave { format!("{CON_CLAVE}{cmd} --user=root") } else { cmd };
    super::Comando { texto, entrada }
}

/// `prefijo`, un número, y el mensaje que sigue a `: `. Entre el número y
/// los dos puntos puede haber lo que sea, salvo otros dos puntos.
fn codigo_y_mensaje<'a>(texto: &'a str, prefijo: &str, con_relleno: bool) -> Option<(&'a str, &'a str)> {
    let mut desde = 0;
    while let Some(posicion) = texto[desde..].find(prefijo) {
        let inicio = desde + posicion + prefijo.len();
        let resto = &texto[inicio..];
        let digitos = resto.bytes().take_while(u8::is_ascii_digit).count();
        if digitos > 0 {
            let tras = &resto[digitos..];
            let relleno = if con_relleno { tras.find(':').unwrap_or(tras.len()) } else { 0 };
            if let Some(mensaje) = tras[relleno..].strip_prefix(": ") {
                return Some((&resto[..digitos], mensaje));
            }
        }
        desde = inicio;
    }
    None
}

pub(super) fn error(codigo: i32, texto: &str) -> ErrorBd {
    // El cliente dice «ERROR 1045 (28000): ...»; mysqldump, «Got error:
    // 1045: ...».
    let hallado = codigo_y_mensaje(texto, "ERROR ", true).or_else(|| codigo_y_mensaje(texto, "Got error: ", false));
    let Some((numero, mensaje)) = hallado else {
        return ErrorBd::Otro(if texto.is_empty() { format!("El cliente terminó con el código {codigo}.") } else { texto.to_owned() });
    };
    let mensaje = mensaje.trim();
    match numero {
        "1045" | "1698" => ErrorBd::Acceso,
        "2002" | "2003" => ErrorBd::Otro(format!("{SIN_SERVICIO}{mensaje}")),
        _ => ErrorBd::Otro(mensaje.to_owned()),
    }
}

/// Como en `preparar`: la contraseña, si la hay, va por la entrada.
fn con_clave(programa: &str, argumentos: &str, clave: bool) -> String {
    if clave { format!("{CON_CLAVE}{programa} --user=root {argumentos}") } else { format!("exec {programa} {argumentos}") }
}

pub(super) fn cmd_exportar(m: &Motor, bd: &str, solo_estructura: bool, clave: bool) -> String {
    // La herramienta de volcado está junto al cliente. MariaDB la llama
    // mariadb-dump y deja mysqldump como nombre viejo, con un aviso. Sin
    // --databases el volcado no lleva CREATE DATABASE ni USE, así que se
    // puede cargar en una base con otro nombre.
    let buscar = format!(
        "d=$(dirname {})\nD=\"\"\nfor n in mariadb-dump mysqldump; do\n  if [ -x \"$d/$n\" ]; then D=\"$d/$n\"; break; fi\n  \
         D=$(command -v \"$n\") && break\ndone\nif [ -z \"$D\" ]; then\n  \
         echo \"No se encontró mysqldump en el servidor.\" >&2; exit 127\nfi\n",
        citar(&m.cliente)
    );
    let argumentos = format!(
        "--single-transaction --routines --triggers --events --default-character-set=utf8mb4{} {}",
        if solo_estructura { " --no-data" } else { "" },
        citar(bd)
    );
    format!("sh -c {}", citar(&format!("{buscar}{}", con_clave("\"$D\"", &argumentos, clave))))
}

pub(super) fn cmd_importar(m: &Motor, bd: &str, clave: bool) -> String {
    // Sin --batch ni --force: el cliente se detiene en el primer error,
    // igual que al cargar un volcado a mano.
    con_clave(&citar(&m.cliente), &format!("--default-character-set=utf8mb4 --database={}", citar(bd)), clave)
}

/// En MySQL, SCHEMA es sinónimo de DATABASE. mysqldump con --databases o
/// --all-databases escribe CREATE DATABASE y USE; \u, connect y \r son
/// los comandos del cliente que hacen lo mismo.
pub(super) fn cambia_de_base(linea: &[u8]) -> bool {
    let i = saltar_blancos(linea, 0);
    palabra(linea, i, "USE").is_some()
        || dos_palabras(linea, i, "CREATE", &["DATABASE", "SCHEMA"])
        || dos_palabras(linea, i, "DROP", &["DATABASE", "SCHEMA"])
        || palabra(linea, i, "\\u").is_some()
        || palabra(linea, i, "connect").is_some()
        || palabra(linea, i, "\\r").is_some()
}

pub(super) fn es_hexadecimal(valor: &str) -> bool {
    valor.strip_prefix("0x").is_some_and(|resto| resto.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn lista(m: &Motor, textos: &[&str]) -> String {
    textos.iter().map(|t| m.literal(t)).collect::<Vec<_>>().join(", ")
}

pub(super) fn sql_listar_bases(m: &Motor) -> String {
    format!(
        "SELECT JSON_ARRAY(SCHEMA_NAME, DEFAULT_CHARACTER_SET_NAME, DEFAULT_COLLATION_NAME) FROM information_schema.SCHEMATA \
         WHERE SCHEMA_NAME NOT IN ({}) ORDER BY SCHEMA_NAME;",
        lista(m, &BASES_SISTEMA)
    )
}

pub(super) const SQL_CODIFICACIONES: &str =
    "SELECT JSON_ARRAY(CHARACTER_SET_NAME, DESCRIPTION) FROM information_schema.CHARACTER_SETS ORDER BY CHARACTER_SET_NAME;";

pub(super) fn sql_listar_tablas(m: &Motor, bd: &str) -> String {
    format!(
        "SELECT JSON_ARRAY(TABLE_SCHEMA, TABLE_NAME, IFNULL(TABLE_ROWS, 0)) FROM information_schema.TABLES \
         WHERE TABLE_SCHEMA = {} AND TABLE_TYPE = 'BASE TABLE' ORDER BY TABLE_NAME;",
        m.literal(bd)
    )
}

pub(super) fn sql_columnas(m: &Motor, tabla: &Tabla) -> String {
    format!(
        "SELECT JSON_ARRAY(COLUMN_NAME, COLUMN_TYPE, DATA_TYPE, IS_NULLABLE = 'YES', COLUMN_KEY = 'PRI', COLUMN_DEFAULT, EXTRA) \
         FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = {} AND TABLE_NAME = {} ORDER BY ORDINAL_POSITION;",
        m.literal(&tabla.esquema),
        m.literal(&tabla.nombre)
    )
}

/// Lo que sigue a «on update » en EXTRA.
fn en_actualizar(extra: &str) -> Option<String> {
    let posicion = extra.to_ascii_lowercase().find("on update ")?;
    let resto = &extra[posicion + "on update ".len()..];
    let valor: String = resto.chars().take_while(|c| !c.is_whitespace()).collect();
    (!valor.is_empty()).then_some(valor)
}

/// Si `texto` tiene alguna de las palabras, enteras.
fn tiene_palabra(texto: &str, palabras: &[&str]) -> bool {
    let bytes = texto.as_bytes();
    let de_palabra = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    (0..bytes.len()).any(|i| (i == 0 || !de_palabra(bytes[i - 1])) && palabras.iter().any(|p| palabra(bytes, i, p).is_some()))
}

pub(super) fn leer_columna(m: &Motor, fila: &[Dato]) -> Columna {
    let extra = dato(fila, 6).texto_o_vacio();
    let (pred_modo, pred_valor) = leer_predeterminado(m, dato(fila, 5).texto(), &extra);
    Columna {
        nombre: dato(fila, 0).texto_o_vacio(),
        tipo: dato(fila, 1).texto_o_vacio(),
        tipo_base: dato(fila, 2).texto_o_vacio().to_lowercase(),
        nulo: dato(fila, 3).cierto(),
        clave: dato(fila, 4).cierto(),
        auto: extra.to_lowercase().contains("auto_increment"),
        pred_modo,
        pred_valor,
        // El ALTER TABLE ... CHANGE de MySQL reemplaza la definición
        // entera: lo que no se repita se pierde. Esto es lo que hay que
        // conservar.
        en_actualizar: en_actualizar(&extra),
        solo_lectura: tiene_palabra(&extra, &["VIRTUAL", "STORED", "PERSISTENT"]),
        extra: Some(extra),
    }
}

/// (modo, valor) a partir de COLUMN_DEFAULT. MySQL y MariaDB lo informan
/// distinto: MariaDB cita los textos y escribe NULL; MySQL da el valor
/// pelado y marca las expresiones con DEFAULT_GENERATED en EXTRA.
fn leer_predeterminado(m: &Motor, pred: Option<String>, extra: &str) -> (Pred, String) {
    let Some(pred) = pred else {
        return (Pred::Ninguno, String::new());
    };
    if m.es_mariadb {
        if pred == "NULL" {
            return (Pred::Nulo, String::new());
        }
        if pred.len() >= 2 && pred.starts_with('\'') && pred.ends_with('\'') {
            return (Pred::Valor, pred[1..pred.len() - 1].replace("''", "'"));
        }
        return (Pred::Expresion, pred);
    }
    if extra.to_uppercase().contains("DEFAULT_GENERATED") {
        if pred.to_uppercase().starts_with("CURRENT_TIMESTAMP") {
            return (Pred::Expresion, pred);
        }
        return (Pred::Expresion, format!("({pred})"));
    }
    (Pred::Valor, pred)
}

pub(super) fn definicion_columna(m: &Motor, columna: &Columna) -> String {
    let mut partes = vec![m.ident(&columna.nombre), columna.tipo.clone(), if columna.nulo { "NULL" } else { "NOT NULL" }.to_owned()];
    if let Some(pred) = m.sql_predeterminado(columna) {
        partes.push(format!("DEFAULT {pred}"));
    }
    if let Some(expresion) = columna.en_actualizar.as_deref().filter(|e| !e.is_empty()) {
        partes.push(format!("ON UPDATE {expresion}"));
    }
    if columna.auto {
        partes.push("AUTO_INCREMENT".to_owned());
    }
    partes.join(" ")
}

/// Cada valor se lee como texto, igual que se va a escribir después.
pub(super) fn expr_lectura(m: &Motor, columna: &Columna) -> String {
    let ident = m.ident(&columna.nombre);
    if m.es_binaria(columna) { format!("CONCAT('0x', HEX({ident}))") } else { format!("CAST({ident} AS CHAR)") }
}

pub(super) fn validar_usuario(nombre: &str) -> Option<String> {
    if nombre.is_empty() {
        return Some("El usuario necesita un nombre.".to_owned());
    }
    if nombre.chars().count() > 32 {
        return Some("El nombre no puede tener más de 32 caracteres.".to_owned());
    }
    if !nombre.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) {
        return Some("Nombre no válido. Use solo letras sin tilde, dígitos, puntos, guiones y guiones bajos.".to_owned());
    }
    None
}

pub(super) fn validar_host(host: &str) -> Option<String> {
    if host.is_empty() {
        return Some("Indique desde qué equipo se conecta el usuario.".to_owned());
    }
    if !host.chars().all(|c| c.is_ascii_alphanumeric() || "_.%:-".contains(c)) {
        return Some("Equipo no válido. Escriba un nombre, una dirección IP, localhost o % para cualquier equipo.".to_owned());
    }
    None
}

fn cuenta(m: &Motor, usuario: &Usuario) -> String {
    format!("{}@{}", m.literal(&usuario.nombre), m.literal(usuario.host.as_deref().unwrap_or_default()))
}

pub(super) fn sql_listar_usuarios(m: &Motor) -> String {
    format!(
        "SELECT JSON_ARRAY(User, Host) FROM mysql.user WHERE User NOT IN ({}) AND User <> '' AND Host <> '' ORDER BY User, Host;",
        lista(m, &CUENTAS_INTERNAS)
    )
}

/// En GRANT, _ y % del nombre de la base son comodines: `mi_base`.* también
/// valdría para "miXbase". Escapados, se refieren solo a ella.
fn escapar_comodines(bd: &str) -> String {
    bd.replace('_', "\\_").replace('%', "\\%")
}

pub(super) fn sql_leer_privilegios(m: &Motor, bd: &str, usuario: &Usuario) -> String {
    let grantee = format!("'{}'@'{}'", usuario.nombre, usuario.host.as_deref().unwrap_or_default());
    format!(
        "SELECT JSON_ARRAY(PRIVILEGE_TYPE, TABLE_SCHEMA) FROM information_schema.SCHEMA_PRIVILEGES WHERE GRANTEE = {} \
         AND TABLE_SCHEMA IN ({}, {});",
        m.literal(&grantee),
        m.literal(bd),
        m.literal(&escapar_comodines(bd))
    )
}

pub(super) fn sql_aplicar_privilegios(
    m: &Motor,
    bd: &str,
    usuario: &Usuario,
    actuales: &Privilegios,
    agregar: &BTreeSet<String>,
    quitar: &BTreeSet<String>,
) -> Option<String> {
    let orden = PRIVILEGIOS.iter().map(|(p, _)| *p);
    let cuenta = cuenta(m, usuario);
    let mut sentencias = Vec::new();

    let nuevos: Vec<&str> = orden.clone().filter(|p| agregar.contains(*p)).collect();
    if !nuevos.is_empty() {
        sentencias.push(format!("GRANT {} ON {}.* TO {cuenta};", nuevos.join(", "), m.ident(&escapar_comodines(bd))));
    }

    // Se revoca bajo el mismo nombre con que se otorgó: si lo otorgó otra
    // herramienta sin escapar los comodines, hay que quitarlo así.
    let mut por_esquema: Vec<(&str, Vec<&str>)> = Vec::new();
    for privilegio in orden.filter(|p| quitar.contains(*p)) {
        let esquemas = actuales.iter().find(|(p, _)| p == privilegio).map(|(_, e)| e.as_slice()).unwrap_or_default();
        for esquema in esquemas {
            match por_esquema.iter_mut().find(|(e, _)| e == esquema) {
                Some((_, privilegios)) => privilegios.push(privilegio),
                None => por_esquema.push((esquema, vec![privilegio])),
            }
        }
    }
    for (esquema, privilegios) in por_esquema {
        sentencias.push(format!("REVOKE {} ON {}.* FROM {cuenta};", privilegios.join(", "), m.ident(esquema)));
    }
    (!sentencias.is_empty()).then(|| sentencias.join("\n"))
}

#[cfg(test)]
mod tests;
