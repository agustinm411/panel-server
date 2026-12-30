//! Anuncios al lector de pantalla sin mover el foco.
//!
//! Todo cambio de estado («Conectado», el avance de una tarea, un error)
//! pasa por aquí: queda escrito en la barra de estado, para quien ve, y se
//! entrega al lector de pantalla, para quien no.

use crate::reloj::Reloj;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use wxdragon::prelude::*;

/// Cuánto espera un anuncio antes de entregarse al lector de pantalla.
///
/// Los lectores cortan lo que están diciendo cuando cambia el foco. Muchos
/// anuncios salen pegados a un cambio de foco (se cierra un diálogo, el foco
/// va al campo con el error): con esta espera el anuncio llega después y no
/// se pierde.
const ESPERA_MS: i32 = 150;

/// Los anuncios que esperan su momento.
#[derive(Default)]
struct Cola(Vec<(String, bool)>);

impl Cola {
    /// Agrega un anuncio. Devuelve true si la cola estaba vacía, es decir,
    /// si hay que poner en marcha la espera.
    fn agregar(&mut self, texto: &str, urgente: bool) -> bool {
        let vacia = self.0.is_empty();
        if urgente {
            self.0.clear();
        }
        self.0.push((texto.to_string(), urgente));
        vacia
    }

    fn vaciar(&mut self) -> Vec<(String, bool)> {
        std::mem::take(&mut self.0)
    }
}

/// Dice los cambios de estado. Se copia libremente: todas las copias hablan
/// por la misma ventana.
#[derive(Clone)]
pub struct Anunciador {
    barra: StatusBar,
    /// El campo de la barra de estado donde se escribe.
    campo: usize,
    ultimo: Rc<RefCell<String>>,
    cola: Rc<RefCell<Cola>>,
    espera: Rc<Reloj<Frame>>,
}

impl Anunciador {
    /// `campo` es el campo de la barra de estado donde queda escrito el
    /// último anuncio.
    pub fn nuevo(marco: &Frame, barra: &StatusBar, campo: usize) -> Self {
        let cola: Rc<RefCell<Cola>> = Rc::default();
        let espera = Rc::new(Reloj::nuevo(marco));
        let pendientes = cola.clone();
        let marco = *marco;
        espera.on_tick(move |_| {
            let anuncios = pendientes.borrow_mut().vaciar();
            for (texto, urgente) in anuncios {
                // Si el sistema no acepta el anuncio no hay nada que hacer:
                // el texto ya está en la barra de estado.
                // SAFETY: el marco vive mientras vive la aplicación y esto
                // corre en el hilo de la interfaz.
                let _ = unsafe { ::anuncio::anunciar(marco.get_handle(), &texto, urgente) };
            }
        });
        Self { barra: *barra, campo, ultimo: Rc::default(), cola, espera }
    }

    /// Anuncia `texto` cuando el lector termine lo que esté diciendo.
    pub fn anunciar(&self, texto: &str) {
        self.decir(texto, false);
    }

    /// Anuncia `texto` interrumpiendo lo que se esté leyendo. Para errores.
    pub fn anunciar_urgente(&self, texto: &str) {
        self.decir(texto, true);
    }

    /// Agrega `texto` a lo que dice el lector sin escribirlo en la barra:
    /// para lo que ya se ve en otra parte y no debe tapar el resultado de
    /// una operación.
    pub fn agregar(&self, texto: &str) {
        self.encolar(&en_un_renglon(texto), false);
    }

    /// Lo último que se escribió en la barra.
    pub fn ultimo(&self) -> String {
        self.ultimo.borrow().clone()
    }

    fn decir(&self, texto: &str, urgente: bool) {
        let renglon = en_un_renglon(texto);
        self.barra.set_status_text(&renglon, self.campo);
        self.encolar(&renglon, urgente);
        self.ultimo.replace(renglon);
    }

    fn encolar(&self, renglon: &str, urgente: bool) {
        if self.cola.borrow_mut().agregar(renglon, urgente) {
            self.espera.start(ESPERA_MS, true);
        }
    }
}

/// La barra de estado tiene un solo renglón.
fn en_un_renglon(texto: &str) -> String {
    texto.split_whitespace().collect::<Vec<_>>().join(" ")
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
    fn los_anuncios_esperan_en_orden() {
        let mut cola = Cola::default();
        assert!(cola.agregar("uno", false), "el primero pone en marcha la espera");
        assert!(!cola.agregar("dos", false));
        assert_eq!(cola.vaciar(), vec![("uno".to_string(), false), ("dos".to_string(), false)]);
        assert!(cola.vaciar().is_empty());
        assert!(cola.agregar("tres", false));
    }

    #[test]
    fn lo_urgente_reemplaza_lo_que_esperaba() {
        // Un anuncio urgente interrumpe: lo anterior no llegaría a oírse.
        let mut cola = Cola::default();
        cola.agregar("uno", false);
        cola.agregar("error", true);
        cola.agregar("dos", false);
        assert_eq!(cola.vaciar(), vec![("error".to_string(), true), ("dos".to_string(), false)]);
    }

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
