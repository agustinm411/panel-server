use super::*;
use crate::compose::Valor::{Decimal, Entero, Lista, Logico};

fn t(texto: &str) -> Valor {
    Valor::texto(texto)
}

fn m(pares: &[(&str, Valor)]) -> Valor {
    Valor::Mapa(pares.iter().map(|(clave, valor)| (clave.to_string(), valor.clone())).collect())
}

#[test]
fn las_cadenas_van_siempre_entre_comillas() {
    let modelo = m(&[("a", t("22:22")), ("b", t("yes")), ("c", t("010")), ("d", Entero(3)), ("e", Decimal(0.5)), ("f", Logico(true))]);
    assert_eq!(a_yaml(&modelo), "a: \"22:22\"\nb: \"yes\"\nc: \"010\"\nd: 3\ne: 0.5\nf: true\n");
}

#[test]
fn escapa_lo_que_romperia_la_cadena() {
    assert_eq!(a_yaml(&m(&[("x", t("di \"hola\" \\ fin\notra\tlínea\u{1}"))])), "x: \"di \\\"hola\\\" \\\\ fin\\notra\\tlínea\\u0001\"\n");
}

#[test]
fn las_claves_raras_o_reservadas_van_entre_comillas() {
    let modelo = m(&[("com.docker/x-y_z", t("1")), ("on", t("1")), ("No", t("1")), ("8080", t("1")), ("con espacio", t("1")), ("", t("1"))]);
    assert_eq!(
        a_yaml(&modelo),
        "com.docker/x-y_z: \"1\"\n\"on\": \"1\"\n\"No\": \"1\"\n\"8080\": \"1\"\n\"con espacio\": \"1\"\n\"\": \"1\"\n"
    );
}

#[test]
fn anida_mapas_y_listas() {
    let modelo = m(&[
        ("name", t("tienda")),
        (
            "services",
            m(&[(
                "web",
                m(&[
                    ("image", t("nginx:1.27")),
                    ("ports", Lista(vec![m(&[("target", Entero(80)), ("published", t("8080"))]), m(&[("target", Entero(443))])])),
                    ("dns", Lista(vec![t("1.1.1.1")])),
                    ("vacio", m(&[])),
                    ("nada", Lista(vec![])),
                    ("mezcla", Lista(vec![m(&[]), Lista(vec![]), Lista(vec![t("a")])])),
                ]),
            )]),
        ),
    ]);
    assert_eq!(
        a_yaml(&modelo),
        "name: \"tienda\"\n\
         services:\n\
         \x20 web:\n\
         \x20   image: \"nginx:1.27\"\n\
         \x20   ports:\n\
         \x20     - target: 80\n\
         \x20       published: \"8080\"\n\
         \x20     - target: 443\n\
         \x20   dns:\n\
         \x20     - \"1.1.1.1\"\n\
         \x20   vacio: {}\n\
         \x20   nada: []\n\
         \x20   mezcla:\n\
         \x20     - {}\n\
         \x20     - []\n\
         \x20     - - \"a\"\n"
    );
}

fn proyecto(servicios: &[(&str, Valor)], resto: &[(&str, Valor)]) -> Valor {
    let mut pares = vec![("services", m(servicios))];
    pares.extend(resto.iter().cloned());
    m(&pares)
}

#[test]
fn un_proyecto_correcto_no_tiene_errores() {
    let modelo = proyecto(
        &[
            ("web", m(&[("image", t("nginx")), ("networks", m(&[("default", m(&[])), ("interna", m(&[]))])), ("depends_on", m(&[("bd", m(&[]))]))])),
            ("bd", m(&[("build", m(&[("context", t("."))])), ("volumes", Lista(vec![m(&[("type", t("volume")), ("source", t("datos")), ("target", t("/var"))])]))])),
        ],
        &[("networks", m(&[("interna", m(&[]))])), ("volumes", m(&[("datos", m(&[]))]))],
    );
    assert_eq!(validar(&modelo), Vec::<String>::new());
}

#[test]
fn hace_falta_al_menos_un_servicio() {
    assert_eq!(validar(&m(&[])), ["El proyecto necesita al menos un servicio."]);
}

