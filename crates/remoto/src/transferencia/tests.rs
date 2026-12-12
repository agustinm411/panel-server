//! Bajada de carpetas con enlaces simbólicos y subida de carpetas, con un
//! SFTP en memoria.

use std::collections::HashSet;
use std::path::Path;

use super::*;
use crate::sftp::memoria::{EnMemoria, Nodo};

fn archivo(texto: &str) -> Nodo {
    Nodo::Archivo(texto.as_bytes().to_vec())
}

fn enlace(destino: &str) -> Nodo {
    Nodo::Enlace(destino.to_owned())
}

fn arbol(extra: &[(&str, Nodo)]) -> EnMemoria {
    let sftp = EnMemoria::con(&[
        ("/srv", Nodo::Carpeta),
        ("/srv/app", Nodo::Carpeta),
        ("/srv/app/a.txt", archivo("a")),
        ("/srv/datos", Nodo::Carpeta),
        ("/srv/datos/b.txt", archivo("b")),
    ]);
    for (nombre, nodo) in extra {
        sftp.poner(&format!("/srv/app/{nombre}"), nodo.clone());
    }
    sftp
}

fn archivos_en(carpeta: &Path) -> Vec<String> {
    fn recorrer(base: &Path, carpeta: &Path, lista: &mut Vec<String>) {
        for entrada in std::fs::read_dir(carpeta).unwrap() {
            let ruta = entrada.unwrap().path();
            if ruta.is_dir() {
                recorrer(base, &ruta, lista);
            } else {
                lista.push(ruta.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut lista = Vec::new();
    recorrer(carpeta, carpeta, &mut lista);
    lista.sort();
    lista
}

fn bajar_de(sftp: &EnMemoria, rutas: &[&str]) -> Result<(Vec<String>, Vec<String>), ErrorSftp> {
    let local = tempfile::tempdir().unwrap();
    let rutas: Vec<String> = rutas.iter().map(|r| (*r).to_owned()).collect();
    let mut nada = |_: u64, _: u64, _: &str| {};
    let omitidos = descargar(sftp, &rutas, local.path(), None, &mut Progreso::nuevo(0, &mut nada))?;
    Ok((archivos_en(local.path()), omitidos))
}

fn bajar(sftp: &EnMemoria) -> (Vec<String>, Vec<String>) {
    bajar_de(sftp, &["/srv/app"]).unwrap()
}

#[test]
fn enlace_a_archivo() {
    let (archivos, omitidos) = bajar(&arbol(&[("enlace", enlace("/srv/app/a.txt"))]));
    assert_eq!(archivos, ["app/a.txt", "app/enlace"]);
    assert!(omitidos.is_empty());
}

#[test]
fn enlace_a_carpeta_se_sigue() {
    let (archivos, omitidos) = bajar(&arbol(&[("datos", enlace("/srv/datos"))]));
    assert_eq!(archivos, ["app/a.txt", "app/datos/b.txt"]);
    assert!(omitidos.is_empty());
}

#[test]
fn enlace_relativo_a_carpeta() {
    let (archivos, _) = bajar(&arbol(&[("datos", enlace("../datos"))]));
    assert!(archivos.contains(&"app/datos/b.txt".to_owned()));
}

#[test]
fn dos_enlaces_a_la_misma_carpeta_no_son_bucle() {
    let (archivos, omitidos) = bajar(&arbol(&[("uno", enlace("/srv/datos")), ("dos", enlace("/srv/datos"))]));
    assert_eq!(archivos, ["app/a.txt", "app/dos/b.txt", "app/uno/b.txt"]);
    assert!(omitidos.is_empty());
}

#[test]
fn enlace_roto_se_omite() {
    let (archivos, omitidos) = bajar(&arbol(&[("roto", enlace("/srv/no_existe"))]));
    assert_eq!(archivos, ["app/a.txt"]);
    assert_eq!(omitidos, ["/srv/app/roto: el enlace no lleva a nada"]);
}

#[test]
fn enlace_a_si_mismo_se_omite() {
    let (archivos, omitidos) = bajar(&arbol(&[("yo", enlace("/srv/app/yo"))]));
    assert_eq!(archivos, ["app/a.txt"]);
    assert_eq!(omitidos.len(), 1);
}

#[test]
fn enlace_a_la_carpeta_padre_es_bucle() {
    let (archivos, omitidos) = bajar(&arbol(&[("arriba", enlace("/srv/app"))]));
    assert_eq!(archivos, ["app/a.txt"]);
    assert!(omitidos[0].contains("bucle"));
}

#[test]
fn bucle_a_traves_de_otra_carpeta() {
    let sftp = arbol(&[("datos", enlace("/srv/datos"))]);
    sftp.poner("/srv/datos/vuelta", enlace("/srv/app"));
    let (archivos, omitidos) = bajar(&sftp);
    assert_eq!(archivos, ["app/a.txt", "app/datos/b.txt"]);
    assert_eq!(omitidos, ["/srv/app/datos/vuelta: el enlace forma un bucle"]);
}

#[test]
fn carpeta_elegida_que_es_enlace() {
    let sftp = arbol(&[("arriba", enlace("/srv/app"))]);
    sftp.poner("/srv/atajo", enlace("/srv/app"));
    let (archivos, omitidos) = bajar_de(&sftp, &["/srv/atajo"]).unwrap();
    assert_eq!(archivos, ["atajo/a.txt"]);
    assert!(omitidos[0].contains("bucle"));
}

#[test]
fn sin_permiso_no_se_omite() {
    // Que falte permiso no es un enlace roto: tiene que llegar a quien
    // llama para que ofrezca reintentar como root.
    let sftp = arbol(&[("datos", enlace("/srv/datos"))]).sin_permiso(&["/srv/datos"]);
    assert!(matches!(bajar_de(&sftp, &["/srv/app"]), Err(ErrorSftp::SinPermiso(_))));
}

#[test]
fn un_archivo_suelto_y_una_carpeta_vacia() {
    let sftp = arbol(&[("vacia", Nodo::Carpeta)]);
    let local = tempfile::tempdir().unwrap();
    let mut avances = Vec::new();
    let mut informar = |hechos: u64, total: u64, actual: &str| avances.push((hechos, total, actual.to_owned()));
    let rutas = ["/srv/datos/b.txt".to_owned(), "/srv/app/".to_owned()];
    let omitidos = descargar(&sftp, &rutas, local.path(), None, &mut Progreso::nuevo(2, &mut informar)).unwrap();
    assert!(omitidos.is_empty());
    assert_eq!(archivos_en(local.path()), ["app/a.txt", "b.txt"]);
    assert!(local.path().join("app/vacia").is_dir());
    assert_eq!(avances.first(), Some(&(0, 2, "b.txt".to_owned())));
    assert_eq!(avances.last(), Some(&(2, 2, "a.txt".to_owned())));
}

#[test]
fn un_nombre_que_el_disco_local_no_admite_se_omite() {
    let sftp = arbol(&[]);
    sftp.poner("/srv/app/..", archivo("x"));
    let (archivos, omitidos) = bajar(&sftp);
    assert_eq!(archivos, ["app/a.txt"]);
    assert_eq!(omitidos, ["/srv/app/..: el nombre no sirve en este equipo"]);
    let (archivos, omitidos) = bajar_de(&sftp, &["/"]).unwrap();
    assert!(archivos.is_empty());
    assert_eq!(omitidos, ["/: el nombre no sirve en este equipo"]);
}

#[test]
fn nombres_seguros() {
    for malo in ["", ".", "..", "a/b", "a\0b"] {
        assert!(nombre_seguro(malo, false).is_err(), "{malo:?}");
    }
    for bueno in ["a", ".oculto", "a:b", "CON", "con espacio", "ñ?"] {
        assert_eq!(nombre_seguro(bueno, false), Ok(()), "{bueno:?}");
    }
    for malo in ["a:b", "a\\b", "x?", "x*", "a<b", "a|b", "a\"b", "CON", "con.txt", "LPT1", "nul", "punto.", "espacio ", "a\tb"] {
        assert!(nombre_seguro(malo, true).is_err(), "{malo:?}");
    }
    assert_eq!(nombre_seguro("consola.txt", true), Ok(()));
}

#[test]
fn una_bajada_cancelada_se_corta() {
    let cancelacion = Cancelacion::nueva();
    let mut sftp = arbol(&[("b.txt", archivo("b")), ("c.txt", archivo("c"))]);
    sftp.cancelar_tras = Some((1, cancelacion.clone()));
    let local = tempfile::tempdir().unwrap();
    let mut nada = |_: u64, _: u64, _: &str| {};
    let resultado =
        descargar(&sftp, &["/srv/app".to_owned()], local.path(), Some(&cancelacion), &mut Progreso::nuevo(0, &mut nada));
    assert_eq!(resultado, Err(ErrorSftp::Cancelada));
    assert_eq!(archivos_en(local.path()), ["app/a.txt"]);
}

// --- Subida ------------------------------------------------------------------------

fn partes(lista: &[&str]) -> Vec<String> {
    lista.iter().map(|p| (*p).to_owned()).collect()
}

#[test]
fn crea_cada_nivel_y_devuelve_la_ruta() {
    let sftp = EnMemoria::con(&[("/d", Nodo::Carpeta)]);
    let ruta = asegurar_carpeta(&sftp, "/d", &partes(&["a", "b", "c"]), &mut HashSet::new()).unwrap();
    assert_eq!(ruta, "/d/a/b/c");
    assert_eq!(*sftp.creadas.borrow(), ["/d/a", "/d/a/b", "/d/a/b/c"]);
}

#[test]
fn sin_partes_es_el_destino() {
    let sftp = EnMemoria::con(&[("/d", Nodo::Carpeta)]);
    assert_eq!(asegurar_carpeta(&sftp, "/d", &[], &mut HashSet::new()).unwrap(), "/d");
    assert!(sftp.creadas.borrow().is_empty());
}

#[test]
fn no_repite_las_que_ya_creo() {
    let sftp = EnMemoria::con(&[("/d", Nodo::Carpeta)]);
    let mut creadas = HashSet::new();
    asegurar_carpeta(&sftp, "/d", &partes(&["a"]), &mut creadas).unwrap();
    asegurar_carpeta(&sftp, "/d", &partes(&["a", "vacia"]), &mut creadas).unwrap();
    asegurar_carpeta(&sftp, "/d", &partes(&["a", "b"]), &mut creadas).unwrap();
    assert_eq!(*sftp.creadas.borrow(), ["/d/a", "/d/a/vacia", "/d/a/b"]);
}

#[test]
fn la_que_ya_existe_en_el_servidor_no_falla() {
    let sftp = EnMemoria::con(&[("/d", Nodo::Carpeta), ("/d/a", Nodo::Carpeta)]);
    asegurar_carpeta(&sftp, "/d", &partes(&["a", "b"]), &mut HashSet::new()).unwrap();
    assert_eq!(*sftp.creadas.borrow(), ["/d/a", "/d/a/b"]);
}

#[test]
fn sin_permiso_sale_el_error_del_mkdir() {
    let sftp = EnMemoria::con(&[("/d", Nodo::Carpeta)]).sin_permiso(&["/d/a"]);
    let error = asegurar_carpeta(&sftp, "/d", &partes(&["a", "b"]), &mut HashSet::new()).unwrap_err();
    assert!(matches!(error, ErrorSftp::SinPermiso(_)));
}

#[test]
fn si_hay_un_archivo_con_ese_nombre_se_dice() {
    let sftp = EnMemoria::con(&[("/d", Nodo::Carpeta), ("/d/a", archivo("x"))]);
    assert_eq!(crear_carpeta(&sftp, "/d/a"), Err(ErrorSftp::Otro("/d/a existe y no es una carpeta".into())));
}

/// Una carpeta local: fotos/{a.jpg, 2024/{b.jpg, vacia/}}.
fn carpeta_local() -> tempfile::TempDir {
    let base = tempfile::tempdir().unwrap();
    let fotos = base.path().join("fotos");
    std::fs::create_dir_all(fotos.join("2024/vacia")).unwrap();
    std::fs::write(fotos.join("a.jpg"), b"aaaa").unwrap();
    std::fs::write(fotos.join("2024/b.jpg"), b"bb").unwrap();
    base
}

#[test]
fn el_plan_de_una_carpeta_incluye_las_vacias() {
    let base = carpeta_local();
    let plan = plan_de_carpeta(&base.path().join("fotos"));
    let relativas: Vec<String> = plan.archivos.iter().map(|a| a.partes.join("/")).collect();
    assert_eq!(relativas, ["fotos/2024/b.jpg", "fotos/a.jpg"]);
    let carpetas: Vec<String> = plan.carpetas.iter().map(|c| c.join("/")).collect();
    assert_eq!(carpetas, ["fotos", "fotos/2024", "fotos/2024/vacia"]);
    assert_eq!(plan.total, 6);
    assert!(plan.omitidos.is_empty());
    assert_eq!(plan.primer_nivel(), ["fotos"]);
}

#[test]
fn el_plan_de_archivos_sueltos() {
    let base = carpeta_local();
    let plan = plan_de_archivos(&[base.path().join("fotos/a.jpg"), base.path().join("no-esta.txt")]);
    assert_eq!(plan.archivos.len(), 1);
    assert_eq!(plan.archivos[0].partes, ["a.jpg"]);
    assert_eq!(plan.total, 4);
    assert_eq!(plan.omitidos.len(), 1);
    assert!(plan.omitidos[0].starts_with("no-esta.txt: "), "{:?}", plan.omitidos);
    assert_eq!(plan.primer_nivel(), ["a.jpg"]);
}

#[test]
fn sube_una_carpeta_entera_con_avance() {
    let base = carpeta_local();
    let plan = plan_de_carpeta(&base.path().join("fotos"));
    let sftp = EnMemoria::con(&[("/d", Nodo::Carpeta)]);
    let mut avances = Vec::new();
    let mut informar = |hechos: u64, total: u64, actual: &str| avances.push((hechos, total, actual.to_owned()));
    let omitidos = subir(&sftp, &plan, "/d", None, &mut Progreso::nuevo(plan.total, &mut informar)).unwrap();
    assert!(omitidos.is_empty());
    assert_eq!(sftp.contenido("/d/fotos/a.jpg").unwrap(), b"aaaa");
    assert_eq!(sftp.contenido("/d/fotos/2024/b.jpg").unwrap(), b"bb");
    assert_eq!(sftp.arbol.borrow().get("/d/fotos/2024/vacia"), Some(&Nodo::Carpeta));
    assert_eq!(avances.first(), Some(&(0, 6, "b.jpg".to_owned())));
    assert_eq!(avances.last(), Some(&(6, 6, "a.jpg".to_owned())));
}

#[test]
fn un_archivo_local_que_dejo_de_leerse_se_omite_y_sigue() {
    let base = carpeta_local();
    let plan = plan_de_carpeta(&base.path().join("fotos"));
    std::fs::remove_file(base.path().join("fotos/2024/b.jpg")).unwrap();
    let sftp = EnMemoria::con(&[("/d", Nodo::Carpeta)]);
    let mut nada = |_: u64, _: u64, _: &str| {};
    let omitidos = subir(&sftp, &plan, "/d", None, &mut Progreso::nuevo(plan.total, &mut nada)).unwrap();
    assert_eq!(omitidos.len(), 1);
    assert!(omitidos[0].starts_with("fotos/2024/b.jpg: "), "{omitidos:?}");
    assert_eq!(sftp.contenido("/d/fotos/a.jpg").unwrap(), b"aaaa");
}

#[test]
fn una_subida_cancelada_se_corta() {
    let base = carpeta_local();
    let plan = plan_de_carpeta(&base.path().join("fotos"));
    let cancelacion = Cancelacion::nueva();
    let mut sftp = EnMemoria::con(&[("/d", Nodo::Carpeta)]);
    sftp.cancelar_tras = Some((1, cancelacion.clone()));
    let mut nada = |_: u64, _: u64, _: &str| {};
    let resultado = subir(&sftp, &plan, "/d", Some(&cancelacion), &mut Progreso::nuevo(plan.total, &mut nada));
    assert_eq!(resultado, Err(ErrorSftp::Cancelada));
    assert!(sftp.contenido("/d/fotos/a.jpg").is_none());
}

#[test]
fn lo_que_no_es_archivo_ni_carpeta_se_omite() {
    let (archivos, omitidos) = bajar(&arbol(&[("cola", Nodo::Especial), ("a_cola", enlace("/srv/app/cola"))]));
    assert_eq!(archivos, ["app/a.txt"]);
    assert_eq!(
        omitidos,
        ["/srv/app/a_cola: no es un archivo ni una carpeta", "/srv/app/cola: no es un archivo ni una carpeta"]
    );
}

#[test]
fn un_especial_elegido_directamente_tambien_se_omite() {
    let sftp = arbol(&[("cola", Nodo::Especial)]);
    let (archivos, omitidos) = bajar_de(&sftp, &["/srv/app/cola"]).unwrap();
    assert!(archivos.is_empty());
    assert_eq!(omitidos, ["/srv/app/cola: no es un archivo ni una carpeta"]);
}
