//! Teclas que un control atiende por su cuenta, con sus modificadores.
//!
//! El evento de teclado propio de la lista (`on_key_down` de `ListCtrl`)
//! no trae ni la tecla ni los modificadores; el de la ventana sí, pero
//! `ListCtrl` no lo ofrece: se enlaza a mano.

use wxdragon::event::{Event, EventType, WindowEventData, WxEvtHandler};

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
