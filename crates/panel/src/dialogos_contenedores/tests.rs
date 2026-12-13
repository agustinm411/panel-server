use remoto::actualizacion::Estado;
use remoto::operaciones::contenedores::InfoActualizacion;

use super::*;

fn info() -> InfoActualizacion {
    InfoActualizacion {
        nombre: "web".into(),
        imagen: "nginx:1.27".into(),
        etiqueta: "1.27".into(),
        compose: false,
        descripcion: "Contenedor creado con docker run.".into(),
        estado: Estado::Disponible,
        construir: false,
        puede_construir: true,
        cambiar_version: true,
        motivo_version: String::new(),
        archivo: String::new(),
        versiones: vec!["1.27".into(), "1.28".into()],
        avisos: Vec::new(),
        en_marcha: true,
    }
}

fn escrito() -> Escrito {
    Escrito { version: " 1.28 ".into(), dockerfile: " /srv/app/Dockerfile ".into(), contexto: " /srv/app ".into(), forzar: true, construir: false }
}

#[test]
fn las_teclas_de_acceso_del_dialogo_no_se_repiten() {
    assert_eq!(crate::ventana::teclas_repetidas(ROTULOS), Vec::<char>::new());
}

#[test]
fn con_imagen_de_registro_se_elige_la_version() {
    assert_eq!(visibles(&info(), false), Visibles { version: true, dockerfile: false, motivo: false, construir: true });
}

#[test]
fn al_reconstruir_se_pide_el_dockerfile_y_no_la_version() {
    assert_eq!(visibles(&info(), true), Visibles { version: false, dockerfile: true, motivo: false, construir: true });
}

#[test]
fn un_servicio_que_se_construye_no_ofrece_ni_version_ni_dockerfile() {
    let servicio = InfoActualizacion { compose: true, construir: true, puede_construir: false, cambiar_version: false, ..info() };
    // La casilla no se ofrece: lo que esté marcado no cuenta.
    assert_eq!(visibles(&servicio, false), Visibles { version: false, dockerfile: false, motivo: false, construir: false });
}

#[test]
fn el_motivo_se_muestra_si_no_se_puede_cambiar_la_version() {
    let fijada = InfoActualizacion { cambiar_version: false, motivo_version: "La imagen está fijada por su digest.".into(), ..info() };
    // Con la casilla de reconstruir sin marcar no se explica nada todavía.
    assert!(!visibles(&fijada, false).motivo);
    assert!(visibles(&fijada, true).motivo);
    let servicio = InfoActualizacion { puede_construir: false, ..fijada };
    assert!(visibles(&servicio, false).motivo);
}

#[test]
fn las_notas_dicen_lo_que_va_a_pasar() {
    assert_eq!(titulo("web"), "Actualizar la imagen de «web»");
    assert_eq!(nota_version(&info()), "Deje la misma versión para traer lo último publicado con esa etiqueta.");
    let servicio = InfoActualizacion { compose: true, archivo: "/srv/tienda/compose.yaml".into(), ..info() };
    assert_eq!(
        nota_version(&servicio),
        "Si cambia la versión, se edita la línea image: de /srv/tienda/compose.yaml (antes se guarda una copia .bak)."
    );
    assert_eq!(nota_parada(&servicio), "Docker Compose recreará el servicio: estará parado unos segundos. Los volúmenes se conservan.");
    assert_eq!(
        nota_parada(&info()),
        "El contenedor se detiene y se crea otro igual con la imagen nueva: estará parado unos segundos. Los volúmenes se \
         conservan y, si el nuevo no arranca, se vuelve al anterior."
    );
    let detenido = InfoActualizacion { en_marcha: false, ..info() };
    assert_eq!(nota_parada(&detenido), "El contenedor está detenido: se crea otro igual con la imagen nueva, también detenido.");
    assert_eq!(texto_estado(&info()), "Hay actualización. El registro tiene una versión más nueva de esta etiqueta.");
}

#[test]
fn con_version_se_pide_solo_la_version() {
    let peticion = eleccion(&info(), "abc", &escrito()).expect("vale");
    let esperada = Peticion { id: "abc".into(), version: "1.28".into(), forzar: true, construir: Some(false), ..Peticion::default() };
    assert_eq!(peticion, esperada);
}

#[test]
fn al_reconstruir_van_el_dockerfile_y_el_contexto() {
    let peticion = eleccion(&info(), "abc", &Escrito { construir: true, ..escrito() }).expect("vale");
    let esperada = Peticion {
        id: "abc".into(),
        dockerfile: "/srv/app/Dockerfile".into(),
        contexto: "/srv/app".into(),
        forzar: true,
        construir: Some(true),
        ..Peticion::default()
    };
    assert_eq!(peticion, esperada);
}

#[test]
fn sin_casilla_de_reconstruir_no_se_decide_aqui() {
    let servicio = InfoActualizacion { compose: true, puede_construir: false, ..info() };
    assert_eq!(eleccion(&servicio, "abc", &Escrito { construir: true, ..escrito() }).expect("vale").construir, None);
}

#[test]
fn falta_el_dockerfile_o_la_version() {
    let sin_dockerfile = Escrito { construir: true, dockerfile: "  ".into(), ..escrito() };
    assert_eq!(eleccion(&info(), "abc", &sin_dockerfile), Err(Falta::Dockerfile));
    assert_eq!(Falta::Dockerfile.mensaje(), "Elija el Dockerfile con el que se construye la imagen.");
    let sin_version = Escrito { version: " ".into(), ..escrito() };
    assert_eq!(eleccion(&info(), "abc", &sin_version), Err(Falta::Version));
    assert_eq!(Falta::Version.mensaje(), "Escriba la versión, o deje la actual.");
}

#[test]
fn cada_contenedor_recuerda_su_dockerfile() {
    let peticion = eleccion(&info(), "abc", &Escrito { construir: true, ..escrito() }).expect("vale");
    assert_eq!(
        Dockerfile::de(&peticion),
        Some(Dockerfile { dockerfile: "/srv/app/Dockerfile".into(), contexto: "/srv/app".into() })
    );
    assert_eq!(Dockerfile::de(&eleccion(&info(), "abc", &escrito()).expect("vale")), None);
}
