use super::*;
use crate::ventana::teclas_repetidas;
use nucleo::correo::estado::Estado as EstadoCorreo;
use nucleo::correo::lectura;

#[test]
fn el_resumen_dice_las_versiones_y_que_nada_se_guarda_solo() {
    let estado = EstadoCorreo::leer(include_str!("../../../nucleo/src/correo/ejemplo.txt"), None);
    let texto = lectura::resumen(&estado);
    assert!(texto.starts_with("Postfix "), "{texto}");
    assert!(texto.contains(", Dovecot "), "{texto}");
    assert!(texto.ends_with(" Los cambios no se guardan hasta pulsar «Revisar y aplicar…»."), "{texto}");
    assert!(!texto.contains("Dentro del contenedor"), "{texto}");
}

#[test]
fn la_confirmacion_sin_avisos_es_la_del_original() {
    assert_eq!(
        texto_confirmacion(&[]),
        "Estos son los cambios. Antes de escribir se hace una copia de seguridad de cada archivo, y si la configuración nueva no es válida se restaura. ¿Aplicarlos?"
    );
}

#[test]
fn la_confirmacion_lista_los_avisos() {
    let avisos = vec!["Uno.".to_owned(), "Dos.".to_owned()];
    let texto = texto_confirmacion(&avisos);
    assert!(texto.ends_with("¿Aplicarlos?\n\nAtención:\n• Uno.\n• Dos."), "{texto}");
}

#[test]
fn lo_que_termino_en_otra_pantalla_se_cuenta_con_su_texto() {
    assert_eq!(
        mensaje_tardio(Estado::Terminada, Some("Configuración aplicada."), None).as_deref(),
        Some("Terminó mientras estaba en otra pantalla. Configuración aplicada.")
    );
    assert_eq!(
        mensaje_tardio(Estado::Fallida, Some("no"), Some("postfix check falló")).as_deref(),
        Some("Terminó mientras estaba en otra pantalla. postfix check falló")
    );
}

#[test]
fn sin_texto_no_hay_nada_que_contar() {
    assert_eq!(mensaje_tardio(Estado::Cancelada, None, None), None);
    assert_eq!(mensaje_tardio(Estado::Terminada, Some(""), None), None);
    assert_eq!(mensaje_tardio(Estado::Corriendo, Some("x"), Some("y")), None);
}

#[test]
fn los_botones_dependen_de_lo_leido_y_de_la_tarea() {
    assert_eq!(disponibles(false, false), Botones { aplicar: false, releer: true, formulario: false });
    assert_eq!(disponibles(true, false), Botones { aplicar: true, releer: true, formulario: true });
    assert_eq!(disponibles(true, true), Botones { aplicar: false, releer: false, formulario: false });
    assert_eq!(disponibles(false, true), Botones { aplicar: false, releer: false, formulario: false });
}

#[test]
fn solo_tras_el_certificado_se_conserva_lo_elegido() {
    assert!(conserva(operaciones::TITULO_CERTIFICADO));
    assert!(!conserva(operaciones::TITULO_APLICAR));
}

#[test]
fn los_rotulos_no_chocan_con_los_de_la_ventana_ni_el_panel_de_tarea() {
    // Los de la ventana y el panel de tarea usan a, x, s, c, y, o, l, n.
    for tecla in ['a', 'x', 's', 'c', 'y', 'o', 'l', 'n'] {
        for rotulo in ROTULOS {
            let propia = rotulo.find('&').and_then(|i| rotulo[i + 1..].chars().next()).map(|c| c.to_ascii_lowercase());
            assert_ne!(propia, Some(tecla), "{rotulo}");
        }
    }
    assert!(teclas_repetidas(ROTULOS).is_empty());
}

#[test]
fn lo_calculado_para_otra_maquina_no_vale() {
    assert!(vigente(3, 3));
    assert!(!vigente(3, 4), "tras entrar a un contenedor, el plan del servidor no se ofrece");
}
