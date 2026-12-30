//! Sección «Tarea»: ensaya las operaciones largas con tareas de ejemplo.

use std::rc::Rc;
use std::time::Duration;

use remoto::tareas::{ErrorTarea, Estado, Progreso, Tarea};
use serde_json::{Value, json};
use wxdragon::prelude::*;

use crate::panel_tarea::PanelTarea;
use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};
use crate::{dialogos, estilo};

/// Todas las tareas de ejemplo comparten grupo: corre una sola a la vez.
const GRUPO: &str = "prototipo";

const PASOS: usize = 60;
const PAUSA_PASO: Duration = Duration::from_millis(250);
const LINEAS_RAPIDA: usize = 20_000;

/// Sesenta pasos, uno cada 250 ms, con una línea y un avance por paso.
fn tarea_de_ejemplo(tarea: &Tarea) -> Result<Value, ErrorTarea> {
    let cancelacion = tarea.cancelacion();
    for paso in 1..=PASOS {
        if cancelacion.as_ref().is_some_and(|c| c.cancelada()) {
            return Err(ErrorTarea::Cancelada("Operación cancelada".into()));
        }
        tarea.agregar(&format!("Paso {paso} de {PASOS}: copiando archivo-{paso:05}.log"));
        tarea.fijar_progreso(Progreso {
            porcentaje: Some(paso as f64 * 100.0 / PASOS as f64),
            detalle: format!("paso {paso} de {PASOS}"),
        });
        std::thread::sleep(PAUSA_PASO);
    }
    Ok(json!({ "pasos": PASOS }))
}

/// Veinte mil líneas sin pausa, como un `tar -v` sobre una carpeta grande.
fn tarea_rapida(tarea: &Tarea) -> Result<Value, ErrorTarea> {
    for linea in 1..=LINEAS_RAPIDA {
        tarea.agregar(&format!("Línea {linea}"));
    }
    Ok(json!({ "lineas": LINEAS_RAPIDA }))
}

fn tarea_que_falla(tarea: &Tarea) -> Result<Value, ErrorTarea> {
    tarea.agregar("Preparando la operación");
    tarea.agregar("E: no se pudo obtener el bloqueo");
    Err(ErrorTarea::Otro("El servidor devolvió el código 100".into()))
}

const R_EJEMPLO: &str = "Iniciar tarea de &ejemplo";
const R_RAPIDA: &str = "Iniciar tarea &rápida";
const R_FALLA: &str = "Iniciar tarea que &falla";

