use std::io::Read;

use flate2::read::GzDecoder;
use nucleo::bd::filas::Modo;
use nucleo::bd::tablas::{Cambio, Formulario, Paso};
use nucleo::bd::{Clase, Columna, Fila, Motor, Pred, Tabla};

use super::*;
use crate::operaciones::doble::{Doble, bien, mal};

fn mysql() -> Acceso {
    let motor = Motor {
        clase: Clase::MySql,
        cliente: "/usr/bin/mariadb".to_owned(),
        activo: true,
        nombre: "MariaDB".to_owned(),
        version: "10.11.6".to_owned(),
        es_mariadb: true,
    };
    Acceso { motor, clave: None }
}

fn con_clave(clave: &str) -> Acceso {
    Acceso { clave: Some(Zeroizing::new(clave.to_owned())), ..mysql() }
}

/// Con qué empieza todo lo que se le manda al cliente.
const CLIENTE: &str = "/usr/bin/mariadb --batch";
const CLIENTE_CON_CLAVE: &str = "IFS= read -r MYSQL_PWD";
const IMPORTAR: &str = "exec /usr/bin/mariadb --default-character-set";
const EXPORTAR: &str = "sh -c ";

fn columna(nombre: &str, clave: bool) -> Columna {
    Columna { nombre: nombre.to_owned(), tipo: "INT".to_owned(), tipo_base: "int".to_owned(), clave, nulo: !clave, ..Columna::vacia() }
}

fn tabla() -> Tabla {
    Tabla { esquema: "tienda".to_owned(), nombre: "clientes".to_owned(), filas: 2 }
}

fn lectura() -> Lectura {
    Lectura {
        bd: "tienda".to_owned(),
        tabla: tabla(),
        columnas: vec![columna("id", true), columna("edad", false)],
        filas: vec![Fila { id: None, valores: vec![Some("1".to_owned()), Some("30".to_owned())] }],
        hay_mas: false,
    }
}

fn temporal(nombre: &str, datos: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
    let carpeta = tempfile::tempdir().unwrap();
    let ruta = carpeta.path().join(nombre);
    std::fs::write(&ruta, datos).unwrap();
    (carpeta, ruta)
}

fn gz(datos: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut compresor = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    compresor.write_all(datos).unwrap();
    compresor.finish().unwrap()
}

fn importar_en(doble: &Doble, origen: &std::path::Path, cancelacion: Option<&Cancelacion>) -> Result<(), ErrorMotor> {
    importar(doble, &mysql(), origen, "nueva", cancelacion, &mut |_, _| {})
}

#[test]
fn consultar_manda_el_sql_por_la_entrada_y_como_root() {
    let doble = Doble::nuevo().con(CLIENTE, &[bien("[\"a\", 1]\n[\"b\", null]\n")]);
    let filas = consultar(&doble, &mysql(), "SELECT 1;", Some("tienda")).unwrap();
    assert_eq!(filas.len(), 2);
    assert_eq!(filas[0][0].texto().as_deref(), Some("a"));
    let pedido = doble.pedido(CLIENTE);
    assert!(pedido.como_root);
    assert_eq!(pedido.tiempo, 300);
    assert_eq!(pedido.entrada.as_deref(), Some("USE `tienda`;\nSELECT 1;"));
    assert!(!pedido.comando.contains("SELECT"));
}

#[test]
fn la_clave_del_motor_va_primero_en_la_entrada_y_no_en_el_comando() {
    let doble = Doble::nuevo().con(CLIENTE_CON_CLAVE, &[bien("")]);
    consultar(&doble, &con_clave("se'cre\\to $1"), "SELECT 1;", None).unwrap();
    let pedido = doble.pedido(CLIENTE_CON_CLAVE);
    assert_eq!(pedido.entrada.as_deref(), Some("se'cre\\to $1\nSELECT 1;"));
    assert!(!pedido.comando.contains("cre"));
}

