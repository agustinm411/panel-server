//! En Windows incrusta el manifiesto de la aplicación: sin él no hay
//! controles comunes modernos (los que los lectores de pantalla conocen),
//! ni nitidez en pantallas de alta densidad, ni tema oscuro.

use embed_manifest::manifest::{ActiveCodePage, DpiAwareness, Setting, SupportedOS::*};
use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Vale también al compilar para Windows desde otro sistema.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifiesto = new_manifest("PanelDeAdministracion.Escritorio")
        .supported_os(Windows7..=Windows10)
        .active_code_page(ActiveCodePage::Utf8)
        .dpi_awareness(DpiAwareness::PerMonitorV2)
        .long_path_aware(Setting::Enabled);
    // Sin manifiesto el programa no es el que se quiere entregar: mejor
    // que la compilación falle a que salga un ejecutable a medias.
    embed_manifest(manifiesto).expect("no se pudo incrustar el manifiesto de Windows");
}