/// Todos los rótulos con tecla de acceso de la sección, sin los del panel
/// de tarea.
pub const ROTULOS: &[&str] = &[R_EJEMPLO, R_RAPIDA, R_FALLA];

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();

    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let ejemplo = Button::builder(&panel).with_label(R_EJEMPLO).build();
    let rapida = Button::builder(&panel).with_label(R_RAPIDA).build();
    let falla = Button::builder(&panel).with_label(R_FALLA).build();
    fila.add(&ejemplo, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&rapida, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&falla, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&fila, 0, SizerFlag::Bottom, estilo::MARGEN);

    let panel_tarea = PanelTarea::nuevo(&panel, contexto, move || ejemplo.set_focus());
    caja.add(&panel_tarea.panel(), 1, SizerFlag::Expand, 0);
    panel.set_sizer(caja, true);

    // Lanza una tarea del grupo y la muestra; si hay otra en curso, lo dice.
    let lanzar = {
        let contexto = contexto.clone();
        let panel_tarea = panel_tarea.clone();
        move |titulo: &'static str, cancelable: bool, trabajo: fn(&Tarea) -> Result<Value, ErrorTarea>| {
            match contexto.tareas.lanzar(GRUPO, titulo, cancelable, trabajo) {
                Ok(tarea) => panel_tarea.seguir(tarea, true),
                Err(ocupada) => dialogos::error(&contexto.marco, titulo, &ocupada.to_string()),
            }
        }
    };
    let l = lanzar.clone();
    let al_ejemplo: Rc<dyn Fn()> = Rc::new(move || l("Tarea de ejemplo", true, tarea_de_ejemplo));
    let l = lanzar.clone();
    let al_rapida: Rc<dyn Fn()> = Rc::new(move || l("Tarea rápida", false, tarea_rapida));
    let l = lanzar.clone();
    let al_falla: Rc<dyn Fn()> = Rc::new(move || l("Tarea que falla", false, tarea_que_falla));

    let f = al_ejemplo.clone();
    ejemplo.on_click(move |_| f());
    let f = al_rapida.clone();
    rapida.on_click(move |_| f());
    let f = al_falla.clone();
    falla.on_click(move |_| f());

    // Al volver a la sección se retoma la tarea del grupo, si no se la
    // estaba siguiendo ya.
    let ctx = contexto.clone();
    let pt = panel_tarea.clone();
    let al_mostrar: Rc<dyn Fn()> = Rc::new(move || match (pt.tarea(), ctx.tareas.del_grupo(GRUPO)) {
        (None, Some(tarea)) => pt.seguir(tarea, false),
        (Some(actual), Some(tarea)) if actual.id() != tarea.id() => pt.seguir(tarea, false),
        _ => pt.refrescar(),
    });

    // Autoprueba: la tarea rápida termina con sus 20.000 líneas a la vista
    // y se anuncia el final; la que falla anuncia el error.
    let pt = panel_tarea.clone();
    let ctx = contexto.clone();
    let iniciar = al_rapida.clone();
    let mut lanzada = false;
    let prueba_rapida: Prueba = Box::new(move || {
        if !lanzada {
            if pt.visible() {
                return Err("sin ninguna operación se ve el panel de la operación".into());
            }
            lanzada = true;
            iniciar();
            return Ok(false);
        }
        let Some(tarea) = pt.tarea() else {
            return Err("la tarea rápida no se lanzó".into());
        };
        if tarea.estado() == Estado::Corriendo || ctx.anunciador.ultimo() != "Tarea rápida: terminada" {
            return Ok(false);
        }
        if !pt.visible() {
            return Err("la salida de la tarea rápida no quedó a la vista".into());
        }
        let salida = pt.salida();
        let ultima = salida.trim_end().lines().last().unwrap_or_default();
        if ultima != format!("Línea {LINEAS_RAPIDA}") {
            return Err(format!("la salida termina en «{ultima}» y no en la línea {LINEAS_RAPIDA}"));
        }
        Ok(true)
    });

    let pt = panel_tarea.clone();
    let ctx = contexto.clone();
    let iniciar = al_falla.clone();
    let mut lanzada = false;
    let prueba_falla: Prueba = Box::new(move || {
        if !lanzada {
            lanzada = true;
            iniciar();
            return Ok(false);
        }
        let terminada = pt.tarea().is_some_and(|t| t.estado() == Estado::Fallida);
        let esperado = "Tarea que falla: falló. El servidor devolvió el código 100";
        Ok(terminada && ctx.anunciador.ultimo() == esperado)
    });

    // Al terminar la tarea el botón pasa de «Cancelar» a «Cerrar panel». Si
    // tenía el foco, va al cuadro de salida: un Enter de más no cierra
    // nada. Al ocultar el panel, el foco vuelve a la sección.
    let pt = panel_tarea.clone();
    let ctx = contexto.clone();
    let iniciar = al_ejemplo.clone();
    let mut paso = 0;
    let mut con_foco = false;
    let prueba_cancelar: Prueba = Box::new(move || {
        match paso {
            0 => {
                iniciar();
                paso = 1;
                Ok(false)
            }
            1 => {
                con_foco = pt.enfocar_cancelar();
                pt.cancelar();
                paso = 2;
                Ok(false)
            }
            _ => {
                if ctx.anunciador.ultimo() != "Tarea de ejemplo: cancelada" {
                    return Ok(false);
                }
                // Sin gestor de ventanas el botón no llega a tomar el foco
                // y no hay nada que comprobar.
                if con_foco && !pt.foco_en_salida() {
                    return Err("al terminar la tarea el foco no pasó de «Cancelar» a la salida".into());
                }
                pt.ocultar();
                if pt.visible() || con_foco && !ejemplo.has_focus() {
                    return Err("al cerrar el panel el foco no volvió a la sección".into());
                }
                Ok(true)
            }
        }
    });

    let pt = panel_tarea.clone();
    let al_cancelar: Rc<dyn Fn()> = Rc::new(move || pt.cancelar());

    SeccionCreada {
        panel,
        acciones: vec![
            Accion { etiqueta: R_EJEMPLO, atajo: Some("Ctrl+E"), tecla_local: None, inicia_grupo: false, ejecutar: al_ejemplo },
            Accion { etiqueta: R_RAPIDA, atajo: Some("Ctrl+R"), tecla_local: None, inicia_grupo: false, ejecutar: al_rapida },
            Accion { etiqueta: R_FALLA, atajo: None, tecla_local: None, inicia_grupo: false, ejecutar: al_falla },
            Accion {
                etiqueta: crate::panel_tarea::R_CANCELAR,
                atajo: Some("Ctrl+Shift+C"),
                tecla_local: None,
                inicia_grupo: false,
                ejecutar: al_cancelar,
            },
        ],
        foco: Rc::new(ejemplo),
        rotulos: ROTULOS.iter().chain(crate::panel_tarea::ROTULOS).copied().collect(),
        otras_teclas: &[],
        al_mostrar: Some(al_mostrar),
        puede_salir: None,
        enfocar: None,
        pruebas: vec![prueba_rapida, prueba_falla, prueba_cancelar],
    }
}
