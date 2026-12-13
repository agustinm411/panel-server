//! PostgreSQL.

use std::collections::BTreeSet;

use super::json::Dato;
use super::motor::{CORRE, Cambios, Columna, ErrorBd, Motor, Pred, Privilegios, SIN_SERVICIO, SIN_SYSTEMD, Tabla, Usuario, dato, dos_palabras, palabra, saltar_blancos};
use crate::shell::citar;

pub(super) const TIPOS: &[&str] = &[
    "integer", "bigint", "smallint", "numeric(10,2)", "real", "double precision", "boolean", "varchar(255)", "char(10)", "text",
    "date", "timestamp", "timestamptz", "time", "json", "jsonb", "uuid", "bytea",
];

pub(super) const CODIFICACIONES: [(&str, &str); 6] = [
    ("UTF8", "UTF8 - Unicode"),
    ("LATIN1", "LATIN1 - Europa occidental (ISO 8859-1)"),
    ("LATIN9", "LATIN9 - Europa occidental con euro (ISO 8859-15)"),
    ("WIN1252", "WIN1252 - Windows, Europa occidental"),
    ("LATIN2", "LATIN2 - Europa central (ISO 8859-2)"),
    ("SQL_ASCII", "SQL_ASCII - sin codificación declarada"),
];

/// Los que son de la base y no de sus tablas.
const PRIVILEGIOS_BASE: [&str; 3] = ["CONNECT", "CREATE", "TEMPORARY"];

pub(super) const PRIVILEGIOS: &[(&str, &str)] = &[
    ("CONNECT", "conectarse a la base de datos"),
    ("CREATE", "crear esquemas"),
    ("TEMPORARY", "crear tablas temporales"),
    ("SELECT", "leer datos de las tablas"),
    ("INSERT", "agregar filas"),
    ("UPDATE", "modificar filas"),
    ("DELETE", "eliminar filas"),
    ("TRUNCATE", "vaciar tablas"),
    ("REFERENCES", "crear claves foráneas"),
    ("TRIGGER", "crear disparadores"),
];

pub(super) const NOTA_PRIVILEGIOS: &str = "Los privilegios de tablas se aplican a todas las tablas de la base, también a las que \
    se creen después, y aparecen marcados solo si el usuario los tiene sobre todas. Cualquier usuario puede conectarse mientras \
    CONNECT siga concedido a PUBLIC, aunque aquí figure desmarcado.";

/// Esquemas que son del usuario y no del sistema, sobre el alias n de
/// pg_namespace.
const ESQUEMAS_USUARIO: &str = r"n.nspname NOT IN ('pg_catalog', 'information_schema') AND n.nspname NOT LIKE 'pg\_%'";

pub(super) fn cmd_iniciar() -> String {
    format!(
        "{CORRE}\ncorre postgres postmaster && exit 0\n{SIN_SYSTEMD}{}",
        r#"
systemctl start postgresql 2>/dev/null
for s in $(systemctl list-unit-files 'postgresql*.service' --no-legend 2>/dev/null | awk '{print $1}' | grep -v '@'); do
  systemctl start "$s" 2>/dev/null
done
for i in 1 2 3 4 5 6 7 8 9 10; do
  corre postgres postmaster && exit 0
  sleep 1
done
echo "No se pudo iniciar el servicio. Revise systemctl status postgresql." >&2
exit 1
"#
    )
}

/// El comando que ejecuta `programa` como el usuario postgres.
///
/// `programa` es una línea de shell que puede usar $U, el superusuario del
/// motor. `previo` corre antes, todavía como root; lo que defina hay que
/// exportarlo, porque la rama de su lo vuelve a leer del entorno.
///
/// Se entra como el superusuario postgres, que es como PostgreSQL deja
/// administrar el servidor sin contraseña. `cd /` evita el aviso de que
/// postgres no puede entrar en el directorio de root. Para cambiar de
/// usuario se usa sudo, como en cualquier servidor. Un contenedor no suele
/// tenerlo, pero sí alguna de las otras: runuser (Debian), gosu (imagen
/// oficial de postgres) o su-exec (Alpine); su queda como último recurso.
/// La imagen oficial permite cambiar el superusuario con POSTGRES_USER.
fn como_postgres(programa: &str, previo: &str) -> String {
    format!(
        "cd / || exit 1\nU=\"${{POSTGRES_USER:-postgres}}\"; export U\n{previo}\
         if command -v sudo >/dev/null 2>&1; then exec sudo -u postgres -- {programa}\n\
         elif command -v runuser >/dev/null 2>&1; then exec runuser -u postgres -- {programa}\n\
         elif command -v gosu >/dev/null 2>&1; then exec gosu postgres {programa}\n\
         elif command -v su-exec >/dev/null 2>&1; then exec su-exec postgres {programa}\n\
         else exec su -s /bin/sh postgres -c {}\nfi",
        citar(&format!("exec {programa}"))
    )
}

