use std::collections::BTreeSet;

use crate::bd::motor::tests::{col, mariadb, mysql, n, t};
use crate::bd::mysql::SIN_BARRA_LITERAL;
use crate::shell::citar;
use crate::bd::*;

fn tabla() -> Tabla {
    Tabla { esquema: "tienda".into(), nombre: "p".into(), filas: 0 }
}

fn conjunto(nombres: &[&str]) -> BTreeSet<String> {
    nombres.iter().map(|n| n.to_string()).collect()
}

#[test]
fn citas() {
    let m = mysql();
    assert_eq!(m.ident("a`b"), "`a``b`");
    assert_eq!(m.literal("o'k\\n"), "'o''k\\\\n'");
    assert_eq!(m.tabla_sql(&tabla()), "`tienda`.`p`");
    assert_eq!(m.etiqueta_tabla(&tabla()), "p");
}

#[test]
fn constantes() {
    let m = mysql();
    assert_eq!(m.max_nombre(), 64);
    assert_eq!(m.max_usuario(), 32);
    assert!(m.usa_host());
    assert!(!m.auto_sin_nulo());
    assert_eq!(m.tipo_id(), "INT");
    assert_eq!(m.tipos().len(), 22);
    assert_eq!(m.privilegios().len(), 18);
    assert_eq!(m.privilegios()[9], ("CREATE TEMPORARY TABLES", "crear tablas temporales"));
    assert_eq!(m.nota_privilegios(), "Los privilegios se otorgan sobre todas las tablas de la base de datos.");
    let iniciar = m.cmd_iniciar();
    assert!(iniciar.contains("corre mariadbd mysqld && exit 0"));
    assert!(iniciar.contains("command -v systemctl"));
    assert!(iniciar.contains("for s in mariadb mysql mysqld; do"));
    assert!(mariadb().es_mariadb && !m.es_mariadb);
}

#[test]
fn el_comando_no_lleva_ni_el_sql_ni_la_clave() {
    let m = Motor { cliente: "/opt/my sql/bin/mysql".into(), ..mysql() };
    let comando = m.preparar("SELECT 1;", None, false);
    assert_eq!(
        comando.texto,
        format!("'/opt/my sql/bin/mysql' --batch --raw --skip-column-names --default-character-set=utf8mb4 --init-command={}", citar(SIN_BARRA_LITERAL))
    );
    // Los literales se escriben con la barra invertida doblada: la sesión
    // no puede quedar en el modo que la toma al pie de la letra.
    assert!(SIN_BARRA_LITERAL.starts_with("SET SESSION sql_mode = ") && SIN_BARRA_LITERAL.contains("',NO_BACKSLASH_ESCAPES,'"));
    assert_eq!(comando.entrada, "SELECT 1;");
    let comando = mysql().preparar("SELECT 1;", Some("a`b"), true);
    assert_eq!(
        comando.texto,
        format!(
            "IFS= read -r MYSQL_PWD; export MYSQL_PWD; exec /usr/bin/mysql --batch --raw --skip-column-names --default-character-set=utf8mb4 --init-command={} --user=root",
            citar(SIN_BARRA_LITERAL)
        )
    );
    assert_eq!(comando.entrada, "USE `a``b`;\nSELECT 1;");
}

#[test]
fn errores() {
    let m = mysql();
    assert_eq!(m.error(1, "", "ERROR 1045 (28000): Access denied for user 'root'@'localhost' (using password: NO)\n"), ErrorBd::Acceso);
    assert_eq!(m.error(1, "", "ERROR 1698 (28000): Access denied"), ErrorBd::Acceso);
    assert_eq!(m.error(2, "", "mysqldump: Got error: 1045: Access denied when trying to connect"), ErrorBd::Acceso);
    assert_eq!(
        m.error(1, "", "ERROR 2002 (HY000): Can't connect to local server through socket '/run/mysqld/mysqld.sock' (2)"),
        ErrorBd::Otro(format!("{SIN_SERVICIO}Can't connect to local server through socket '/run/mysqld/mysqld.sock' (2)"))
    );
    assert_eq!(
        m.error(1, "", "ERROR 1007 (HY000) at line 1: Can't create database 'a'; database exists\n"),
        ErrorBd::Otro("Can't create database 'a'; database exists".into())
    );
    assert_eq!(m.error(1, "algo raro\n", ""), ErrorBd::Otro("algo raro".into()));
    assert_eq!(m.error(3, "", " "), ErrorBd::Otro("El cliente terminó con el código 3.".into()));
}

