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
    aviso: Arc<tokio::sync::Notify>,
}

impl Cancelacion {
    pub fn nueva() -> Self {
        Self::default()
    }

    /// Pide cortar la operación. Se puede llamar desde cualquier hilo.
    pub fn cancelar(&self) {
        self.pedida.store(true, Ordering::SeqCst);
        self.aviso.notify_waiters();
    }

    pub fn cancelada(&self) -> bool {
        self.pedida.load(Ordering::SeqCst)
    }

    /// Termina cuando se pide cancelar, aunque ya se hubiera pedido.
    pub(crate) async fn esperar(&self) {
        loop {
            let aviso = self.aviso.notified();
            tokio::pin!(aviso);
            // Apuntarse antes de mirar: un `cancelar` entre medio no se pierde.
            aviso.as_mut().enable();
            if self.cancelada() {
                return;
            }
            aviso.await;
        }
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
    fn esperar_termina_al_cancelar_y_si_ya_estaba_cancelada() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let a = Cancelacion::nueva();
        let b = a.clone();
        let hilo = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            b.cancelar();
        });
        runtime.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(2), a.esperar())
                .await
                .expect("no avisó");
            tokio::time::timeout(std::time::Duration::from_secs(2), a.esperar())
                .await
                .expect("ya cancelada");
        });
        hilo.join().unwrap();
    }

    #[test]
    fn las_copias_comparten_el_pedido() {
        let a = Cancelacion::nueva();
        let b = a.clone();
        a.cancelar();
        assert!(b.cancelada());
    }
}
