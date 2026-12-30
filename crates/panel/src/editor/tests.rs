use remoto::error::ErrorRemoto;

use super::*;
use crate::ventana::{ROTULOS_PROGRAMA, teclas_repetidas};

#[test]
fn sin_tocar_el_texto_no_hay_cambios() {
    assert!(!hay_cambios("uno\ndos\n", "uno\ndos\n"));
    assert!(!hay_cambios("", ""));
}

#[test]
fn los_saltos_del_control_no_cuentan_como_cambio() {
    assert!(!hay_cambios("uno\ndos\n", "uno\r\ndos\r\n"));
}

#[test]
fn cualquier_diferencia_es_un_cambio() {
    assert!(hay_cambios("uno\n", "uno\n "));
    assert!(hay_cambios("uno\n", "uno"));
    assert!(hay_cambios("", "x"));
}

#[test]
fn el_rotulo_del_contenido_nombra_el_archivo_sin_inventar_teclas_de_acceso() {
    assert_eq!(rotulo_contenido("notas.txt", false), "Con&tenido de notas.txt:");
    assert_eq!(rotulo_contenido("a&b.txt", false), "Con&tenido de a&&b.txt:");
}

#[test]
fn el_rotulo_del_contenido_dice_si_hay_cambios_sin_guardar() {
    assert_eq!(rotulo_contenido("notas.txt", true), "Con&tenido de notas.txt (sin guardar):");
}

#[test]
fn los_rotulos_del_editor_no_repiten_tecla_con_la_ventana() {
    let mut rotulos = ROTULOS.to_vec();
    rotulos.push("Con&tenido de x:");
    rotulos.extend_from_slice(ROTULOS_PROGRAMA);
    assert_eq!(teclas_repetidas(&rotulos), Vec::<char>::new());
}

#[test]
fn los_textos_del_editor() {
    assert_eq!(texto_ruta("/etc/hosts"), "Ruta: /etc/hosts");
    assert_eq!(texto_abierto("hosts"), "Se abrió 'hosts'. Control+S guarda en el servidor.");
    assert_eq!(
        pregunta_salir("hosts"),
        "'hosts' tiene cambios sin guardar.\n\nSi sale sin guardar, esos cambios se pierden. ¿Desea guardarlos antes de salir?"
    );
    assert_eq!(no_guardado("hosts", Motivo::SinRoot), "No se guardó 'hosts' en el servidor.");
    assert_eq!(
        no_guardado("hosts", Motivo::Conflicto),
        "No se guardó 'hosts' en el servidor. Los cambios siguen en el editor."
    );
    assert_eq!(
        no_guardado("hosts", Motivo::FaltaPermiso),
        "No se guardó 'hosts' en el servidor: falta permiso de escritura."
    );
    assert_eq!(no_guardado("hosts", Motivo::Fallo), "No se pudo guardar 'hosts'. Los cambios siguen en el editor.");
}

fn falta_permiso() -> ErrorOperacion {
    ErrorOperacion::FaltaPermiso { mensaje: "No tiene permiso".into(), pregunta: String::new() }
}

#[test]
fn un_conflicto_se_pregunta_siempre() {
    let error = ErrorOperacion::Conflicto("cambió".into());
    assert_eq!(tras_error(&error, false, false), Sigue::PreguntarConflicto("cambió".into()));
    assert_eq!(tras_error(&error, true, true), Sigue::PreguntarConflicto("cambió".into()));
}

#[test]
fn sin_permiso_se_pregunta_antes_de_usar_root() {
    assert_eq!(tras_error(&falta_permiso(), false, false), Sigue::PreguntarRoot("No tiene permiso".into()));
}

#[test]
fn con_la_sesion_ya_elevada_se_usa_root_sin_preguntar() {
    assert_eq!(tras_error(&falta_permiso(), false, true), Sigue::ComoRoot);
}

#[test]
fn si_ya_se_guardaba_como_root_la_falta_de_permiso_es_un_fallo() {
    assert_eq!(tras_error(&falta_permiso(), true, false), Sigue::Fallo);
    assert_eq!(tras_error(&falta_permiso(), true, true), Sigue::Fallo);
}

#[test]
fn lo_demas_es_un_fallo() {
    assert_eq!(tras_error(&ErrorOperacion::Validacion("no".into()), false, false), Sigue::Fallo);
    assert_eq!(tras_error(&ErrorOperacion::Remoto(ErrorRemoto::ConexionPerdida), false, true), Sigue::Fallo);
}

#[test]
fn el_menu_del_editor_muestra_las_teclas_que_ya_funcionan() {
    let rotulos: Vec<_> =
        ACCIONES.iter().map(|(etiqueta, atajo, tecla, _)| crate::ventana::rotulo(etiqueta, *atajo, *tecla)).collect();
    assert_eq!(rotulos, ["Guardar archivo\tCtrl+S", "Ir al texto (Alt+T)", "Cerrar archivo (Alt+E)"]);
    // Las teclas entre paréntesis son las de los rótulos.
    assert!(R_CONTENIDO.contains("&t"));
    assert!(R_CERRAR.contains("&e"));
}
