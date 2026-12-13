use std::collections::BTreeMap;

use nucleo::compose::esquema::{self, Campo, Fuente};
use nucleo::compose::formulario::{Crudo, SIN_ESPECIFICAR, buscar_campo};
use nucleo::contenedores::Sugerencias;

use super::*;

fn mapa(pares: &[(&str, Crudo)]) -> Crudo {
    Crudo::Mapa(pares.iter().map(|(clave, valor)| (clave.to_string(), valor.clone())).collect::<BTreeMap<_, _>>())
}

fn texto(valor: &str) -> Crudo {
    Crudo::Texto(valor.to_string())
}

fn con_nombre(nombre: &str) -> Crudo {
    mapa(&[("_nombre", texto(nombre))])
}

fn proyecto() -> Crudo {
    mapa(&[
        ("name", texto("tienda")),
        ("services", Crudo::Elementos(vec![con_nombre("web"), con_nombre(" db "), con_nombre("")])),
        ("networks", Crudo::Elementos(vec![con_nombre("interna")])),
        ("volumes", Crudo::Elementos(vec![con_nombre("datos")])),
        ("secrets", Crudo::Elementos(vec![con_nombre("clave")])),
        ("configs", Crudo::Elementos(vec![con_nombre("ajustes")])),
    ])
}

fn servicios() -> &'static Campo {
    buscar_campo(std::slice::from_ref(esquema::proyecto()), "services").expect("está en el esquema")
}

fn servidor() -> Sugerencias {
    Sugerencias { imagenes: vec!["nginx:1.27".into()], redes: vec!["bridge".into(), "proxy".into()], volumenes: vec!["pg".into()] }
}

#[test]
fn las_fuentes_salen_del_proyecto_y_del_servidor() {
    let (raiz, servidor) = (proyecto(), servidor());
    let de = |fuente, actual| opciones_fuente(fuente, &raiz, &servidor, actual);
    assert_eq!(de(Fuente::Servicios, None), ["web", "db"]);
    assert_eq!(de(Fuente::Servicios, Some("web")), ["db"]);
    assert_eq!(de(Fuente::Redes, None), ["interna", "default"]);
    assert_eq!(de(Fuente::Volumenes, None), ["datos"]);
    assert_eq!(de(Fuente::Secretos, None), ["clave"]);
    assert_eq!(de(Fuente::Configs, None), ["ajustes"]);
    assert_eq!(de(Fuente::ModosRed, Some("db")), ["bridge", "host", "none", "service:web"]);
    assert_eq!(de(Fuente::RedesServidor, None), ["bridge", "proxy"]);
    assert_eq!(de(Fuente::VolumenesServidor, None), ["pg"]);
}

#[test]
fn una_red_llamada_default_no_se_repite() {
    let raiz = mapa(&[("networks", Crudo::Elementos(vec![con_nombre("default")]))]);
    assert_eq!(opciones_fuente(Fuente::Redes, &raiz, &Sugerencias::default(), None), ["default"]);
}

#[test]
fn sin_repetir_conserva_el_orden() {
    let (a, b) = (vec!["x".to_string(), "y".to_string()], vec!["y".to_string(), "z".to_string(), "".to_string()]);
    assert_eq!(sin_repetir(&[&a, &b]), ["x", "y", "z", ""]);
}

#[test]
fn la_copia_lleva_un_nombre_que_no_esta() {
    let existentes = ["web".to_string(), "web-copia".to_string(), "web-copia2".to_string()];
    assert_eq!(nombre_copia(" web ", &existentes[..1]), "web-copia");
    assert_eq!(nombre_copia("web", &existentes[..2]), "web-copia2");
    assert_eq!(nombre_copia("web", &existentes), "web-copia3");
}

#[test]
fn al_duplicar_solo_cambia_el_nombre() {
    let original = mapa(&[("_nombre", texto("web")), ("restart", texto("always"))]);
    let copia = duplicado(&original, &["web".to_string()]);
    assert_eq!(copia, mapa(&[("_nombre", texto("web-copia")), ("restart", texto("always"))]));
    // Un elemento sin nombre se copia tal cual.
    let puerto = mapa(&[("target", texto("80"))]);
    assert_eq!(duplicado(&puerto, &[]), puerto);
}

