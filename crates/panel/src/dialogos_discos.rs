//! Los diálogos de la sección de discos: montar, desmontar y formatear.
//!
//! Solo piden los datos. Lo que se pide se vuelve a comprobar en el
//! servidor antes de hacer nada.

use nucleo::discos::Fila;
use nucleo::discos::planes::{self, FORMATOS, Visto};
use remoto::operaciones::discos::{DatosFormatear, DatosMontar};
use wxdragon::prelude::*;

use crate::selector::{self, Elegido, Modo};
use crate::ventana::Contexto;
use crate::{dialogos, estilo, hilo};

const R_CARPETA: &str = "&Carpeta donde montar (si no existe, se crea):";
const R_EXAMINAR: &str = "E&xaminar…";
const TITULO_EXAMINAR: &str = "Elegir la carpeta donde montar";
const R_SOLO_LECTURA: &str = "&Solo lectura";
const R_AL_ARRANCAR: &str = "&Montar al arrancar (agregar a /etc/fstab)";
const R_QUITAR_FSTAB: &str = "&Quitar también de /etc/fstab (no se volverá a montar al arrancar)";
const R_SISTEMA: &str = "&Sistema de archivos:";

pub const AVISO_FORMATEAR: &str = "Se borrará todo lo que tiene el dispositivo. No se puede deshacer.";

/// Cómo se nombra cada sistema de archivos en la lista, en el orden de
/// [`FORMATOS`].
const NOMBRES_FORMATO: [&str; 4] =
    ["ext4 (el habitual en Linux)", "xfs", "btrfs", "vfat (FAT32, se lee también en Windows)"];

fn con_etiqueta(fila: &Fila) -> String {
    if fila.etiqueta.is_empty() { String::new() } else { format!(", etiqueta «{}»", fila.etiqueta) }
}

pub fn texto_montar(fila: &Fila) -> String {
    format!("{}: {}, {}{}.", fila.ruta, fila.fs, fila.tamano_texto, con_etiqueta(fila))
}

pub fn texto_desmontar(fila: &Fila) -> String {
    format!(
        "¿Desmontar {} de {}? Los programas que lo estén usando tienen que estar cerrados.",
        fila.ruta, fila.punto
    )
}

pub fn texto_formatear(fila: &Fila) -> String {
    let actual = if fila.fs.is_empty() { "no tiene formato".to_owned() } else { format!("tiene {}", fila.fs) };
    format!("{}: {}, {actual}{}.", fila.ruta, fila.tamano_texto, con_etiqueta(fila))
}

/// El rótulo del campo de la etiqueta: lleva la aclaración, para que el
/// lector de pantalla la diga junto con el campo.
pub fn rotulo_etiqueta(fs: &str) -> String {
    format!("&Etiqueta (opcional). {}:", planes::nota_etiqueta(fs).trim_end_matches('.'))
}

pub fn rotulo_confirmar(id: &str) -> String {
    format!("&Para confirmar, escriba {id}:")
}

/// Lo escrito para confirmar es el nombre del dispositivo.
pub fn confirmacion_valida(escrito: &str, id: &str) -> bool {
    escrito.trim() == id
}

/// Arma un diálogo con su texto arriba; devuelve el diálogo y su caja.
fn dialogo_con_texto(padre: &dyn WxWidget, titulo: &str, textos: &[&str]) -> (Dialog, BoxSizer) {
    let dialogo = Dialog::builder(padre, titulo).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    for texto in textos {
        let rotulo = StaticText::builder(&dialogo).with_label(texto).build();
        rotulo.wrap(ANCHO_TEXTO);
        caja.add(&rotulo, 0, SizerFlag::Left | SizerFlag::Right | SizerFlag::Top, estilo::MARGEN);
    }
    (dialogo, caja)
}

/// El ancho al que se parte el texto de los diálogos.
const ANCHO_TEXTO: i32 = 460;

/// Agrega un campo de texto con su rótulo, creado justo antes: de ahí
/// sale el nombre que dice el lector de pantalla.
fn campo(dialogo: &Dialog, caja: &BoxSizer, rotulo: &str, valor: &str) -> (StaticText, TextCtrl) {
    let rotulo = StaticText::builder(dialogo).with_label(rotulo).build();
    let cuadro = TextCtrl::builder(dialogo).with_value(valor).build();
    caja.add(&rotulo, 0, SizerFlag::Left | SizerFlag::Right | SizerFlag::Top, estilo::MARGEN);
    caja.add(&cuadro, 0, SizerFlag::Left | SizerFlag::Right | SizerFlag::Expand, estilo::MARGEN);
    (rotulo, cuadro)
}

/// Agrega los botones y devuelve el que acepta y el que cancela. Escape
/// cancela siempre.
fn botones(dialogo: &Dialog, caja: &BoxSizer, etiqueta_si: &str) -> (Button, Button) {
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let si = Button::builder(dialogo).with_id(ID_OK).with_label(etiqueta_si).build();
    let no = Button::builder(dialogo).with_id(ID_CANCEL).with_label("Cancelar").build();
    fila.add(&si, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&no, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&fila, 0, SizerFlag::All | SizerFlag::AlignRight, estilo::MARGEN);
    dialogo.set_escape_id(ID_CANCEL);
    dialogo.set_affirmative_id(ID_OK);
    (si, no)
}

