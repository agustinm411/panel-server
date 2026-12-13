use std::collections::BTreeSet;

use crate::bd::motor::tests::{col, pg, t};
use crate::bd::*;

fn tabla() -> Tabla {
    Tabla { esquema: "public".into(), nombre: "p".into(), filas: 0 }
}

fn conjunto(nombres: &[&str]) -> BTreeSet<String> {
    nombres.iter().map(|n| n.to_string()).collect()
}

fn ana() -> Usuario {
    Usuario { nombre: "ana".into(), host: None, etiqueta: "ana".into() }
}

#[test]
fn citas_y_constantes() {
    let m = pg();
    assert_eq!(m.ident("a\"b"), "\"a\"\"b\"");
    assert_eq!(m.literal("o'k\\n"), "'o''k\\n'");
    assert_eq!(m.etiqueta_tabla(&tabla()), "p");
    assert_eq!(m.etiqueta_tabla(&Tabla { esquema: "ventas".into(), ..tabla() }), "ventas.p");
    assert_eq!(m.max_nombre(), 63);
    assert_eq!(m.max_usuario(), 63);
    assert!(!m.usa_host());
    assert!(m.auto_sin_nulo());
    assert_eq!(m.tipo_id(), "integer");
    assert_eq!(m.tipos().len(), 18);
    assert_eq!(m.privilegios().len(), 10);
    assert!(m.nota_privilegios().starts_with("Los privilegios de tablas se aplican a todas las tablas de la base, también"));
    assert!(m.nota_privilegios().ends_with("mientras CONNECT siga concedido a PUBLIC, aunque aquí figure desmarcado."));
    assert!(m.cmd_iniciar().contains("systemctl start postgresql 2>/dev/null"));
    assert_eq!(m.validar_usuario("a b").unwrap(), "Nombre no válido. Debe empezar con una letra o un guion bajo y contener solo letras sin tilde, dígitos y guiones bajos.");
    assert_eq!(m.validar_usuario(""), Some("El usuario necesita un nombre.".to_string()));
    assert_eq!(m.validar_host(""), None);
}

#[test]
fn corre_como_el_usuario_postgres() {
    let m = pg();
    let comando = m.preparar("SELECT 1;", Some("mi base"), true);
    assert_eq!(
        comando.texto,
        "cd / || exit 1\nU=\"${POSTGRES_USER:-postgres}\"; export U\n\
         if command -v sudo >/dev/null 2>&1; then exec sudo -u postgres -- /usr/bin/psql -X -q -A -t -v ON_ERROR_STOP=1 -d 'mi base' -U \"$U\"\n\
         elif command -v runuser >/dev/null 2>&1; then exec runuser -u postgres -- /usr/bin/psql -X -q -A -t -v ON_ERROR_STOP=1 -d 'mi base' -U \"$U\"\n\
         elif command -v gosu >/dev/null 2>&1; then exec gosu postgres /usr/bin/psql -X -q -A -t -v ON_ERROR_STOP=1 -d 'mi base' -U \"$U\"\n\
         elif command -v su-exec >/dev/null 2>&1; then exec su-exec postgres /usr/bin/psql -X -q -A -t -v ON_ERROR_STOP=1 -d 'mi base' -U \"$U\"\n\
         else exec su -s /bin/sh postgres -c 'exec /usr/bin/psql -X -q -A -t -v ON_ERROR_STOP=1 -d '\"'\"'mi base'\"'\"' -U \"$U\"'\n\
         fi"
    );
    assert_eq!(comando.entrada, "SET client_encoding = 'UTF8';\nSET standard_conforming_strings = on;\nSELECT 1;");
    assert!(m.preparar("SELECT 1;", None, false).texto.contains(" -d postgres -U \"$U\"\n"));
}

#[test]
fn errores() {
    let m = pg();
    assert_eq!(
        m.error(3, "", "psql:<stdin>:3: ERROR:  database \"a\" already exists\n"),
        ErrorBd::Otro("ERROR:  database \"a\" already exists".into())
    );
    assert_eq!(
        m.error(2, "", "psql: error: connection to server on socket \"/var/run/postgresql/.s.PGSQL.5432\" failed: No such file or directory"),
        ErrorBd::Otro(format!(
            "{SIN_SERVICIO}psql: error: connection to server on socket \"/var/run/postgresql/.s.PGSQL.5432\" failed: No such file or directory"
        ))
    );
    assert_eq!(m.error(1, "", ""), ErrorBd::Otro("El cliente terminó con el código 1.".into()));
    assert_eq!(m.error(1, "salida\n", ""), ErrorBd::Otro("salida".into()));
}

