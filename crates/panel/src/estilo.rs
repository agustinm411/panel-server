//! Medidas de la interfaz, definidas una sola vez.
//!
//! Colores, fuentes y controles son los del sistema; aquí solo están los
//! márgenes y tamaños, en píxeles independientes de la densidad.

/// Margen entre el borde de un panel o diálogo y su contenido.
pub const MARGEN: i32 = 12;

/// Separación entre controles vecinos.
pub const SEPARACION: i32 = 8;

/// Ancho inicial de la lista de secciones.
pub const ANCHO_LISTA_SECCIONES: i32 = 200;

/// Tamaño de la ventana principal al abrirse por primera vez.
pub const TAMANO_INICIAL: (i32, i32) = (1000, 680);

/// Tamaño por debajo del cual la ventana principal no se achica.
pub const TAMANO_MINIMO: (i32, i32) = (720, 480);

/// Tamaño de los diálogos con texto largo (vistas previas, propiedades).
pub const TAMANO_DIALOGO_ANCHO: (i32, i32) = (640, 420);