fn psql(m: &Motor, bd: Option<&str>, opciones: &str) -> String {
    let bd = bd.filter(|bd| !bd.is_empty()).unwrap_or("postgres");
    format!("{} -X -q {opciones} -v ON_ERROR_STOP=1 -d {} -U \"$U\"", citar(&m.cliente), citar(bd))
}

pub(super) fn preparar(m: &Motor, sql: &str, bd: Option<&str>) -> super::Comando {
    super::Comando {
        texto: como_postgres(&psql(m, bd, "-A -t"), ""),
        entrada: format!("SET client_encoding = 'UTF8';\nSET standard_conforming_strings = on;\n{sql}"),
    }
}

/// `texto` sin los «psql:<stdin>:N: » que psql pone delante de cada error.
fn sin_origen(texto: &str) -> String {
    const MARCA: &str = "psql:<stdin>:";
    let mut limpio = String::new();
    let mut resto = texto;
    while let Some(posicion) = resto.find(MARCA) {
        let tras = &resto[posicion + MARCA.len()..];
        let digitos = tras.bytes().take_while(u8::is_ascii_digit).count();
        match tras[digitos..].strip_prefix(": ") {
            Some(sigue) if digitos > 0 => {
                limpio.push_str(&resto[..posicion]);
                resto = sigue;
            }
            _ => {
                limpio.push_str(&resto[..posicion + MARCA.len()]);
                resto = tras;
            }
        }
    }
    limpio + resto
}

pub(super) fn error(codigo: i32, texto: &str) -> ErrorBd {
    let texto = sin_origen(texto);
    if texto.is_empty() {
        return ErrorBd::Otro(format!("El cliente terminó con el código {codigo}."));
    }
    if ["could not connect", "connection to server", "No such file or directory"].iter().any(|pista| texto.contains(pista)) {
        return ErrorBd::Otro(format!("{SIN_SERVICIO}{texto}"));
    }
    ErrorBd::Otro(texto)
}

pub(super) fn cmd_exportar(m: &Motor, bd: &str, solo_estructura: bool) -> String {
    // pg_dump está junto a psql. Sin dueños ni privilegios: los roles de
    // este servidor no tienen por qué existir donde se cargue el volcado.
    let previo = format!(
        "d=$(dirname {})\nif [ -x \"$d/pg_dump\" ]; then P=\"$d/pg_dump\"; else P=$(command -v pg_dump); fi\n\
         if [ -z \"$P\" ]; then\n  echo \"No se encontró pg_dump en el servidor.\" >&2; exit 127\nfi\nexport P\n",
        citar(&m.cliente)
    );
    let dump = format!(
        "\"$P\" --no-owner --no-privileges --encoding=UTF8{} -d {} -U \"$U\"",
        if solo_estructura { " --schema-only" } else { "" },
        citar(bd)
    );
    como_postgres(&dump, &previo)
}

pub(super) fn cmd_importar(m: &Motor, bd: &str) -> String {
    // Lo que devuelvan las consultas del volcado (pg_dump escribe algunos
    // SELECT) va a /dev/null: esa salida no se lee mientras se manda el
    // archivo, y si se acumulara, el canal se trabaría.
    como_postgres(&psql(m, Some(bd), "-o /dev/null"), "")
}

/// Un esquema es parte de la base, así que CREATE SCHEMA es normal; lo que
/// cambia de base es \connect (o \c), que escribe pg_dumpall.
pub(super) fn cambia_de_base(linea: &[u8]) -> bool {
    let i = saltar_blancos(linea, 0);
    dos_palabras(linea, i, "CREATE", &["DATABASE"])
        || dos_palabras(linea, i, "DROP", &["DATABASE"])
        || palabra(linea, i, "\\connect").is_some()
        || palabra(linea, i, "\\c").is_some()
}

/// `COPY tabla (...) FROM stdin;`: lo que sigue, hasta `\.`, son datos.
pub(super) fn empieza_copy(linea: &[u8]) -> bool {
    let i = saltar_blancos(linea, 0);
    palabra(linea, i, "COPY").is_some() && linea.to_ascii_lowercase().ends_with(b"from stdin;")
}

pub(super) const SQL_LISTAR_BASES: &str = "SELECT json_build_array(datname, pg_encoding_to_char(encoding), datcollate) FROM pg_database \
    WHERE NOT datistemplate AND datname <> 'postgres' ORDER BY datname;";

