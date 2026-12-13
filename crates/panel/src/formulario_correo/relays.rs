//! La tabla de relays de salida y los botones para añadir, editar y
//! quitar. Cada relay se edita en un diálogo con sus propios campos.

use std::cell::RefCell;
use std::rc::Rc;

use nucleo::correo::esquema::{Campo, Tipo};
use nucleo::correo::valores::{Relay, Valor, Valores};
use wxdragon::keycode::WXK_DELETE;
use wxdragon::prelude::*;

use super::{
    Aviso, COLUMNAS_RELAY, Control, Entorno, Formulario, Lugar, Piezas, fila_relay, literal, problema_relay, relay_de, relay_nuevo, usos_relay,
    valores_de_relay,
};
use crate::{dialogos, estilo, teclas};

pub const R_ANADIR: &str = "Añadir relay…";
pub const R_EDITAR: &str = "Editar…";
pub const R_QUITAR: &str = "Quitar";
const SIN_RELAYS: &str = "Sin relays.";
const T_REVISE: &str = "Revise los datos";
const ANCHOS: [i32; 6] = [190, 170, 60, 150, 110, 190];
const ALTO_LISTA: i32 = 120;
/// El ancho mínimo de la tabla: si no cabe entera, se desplaza ella y no
/// toda la página.
const ANCHO_LISTA: i32 = 320;
/// El ancho del formulario de un relay.
const ANCHO_DIALOGO: i32 = 520;
const ALTO_DIALOGO: i32 = 470;
const LADOS: SizerFlag = SizerFlag::Left.union(SizerFlag::Right);

pub struct CtrlRelays {
    campo: Campo,
    entorno: Rc<Entorno>,
    cambio: Aviso,
    lista: ListCtrl,
    vacio: StaticText,
    anadir: Button,
    editar: Button,
    quitar: Button,
    relays: RefCell<Vec<Relay>>,
    /// Lo contestado arriba: de eso salen los usos que se pueden elegir.
    modo: RefCell<String>,
    usos: RefCell<Vec<String>>,
}

impl CtrlRelays {
    pub fn crear<P: WxWidget>(lugar: &Lugar<'_, P>, campo: &Campo, piezas: &mut Piezas) -> Rc<Self> {
        let marco = StaticBox::builder(lugar.padre).with_label(&literal(&campo.etiqueta)).build();
        let grupo = StaticBoxSizerBuilder::new_with_box(&marco, Orientation::Vertical).build();
        let lista =
            ListCtrl::builder(lugar.padre).with_style(ListCtrlStyle::Report | ListCtrlStyle::SingleSel).with_size(Size::new(ANCHO_LISTA, ALTO_LISTA)).build();
        for (i, (titulo, ancho)) in COLUMNAS_RELAY.iter().zip(ANCHOS).enumerate() {
            lista.insert_column(i as i64, titulo, ListColumnFormat::Left, ancho);
        }
        grupo.add(&lista, 0, SizerFlag::Expand | SizerFlag::All, estilo::SEPARACION);
        let vacio = StaticText::builder(lugar.padre).with_label(SIN_RELAYS).build();
        grupo.add(&vacio, 0, LADOS | SizerFlag::Bottom, estilo::SEPARACION);
        let botones = WrapSizer::builder(Orientation::Horizontal).with_flags(WrapSizerFlag::RemoveLeadingSpaces).build();
        let boton = |rotulo: &str| {
            let boton = Button::builder(lugar.padre).with_label(rotulo).build();
            botones.add(&boton, 0, SizerFlag::Right | SizerFlag::Bottom, estilo::SEPARACION);
            boton
        };
        let (anadir, editar, quitar) = (boton(R_ANADIR), boton(R_EDITAR), boton(R_QUITAR));
        grupo.add_sizer(&botones, 0, SizerFlag::Expand | LADOS, estilo::SEPARACION);
        lugar.caja.add_sizer(&grupo, 0, LADOS | SizerFlag::Expand | SizerFlag::Top, estilo::MARGEN);
        piezas.fija(&marco);
        piezas.fija(&vacio);
        piezas.activa(&lista);
        piezas.activa(&anadir);
        piezas.activa(&editar);
        piezas.activa(&quitar);

        let yo = Rc::new(Self {
            campo: campo.clone(),
            entorno: lugar.entorno.clone(),
            cambio: lugar.cambio.clone(),
            lista,
            vacio,
            anadir,
            editar,
            quitar,
            relays: RefCell::default(),
            modo: RefCell::default(),
            usos: RefCell::default(),
        });
        yo.actualizar_botones();

        let c = yo.clone();
        yo.anadir.on_click(move |_| c.al_anadir());
        let c = yo.clone();
        yo.editar.on_click(move |_| c.al_editar());
        let c = yo.clone();
        yo.quitar.on_click(move |_| c.al_quitar());
        let c = yo.clone();
        yo.lista.on_item_selected(move |_| c.actualizar_botones());
        let c = yo.clone();
        yo.lista.on_item_deselected(move |_| c.actualizar_botones());
        let c = yo.clone();
        yo.lista.on_item_activated(move |_| c.al_editar());
        let c = yo.clone();
        teclas::al_pulsar(&yo.lista, move |tecla| {
            let quita = tecla.codigo == WXK_DELETE && !tecla.control && !tecla.alt;
            if quita {
                c.al_quitar();
            }
            quita
        });
        yo
    }

