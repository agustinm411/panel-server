//! Diálogos comunes: mensajes, confirmaciones y pedidos de texto.
//!
//! Son los del sistema, así que atrapan el foco, Escape los cancela y el
//! lector de pantalla los anuncia como diálogos. En las confirmaciones el
//! botón por omisión es Cancelar: un Enter de más no borra nada.
//!
//! Mientras hay uno abierto no se entregan resultados de trabajos en fondo
//! ([`hilo::Pausa`]): lo que se está confirmando no cambia por debajo.

use std::cell::RefCell;

use wxdragon::prelude::*;

use crate::{estilo, hilo};

/// Lo que se hace con los diálogos durante la autoprueba: no se muestran,
/// se anotan y se contestan solos.
#[derive(Default)]
pub struct Automatico {
    /// Qué se contesta a las confirmaciones.
    pub confirmar: bool,
    /// Título y texto de cada diálogo que se habría mostrado.
    pub mostrados: Vec<(String, String)>,
}

thread_local! {
    static AUTOMATICO: RefCell<Option<Automatico>> = const { RefCell::new(None) };
}

/// Deja de mostrar diálogos: se anotan y se contestan solos.
pub fn automatizar(confirmar: bool) {
    AUTOMATICO.with_borrow_mut(|a| {
        a.get_or_insert_with(Automatico::default).confirmar = confirmar;
    });
}

/// Los diálogos anotados desde la última vez que se preguntó.
pub fn anotados() -> Vec<(String, String)> {
    AUTOMATICO.with_borrow_mut(|a| {
        a.as_mut()
            .map(|a| std::mem::take(&mut a.mostrados))
            .unwrap_or_default()
    })
}

/// Si los diálogos están automatizados, anota este y devuelve la respuesta.
fn automatico(titulo: &str, texto: &str) -> Option<bool> {
    AUTOMATICO.with_borrow_mut(|a| {
        let a = a.as_mut()?;
        a.mostrados.push((titulo.to_string(), texto.to_string()));
        Some(a.confirmar)
    })
}

fn aviso(padre: &dyn WxWidget, titulo: &str, texto: &str, icono: MessageDialogStyle) {
    if automatico(titulo, texto).is_some() {
        return;
    }
    let _pausa = hilo::Pausa::nueva();
    MessageDialog::builder(padre, texto, titulo)
        .with_style(MessageDialogStyle::OK | icono)
        .build()
        .show_modal();
}

/// Un mensaje informativo con un solo botón.
pub fn mensaje(padre: &dyn WxWidget, titulo: &str, texto: &str) {
    aviso(padre, titulo, texto, MessageDialogStyle::IconInformation);
}

/// Un mensaje de error con un solo botón.
pub fn error(padre: &dyn WxWidget, titulo: &str, texto: &str) {
    aviso(padre, titulo, texto, MessageDialogStyle::IconError);
}

/// Pregunta antes de una operación. `etiqueta_si` nombra lo que se va a
/// hacer («Eliminar», «Cerrar»). El botón por omisión es Cancelar.
pub fn confirmar(padre: &dyn WxWidget, titulo: &str, texto: &str, etiqueta_si: &str) -> bool {
    if let Some(respuesta) = automatico(titulo, texto) {
        return respuesta;
    }
    let dialogo = MessageDialog::builder(padre, texto, titulo)
        .with_style(
            MessageDialogStyle::OK
                | MessageDialogStyle::Cancel
                | MessageDialogStyle::CancelDefault
                | MessageDialogStyle::IconQuestion,
        )
        .build();
    dialogo.set_ok_cancel_labels(etiqueta_si, "Cancelar");
    let _pausa = hilo::Pausa::nueva();
    dialogo.show_modal() == ID_OK
}

/// Pide un texto. `None` si se canceló.
pub fn pedir_texto(
    padre: &dyn WxWidget,
    titulo: &str,
    etiqueta: &str,
    inicial: &str,
) -> Option<String> {
    if automatico(titulo, etiqueta).is_some() {
        return None;
    }
    let dialogo = TextEntryDialog::builder(padre, etiqueta, titulo)
        .with_default_value(inicial)
        .build();
    let _pausa = hilo::Pausa::nueva();
    if dialogo.show_modal() == ID_OK {
        dialogo.get_value()
    } else {
        None
    }
}

/// Pide una contraseña, que no se ve al escribirla. `None` si se canceló.
pub fn pedir_clave(padre: &dyn WxWidget, titulo: &str, etiqueta: &str) -> Option<String> {
    if automatico(titulo, etiqueta).is_some() {
        return None;
    }
    let dialogo = TextEntryDialog::builder(padre, etiqueta, titulo)
        .password()
        .build();
    let _pausa = hilo::Pausa::nueva();
    if dialogo.show_modal() == ID_OK {
        dialogo.get_value()
    } else {
        None
    }
}

/// Pide elegir un archivo que ya exista, con el diálogo del sistema.
/// `None` si se canceló.
pub fn elegir_archivo(padre: &dyn WxWidget, titulo: &str) -> Option<String> {
    if automatico(titulo, "").is_some() {
        return None;
    }
    let dialogo = FileDialog::builder(padre)
        .with_message(titulo)
        .with_style(FileDialogStyle::Open | FileDialogStyle::FileMustExist)
        .build();
    let _pausa = hilo::Pausa::nueva();
    if dialogo.show_modal() == ID_OK {
        dialogo.get_path()
    } else {
        None
    }
}

/// Muestra un texto de varias líneas en un cuadro de solo lectura, que el
/// lector de pantalla recorre línea por línea. Para vistas previas de
/// comandos y propiedades.
pub fn texto_largo(padre: &dyn WxWidget, titulo: &str, encabezado: &str, texto: &str) {
    if automatico(titulo, texto).is_some() {
        return;
    }
    let (ancho, alto) = estilo::TAMANO_DIALOGO_ANCHO;
    let dialogo = Dialog::builder(padre, titulo)
        .with_style(DialogStyle::DefaultDialogStyle | DialogStyle::ResizeBorder)
        .with_size(ancho, alto)
        .build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();

    let rotulo = StaticText::builder(&dialogo).with_label(encabezado).build();
    caja.add(
        &rotulo,
        0,
        SizerFlag::All | SizerFlag::Expand,
        estilo::MARGEN,
    );

    let cuadro = TextCtrl::builder(&dialogo)
        .with_value(texto)
        .with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly | TextCtrlStyle::DontWrap)
        .build();
    caja.add(
        &cuadro,
        1,
        SizerFlag::Left | SizerFlag::Right | SizerFlag::Expand,
        estilo::MARGEN,
    );

    let cerrar = Button::builder(&dialogo)
        .with_id(ID_CANCEL)
        .with_label("Cerrar")
        .build();
    cerrar.set_default();
    caja.add(
        &cerrar,
        0,
        SizerFlag::All | SizerFlag::AlignRight,
        estilo::MARGEN,
    );

    dialogo.set_sizer(caja, true);
    dialogo.set_escape_id(ID_CANCEL);
    dialogo.set_affirmative_id(ID_CANCEL);
    cuadro.set_focus();
    cuadro.set_insertion_point(0);
    let _pausa = hilo::Pausa::nueva();
    dialogo.show_modal();
    dialogo.destroy();
}
