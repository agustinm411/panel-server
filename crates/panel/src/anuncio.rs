//! Anuncios al lector de pantalla sin mover el foco.
//!
//! Todo cambio de estado («Conectado», el avance de una tarea, un error)
//! pasa por aquí: queda escrito en la barra de estado, para quien ve, y se
//! entrega al lector de pantalla, para quien no.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use wxdragon::prelude::*;

/// Dice los cambios de estado. Se copia libremente: todas las copias hablan
/// por la misma ventana.
#[derive(Clone)]
pub struct Anunciador {
    marco: Frame,
    barra: StatusBar,
    ultimo: Rc<RefCell<String>>,
}

impl Anunciador {
    pub fn nuevo(marco: &Frame, barra: &StatusBar) -> Self {
        Self { marco: *marco, barra: *barra, ultimo: Rc::default() }
    }

    /// Anuncia `texto` cuando el lector termine lo que esté diciendo.
    pub fn anunciar(&self, texto: &str) {
        self.decir(texto, false);
    }

    /// Anuncia `texto` interrumpiendo lo que se esté leyendo. Para errores.
    pub fn anunciar_urgente(&self, texto: &str) {
        self.decir(texto, true);
    }

    /// Lo último que se anunció.
    pub fn ultimo(&self) -> String {
        self.ultimo.borrow().clone()
    }

    fn decir(&self, texto: &str, urgente: bool) {
        // La barra de estado tiene un solo renglón.
        let renglon = texto.split_whitespace().collect::<Vec<_>>().join(" ");
        self.barra.set_status_text(&renglon, 0);
        self.ultimo.replace(renglon.clone());
        // Si el sistema no acepta el anuncio no hay nada que hacer: el
        // texto ya está en la barra de estado.
        // SAFETY: el marco vive mientras vive la aplicación y esto corre en
        // el hilo de la interfaz, que es el único que tiene un Anunciador.
        let _ = unsafe { ::anuncio::anunciar(self.marco.get_handle(), &renglon, urgente) };
    }
}

/// Evita saturar al lector de pantalla con el avance de una tarea.
///
/// Deja pasar un anuncio si no es vacío, no repite el anterior y pasó el
/// intervalo desde el último que se dijo.
pub struct Limitador {
    intervalo: Duration,
    ultimo: Option<(Instant, String)>,
}

impl Limitador {
    pub fn nuevo(intervalo: Duration) -> Self {
        Self { intervalo, ultimo: None }
    }

    /// True si `texto` debe anunciarse en el momento `ahora`; en ese caso
    /// queda anotado como el último dicho.
    pub fn debe_anunciar(&mut self, ahora: Instant, texto: &str) -> bool {
        if texto.trim().is_empty() {
            return false;
        }
        if let Some((cuando, dicho)) = &self.ultimo
            && (dicho == texto || ahora.saturating_duration_since(*cuando) < self.intervalo)
        {
            return false;
        }
        self.ultimo = Some((ahora, texto.to_string()));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn el_primero_se_anuncia() {
        let mut l = Limitador::nuevo(Duration::from_secs(3));
        assert!(l.debe_anunciar(Instant::now(), "10 %"));
    }

    #[test]
    fn una_rafaga_no_satura() {
        let t0 = Instant::now();
        let mut l = Limitador::nuevo(Duration::from_secs(3));
        assert!(l.debe_anunciar(t0, "10 %"));
        assert!(!l.debe_anunciar(t0 + Duration::from_secs(1), "11 %"));
        assert!(!l.debe_anunciar(t0 + Duration::from_millis(2999), "12 %"));
        assert!(l.debe_anunciar(t0 + Duration::from_secs(3), "40 %"));
    }

    #[test]
    fn lo_repetido_no_se_vuelve_a_decir() {
        let t0 = Instant::now();
        let mut l = Limitador::nuevo(Duration::from_secs(3));
        assert!(l.debe_anunciar(t0, "40 %"));
        assert!(!l.debe_anunciar(t0 + Duration::from_secs(9), "40 %"));
    }

    #[test]
    fn lo_vacio_no_se_anuncia() {
        let mut l = Limitador::nuevo(Duration::from_secs(3));
        assert!(!l.debe_anunciar(Instant::now(), ""));
        assert!(!l.debe_anunciar(Instant::now(), "  "));
    }

    #[test]
    fn lo_rechazado_no_cuenta_como_anunciado() {
        let t0 = Instant::now();
        let mut l = Limitador::nuevo(Duration::from_secs(3));
        assert!(l.debe_anunciar(t0, "a"));
        assert!(!l.debe_anunciar(t0 + Duration::from_secs(1), "b"));
        // "b" se rechazó por tiempo: cuando pasa el intervalo sí se dice.
        assert!(l.debe_anunciar(t0 + Duration::from_secs(3), "b"));
    }
}