pub(super) fn sql_crear_base(m: &Motor, nombre: &str, codificacion: &str) -> String {
    // template1 lleva la codificación del clúster; template0 acepta otra. Y
    // una codificación que no sea UTF8 no casa con una configuración
    // regional UTF-8, así que para esas se usa la regional C, que sirve con
    // cualquiera.
    let regional = if codificacion == "UTF8" { "" } else { " LC_COLLATE 'C' LC_CTYPE 'C'" };
    format!("CREATE DATABASE {} WITH ENCODING {} TEMPLATE template0{regional};", m.ident(nombre), m.literal(codificacion))
}

pub(super) fn sql_listar_tablas() -> String {
    format!(
        "SELECT json_build_array(n.nspname, c.relname, GREATEST(c.reltuples, 0)::bigint) FROM pg_class c \
         JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.relkind IN ('r', 'p') AND {ESQUEMAS_USUARIO} \
         ORDER BY n.nspname <> 'public', n.nspname, c.relname;"
    )
}

pub(super) fn sql_columnas(m: &Motor, tabla: &Tabla) -> String {
    format!(
        "SELECT json_build_array(a.attname, format_type(a.atttypid, a.atttypmod), t.typname, NOT a.attnotnull, \
         COALESCE(a.attnum = ANY (i.indkey), false), pg_get_expr(d.adbin, d.adrelid), a.attidentity::text) \
         FROM pg_attribute a JOIN pg_type t ON t.oid = a.atttypid \
         LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
         LEFT JOIN pg_index i ON i.indrelid = a.attrelid AND i.indisprimary \
         WHERE a.attrelid = {}::regclass AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum;",
        m.literal(&m.tabla_sql(tabla))
    )
}

pub(super) fn leer_columna(fila: &[Dato]) -> Columna {
    let pred = dato(fila, 5).texto();
    let identidad = dato(fila, 6).texto_o_vacio();
    let auto = identidad == "a" || identidad == "d";
    let extra = if auto {
        "identidad"
    } else if pred.as_deref().is_some_and(|p| p.starts_with("nextval(")) {
        "serial"
    } else {
        ""
    };
    // pg_get_expr devuelve el valor ya escrito en SQL ('abc'::text, 0,
    // now()...): se trata como expresión y vuelve al servidor idéntico.
    Columna {
        nombre: dato(fila, 0).texto_o_vacio(),
        tipo: dato(fila, 1).texto_o_vacio(),
        tipo_base: dato(fila, 2).texto_o_vacio(),
        nulo: dato(fila, 3).cierto(),
        clave: dato(fila, 4).cierto(),
        auto,
        pred_modo: if pred.is_some() { Pred::Expresion } else { Pred::Ninguno },
        pred_valor: pred.unwrap_or_default(),
        en_actualizar: None,
        solo_lectura: false,
        extra: Some(extra.to_owned()),
    }
}

pub(super) fn definicion_columna(m: &Motor, columna: &Columna) -> String {
    let mut partes = vec![m.ident(&columna.nombre), columna.tipo.clone()];
    if columna.auto {
        partes.push("GENERATED BY DEFAULT AS IDENTITY".to_owned());
    }
    if !columna.nulo {
        partes.push("NOT NULL".to_owned());
    }
    if let Some(pred) = m.sql_predeterminado(columna).filter(|_| !columna.auto) {
        partes.push(format!("DEFAULT {pred}"));
    }
    partes.join(" ")
}

pub(super) fn sql_modificar_columna(m: &Motor, tabla: &Tabla, original: &Columna, nueva: &Columna, cambios: Cambios) -> String {
    let alter = format!("ALTER TABLE {} ALTER COLUMN {} ", m.tabla_sql(tabla), m.ident(&original.nombre));
    let mut sentencias = Vec::new();

    // El orden importa: una identidad no convive con un valor predeterminado
    // ni con NULL, y el cambio de nombre va al final porque todo lo anterior
    // usa el nombre viejo.
    if original.auto && !nueva.auto {
        sentencias.push(format!("{alter}DROP IDENTITY IF EXISTS;"));
    }
    if cambios.tipo {
        sentencias.push(format!("{alter}TYPE {} USING {}::{};", nueva.tipo, m.ident(&original.nombre), nueva.tipo));
    }
    if cambios.pred {
        sentencias.push(match m.sql_predeterminado(nueva) {
            None => format!("{alter}DROP DEFAULT;"),
            Some(pred) => format!("{alter}SET DEFAULT {pred};"),
        });
    }
    if cambios.nulo {
        sentencias.push(format!("{alter}{}", if nueva.nulo { "DROP NOT NULL;" } else { "SET NOT NULL;" }));
    }
    if nueva.auto && !original.auto {
        sentencias.push(format!("{alter}ADD GENERATED BY DEFAULT AS IDENTITY;"));
    }
    if cambios.nombre {
        sentencias.push(format!(
            "ALTER TABLE {} RENAME COLUMN {} TO {};",
            m.tabla_sql(tabla),
            m.ident(&original.nombre),
            m.ident(&nueva.nombre)
        ));
    }

    // En PostgreSQL la estructura también es transaccional: si un paso
    // falla, no queda la columna a medio cambiar.
    format!("BEGIN;\n{}\nCOMMIT;", sentencias.join("\n"))
}

