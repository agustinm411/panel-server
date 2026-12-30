//! Lo que muestra «Atajos de teclado» (F1): las teclas de la sección que se
//! está viendo y las de toda la ventana.
//!
//! La parte de la sección sale de sus acciones y de sus rótulos, los mismos
//! que arman el menú y los controles: no puede quedar desactualizada.

use crate::panel_tarea;
use crate::ventana::{Accion, tecla_de_acceso};

pub const TITULO: &str = "Atajos de teclado";

/// Una tecla que la sección atiende y que no es de ninguna acción: qué
/// hace y cuál es.
pub type Otra = (&'static str, &'static str);

/// Lo que se está viendo.
pub struct Vista<'a> {
    pub nombre: &'a str,
    pub acciones: &'a [Accion],
    pub rotulos: &'a [&'static str],
    pub otras: &'a [Otra],
    /// Cuántas secciones hay a la vista; ninguna antes de conectar.
    pub secciones: usize,
    /// La ventana tiene el menú «Conexión».
    pub con_conexion: bool,
}

/// Una tecla como se la nombra en el sistema: en macOS, Cmd ocupa el lugar
/// de Ctrl. `None` si ahí no existe: macOS no tiene teclas de acceso.
fn nombrar(tecla: &str, mac: bool) -> Option<String> {
    if mac && tecla.starts_with("Alt+") && tecla.chars().count() == 5 {
        return None;
    }
    let tecla = tecla.replace("Shift", "Mayús").replace("Enter", "Intro");
    Some(if mac { tecla.replace("Ctrl", "Cmd") } else { tecla })
}

/// Un rótulo sin su tecla de acceso ni la puntuación del final.
fn limpio(rotulo: &str) -> String {
    let texto = rotulo.replace("&&", "\0").replace('&', "").replace('\0', "&");
    texto.trim_end_matches([':', '…']).to_owned()
}

/// Los renglones «qué: teclas». Lo que tiene más de una va en uno solo.
#[derive(Default)]
struct Grupo(Vec<(String, Vec<String>)>);

impl Grupo {
    fn agregar(&mut self, que: &str, tecla: Option<String>) {
        let Some(tecla) = tecla else {
            return;
        };
        let que = limpio(que);
        match self.0.iter_mut().find(|(otro, _)| *otro == que) {
            Some((_, teclas)) if teclas.contains(&tecla) => {}
            Some((_, teclas)) => teclas.push(tecla),
            None => self.0.push((que, vec![tecla])),
        }
    }

    fn tiene(&self, tecla: &String) -> bool {
        self.0.iter().any(|(_, teclas)| teclas.contains(tecla))
    }

    fn escribir(&self, titulo: &str, texto: &mut String) {
        if self.0.is_empty() {
            return;
        }
        if !texto.is_empty() {
            texto.push('\n');
        }
        texto.push_str(&format!("{titulo}\n"));
        for (que, teclas) in &self.0 {
            texto.push_str(&format!("{que}: {}\n", teclas.join(" o ")));
        }
    }
}

pub fn encabezado(nombre: &str) -> String {
    format!("Teclas de «{nombre}» y de toda la ventana:")
}