    fn elegido(&self) -> Option<usize> {
        let lugar = usize::try_from(self.lista.get_first_selected_item()).ok()?;
        (lugar < self.relays.borrow().len()).then_some(lugar)
    }

    fn actualizar_botones(&self) {
        let hay = self.elegido().is_some();
        for boton in [&self.editar, &self.quitar] {
            // Un botón deshabilitado no puede quedarse con el foco.
            if !hay && boton.has_focus() {
                self.anadir.set_focus();
            }
            boton.enable(hay);
        }
    }

    /// Rehace la tabla y deja elegido ese relay; con `enfocar`, además
    /// con el foco.
    fn dibujar(&self, elegir: Option<usize>, enfocar: bool) {
        self.lista.delete_all_items();
        let modo = self.modo.borrow();
        for (i, relay) in self.relays.borrow().iter().enumerate() {
            let celdas = fila_relay(relay, &modo);
            self.lista.insert_item(i as i64, &celdas[0], None);
            for (columna, celda) in celdas.iter().enumerate().skip(1) {
                self.lista.set_item_text_by_column(i as i64, columna as i32, celda);
            }
        }
        let cuantos = self.relays.borrow().len();
        let mostrar_vacio = cuantos == 0 && self.lista.is_shown();
        if self.vacio.is_shown() != mostrar_vacio {
            self.vacio.show(mostrar_vacio);
        }
        if let Some(lugar) = elegir.filter(|lugar| *lugar < cuantos) {
            let estado = ListItemState::Selected | ListItemState::Focused;
            self.lista.set_item_state(lugar as i64, estado, estado);
            self.lista.ensure_visible(lugar as i64);
            if enfocar {
                self.lista.set_focus();
            }
        }
        self.actualizar_botones();
    }

    fn campos(&self) -> &[Campo] {
        match &self.campo.tipo {
            Tipo::Relays { campos } => campos,
            _ => &[],
        }
    }

    fn al_anadir(&self) {
        let nuevo = relay_nuevo(&self.usos.borrow());
        let Some(relay) = self.dialogo("Añadir relay", &nuevo) else { return };
        self.relays.borrow_mut().push(relay);
        let ultimo = self.relays.borrow().len() - 1;
        self.dibujar(Some(ultimo), true);
        (self.cambio)(&self.campo.clave);
    }

    fn al_editar(&self) {
        let Some(lugar) = self.elegido() else { return };
        let actual = self.relays.borrow()[lugar].clone();
        if let Some(relay) = self.dialogo("Editar relay", &actual) {
            self.relays.borrow_mut()[lugar] = relay;
            self.dibujar(Some(lugar), true);
            (self.cambio)(&self.campo.clave);
        }
    }