pub(super) const SQL_LISTAR_USUARIOS: &str =
    "SELECT json_build_array(rolname, rolcanlogin) FROM pg_roles WHERE rolname !~ '^pg_' ORDER BY rolname;";

pub(super) fn sql_leer_privilegios(m: &Motor, usuario: &Usuario) -> String {
    let rol = format!("(SELECT oid FROM pg_roles WHERE rolname = {})", m.literal(&usuario.nombre));
    format!(
        "WITH t AS (SELECT c.oid, c.relacl FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE c.relkind IN ('r', 'p') AND {ESQUEMAS_USUARIO}) \
         SELECT json_build_array(a.privilege_type) FROM pg_database d, aclexplode(d.datacl) a \
         WHERE d.datname = current_database() AND a.grantee = {rol} UNION ALL \
         SELECT json_build_array(a.privilege_type) FROM t, aclexplode(t.relacl) a WHERE a.grantee = {rol} \
         GROUP BY a.privilege_type HAVING count(DISTINCT t.oid) = (SELECT count(*) FROM t);"
    )
}

pub(super) fn sql_esquemas() -> String {
    format!("SELECT json_build_array(n.nspname) FROM pg_namespace n WHERE {ESQUEMAS_USUARIO} ORDER BY n.nspname;")
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sql_aplicar_privilegios(
    m: &Motor,
    bd: &str,
    usuario: &Usuario,
    actuales: &Privilegios,
    agregar: &BTreeSet<String>,
    quitar: &BTreeSet<String>,
    esquemas: &[String],
) -> Option<String> {
    let rol = m.ident(&usuario.nombre);
    let base = m.ident(bd);
    let lista_esquemas = esquemas.iter().map(|e| m.ident(e)).collect::<Vec<_>>().join(", ");
    let de = |conjunto: &BTreeSet<String>, nivel_base: bool| -> String {
        PRIVILEGIOS
            .iter()
            .map(|(p, _)| *p)
            .filter(|p| conjunto.contains(*p) && PRIVILEGIOS_BASE.contains(p) == nivel_base)
            .collect::<Vec<_>>()
            .join(", ")
    };

    let mut sentencias = Vec::new();
    let (dar_base, sacar_base) = (de(agregar, true), de(quitar, true));
    if !dar_base.is_empty() {
        sentencias.push(format!("GRANT {dar_base} ON DATABASE {base} TO {rol};"));
    }
    if !sacar_base.is_empty() {
        sentencias.push(format!("REVOKE {sacar_base} ON DATABASE {base} FROM {rol};"));
    }

    if !esquemas.is_empty() {
        let (dar, sacar) = (de(agregar, false), de(quitar, false));
        if !dar.is_empty() {
            sentencias.push(format!("GRANT USAGE ON SCHEMA {lista_esquemas} TO {rol};"));
            sentencias.push(format!("GRANT {dar} ON ALL TABLES IN SCHEMA {lista_esquemas} TO {rol};"));
            sentencias.push(format!("ALTER DEFAULT PRIVILEGES IN SCHEMA {lista_esquemas} GRANT {dar} ON TABLES TO {rol};"));
        }
        if !sacar.is_empty() {
            sentencias.push(format!("REVOKE {sacar} ON ALL TABLES IN SCHEMA {lista_esquemas} FROM {rol};"));
            sentencias.push(format!("ALTER DEFAULT PRIVILEGES IN SCHEMA {lista_esquemas} REVOKE {sacar} ON TABLES FROM {rol};"));
        }
        // Insertar en una tabla con columna serial o de identidad necesita
        // usar su secuencia.
        let escribe = |p: &str| p == "INSERT" || p == "UPDATE";
        let queda = actuales.iter().map(|(p, _)| p.as_str()).chain(agregar.iter().map(String::as_str)).any(|p| escribe(p) && !quitar.contains(p));
        if queda && agregar.iter().any(|p| escribe(p)) {
            sentencias.push(format!("GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA {lista_esquemas} TO {rol};"));
        }
    }
    (!sentencias.is_empty()).then(|| format!("BEGIN;\n{}\nCOMMIT;", sentencias.join("\n")))
}

#[cfg(test)]
mod tests;
