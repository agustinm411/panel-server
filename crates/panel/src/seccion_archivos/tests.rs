use std::path::PathBuf;

use nucleo::listado::{Entrada, Tamano};
use remoto::tareas::Estado;
use remoto::transferencia::PlanSubida;

use super::*;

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

const LIBRE: Situacion =
    Situacion { activa: true, listada: true, en_raiz: false, hay_portapapeles: true, ocupado: false, transfiriendo: false };

const TODOS: [Boton; 14] = [
    Boton::Renombrar,
    Boton::Comprimir,
    Boton::Descomprimir,
    Boton::SubirNivel,
    Boton::Actualizar,
    Boton::SubirArchivos,
    Boton::SubirCarpeta,
    Boton::Descargar,
    Boton::Copiar,
    Boton::Cortar,
    Boton::Pegar,
    Boton::Eliminar,
    Boton::Permisos,
    Boton::Propietario,
];

#[test]
fn la_fila_de_un_archivo_dice_su_tamano() {
    assert_eq!(
        fila_de(&entrada("notas.txt", "f"), None),
        ["notas.txt", "Archivo", "2.0 KB", "-rw-r--r--", "ana", "web", "2026-11-03 09:15"]
    );
}

#[test]
fn la_fila_de_una_carpeta_dice_calculando_hasta_que_se_mide() {
    let carpeta = entrada("sitio", "d");
    assert_eq!(fila_de(&carpeta, None)[2], "Calculando…");
    assert_eq!(fila_de(&carpeta, Some("3.5 MB"))[2], "3.5 MB");
    assert_eq!(fila_de(&carpeta, None)[1], "Carpeta");
}

#[test]
fn un_enlace_a_carpeta_no_dice_tamano() {
    let mut enlace = entrada("actual", "l");
    enlace.destino = "d".to_owned();
    assert_eq!(fila_de(&enlace, None)[2], "");
    assert_eq!(fila_de(&enlace, None)[1], "Enlace a carpeta");
}

#[test]
fn un_nombre_con_saltos_o_tabuladores_se_muestra_en_un_renglon() {
    assert_eq!(fila_de(&entrada("uno\tdos\ntres", "f"), None)[0], "uno dos tres");
}

#[test]
fn la_fila_de_la_carpeta_contenedora() {
    assert_eq!(fila_padre(), ["..", "Carpeta contenedora", "", "", "", "", ""]);
}

#[test]
fn el_tamano_medido_lleva_su_motivo_entre_parentesis() {
    let exacto = Tamano { bytes: Some(10), texto: "10 B".into(), parcial: false, agotado: false, motivo: String::new() };
    assert_eq!(texto_tamano(&exacto), "10 B");
    let parcial = Tamano { texto: "≥ 1.0 KB".into(), parcial: true, motivo: "No se pudo leer todo".into(), ..exacto };
    assert_eq!(texto_tamano(&parcial), "≥ 1.0 KB (No se pudo leer todo)");
}

#[test]
fn el_texto_del_listado_es_el_del_original() {
    assert_eq!(texto_listado(1, "/var/www", ""), "1 elemento en /var/www");
    assert_eq!(texto_listado(3, "/", ""), "3 elementos en /");
    assert_eq!(texto_listado(0, "/tmp", "find: no se pudo leer x"), "0 elementos en /tmp  Avisos: find: no se pudo leer x");
}

#[test]
fn bajo_la_tabla_se_dice_si_la_carpeta_esta_vacia() {
    assert_eq!(texto_estado(0, "/tmp", ""), "La carpeta está vacía.");
    assert_eq!(texto_estado(0, "/tmp", "aviso"), "La carpeta está vacía.  Avisos: aviso");
    assert_eq!(texto_estado(2, "/tmp", ""), "2 elementos en /tmp");
}

#[test]
fn el_rotulo_de_la_tabla_nombra_la_carpeta_sin_inventar_teclas() {
    assert_eq!(rotulo_tabla("/var/www"), "Cont&enido de /var/www:");
    assert_eq!(rotulo_tabla("/datos/a&b"), "Cont&enido de /datos/a&&b:");
    assert_eq!(crate::ventana::tecla_de_acceso(&rotulo_tabla("/x&y")), Some('e'));
}

