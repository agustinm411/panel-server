//! Trabajo en segundo plano que vuelve al hilo de la interfaz.
//!
//! La interfaz nunca espera a la red: lo que tarda corre en otro hilo y su
//! resultado se entrega de vuelta en el hilo de la interfaz, que es el único
//! que puede tocar los controles.
//!
//! Los resultados viajan por un canal. El hilo de la interfaz lo vacía con
//! [`atender`], que la ventana principal llama desde un temporizador.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, OnceLock};

type Resultado = Box<dyn Any + Send>;
type AlVolver = Box<dyn FnOnce(Resultado)>;

struct Vuelta {
    proximo: u64,
    pendientes: HashMap<u64, AlVolver>,
    recibidor: Option<Receiver<(u64, Resultado)>>,
}

thread_local! {
    /// Lo que espera cada trabajo en curso. Solo existe en el hilo de la
    /// interfaz, que es donde corren las continuaciones.
    static VUELTA: RefCell<Vuelta> = RefCell::new(Vuelta {
        proximo: 0,
        pendientes: HashMap::new(),
        recibidor: None,
    });
}

static ENVIADOR: OnceLock<Mutex<Sender<(u64, Resultado)>>> = OnceLock::new();

/// Prepara el canal. Se llama una vez, desde el hilo de la interfaz, antes
/// del primer [`en_fondo`].
pub fn iniciar() {
    let (enviador, recibidor) = mpsc::channel();
    if ENVIADOR.set(Mutex::new(enviador)).is_ok() {
        VUELTA.with_borrow_mut(|v| v.recibidor = Some(recibidor));
    }
}

/// Corre `trabajo` en un hilo aparte y entrega lo que devuelva a `al_volver`
/// en el hilo de la interfaz.
///
/// Se llama desde el hilo de la interfaz. Si `trabajo` entra en pánico,
/// `al_volver` no se llama.
pub fn en_fondo<T: Send + 'static>(
    trabajo: impl FnOnce() -> T + Send + 'static,
    al_volver: impl FnOnce(T) + 'static,
) {
    let id = VUELTA.with_borrow_mut(|v| {
        v.proximo += 1;
        let continuar: AlVolver = Box::new(move |resultado| {
            if let Ok(valor) = resultado.downcast::<T>() {
                al_volver(*valor);
            }
        });
        v.pendientes.insert(v.proximo, continuar);
        v.proximo
    });
    let enviador = ENVIADOR
        .get()
        .expect("hilo::iniciar no se llamó")
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    std::thread::spawn(move || {
        let resultado: Resultado = Box::new(trabajo());
        // Si la ventana ya se cerró no hay a quién avisar.
        let _ = enviador.send((id, resultado));
    });
}

/// Entrega los resultados que hayan llegado. Se llama desde el hilo de la
/// interfaz. Devuelve cuántos entregó.
pub fn atender() -> usize {
    let mut entregados = 0;
    loop {
        // La continuación se saca antes de llamarla: puede lanzar otro
        // trabajo, y eso vuelve a tomar prestado el estado.
        let siguiente = VUELTA.with_borrow_mut(|v| {
            let (id, resultado) = v.recibidor.as_ref()?.try_recv().ok()?;
            Some((v.pendientes.remove(&id)?, resultado))
        });
        match siguiente {
            Some((continuar, resultado)) => {
                continuar(resultado);
                entregados += 1;
            }
            None => return entregados,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    fn atender_hasta(condicion: impl Fn() -> bool) {
        let limite = Instant::now() + Duration::from_secs(5);
        while !condicion() {
            assert!(Instant::now() < limite, "no llegó el resultado");
            atender();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    // Un solo test: el canal pertenece al hilo que llamó a `iniciar`, como
    // en el programa, donde ese hilo es el de la interfaz.
    #[test]
    fn el_resultado_vuelve_al_hilo_que_lo_pidio() {
        iniciar();
        let este = std::thread::current().id();

        let recibido = Rc::new(Cell::new(0));
        let destino = recibido.clone();
        en_fondo(
            move || {
                assert_ne!(std::thread::current().id(), este);
                21 * 2
            },
            move |valor| {
                assert_eq!(std::thread::current().id(), este);
                destino.set(valor);
            },
        );
        atender_hasta(|| recibido.get() == 42);

        // Una continuación puede lanzar otro trabajo.
        let encadenado = Rc::new(Cell::new(0));
        let destino = encadenado.clone();
        en_fondo(|| 1, move |a| en_fondo(move || a + 1, move |b| destino.set(b)));
        atender_hasta(|| encadenado.get() == 2);

        // Un trabajo que entra en pánico no llama a su continuación ni
        // impide los siguientes.
        let tras_panico = Rc::new(Cell::new(0));
        let destino = tras_panico.clone();
        en_fondo(|| -> i32 { panic!("falla a propósito") }, |_| unreachable!());
        en_fondo(|| 7, move |v| destino.set(v));
        atender_hasta(|| tras_panico.get() == 7);
    }
}