#[test]
fn error_1045_pide_la_clave() {
    let doble = Doble::nuevo().con(CLIENTE, &[mal("ERROR 1045 (28000): Access denied for user 'root'@'localhost'", 1)]);
    assert_eq!(consultar(&doble, &mysql(), "SELECT 1;", None), Err(ErrorMotor::Clave));
}

#[test]
fn otro_error_del_motor_trae_su_mensaje() {
    let doble = Doble::nuevo().con(CLIENTE, &[mal("ERROR 1064 (42000) at line 1: You have an error", 1)]);
    assert_eq!(consultar(&doble, &mysql(), "x", None), Err(ErrorMotor::Bd("You have an error".to_owned())));
}

#[test]
fn respuesta_que_no_es_json_es_un_error() {
    let doble = Doble::nuevo().con(CLIENTE, &[bien("[1\n")]);
    assert_eq!(
        consultar(&doble, &mysql(), "SELECT 1;", None),
        Err(ErrorMotor::Bd("Respuesta inesperada del servidor:\n\n[1".to_owned()))
    );
}

#[test]
fn sin_root_no_se_consulta() {
    let doble = Doble::nuevo().sin_root();
    assert_eq!(
        consultar(&doble, &mysql(), "SELECT 1;", None),
        Err(ErrorMotor::Operacion(ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot)))
    );
}

#[test]
fn crear_base_revalida_contra_las_existentes() {
    let doble = Doble::nuevo().con(CLIENTE, &[bien("[\"tienda\", \"utf8mb4\", \"utf8mb4_general_ci\"]\n")]);
    let error = crear_base(&doble, &mysql(), "tienda", "utf8mb4").unwrap_err();
    assert_eq!(error, ErrorMotor::Validacion("Ya existe una base de datos llamada «tienda».".to_owned()));
    assert_eq!(doble.pedidos.borrow().len(), 1);
    crear_base(&doble, &mysql(), "otra", "utf8mb4").unwrap();
    let ultimo = doble.pedidos.borrow().last().cloned().unwrap();
    assert_eq!(ultimo.entrada.as_deref(), Some("CREATE DATABASE `otra` CHARACTER SET utf8mb4;"));
}

#[test]
fn crear_base_rechaza_una_codificacion_que_no_es_un_nombre() {
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    for mala in ["x; DROP DATABASE a", "", "utf8 mb4"] {
        let error = crear_base(&doble, &mysql(), "otra", mala).unwrap_err();
        assert_eq!(error, ErrorMotor::Validacion("Esa codificación no es válida.".to_owned()));
    }
    assert!(doble.pedidos.borrow().is_empty());
}

#[test]
fn eliminar_base_que_ya_no_esta() {
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    let error = eliminar_base(&doble, &mysql(), "tienda").unwrap_err();
    assert_eq!(error, ErrorMotor::Operacion(ErrorOperacion::NoExiste("La base de datos «tienda» ya no existe.".to_owned())));
}

#[test]
fn editar_fila_sin_cambios_no_consulta() {
    let doble = Doble::nuevo();
    let lectura = lectura();
    let entradas = [(Modo::Valor, "1".to_owned()), (Modo::Valor, "30".to_owned())];
    assert_eq!(editar_fila(&doble, &mysql(), &lectura, &lectura.filas[0], &entradas), Ok(Edicion::SinCambios));
    assert!(doble.pedidos.borrow().is_empty());
}