#[test]
fn al_cambiar_de_carpeta_se_elige_la_primera_fila() {
    assert_eq!(seleccion_tras_listar(&["..", "a", "b"], &[], None, 7), vec![0]);
    assert!(seleccion_tras_listar(&[], &[], None, 0).is_empty());
}

#[test]
fn al_subir_un_nivel_se_elige_la_carpeta_de_la_que_se_viene() {
    assert_eq!(seleccion_tras_listar(&["..", "a", "b"], &[], Some("b"), 0), vec![2]);
    assert_eq!(seleccion_tras_listar(&["..", "a"], &[], Some("ya-no"), 0), vec![0]);
}

#[test]
fn al_releer_se_conserva_lo_elegido_que_siga_existiendo() {
    let antes = ["a".to_owned(), "c".to_owned(), "x".to_owned()];
    assert_eq!(seleccion_tras_listar(&["..", "a", "b", "c"], &antes, None, 3), vec![1, 3]);
}

#[test]
fn si_nada_de_lo_elegido_sigue_se_elige_la_fila_donde_estaba_el_foco() {
    let antes = ["x".to_owned()];
    assert_eq!(seleccion_tras_listar(&["..", "a", "b"], &antes, None, 1), vec![1]);
    // Si era la última y ya no está, la que quedó última.
    assert_eq!(seleccion_tras_listar(&["..", "a", "b"], &antes, None, 9), vec![2]);
}

#[test]
fn sin_conexion_no_se_puede_nada() {
    for boton in TODOS {
        assert!(!habilitado(boton, Situacion { activa: false, ..LIBRE }), "{boton:?}");
        assert_eq!(motivo(boton, Situacion { activa: false, ..LIBRE }), "No hay conexión con el servidor.");
    }
}

#[test]
fn con_la_carpeta_listada_se_puede_todo() {
    for boton in TODOS {
        assert!(habilitado(boton, LIBRE), "{boton:?}");
    }
}

#[test]
fn en_la_raiz_no_se_sube_de_nivel() {
    let raiz = Situacion { en_raiz: true, ..LIBRE };
    assert!(!habilitado(Boton::SubirNivel, raiz));
    assert_eq!(motivo(Boton::SubirNivel, raiz), "Ya está en la carpeta raíz.");
    assert!(habilitado(Boton::Copiar, raiz));
}

#[test]
fn sin_nada_copiado_no_se_pega() {
    let vacio = Situacion { hay_portapapeles: false, ..LIBRE };
    assert!(!habilitado(Boton::Pegar, vacio));
    assert_eq!(motivo(Boton::Pegar, vacio), "No hay nada copiado ni cortado.");
}

#[test]
fn durante_una_transferencia_no_empieza_otra_pero_se_puede_lo_demas() {
    let transfiriendo = Situacion { transfiriendo: true, ..LIBRE };
    for boton in [Boton::SubirArchivos, Boton::SubirCarpeta, Boton::Descargar] {
        assert!(!habilitado(boton, transfiriendo), "{boton:?}");
        assert_eq!(motivo(boton, transfiriendo), "Hay una transferencia en curso.");
    }
    assert!(habilitado(Boton::Eliminar, transfiriendo));
    assert!(habilitado(Boton::Actualizar, transfiriendo));
}

#[test]
fn durante_una_operacion_solo_se_puede_actualizar() {
    let ocupado = Situacion { ocupado: true, ..LIBRE };
    for boton in TODOS {
        assert_eq!(habilitado(boton, ocupado), boton == Boton::Actualizar, "{boton:?}");
    }
    assert_eq!(motivo(Boton::Eliminar, ocupado), "Hay una operación en curso.");
}

#[test]
fn antes_de_listar_solo_se_puede_actualizar() {
    let sin_listar = Situacion { listada: false, ..LIBRE };
    for boton in TODOS {
        assert_eq!(habilitado(boton, sin_listar), boton == Boton::Actualizar, "{boton:?}");
    }
}

