//! Un texto que puede ocupar más de un renglón: se parte al ancho de su
//! panel, y otra vez cuando la ventana cambia de tamaño.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wxdragon::event::{Event, EventType, WindowEventData, WxEvtHandler};
use wxdragon::prelude::*;

/// Con menos, el panel todavía no tiene su tamaño.
const ANCHO_MINIMO: i32 = 200;

struct Interno {
    padre: Panel,
    control: StaticText,
    /// Lo que dice, sin los saltos de renglón que se le agregan.
    texto: RefCell<String>,
    ancho: Cell<i32>,
}

#[derive(Clone)]
pub struct Parrafo(Rc<Interno>);

impl Parrafo {
    pub fn nuevo(padre: &Panel) -> Self {
        let control = StaticText::builder(padre).with_label("").build();
        let interno =
            Rc::new(Interno { padre: *padre, control, texto: RefCell::default(), ancho: Cell::new(0) });
        let i = interno.clone();
        // Antes de que el panel reacomode lo suyo: así cuenta el alto nuevo.
        padre.bind_internal(EventType::SIZE, move |evento: Event| {
            if i.padre.get_client_size().width != i.ancho.get() && !i.texto.borrow().is_empty() {
                i.partir();
            }
            WindowEventData::new(evento).skip(true);
        });
        Self(interno)
    }

    pub fn control(&self) -> StaticText {
        self.0.control
    }

    pub fn texto(&self) -> String {
        self.0.texto.borrow().clone()
    }

    /// Cambia el texto y reacomoda el panel. No toca nada si es el mismo:
    /// reescribirlo hace que el lector de pantalla lo repita.
    pub fn poner(&self, texto: &str) {
        if *self.0.texto.borrow() == texto {
            return;
        }
        self.0.texto.replace(texto.to_owned());
        self.0.partir();
        self.0.padre.layout();
    }
}

impl Interno {
    fn partir(&self) {
        let ancho = self.padre.get_client_size().width;
        self.ancho.set(ancho);
        // En un rótulo el «&» marca una tecla de acceso.
        self.control.set_label(&self.texto.borrow().replace('&', "&&"));
        // Con el mismo ancho que la vez anterior, wxWidgets no vuelve a
        // partir el texto aunque sea otro: primero se deshace.
        self.control.wrap(-1);
        if ancho >= ANCHO_MINIMO {
            self.control.wrap(ancho);
        }
    }
}
