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

    /// Pasa a falso cuando la ventana se destruye. Para lo que llega
    /// tarde y tocaría controles que ya no existen.
    pub fn vivo(&self) -> Rc<Cell<bool>> {
        self.vivo.clone()
    }
}

/// Cada cuánto se entregan los resultados de los trabajos en fondo, en
/// milisegundos.
pub const PERIODO_ATENCION: i32 = 50;

/// Entrega los resultados de los trabajos en fondo mientras `dialogo` está
/// abierto, con un reloj propio. Hace falta en los diálogos que esperan
/// resultados: si el diálogo se abrió al entregar otro resultado, el
/// reloj de la ventana principal está a medio sonar y no vuelve a hacerlo
/// hasta que el diálogo se cierre.
pub fn atender_en(dialogo: &wxdragon::prelude::Dialog) -> Atencion {
    let reloj = Reloj::nuevo(dialogo);
    reloj.on_tick(|_| {
        crate::hilo::atender();
    });
    reloj.start(PERIODO_ATENCION, false);
    Atencion(reloj)
}

/// El reloj de [`atender_en`]: se para al soltarlo, aunque el diálogo
/// siga existiendo.
pub struct Atencion(Reloj<wxdragon::prelude::Dialog>);

impl Drop for Atencion {
    fn drop(&mut self) {
        self.0.stop();
    }
}
