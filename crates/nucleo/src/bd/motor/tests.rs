use super::*;

pub(crate) fn mysql() -> Motor {
    Motor::detectar("mysql|/usr/bin/mysql|si|/usr/sbin/mysqld  Ver 8.0.36 for Linux on x86_64 (MySQL Community Server - GPL)").remove(0)
}

pub(crate) fn mariadb() -> Motor {
    Motor::detectar("mysql|/usr/bin/mariadb|si|mariadbd  Ver 10.11.6-MariaDB-0+deb12u1 for debian-linux-gnu on x86_64").remove(0)
}

pub(crate) fn pg() -> Motor {
    Motor::detectar("postgresql|/usr/bin/psql|si|postgres (PostgreSQL) 16.2 (Debian 16.2-1)").remove(0)
}

pub(crate) fn col(nombre: &str, tipo: &str) -> Columna {
    Columna { nombre: nombre.into(), tipo: tipo.into(), ..Columna::vacia() }
}

pub(crate) fn t(texto: &str) -> Dato {
    Dato::Texto(texto.into())
}

pub(crate) fn n(numero: i64) -> Dato {
    Dato::Numero(numero.to_string())
}

#[test]
fn nombres_nuevos() {
    assert_eq!(validar_nombre("", "La tabla", 64).unwrap(), "La tabla necesita un nombre.");
    assert_eq!(validar_nombre(&"a".repeat(65), "La tabla", 64).unwrap(), "El nombre no puede tener más de 64 caracteres.");
    let invalido = "Nombre no válido. Debe empezar con una letra o un guion bajo y contener solo letras sin tilde, dígitos y \
                    guiones bajos.";
    for nombre in ["1a", "añ", "a b", "a-b", "a;", "a\n"] {
        assert_eq!(validar_nombre(nombre, "La tabla", 64).unwrap(), invalido, "{nombre}");
    }
    assert_eq!(validar_nombre("_a1", "La tabla", 64), None);
    assert_eq!(validar_nombre(&"a".repeat(64), "La tabla", 64), None);
}

#[test]
fn fragmentos() {
    assert_eq!(validar_fragmento("", "El tipo").unwrap(), "El tipo no puede quedar vacío.");
    let malo = "El tipo no puede contener «;», saltos de línea ni comentarios.";
    for texto in ["a;b", "a\nb", "a -- b", "a /* b"] {
        assert_eq!(validar_fragmento(texto, "El tipo").unwrap(), malo, "{texto}");
    }
    assert_eq!(validar_fragmento("DECIMAL(10,2)", "El tipo"), None);
}

#[test]
fn detecta_los_motores_instalados() {
    let motores = Motor::detectar(
        "mysql|/usr/bin/mariadb|si|mariadbd  Ver 10.11.6-MariaDB\npostgresql||no|postgres (PostgreSQL) 16.2\nbasura\noracle|x|si|1.0\n",
    );
    assert_eq!(motores.len(), 2);
    assert_eq!(motores[0].clave(), "mysql");
    assert_eq!(motores[0].etiqueta(), "MariaDB 10.11.6 (en ejecución)");
    assert_eq!(motores[0].cliente, "/usr/bin/mariadb");
    assert_eq!(motores[1].clave(), "postgresql");
    assert_eq!(motores[1].etiqueta(), "PostgreSQL 16.2 (detenido)");
    assert_eq!(motores[1].cliente, "psql");
    assert_eq!(mysql().etiqueta(), "MySQL 8.0.36 (en ejecución)");
    assert_eq!(Motor::detectar("mysql||no|").remove(0).etiqueta(), "MySQL (detenido)");
    assert_eq!(Motor::detectar("mysql||no|").remove(0).cliente, "mysql");
}

#[test]
fn el_script_de_deteccion() {
    let comando = cmd_deteccion();
    assert!(comando.starts_with("sh -c '"), "{comando}");
    assert!(comando.contains("corre mariadbd mysqld && act=si"));
    assert!(comando.contains("echo \"postgresql|$cli|$act|$ver\""));
    assert!(comando.contains("grep -qsx \"$n\" /proc/[0-9]*/comm"));
}

#[test]
fn lee_una_fila_json_por_linea() {
    let filas = mysql().leer("[\"a\", null]\n\n  [1]  \n3\n").unwrap();
    assert_eq!(filas, vec![vec![t("a"), Dato::Nulo], vec![n(1)], vec![n(3)]]);
    assert_eq!(
        mysql().leer("[1]\nWarning: algo\n").unwrap_err(),
        ErrorBd::Otro("Respuesta inesperada del servidor:\n\nWarning: algo".into())
    );
}

#[test]
fn predeterminados() {
    let m = mysql();
    let mut c = col("a", "INT");
    assert_eq!(m.sql_predeterminado(&c), None);
    assert_eq!(Motor::texto_predeterminado(&c), "");
    c.pred_modo = Pred::Valor;
    c.pred_valor = "o'k".into();
    assert_eq!(m.sql_predeterminado(&c).unwrap(), "'o''k'");
    assert_eq!(Motor::texto_predeterminado(&c), "'o'k'");
    c.pred_modo = Pred::Nulo;
    assert_eq!(m.sql_predeterminado(&c).unwrap(), "NULL");
    assert_eq!(Motor::texto_predeterminado(&c), "NULL");
    c.pred_modo = Pred::Expresion;
    c.pred_valor = "now()".into();
    assert_eq!(m.sql_predeterminado(&c).unwrap(), "now()");
    assert_eq!(Motor::texto_predeterminado(&c), "now()");
}

