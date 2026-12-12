//! Entrega un texto al lector de pantalla sin mover el foco.
//!
//! Cada sistema tiene su mecanismo; este crate los esconde detrás de una
//! sola función. No depende de la biblioteca de interfaz: recibe el
//! identificador nativo de la ventana (`HWND`, `NSView*`, `GtkWidget*`).

use std::ffi::c_void;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

/// Pide al lector de pantalla que diga `texto`.
///
/// `ventana` es el identificador nativo de una ventana de la aplicación.
/// Con `urgente` el anuncio interrumpe lo que se esté leyendo; sin él, se
/// dice cuando el lector termina y reemplaza a un anuncio anterior que
/// todavía no se haya dicho.
///
/// Devuelve `false` si el sistema no aceptó el pedido. No es un error: sin
/// lector de pantalla en marcha no hay a quién decírselo.
///
/// # Safety
/// `ventana` tiene que ser nulo o el identificador de una ventana viva, y la
/// llamada tiene que hacerse desde el hilo de la interfaz.
pub unsafe fn anunciar(ventana: *mut c_void, texto: &str, urgente: bool) -> bool {
    if ventana.is_null() || texto.trim().is_empty() {
        return false;
    }
    #[cfg(windows)]
    {
        unsafe { windows::anunciar(ventana, texto, urgente) }
    }
    #[cfg(target_os = "macos")]
    {
        unsafe { macos::anunciar(ventana, texto, urgente) }
    }
    #[cfg(target_os = "linux")]
    {
        unsafe { linux::anunciar(ventana, texto, urgente) }
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = urgente;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_ventana_no_se_anuncia() {
        assert!(!unsafe { anunciar(std::ptr::null_mut(), "hola", false) });
    }

    #[test]
    fn texto_vacio_no_se_anuncia() {
        let mut algo = 0u8;
        let falso = &mut algo as *mut u8 as *mut c_void;
        assert!(!unsafe { anunciar(falso, "  ", true) });
    }
}
