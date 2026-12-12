//! Temporizador que se apaga solo cuando se destruye su ventana.
//!
//! Un `wxTimer` que sigue corriendo después de destruida la ventana que
//! recibe sus avisos escribe en memoria liberada. En Windows eso termina el
//! programa al cerrar.

use std::cell::Cell;
use std::rc::Rc;

use wxdragon::event::{Event, WindowEventData, WindowEvents, WxEvtHandler};
use wxdragon::timer::Timer;

pub struct Reloj<W: WxEvtHandler> {
    timer: Rc<Timer<W>>,
    vivo: Rc<Cell<bool>>,
}

impl<W: WxEvtHandler + WindowEvents + 'static> Reloj<W> {
    pub fn nuevo(duenio: &W) -> Self {
        let timer = Rc::new(Timer::new(duenio));
        let vivo = Rc::new(Cell::new(true));
        // SAFETY: solo se usa para comparar direcciones.
        let propio = unsafe { duenio.get_event_handler_ptr() } as usize;
        let (t, v) = (timer.clone(), vivo.clone());
        duenio.on_destroy(move |datos| {
            // La destrucción de un hijo también pasa por aquí.
            if let WindowEventData::General(evento) = &datos
                && evento.event_object_ptr() as usize == propio
            {
                v.set(false);
                t.stop();
            }
            datos.skip(true);
        });
        Self { timer, vivo }
    }

    pub fn on_tick(&self, al_sonar: impl FnMut(Event) + 'static) {
        self.timer.on_tick(al_sonar);
    }

    /// No hace nada si la ventana ya no existe.
    pub fn start(&self, milisegundos: i32, una_vez: bool) {
        if self.vivo.get() {
            self.timer.start(milisegundos, una_vez);
        }
    }

    pub fn stop(&self) {
        self.timer.stop();
    }
}
