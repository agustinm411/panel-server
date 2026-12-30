//! Diálogos comunes: mensajes, confirmaciones y pedidos de texto.
//!
//! Son los del sistema, así que atrapan el foco, Escape los cancela y el
//! lector de pantalla los anuncia como diálogos. En las confirmaciones el
//! botón por omisión es Cancelar: un Enter de más no borra nada.
//!
//! Mientras hay uno abierto no se entregan resultados de trabajos en fondo
//! ([`hilo::Pausa`]): lo que se está confirmando no cambia por debajo.

use std::cell::RefCell;
use std::path::PathBuf;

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

thread_local! {
    /// Los diálogos propios que están abiertos y desde los que se pueden
    /// abrir otros, del más viejo al más nuevo.
    static ENCIMA: RefCell<Vec<Dialog>> = const { RefCell::new(Vec::new()) };
}

/// Mientras exista, los diálogos de este módulo se abren sobre `dialogo`
/// y no sobre la ventana que se les pasa: así no quedan detrás de él. La
/// toma un diálogo modal propio desde el que se trabaja con el servidor.
pub struct Encima(());

impl Encima {
    pub fn nueva(dialogo: &Dialog) -> Self {
        ENCIMA.with_borrow_mut(|e| e.push(*dialogo));
        Self(())
    }
}

impl Drop for Encima {
    fn drop(&mut self) {
        ENCIMA.with_borrow_mut(|e| e.pop());
    }
}

fn encima() -> Option<Dialog> {
    ENCIMA.with_borrow(|e| e.last().copied())
}

/// Deja de mostrar diálogos: se anotan y se contestan solos.
pub fn automatizar(confirmar: bool) {
    AUTOMATICO.with_borrow_mut(|a| {
        a.get_or_insert_with(Automatico::default).confirmar = confirmar;
    });
}

/// Los diálogos anotados desde la última vez que se preguntó.
pub fn anotados() -> Vec<(String, String)> {
    AUTOMATICO.with_borrow_mut(|a| a.as_mut().map(|a| std::mem::take(&mut a.mostrados)).unwrap_or_default())
}

/// Si los diálogos están automatizados, anota este y devuelve la respuesta.
pub(crate) fn automatico(titulo: &str, texto: &str) -> Option<bool> {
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
    let encima = encima();
    let padre = encima.as_ref().map_or(padre, |dialogo| dialogo as &dyn WxWidget);
    let _pausa = hilo::Pausa::nueva();
    let dialogo = MessageDialog::builder(padre, texto, titulo).with_style(MessageDialogStyle::OK | icono).build();
    // Si no, el botón sale en el idioma del sistema.
    dialogo.set_ok_cancel_labels("Aceptar", "Cancelar");
    dialogo.show_modal();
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
    let encima = encima();
    let padre = encima.as_ref().map_or(padre, |dialogo| dialogo as &dyn WxWidget);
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

/// Qué hacer con lo que no se guardó.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinGuardar {
    Guardar,
    Descartar,
    Quedarse,
}

/// Pregunta qué hacer con cambios sin guardar. El botón por omisión es
/// Cancelar, y cerrar el diálogo es quedarse. Automatizado, aceptar es
/// descartar.
pub fn sin_guardar(padre: &dyn WxWidget, titulo: &str, texto: &str, etiqueta_descartar: &str) -> SinGuardar {
    if let Some(respuesta) = automatico(titulo, texto) {
        return if respuesta { SinGuardar::Descartar } else { SinGuardar::Quedarse };
    }
    let encima = encima();
    let padre = encima.as_ref().map_or(padre, |dialogo| dialogo as &dyn WxWidget);
    let dialogo = MessageDialog::builder(padre, texto, titulo)
        .with_style(
            MessageDialogStyle::YesNo
                | MessageDialogStyle::Cancel
                | MessageDialogStyle::CancelDefault
                | MessageDialogStyle::IconQuestion,
        )
        .build();
    dialogo.set_yes_no_labels("Guardar", etiqueta_descartar);
    // El rótulo de «Cancelar» vale también junto a los de sí y no.
    dialogo.set_ok_cancel_labels("Aceptar", "Cancelar");
    let _pausa = hilo::Pausa::nueva();
    match dialogo.show_modal() {
        ID_YES => SinGuardar::Guardar,
        ID_NO => SinGuardar::Descartar,
        _ => SinGuardar::Quedarse,
    }
}

