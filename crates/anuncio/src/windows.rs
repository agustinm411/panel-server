//! Windows: notificación de UI Automation, que leen NVDA y JAWS.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{SysAllocString, SysFreeString};
use windows_sys::Win32::UI::Accessibility::{
    NotificationKind_Other, NotificationProcessing_ImportantAll,
    NotificationProcessing_ImportantMostRecent, UiaHostProviderFromHwnd, UiaRaiseNotificationEvent,
};

/// Identifica los anuncios de esta aplicación ante el lector de pantalla.
const ACTIVIDAD: &str = "panel-admin.estado";

fn ancho(texto: &str) -> Vec<u16> {
    texto
        .encode_utf16()
        .filter(|&u| u != 0)
        .chain(std::iter::once(0))
        .collect()
}

/// Libera una interfaz COM llamando a `IUnknown::Release`.
unsafe fn liberar(interfaz: *mut c_void) {
    type Release = unsafe extern "system" fn(*mut c_void) -> u32;
    unsafe {
        // La tabla de IUnknown: QueryInterface, AddRef, Release.
        let tabla = *(interfaz as *mut *const Release);
        (*tabla.add(2))(interfaz);
    }
}

pub(crate) unsafe fn anunciar(ventana: *mut c_void, texto: &str, urgente: bool) -> bool {
    unsafe {
        let mut proveedor: *mut c_void = std::ptr::null_mut();
        if UiaHostProviderFromHwnd(ventana as _, &mut proveedor as *mut _ as _) < 0
            || proveedor.is_null()
        {
            return false;
        }
        let mensaje = SysAllocString(ancho(texto).as_ptr());
        let actividad = SysAllocString(ancho(ACTIVIDAD).as_ptr());
        let proceso = if urgente {
            NotificationProcessing_ImportantAll
        } else {
            NotificationProcessing_ImportantMostRecent
        };
        let resultado = UiaRaiseNotificationEvent(
            proveedor as _,
            NotificationKind_Other,
            proceso,
            mensaje,
            actividad,
        );
        SysFreeString(mensaje);
        SysFreeString(actividad);
        liberar(proveedor);
        resultado >= 0
    }
}