    fn al_quitar(&self) {
        let Some(lugar) = self.elegido() else { return };
        let nombre = self.relays.borrow_mut().remove(lugar).servidor.clone();
        let quedan = self.relays.borrow().len();
        self.dibujar(quedan.checked_sub(1).map(|ultimo| lugar.min(ultimo)), true);
        if quedan == 0 {
            self.anadir.set_focus();
        }
        self.entorno.anunciador.anunciar(&format!("Relay {nombre} quitado."));
        (self.cambio)(&self.campo.clave);
    }

    /// El diálogo con los datos de un relay. Devuelve el relay ya
    /// comprobado, o nada si se canceló.
    fn dialogo(&self, titulo: &str, relay: &Relay) -> Option<Relay> {
        let dialogo = Dialog::builder(&self.lista, titulo)
            .with_style(DialogStyle::DefaultDialogStyle | DialogStyle::ResizeBorder)
            .with_size(ANCHO_DIALOGO, ALTO_DIALOGO)
            .build();
        let caja = BoxSizer::builder(Orientation::Vertical).build();
        let entorno = Entorno::nuevo(self.entorno.anunciador.clone());
        if relay.tiene_clave {
            entorno.guardados(vec!["clave".to_owned()]);
        }
        let formulario = Formulario::crear(&dialogo, &caja, &[("", self.campos().to_vec())], &entorno);
        formulario.poner(&valores_de_relay(relay));
        let usos = self.usos.borrow().clone();
        formulario.limitar("uso", &usos);
        if usos.len() <= 1 {
            // Con un solo relay no hay nada que elegir: sale todo por él.
            formulario.ocultar("uso");
        }

        let fila = BoxSizer::builder(Orientation::Horizontal).build();
        let aceptar = Button::builder(&dialogo).with_label("Aceptar").build();
        let cancelar = Button::builder(&dialogo).with_id(ID_CANCEL).with_label("Cancelar").build();
        fila.add(&aceptar, 0, SizerFlag::Right, estilo::SEPARACION);
        fila.add(&cancelar, 0, SizerFlag::empty(), 0);
        caja.add_sizer(&fila, 0, SizerFlag::All | SizerFlag::AlignRight, estilo::MARGEN);
        dialogo.set_escape_id(ID_CANCEL);
        aceptar.set_default();

        let resultado: Rc<RefCell<Option<Relay>>> = Rc::default();
        let (r, f, anterior) = (resultado.clone(), formulario.clone(), relay.clone());
        aceptar.on_click(move |_| {
            let relay = relay_de(&f.leer(), &anterior);
            match problema_relay(&relay, anterior.tiene_clave) {
                None => {
                    r.replace(Some(relay));
                    dialogo.end_modal(ID_OK);
                }
                Some((clave, mensaje)) => {
                    dialogos::error(&dialogo, T_REVISE, mensaje);
                    f.enfocar(clave, None);
                }
            }
        });

        dialogo.set_sizer(caja, true);
        dialogo.layout();
        formulario.recolocar_todo();
        dialogo.centre();
        formulario.enfocar_primero();
        {
            let _encima = dialogos::Encima::nueva(&dialogo);
            dialogo.show_modal();
        }
        dialogo.destroy();
        resultado.take()
    }
}

impl Control for Rc<CtrlRelays> {
    fn leer(&self) -> Option<Valor> {
        Some(Valor::Relays(self.relays.borrow().clone()))
    }

    fn poner(&self, valores: &Valores) {
        self.relays.replace(valores.relays().to_vec());
        self.dibujar(None, false);
    }

    /// El uso que se muestra depende de lo contestado arriba.
    fn actualizar(&self, _: Option<&str>, valores: &Valores) {
        let modo = valores.texto("relay_modo").to_owned();
        self.usos.replace(usos_relay(valores));
        if *self.modo.borrow() != modo {
            self.modo.replace(modo);
            self.dibujar(self.elegido(), false);
        }
    }

    fn enfocar(&self, indice: Option<usize>) {
        match indice.filter(|indice| *indice < self.relays.borrow().len()) {
            Some(indice) => self.dibujar(Some(indice), true),
            None if self.relays.borrow().is_empty() => self.anadir.set_focus(),
            None => self.lista.set_focus(),
        }
    }

    fn habilitado(&self) {
        self.actualizar_botones();
    }
}