#[test]
fn bases_y_tablas() {
    let m = pg();
    assert_eq!(
        m.sql_listar_bases(),
        "SELECT json_build_array(datname, pg_encoding_to_char(encoding), datcollate) FROM pg_database \
         WHERE NOT datistemplate AND datname <> 'postgres' ORDER BY datname;"
    );
    assert_eq!(m.sql_codificaciones(), None);
    let (opciones, predeterminada) = m.leer_codificaciones(&[]);
    assert_eq!(opciones.len(), 6);
    assert_eq!(opciones[1], ("LATIN1".to_string(), "LATIN1 - Europa occidental (ISO 8859-1)".to_string()));
    assert_eq!(predeterminada, "UTF8");
    assert_eq!(m.sql_crear_base("tienda", "UTF8"), "CREATE DATABASE \"tienda\" WITH ENCODING 'UTF8' TEMPLATE template0;");
    assert_eq!(
        m.sql_crear_base("tienda", "LATIN1"),
        "CREATE DATABASE \"tienda\" WITH ENCODING 'LATIN1' TEMPLATE template0 LC_COLLATE 'C' LC_CTYPE 'C';"
    );
    assert_eq!(m.en_base("tienda"), Some("tienda"));
    assert_eq!(
        m.sql_listar_tablas("tienda"),
        "SELECT json_build_array(n.nspname, c.relname, GREATEST(c.reltuples, 0)::bigint) FROM pg_class c \
         JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.relkind IN ('r', 'p') AND \
         n.nspname NOT IN ('pg_catalog', 'information_schema') AND n.nspname NOT LIKE 'pg\\_%' \
         ORDER BY n.nspname <> 'public', n.nspname, c.relname;"
    );
    assert_eq!(m.sql_renombrar_tabla(&tabla(), "q"), "ALTER TABLE \"public\".\"p\" RENAME TO \"q\";");
}

#[test]
fn columnas() {
    let m = pg();
    assert_eq!(
        m.sql_columnas(&tabla()),
        "SELECT json_build_array(a.attname, format_type(a.atttypid, a.atttypmod), t.typname, NOT a.attnotnull, \
         COALESCE(a.attnum = ANY (i.indkey), false), pg_get_expr(d.adbin, d.adrelid), a.attidentity::text) \
         FROM pg_attribute a JOIN pg_type t ON t.oid = a.atttypid \
         LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
         LEFT JOIN pg_index i ON i.indrelid = a.attrelid AND i.indisprimary \
         WHERE a.attrelid = '\"public\".\"p\"'::regclass AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum;"
    );
    let filas = [
        vec![t("id"), t("integer"), t("int4"), Dato::Logico(false), Dato::Logico(true), Dato::Nulo, t("d")],
        vec![t("n"), t("integer"), t("int4"), Dato::Logico(true), Dato::Logico(false), t("nextval('p_n_seq'::regclass)"), t("")],
        vec![t("x"), t("text"), t("text"), Dato::Logico(true), Dato::Logico(false), t("'a'::text"), t("")],
        vec![t("y"), t("text"), t("text"), Dato::Logico(true), Dato::Logico(false), Dato::Nulo, t("")],
    ];
    let columnas = m.leer_columnas(&filas);
    assert_eq!(columnas[0], Columna { tipo_base: "int4".into(), nulo: false, clave: true, auto: true, extra: Some("identidad".into()), ..col("id", "integer") });
    assert_eq!(columnas[1].extra.as_deref(), Some("serial"));
    assert_eq!((columnas[2].pred_modo, columnas[2].pred_valor.as_str(), columnas[2].extra.as_deref()), (Pred::Expresion, "'a'::text", Some("")));
    assert_eq!(columnas[3].pred_modo, Pred::Ninguno);
}

