//! Pedido de cancelación compartido entre la interfaz y el hilo que trabaja.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Permite abortar desde la interfaz una operación que corre en otro hilo.
///
/// Comprimir una carpeta grande puede llevar horas, así que la operación
/// tiene que poder cortarse. Las copias comparten el mismo pedido.
#[derive(Debug, Clone, Default)]
pub struct Cancelacion {
    pedida: Arc<AtomicBool>,
}

impl Cancelacion {
    pub fn nueva() -> Self {
        Self::default()
    }

    /// Pide cortar la operación. Se puede llamar desde cualquier hilo.
    pub fn cancelar(&self) {
        self.pedida.store(true, Ordering::SeqCst);
    }

    pub fn cancelada(&self) -> bool {
        self.pedida.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empieza_sin_cancelar() {
        assert!(!Cancelacion::nueva().cancelada());
    }

    #[test]
    fn las_copias_comparten_el_pedido() {
        let a = Cancelacion::nueva();
        let b = a.clone();
        a.cancelar();
        assert!(b.cancelada());
    }
}