#[test]
fn lo_que_se_dice_al_copiar_y_al_cortar() {
    assert_eq!(texto_recordado(1, false), "1 elemento copiado. Abra la carpeta de destino y elija Pegar.");
    assert_eq!(texto_recordado(3, true), "3 elementos cortados. Abra la carpeta de destino y elija Pegar.");
}

#[test]
fn las_teclas_de_la_tabla() {
    use wxdragon::keycode::{WXK_BACK, WXK_DELETE};
    assert_eq!(boton_de_tecla(WXK_BACK, false, false), Some(Boton::SubirNivel));
    assert_eq!(boton_de_tecla(WXK_DELETE, false, false), Some(Boton::Eliminar));
    assert_eq!(boton_de_tecla(WXK_F2, false, false), Some(Boton::Renombrar));
    assert_eq!(boton_de_tecla('C' as i32, true, false), Some(Boton::Copiar));
    assert_eq!(boton_de_tecla('X' as i32, true, false), Some(Boton::Cortar));
    assert_eq!(boton_de_tecla('V' as i32, true, false), Some(Boton::Pegar));
    // Sin Control son letras para buscar en la lista; con AltGr (Control+Alt), otra cosa.
    assert_eq!(boton_de_tecla('C' as i32, false, false), None);
    assert_eq!(boton_de_tecla('V' as i32, true, true), None);
    assert_eq!(boton_de_tecla(WXK_DELETE, true, false), None);
}

#[test]
fn por_que_no_sirve_un_nombre_nuevo() {
    let nombres = ["a.txt", "fotos"];
    assert_eq!(problema_nombre("b.txt", &nombres), None);
    assert_eq!(
        problema_nombre("fotos", &nombres),
        Some("Ya existe 'fotos' en esta carpeta. Elija otro nombre.".to_owned())
    );
    assert_eq!(problema_nombre("", &nombres), Some("Escriba el nombre nuevo.".to_owned()));
}

#[test]
fn ningun_rotulo_repite_tecla_con_los_de_la_ventana() {
    let todos: Vec<&str> = crate::ventana::ROTULOS_PROGRAMA.iter().chain(ROTULOS).copied().collect();
    assert_eq!(crate::ventana::teclas_repetidas(&todos), Vec::<char>::new());
}

// --- Transferencias --------------------------------------------------------------

#[test]
fn el_avance_de_una_subida_es_un_porcentaje() {
    let avance = progreso_de(512, 2048, "foto.jpg");
    assert_eq!(avance.porcentaje, Some(25.0));
    assert_eq!(avance.detalle, "foto.jpg");
    assert_eq!(progreso_de(4096, 2048, "x").porcentaje, Some(100.0));
}

#[test]
fn el_avance_de_una_descarga_dice_cuanto_va() {
    let avance = progreso_de(3 * 1024 * 1024, 0, "copia.tar");
    assert_eq!(avance.porcentaje, None);
    assert_eq!(avance.detalle, "copia.tar — 3.0 MB");
}

#[test]
fn una_carpeta_sin_archivos_ni_subcarpetas_no_se_sube() {
    let sola = PlanSubida { carpetas: vec![vec!["vacia".to_owned()]], ..Default::default() };
    assert!(carpeta_vacia(&sola));
    let con_subcarpeta = PlanSubida {
        carpetas: vec![vec!["a".to_owned()], vec!["a".to_owned(), "b".to_owned()]],
        ..Default::default()
    };
    assert!(!carpeta_vacia(&con_subcarpeta));
    let con_omitidos = PlanSubida { omitidos: vec!["a/x: ya no existe".to_owned()], ..sola.clone() };
    assert!(!carpeta_vacia(&con_omitidos));
}