/// Muestra el diálogo ya armado y devuelve si se aceptó.
fn aceptado(dialogo: &Dialog, caja: BoxSizer) -> bool {
    dialogo.set_sizer_and_fit(caja, true);
    dialogo.centre();
    let _pausa = hilo::Pausa::nueva();
    dialogo.show_modal() == ID_OK
}

/// Pide dónde y cómo montar. `previo` es lo que se había escrito, cuando
/// el diálogo se vuelve a abrir porque no servía.
pub fn pedir_montar(contexto: &Contexto, fila: &Fila, previo: Option<&DatosMontar>) -> Option<DatosMontar> {
    let padre = &contexto.marco;
    let titulo = format!("Montar {}", fila.ruta);
    let texto = texto_montar(fila);
    dialogos::automatico(&titulo, &texto).map_or(Some(()), |_| None)?;

    let (dialogo, caja) = dialogo_con_texto(padre, &titulo, &[&texto]);
    let sugerido = planes::punto_sugerido(fila);
    let (_, punto) = campo(&dialogo, &caja, R_CARPETA, previo.map_or(sugerido.as_str(), |p| p.punto.as_str()));
    let examinar = Button::builder(&dialogo).with_label(R_EXAMINAR).build();
    caja.add(&examinar, 0, SizerFlag::Left | SizerFlag::Right | SizerFlag::Top, estilo::SEPARACION);
    let (ctx, dlg) = (contexto.clone(), dialogo);
    examinar.on_click(move |_| {
        let desde = punto.get_value().trim().to_owned();
        let elegido = selector::abrir(&dlg, &ctx, Modo::Carpeta, TITULO_EXAMINAR, &desde, "");
        if let Some(Elegido::Ruta(ruta)) = elegido {
            punto.set_value(&ruta);
        }
        punto.set_focus();
    });
    let solo_lectura = CheckBox::builder(&dialogo).with_label(R_SOLO_LECTURA).build();
    let al_arrancar = CheckBox::builder(&dialogo).with_label(R_AL_ARRANCAR).build();
    caja.add(&solo_lectura, 0, SizerFlag::Left | SizerFlag::Right | SizerFlag::Top, estilo::MARGEN);
    caja.add(&al_arrancar, 0, SizerFlag::Left | SizerFlag::Right | SizerFlag::Top, estilo::SEPARACION);
    // Sin UUID no hay forma segura de nombrarlo en fstab.
    let con_uuid = !fila.uuid.is_empty();
    solo_lectura.set_value(previo.is_some_and(|p| p.solo_lectura));
    al_arrancar.set_value(con_uuid && previo.is_none_or(|p| p.al_arrancar));
    al_arrancar.enable(con_uuid);
    let (continuar, _) = botones(&dialogo, &caja, "Continuar");
    continuar.set_default();
    punto.set_focus();
    punto.select_all();

    let datos = aceptado(&dialogo, caja).then(|| DatosMontar {
        dispositivo: fila.id.clone(),
        punto: punto.get_value().trim().to_owned(),
        solo_lectura: solo_lectura.get_value(),
        al_arrancar: con_uuid && al_arrancar.get_value(),
    });
    dialogo.destroy();
    datos
}

/// Pregunta si desmontar. Devuelve si además hay que quitarlo de fstab.
pub fn pedir_desmontar(padre: &dyn WxWidget, fila: &Fila) -> Option<bool> {
    let titulo = format!("Desmontar {}", fila.ruta);
    let texto = texto_desmontar(fila);
    dialogos::automatico(&titulo, &texto).map_or(Some(()), |_| None)?;

    let (dialogo, caja) = dialogo_con_texto(padre, &titulo, &[&texto]);
    // La casilla solo está si el dispositivo figura en fstab.
    let quitar = fila.en_fstab.then(|| {
        let casilla = CheckBox::builder(&dialogo).with_label(R_QUITAR_FSTAB).build();
        caja.add(&casilla, 0, SizerFlag::Left | SizerFlag::Right | SizerFlag::Top, estilo::MARGEN);
        casilla
    });
    let (_, cancelar) = botones(&dialogo, &caja, "Desmontar");
    // Un Enter de más no desmonta nada.
    cancelar.set_default();
    cancelar.set_focus();

    let respuesta = aceptado(&dialogo, caja).then(|| quitar.is_some_and(|casilla| casilla.get_value()));
    dialogo.destroy();
    respuesta
}