/// Una pregunta de sí o no. Cerrar el diálogo es decir que no.
pub fn si_no(padre: &dyn WxWidget, titulo: &str, texto: &str) -> bool {
    if let Some(respuesta) = automatico(titulo, texto) {
        return respuesta;
    }
    let encima = encima();
    let padre = encima.as_ref().map_or(padre, |dialogo| dialogo as &dyn WxWidget);
    let dialogo = MessageDialog::builder(padre, texto, titulo)
        .with_style(MessageDialogStyle::YesNo | MessageDialogStyle::IconQuestion)
        .build();
    dialogo.set_yes_no_labels("Sí", "No");
    let _pausa = hilo::Pausa::nueva();
    dialogo.show_modal() == ID_YES
}

/// Pide un texto. `None` si se canceló.
pub fn pedir_texto(padre: &dyn WxWidget, titulo: &str, etiqueta: &str, inicial: &str) -> Option<String> {
    pedir(padre, titulo, etiqueta, inicial, TextCtrlStyle::Default)
}

/// Pide una contraseña, que no se ve al escribirla. `None` si se canceló.
pub fn pedir_clave(padre: &dyn WxWidget, titulo: &str, etiqueta: &str) -> Option<String> {
    pedir(padre, titulo, etiqueta, "", TextCtrlStyle::Password)
}

/// El diálogo de los dos anteriores. No es el de wxWidgets porque sus
/// botones salen en el idioma del sistema y no se pueden cambiar.
fn pedir(padre: &dyn WxWidget, titulo: &str, etiqueta: &str, inicial: &str, forma: TextCtrlStyle) -> Option<String> {
    if automatico(titulo, etiqueta).is_some() {
        return None;
    }
    let encima = encima();
    let padre = encima.as_ref().map_or(padre, |dialogo| dialogo as &dyn WxWidget);
    let dialogo = Dialog::builder(padre, titulo).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let lados = SizerFlag::Left | SizerFlag::Right | SizerFlag::Expand;

    // El rótulo va justo antes del cuadro: de ahí sale su nombre. En un
    // rótulo el «&» marca una tecla de acceso.
    let rotulo = StaticText::builder(&dialogo).with_label(&etiqueta.replace('&', "&&")).build();
    rotulo.wrap(estilo::ANCHO_PEDIDO);
    caja.add(&rotulo, 0, lados | SizerFlag::Top, estilo::MARGEN);
    caja.add_spacer(estilo::SEPARACION / 2);
    let cuadro = TextCtrl::builder(&dialogo).with_value(inicial).with_style(forma).build();
    cuadro.set_min_size(Size::new(estilo::ANCHO_PEDIDO, -1));
    caja.add(&cuadro, 0, lados, estilo::MARGEN);

    let botones = BoxSizer::builder(Orientation::Horizontal).build();
    let aceptar = Button::builder(&dialogo).with_id(ID_OK).with_label("Aceptar").build();
    let cancelar = Button::builder(&dialogo).with_id(ID_CANCEL).with_label("Cancelar").build();
    botones.add(&aceptar, 0, SizerFlag::Right, estilo::SEPARACION);
    botones.add(&cancelar, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&botones, 0, SizerFlag::All | SizerFlag::AlignRight, estilo::MARGEN);
    dialogo.set_escape_id(ID_CANCEL);
    dialogo.set_affirmative_id(ID_OK);
    aceptar.set_default();

    dialogo.set_sizer_and_fit(caja, true);
    dialogo.centre();
    cuadro.set_focus();
    cuadro.select_all();
    let _pausa = hilo::Pausa::nueva();
    let texto = (dialogo.show_modal() == ID_OK).then(|| cuadro.get_value());
    dialogo.destroy();
    texto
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
    if dialogo.show_modal() == ID_OK { dialogo.get_path() } else { None }
}

/// Pide elegir uno o más archivos de este equipo. Vacío si se canceló.
pub fn elegir_archivos(padre: &dyn WxWidget, titulo: &str) -> Vec<PathBuf> {
    if automatico(titulo, "").is_some() {
        return Vec::new();
    }
    let dialogo = FileDialog::builder(padre)
        .with_message(titulo)
        .with_style(FileDialogStyle::Open | FileDialogStyle::FileMustExist | FileDialogStyle::Multiple)
        .build();
    let _pausa = hilo::Pausa::nueva();
    if dialogo.show_modal() == ID_OK { dialogo.get_paths().into_iter().map(PathBuf::from).collect() } else { Vec::new() }
}

