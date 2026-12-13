//! Trabajo en segundo plano que vuelve al hilo de la interfaz.
//!
//! La interfaz nunca espera a la red: lo que tarda corre en otro hilo y su
//! resultado se entrega de vuelta en el hilo de la interfaz, que es el único
//! que puede tocar los controles.
//!
//! Los resultados viajan por un canal. El hilo de la interfaz lo vacía con
//! [`atender`], que la ventana principal llama desde un temporizador.
//!
//! Dos reglas cuidan que un resultado no cambie lo que el usuario tiene
//! delante:
//!
//! - Mientras hay un diálogo modal abierto ([`Pausa`]) no se entrega nada:
//!   la lista sobre la que se está confirmando no cambia por debajo.
//! - Si se pide dos veces lo mismo, solo vale la respuesta del último pedido
//!   ([`Vigencia`]), llegue en el orden que llegue.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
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

thread_local! {
    /// Cuántos diálogos modales hay abiertos.
    static PAUSAS: Cell<usize> = const { Cell::new(0) };
}

/// Mientras exista, [`atender`] no entrega resultados. La toman los
/// diálogos modales mientras están abiertos.
pub struct Pausa(());

impl Pausa {
    pub fn nueva() -> Self {
        PAUSAS.set(PAUSAS.get() + 1);
        Self(())
    }
}

impl Drop for Pausa {
    fn drop(&mut self) {
        PAUSAS.set(PAUSAS.get().saturating_sub(1));
    }
}

/// Mientras exista, las pausas que había no cuentan: es para un diálogo
/// que necesita resultados de trabajos en fondo aunque se haya abierto
/// desde otro diálogo. Los diálogos que se abran encima vuelven a pausar.
pub struct Reanudar(usize);

impl Reanudar {
    pub fn nueva() -> Self {
        Self(PAUSAS.replace(0))
    }
}

impl Drop for Reanudar {
    fn drop(&mut self) {
        PAUSAS.set(PAUSAS.get() + self.0);
    }
}

/// Distingue el último pedido de los anteriores, para descartar respuestas
/// viejas que llegan tarde.
#[derive(Clone, Default)]
pub struct Vigencia(Rc<Cell<u64>>);

/// La marca de un pedido. Vale mientras no se haga otro.
pub struct Ficha {
    vigencia: Rc<Cell<u64>>,
    numero: u64,
}

impl Vigencia {
    /// Anota un pedido nuevo, que deja sin efecto a los anteriores.
    pub fn renovar(&self) -> Ficha {
        self.0.set(self.0.get() + 1);
        Ficha { vigencia: self.0.clone(), numero: self.0.get() }
    }
}

impl Ficha {
    pub fn vigente(&self) -> bool {
        self.vigencia.get() == self.numero
    }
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

/// Llama a `hacer` en el hilo de la interfaz un momento después, fuera
/// del manejador de evento en curso. Para lo que destruye el control que
/// lo pidió (desconectar desde un botón de una sección).
pub fn luego(hacer: impl FnOnce() + 'static) {
    en_fondo(|| (), move |()| hacer());
}

/// Entrega los resultados que hayan llegado. Se llama desde el hilo de la
/// interfaz. Devuelve cuántos entregó. Con un diálogo modal abierto no
/// entrega ninguno: quedan para cuando se cierre.
pub fn atender() -> usize {
    let mut entregados = 0;
    loop {
        if PAUSAS.get() > 0 {
            return entregados;
        }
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

        // Con un diálogo modal abierto no se entrega nada: lo que el
        // usuario está confirmando no puede cambiar por debajo.
        let en_pausa = Rc::new(Cell::new(0));
        let destino = en_pausa.clone();
        let pausa = Pausa::nueva();
        let anidada = Pausa::nueva();
        en_fondo(|| 9, move |v| destino.set(v));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(atender(), 0);
        drop(anidada);
        assert_eq!(atender(), 0, "sigue en pausa mientras quede un diálogo");
        assert_eq!(en_pausa.get(), 0);
        drop(pausa);
        atender_hasta(|| en_pausa.get() == 9);

        // Un diálogo que necesita resultados levanta la pausa mientras dura.
        let llegado = Rc::new(Cell::new(0));
        let destino = llegado.clone();
        let pausa = Pausa::nueva();
        {
            let _reanudar = Reanudar::nueva();
            en_fondo(|| 4, move |v| destino.set(v));
            atender_hasta(|| llegado.get() == 4);
            // Un diálogo abierto encima vuelve a pausar.
            let encima = Pausa::nueva();
            let destino = llegado.clone();
            en_fondo(|| 5, move |v| destino.set(v));
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(atender(), 0);
            drop(encima);
            atender_hasta(|| llegado.get() == 5);
        }
        // Al terminar, la pausa de antes sigue valiendo.
        let destino = llegado.clone();
        en_fondo(|| 6, move |v| destino.set(v));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(atender(), 0);
        drop(pausa);
        atender_hasta(|| llegado.get() == 6);
    }

    #[test]
    fn solo_vale_el_ultimo_pedido() {
        let vigencia = Vigencia::default();
        let primero = vigencia.renovar();
        assert!(primero.vigente());
        let segundo = vigencia.renovar();
        assert!(!primero.vigente(), "un pedido más nuevo deja sin efecto al anterior");
        assert!(segundo.vigente());
    }
}
