//! Anuncios al lector de pantalla sin mover el foco.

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