#[test]
fn una_carpeta_vacia_de_verdad_da_un_plan_vacio() {
    let carpeta = std::env::temp_dir().join(format!("panel-vacia-{}", std::process::id()));
    std::fs::create_dir_all(&carpeta).unwrap();
    let plan = remoto::transferencia::plan_de_carpeta(&carpeta);
    std::fs::create_dir(carpeta.join("dentro")).unwrap();
    let con_subcarpeta = remoto::transferencia::plan_de_carpeta(&carpeta);
    std::fs::remove_dir_all(&carpeta).unwrap();
    assert!(carpeta_vacia(&plan));
    assert!(!carpeta_vacia(&con_subcarpeta));
}

#[test]
fn lo_que_ya_existe_en_la_carpeta_local() {
    let carpeta = std::env::temp_dir().join(format!("panel-existentes-{}", std::process::id()));
    std::fs::create_dir_all(carpeta.join("sitio")).unwrap();
    std::fs::write(carpeta.join("a.txt"), b"x").unwrap();
    let rutas = ["/srv/a.txt".to_owned(), "/srv/b.txt".to_owned(), "/srv/sitio/".to_owned()];
    let hallados = existentes(&carpeta, &rutas);
    std::fs::remove_dir_all(&carpeta).unwrap();
    assert_eq!(hallados, ["a.txt", "sitio"]);
}

#[test]
fn un_nombre_peligroso_no_se_busca_fuera_de_la_carpeta() {
    let carpeta = std::env::temp_dir().join(format!("panel-fuera-{}", std::process::id()));
    std::fs::create_dir_all(&carpeta).unwrap();
    let hallados = existentes(&carpeta, &["/srv/..".to_owned(), "/".to_owned()]);
    std::fs::remove_dir_all(&carpeta).unwrap();
    assert!(hallados.is_empty());
}

#[test]
fn la_pregunta_antes_de_reemplazar() {
    let carpeta = PathBuf::from("/home/ana/Descargas");
    assert_eq!(
        pregunta_reemplazo(&["a.txt".to_owned()], &carpeta),
        "Ya existe 'a.txt' en /home/ana/Descargas. ¿Desea reemplazarlo?"
    );
    assert_eq!(
        pregunta_reemplazo(&["a.txt".to_owned(), "sitio".to_owned()], &carpeta),
        "Ya existen 2 elementos en /home/ana/Descargas:\n\na.txt\nsitio\n\n¿Desea reemplazarlos?"
    );
}

#[test]
fn lo_que_se_anuncia_al_terminar_una_subida() {
    assert_eq!(anuncio_final("2 elementos subidos a /srv", 0), "2 elementos subidos a /srv");
    assert_eq!(anuncio_final("2 elementos subidos a /srv", 1), "2 elementos subidos a /srv. Se omitió 1 archivo.");
    assert_eq!(anuncio_final("X", 3), "X. Se omitió 3 archivos.");
}

#[test]
fn una_transferencia_cortada_dice_que_pudo_quedar_a_medias() {
    assert_eq!(
        texto_interrumpida(Estado::Cancelada, None),
        "Transferencia cancelada. Puede haber quedado contenido a medio copiar."
    );
    assert_eq!(
        texto_interrumpida(Estado::Fallida, Some("Se perdió la conexión con el servidor.")),
        "Se perdió la conexión con el servidor.\n\nPuede haber quedado contenido a medio copiar."
    );
    assert_eq!(texto_interrumpida(Estado::Fallida, None), "La transferencia falló.\n\nPuede haber quedado contenido a medio copiar.");
}

#[test]
fn que_clase_de_transferencia_fue() {
    assert_eq!(Clase::Subida.titulo(), "Subir al servidor");
    assert_eq!(Clase::Descarga.titulo(), "Descargar del servidor");
    assert_eq!(Clase::Subida.incompleta(), "La subida quedó incompleta.");
    assert_eq!(Clase::Descarga.incompleta(), "La descarga quedó incompleta.");
    assert_eq!(Clase::Subida.encabezado_omitidos(), "Estos archivos no se subieron:");
    assert_eq!(Clase::Descarga.encabezado_omitidos(), "Se omitieron estos elementos:");
    assert_eq!(Clase::de_titulo("Subir a /srv"), Clase::Subida);
    assert_eq!(Clase::de_titulo("Descargar a /home/ana"), Clase::Descarga);
}