#[test]
fn la_fila_y_el_nombre_salen_del_crudo() {
    let servicios = servicios();
    let servicio = mapa(&[
        ("_nombre", texto("web")),
        ("image", mapa(&[("nombre", texto("nginx")), ("version", texto("1.27"))])),
        ("restart", texto("always")),
    ]);
    assert_eq!(fila(servicios, &servicio), ["web", "nginx:1.27", "", "always"]);
    assert_eq!(nombres(servicios, &[servicio, con_nombre("db")]), ["web", "db"]);
}

#[test]
fn las_opciones_de_una_lista_cerrada() {
    let opciones = vec!["no".to_string(), "always".to_string()];
    assert_eq!(opciones_lista(&opciones, "", false), [("", SIN_ESPECIFICAR), ("no", "no"), ("always", "always")].map(par));
    assert_eq!(opciones_lista(&opciones, "always", true), [("no", "no"), ("always", "always")].map(par));
    // Lo elegido antes sigue aunque ya no esté entre las opciones.
    assert_eq!(opciones_lista(&opciones, "otra", true), [("no", "no"), ("always", "always"), ("otra", "otra")].map(par));
}

fn par((valor, texto): (&str, &str)) -> (String, String) {
    (valor.to_string(), texto.to_string())
}

#[test]
fn la_imagen_de_la_que_se_piden_versiones() {
    assert_eq!(imagen_para_versiones(" nginx:1.27 "), Some("nginx".to_string()));
    assert_eq!(imagen_para_versiones("registro:5000/app"), Some("registro:5000/app".to_string()));
    assert_eq!(imagen_para_versiones("  "), None);
}

#[test]
fn la_version_que_se_propone() {
    let lista = |textos: &[&str]| textos.iter().map(|t| t.to_string()).collect::<Vec<_>>();
    assert_eq!(version_propuesta(&lista(&["1.27", "latest"])), Some("latest"));
    assert_eq!(version_propuesta(&lista(&["1.27", "1.26"])), Some("1.27"));
    assert_eq!(version_propuesta(&[]), None);
}

fn proyecto_valido() -> Crudo {
    let servicio = mapa(&[("_nombre", texto("web")), ("image", mapa(&[("nombre", texto("nginx")), ("version", texto("1.27"))]))]);
    mapa(&[("name", texto("tienda")), ("services", Crudo::Elementos(vec![servicio]))])
}

#[test]
fn un_proyecto_completo_da_su_yaml() {
    let yaml = comprobar(&proyecto_valido()).expect("vale");
    assert_eq!(yaml, "name: \"tienda\"\nservices:\n  web:\n    image: \"nginx:1.27\"\n");
    assert_eq!(vista_previa(&proyecto_valido()), yaml);
    assert_eq!(nombre_proyecto(&proyecto_valido()), "tienda");
}

#[test]
fn sin_nombre_se_rechaza_y_se_sabe_donde() {
    let mut crudo = proyecto_valido();
    crudo.poner("name", texto(""));
    let Err(Rechazo::Campo(error)) = comprobar(&crudo) else { panic!("debía rechazarse") };
    assert_eq!(error.mensaje, "Nombre del proyecto: es obligatorio.");
    assert_eq!(error.ruta, ["", "name"]);
    assert_eq!(texto_rechazo(&Rechazo::Campo(error)), ("Revise los datos", "Nombre del proyecto: es obligatorio.".to_string()));
}

#[test]
fn los_errores_del_proyecto_se_listan() {
    let rechazo = Rechazo::Proyecto(vec!["Uno.".into(), "Dos.".into()]);
    assert_eq!(
        texto_rechazo(&rechazo),
        ("Revise el proyecto", "Hay que corregir lo siguiente antes de guardar:\n\n• Uno.\n• Dos.".to_string())
    );
}