#[test]
fn modificar_una_columna_paso_a_paso() {
    let m = pg();
    let original = Columna { auto: true, nulo: false, ..col("a", "integer") };
    assert_eq!(m.sql_modificar_columna(&tabla(), &original, &original.clone()), None);
    let nueva = Columna { pred_modo: Pred::Valor, pred_valor: "7".into(), nulo: true, ..col("b", "bigint") };
    assert_eq!(
        m.sql_modificar_columna(&tabla(), &original, &nueva).unwrap(),
        "BEGIN;\n\
         ALTER TABLE \"public\".\"p\" ALTER COLUMN \"a\" DROP IDENTITY IF EXISTS;\n\
         ALTER TABLE \"public\".\"p\" ALTER COLUMN \"a\" TYPE bigint USING \"a\"::bigint;\n\
         ALTER TABLE \"public\".\"p\" ALTER COLUMN \"a\" SET DEFAULT '7';\n\
         ALTER TABLE \"public\".\"p\" ALTER COLUMN \"a\" DROP NOT NULL;\n\
         ALTER TABLE \"public\".\"p\" RENAME COLUMN \"a\" TO \"b\";\n\
         COMMIT;"
    );
    let sin_pred = col("b", "bigint");
    assert_eq!(
        m.sql_modificar_columna(&tabla(), &nueva, &Columna { auto: true, nulo: false, ..sin_pred }).unwrap(),
        "BEGIN;\n\
         ALTER TABLE \"public\".\"p\" ALTER COLUMN \"b\" DROP DEFAULT;\n\
         ALTER TABLE \"public\".\"p\" ALTER COLUMN \"b\" SET NOT NULL;\n\
         ALTER TABLE \"public\".\"p\" ALTER COLUMN \"b\" ADD GENERATED BY DEFAULT AS IDENTITY;\n\
         COMMIT;"
    );
}

#[test]
fn filas() {
    let m = pg();
    let columnas = [col("a", "text"), col("b", "bytea")];
    assert_eq!(m.sql_leer_filas(&tabla(), &columnas), "SELECT json_build_array(ctid::text, \"a\"::text, \"b\"::text) FROM \"public\".\"p\" LIMIT 1001;");
    let (filas, hay_mas) = m.leer_filas(&[vec![t("(0,1)"), t("x"), Dato::Nulo]]);
    assert_eq!(filas, vec![Fila { id: Some("(0,1)".into()), valores: vec![Some("x".into()), None] }]);
    assert!(!hay_mas);
    assert_eq!(m.sql_eliminar_fila(&tabla(), &columnas, &filas[0]), "DELETE FROM \"public\".\"p\" WHERE ctid = '(0,1)' RETURNING 1;");
    assert_eq!(m.valor_sql(&columnas[1], Some("\\xCAFE")), "'\\xCAFE'");
    assert!(!m.es_binaria(&columnas[1]));
    assert_eq!(m.contar(&[vec![crate::bd::Dato::Numero("1".into())]]), 1);
    assert_eq!(m.contar(&[]), 0);
}

#[test]
fn usuarios_y_privilegios() {
    let m = pg();
    assert_eq!(m.sql_listar_usuarios(), "SELECT json_build_array(rolname, rolcanlogin) FROM pg_roles WHERE rolname !~ '^pg_' ORDER BY rolname;");
    let usuarios = m.leer_usuarios(&[vec![t("ana"), Dato::Logico(true)], vec![t("grupo"), Dato::Logico(false)]]);
    assert_eq!(usuarios[0], ana());
    assert_eq!(usuarios[1].etiqueta, "grupo (rol sin inicio de sesión)");
    assert_eq!(m.sql_crear_usuario("ana", None, "cl'a\\ve"), "CREATE ROLE \"ana\" LOGIN PASSWORD 'cl''a\\ve';");
    let rol = "(SELECT oid FROM pg_roles WHERE rolname = 'ana')";
    let esquemas = "n.nspname NOT IN ('pg_catalog', 'information_schema') AND n.nspname NOT LIKE 'pg\\_%'";
    assert_eq!(
        m.sql_leer_privilegios("tienda", &ana()),
        format!(
            "WITH t AS (SELECT c.oid, c.relacl FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.relkind IN ('r', 'p') AND {esquemas}) \
             SELECT json_build_array(a.privilege_type) FROM pg_database d, aclexplode(d.datacl) a \
             WHERE d.datname = current_database() AND a.grantee = {rol} UNION ALL \
             SELECT json_build_array(a.privilege_type) FROM t, aclexplode(t.relacl) a WHERE a.grantee = {rol} \
             GROUP BY a.privilege_type HAVING count(DISTINCT t.oid) = (SELECT count(*) FROM t);"
        )
    );
    let actuales = m.leer_privilegios(&[vec![t("CONNECT")], vec![t("SELECT")]]);
    assert_eq!(actuales, vec![("CONNECT".to_string(), vec![]), ("SELECT".to_string(), vec![])]);
    assert_eq!(m.sql_esquemas().unwrap(), format!("SELECT json_build_array(n.nspname) FROM pg_namespace n WHERE {esquemas} ORDER BY n.nspname;"));

    let esquemas = ["public".to_string(), "ventas".to_string()];
    let sql = m.sql_aplicar_privilegios("tienda", &ana(), &actuales, &conjunto(&["INSERT", "TEMPORARY"]), &conjunto(&["CONNECT", "SELECT"]), &esquemas);
    assert_eq!(
        sql.unwrap(),
        "BEGIN;\n\
         GRANT TEMPORARY ON DATABASE \"tienda\" TO \"ana\";\n\
         REVOKE CONNECT ON DATABASE \"tienda\" FROM \"ana\";\n\
         GRANT USAGE ON SCHEMA \"public\", \"ventas\" TO \"ana\";\n\
         GRANT INSERT ON ALL TABLES IN SCHEMA \"public\", \"ventas\" TO \"ana\";\n\
         ALTER DEFAULT PRIVILEGES IN SCHEMA \"public\", \"ventas\" GRANT INSERT ON TABLES TO \"ana\";\n\
         REVOKE SELECT ON ALL TABLES IN SCHEMA \"public\", \"ventas\" FROM \"ana\";\n\
         ALTER DEFAULT PRIVILEGES IN SCHEMA \"public\", \"ventas\" REVOKE SELECT ON TABLES FROM \"ana\";\n\
         GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA \"public\", \"ventas\" TO \"ana\";\n\
         COMMIT;"
    );
    // Sin esquemas solo queda lo que es de la base.
    assert_eq!(
        m.sql_aplicar_privilegios("tienda", &ana(), &actuales, &conjunto(&["INSERT", "CREATE"]), &conjunto(&[]), &[]).unwrap(),
        "BEGIN;\nGRANT CREATE ON DATABASE \"tienda\" TO \"ana\";\nCOMMIT;"
    );
    assert_eq!(m.sql_aplicar_privilegios("tienda", &ana(), &actuales, &conjunto(&["SELECT"]), &conjunto(&[]), &[]), None);
}