#[test]
fn una_descarga_sin_permiso_termina_pidiendo_root_en_vez_de_fallar() {
    let falta = ErrorOperacion::FaltaPermiso { mensaje: "No puede leer.".into(), pregunta: "¿Usar root?".into() };
    let resultado = resultado_descarga(Err(falta), "Listo").unwrap();
    assert_eq!(pide_root(&resultado), Some("No puede leer.\n\n¿Usar root?"));
}

#[test]
fn una_descarga_que_sale_bien_no_pide_root() {
    let resultado = resultado_descarga(Ok(vec!["a: roto".to_owned()]), "Listo").unwrap();
    assert_eq!(pide_root(&resultado), None);
    assert_eq!(resultado, json!({ "exito": "Listo", "omitidos": ["a: roto"] }));
}

#[test]
fn los_demas_errores_de_una_descarga_siguen_siendo_errores() {
    let error = resultado_descarga(Err(ErrorOperacion::Validacion("no".into())), "Listo").unwrap_err();
    assert_eq!(error, ErrorTarea::Otro("no".into()));
    let cortada = resultado_descarga(Err(ErrorOperacion::Remoto(ErrorRemoto::ConexionPerdida)), "Listo").unwrap_err();
    assert!(matches!(cortada, ErrorTarea::ConexionPerdida(_)));
}

#[test]
fn lo_elegido_se_lleva_a_compresion() {
    let elegidas = [entrada("a b.txt", "f"), entrada("fotos", "d")];
    assert_eq!(pedido_compresion(&[], "/datos", true), Err(SIN_SELECCION));
    assert_eq!(
        pedido_compresion(&elegidas, "/datos", true),
        Ok(vec!["/datos/a b.txt".to_owned(), "/datos/fotos".to_owned()])
    );
    // Se descomprime un archivo por vez, y una carpeta no es un archivo.
    assert_eq!(pedido_compresion(&[], "/datos", false), Err(SIN_SELECCION));
    assert_eq!(pedido_compresion(&elegidas, "/datos", false), Err(UN_ARCHIVO));
    assert_eq!(pedido_compresion(&elegidas[1..], "/datos", false), Err(UN_ARCHIVO));
    assert_eq!(
        pedido_compresion(&[entrada("copia.tar.gz", "f")], "/", false),
        Ok(vec!["/copia.tar.gz".to_owned()])
    );
}

#[test]
fn el_menu_contextual_tiene_las_acciones_con_sus_teclas() {
    let rotulos = rotulos_contextual();
    assert_eq!(rotulos.len(), ACCIONES.len());
    assert_eq!(rotulos[0], "Subir nivel (Retroceso)");
    assert!(rotulos.contains(&"Subir archivos…\tCtrl+U".to_owned()));
    assert!(rotulos.contains(&"Subir carpeta…\tCtrl+Shift+U".to_owned()));
    assert!(rotulos.contains(&"Copiar (Ctrl+C)".to_owned()));
    assert!(rotulos.contains(&"Cortar (Ctrl+X)".to_owned()));
    assert!(rotulos.contains(&"Eliminar (Supr)".to_owned()));
    assert!(rotulos.contains(&"Renombrar… (F2)".to_owned()));
    // Están todas las acciones de la tabla, una vez cada una.
    for boton in TODOS {
        assert_eq!(ACCIONES.iter().filter(|(_, _, _, b)| *b == boton).count(), 1, "{boton:?}");
    }
}

#[test]
fn cada_elemento_del_menu_contextual_pide_su_accion() {
    for (i, (_, _, _, boton)) in ACCIONES.iter().enumerate() {
        assert_eq!(boton_de_contextual(ID_CONTEXTUAL + i as Id), Some(*boton));
    }
    assert_eq!(boton_de_contextual(ID_CONTEXTUAL - 1), None);
    assert_eq!(boton_de_contextual(ID_CONTEXTUAL + ACCIONES.len() as Id), None);
    // Por debajo de los del menú «Acciones» de la ventana.
    assert!(ID_CONTEXTUAL + (ACCIONES.len() as Id) < ID_HIGHEST + 100);
}