#[test]
fn editar_fila_que_ya_no_esta_dice_ninguna() {
    let doble = Doble::nuevo().con(CLIENTE, &[bien("0\n")]);
    let lectura = lectura();
    let entradas = [(Modo::Valor, "1".to_owned()), (Modo::Valor, "31".to_owned())];
    assert_eq!(editar_fila(&doble, &mysql(), &lectura, &lectura.filas[0], &entradas), Ok(Edicion::Ninguna));
    let doble = Doble::nuevo().con(CLIENTE, &[bien("1\n")]);
    assert_eq!(editar_fila(&doble, &mysql(), &lectura, &lectura.filas[0], &entradas), Ok(Edicion::Hecho));
    let entrada = doble.pedido(CLIENTE).entrada.unwrap();
    assert!(entrada.starts_with("USE `tienda`;\nUPDATE `tienda`.`clientes` SET `edad` = '31' WHERE `id` = '1'"), "{entrada}");
}

#[test]
fn editar_fila_con_otra_cantidad_de_columnas_se_rechaza() {
    let doble = Doble::nuevo();
    let lectura = lectura();
    let error = editar_fila(&doble, &mysql(), &lectura, &lectura.filas[0], &[(Modo::Valor, "1".to_owned())]).unwrap_err();
    assert_eq!(error, ErrorMotor::Validacion("Las columnas de la tabla cambiaron. Vuelva a cargar la lista.".to_owned()));
}

const TABLAS: &str = "[\"tienda\", \"clientes\", 2]\n";
const COLUMNAS: &str = "[\"id\", \"int(11)\", \"int\", 0, 1, null, \"auto_increment\"]\n";

#[test]
fn aplicar_estructura_relee_las_columnas() {
    let doble = Doble::nuevo().con(CLIENTE, &[bien(TABLAS), bien(COLUMNAS), bien("")]);
    let hecho = aplicar_estructura(&doble, &mysql(), "tienda", &tabla(), &Cambio::Eliminar("id".to_owned())).unwrap();
    let Paso::Plan(plan) = hecho else { panic!("sin plan") };
    assert_eq!(plan.aviso, "Columna eliminada.");
    let pedidos = doble.pedidos.borrow();
    assert_eq!(pedidos.len(), 3);
    assert_eq!(pedidos[2].entrada.as_deref(), Some(format!("USE `tienda`;\n{}", plan.sql).as_str()));
}

#[test]
fn estructura_de_una_columna_que_ya_no_esta() {
    let doble = Doble::nuevo().con(CLIENTE, &[bien(TABLAS), bien(COLUMNAS)]);
    let error = aplicar_estructura(&doble, &mysql(), "tienda", &tabla(), &Cambio::Eliminar("edad".to_owned())).unwrap_err();
    assert_eq!(error, ErrorMotor::Operacion(ErrorOperacion::NoExiste("La columna «edad» ya no existe.".to_owned())));
    assert_eq!(doble.pedidos.borrow().len(), 2);
}

#[test]
fn estructura_de_una_tabla_que_ya_no_esta() {
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    let cambio = Cambio::Agregar(Formulario { nombre: "x".to_owned(), tipo: "INT".to_owned(), nulo: true, clave: false, auto: false, modo: Pred::Ninguno, valor: String::new() });
    let error = plan_estructura(&doble, &mysql(), "tienda", &tabla(), &cambio).unwrap_err();
    assert_eq!(error, ErrorMotor::Operacion(ErrorOperacion::NoExiste("La tabla «clientes» ya no existe.".to_owned())));
}

#[test]
fn exportar_comprimido_escribe_gzip_y_cuenta_bytes() {
    let volcado = b"CREATE TABLE a (id INT);\n".repeat(100);
    let doble = Doble::nuevo().con(CLIENTE, &[bien("[\"tienda\", \"utf8mb4\", \"x\"]\n")]).con_datos(EXPORTAR, &volcado);
    let carpeta = tempfile::tempdir().unwrap();
    let destino = carpeta.path().join("tienda.sql.gz");
    let mut avances = Vec::new();
    let tamano = exportar(&doble, &mysql(), "tienda", false, true, &destino, None, &mut |n| avances.push(n)).unwrap();
    let guardado = std::fs::read(&destino).unwrap();
    assert_eq!(tamano, guardado.len() as u64);
    assert_eq!(guardado[..2], [0x1f, 0x8b]);
    let mut plano = Vec::new();
    GzDecoder::new(&guardado[..]).read_to_end(&mut plano).unwrap();
    assert_eq!(plano, volcado);
    assert_eq!(avances.last(), Some(&(volcado.len() as u64)));
    assert!(doble.pedido(EXPORTAR).como_root);
}

