//! El panel de una operación en curso: avance, salida en vivo y Cancelar.
//!
//! La salida va en un cuadro de solo lectura, que el lector de pantalla
//! recorre línea por línea. Lo que se anuncia es el estado (que empezó,
//! cómo va cada tanto, cómo terminó), nunca cada línea: una instalación
//! escribe cientos por segundo.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use remoto::tareas::{Estado, MAXIMO_LINEAS, Progreso, Tarea};
use wxdragon::prelude::*;

use crate::anuncio::Limitador;
use crate::estilo;
use crate::ventana::Contexto;

/// Cada cuánto se anuncia el avance de una tarea, como mucho.
const INTERVALO_ANUNCIO: Duration = Duration::from_secs(5);

/// Un tiempo en palabras: «59 s», «1 min 5 s», «1 h 2 min».
pub fn duracion(segundos: u64) -> String {
    match segundos {
        0..60 => format!("{segundos} s"),
        60..3600 => format!("{} min {} s", segundos / 60, segundos % 60),
        _ => format!("{} h {} min", segundos / 3600, segundos % 3600 / 60),
    }
}

/// El porcentaje y el detalle de un avance, sin el tiempo. Vacío si la
/// tarea no informa ninguno de los dos.
fn partes_avance(progreso: Option<&Progreso>) -> Vec<String> {
    let mut partes = Vec::new();
    if let Some(progreso) = progreso {
        if let Some(porcentaje) = progreso.porcentaje.filter(|p| p.is_finite()) {
            partes.push(format!("{:.0} %", porcentaje.clamp(0.0, 100.0)));
        }
        if !progreso.detalle.trim().is_empty() {
            partes.push(progreso.detalle.trim().to_string());
        }
    }
    partes
}

/// Cómo va una tarea: porcentaje, detalle y tiempo transcurrido.
pub fn texto_avance(progreso: Option<&Progreso>, segundos: u64) -> String {
    let mut partes = partes_avance(progreso);
    partes.push(duracion(segundos));
    partes.join(" — ")
}

/// Cómo quedó una tarea, para anunciarlo.
pub fn texto_final(estado: Estado, titulo: &str, error: Option<&str>) -> String {
    match (estado, error) {
        (Estado::Corriendo, _) => format!("{titulo}: en curso"),
        (Estado::Terminada, _) => format!("{titulo}: terminada"),
        (Estado::Cancelada, _) => format!("{titulo}: cancelada"),
        (Estado::Fallida, Some(error)) => format!("{titulo}: falló. {error}"),
        (Estado::Fallida, None) => format!("{titulo}: falló"),
    }
}

struct Interno {
    contexto: Contexto,
    panel: Panel,
    titulo: StaticText,
    avance: StaticText,
    barra: Gauge,
    salida: TextCtrl,
    cancelar: Button,
    tarea: RefCell<Option<Arc<Tarea>>>,
    /// Número de la próxima línea de la tarea que falta mostrar.
    leidas: Cell<usize>,
    /// Líneas que hay en el cuadro de salida.
    mostradas: Cell<usize>,
    limitador: RefCell<Limitador>,
    final_anunciado: Cell<bool>,
}

/// Muestra y sigue una tarea. Se copia libremente.
#[derive(Clone)]
pub struct PanelTarea {
    interno: Rc<Interno>,
}

impl PanelTarea {
    pub fn nuevo(padre: &Panel, contexto: &Contexto) -> Self {
        let panel = Panel::builder(padre).build();
        let interior = BoxSizer::builder(Orientation::Vertical).build();

        let titulo = StaticText::builder(&panel).with_label("Ninguna operación en curso").build();
        let avance = StaticText::builder(&panel).with_label("").build();
        let barra = Gauge::builder(&panel).build();
        barra.set_range(100);
        barra.set_name("Avance de la operación");
        let rotulo_salida = StaticText::builder(&panel).with_label("&Salida de la operación:").build();
        let salida = TextCtrl::builder(&panel)
            .with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly | TextCtrlStyle::DontWrap)
            .build();
        salida.set_name("Salida de la operación");
        let cancelar = Button::builder(&panel).with_label("&Cancelar").build();
        cancelar.enable(false);

