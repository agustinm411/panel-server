//! El asistente «Nuevo proyecto Compose»: el formulario del proyecto en
//! pestañas, con una última que muestra el archivo tal como va a quedar.

use std::cell::RefCell;
use std::rc::Rc;

use nucleo::compose::esquema;
use nucleo::compose::formulario::Crudo;
use remoto::operaciones::contenedores::Asistente;
use wxdragon::prelude::*;

use crate::anuncio::Anunciador;
use crate::formulario_compose::{Entorno, Formulario, Rechazo, comprobar, texto_rechazo, vista_previa};
use crate::{dialogos, estilo, hilo};

pub const TITULO: &str = "Nuevo proyecto Compose";
pub const R_GUARDAR: &str = "&Guardar…";
pub const P_VISTA: &str = "Vista previa";
pub const R_VISTA: &str = "Contenido del archivo compose.yaml:";

const TAMANO: (i32, i32) = (720, 520);

/// El asistente ya armado, sin mostrar.
pub struct Armado {
    pub dialogo: Dialog,
    pub formulario: Rc<Formulario>,
    pub cuaderno: Notebook,
    /// La pestaña de la vista previa.
    pub pagina_vista: usize,
    pub vista: TextCtrl,
    guardar: Button,
}

/// Cómo se cerró el asistente.
pub enum Salida {
    /// Lo rellenado vale: con el archivo que resulta.
    Guardar { crudo: Crudo, yaml: String },
    /// Se canceló. Lo rellenado no se pierde: se puede retomar.
    Cancelado(Crudo),
}

pub fn armar(padre: &dyn WxWidget, anunciador: &Anunciador, asistente: Asistente, borrador: Option<&Crudo>) -> Armado {
    let dialogo = Dialog::builder(padre, TITULO)
        .with_style(DialogStyle::DefaultDialogStyle | DialogStyle::ResizeBorder)
        .with_size(TAMANO.0, TAMANO.1)
        .build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let entorno = Entorno::nuevo(anunciador.clone(), asistente);
    let formulario = Formulario::crear(&dialogo, &caja, std::slice::from_ref(esquema::proyecto()), &entorno);
    entorno.poner_raiz(&formulario);
    let cuaderno = formulario.cuaderno().expect("el proyecto va en pestañas");

    let pagina = Panel::builder(&cuaderno).build();
    let interior = BoxSizer::builder(Orientation::Vertical).build();
    let rotulo = StaticText::builder(&pagina).with_label(R_VISTA).build();
    let vista = TextCtrl::builder(&pagina)
        .with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly | TextCtrlStyle::DontWrap)
        .build();
    interior.add(&rotulo, 0, SizerFlag::All, estilo::SEPARACION);
    interior.add(&vista, 1, SizerFlag::Expand | SizerFlag::Left | SizerFlag::Right | SizerFlag::Bottom, estilo::SEPARACION);
    pagina.set_sizer(interior, true);
    let pagina_vista = cuaderno.get_page_count();
    cuaderno.add_page(&pagina, P_VISTA, false, None);
    let f = formulario.clone();
    cuaderno.on_page_changed(move |evento| {
        if evento.get_selection() == Some(pagina_vista as i32) {
            vista.set_value(&vista_previa(&f.leer()));
        }
        evento.base.skip(true);
    });

    if let Some(borrador) = borrador {
        formulario.poner(borrador);
    }

    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let guardar = Button::builder(&dialogo).with_label(R_GUARDAR).build();
    let cancelar = Button::builder(&dialogo).with_id(ID_CANCEL).with_label("Cancelar").build();
    fila.add(&guardar, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&cancelar, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&fila, 0, SizerFlag::All | SizerFlag::AlignRight, estilo::MARGEN);
    dialogo.set_escape_id(ID_CANCEL);
    dialogo.set_sizer(caja, true);
    Armado { dialogo, formulario, cuaderno, pagina_vista, vista, guardar }
}

/// Muestra el asistente y espera a que se cierre.
pub fn abrir(padre: &dyn WxWidget, anunciador: &Anunciador, asistente: Asistente, borrador: Option<&Crudo>) -> Salida {
    let armado = armar(padre, anunciador, asistente, borrador);
    let Armado { dialogo, formulario, .. } = &armado;
    let hecho: Rc<RefCell<Option<String>>> = Rc::default();
    let (h, f, d) = (hecho.clone(), formulario.clone(), *dialogo);
    armado.guardar.on_click(move |_| match comprobar(&f.leer()) {
        Ok(yaml) => {
            h.replace(Some(yaml));
            d.end_modal(ID_OK);
        }
        Err(rechazo) => {
            let (titulo, texto) = texto_rechazo(&rechazo);
            dialogos::mensaje(&d, titulo, &texto);
            if let Rechazo::Campo(error) = rechazo {
                f.enfocar(&error.ruta, error.parte);
            }
        }
    });
    dialogo.centre();
    formulario.enfocar(&[], None);
    {
        // Las versiones de una imagen llegan con el diálogo abierto.
        let _reanudar = hilo::Reanudar::nueva();
        let _reloj = crate::reloj::atender_en(dialogo);
        let _encima = dialogos::Encima::nueva(dialogo);
        dialogo.show_modal();
    }
    let crudo = formulario.leer();
    dialogo.destroy();
    match hecho.take() {
        Some(yaml) => Salida::Guardar { crudo, yaml },
        None => Salida::Cancelado(crudo),
    }
}