#[test]
fn exportar_con_clave_la_manda_por_la_entrada() {
    let doble = Doble::nuevo().con(CLIENTE_CON_CLAVE, &[bien("[\"tienda\", \"utf8mb4\", \"x\"]\n")]).con_datos(EXPORTAR, b"-- volcado\n");
    let carpeta = tempfile::tempdir().unwrap();
    let destino = carpeta.path().join("tienda.sql");
    exportar(&doble, &con_clave("se creta"), "tienda", true, false, &destino, None, &mut |_| {}).unwrap();
    let pedido = doble.pedido(EXPORTAR);
    assert_eq!(pedido.recibido.as_deref(), Some(&b"se creta\n"[..]));
    assert!(!pedido.comando.contains("creta"));
    assert!(pedido.comando.contains("--no-data"));
    assert_eq!(std::fs::read(&destino).unwrap(), b"-- volcado\n");
}

#[test]
fn exportar_fallido_borra_el_archivo() {
    let doble = Doble::nuevo()
        .con(CLIENTE, &[bien("[\"tienda\", \"utf8mb4\", \"x\"]\n")])
        .con(EXPORTAR, &[mal("mysqldump: Got error: 1049: Unknown database 'tienda' when selecting the database", 2)]);
    let carpeta = tempfile::tempdir().unwrap();
    let destino = carpeta.path().join("tienda.sql.gz");
    let error = exportar(&doble, &mysql(), "tienda", false, true, &destino, None, &mut |_| {}).unwrap_err();
    assert_eq!(error, ErrorMotor::Bd("Unknown database 'tienda' when selecting the database".to_owned()));
    assert!(!destino.exists());
}

#[test]
fn importar_rechaza_un_volcado_que_cambia_de_base_sin_crear_nada() {
    let (_carpeta, origen) = temporal("v.sql", b"-- hola\nCREATE TABLE a (id INT);\n  USE otra;\n");
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    let error = importar_en(&doble, &origen, None).unwrap_err();
    let ErrorMotor::Bd(texto) = error else { panic!("{error:?}") };
    assert!(texto.starts_with("El archivo no se puede importar a una base nueva: en la línea 3 cambia de base de datos (USE otra;)."), "{texto}");
    assert!(doble.pedidos.borrow().iter().all(|p| !p.entrada.as_deref().unwrap_or_default().contains("CREATE DATABASE")));
}

#[test]
fn importar_manda_el_volcado_a_la_base_nueva() {
    let (_carpeta, origen) = temporal("v.sql", b"CREATE TABLE a (id INT);\n");
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    let mut etapas = Vec::new();
    importar(&doble, &mysql(), &origen, "nueva", None, &mut |etapa, porcentaje| etapas.push((etapa, porcentaje))).unwrap();
    let pedido = doble.pedido(IMPORTAR);
    assert!(pedido.como_root);
    assert!(pedido.comando.contains("--database=nueva"));
    assert_eq!(pedido.recibido.as_deref(), Some(&b"CREATE TABLE a (id INT);\n"[..]));
    let creada = doble.pedidos.borrow().iter().any(|p| p.entrada.as_deref() == Some("CREATE DATABASE `nueva` CHARACTER SET utf8mb4;"));
    assert!(creada);
    assert_eq!(etapas.first(), Some(&(Etapa::Revisando, 0)));
    assert!(etapas.contains(&(Etapa::Creando, 0)));
    assert_eq!(etapas.last(), Some(&(Etapa::Importando, 100)));
}

