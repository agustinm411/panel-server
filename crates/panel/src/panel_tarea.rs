//! El panel de una operación en curso: avance, salida en vivo y Cancelar.
//!
//! La salida va en un cuadro de solo lectura, que el lector de pantalla
//! recorre línea por línea. Lo que se anuncia es el estado (que empezó,
//! cómo va cada tanto, cómo terminó), nunca cada línea: una instalación
//! escribe cientos por segundo.
//!
//! Solo ocupa lugar cuando tiene algo que mostrar: aparece al empezar una
//! operación. Al terminar, «Cancelar» pasa a ser «Cerrar panel», y la
//! sección lo oculta sola si ya contó el resultado por otro lado.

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

pub const R_SALIDA: &str = "Sa&lida de la operación:";
pub const R_CANCELAR: &str = "Ca&ncelar";

/// Lo que dice el mismo botón cuando ya no hay nada que cancelar: lleva la
/// misma tecla, así que no se agrega a `ROTULOS`.
const R_CERRAR: &str = "Cerrar pa&nel";

/// Los rótulos con tecla de acceso del panel.
pub const ROTULOS: &[&str] = &[R_SALIDA, R_CANCELAR];

/// Qué hay que hacerle al cuadro de salida para ponerlo al día.
#[derive(Debug, PartialEq, Eq)]
enum Cambio {
    /// Agregar las líneas nuevas al final.
    Agregar,
    /// Quitar esta cantidad de líneas del principio y agregar las nuevas.
    Recortar(usize),
    /// Volver a escribirlo entero con lo que guarda la tarea.
    Rearmar,
}

/// El cuadro guarda como mucho `maximo` líneas. `perdidas` dice que la tarea
/// descartó líneas que nunca llegaron a mostrarse.
fn cambio_de_salida(mostradas: usize, nuevas: usize, perdidas: bool, maximo: usize) -> Cambio {
    if perdidas || nuevas >= maximo {
        Cambio::Rearmar
    } else if mostradas + nuevas <= maximo {
        Cambio::Agregar
    } else {
        Cambio::Recortar(mostradas + nuevas - maximo)
    }
}

/// Dónde dejar el cursor después de cambiar el cuadro: `None` si estaba al
/// final (sigue al final); si no, la misma línea que se estaba leyendo,
/// corrida por los caracteres que se quitaron del principio.
fn cursor_tras_cambio(cursor: i64, ultimo: i64, quitados: i64) -> Option<i64> {
    (cursor < ultimo).then(|| (cursor - quitados).max(0))
}

struct Interno {
    contexto: Contexto,
    /// El panel de la sección, que reacomoda lo demás al ocultarse este.
    padre: Panel,
    panel: Panel,
    /// Lleva el foco a la sección si estaba aquí al ocultarse.
    devolver_foco: Box<dyn Fn()>,
    titulo: StaticText,
    avance: StaticText,
    barra: Gauge,
    salida: TextCtrl,
    /// «Cancelar» o, si terminó, «Cerrar panel».
    boton: Button,
    /// El botón dice «Cerrar panel».
    cierra: Cell<bool>,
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
    /// `devolver_foco` lleva el foco al control principal de la sección:
    /// se llama si el panel lo tenía al ocultarse.
    pub fn nuevo(padre: &Panel, contexto: &Contexto, devolver_foco: impl Fn() + 'static) -> Self {
        let panel = Panel::builder(padre).build();
        panel.show(false);
        let interior = BoxSizer::builder(Orientation::Vertical).build();

        let titulo = StaticText::builder(&panel).with_label("").build();
        let avance = StaticText::builder(&panel).with_label("").build();
        let barra = Gauge::builder(&panel).build();
        barra.set_range(100);
        // No tiene rótulo a la vista: el nombre se le da al lector directamente.
        barra.set_accessibility_label("Avance de la operación");
        let rotulo_salida = StaticText::builder(&panel).with_label(R_SALIDA).build();
        let salida = TextCtrl::builder(&panel)
            .with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly | TextCtrlStyle::DontWrap)
            .build();
        salida.set_min_size(Size::new(-1, estilo::ALTO_SALIDA));
        let boton = Button::builder(&panel).with_label(R_CANCELAR).build();

