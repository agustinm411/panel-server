use nucleo::contenedores::{Fila, Motor};
use remoto::actualizacion::Estado;

use super::*;
use crate::{panel_tarea, ventana};

fn fila(estado: &str) -> Fila {
    Fila { nombre: "web".into(), imagen: "nginx:1.27".into(), estado: estado.into(), puertos: "80/tcp".into(), id: "abc123".into() }
}

fn docker() -> Motor {
    Motor { clave: "docker".into(), etiqueta: "Docker".into(), binario: "/usr/bin/docker".into(), version: "Docker 27.0".into() }
}

#[test]
fn las_teclas_de_acceso_no_se_repiten() {
    let mut todos = ROTULOS.to_vec();
    todos.extend(ventana::ROTULOS_PROGRAMA);
    assert_eq!(ventana::teclas_repetidas(&todos), Vec::<char>::new());
    assert!(ROTULOS.contains(&panel_tarea::R_SALIDA));
}

#[test]
fn sin_fila_solo_se_puede_lo_que_no_la_necesita() {
    let botones = disponibilidad(true, false, None, 0);
    assert!(botones.arrancar && botones.actualizar);
    assert!(!botones.detener && !botones.entrar && !botones.reiniciar && !botones.eliminar && !botones.comprobar);
    // Con contenedores en la lista se pueden comprobar las actualizaciones.
    assert!(disponibilidad(true, false, None, 2).comprobar);
}

#[test]
fn solo_se_detiene_o_se_entra_a_uno_en_marcha_y_solo_se_elimina_uno_detenido() {
    let en_marcha = disponibilidad(true, false, Some(&fila("Up 2 hours")), 1);
    assert!(en_marcha.detener && en_marcha.entrar && en_marcha.reiniciar && !en_marcha.eliminar);
    // La imagen se actualiza esté en marcha o no, y hace falta elegirlo.
    assert!(en_marcha.actualizar_imagen && !disponibilidad(true, false, None, 1).actualizar_imagen);
    let detenido = disponibilidad(true, false, Some(&fila("Exited (0) 3 days ago")), 1);
    assert!(!detenido.detener && !detenido.entrar && detenido.reiniciar && detenido.eliminar);
    assert!(detenido.actualizar_imagen);
}

#[test]
fn con_una_operacion_en_curso_no_se_empieza_otra() {
    let botones = disponibilidad(true, true, Some(&fila("Up 2 hours")), 1);
    assert_eq!(botones, Botones::default());
    // Y un motor que no se gestiona solo deja volver a leer.
    let botones = disponibilidad(false, false, Some(&fila("Up 2 hours")), 1);
    assert_eq!(botones, Botones { actualizar: true, ..Botones::default() });
}

#[test]
fn la_fila_muestra_la_actualizacion_si_se_comprobo() {
    assert_eq!(celdas(&fila("Up 2 hours"), None), ["web", "nginx:1.27", "Up 2 hours", "", "80/tcp", "abc123"]);
    assert_eq!(celdas(&fila("Up 2 hours"), Some(Estado::Disponible))[3], "Hay actualización");
    assert_eq!(
        texto_detalle(Some(Estado::AlDia)),
        "Al día. El registro no tiene una versión más nueva de esta etiqueta."
    );
    assert_eq!(texto_detalle(None), "");
}

#[test]
fn el_renglon_del_motor() {
    assert_eq!(rotulo_motor(&[docker()]), "Motor: Docker 27.0");
    assert_eq!(rotulo_motor(&[]), "");
}

#[test]
fn las_preguntas_son_las_del_original() {
    assert_eq!(
        pregunta_arrancar("/srv/p/compose.yaml"),
        "¿Arrancar el proyecto definido en /srv/p/compose.yaml?\n\nSi faltan imágenes se descargarán, y eso puede tardar \
         varios minutos."
    );
    assert_eq!(
        pregunta_permiso("No se pudo arrancar el proyecto de /srv/p/compose.yaml."),
        "No se pudo arrancar el proyecto de /srv/p/compose.yaml.\n\nEl servidor negó el permiso. ¿Desea reintentarlo con \
         privilegios de root?"
    );
    assert_eq!(
        pregunta_borrar_imagen("nginx:1.26 (abc)"),
        "¿Eliminar la imagen anterior, nginx:1.26 (abc)?\n\nEl contenedor ya no la usa. Si la usa otro contenedor, Docker no \
         la borrará."
    );
}

