use nucleo::listado::Entrada;

use super::*;
use crate::ventana::teclas_repetidas;

fn entrada(nombre: &str, tipo: &str) -> Entrada {
    Entrada {
        nombre: nombre.to_owned(),
        tipo: tipo.to_owned(),
        destino: tipo.to_owned(),
        modo: 0o644,
        permisos: "-rw-r--r--".to_owned(),
        usuario: "ana".to_owned(),
        grupo: "web".to_owned(),
        tamano: "2048".to_owned(),
        fecha: "2026-11-03 09:15".to_owned(),
    }
}

fn entradas() -> Vec<Entrada> {
    vec![entrada("fotos", "d"), entrada("notas.txt", "f")]
}

fn elegida(modo: Modo, nombre: &str, marcadas: &[&str]) -> Result<Elegido, String> {
    let marcadas: Vec<String> = marcadas.iter().map(|m| (*m).to_owned()).collect();
    ruta_elegida(modo, "/srv/sitio", &entradas(), nombre, &marcadas)
}

fn ruta(texto: &str) -> Result<Elegido, String> {
    Ok(Elegido::Ruta(texto.to_owned()))
}

#[test]
fn elegir_devuelve_el_archivo_de_la_carpeta_abierta() {
    assert_eq!(elegida(Modo::Elegir, " notas.txt ", &[]), ruta("/srv/sitio/notas.txt"));
}

#[test]
fn elegir_exige_un_archivo_que_exista() {
    assert_eq!(elegida(Modo::Elegir, "", &[]), Err("Elija un archivo de la lista.".to_owned()));
    assert_eq!(elegida(Modo::Elegir, "otro.txt", &[]), Err("No existe «otro.txt» en /srv/sitio.".to_owned()));
    assert_eq!(elegida(Modo::Elegir, "fotos", &[]), Err("«fotos» es una carpeta.".to_owned()));
}

#[test]
fn elegir_acepta_una_ruta_escrita_a_mano_sin_comprobarla() {
    assert_eq!(elegida(Modo::Elegir, "/etc/hosts", &[]), ruta("/etc/hosts"));
    assert_eq!(elegida(Modo::Elegir, "sub/a.txt", &[]), ruta("/srv/sitio/sub/a.txt"));
}

#[test]
fn guardar_acepta_un_nombre_nuevo() {
    assert_eq!(elegida(Modo::Guardar, "copia.tar.gz", &[]), ruta("/srv/sitio/copia.tar.gz"));
    assert_eq!(elegida(Modo::Guardar, "notas.txt", &[]), ruta("/srv/sitio/notas.txt"));
}

#[test]
fn guardar_exige_un_nombre_que_no_sea_de_carpeta() {
    assert_eq!(elegida(Modo::Guardar, "  ", &[]), Err("Escriba el nombre del archivo.".to_owned()));
    assert_eq!(elegida(Modo::Guardar, "fotos", &[]), Err("«fotos» es una carpeta.".to_owned()));
}

#[test]
fn elementos_devuelve_las_rutas_marcadas() {
    assert_eq!(
        elegida(Modo::Elementos, "sobra", &["fotos", "notas.txt"]),
        Ok(Elegido::Rutas(vec!["/srv/sitio/fotos".to_owned(), "/srv/sitio/notas.txt".to_owned()]))
    );
}

#[test]
fn elementos_exige_marcar_algo() {
    assert_eq!(elegida(Modo::Elementos, "", &[]), Err("Marque al menos un archivo o carpeta de la lista.".to_owned()));
}

#[test]
fn carpeta_devuelve_la_que_esta_abierta() {
    assert_eq!(elegida(Modo::Carpeta, "", &["fotos"]), ruta("/srv/sitio"));
    assert_eq!(ruta_elegida(Modo::Carpeta, "/", &[], "", &[]), ruta("/"));
}

#[test]
fn sin_carpeta_abierta_no_hay_nada_que_elegir() {
    for modo in [Modo::Elegir, Modo::Guardar, Modo::Elementos, Modo::Carpeta] {
        assert_eq!(ruta_elegida(modo, "", &[], "a", &["a".to_owned()]), Err(SIN_CARPETA.to_owned()));
    }
}

#[test]
fn el_campo_del_nombre_solo_esta_al_elegir_o_guardar() {
    assert_eq!(rotulo_nombre(Modo::Elegir), Some("Arc&hivo elegido:"));
    assert_eq!(rotulo_nombre(Modo::Guardar), Some("&Nombre del archivo:"));
    assert_eq!(rotulo_nombre(Modo::Elementos), None);
    assert_eq!(rotulo_nombre(Modo::Carpeta), None);
}

#[test]
fn la_ayuda_dice_como_se_elige_en_cada_modo() {
    assert!(ayuda(Modo::Elementos).contains("Seleccione en la lista"));
    assert!(ayuda(Modo::Carpeta).starts_with("Se elige la carpeta que está abierta."));
    assert!(ayuda(Modo::Elegir).contains("Intro sobre un archivo"));
    assert!(ayuda(Modo::Guardar).contains("Intro sobre un archivo"));
}

#[test]
fn los_rotulos_del_selector_no_repiten_tecla() {
    for modo in [Modo::Elegir, Modo::Guardar, Modo::Elementos, Modo::Carpeta] {
        let mut rotulos = ROTULOS.to_vec();
        rotulos.extend(rotulo_nombre(modo));
        assert_eq!(teclas_repetidas(&rotulos), Vec::<char>::new());
    }
}

#[test]
fn las_filas_muestran_nombre_tipo_tamano_y_fecha() {
    assert_eq!(celdas(&entrada("notas.txt", "f")), ["notas.txt", "Archivo", "2.0 KB", "2026-11-03 09:15"]);
    assert_eq!(celdas(&entrada("fotos", "d")), ["fotos", "Carpeta", "", "2026-11-03 09:15"]);
}