/// Pide con qué formatear. «Continuar» no se habilita hasta que se
/// escribe el nombre del dispositivo.
pub fn pedir_formatear(padre: &dyn WxWidget, fila: &Fila, previo: Option<&DatosFormatear>) -> Option<DatosFormatear> {
    let titulo = format!("Formatear {}", fila.ruta);
    let texto = texto_formatear(fila);
    dialogos::automatico(&titulo, &texto).map_or(Some(()), |_| None)?;

    let (dialogo, caja) = dialogo_con_texto(padre, &titulo, &[&texto, AVISO_FORMATEAR]);
    let rotulo_sistema = StaticText::builder(&dialogo).with_label(R_SISTEMA).build();
    let sistema = Choice::builder(&dialogo).build();
    for nombre in NOMBRES_FORMATO {
        sistema.append(nombre);
    }
    let elegido = previo.and_then(|p| FORMATOS.iter().position(|f| f.0 == p.fs)).unwrap_or(0);
    sistema.set_selection(elegido as u32);
    caja.add(&rotulo_sistema, 0, SizerFlag::Left | SizerFlag::Right | SizerFlag::Top, estilo::MARGEN);
    caja.add(&sistema, 0, SizerFlag::Left | SizerFlag::Right, estilo::MARGEN);

    let sugerida = planes::etiqueta_sugerida(fila);
    let (rotulo, etiqueta) = campo(
        &dialogo,
        &caja,
        &rotulo_etiqueta(FORMATOS[elegido].0),
        previo.map_or(sugerida.as_str(), |p| p.etiqueta.as_str()),
    );
    let (_, confirmacion) = campo(&dialogo, &caja, &rotulo_confirmar(&fila.id), "");
    let (continuar, _) = botones(&dialogo, &caja, "Continuar");
    continuar.enable(false);

    // El límite de la etiqueta depende del sistema elegido.
    let fs_elegido = move || FORMATOS[(sistema.get_selection().unwrap_or(0) as usize).min(FORMATOS.len() - 1)].0;
    sistema.on_selection_changed(move |_| {
        rotulo.set_label(&rotulo_etiqueta(fs_elegido()));
        dialogo.layout();
    });
    let id = fila.id.clone();
    confirmacion.on_text_changed(move |_| {
        continuar.enable(confirmacion_valida(&confirmacion.get_value(), &id));
    });
    sistema.set_focus();

    let datos = aceptado(&dialogo, caja).then(|| DatosFormatear {
        dispositivo: fila.id.clone(),
        fs: fs_elegido().to_owned(),
        etiqueta: etiqueta.get_value().trim().to_owned(),
        confirmacion: confirmacion.get_value().trim().to_owned(),
        visto: Visto::de(fila),
    });
    dialogo.destroy();
    datos
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seccion_discos::filas_de_ejemplo;

    #[test]
    fn textos_de_montar_y_desmontar() {
        let filas = filas_de_ejemplo();
        assert_eq!(texto_montar(&filas[2]), "/dev/sda2: ext4, 4.8 GB, etiqueta «datos».");
        assert_eq!(texto_montar(&filas[1]), "/dev/sda1: ext4, 9.5 GB.");
        assert_eq!(
            texto_desmontar(&filas[1]),
            "¿Desmontar /dev/sda1 de /? Los programas que lo estén usando tienen que estar cerrados."
        );
    }

    #[test]
    fn texto_de_formatear() {
        let filas = filas_de_ejemplo();
        assert_eq!(texto_formatear(&filas[2]), "/dev/sda2: 4.8 GB, tiene ext4, etiqueta «datos».");
        assert_eq!(texto_formatear(&filas[0]), "/dev/sda: 20.0 GB, no tiene formato.");
    }

    #[test]
    fn la_confirmacion_es_el_nombre_del_dispositivo() {
        assert!(confirmacion_valida(" sda2 ", "sda2"));
        assert!(!confirmacion_valida("sda", "sda2"));
        assert!(!confirmacion_valida("", "sda2"));
        assert!(!confirmacion_valida("/dev/sda2", "sda2"));
        assert_eq!(rotulo_confirmar("sda2"), "&Para confirmar, escriba sda2:");
    }

    #[test]
    fn el_rotulo_de_la_etiqueta_dice_el_limite_de_cada_sistema() {
        assert_eq!(rotulo_etiqueta("ext4"), "&Etiqueta (opcional). Hasta 16 letras sin acentos, números y . _ -:");
        assert_eq!(
            rotulo_etiqueta("vfat"),
            "&Etiqueta (opcional). Hasta 11 letras sin acentos, números y . _ -, en mayúsculas:"
        );
    }

    #[test]
    fn hay_un_nombre_por_formato_y_en_su_orden() {
        assert_eq!(NOMBRES_FORMATO.len(), FORMATOS.len());
        for (nombre, formato) in NOMBRES_FORMATO.iter().zip(FORMATOS) {
            assert!(nombre.starts_with(formato.0), "{nombre}");
        }
    }

    #[test]
    fn las_teclas_de_acceso_de_cada_dialogo_no_se_repiten() {
        use crate::ventana::teclas_repetidas;
        assert_eq!(teclas_repetidas(&[R_CARPETA, R_EXAMINAR, R_SOLO_LECTURA, R_AL_ARRANCAR]), Vec::<char>::new());
        let etiqueta = rotulo_etiqueta("ext4");
        let confirmar = rotulo_confirmar("sda2");
        assert_eq!(teclas_repetidas(&[R_SISTEMA, &etiqueta, &confirmar]), Vec::<char>::new());
    }
}