#[test]
fn arrancar_proyecto_empieza_en_la_carpeta_del_ultimo() {
    assert_eq!(carpeta_inicial(None), "");
    assert_eq!(carpeta_inicial(Some("/srv/tienda/compose.yaml")), "/srv/tienda");
    assert_eq!(carpeta_inicial(Some("/compose.yaml")), "/");
}

#[test]
fn el_final_de_una_tarea_se_reconoce_por_su_resultado() {
    let arranque = serde_json::json!({"ok": false, "estado": "No se pudo", "falta_permiso": true, "ruta": "/a"});
    assert_eq!(
        Final::de(Some(arranque)),
        Final { ok: false, estado: "No se pudo".into(), falta_permiso: true, ruta: Some("/a".into()), ..Final::default() }
    );
    let actualizado = serde_json::json!({"ok": true, "actualizado": true, "estado": "listo", "falta_permiso": false,
        "imagen_anterior": {"id": "sha256:v", "texto": "nginx:1.26 (v)"}});
    let fin = Final::de(Some(actualizado));
    assert!(fin.ok && fin.actualizado && fin.ruta.is_none());
    assert_eq!(fin.imagen_anterior, Some(("sha256:v".into(), "nginx:1.26 (v)".into())));
    assert_eq!(Final::de(None), Final::default());
}

fn fin(ok: bool, falta_permiso: bool) -> Final {
    Final { ok, estado: "Estado.".into(), falta_permiso, ..Final::default() }
}

#[test]
fn que_se_hace_al_terminar_una_tarea() {
    // Una tarea que falló se explica, haya dicho lo que haya dicho.
    assert_eq!(paso_final(false, &fin(true, false)), Paso::Fallo);
    assert_eq!(paso_final(true, &fin(true, false)), Paso::Recargar);
    // Si el servidor negó el permiso se ofrece root; si no, se muestra la salida.
    assert_eq!(paso_final(true, &fin(false, true)), Paso::OfrecerRoot);
    assert_eq!(paso_final(true, &fin(false, false)), Paso::MostrarSalida);
}

#[test]
fn como_root_se_repite_lo_que_se_estaba_haciendo() {
    let peticion = operaciones::Peticion { id: "abc".into(), version: "1.28".into(), ..Default::default() };
    // Un arranque dice su archivo: se repite el arranque aunque quede una petición vieja.
    let arranque = Final { ruta: Some("/srv/compose.yaml".into()), ..fin(false, true) };
    assert_eq!(reintento(&arranque, Some(peticion.clone())), Reintento::Arranque("/srv/compose.yaml".into()));
    // Una actualización se repite igual, como root.
    let esperada = operaciones::Peticion { root: true, ..peticion.clone() };
    assert_eq!(reintento(&fin(false, true), Some(peticion)), Reintento::Actualizacion(esperada));
    // Si ya no se sabe qué se pidió, no se repite nada.
    assert_eq!(reintento(&fin(false, true), None), Reintento::Nada);
}

#[test]
fn al_entrar_se_dice_la_entrada_y_despues_lo_de_la_seccion() {
    assert_eq!(con_entrada(Some("Entró a «web».".into()), "Aquí no hay Docker."), "Entró a «web». Aquí no hay Docker.");
    assert_eq!(con_entrada(None, "Aquí no hay Docker."), "Aquí no hay Docker.");
}

#[test]
fn si_falla_la_lista_tras_actualizar_igual_se_ofrece_borrar_la_imagen_anterior() {
    let fallo = ErrorOperacion::Fallo { mensaje: "no".into(), salida: String::new() };
    assert!(sigue_el_servidor(Some(&fallo)));
    assert!(!sigue_el_servidor(Some(&ErrorOperacion::Remoto(ErrorRemoto::ConexionPerdida))));
    assert!(!sigue_el_servidor(Some(&ErrorOperacion::Remoto(ErrorRemoto::SinSesion))));
    // No se quiso elevar: tampoco se podría borrar.
    assert!(!sigue_el_servidor(None));
}