pub fn texto(vista: &Vista, mac: bool) -> String {
    let mut texto = String::new();

    let mut propias = Grupo::default();
    for accion in vista.acciones {
        for tecla in [accion.atajo, accion.tecla_local].into_iter().flatten() {
            propias.agregar(accion.etiqueta, nombrar(tecla, mac));
        }
    }
    for (que, tecla) in vista.otras {
        propias.agregar(que, nombrar(tecla, mac));
    }
    let de_acceso = |rotulo: &str| {
        let letra = tecla_de_acceso(rotulo)?;
        nombrar(&format!("Alt+{}", letra.to_uppercase()), mac)
    };
    for rotulo in vista.rotulos.iter().filter(|r| !panel_tarea::ROTULOS.contains(r)) {
        // Una acción ya pudo decirla con otro nombre.
        let tecla = de_acceso(rotulo).filter(|tecla| !propias.tiene(tecla));
        propias.agregar(rotulo, tecla);
    }
    propias.escribir(vista.nombre, &mut texto);

    if vista.rotulos.contains(&panel_tarea::R_CANCELAR) {
        let mut operacion = Grupo::default();
        operacion.agregar(panel_tarea::R_SALIDA, de_acceso(panel_tarea::R_SALIDA));
        operacion.agregar("Cancelar o, si terminó, cerrar el panel", de_acceso(panel_tarea::R_CANCELAR));
        operacion.escribir("Durante una operación", &mut texto);
    }

    let mut secciones = Grupo::default();
    // En macOS, Cmd+Tab es del sistema.
    if !mac {
        secciones.agregar("Sección siguiente", nombrar("Ctrl+Tab", mac));
        secciones.agregar("Sección anterior", nombrar("Ctrl+Shift+Tab", mac));
    }
    let hasta = if vista.secciones == 0 { 9 } else { vista.secciones.min(9) };
    secciones.agregar("Ir a una sección por su número", nombrar(&format!("Ctrl+1 a Ctrl+{hasta}"), mac));
    secciones.agregar("Pasar de las pestañas al contenido, y volver", nombrar("F6", mac));
    if vista.con_conexion {
        secciones.agregar("Solicitar elevación de privilegios", nombrar("Ctrl+L", mac));
        secciones.agregar("Salir del contenedor", nombrar("Ctrl+Shift+K", mac));
        secciones.agregar("Desconectar", nombrar("Ctrl+Shift+D", mac));
    }
    secciones.escribir(if vista.secciones == 0 { "Con un servidor conectado" } else { "Secciones y conexión" }, &mut texto);

    let mut ventana = Grupo::default();
    // En macOS la barra de menús es del sistema, y ahí sí es Ctrl.
    ventana.agregar("Abrir la barra de menús", Some(if mac { "Ctrl+F2" } else { "F10" }.to_owned()));
    ventana.agregar("Ver esta lista", nombrar("F1", mac));
    ventana.agregar("Salir del programa", nombrar("Ctrl+Q", mac));
    ventana.escribir("En toda la ventana", &mut texto);
    texto
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    fn accion(etiqueta: &'static str, atajo: Option<&'static str>, tecla_local: Option<&'static str>) -> Accion {
        Accion { etiqueta, atajo, tecla_local, inicia_grupo: false, ejecutar: Rc::new(|| {}) }
    }

    fn de_ejemplo(secciones: usize, mac: bool) -> String {
        let acciones = [
            accion("Subir carpeta…", Some("Ctrl+Shift+U"), None),
            accion("Eliminar", None, Some("Supr")),
            accion("Ir al texto", None, Some("Alt+T")),
            accion("Sin tecla", None, None),
        ];
        let rotulos = ["Elim&inar", "&Texto", "R&uta:", "Sin letra", panel_tarea::R_SALIDA, panel_tarea::R_CANCELAR];
        texto(
            &Vista {
                nombre: "Archivos",
                acciones: &acciones,
                rotulos: &rotulos,
                otras: &[("Abrir", "Intro")],
                secciones,
                con_conexion: true,
            },
            mac,
        )
    }

    #[test]
    fn la_seccion_va_primero_y_cada_cosa_una_vez_con_todas_sus_teclas() {
        let texto = de_ejemplo(9, false);
        assert!(
            texto.starts_with(
                "Archivos\nSubir carpeta: Ctrl+Mayús+U\nEliminar: Supr o Alt+I\nIr al texto: Alt+T\nAbrir: Intro\n\
                 Ruta: Alt+U\n\nDurante una operación\nSalida de la operación: Alt+L\n\
                 Cancelar o, si terminó, cerrar el panel: Alt+N\n\nSecciones y conexión\nSección siguiente: Ctrl+Tab\n"
            ),
            "{texto}"
        );
        assert!(texto.contains("Ir a una sección por su número: Ctrl+1 a Ctrl+9\n"));
        assert!(texto.ends_with("Ver esta lista: F1\nSalir del programa: Ctrl+Q\n"));
        assert!(!texto.contains("Sin tecla") && !texto.contains("\nTexto") && !texto.contains("Sin letra"));
    }

    #[test]
    fn en_macos_es_cmd_y_no_hay_teclas_de_acceso() {
        let texto = de_ejemplo(9, true);
        assert!(texto.starts_with("Archivos\nSubir carpeta: Cmd+Mayús+U\nEliminar: Supr\nAbrir: Intro\n\nSecciones"), "{texto}");
        assert!(!texto.contains("Alt+") && !texto.contains("Tab"));
        assert!(texto.contains("Cmd+1 a Cmd+9") && texto.contains("menús: Ctrl+F2"));
    }

    #[test]
    fn en_macos_una_seccion_sin_teclas_propias_no_deja_un_titulo_vacio() {
        let vista =
            Vista { nombre: "Conexión", acciones: &[], rotulos: &["&Desconectar"], otras: &[], secciones: 9, con_conexion: true };
        assert!(texto(&vista, true).starts_with("Secciones y conexión\n"));
        assert!(texto(&vista, false).starts_with("Conexión\nDesconectar: Alt+D\n"));
    }

    #[test]
    fn antes_de_conectar_se_dice_que_lo_demas_es_para_despues() {
        assert!(de_ejemplo(0, false).contains("\nCon un servidor conectado\nSección siguiente"));
    }
}
