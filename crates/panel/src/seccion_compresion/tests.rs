use nucleo::compresion::operacion::Desenlace;
use remoto::operaciones::compresion::Previa;

use super::*;
use crate::ventana::{ROTULOS_PROGRAMA, teclas_repetidas};

#[test]
fn las_teclas_de_acceso_no_se_repiten() {
    for comprimiendo in [true, false] {
        let mut todos = rotulos(comprimiendo);
        todos.extend_from_slice(ROTULOS_PROGRAMA);
        assert_eq!(teclas_repetidas(&todos), Vec::<char>::new());
    }
    assert!(crate::panel_tarea::ROTULOS.iter().all(|r| ROTULOS.contains(r)));
    assert_eq!(ROTULOS, rotulos(true).as_slice());
}

#[test]
fn los_rotulos_dicen_que_se_esta_haciendo() {
    assert_eq!(rotulo_elementos(true), "&Elementos a comprimir:");
    assert_eq!(rotulo_elementos(false), "Archivo a d&escomprimir:");
    assert_eq!(rotulo_agregar(true), "A&gregar…");
    assert_eq!(rotulo_agregar(false), "Ele&gir el archivo…");
    assert_eq!(anuncio_modo(true), "Modo comprimir.");
    assert_eq!(anuncio_modo(false), "Modo descomprimir.");
}

#[test]
fn se_dice_cuantos_elementos_hay() {
    assert_eq!(texto_elementos(3), "3 elementos para comprimir.");
    assert_eq!(texto_elementos(1), "1 elemento para comprimir.");
    assert_eq!(texto_elementos(0), "Ningún elemento para comprimir.");
}

#[test]
fn las_preguntas_previas_van_en_orden() {
    assert!(preguntas(&Previa::default()).is_empty());
    let previa = Previa {
        permiso: Some("p".to_owned()),
        permiso_incompleto: false,
        memoria: Some("m".to_owned()),
        existe: Some("e".to_owned()),
    };
    assert_eq!(
        preguntas(&previa),
        vec![
            ("Permiso denegado", "p".to_owned(), "Usar root"),
            ("Memoria insuficiente", "m".to_owned(), "Ejecutar igual"),
            ("El destino ya existe", "e".to_owned(), "Reemplazar"),
        ]
    );
    let previa = Previa { existe: Some("e".to_owned()), ..Previa::default() };
    assert_eq!(preguntas(&previa), vec![("El destino ya existe", "e".to_owned(), "Reemplazar")]);
}

#[test]
fn el_final_se_cuenta_segun_el_desenlace() {
    assert_eq!(texto_final(Desenlace::Exito), "La operación terminó correctamente.");
    assert_eq!(texto_final(Desenlace::ConAvisos), "La operación terminó con avisos.");
    assert_eq!(texto_final(Desenlace::Fallo), "La operación falló.");
    assert_eq!(texto_final(Desenlace::SinPermiso), "La operación falló.");
}

#[test]
fn sin_permiso_se_ofrece_reintentar_como_root() {
    assert_eq!(
        pregunta_root("tar: x: Permission denied"),
        "El servidor negó el permiso.\n\ntar: x: Permission denied\n\n¿Desea reintentar con privilegios de root?"
    );
}

#[test]
fn la_etiqueta_de_un_parametro_no_duplica_los_dos_puntos() {
    assert_eq!(etiqueta_parametro("Nivel de compresión:"), "Nivel de compresión:");
    assert_eq!(etiqueta_parametro("Hilos de vCPU"), "Hilos de vCPU:");
    assert_eq!(etiqueta_parametro("Con & comercial:"), "Con && comercial:");
}

#[test]
fn el_cuerpo_del_resultado_junta_exito_y_problemas() {
    assert_eq!(cuerpo_final(Desenlace::Exito, "Se creó 'a'.", ""), "Se creó 'a'.");
    assert_eq!(cuerpo_final(Desenlace::ConAvisos, "Se creó 'a'.", "tar: aviso"), "Se creó 'a'.\n\ntar: aviso");
    assert_eq!(cuerpo_final(Desenlace::Fallo, "Se creó 'a'.", "tar: error"), "tar: error");
    assert_eq!(cuerpo_final(Desenlace::Fallo, "Se creó 'a'.", ""), "El servidor no dijo por qué.");
}

#[test]
fn el_detalle_no_repite_el_porcentaje_que_ya_muestra_el_panel() {
    assert_eq!(detalle_avance(Some(37), "37 % — 1.0 GiB de 2.0 GiB — faltan 2 min"), "1.0 GiB de 2.0 GiB — faltan 2 min");
    assert_eq!(detalle_avance(Some(100), "100 %"), "");
    assert_eq!(detalle_avance(None, "12 líneas de avance"), "12 líneas de avance");
    assert_eq!(detalle_avance(Some(3), "37 % raro"), "37 % raro");
}

#[test]
fn al_volver_a_mirar_las_herramientas_se_dice_si_cambiaron() {
    assert_eq!(texto_detectadas(false, 9), "Herramientas de compresión detectadas: 9 formatos disponibles.");
    assert_eq!(
        texto_detectadas(true, 12),
        "Cambiaron las herramientas de compresión del servidor: ahora hay 12 formatos disponibles."
    );
}
