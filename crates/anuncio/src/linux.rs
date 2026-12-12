//! GTK: señales de ATK que Orca lee como anuncios.
//!
//! `notification` (ATK 2.50) lleva además la urgencia; `announcement`
//! (ATK 2.46) solo el texto. Se usa la más nueva que exista.

use std::ffi::{CString, c_char, c_int, c_uint, c_void};

#[link(name = "gtk-3")]
unsafe extern "C" {
    fn gtk_widget_get_accessible(widget: *mut c_void) -> *mut c_void;
}

#[link(name = "atk-1.0")]
unsafe extern "C" {
    fn atk_object_get_type() -> usize;
}

#[link(name = "gobject-2.0")]
unsafe extern "C" {
    fn g_signal_lookup(name: *const c_char, itype: usize) -> c_uint;
    fn g_signal_emit_by_name(instance: *mut c_void, detailed_signal: *const c_char, ...);
}

const ATK_LIVE_POLITE: c_int = 1;
const ATK_LIVE_ASSERTIVE: c_int = 2;

pub(crate) unsafe fn anunciar(ventana: *mut c_void, texto: &str, urgente: bool) -> bool {
    let Ok(texto) = CString::new(texto.replace('\0', " ")) else {
        return false;
    };
    unsafe {
        let accesible = gtk_widget_get_accessible(ventana);
        if accesible.is_null() {
            return false;
        }
        let tipo = atk_object_get_type();
        if g_signal_lookup(c"notification".as_ptr(), tipo) != 0 {
            let urgencia = if urgente {
                ATK_LIVE_ASSERTIVE
            } else {
                ATK_LIVE_POLITE
            };
            g_signal_emit_by_name(
                accesible,
                c"notification".as_ptr(),
                texto.as_ptr(),
                urgencia,
            );
            true
        } else if g_signal_lookup(c"announcement".as_ptr(), tipo) != 0 {
            g_signal_emit_by_name(accesible, c"announcement".as_ptr(), texto.as_ptr());
            true
        } else {
            false
        }
    }
}