#[test]
fn importar_con_clave_la_pone_antes_del_volcado() {
    let (_carpeta, origen) = temporal("v.sql", b"SELECT 1;\n");
    let doble = Doble::nuevo().con(CLIENTE_CON_CLAVE, &[bien("")]);
    importar(&doble, &con_clave("clave"), &origen, "nueva", None, &mut |_, _| {}).unwrap();
    let pedido = doble.pedidos.borrow().iter().find(|p| p.recibido.is_some()).cloned().unwrap();
    assert_eq!(pedido.recibido.as_deref(), Some(&b"clave\nSELECT 1;\n"[..]));
    assert!(!pedido.comando.contains("clave\n"));
}

#[test]
fn importar_fallido_elimina_la_base_creada() {
    let (_carpeta, origen) = temporal("v.sql", b"CREATE TABLA;\n");
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]).con(IMPORTAR, &[mal("ERROR 1064 (42000) at line 1: You have an error", 1)]);
    let error = importar_en(&doble, &origen, None).unwrap_err();
    assert_eq!(
        error,
        ErrorMotor::Bd(
            "No se pudo importar el archivo.\n\nERROR 1064 (42000) at line 1: You have an error\n\nLa base de datos que se había \
             creado para la importación se eliminó, para no dejarla a medio cargar."
                .to_owned()
        )
    );
    let ultimo = doble.pedidos.borrow().last().cloned().unwrap();
    assert_eq!(ultimo.entrada.as_deref(), Some("DROP DATABASE `nueva`;"));
}

#[test]
fn importar_cancelado_elimina_la_base_y_lo_dice() {
    let (_carpeta, origen) = temporal("v.sql", &b"INSERT INTO a VALUES (1);\n".repeat(20_000));
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    let cancelacion = Cancelacion::nueva();
    let copia = cancelacion.clone();
    // Se cancela cuando ya se está mandando el volcado.
    let error = importar(&doble, &mysql(), &origen, "nueva", Some(&cancelacion), &mut |etapa, _| {
        if etapa == Etapa::Importando {
            copia.cancelar();
        }
    })
    .unwrap_err();
    assert_eq!(
        error,
        ErrorMotor::Cancelada("La importación se canceló. La base de datos que se había creado se eliminó.".to_owned())
    );
    let ultimo = doble.pedidos.borrow().last().cloned().unwrap();
    assert_eq!(ultimo.entrada.as_deref(), Some("DROP DATABASE `nueva`;"));
}

#[test]
fn importar_cancelado_mientras_revisa_no_crea_nada() {
    let (_carpeta, origen) = temporal("v.sql", b"SELECT 1;\n");
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    let cancelacion = Cancelacion::nueva();
    cancelacion.cancelar();
    let error = importar_en(&doble, &origen, Some(&cancelacion)).unwrap_err();
    assert_eq!(error, ErrorMotor::Cancelada("La importación se canceló.".to_owned()));
    assert!(doble.pedidos.borrow().iter().all(|p| !p.entrada.as_deref().unwrap_or_default().contains("CREATE DATABASE")));
}

#[test]
fn importar_sin_conexion_no_intenta_eliminar() {
    let (_carpeta, origen) = temporal("v.sql", b"SELECT 1;\n");
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]).con(IMPORTAR, &[ResultadoComando::nuevo("", "", -1)]);
    let doble = DobleCortado(doble);
    let error = importar(&doble, &mysql(), &origen, "nueva", None, &mut |_, _| {}).unwrap_err();
    assert_eq!(error, ErrorMotor::Operacion(ErrorOperacion::Remoto(ErrorRemoto::ConexionPerdida)));
    assert!(doble.0.pedidos.borrow().iter().all(|p| !p.entrada.as_deref().unwrap_or_default().contains("DROP")));
}