#[test]
fn bases() {
    let m = mysql();
    assert_eq!(
        m.sql_listar_bases(),
        "SELECT JSON_ARRAY(SCHEMA_NAME, DEFAULT_CHARACTER_SET_NAME, DEFAULT_COLLATION_NAME) FROM information_schema.SCHEMATA \
         WHERE SCHEMA_NAME NOT IN ('mysql', 'information_schema', 'performance_schema', 'sys') ORDER BY SCHEMA_NAME;"
    );
    let bases = m.leer_bases(&[vec![t("tienda"), t("utf8mb4"), Dato::Nulo]]);
    assert_eq!(bases, vec![Base { nombre: "tienda".into(), codificacion: "utf8mb4".into(), intercalacion: String::new() }]);
    assert_eq!(
        m.sql_codificaciones().unwrap(),
        "SELECT JSON_ARRAY(CHARACTER_SET_NAME, DESCRIPTION) FROM information_schema.CHARACTER_SETS ORDER BY CHARACTER_SET_NAME;"
    );
    let (opciones, predeterminada) = m.leer_codificaciones(&[vec![t("latin1"), t("cp1252 West European")], vec![t("x"), Dato::Nulo]]);
    assert_eq!(opciones, vec![("latin1".to_string(), "latin1 - cp1252 West European".to_string()), ("x".to_string(), "x - ".to_string())]);
    assert_eq!(predeterminada, "utf8mb4");
    assert_eq!(m.sql_crear_base("tienda", "utf8mb4"), "CREATE DATABASE `tienda` CHARACTER SET utf8mb4;");
    assert_eq!(m.en_base("tienda"), None);
}

#[test]
fn tablas_y_columnas() {
    let m = mysql();
    assert_eq!(
        m.sql_listar_tablas("o'k"),
        "SELECT JSON_ARRAY(TABLE_SCHEMA, TABLE_NAME, IFNULL(TABLE_ROWS, 0)) FROM information_schema.TABLES \
         WHERE TABLE_SCHEMA = 'o''k' AND TABLE_TYPE = 'BASE TABLE' ORDER BY TABLE_NAME;"
    );
    assert_eq!(m.leer_tablas(&[vec![t("tienda"), t("p"), n(12)]]), vec![Tabla { esquema: "tienda".into(), nombre: "p".into(), filas: 12 }]);
    assert_eq!(
        m.sql_columnas(&tabla()),
        "SELECT JSON_ARRAY(COLUMN_NAME, COLUMN_TYPE, DATA_TYPE, IS_NULLABLE = 'YES', COLUMN_KEY = 'PRI', COLUMN_DEFAULT, EXTRA) \
         FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = 'tienda' AND TABLE_NAME = 'p' ORDER BY ORDINAL_POSITION;"
    );
    let filas = [
        vec![t("id"), t("int unsigned"), t("INT"), n(0), n(1), Dato::Nulo, t("auto_increment")],
        vec![t("cuando"), t("timestamp"), t("timestamp"), n(1), n(0), t("CURRENT_TIMESTAMP"), t("DEFAULT_GENERATED on update CURRENT_TIMESTAMP")],
        vec![t("nombre"), t("varchar(9)"), t("varchar"), n(1), n(0), t("o'k"), t("")],
        vec![t("calc"), t("int"), t("int"), n(1), n(0), t("a + 1"), t("DEFAULT_GENERATED")],
        vec![t("gen"), t("int"), t("int"), n(1), n(0), Dato::Nulo, t("VIRTUAL GENERATED")],
    ];
    let columnas = m.leer_columnas(&filas);
    assert_eq!(columnas[0], Columna { tipo_base: "int".into(), nulo: false, clave: true, auto: true, extra: Some("auto_increment".into()), ..col("id", "int unsigned") });
    assert_eq!((columnas[1].pred_modo, columnas[1].pred_valor.as_str()), (Pred::Expresion, "CURRENT_TIMESTAMP"));
    assert_eq!(columnas[1].en_actualizar.as_deref(), Some("CURRENT_TIMESTAMP"));
    assert_eq!((columnas[2].pred_modo, columnas[2].pred_valor.as_str()), (Pred::Valor, "o'k"));
    assert_eq!((columnas[3].pred_modo, columnas[3].pred_valor.as_str()), (Pred::Expresion, "(a + 1)"));
    assert!(columnas[4].solo_lectura && !columnas[3].solo_lectura);

    // MariaDB cita los textos y escribe NULL.
    let m = mariadb();
    let leer = |pred: Dato| {
        let c = m.leer_columnas(&[vec![t("a"), t("text"), t("text"), n(1), n(0), pred, t("")]]).remove(0);
        (c.pred_modo, c.pred_valor)
    };
    assert_eq!(leer(Dato::Nulo), (Pred::Ninguno, String::new()));
    assert_eq!(leer(t("NULL")), (Pred::Nulo, String::new()));
    assert_eq!(leer(t("'o''k'")), (Pred::Valor, "o'k".to_string()));
    assert_eq!(leer(t("current_timestamp()")), (Pred::Expresion, "current_timestamp()".to_string()));
}

