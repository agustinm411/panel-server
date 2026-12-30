//! Medidas de la interfaz, definidas una sola vez.
//!
//! Colores, fuentes y controles son los del sistema; aquí solo están los
//! márgenes y tamaños, en píxeles independientes de la densidad.
//!
//! Los botones van siempre en el mismo lugar: arriba, antes de lo que se
//! lista o se lee. En lo que se llena y se confirma (los formularios, los
//! privilegios de una base) van al final, como en un diálogo.

use wxdragon::prelude::{Orientation, WrapSizer, WrapSizerFlag};

/// Margen entre el borde de un panel o diálogo y su contenido.
pub const MARGEN: i32 = 12;

/// Separación entre controles vecinos.
pub const SEPARACION: i32 = 8;

/// Tamaño de la ventana principal al abrirse por primera vez.
pub const TAMANO_INICIAL: (i32, i32) = (1000, 680);

/// Tamaño por debajo del cual la ventana principal no se achica.
pub const TAMANO_MINIMO: (i32, i32) = (720, 480);

/// Ancho del cuadro en los diálogos que piden un solo texto.
pub const ANCHO_PEDIDO: i32 = 380;

/// Alto mínimo de una lista que comparte la sección con el panel de la
/// operación: cede lugar para que la salida se pueda leer.
pub const ALTO_LISTA: i32 = 60;

/// Alto mínimo de la salida de una operación: unas cuatro líneas.
pub const ALTO_SALIDA: i32 = 90;

/// Tamaño de los diálogos con texto largo (vistas previas, propiedades).
pub const TAMANO_DIALOGO_ANCHO: (i32, i32) = (640, 420);

/// Una fila de botones: los que no entran pasan al renglón siguiente. Cada
/// uno lleva `SEPARACION` a la derecha y abajo.
pub fn fila_de_botones() -> WrapSizer {
    WrapSizer::builder(Orientation::Horizontal).with_flags(WrapSizerFlag::RemoveLeadingSpaces).build()
}
