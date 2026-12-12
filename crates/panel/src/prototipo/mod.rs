//! Secciones de prueba con datos de ejemplo, sin conexión a ningún servidor.
//!
//! Ensayan los controles que usará toda la aplicación, para comprobar con
//! los lectores de pantalla que se leen bien antes de construir el resto.

mod formulario;
mod tabla;
mod tarea;

use crate::ventana::Seccion;

/// Las secciones del prototipo.
pub fn secciones() -> Vec<Seccion> {
    vec![
        Seccion {
            nombre: "Tabla",
            crear: tabla::crear,
        },
        Seccion {
            nombre: "Formulario",
            crear: formulario::crear,
        },
        Seccion {
            nombre: "Tarea",
            crear: tarea::crear,
        },
    ]
}