#[test]
fn modificar_y_renombrar() {
    let m = mysql();
    let original = Columna { en_actualizar: Some("CURRENT_TIMESTAMP".into()), ..col("a", "timestamp") };
    assert_eq!(m.sql_modificar_columna(&tabla(), &original, &original.clone()), None);
    let nueva = Columna { nombre: "b".into(), nulo: false, pred_modo: Pred::Expresion, pred_valor: "CURRENT_TIMESTAMP".into(), ..original.clone() };
    assert_eq!(
        m.sql_modificar_columna(&tabla(), &original, &nueva).unwrap(),
        "ALTER TABLE `tienda`.`p` CHANGE COLUMN `a` `b` timestamp NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP;"
    );
    assert_eq!(m.sql_renombrar_tabla(&tabla(), "q"), "RENAME TABLE `tienda`.`p` TO `tienda`.`q`;");
}

#[test]
fn filas() {
    let m = mysql();
    let columnas = [col("a", "text"), Columna { tipo_base: "blob".into(), ..col("b", "blob") }];
    assert_eq!(m.sql_leer_filas(&tabla(), &columnas), "SELECT JSON_ARRAY(CAST(`a` AS CHAR), CONCAT('0x', HEX(`b`))) FROM `tienda`.`p` LIMIT 1001;");
    let (filas, hay_mas) = m.leer_filas(&[vec![t("x"), Dato::Nulo]]);
    assert_eq!(filas, vec![Fila { id: None, valores: vec![Some("x".into()), None] }]);
    assert!(!hay_mas);
    let muchas: Vec<Vec<Dato>> = (0..1001).map(|i| vec![n(i)]).collect();
    let (filas, hay_mas) = m.leer_filas(&muchas);
    assert_eq!(filas.len(), 1000);
    assert!(hay_mas);

    // Sin clave primaria, la fila se señala por todo su contenido.
    let fila = Fila { id: None, valores: vec![Some("o'k".into()), None] };
    assert_eq!(
        m.sql_eliminar_fila(&tabla(), &columnas, &fila),
        "DELETE FROM `tienda`.`p` WHERE CAST(`a` AS CHAR) <=> 'o''k' AND CONCAT('0x', HEX(`b`)) <=> NULL LIMIT 1;\nSELECT ROW_COUNT();"
    );
    // Lo binario se escribe en hexadecimal, tal como se leyó.
    assert_eq!(m.valor_sql(&columnas[1], Some("0xCAFE")), "0xCAFE");
    assert_eq!(m.valor_sql(&columnas[1], Some("0x")), "''");
    assert_eq!(m.valor_sql(&columnas[1], Some("0xZZ")), "'0xZZ'");
    assert_eq!(m.valor_sql(&columnas[0], Some("0xCAFE")), "'0xCAFE'");
    assert_eq!(m.valor_sql(&columnas[1], None), "NULL");
    assert!(m.es_binaria(&columnas[1]) && !m.es_binaria(&columnas[0]));

    assert_eq!(m.contar(&[vec![n(1)]]), 1);
    assert_eq!(m.contar(&[vec![n(5)], vec![n(0)]]), 0);
    assert_eq!(m.contar(&[]), 0);
}

#[test]
fn usuarios() {
    let m = mysql();
    assert_eq!(m.validar_usuario("").unwrap(), "El usuario necesita un nombre.");
    assert_eq!(m.validar_usuario(&"a".repeat(33)).unwrap(), "El nombre no puede tener más de 32 caracteres.");
    assert_eq!(m.validar_usuario("a b").unwrap(), "Nombre no válido. Use solo letras sin tilde, dígitos, puntos, guiones y guiones bajos.");
    assert_eq!(m.validar_usuario("ana.p-1_x"), None);
    assert_eq!(m.validar_host("").unwrap(), "Indique desde qué equipo se conecta el usuario.");
    assert_eq!(m.validar_host("a b").unwrap(), "Equipo no válido. Escriba un nombre, una dirección IP, localhost o % para cualquier equipo.");
    assert_eq!(m.validar_host("192.168.%"), None);
    assert_eq!(m.validar_host("::1"), None);
    assert_eq!(
        m.sql_listar_usuarios(),
        "SELECT JSON_ARRAY(User, Host) FROM mysql.user WHERE User NOT IN ('mysql.sys', 'mysql.session', 'mysql.infoschema', 'mariadb.sys') \
         AND User <> '' AND Host <> '' ORDER BY User, Host;"
    );
    let usuarios = m.leer_usuarios(&[vec![t("ana"), t("%")]]);
    assert_eq!(usuarios, vec![Usuario { nombre: "ana".into(), host: Some("%".into()), etiqueta: "ana@%".into() }]);
    assert_eq!(m.sql_crear_usuario("ana", Some("localhost"), "cl'a\\ve"), "CREATE USER 'ana'@'localhost' IDENTIFIED BY 'cl''a\\\\ve';");
}