#[test]
fn exportar_e_importar() {
    let m = pg();
    let comando = m.cmd_exportar("mi base", true, false);
    assert!(comando.texto.starts_with(
        "cd / || exit 1\nU=\"${POSTGRES_USER:-postgres}\"; export U\nd=$(dirname /usr/bin/psql)\n\
         if [ -x \"$d/pg_dump\" ]; then P=\"$d/pg_dump\"; else P=$(command -v pg_dump); fi\n\
         if [ -z \"$P\" ]; then\n  echo \"No se encontró pg_dump en el servidor.\" >&2; exit 127\nfi\nexport P\n\
         if command -v sudo >/dev/null 2>&1; then exec sudo -u postgres -- \"$P\" --no-owner --no-privileges --encoding=UTF8 --schema-only -d 'mi base' -U \"$U\"\n"
    ), "{}", comando.texto);
    assert_eq!(comando.entrada, "");
    assert!(m.cmd_importar("b", false).texto.contains("exec runuser -u postgres -- /usr/bin/psql -X -q -o /dev/null -v ON_ERROR_STOP=1 -d b -U \"$U\"\n"));
}

#[test]
fn los_datos_de_un_copy_no_cuentan_como_sentencias() {
    let m = pg();
    let mut revisor = m.revisor();
    let lineas = [
        ("COPY public.notas (id, texto) FROM stdin;", false),
        ("CREATE DATABASE dentro de un dato", false),
        ("\\connect tampoco", false),
        ("\\.", false),
        ("\\connect otra", true),
    ];
    for (linea, cambia) in lineas {
        assert_eq!(revisor.cambia(linea.as_bytes()), cambia, "{linea}");
    }
    // Un COPY desde un archivo no trae datos detrás.
    let m = pg();
    let mut revisor = m.revisor();
    assert!(!revisor.cambia(b"COPY t FROM '/tmp/x';\n"));
    assert!(revisor.cambia(b"DROP DATABASE x;\n"));
    // Con fin de línea de Windows también termina.
    let m = pg();
    let mut revisor = m.revisor();
    assert!(!revisor.cambia(b"copy t (a) from STDIN;\r\n"));
    assert!(!revisor.cambia(b"DROP DATABASE x\r\n"));
    assert!(!revisor.cambia(b"\\.\r\n"));
    assert!(revisor.cambia(b"DROP DATABASE x;\r\n"));
}

#[test]
fn lineas_que_cambian_de_base() {
    let m = pg();
    for linea in ["\\connect otra", "\\c otra", "  \\CONNECT x", "CREATE DATABASE x;", "drop  database x", "\\c"] {
        assert!(m.cambia_de_base(linea.as_bytes()), "{linea}");
    }
    for linea in ["CREATE SCHEMA x;", "USE x", "\\copy t from stdin", "\\connecting", "-- \\connect x", "SELECT 'CREATE DATABASE';"] {
        assert!(!m.cambia_de_base(linea.as_bytes()), "{linea}");
    }
}
