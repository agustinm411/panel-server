//! Teclas que un control atiende por su cuenta, con sus modificadores.
//!
//! El evento de teclado propio de la lista (`on_key_down` de `ListCtrl`)
//! no trae ni la tecla ni los modificadores; el de la ventana sí, pero
//! `ListCtrl` no lo ofrece: se enlaza a mano.

use std::cell::Cell;
use std::time::{Duration, Instant};

use wxdragon::event::{Event, EventType, MenuEvents, WindowEventData, WxEvtHandler};
use wxdragon::geometry::Point;

/// Una tecla recién pulsada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tecla {
    pub codigo: i32,
    /// Control (en macOS, Comando).
    pub control: bool,
    pub alt: bool,
}

/// Llama a `atender` con cada tecla que se pulse con el foco en `control`.
/// Si devuelve `true` la tecla queda atendida; si no, sigue su camino.
pub fn al_pulsar(control: &impl WxEvtHandler, atender: impl Fn(Tecla) -> bool + 'static) {
    control.bind_internal(EventType::KEY_DOWN, move |evento: Event| {
        let datos = WindowEventData::new(evento);
        let atendida = match &datos {
            WindowEventData::Keyboard(tecla) => tecla.get_key_code().is_some_and(|codigo| {
                atender(Tecla { codigo, control: tecla.control_down() || tecla.cmd_down(), alt: tecla.alt_down() })
            }),
            _ => false,
        };
        datos.skip(!atendida);
    });
}

/// Llama a `atender` cada vez que `control` recibe el foco.
pub fn al_enfocar(control: &impl WxEvtHandler, atender: impl Fn() + 'static) {
    control.bind_internal(EventType::SET_FOCUS, move |evento: Event| {
        atender();
        WindowEventData::new(evento).skip(true);
    });
}

/// Un pedido de menú tan seguido del cierre del anterior es el mismo.
const REPETICION: Duration = Duration::from_millis(50);

/// Llama a `abrir` cuando se pide el menú contextual de `control`: con la
/// tecla Aplicaciones, Mayúsculas+F10 o el botón derecho del ratón. Trae
/// la posición en la pantalla, o nada si se pidió desde el teclado.
pub fn al_pedir_menu<C: WxEvtHandler>(control: &C, abrir: impl Fn(Option<Point>) + 'static) {
    // GTK lo pide dos veces: la segunda llega al cerrarse el menú, que
    // volvería a abrirse.
    let cerrado: Cell<Option<Instant>> = Cell::new(None);
    ConMenus(control).on_context_menu(move |evento| {
        if cerrado.get().is_some_and(|cuando| cuando.elapsed() < REPETICION) {
            return;
        }
        abrir(evento.get_context_position());
        cerrado.set(Some(Instant::now()));
    });
}

/// Un control cualquiera con los eventos de menú, que algunos (la lista)
/// no ofrecen: así se lee la posición del pedido de menú contextual.
struct ConMenus<'a, C: WxEvtHandler>(&'a C);

impl<C: WxEvtHandler> WxEvtHandler for ConMenus<'_, C> {
    unsafe fn get_event_handler_ptr(&self) -> *mut wxdragon::ffi::wxd_EvtHandler_t {
        // SAFETY: es el manejador del mismo control, que sigue vivo.
        unsafe { self.0.get_event_handler_ptr() }
    }
}

impl<C: WxEvtHandler> MenuEvents for ConMenus<'_, C> {}

/// Llama a `atender` con el identificador del elemento que se eligió en un
/// menú abierto sobre `control`. Si devuelve `false`, el pedido sigue su
/// camino hacia la ventana.
pub fn al_elegir_del_menu(control: &impl WxEvtHandler, atender: impl Fn(i32) -> bool + 'static) {
    control.bind_internal(EventType::MENU, move |evento: Event| {
        let atendido = atender(evento.get_id());
        evento.skip(!atendido);
    });
}