#[test]
fn crear_tabla_y_columnas() {
    let m = mysql();
    let tabla = m.tabla_nueva("tienda", "productos");
    let id = Columna { nulo: false, clave: true, auto: true, ..col("id", "INT") };
    let nombre = Columna { pred_modo: Pred::Valor, pred_valor: "x".into(), ..col("nombre", "VARCHAR(255)") };
    assert_eq!(
        m.sql_crear_tabla(&tabla, &[id.clone(), nombre.clone()]),
        "CREATE TABLE `tienda`.`productos` (\n    `id` INT NOT NULL AUTO_INCREMENT,\n    `nombre` VARCHAR(255) NULL DEFAULT 'x',\n    PRIMARY KEY (`id`)\n);"
    );
    assert_eq!(m.sql_agregar_columna(&tabla, &nombre), "ALTER TABLE `tienda`.`productos` ADD COLUMN `nombre` VARCHAR(255) NULL DEFAULT 'x';");
    assert_eq!(
        m.sql_agregar_columna(&tabla, &id),
        "ALTER TABLE `tienda`.`productos` ADD COLUMN `id` INT NOT NULL AUTO_INCREMENT, ADD PRIMARY KEY (`id`);"
    );
    assert_eq!(m.sql_eliminar_columna(&tabla, &nombre), "ALTER TABLE `tienda`.`productos` DROP COLUMN `nombre`;");
    assert_eq!(m.sql_eliminar_tabla(&tabla), "DROP TABLE `tienda`.`productos`;");
    assert_eq!(m.sql_eliminar_base("a`b"), "DROP DATABASE `a``b`;");

    let p = pg();
    let tabla = p.tabla_nueva("tienda", "productos");
    assert_eq!(tabla.esquema, "public");
    assert_eq!(
        p.sql_crear_tabla(&tabla, &[id, nombre]),
        "CREATE TABLE \"public\".\"productos\" (\n    \"id\" INT GENERATED BY DEFAULT AS IDENTITY NOT NULL,\n    \"nombre\" VARCHAR(255) DEFAULT 'x',\n    PRIMARY KEY (\"id\")\n);"
    );
}

#[test]
fn filas_con_clave_primaria() {
    let m = mysql();
    let tabla = Tabla { esquema: "t".into(), nombre: "p".into(), filas: 0 };
    let columnas = [Columna { clave: true, ..col("id", "INT") }, col("nombre", "TEXT"), col("nota", "TEXT")];
    let fila = Fila { id: None, valores: vec![Some("7".into()), Some("a".into()), None] };
    let mut cambios = std::collections::BTreeMap::new();
    cambios.insert("nota".to_string(), Some("o'k\\".to_string()));
    cambios.insert("nombre".to_string(), None);
    assert_eq!(
        m.sql_actualizar(&tabla, &columnas, &fila, &cambios),
        "UPDATE `t`.`p` SET `nombre` = NULL, `nota` = 'o''k\\\\' WHERE `id` = '7' LIMIT 1;\nSELECT ROW_COUNT();"
    );
    assert_eq!(m.sql_eliminar_fila(&tabla, &columnas, &fila), "DELETE FROM `t`.`p` WHERE `id` = '7' LIMIT 1;\nSELECT ROW_COUNT();");
    assert_eq!(m.sql_insertar(&tabla, &columnas, &cambios), "INSERT INTO `t`.`p` (`nombre`, `nota`) VALUES (NULL, 'o''k\\\\');");
    assert_eq!(m.sql_insertar(&tabla, &columnas, &Default::default()), "INSERT INTO `t`.`p` () VALUES ();");
    assert_eq!(m.orden_clave(&columnas), " ORDER BY `id`");
    assert_eq!(m.orden_clave(&columnas[1..]), "");

    let p = pg();
    let tabla = Tabla { esquema: "public".into(), nombre: "p".into(), filas: 0 };
    assert_eq!(
        p.sql_actualizar(&tabla, &columnas, &fila, &cambios),
        "UPDATE \"public\".\"p\" SET \"nombre\" = NULL, \"nota\" = 'o''k\\' WHERE \"id\" = '7' RETURNING 1;"
    );
    assert_eq!(p.sql_insertar(&tabla, &columnas, &Default::default()), "INSERT INTO \"public\".\"p\" DEFAULT VALUES;");
}

#[test]
fn que_cambio_en_una_columna() {
    let a = col("a", "INT");
    assert!(!Motor::cambio_columna(&a, &a.clone()).alguno());
    let b = Columna { nulo: false, ..col("b", "INT") };
    let cambios = Motor::cambio_columna(&a, &b);
    assert!(cambios.nombre && cambios.nulo && !cambios.tipo && !cambios.pred && !cambios.auto);
    // La clave no cuenta: se decide al crear la columna.
    assert!(!Motor::cambio_columna(&a, &Columna { clave: true, ..a.clone() }).alguno());
}