#[test]
fn privilegios() {
    let m = mysql();
    let ana = Usuario { nombre: "ana".into(), host: Some("%".into()), etiqueta: "ana@%".into() };
    assert_eq!(
        m.sql_leer_privilegios("mi_base", &ana),
        "SELECT JSON_ARRAY(PRIVILEGE_TYPE, TABLE_SCHEMA) FROM information_schema.SCHEMA_PRIVILEGES WHERE GRANTEE = '''ana''@''%''' \
         AND TABLE_SCHEMA IN ('mi_base', 'mi\\\\_base');"
    );
    let actuales = m.leer_privilegios(&[vec![t("SELECT"), t("mi\\_base")], vec![t("INSERT"), t("mi_base")], vec![t("SELECT"), t("mi_base")]]);
    assert_eq!(
        actuales,
        vec![("SELECT".to_string(), vec!["mi\\_base".to_string(), "mi_base".to_string()]), ("INSERT".to_string(), vec!["mi_base".to_string()])]
    );
    assert_eq!(m.sql_esquemas(), None);
    let sql = m.sql_aplicar_privilegios("mi_base", &ana, &actuales, &conjunto(&["UPDATE", "DELETE"]), &conjunto(&["INSERT", "SELECT"]), &[]);
    assert_eq!(
        sql.unwrap(),
        "GRANT UPDATE, DELETE ON `mi\\_base`.* TO 'ana'@'%';\nREVOKE SELECT ON `mi\\_base`.* FROM 'ana'@'%';\n\
         REVOKE SELECT, INSERT ON `mi_base`.* FROM 'ana'@'%';"
    );
    assert_eq!(m.sql_aplicar_privilegios("b", &ana, &actuales, &conjunto(&[]), &conjunto(&[]), &[]), None);
}

#[test]
fn exportar_e_importar() {
    let m = mysql();
    let comando = m.cmd_exportar("mi base", false, false);
    assert!(comando.texto.starts_with("sh -c 'd=$(dirname /usr/bin/mysql)\n"), "{}", comando.texto);
    assert!(comando.texto.contains("for n in mariadb-dump mysqldump; do"));
    assert!(comando.texto.contains(
        "exec \"$D\" --single-transaction --routines --triggers --events --default-character-set=utf8mb4 '\"'\"'mi base'\"'\"''"
    ), "{}", comando.texto);
    assert_eq!(comando.entrada, "");
    let comando = m.cmd_exportar("b", true, true);
    assert!(comando.texto.contains(
        "IFS= read -r MYSQL_PWD; export MYSQL_PWD; exec \"$D\" --user=root --single-transaction --routines --triggers --events \
         --default-character-set=utf8mb4 --no-data b'"
    ), "{}", comando.texto);
    assert_eq!(m.cmd_importar("b", false).texto, "exec /usr/bin/mysql --default-character-set=utf8mb4 --database=b");
    assert_eq!(
        m.cmd_importar("mi base", true).texto,
        "IFS= read -r MYSQL_PWD; export MYSQL_PWD; exec /usr/bin/mysql --user=root --default-character-set=utf8mb4 --database='mi base'"
    );
}

#[test]
fn lineas_que_cambian_de_base() {
    let m = mysql();
    for linea in ["USE `otra`;", "use otra", "  \tUSE otra", "CREATE DATABASE x;", "create   schema x", "DROP DATABASE x", "drop schema x", "\\u otra", "connect otra", "USE", "\\r otra", "\\r"] {
        assert!(m.cambia_de_base(linea.as_bytes()), "{linea}");
    }
    for linea in ["-- USE x", "USER x", "INSERT INTO t VALUES ('USE x');", "CREATE TABLE database_x (a int);", "CREATEDATABASE x", "\\utf", "connection", ""] {
        assert!(!m.cambia_de_base(linea.as_bytes()), "{linea}");
    }
    assert!(!m.cambia_de_base(b"\xff\xfe USE"));
}