#[test]
fn avisa_de_cada_incoherencia_de_un_servicio() {
    let web = m(&[
        ("network_mode", t("service:otro")),
        ("networks", m(&[("rara", m(&[]))])),
        ("container_name", t("fijo")),
        ("deploy", m(&[("replicas", Entero(2)), ("resources", m(&[("reservations", m(&[("devices", Lista(vec![m(&[("count", Entero(1)), ("device_ids", Lista(vec![t("0")]))])]))]))]))])),
        (
            "volumes",
            Lista(vec![m(&[("type", t("volume")), ("source", t("datos")), ("target", t("/d"))]), m(&[("type", t("bind")), ("target", t("/d"))])]),
        ),
        ("secrets", Lista(vec![m(&[("source", t("clave"))])])),
        ("configs", Lista(vec![m(&[("source", t("conf"))])])),
        ("build", m(&[("secrets", Lista(vec![t("npm")]))])),
        ("depends_on", m(&[("web", m(&[])), ("cola", m(&[]))])),
        ("links", Lista(vec![t("viejo:alias")])),
        ("volumes_from", Lista(vec![t("fuente")])),
        ("healthcheck", m(&[("interval", t("30s"))])),
    ]);
    assert_eq!(
        validar(&proyecto(&[("web", web)], &[])),
        [
            "Servicio «web»: no se puede usar un modo de red y a la vez elegir redes.",
            "Servicio «web»: con un nombre de contenedor fijo solo puede haber una réplica.",
            "Servicio «web»: usa la red «rara», que no está declarada en la pestaña Redes.",
            "Servicio «web»: usa el volumen «datos», que no está declarado en la pestaña Volúmenes.",
            "Servicio «web»: un montaje de tipo bind necesita un origen.",
            "Servicio «web»: usa «clave», que no está declarado en la pestaña Secretos.",
            "Servicio «web»: usa «conf», que no está declarado en la pestaña Configs.",
            "Servicio «web»: la construcción usa el secreto «npm», que no está declarado.",
            "Servicio «web»: no puede depender de sí mismo.",
            "Servicio «web»: depende de «cola», que no es un servicio del proyecto.",
            "Servicio «web»: hace referencia a «viejo», que no es un servicio del proyecto.",
            "Servicio «web»: hace referencia a «fuente», que no es un servicio del proyecto.",
            "Servicio «web»: el modo de red usa «otro», que no es un servicio del proyecto.",
            "Servicio «web»: un dispositivo reservado lleva cantidad o IDs de dispositivo, no las dos cosas.",
            "Servicio «web»: la comprobación de salud necesita una prueba.",
        ]
    );
}

#[test]
fn un_servicio_necesita_imagen_o_construccion() {
    assert_eq!(validar(&proyecto(&[("web", m(&[]))], &[])), ["Servicio «web»: indique una imagen o una construcción (build)."]);
    assert_eq!(validar(&proyecto(&[("web", m(&[("extends", m(&[("service", t("x"))]))]))], &[])), Vec::<String>::new());
    let sana = m(&[("image", t("a")), ("healthcheck", m(&[("disable", Logico(true))]))]);
    assert_eq!(validar(&proyecto(&[("web", sana)], &[])), Vec::<String>::new());
}

#[test]
fn los_recursos_externos_solo_llevan_nombre() {
    let modelo = proyecto(
        &[("web", m(&[("image", t("a"))]))],
        &[
            ("networks", m(&[("fuera", m(&[("external", Logico(true)), ("driver", t("bridge"))])), ("bien", m(&[("external", Logico(true)), ("name", t("x"))]))])),
            ("volumes", m(&[("v", m(&[("external", Logico(true)), ("labels", m(&[("a", t("b"))]))]))])),
            ("secrets", m(&[("s1", m(&[])), ("s2", m(&[("file", t("a")), ("environment", t("B"))])), ("s3", m(&[("environment", t("B"))]))])),
            ("configs", m(&[("c1", m(&[("external", Logico(false))])), ("c2", m(&[("file", t("a"))]))])),
        ],
    );
    assert_eq!(
        validar(&modelo),
        [
            "La red «fuera» es externa: solo puede tener además un nombre.",
            "El volumen «v» es externo: solo puede tener además un nombre.",
            "El secreto «s1» necesita un archivo o una variable de entorno, o marcarse como externo.",
            "El secreto «s2» necesita un archivo o una variable de entorno, o marcarse como externo.",
            "El config «c1» necesita un archivo, o marcarse como externo.",
        ]
    );
}