        interior.add(&titulo, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
        interior.add(&avance, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
        interior.add(&barra, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
        interior.add(&rotulo_salida, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
        interior.add(&salida, 1, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
        interior.add(&boton, 0, SizerFlag::empty(), 0);
        panel.set_sizer(interior, true);

        let interno = Rc::new(Interno {
            contexto: contexto.clone(),
            padre: *padre,
            panel,
            devolver_foco: Box::new(devolver_foco),
            titulo,
            avance,
            barra,
            salida,
            boton,
            cierra: Cell::new(false),
            tarea: RefCell::new(None),
            leidas: Cell::new(0),
            mostradas: Cell::new(0),
            limitador: RefCell::new(Limitador::nuevo(INTERVALO_ANUNCIO)),
            final_anunciado: Cell::new(true),
        });

        let este = Self { interno };
        let e = este.clone();
        boton.on_click(move |_| if e.interno.cierra.get() { e.ocultar() } else { e.cancelar() });
        let e = este.clone();
        contexto.al_cambiar_tareas(move || e.refrescar());
        este
    }

    /// El panel, para colocarlo en la sección.
    pub fn panel(&self) -> Panel {
        self.interno.panel
    }

    fn mostrar(&self) {
        let i = &self.interno;
        i.panel.show(true);
        i.panel.layout();
        i.padre.layout();
    }

    /// Lo saca de la vista. La salida se puede seguir leyendo con `salida`.
    pub fn ocultar(&self) {
        let i = &self.interno;
        if !i.panel.is_shown() {
            return;
        }
        // Un control oculto no puede quedarse con el foco.
        if i.boton.has_focus() || i.salida.has_focus() {
            (i.devolver_foco)();
        }
        i.panel.show(false);
        i.padre.layout();
    }

    /// Si está a la vista.
    pub fn visible(&self) -> bool {
        self.interno.panel.is_shown()
    }

    /// Cambia lo que hace el botón: cancelar mientras corre, cerrar después.
    fn poner_boton(&self, cierra: bool, habilitado: bool) {
        let i = &self.interno;
        // El botón que se deshabilita no puede quedarse con el foco, y a
        // quien iba a cancelar no se le cierra el panel sin querer: el foco
        // va al cuadro de salida, que es lo que sigue interesando.
        if i.boton.has_focus() && (!habilitado || cierra != i.cierra.get()) {
            i.salida.set_focus();
        }
        i.boton.enable(habilitado);
        if i.cierra.replace(cierra) != cierra {
            i.boton.set_label(if cierra { R_CERRAR } else { R_CANCELAR });
            i.panel.layout();
        }
    }

    /// La tarea que se está mostrando, si hay.
    pub fn tarea(&self) -> Option<Arc<Tarea>> {
        self.interno.tarea.borrow().clone()
    }

    /// Pide cancelar la tarea que se está mostrando, si se puede.
    pub fn cancelar(&self) {
        let tarea = self.interno.tarea.borrow().clone();
        match tarea {
            Some(tarea) if tarea.cancelable() => tarea.cancelar(),
            _ => self.interno.contexto.anunciador.anunciar("No hay ninguna operación que cancelar"),
        }
    }

    /// Pone el foco en el botón «Cancelar». Devuelve si lo tomó.
    pub fn enfocar_cancelar(&self) -> bool {
        self.interno.boton.set_focus();
        self.interno.boton.has_focus()
    }

    /// Pone el foco en el cuadro de salida.
    pub fn enfocar_salida(&self) {
        self.interno.salida.set_focus();
    }

    /// Si el foco está en el cuadro de salida.
    pub fn foco_en_salida(&self) -> bool {
        self.interno.salida.has_focus()
    }

    /// El texto del cuadro de salida.
    pub fn salida(&self) -> String {
        self.interno.salida.get_value()
    }

    /// Muestra cómo salió una operación corta, que no fue una tarea: su
    /// título, el resumen y lo que respondió el servidor. Si no respondió
    /// nada, no hay qué mostrar.
    pub fn mostrar_resultado(&self, titulo: &str, resumen: &str, salida: &str) {
        let i = &self.interno;
        *i.tarea.borrow_mut() = None;
        i.final_anunciado.set(true);
        i.titulo.set_label(titulo);
        i.avance.set_label(resumen);
        i.barra.set_value(0);
        i.salida.set_value(salida);
        i.salida.set_insertion_point(0);
        i.leidas.set(0);
        i.mostradas.set(salida.lines().count());
        self.poner_boton(true, true);
        if salida.trim().is_empty() { self.ocultar() } else { self.mostrar() }
    }

    /// El resumen que se ve bajo el título.
    pub fn resumen(&self) -> String {
        self.interno.avance.get_label()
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
        self.mostrar();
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
        let cierra = estado != Estado::Corriendo;
        self.poner_boton(cierra, cierra || tarea.cancelable());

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
    /// que guarda la tarea. Quien está leyendo la salida no pierde su lugar.
    fn agregar_lineas(&self, tarea: &Tarea) {
        let i = &self.interno;
        let (nuevas, siguiente) = tarea.lineas_desde(i.leidas.get());
        if nuevas.is_empty() {
            return;
        }
        let unir = |lineas: &[String]| {
            let mut texto = String::new();
            for linea in lineas {
                texto.push_str(linea);
                texto.push('\n');
            }
            texto
        };
        let cursor = i.salida.get_insertion_point();
        let ultimo = i.salida.get_last_position();
        let perdidas = siguiente - i.leidas.get() > nuevas.len();
        let mut quitados = 0;
        match cambio_de_salida(i.mostradas.get(), nuevas.len(), perdidas, MAXIMO_LINEAS) {
            Cambio::Agregar => {
                i.salida.append_text(&unir(&nuevas));
                i.mostradas.set(i.mostradas.get() + nuevas.len());
            }
            Cambio::Recortar(sobran) => {
                quitados = i.salida.xy_to_position(0, sobran as i64).max(0);
                i.salida.remove(0, quitados);
                i.salida.append_text(&unir(&nuevas));
                i.mostradas.set(i.mostradas.get() + nuevas.len() - sobran);
            }
            Cambio::Rearmar => {
                let (todas, _) = tarea.lineas_desde(0);
                quitados = ultimo;
                i.salida.set_value(&unir(&todas));
                i.mostradas.set(todas.len());
            }
        }
        match cursor_tras_cambio(cursor, ultimo, quitados) {
            Some(posicion) => i.salida.set_insertion_point(posicion),
            None => i.salida.set_insertion_point_end(),
        }
        i.leidas.set(siguiente);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_cuadro_de_salida_cambia_lo_menos_posible() {
        // Entran: se agregan al final.
        assert_eq!(cambio_de_salida(10, 5, false, 100), Cambio::Agregar);
        assert_eq!(cambio_de_salida(95, 5, false, 100), Cambio::Agregar);
        // No entran: se quitan del principio las que sobran.
        assert_eq!(cambio_de_salida(98, 5, false, 100), Cambio::Recortar(3));
        // Las nuevas solas ya llenan el cuadro, o la tarea descartó líneas
        // que nunca se mostraron: se rearma.
        assert_eq!(cambio_de_salida(50, 100, false, 100), Cambio::Rearmar);
        assert_eq!(cambio_de_salida(10, 5, true, 100), Cambio::Rearmar);
    }

    #[test]
    fn el_cursor_del_lector_no_se_mueve() {
        // Quien sigue el final, sigue en el final.
        assert_eq!(cursor_tras_cambio(40, 40, 0), None);
        // Quien está leyendo más arriba se queda en su línea, aunque se
        // quiten caracteres del principio.
        assert_eq!(cursor_tras_cambio(15, 40, 0), Some(15));
        assert_eq!(cursor_tras_cambio(15, 40, 10), Some(5));
        assert_eq!(cursor_tras_cambio(15, 40, 20), Some(0));
    }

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
