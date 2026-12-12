//! macOS: pedido de anuncio de accesibilidad, que lee VoiceOver.

use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{msg_send, sel};
use objc2_app_kit::{
    NSAccessibilityAnnouncementKey, NSAccessibilityAnnouncementRequestedNotification,
    NSAccessibilityPostNotificationWithUserInfo, NSAccessibilityPriorityKey,
    NSAccessibilityPriorityLevel,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString};

pub(crate) unsafe fn anunciar(ventana: *mut c_void, texto: &str, urgente: bool) -> bool {
    let prioridad = if urgente {
        NSAccessibilityPriorityLevel::High
    } else {
        NSAccessibilityPriorityLevel::Medium
    };
    unsafe {
        let Some(vista) = (ventana as *mut AnyObject).as_ref() else {
            return false;
        };
        let texto: Retained<AnyObject> =
            Retained::into_super(Retained::into_super(NSString::from_str(texto)));
        let prioridad: Retained<AnyObject> = Retained::into_super(Retained::into_super(
            Retained::into_super(NSNumber::new_isize(prioridad.0)),
        ));
        let datos = NSDictionary::from_retained_objects(
            &[NSAccessibilityAnnouncementKey, NSAccessibilityPriorityKey],
            &[texto, prioridad],
        );
        // wxWidgets entrega la vista de contenido del marco. VoiceOver
        // atiende el pedido cuando viene de la ventana, así que se publica
        // sobre ella; si no se la puede obtener, sobre lo recibido.
        let ventana_ns: Option<Retained<AnyObject>> = if vista.class().responds_to(sel!(window)) {
            msg_send![vista, window]
        } else {
            None
        };
        let elemento: &AnyObject = ventana_ns.as_deref().unwrap_or(vista);
        NSAccessibilityPostNotificationWithUserInfo(
            elemento,
            NSAccessibilityAnnouncementRequestedNotification,
            Some(&datos),
        );
        true
    }
}