        interior.add(&titulo, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
        interior.add(&avance, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
        interior.add(&barra, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
        interior.add(&rotulo_salida, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
        interior.add(&salida, 1, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
        interior.add(&cancelar, 0, SizerFlag::empty(), 0);
        panel.set_sizer(interior, true);

        let interno = Rc::new(Interno {
            contexto: contexto.clone(),
            panel,
            titulo,
            avance,
            barra,
            salida,
            cancelar,
            tarea: RefCell::new(None),
            leidas: Cell::new(0),
            mostradas: Cell::new(0),
            limitador: RefCell::new(Limitador::nuevo(INTERVALO_ANUNCIO)),
            final_anunciado: Cell::new(true),
        });

        let i = interno.clone();
        cancelar.on_click(move |_| {
            if let Some(tarea) = i.tarea.borrow().as_ref() {
                tarea.cancelar();
            }
        });
        let este = Self { interno };
        let e = este.clone();
        contexto.al_cambiar_tareas(move || e.refrescar());
        este
    }

    /// El panel, para colocarlo en la sección.
    pub fn panel(&self) -> Panel {
        self.interno.panel
    }

    /// La tarea que se está mostrando, si hay.
    pub fn tarea(&self) -> Option<Arc<Tarea>> {
        self.interno.tarea.borrow().clone()
    }

    /// El texto del cuadro de salida.
    pub fn salida(&self) -> String {
        self.interno.salida.get_value()
    }

    /// Pasa a mostrar `tarea` desde su primera línea guardada. Si recién
    /// empieza se anuncia; si se retoma una que ya venía corriendo, no.
    pub fn seguir(&self, tarea: Arc<Tarea>, anunciar: bool) {
        let i = &self.interno;
        i.titulo.set_label(tarea.titulo());
        i.salida.clear();
        i.leidas.set(0);
        i.mostradas.set(0);
        i.barra.set_value(0);
        i.final_anunciado.set(false);
        *i.limitador.borrow_mut() = Limitador::nuevo(INTERVALO_ANUNCIO);
        if anunciar {
            // Cuenta como anuncio: el primer avance espera su intervalo.
            let texto = texto_final(Estado::Corriendo, tarea.titulo(), None);
            i.limitador.borrow_mut().debe_anunciar(Instant::now(), &texto);
            i.contexto.anunciador.anunciar(&texto);
        }
        *i.tarea.borrow_mut() = Some(tarea);
        self.refrescar();
    }

    /// Pone al día el panel con lo que la tarea informó desde la última vez.
    pub fn refrescar(&self) {
        let i = &self.interno;
        let Some(tarea) = i.tarea.borrow().clone() else {
            return;
        };

        self.agregar_lineas(&tarea);

        let progreso = tarea.progreso();
        let estado = tarea.estado();
        i.avance.set_label(&texto_avance(progreso.as_ref(), tarea.segundos()));
        if let Some(porcentaje) = progreso.as_ref().and_then(|p| p.porcentaje).filter(|p| p.is_finite()) {
            i.barra.set_value(porcentaje.clamp(0.0, 100.0).round() as i32);
        }
        i.cancelar.enable(tarea.cancelable());

        if estado == Estado::Corriendo {
            let dicho = partes_avance(progreso.as_ref()).join(" — ");
            if i.limitador.borrow_mut().debe_anunciar(Instant::now(), &dicho) {
                i.contexto.anunciador.anunciar(&dicho);
            }
        } else if !i.final_anunciado.replace(true) {
            if estado == Estado::Terminada {
                i.barra.set_value(100);
            }
            let texto = texto_final(estado, tarea.titulo(), tarea.error().as_deref());
            if estado == Estado::Fallida {
                i.contexto.anunciador.anunciar_urgente(&texto);
            } else {
                i.contexto.anunciador.anunciar(&texto);
            }
        }
    }

    /// Agrega al cuadro las líneas nuevas. El cuadro guarda como mucho las
    /// que guarda la tarea: si se pasaría, se rearma con las últimas.
    fn agregar_lineas(&self, tarea: &Tarea) {
        let i = &self.interno;
        let (nuevas, siguiente) = tarea.lineas_desde(i.leidas.get());
        if nuevas.is_empty() {
            return;
        }
        let perdidas = siguiente - i.leidas.get() > nuevas.len();
        let mut texto = String::new();
        if perdidas || i.mostradas.get() + nuevas.len() > MAXIMO_LINEAS {
            let (todas, _) = tarea.lineas_desde(0);
            for linea in &todas {
                texto.push_str(linea);
                texto.push('\n');
            }
            i.salida.set_value(&texto);
            i.mostradas.set(todas.len());
        } else {
            for linea in &nuevas {
                texto.push_str(linea);
                texto.push('\n');
            }
            i.salida.append_text(&texto);
            i.mostradas.set(i.mostradas.get() + nuevas.len());
        }
        i.salida.set_insertion_point(i.salida.get_last_position());
        i.leidas.set(siguiente);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texto_al_terminar() {
        assert_eq!(texto_final(Estado::Terminada, "Copia", None), "Copia: terminada");
        assert_eq!(
            texto_final(Estado::Fallida, "Copia", Some("sin espacio")),
            "Copia: falló. sin espacio"
        );
        assert_eq!(texto_final(Estado::Fallida, "Copia", None), "Copia: falló");
        assert_eq!(texto_final(Estado::Cancelada, "Copia", Some("Operación cancelada")), "Copia: cancelada");
        assert_eq!(texto_final(Estado::Corriendo, "Copia", None), "Copia: en curso");
    }

    #[test]
    fn avance_con_porcentaje_y_detalle() {
        let p = Progreso { porcentaje: Some(41.6), detalle: "paso 25 de 60".into() };
        assert_eq!(texto_avance(Some(&p), 7), "42 % — paso 25 de 60 — 7 s");
    }

    #[test]
    fn avance_sin_datos_dice_solo_el_tiempo() {
        let p = Progreso { porcentaje: None, detalle: "".into() };
        assert_eq!(texto_avance(Some(&p), 65), "1 min 5 s");
        assert_eq!(texto_avance(None, 3), "3 s");
    }

    #[test]
    fn avance_solo_con_detalle() {
        let p = Progreso { porcentaje: None, detalle: "leyendo".into() };
        assert_eq!(texto_avance(Some(&p), 120), "leyendo — 2 min 0 s");
    }

    #[test]
    fn el_porcentaje_no_se_sale_de_rango() {
        let p = Progreso { porcentaje: Some(250.0), detalle: "".into() };
        assert_eq!(texto_avance(Some(&p), 1), "100 % — 1 s");
        let p = Progreso { porcentaje: Some(f64::NAN), detalle: "".into() };
        assert_eq!(texto_avance(Some(&p), 1), "1 s");
    }

    #[test]
    fn duraciones() {
        assert_eq!(duracion(0), "0 s");
        assert_eq!(duracion(59), "59 s");
        assert_eq!(duracion(60), "1 min 0 s");
        assert_eq!(duracion(3725), "1 h 2 min");
    }
}
