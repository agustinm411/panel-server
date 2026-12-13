use nucleo::bd::filas::{Campo as CampoFila, Modo};
use nucleo::bd::tablas::Formulario;
use nucleo::bd::{Clase, Motor, Pred};

use super::*;
use crate::ventana::teclas_repetidas;

fn motor(clase: Clase) -> Motor {
    Motor { clase, cliente: "x".to_owned(), activo: true, nombre: "PostgreSQL".to_owned(), version: "16".to_owned(), es_mariadb: false }
}

#[test]
fn las_teclas_de_acceso_no_se_repiten_en_ningun_dialogo() {
    let dialogos: [&[&str]; 6] = [
        &[R_NOMBRE, R_CODIFICACION, R_SQL, R_CREAR],
        &[R_FORMATO, R_CONTENIDO, R_EXPORTAR],
        &[R_ARCHIVO, R_EXAMINAR, R_BASE_NUEVA, R_IMPORTAR],
        &[R_NOMBRE, R_TIPO, R_PRED, R_VALOR, R_NULO, R_CLAVE_PRIMARIA, R_AUTO, R_ACEPTAR],
        &[R_TABLA, R_COLUMNAS, R_AGREGAR, R_MODIFICAR, R_QUITAR, R_SUBIR, R_BAJAR, R_SQL, R_CREAR_TABLA],
        &[R_USUARIO, R_HOST, R_CLAVE, R_CONFIRMAR, R_CREAR],
    ];
    for rotulos in dialogos {
        assert_eq!(teclas_repetidas(rotulos), Vec::<char>::new(), "{rotulos:?}");
    }
}

#[test]
fn texto_de_una_codificacion() {
    assert_eq!(texto_codificacion("utf8mb4", "UTF-8 Unicode"), "utf8mb4 (UTF-8 Unicode)");
    assert_eq!(texto_codificacion("utf8mb4", "utf8mb4 - UTF-8 Unicode"), "utf8mb4 - UTF-8 Unicode");
    assert_eq!(texto_codificacion("UTF8", ""), "UTF8");
    assert_eq!(texto_codificacion("UTF8", "UTF8"), "UTF8");
}

#[test]
fn resumen_de_una_columna() {
    let id = columna_id(&motor(Clase::PostgreSql));
    assert_eq!(id.nombre, "id");
    assert!(id.clave && id.auto && !id.nulo);
    assert_eq!(resumen_columna(&id), format!("id, {}, clave primaria, autoincremental, no admite nulos", id.tipo));
    let nota = Formulario { nombre: " nota ".to_owned(), tipo: "text".to_owned(), nulo: true, clave: false, auto: false, modo: Pred::Valor, valor: "x".to_owned() };
    assert_eq!(resumen_columna(&nota), "nota, text, admite nulos, predeterminado x");
    assert_eq!(resumen_columna(&Formulario { modo: Pred::Nulo, ..nota }), "nota, text, admite nulos, predeterminado NULL");
}

#[test]
fn rotulos_de_un_campo_de_fila() {
    let campo = CampoFila { nombre: "a&b".to_owned(), tipo: "text".to_owned(), valor: None, largo: false, modos: vec![Modo::Valor], modo: Modo::Valor };
    assert_eq!(rotulo_campo(&campo), "a&&b (text):");
    assert_eq!(rotulo_modo(&campo), "Usar para a&&b:");
}

#[test]
fn textos_fijos() {
    assert_eq!(titulo_usuario(&motor(Clase::PostgreSql)), "Crear usuario de PostgreSQL");
    assert_eq!(FORMATOS[0], "SQL comprimido (.sql.gz)");
    assert_eq!(CONTENIDOS[1], "Solo la estructura (tablas vacías)");
    assert_eq!(PREDETERMINADOS.map(|(modo, _)| modo), [Pred::Ninguno, Pred::Valor, Pred::Nulo, Pred::Expresion]);
    assert_eq!(SIN_ARCHIVO, "Elija el archivo que hay que importar.");
}

#[test]
fn un_campo_que_no_se_toco_vuelve_tal_como_se_leyo() {
    // El control puede devolver otra cosa que lo leído (CRLF que pasa a LF):
    // lo que no se tocó no tiene que contar como cambio.
    let campo = CampoFila {
        nombre: "nota".to_owned(),
        tipo: "text".to_owned(),
        valor: Some("a\r\nb".to_owned()),
        largo: true,
        modos: vec![Modo::Valor, Modo::Nulo],
        modo: Modo::Valor,
    };
    assert_eq!(entrada(&campo, false, Modo::Valor, "a\nb"), (Modo::Valor, "a\r\nb".to_owned()));
    assert_eq!(entrada(&campo, true, Modo::Valor, "a\nb"), (Modo::Valor, "a\nb".to_owned()));
    assert_eq!(entrada(&campo, true, Modo::Nulo, "a\nb"), (Modo::Nulo, "a\nb".to_owned()));
    let nulo = CampoFila { valor: None, modo: Modo::Nulo, ..campo };
    assert_eq!(entrada(&nulo, false, Modo::Valor, ""), (Modo::Nulo, String::new()));
}