#[test]
fn importar_gz_descomprime() {
    let (_carpeta, origen) = temporal("v.sql.gz", &gz(b"CREATE TABLE a (id INT);\n"));
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    importar_en(&doble, &origen, None).unwrap();
    assert_eq!(doble.pedido(IMPORTAR).recibido.as_deref(), Some(&b"CREATE TABLE a (id INT);\n"[..]));
}

#[test]
fn importar_gz_que_cambia_de_base_se_rechaza() {
    let (_carpeta, origen) = temporal("v.sql.gz", &gz(b"CREATE DATABASE x;\n"));
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    assert!(matches!(importar_en(&doble, &origen, None), Err(ErrorMotor::Bd(texto)) if texto.contains("en la línea 1")));
}

#[test]
fn importar_gz_roto_se_rechaza_sin_crear_nada() {
    let mut datos = gz(&b"CREATE TABLE a (id INT);\n".repeat(500));
    datos.truncate(datos.len() / 2);
    let (_carpeta, origen) = temporal("v.sql.gz", &datos);
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    let error = importar_en(&doble, &origen, None).unwrap_err();
    assert!(matches!(&error, ErrorMotor::Bd(texto) if texto.starts_with("No se pudo leer el archivo")), "{error:?}");
    assert!(doble.pedidos.borrow().iter().all(|p| !p.entrada.as_deref().unwrap_or_default().contains("CREATE DATABASE")));
}

#[test]
fn importar_un_gz_sin_nada_dentro_no_crea_una_base_vacia() {
    for datos in [gz(b""), gz(b"\n  \r\n"), b" \n\n".to_vec()] {
        let (_carpeta, origen) = temporal("v.sql.gz", &datos);
        let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
        assert_eq!(importar_en(&doble, &origen, None), Err(ErrorMotor::Validacion("El archivo está vacío.".to_owned())));
        assert!(doble.pedidos.borrow().iter().all(|p| !p.entrada.as_deref().unwrap_or_default().contains("CREATE DATABASE")));
    }
}

#[test]
fn si_la_base_a_medio_cargar_no_se_puede_eliminar_se_dice() {
    let (_carpeta, origen) = temporal("v.sql", b"CREATE TABLA;\n");
    // Responde a la lista de bases y a crear la nueva, pero no a eliminarla.
    let doble = Doble::nuevo()
        .con(CLIENTE, &[bien(""), bien(""), mal("ERROR 1010 (HY000): Error dropping database", 1)])
        .con(IMPORTAR, &[mal("ERROR 1064 (42000) at line 1: You have an error", 1)]);
    let error = importar_en(&doble, &origen, None).unwrap_err();
    let ErrorMotor::Bd(texto) = error else { panic!("{error:?}") };
    assert!(
        texto.ends_with("La base de datos «nueva» que se había creado para la importación no se pudo eliminar y quedó a medio cargar: elimínela desde la lista."),
        "{texto}"
    );
}

#[test]
fn importar_archivo_vacio() {
    let (_carpeta, origen) = temporal("v.sql", b"");
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    assert_eq!(importar_en(&doble, &origen, None), Err(ErrorMotor::Validacion("El archivo está vacío.".to_owned())));
    assert!(doble.pedidos.borrow().is_empty());
}

#[test]
fn crear_usuario_no_pone_la_clave_en_el_comando() {
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    let clave = Zeroizing::new("a'b\\c".to_owned());
    crear_usuario(&doble, &mysql(), "ana", Some("localhost"), &clave, &clave).unwrap();
    let pedidos = doble.pedidos.borrow();
    assert!(pedidos.iter().all(|p| !p.comando.contains("a'b")));
    assert_eq!(pedidos.last().unwrap().entrada.as_deref(), Some("CREATE USER 'ana'@'localhost' IDENTIFIED BY 'a''b\\\\c';"));
}