/// Pide elegir una carpeta de este equipo. `None` si se canceló.
pub fn elegir_carpeta(padre: &dyn WxWidget, titulo: &str) -> Option<PathBuf> {
    if automatico(titulo, "").is_some() {
        return None;
    }
    let dialogo = DirDialog::builder(padre, titulo, "").build();
    let _pausa = hilo::Pausa::nueva();
    if dialogo.show_modal() == ID_OK { dialogo.get_path().filter(|ruta| !ruta.is_empty()).map(PathBuf::from) } else { None }
}

/// Muestra un texto de varias líneas en un cuadro de solo lectura, que el
/// lector de pantalla recorre línea por línea. Para vistas previas de
/// comandos y propiedades.
pub fn texto_largo(padre: &dyn WxWidget, titulo: &str, encabezado: &str, texto: &str) {
    if automatico(titulo, texto).is_some() {
        return;
    }
    cuadro_de_texto(padre, titulo, encabezado, texto, None);
}

/// Como [`texto_largo`], pero pregunta: muestra lo que se va a hacer y
/// devuelve si se aceptó. `etiqueta_si` nombra lo que se va a hacer. El
/// botón por omisión es Cancelar.
pub fn confirmar_texto(padre: &dyn WxWidget, titulo: &str, encabezado: &str, texto: &str, etiqueta_si: &str) -> bool {
    if let Some(respuesta) = automatico(titulo, texto) {
        return respuesta;
    }
    cuadro_de_texto(padre, titulo, encabezado, texto, Some((etiqueta_si, "Cancelar")))
}

/// Una pregunta de sí o no con un texto largo para leer antes de contestar.
/// El botón por omisión es No, y cerrar el diálogo es decir que no.
pub fn si_no_texto(padre: &dyn WxWidget, titulo: &str, pregunta: &str, texto: &str) -> bool {
    if let Some(respuesta) = automatico(titulo, texto) {
        return respuesta;
    }
    cuadro_de_texto(padre, titulo, pregunta, texto, Some(("Sí", "No")))
}

/// El diálogo de los tres anteriores. Con `etiquetas` (la que acepta y la
/// que no) tiene dos botones y devuelve si se aceptó.
fn cuadro_de_texto(
    padre: &dyn WxWidget,
    titulo: &str,
    encabezado: &str,
    texto: &str,
    etiquetas: Option<(&str, &str)>,
) -> bool {
    let encima = encima();
    let padre = encima.as_ref().map_or(padre, |dialogo| dialogo as &dyn WxWidget);
    let (ancho, alto) = estilo::TAMANO_DIALOGO_ANCHO;
    let dialogo = Dialog::builder(padre, titulo)
        .with_style(DialogStyle::DefaultDialogStyle | DialogStyle::ResizeBorder)
        .with_size(ancho, alto)
        .build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();

    let rotulo = StaticText::builder(&dialogo).with_label(encabezado).build();
    rotulo.wrap(ancho - 2 * estilo::MARGEN);
    caja.add(&rotulo, 0, SizerFlag::All | SizerFlag::Expand, estilo::MARGEN);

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

    let botones = BoxSizer::builder(Orientation::Horizontal).build();
    if let Some((etiqueta_si, _)) = etiquetas {
        let si = Button::builder(&dialogo).with_id(ID_OK).with_label(etiqueta_si).build();
        botones.add(&si, 0, SizerFlag::Right, estilo::SEPARACION);
    }
    let rotulo_cerrar = etiquetas.map_or("Cerrar", |(_, etiqueta_no)| etiqueta_no);
    let cerrar = Button::builder(&dialogo).with_id(ID_CANCEL).with_label(rotulo_cerrar).build();
    cerrar.set_default();
    botones.add(&cerrar, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&botones, 0, SizerFlag::All | SizerFlag::AlignRight, estilo::MARGEN);

    dialogo.set_sizer(caja, true);
    dialogo.set_escape_id(ID_CANCEL);
    // En una confirmación Enter no acepta: el botón por omisión no es ese.
    dialogo.set_affirmative_id(if etiquetas.is_some() { ID_OK } else { ID_CANCEL });
    cuadro.set_focus();
    cuadro.set_insertion_point(0);
    let _pausa = hilo::Pausa::nueva();
    let respuesta = dialogo.show_modal();
    dialogo.destroy();
    respuesta == ID_OK
}