#[test]
fn aplicar_privilegios_parte_de_lo_que_el_usuario_tiene_ahora() {
    let usuario = Usuario { nombre: "ana".to_owned(), host: Some("localhost".to_owned()), etiqueta: "ana@localhost".to_owned() };
    let usuarios = "[\"ana\", \"localhost\"]\n";
    let doble = Doble::nuevo().con(CLIENTE, &[bien(usuarios), bien("[\"SELECT\", \"tienda\"]\n"), bien("")]);
    let marcados: BTreeSet<String> = ["SELECT".to_owned(), "INSERT".to_owned()].into();
    assert_eq!(aplicar_privilegios(&doble, &mysql(), "tienda", &usuario, &marcados), Ok(true));
    let sql = doble.pedidos.borrow().last().cloned().unwrap().entrada.unwrap();
    assert!(sql.contains("GRANT INSERT ON `tienda`.* TO 'ana'@'localhost'"), "{sql}");
    assert!(!sql.contains("SELECT"), "{sql}");

    let doble = Doble::nuevo().con(CLIENTE, &[bien(usuarios), bien("[\"SELECT\", \"tienda\"]\n")]);
    let marcados: BTreeSet<String> = ["SELECT".to_owned()].into();
    assert_eq!(aplicar_privilegios(&doble, &mysql(), "tienda", &usuario, &marcados), Ok(false));
    assert_eq!(doble.pedidos.borrow().len(), 2);
}

#[test]
fn privilegios_de_un_usuario_que_ya_no_esta() {
    let usuario = Usuario { nombre: "ana".to_owned(), host: Some("localhost".to_owned()), etiqueta: "ana@localhost".to_owned() };
    let doble = Doble::nuevo().con(CLIENTE, &[bien("")]);
    assert_eq!(
        privilegios(&doble, &mysql(), "tienda", &usuario),
        Err(ErrorMotor::Operacion(ErrorOperacion::NoExiste("Ese usuario ya no existe.".to_owned())))
    );
}

#[test]
fn iniciar_dice_por_que_no_pudo() {
    let doble = Doble::nuevo().con(&mysql().motor.cmd_iniciar()[..20], &[mal("No se pudo iniciar el servicio. Revise systemctl status mariadb (o mysql).", 1)]);
    assert_eq!(
        iniciar(&doble, &mysql().motor),
        Err(ErrorMotor::Bd("No se pudo iniciar el servicio. Revise systemctl status mariadb (o mysql).".to_owned()))
    );
}

/// Un servidor que se corta al mandar datos.
struct DobleCortado(Doble);

impl Remoto for DobleCortado {
    fn correr(&self, comando: &str, como_root: bool, entrada: Option<&str>, tiempo: u64) -> Result<ResultadoComando, ErrorRemoto> {
        self.0.correr(comando, como_root, entrada, tiempo)
    }
    fn correr_en_vivo(&self, comando: &str, como_root: bool, tiempo: u64, al_llegar: &mut dyn FnMut(&str)) -> Result<ResultadoComando, ErrorRemoto> {
        self.0.correr_en_vivo(comando, como_root, tiempo, al_llegar)
    }
    fn correr_seguido(
        &self,
        comando: &str,
        como_root: bool,
        entrada: Option<&str>,
        tiempo: u64,
        cancelacion: Option<&Cancelacion>,
        al_llegar: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        self.0.correr_seguido(comando, como_root, entrada, tiempo, cancelacion, al_llegar)
    }
    fn correr_binario(
        &self,
        _: &str,
        _: bool,
        _: Option<&mut dyn std::io::Read>,
        _: Option<&mut dyn std::io::Write>,
        _: Option<&Cancelacion>,
        _: &mut dyn FnMut(u64),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        Err(ErrorRemoto::ConexionPerdida)
    }
    fn exigir_root(&self) -> Result<(), ErrorRemoto> {
        self.0.exigir_root()
    }
    fn es_root(&self) -> bool {
        self.0.es_root()
    }
    fn nombre_contenedor(&self) -> Option<String> {
        self.0.nombre_contenedor()
    }
}
