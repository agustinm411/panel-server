//! Sección «Compresión»: comprimir archivos y carpetas del servidor, y
//! extraer archivos comprimidos.
//!
//! Los formatos y sus parámetros salen de lo que el servidor tiene
//! instalado; los controles de los parámetros se arman de esa descripción.
//! La operación es una tarea cancelable: corre aunque se cambie de sección.
//! Lo que se ejecuta lo decide `remoto::operaciones::compresion`. La
//! contraseña del archivo nunca entra en un comando ni en la vista previa.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use nucleo::compresion::entorno::Entorno;
use nucleo::compresion::formatos::{self, Formato};
use nucleo::compresion::operacion::{self as logica, Datos, Desenlace, SIN_MOTORES};
use nucleo::compresion::parametros::{self, Crudo, Parametro, Tipo, Valor};
use nucleo::rutas;
use remoto::error::ErrorRemoto;
use remoto::operaciones::Remoto;
use remoto::operaciones::compresion::{self as operaciones, Previa};
use remoto::tareas::{Estado, Progreso, Tarea};
use serde_json::json;
use wxdragon::keycode::WXK_DELETE;
use wxdragon::event::WxEvtHandler;
use wxdragon::prelude::*;
use wxdragon::widgets::scrolled_window::ScrollBarConfig;
use zeroize::Zeroizing;

use crate::panel_tarea::{self, PanelTarea};
use crate::selector::{self, Elegido, Modo};
use crate::sesion::Resumen;
use crate::ventana::{Accion, Contexto, Encargo, Prueba, SeccionCreada};
use crate::{dialogos, estilo, teclas};

#[cfg(test)]
mod tests;

pub const NOMBRE: &str = "Compresión";

const GRUPO: &str = "compresion";
/// Puntos que se desplaza el formulario por paso.
const PASO: i32 = 16;

const R_OPERACION: &str = "O&peración:";
const R_FORMATO: &str = "&Formato:";
const R_ELEMENTOS: &str = "&Elementos a comprimir:";
const R_ARCHIVO: &str = "Archivo a d&escomprimir:";
const R_AGREGAR: &str = "A&gregar…";
const R_ELEGIR: &str = "Ele&gir el archivo…";
const R_QUITAR: &str = "&Quitar";
const R_LIMPIAR: &str = "Li&mpiar";
const R_DESTINO: &str = "&Destino:";
const R_EXAMINAR: &str = "Examina&r…";
const R_CIFRAR: &str = "Proteger con con&traseña";
const R_CIFRADO: &str = "El archivo tiene con&traseña";
const R_CLAVE: &str = "Contraseña del arc&hivo:";
const R_REPETIR: &str = "Repet&ir la contraseña:";
const R_VISTA: &str = "&Vista previa del comando:";
const R_EJECUTAR: &str = "E&jecutar";

/// Los rótulos con tecla de acceso de la sección, al comprimir. Al
/// descomprimir cambian tres, que conservan su tecla.
pub const ROTULOS: &[&str] = &[
    R_OPERACION,
    R_FORMATO,
    R_ELEMENTOS,
    R_AGREGAR,
    R_QUITAR,
    R_LIMPIAR,
    R_DESTINO,
    R_EXAMINAR,
    R_CIFRAR,
    R_CLAVE,
    R_REPETIR,
    R_VISTA,
    R_EJECUTAR,
    panel_tarea::R_SALIDA,
    panel_tarea::R_CANCELAR,
];

pub const OCUPADO: &str = "Hay una operación de compresión en curso.";
pub const SIN_ENTORNO: &str = "Todavía no se sabe qué herramientas de compresión tiene el servidor.";
pub const SIN_ELEMENTOS: &str = "Elija primero sobre qué hay que trabajar";
pub const SIN_DESTINO: &str = "Indique el destino";
pub const SIN_FORMATO: &str = "Ese formato no está disponible en el servidor.";
pub const ELIJA_QUITAR: &str = "Elija en la lista el elemento que quiere quitar";
const QUITADOS: &str = "Se quitaron todos los elementos.";
const CANCELADA: &str = "Operación cancelada";
const INCOMPLETO: &str = "Había demasiados archivos para revisar todos los permisos antes de empezar.";

pub fn rotulo_elementos(comprimiendo: bool) -> &'static str {
    if comprimiendo { R_ELEMENTOS } else { R_ARCHIVO }
}

pub fn rotulo_agregar(comprimiendo: bool) -> &'static str {
    if comprimiendo { R_AGREGAR } else { R_ELEGIR }
}

pub fn rotulo_cifrar(comprimiendo: bool) -> &'static str {
    if comprimiendo { R_CIFRAR } else { R_CIFRADO }
}

/// Los rótulos con tecla de acceso que se ven en cada modo.
pub fn rotulos(comprimiendo: bool) -> Vec<&'static str> {
    ROTULOS
        .iter()
        .map(|rotulo| match *rotulo {
            R_ELEMENTOS => rotulo_elementos(comprimiendo),
            R_AGREGAR => rotulo_agregar(comprimiendo),
            R_CIFRAR => rotulo_cifrar(comprimiendo),
            otro => otro,
        })
        .collect()
}

pub fn anuncio_modo(comprimiendo: bool) -> &'static str {
    if comprimiendo { "Modo comprimir." } else { "Modo descomprimir." }
}

pub fn texto_elementos(cantidad: usize) -> String {
    match cantidad {
        0 => "Ningún elemento para comprimir.".to_owned(),
        1 => "1 elemento para comprimir.".to_owned(),
        n => format!("{n} elementos para comprimir."),
    }
}

/// Lo que hay que preguntar antes de ejecutar: título, texto y el botón
/// que acepta.
pub fn preguntas(previa: &Previa) -> Vec<(&'static str, String, &'static str)> {
    [
        ("Permiso denegado", &previa.permiso, "Usar root"),
        ("Memoria insuficiente", &previa.memoria, "Ejecutar igual"),
        ("El destino ya existe", &previa.existe, "Reemplazar"),
    ]
    .into_iter()
    .filter_map(|(titulo, texto, acepta)| Some((titulo, texto.clone()?, acepta)))
    .collect()
}

pub fn texto_final(desenlace: Desenlace) -> &'static str {
    match desenlace {
        Desenlace::Exito => "La operación terminó correctamente.",
        Desenlace::ConAvisos => "La operación terminó con avisos.",
        Desenlace::SinPermiso | Desenlace::Fallo => "La operación falló.",
    }
}

/// Lo que se muestra bajo el resumen: qué se hizo y qué dijo la herramienta.
pub fn cuerpo_final(desenlace: Desenlace, exito: &str, problemas: &str) -> String {
    match desenlace {
        Desenlace::Exito => exito.to_owned(),
        Desenlace::ConAvisos => format!("{exito}\n\n{problemas}"),
        _ if problemas.trim().is_empty() => "El servidor no dijo por qué.".to_owned(),
        _ => problemas.to_owned(),
    }
}

/// Lo que se anuncia al saber qué herramientas hay; `cambiaron` si ya se
/// conocían otras.
pub fn texto_detectadas(cambiaron: bool, formatos: usize) -> String {
    if cambiaron {
        format!("Cambiaron las herramientas de compresión del servidor: ahora hay {formatos} formatos disponibles.")
    } else {
        format!("Herramientas de compresión detectadas: {formatos} formatos disponibles.")
    }
}

/// El avance en palabras, sin el porcentaje con que empieza: el panel de
/// la operación ya lo muestra.
pub fn detalle_avance(porcentaje: Option<u8>, detalle: &str) -> String {
    let resto = porcentaje.and_then(|p| detalle.strip_prefix(&format!("{p} %")));
    match resto {
        Some(resto) => resto.trim_start_matches(" — ").to_owned(),
        None => detalle.to_owned(),
    }
}

pub fn pregunta_root(problemas: &str) -> String {
    format!("El servidor negó el permiso.\n\n{problemas}\n\n¿Desea reintentar con privilegios de root?")
}

/// La etiqueta de un parámetro como rótulo: termina en dos puntos y no
/// define una tecla de acceso.
pub fn etiqueta_parametro(etiqueta: &str) -> String {
    let texto = etiqueta.trim_end().trim_end_matches(':').replace('&', "&&");
    format!("{texto}:")
}

/// En qué máquina se está trabajando: si hay conexión y en qué contenedor.
fn maquina(resumen: &Resumen) -> (bool, Option<String>) {
    (resumen.activa, resumen.contenedor.clone())
}

/// El control de un parámetro.
#[derive(Clone, Copy)]
enum Campo {
    Eleccion(Choice),
    Entero(SpinCtrl),
    Casilla(CheckBox),
    Texto(TextCtrl),
}

impl Campo {
    fn tiene_foco(&self) -> bool {
        match self {
            Self::Eleccion(control) => control.has_focus(),
            Self::Entero(control) => control.has_focus(),
            Self::Casilla(control) => control.has_focus(),
            Self::Texto(control) => control.has_focus(),
        }
    }

    fn crudo(&self) -> Crudo {
        match self {
            Self::Eleccion(control) => Crudo::Indice(control.get_selection().map(|i| i as usize)),
            Self::Entero(control) => Crudo::Numero(control.value().to_string()),
            Self::Casilla(control) => Crudo::Marcada(control.is_checked()),
            Self::Texto(control) => Crudo::Texto(control.get_value()),
        }
    }
}

/// Lo que se está ejecutando, por si hay que repetirlo como root.
struct EnCurso {
    datos: Datos,
    clave: Option<Zeroizing<String>>,
    root: bool,
}

struct Compresion {
    contexto: Contexto,
    panel: Panel,
    formulario: ScrolledWindow,
    /// Lo que se desplaza dentro del formulario.
    contenido: Panel,
    operacion: Choice,
    formato: Choice,
    rotulo_elementos: StaticText,
    elementos: ListBox,
    agregar: Button,
    destino: TextCtrl,
    /// Donde van los controles de los parámetros, que cambian con el formato.
    marco_parametros: Panel,
    interior: Cell<Option<Panel>>,
    campos: RefCell<Vec<(&'static str, Campo)>>,
    /// La ayuda del parámetro que tiene el foco.
    ayuda: StaticText,
    cifrar: CheckBox,
    clave: TextCtrl,
    repetir: TextCtrl,
    vista: TextCtrl,
    memoria: StaticText,
    panel_tarea: PanelTarea,
    /// Lo que el servidor tiene instalado; `None` hasta detectarlo.
    entorno: RefCell<Option<Arc<Entorno>>>,
    /// Los formatos de la lista, en su orden.
    formatos: RefCell<Vec<Formato>>,
    parametros: RefCell<Vec<Parametro>>,
    /// Lo que se va a comprimir, o el archivo a descomprimir.
    rutas: RefCell<Vec<String>>,
    /// El destino lo escribió el usuario: no se le propone otro.
    destino_propio: Cell<bool>,
    ultima_carpeta: RefCell<String>,
    /// Se están cambiando controles desde el programa.
    armando: Cell<bool>,
    /// Hay una comprobación previa en curso.
    ocupado: Cell<bool>,
    detectando: Cell<bool>,
    siguiendo: RefCell<Option<Arc<Tarea>>>,
    en_curso: RefCell<Option<EnCurso>>,
    /// Lo que pidió otra sección, hasta saber qué tiene el servidor.
    encargo: RefCell<Option<Encargo>>,
    /// Cambia con la máquina: lo detectado en otra no sirve.
    epoca: Cell<u64>,
}

impl Compresion {
    fn anunciar(&self, texto: &str) {
        self.contexto.anunciador.anunciar(texto);
    }

    fn comprimiendo(&self) -> bool {
        self.operacion.get_selection() != Some(1)
    }

    fn formato_elegido(&self) -> Option<Formato> {
        self.formatos.borrow().get(self.formato.get_selection()? as usize).copied()
    }

    /// Si el formato elegido admite contraseña en este modo.
    fn admite_clave(&self) -> bool {
        match (self.entorno.borrow().as_ref(), self.formato_elegido()) {
            (Some(entorno), Some(formato)) => formato.cifrado(entorno, self.comprimiendo()),
            _ => false,
        }
    }

    fn cifrando(&self) -> bool {
        self.admite_clave() && self.cifrar.is_checked()
    }

    /// Lo que dicen los controles, o `None` si falta el entorno o el formato.
    fn datos(&self) -> Option<Datos> {
        let formato = self.formato_elegido()?;
        let crudos: BTreeMap<&'static str, Crudo> =
            self.campos.borrow().iter().map(|(clave, campo)| (*clave, campo.crudo())).collect();
        let cifrar = self.cifrando();
        let valores =
            parametros::valores_desde(&self.parametros.borrow(), &crudos, self.admite_clave().then_some(cifrar));
        Some(Datos {
            comprimiendo: self.comprimiendo(),
            formato,
            elementos: self.rutas.borrow().clone(),
            destino: self.destino.get_value().trim().to_owned(),
            valores,
            cifrar,
        })
    }

    /// Pone al día la vista previa y la memoria estimada.
    fn actualizar_vista(&self) {
        let entorno = self.entorno.borrow().clone();
        let (comando, memoria) = match (entorno, self.datos()) {
            (Some(entorno), Some(datos)) => (logica::comando(&entorno, &datos), logica::texto_memoria(&entorno, &datos)),
            _ => (String::new(), String::new()),
        };
        if self.vista.get_value() != comando {
            self.vista.set_value(&comando);
        }
        if self.memoria.get_label() != memoria {
            self.memoria.set_label(&memoria);
        }
    }

    /// Habilita lo de la contraseña según el formato y la casilla.
    fn ajustar_clave(&self) {
        let admite = self.admite_clave();
        if !admite && self.cifrar.is_checked() {
            self.cifrar.set_value(false);
        }
        let cifrando = admite && self.cifrar.is_checked();
        self.cifrar.enable(admite);
        self.clave.enable(cifrando);
        self.repetir.enable(cifrando && self.comprimiendo());
        if !cifrando {
            self.borrar_claves();
        }
    }

    fn borrar_claves(&self) {
        self.clave.set_value("");
        self.repetir.set_value("");
    }

    /// Arma los controles de los parámetros del formato elegido.
    fn armar_parametros(self: &Rc<Self>) {
        if let Some(anterior) = self.interior.take() {
            anterior.destroy();
        }
        self.campos.borrow_mut().clear();
        let lista = match (self.entorno.borrow().as_ref(), self.formato_elegido()) {
            (Some(entorno), Some(formato)) if self.comprimiendo() => formato.parametros(entorno),
            (Some(entorno), Some(formato)) => formato.parametros_extraer(entorno),
            _ => Vec::new(),
        };

        let interior = Panel::builder(&self.marco_parametros).build();
        // Dos parámetros por renglón: rótulo y control, rótulo y control.
        let grilla = FlexGridSizer::builder(0, 4).with_vgap(estilo::SEPARACION / 2).with_hgap(estilo::SEPARACION).build();
        grilla.add_growable_col(1, 1);
        grilla.add_growable_col(3, 1);
        let casillas = BoxSizer::builder(Orientation::Vertical).build();
        // Una lista se achica hasta aquí aunque sus textos sean largos.
        let angosto = Size::new(140, -1);
        for parametro in &lista {
            let centrado = SizerFlag::AlignCenterVertical;
            // El rótulo se crea justo antes que el control: de ahí sale
            // el nombre que lee el lector de pantalla.
            let campo = if parametro.tipo == Tipo::Casilla {
                // Las casillas van debajo, una por renglón: sus textos
                // son largos.
                let control = CheckBox::builder(&interior).with_label(&parametro.etiqueta.replace('&', "&&")).build();
                control.set_value(parametro.predeterminado == Valor::Si(true));
                let yo = self.clone();
                control.on_toggled(move |_| yo.actualizar_vista());
                self.con_ayuda(&control, parametro);
                casillas.add(&control, 0, SizerFlag::Top, estilo::SEPARACION / 2);
                Campo::Casilla(control)
            } else {
                let rotulo = StaticText::builder(&interior).with_label(&etiqueta_parametro(&parametro.etiqueta)).build();
                grilla.add(&rotulo, 0, centrado, 0);
                match parametro.tipo {
                    Tipo::Eleccion => {
                        let control = Choice::builder(&interior).build();
                        for (texto, _) in &parametro.opciones {
                            control.append(texto);
                        }
                        control.set_selection(parametros::indice_opcion(parametro) as u32);
                        let yo = self.clone();
                        control.on_selection_changed(move |_| yo.actualizar_vista());
                        control.set_min_size(angosto);
                        self.con_ayuda(&control, parametro);
                        grilla.add(&control, 0, centrado | SizerFlag::Expand, 0);
                        Campo::Eleccion(control)
                    }
                    Tipo::Entero => {
                        let tope = |n: u64| i32::try_from(n).unwrap_or(i32::MAX);
                        let minimo = tope(parametro.minimo);
                        let maximo = tope(parametro.maximo).max(minimo);
                        let control = SpinCtrl::builder(&interior).with_range(minimo, maximo).build();
                        let inicial = match parametro.predeterminado {
                            Valor::Entero(n) if n > 0 => tope(n),
                            _ => minimo,
                        };
                        control.set_value(inicial.clamp(minimo, maximo));
                        let yo = self.clone();
                        control.on_value_changed(move |_| yo.actualizar_vista());
                        self.con_ayuda(&control, parametro);
                        grilla.add(&control, 0, centrado, 0);
                        Campo::Entero(control)
                    }
                    _ => {
                        let control = TextCtrl::builder(&interior).build();
                        if let Valor::Texto(texto) = &parametro.predeterminado {
                            control.set_value(texto);
                        }
                        let yo = self.clone();
                        control.on_text_changed(move |_| yo.actualizar_vista());
                        control.set_min_size(angosto);
                        self.con_ayuda(&control, parametro);
                        grilla.add(&control, 0, centrado | SizerFlag::Expand, 0);
                        Campo::Texto(control)
                    }
                }
            };
            self.campos.borrow_mut().push((parametro.clave, campo));
        }
        self.mostrar_ayuda("");
        let columna = BoxSizer::builder(Orientation::Vertical).build();
        columna.add_sizer(&grilla, 0, SizerFlag::Expand, 0);
        columna.add_sizer(&casillas, 0, SizerFlag::Expand, 0);
        interior.set_sizer(columna, true);
        let caja = BoxSizer::builder(Orientation::Vertical).build();
        caja.add(&interior, 0, SizerFlag::Expand, 0);
        self.marco_parametros.set_sizer(caja, true);
        self.interior.set(Some(interior));
        self.parametros.replace(lista);
        self.ajustar_desplazamiento();
    }

    /// Dice al formulario cuánto ocupa ahora su contenido, que cambió con
    /// los parámetros: de eso sale cuánto hay para desplazar.
    fn ajustar_desplazamiento(&self) {
        let ocupa = self.contenido.get_best_size();
        let pasos = |puntos: i32| (puntos + PASO - 1) / PASO;
        let (x, y) = self.formulario.get_view_start();
        self.formulario.set_scrollbars(ScrollBarConfig {
            pixels_per_unit_x: PASO,
            pixels_per_unit_y: PASO,
            no_units_x: pasos(ocupa.width),
            no_units_y: pasos(ocupa.height),
            x_pos: x,
            y_pos: y,
            no_refresh: false,
        });
        self.formulario.layout();
    }

    /// Da a un control la ayuda de su parámetro: como globo, como
    /// descripción para el lector de pantalla y, mientras tenga el foco,
    /// a la vista bajo los parámetros.
    fn con_ayuda<C: WxWidget + WxEvtHandler + Copy + 'static>(self: &Rc<Self>, control: &C, parametro: &Parametro) {
        if !parametro.ayuda.is_empty() {
            control.set_tooltip(&parametro.ayuda);
            control.set_accessibility_description(&parametro.ayuda);
        }
        self.seguir_foco(control, parametro.ayuda.clone());
    }

    /// Cuando `control` recibe el foco, se muestra su ayuda y el
    /// formulario se desplaza hasta dejarlo a la vista.
    fn seguir_foco<C: WxWidget + WxEvtHandler + Copy + 'static>(self: &Rc<Self>, control: &C, ayuda: String) {
        let (yo, enfocado) = (self.clone(), *control);
        teclas::al_enfocar(control, move || {
            yo.mostrar_ayuda(&ayuda);
            yo.acercar(&enfocado);
        });
    }

    /// Desplaza el formulario lo justo para que `control` se vea entero.
    fn acercar(&self, control: &impl WxWidget) {
        let origen = Point::new(0, 0);
        let arriba = control.client_to_screen(origen).y - self.formulario.client_to_screen(origen).y;
        let abajo = arriba + control.get_size().height;
        let alto = self.formulario.get_client_size().height;
        let puntos = if arriba < 0 {
            arriba - estilo::SEPARACION
        } else if abajo > alto {
            abajo - alto + estilo::SEPARACION
        } else {
            return;
        };
        // Hacia arriba o hacia abajo, siempre pasos enteros que alcancen.
        let pasos = if puntos < 0 { (puntos - PASO + 1) / PASO } else { (puntos + PASO - 1) / PASO };
        let (x, y) = self.formulario.get_view_start();
        self.formulario.scroll_coords(x, (y + pasos).max(0));
    }

    fn mostrar_ayuda(&self, texto: &str) {
        if self.ayuda.get_label() != texto {
            self.ayuda.set_label(&texto.replace('&', "&&"));
            self.ayuda.wrap(self.marco_parametros.get_size().width.max(200));
        }
    }

    /// Llena la lista de formatos con los del modo y elige el preferido.
    fn llenar_formatos(self: &Rc<Self>) {
        let entorno = self.entorno.borrow().clone();
        let lista = match &entorno {
            Some(entorno) if self.comprimiendo() => formatos::formatos_comprimir(entorno),
            Some(entorno) => formatos::formatos_descomprimir(entorno),
            None => Vec::new(),
        };
        self.armando.set(true);
        self.formato.clear();
        if let Some(entorno) = &entorno {
            for formato in &lista {
                self.formato.append(&formato.etiqueta(entorno));
            }
        }
        if let Some(preferido) = formatos::preferido(&lista) {
            self.formato.set_selection(preferido as u32);
        }
        self.armando.set(false);
        self.formatos.replace(lista);
        self.al_cambiar_formato();
    }

    fn al_cambiar_formato(self: &Rc<Self>) {
        self.armar_parametros();
        self.ajustar_clave();
        self.proponer_destino();
        self.actualizar_vista();
    }

    /// Propone el destino, salvo que el usuario haya escrito el suyo.
    fn proponer_destino(&self) {
        if self.destino_propio.get() {
            return;
        }
        let rutas = self.rutas.borrow();
        let propuesto = match (self.entorno.borrow().as_ref(), self.formato_elegido()) {
            (Some(entorno), Some(formato)) if !rutas.is_empty() => {
                logica::destino_propuesto(&rutas, formato, entorno, self.comprimiendo())
            }
            _ => String::new(),
        };
        drop(rutas);
        self.poner_destino(&propuesto);
    }

    fn poner_destino(&self, texto: &str) {
        self.armando.set(true);
        self.destino.set_value(texto);
        self.armando.set(false);
    }

    /// Pone en la lista lo que hay en `rutas`.
    fn mostrar_rutas(&self, elegida: Option<usize>) {
        self.elementos.clear();
        let rutas = self.rutas.borrow();
        for ruta in rutas.iter() {
            self.elementos.append(ruta);
        }
        if let Some(fila) = elegida.filter(|_| !rutas.is_empty()) {
            self.elementos.set_selection(fila.min(rutas.len() - 1) as u32, true);
        }
    }

    /// Cambió la operación: se empieza de cero.
    fn al_cambiar_modo(self: &Rc<Self>) {
        let comprimiendo = self.comprimiendo();
        self.rutas.borrow_mut().clear();
        self.mostrar_rutas(None);
        self.destino_propio.set(false);
        self.poner_destino("");
        self.borrar_claves();
        self.cifrar.set_value(false);
        self.rotulo_elementos.set_label(rotulo_elementos(comprimiendo));
        self.agregar.set_label(rotulo_agregar(comprimiendo));
        self.cifrar.set_label(rotulo_cifrar(comprimiendo));
        self.llenar_formatos();
        self.anunciar(anuncio_modo(comprimiendo));
    }

    /// Recuerda dónde se estuvo eligiendo, para abrir ahí la próxima vez.
    fn recordar_carpeta(&self, ruta: &str) {
        self.ultima_carpeta.replace(rutas::carpeta_de(ruta).to_owned());
    }

    fn agregar(self: &Rc<Self>) {
        let marco = &self.contexto.marco;
        let carpeta = self.ultima_carpeta.borrow().clone();
        if self.comprimiendo() {
            let Some(Elegido::Rutas(nuevas)) =
                selector::abrir(marco, &self.contexto, Modo::Elementos, "Agregar elementos para comprimir", &carpeta, "")
            else {
                return;
            };
            if let Some(primera) = nuevas.first() {
                self.recordar_carpeta(primera);
            }
            self.agregar_rutas(nuevas);
            return;
        }
        let Some(Elegido::Ruta(archivo)) =
            selector::abrir(marco, &self.contexto, Modo::Elegir, "Elegir el archivo a descomprimir", &carpeta, "")
        else {
            return;
        };
        self.recordar_carpeta(&archivo);
        self.poner_archivo(archivo);
    }

    /// Suma elementos a comprimir; los que ya estaban no se repiten.
    fn agregar_rutas(&self, nuevas: Vec<String>) {
        {
            let mut rutas = self.rutas.borrow_mut();
            for ruta in nuevas {
                if !rutas.contains(&ruta) {
                    rutas.push(ruta);
                }
            }
        }
        let cantidad = self.rutas.borrow().len();
        self.mostrar_rutas(cantidad.checked_sub(1));
        self.proponer_destino();
        self.actualizar_vista();
        self.anunciar(&texto_elementos(cantidad));
    }

    /// Fija el archivo a descomprimir y averigua su formato.
    fn poner_archivo(self: &Rc<Self>, archivo: String) {
        self.rutas.replace(vec![archivo.clone()]);
        self.mostrar_rutas(Some(0));
        self.proponer_destino();
        self.actualizar_vista();
        let Some(entorno) = self.entorno.borrow().clone() else {
            return;
        };
        let yo = self.clone();
        let para_reconocer = archivo.clone();
        self.contexto.sesion.operar(
            move |conexion| operaciones::reconocer(conexion, &entorno, &para_reconocer),
            move |resultado| {
                // Si entre tanto se eligió otra cosa, la respuesta no vale.
                if yo.comprimiendo() || yo.rutas.borrow().first() != Some(&archivo) {
                    return;
                }
                match resultado {
                    Err(error) => yo.contexto.sesion.mostrar_fallo("Descomprimir", &error),
                    Ok(reconocido) => match reconocido.formato {
                        Some(indice) => {
                            // Los parámetros se rehacen: si el foco estaba
                            // en uno, se quedaría en un control que ya no
                            // existe.
                            let en_parametros = yo.campos.borrow().iter().any(|(_, campo)| campo.tiene_foco());
                            yo.formato.set_selection(indice as u32);
                            yo.al_cambiar_formato();
                            if en_parametros {
                                yo.formato.set_focus();
                            }
                            let etiqueta = yo.formato.get_string_selection().unwrap_or_default();
                            let texto = if reconocido.mensaje.is_empty() {
                                format!("Formato: {etiqueta}")
                            } else {
                                reconocido.mensaje
                            };
                            yo.anunciar(&texto);
                        }
                        None => dialogos::mensaje(&yo.contexto.marco, "Descomprimir", &reconocido.mensaje),
                    },
                }
            },
        );
    }

    fn quitar(&self) {
        let Some(fila) = self.elementos.get_selection().map(|i| i as usize).filter(|i| *i < self.rutas.borrow().len())
        else {
            return self.anunciar(ELIJA_QUITAR);
        };
        self.rutas.borrow_mut().remove(fila);
        let cantidad = self.rutas.borrow().len();
        self.mostrar_rutas(Some(fila));
        self.proponer_destino();
        self.actualizar_vista();
        self.anunciar(&texto_elementos(cantidad));
    }

    fn limpiar(&self) {
        self.rutas.borrow_mut().clear();
        self.mostrar_rutas(None);
        self.proponer_destino();
        self.actualizar_vista();
        self.anunciar(QUITADOS);
    }

    fn examinar(&self) {
        let (Some(entorno), Some(formato)) = (self.entorno.borrow().clone(), self.formato_elegido()) else {
            return self.anunciar(SIN_ENTORNO);
        };
        let marco = &self.contexto.marco;
        let actual = self.destino.get_value().trim().to_owned();
        let ultima = self.ultima_carpeta.borrow().clone();
        let elegido = if self.comprimiendo() {
            let (carpeta, nombre) = logica::partes_guardar_como(&actual, &ultima, &self.rutas.borrow(), formato, &entorno);
            selector::abrir(marco, &self.contexto, Modo::Guardar, "Guardar el archivo comprimido como", &carpeta, &nombre)
        } else {
            let carpeta = if actual.is_empty() { ultima } else { actual };
            selector::abrir(marco, &self.contexto, Modo::Carpeta, "Elegir la carpeta de destino", &carpeta, "")
        };
        if let Some(Elegido::Ruta(ruta)) = elegido {
            self.destino_propio.set(true);
            self.poner_destino(&ruta);
            self.actualizar_vista();
        }
    }

    /// Si se puede empezar una operación. Si no, lo dice.
    fn libre(&self) -> bool {
        if self.ocupado.get() {
            self.anunciar(OCUPADO);
            return false;
        }
        match self.contexto.tareas.exigir_libre(GRUPO) {
            Ok(()) => true,
            Err(ocupada) => {
                dialogos::error(&self.contexto.marco, NOMBRE, &ocupada.to_string());
                false
            }
        }
    }

    fn ejecutar(self: &Rc<Self>) {
        if !self.libre() {
            return;
        }
        let marco = &self.contexto.marco;
        let Some(entorno) = self.entorno.borrow().clone() else {
            self.detectar();
            return dialogos::mensaje(marco, NOMBRE, SIN_ENTORNO);
        };
        if !formatos::hay_motores(&entorno) {
            return dialogos::mensaje(marco, NOMBRE, SIN_MOTORES);
        }
        let Some(datos) = self.datos() else {
            return dialogos::mensaje(marco, NOMBRE, SIN_FORMATO);
        };
        if datos.elementos.is_empty() {
            return dialogos::mensaje(marco, NOMBRE, SIN_ELEMENTOS);
        }
        if datos.destino.is_empty() {
            return dialogos::mensaje(marco, NOMBRE, SIN_DESTINO);
        }
        let clave = Zeroizing::new(if datos.cifrar { self.clave.get_value() } else { String::new() });
        let repetida = Zeroizing::new(self.repetir.get_value());
        let repetida = (datos.cifrar && datos.comprimiendo).then(|| repetida.as_str());
        if let Some(error) = logica::validar(&datos, &clave, repetida) {
            return dialogos::mensaje(marco, NOMBRE, &error);
        }
        if logica::comando(&entorno, &datos).is_empty() {
            return dialogos::mensaje(marco, NOMBRE, SIN_FORMATO);
        }
        let clave = datos.cifrar.then_some(clave);

        self.ocupado.set(true);
        self.anunciar("Comprobando los permisos y el destino…");
        let (yo, para_preparar) = (self.clone(), datos.clone());
        self.contexto.sesion.operar(
            move |conexion| operaciones::preparar(conexion, &entorno, &para_preparar, false),
            move |resultado| {
                yo.ocupado.set(false);
                let previa = match resultado {
                    Ok(previa) => previa,
                    Err(error) => return yo.contexto.sesion.mostrar_fallo(NOMBRE, &error),
                };
                if previa.permiso_incompleto {
                    yo.anunciar(INCOMPLETO);
                }
                for (titulo, texto, acepta) in preguntas(&previa) {
                    if !dialogos::confirmar(&yo.contexto.marco, titulo, &texto, acepta) {
                        return yo.anunciar(CANCELADA);
                    }
                }
                yo.lanzar(datos, clave, previa.permiso.is_some());
            },
        );
    }

    /// Lanza la operación ya confirmada. Como root, antes eleva la sesión.
    fn lanzar(self: &Rc<Self>, datos: Datos, clave: Option<Zeroizing<String>>, root: bool) {
        if !root {
            return self.correr(datos, clave, false);
        }
        self.ocupado.set(true);
        let yo = self.clone();
        self.contexto.sesion.operar_como_root(
            |conexion| Ok(Remoto::exigir_root(conexion)?),
            move |resultado| {
                yo.ocupado.set(false);
                match resultado {
                    None => yo.anunciar(CANCELADA),
                    Some(Err(error)) => yo.contexto.sesion.mostrar_fallo(NOMBRE, &error),
                    Some(Ok(())) => yo.correr(datos, clave, true),
                }
            },
        );
    }

    fn correr(self: &Rc<Self>, datos: Datos, clave: Option<Zeroizing<String>>, root: bool) {
        let (Some(conexion), Some(entorno)) = (self.contexto.sesion.conexion(), self.entorno.borrow().clone()) else {
            return;
        };
        let titulo = logica::titulo(&datos);
        let en_curso = EnCurso { datos: datos.clone(), clave: clave.clone(), root };
        let lanzada = self.contexto.tareas.lanzar(GRUPO, &titulo, true, move |tarea| {
            let cancelacion = tarea.cancelacion();
            let fin = operaciones::ejecutar(
                &*conexion,
                &entorno,
                &datos,
                clave.as_ref().map(|clave| clave.as_str()),
                root,
                cancelacion.as_ref(),
                &mut |porcentaje, detalle| {
                    let detalle = detalle_avance(porcentaje, detalle);
                    tarea.fijar_progreso(Progreso { porcentaje: porcentaje.map(f64::from), detalle });
                },
            )?;
            Ok(json!({ "desenlace": fin.desenlace.clave(), "exito": fin.exito, "problemas": fin.problemas }))
        });
        match lanzada {
            Ok(tarea) => {
                self.en_curso.replace(Some(en_curso));
                self.seguir(tarea, true);
            }
            Err(ocupada) => dialogos::error(&self.contexto.marco, NOMBRE, &ocupada.to_string()),
        }
    }

    fn seguir(&self, tarea: Arc<Tarea>, anunciar: bool) {
        self.panel_tarea.seguir(tarea.clone(), anunciar);
        self.siguiendo.replace(Some(tarea));
    }

    /// Se llama con cada novedad de las tareas: nota el final de la que se
    /// sigue.
    fn revisar_tarea(self: &Rc<Self>) {
        let termino = self.siguiendo.borrow().as_ref().is_some_and(|tarea| tarea.estado() != Estado::Corriendo);
        if !termino {
            return;
        }
        let Some(tarea) = self.siguiendo.take() else {
            return;
        };
        // La contraseña no se guarda más de lo que dura la operación.
        let en_curso = self.en_curso.take();
        // El final puede abrir un diálogo: va fuera del reloj de las
        // tareas, y solo si para entonces no se desconectó.
        let yo = self.clone();
        self.contexto.sesion.en_fondo(|_| Ok(()), move |_| yo.al_terminar(&tarea, en_curso));
    }

    fn al_terminar(self: &Rc<Self>, tarea: &Tarea, en_curso: Option<EnCurso>) {
        self.panel_tarea.refrescar();
        let marco = &self.contexto.marco;
        let titulo = tarea.titulo();
        match tarea.estado() {
            Estado::Terminada => {}
            // Quien canceló ya sabe qué pasó, y el panel lo anunció.
            Estado::Cancelada => return self.borrar_claves(),
            _ => {
                self.borrar_claves();
                if tarea.conexion_perdida() {
                    return self.contexto.sesion.mostrar_error(titulo, &ErrorRemoto::ConexionPerdida);
                }
                return dialogos::error(marco, titulo, &tarea.error().unwrap_or_default());
            }
        }
        let resultado = tarea.resultado().unwrap_or_default();
        let texto = |clave: &str| resultado[clave].as_str().unwrap_or_default().to_owned();
        let desenlace = Desenlace::desde(&texto("desenlace"));
        let problemas = texto("problemas");
        // La operación terminó: la contraseña no queda en los controles.
        // Si se reintenta como root, va con la que ya se tiene en memoria.
        self.borrar_claves();
        if desenlace == Desenlace::SinPermiso
            && let Some(en_curso) = en_curso.filter(|en_curso| !en_curso.root)
            && dialogos::confirmar(marco, "Permiso denegado", &pregunta_root(problemas.trim()), "Usar root")
        {
            return self.lanzar(en_curso.datos, en_curso.clave, true);
        }
        let resumen = texto_final(desenlace);
        self.anunciar(resumen);
        let cuerpo = cuerpo_final(desenlace, &texto("exito"), problemas.trim());
        match desenlace {
            Desenlace::Exito => dialogos::mensaje(marco, titulo, &format!("{resumen}\n\n{cuerpo}")),
            _ => dialogos::texto_largo(marco, titulo, resumen, &cuerpo),
        }
    }

    /// Averigua qué herramientas de compresión tiene el servidor.
    fn detectar(self: &Rc<Self>) {
        if self.detectando.replace(true) {
            return;
        }
        let epoca = self.epoca.get();
        let yo = self.clone();
        self.contexto.sesion.operar(
            |conexion| operaciones::detectar(conexion),
            move |resultado| {
                yo.detectando.set(false);
                if yo.epoca.get() != epoca {
                    // Era de otra máquina.
                    if yo.panel.is_shown() {
                        yo.detectar();
                    }
                    return;
                }
                match resultado {
                    Err(error) => yo.contexto.sesion.mostrar_fallo(NOMBRE, &error),
                    Ok(entorno) => {
                        let antes = yo.entorno.borrow().clone();
                        if antes.as_deref() == Some(&entorno) {
                            // Se volvió a mirar y no cambió nada.
                            return;
                        }
                        let hay = formatos::hay_motores(&entorno);
                        yo.poner_entorno(Some(entorno));
                        if hay && yo.encargo.borrow().is_some() {
                            yo.atender_encargo();
                        } else if hay {
                            yo.anunciar(&texto_detectadas(antes.is_some(), yo.formatos.borrow().len()));
                        } else {
                            dialogos::mensaje(&yo.contexto.marco, NOMBRE, SIN_MOTORES);
                        }
                    }
                }
            },
        );
    }

    /// Pasa a trabajar con las herramientas de `entorno`, o con ninguna.
    fn poner_entorno(self: &Rc<Self>, entorno: Option<Entorno>) {
        self.entorno.replace(entorno.map(Arc::new));
        self.llenar_formatos();
    }

    /// Hace lo que pidió otra sección: deja listo el formulario.
    fn atender_encargo(self: &Rc<Self>) {
        let Some(Encargo::Compresion { comprimiendo, elementos }) = self.encargo.take() else {
            return;
        };
        self.operacion.set_selection(if comprimiendo { 0 } else { 1 });
        self.al_cambiar_modo();
        if let Some(primero) = elementos.first() {
            self.recordar_carpeta(primero);
        }
        if comprimiendo {
            self.agregar_rutas(elementos);
        } else if let Some(archivo) = elementos.into_iter().next() {
            self.poner_archivo(archivo);
        }
    }

    /// Cambió la máquina: nada de lo que había vale.
    fn descartar(self: &Rc<Self>) {
        self.epoca.set(self.epoca.get() + 1);
        self.encargo.replace(None);
        self.en_curso.replace(None);
        self.rutas.borrow_mut().clear();
        self.mostrar_rutas(None);
        self.destino_propio.set(false);
        self.poner_destino("");
        self.ultima_carpeta.replace(String::new());
        self.cifrar.set_value(false);
        self.borrar_claves();
        self.poner_entorno(None);
    }

    /// Al volver a la sección: se retoma la tarea que siga corriendo y, si
    /// no se sabe qué tiene el servidor, se lo averigua.
    fn al_mostrar(self: &Rc<Self>) {
        if self.siguiendo.borrow().is_none()
            && let Some(tarea) = self.contexto.tareas.del_grupo(GRUPO).filter(|t| t.estado() == Estado::Corriendo)
        {
            self.seguir(tarea, false);
        }
        if let Some(encargo) = self.contexto.tomar_encargo(NOMBRE) {
            self.encargo.replace(Some(encargo));
        }
        let conocido = self.entorno.borrow().is_some();
        if conocido {
            self.atender_encargo();
        }
        // Las herramientas se vuelven a mirar cada vez que se entra: puede
        // haberse instalado alguna desde Programas. Con una operación en
        // marcha no, que el formulario es el de esa operación.
        let libre = self.siguiendo.borrow().is_none() && self.contexto.sesion.conexion().is_some();
        if !conocido || libre {
            self.detectar();
        }
    }
}

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let centrado = SizerFlag::AlignCenterVertical | SizerFlag::Right;
    let abajo = SizerFlag::Expand | SizerFlag::Bottom;

    // El formulario puede no caber entero (hay formatos con muchos
    // parámetros): se desplaza, y la operación en curso queda a la vista.
    let formulario = ScrolledWindow::builder(&panel).build();
    formulario.set_scroll_rate(PASO, PASO);
    let contenido = Panel::builder(&formulario).build();
    let forma = BoxSizer::builder(Orientation::Vertical).build();

    // --- Operación y formato -----------------------------------------------------
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let rotulo = StaticText::builder(&contenido).with_label(R_OPERACION).build();
    let operacion = Choice::builder(&contenido).build();
    operacion.append("Comprimir");
    operacion.append("Descomprimir");
    operacion.set_selection(0);
    fila.add(&rotulo, 0, centrado, estilo::SEPARACION / 2);
    fila.add(&operacion, 0, centrado, estilo::SEPARACION);
    let rotulo = StaticText::builder(&contenido).with_label(R_FORMATO).build();
    let formato = Choice::builder(&contenido).build();
    fila.add(&rotulo, 0, centrado, estilo::SEPARACION / 2);
    fila.add(&formato, 1, SizerFlag::AlignCenterVertical, 0);
    forma.add_sizer(&fila, 0, abajo, estilo::SEPARACION);

    // --- Elementos -----------------------------------------------------------------
    let rotulo_elementos = StaticText::builder(&contenido).with_label(R_ELEMENTOS).build();
    let elementos = ListBox::builder(&contenido).build();
    forma.add(&rotulo_elementos, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
    forma.add(&elementos, 2, abajo, estilo::SEPARACION / 2);
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let agregar = Button::builder(&contenido).with_label(R_AGREGAR).build();
    let quitar = Button::builder(&contenido).with_label(R_QUITAR).build();
    let limpiar = Button::builder(&contenido).with_label(R_LIMPIAR).build();
    fila.add(&agregar, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&quitar, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&limpiar, 0, SizerFlag::empty(), 0);
    forma.add_sizer(&fila, 0, SizerFlag::Bottom, estilo::SEPARACION);

    // --- Destino ---------------------------------------------------------------------
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let rotulo = StaticText::builder(&contenido).with_label(R_DESTINO).build();
    let destino = TextCtrl::builder(&contenido).build();
    let examinar = Button::builder(&contenido).with_label(R_EXAMINAR).build();
    fila.add(&rotulo, 0, centrado, estilo::SEPARACION / 2);
    fila.add(&destino, 1, centrado, estilo::SEPARACION);
    fila.add(&examinar, 0, SizerFlag::AlignCenterVertical, 0);
    forma.add_sizer(&fila, 0, abajo, estilo::SEPARACION);

    // --- Parámetros --------------------------------------------------------------------
    let titulo = StaticText::builder(&contenido).with_label("Parámetros del formato").build();
    let marco_parametros = Panel::builder(&contenido).build();
    forma.add(&titulo, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
    forma.add(&marco_parametros, 0, abajo, estilo::SEPARACION / 2);
    // Dos renglones, para que la ayuda no mueva lo que sigue.
    let ayuda = StaticText::builder(&contenido).with_label("").build();
    ayuda.set_min_size(Size::new(-1, ayuda.get_size().height * 2));
    forma.add(&ayuda, 0, abajo, estilo::SEPARACION / 2);

    // --- Contraseña ----------------------------------------------------------------------
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let cifrar = CheckBox::builder(&contenido).with_label(R_CIFRAR).build();
    let rotulo_clave = StaticText::builder(&contenido).with_label(R_CLAVE).build();
    let clave = TextCtrl::builder(&contenido).with_style(TextCtrlStyle::Password).build();
    let rotulo_repetir = StaticText::builder(&contenido).with_label(R_REPETIR).build();
    let repetir = TextCtrl::builder(&contenido).with_style(TextCtrlStyle::Password).build();
    forma.add(&cifrar, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
    fila.add(&rotulo_clave, 0, centrado, estilo::SEPARACION / 2);
    fila.add(&clave, 1, centrado, estilo::SEPARACION);
    fila.add(&rotulo_repetir, 0, centrado, estilo::SEPARACION / 2);
    fila.add(&repetir, 1, SizerFlag::AlignCenterVertical, 0);
    forma.add_sizer(&fila, 0, abajo, estilo::SEPARACION);

    // --- Vista previa ----------------------------------------------------------------------
    let rotulo = StaticText::builder(&contenido).with_label(R_VISTA).build();
    let vista = TextCtrl::builder(&contenido).with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly).build();
    let memoria = StaticText::builder(&contenido).with_label("").build();
    forma.add(&rotulo, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
    forma.add(&vista, 1, abajo, estilo::SEPARACION / 2);
    forma.add(&memoria, 0, abajo, estilo::SEPARACION);
    let ejecutar = Button::builder(&contenido).with_label(R_EJECUTAR).build();
    forma.add(&ejecutar, 0, SizerFlag::empty(), 0);
    contenido.set_sizer(forma, true);
    let marco = BoxSizer::builder(Orientation::Vertical).build();
    marco.add(&contenido, 1, SizerFlag::Expand, 0);
    formulario.set_sizer(marco, true);
    caja.add(&formulario, 3, abajo, estilo::SEPARACION);

    // --- La operación en curso ---------------------------------------------------------------
    let panel_tarea = PanelTarea::nuevo(&panel, contexto);
    caja.add(&panel_tarea.panel(), 1, SizerFlag::Expand, 0);
    panel.set_sizer(caja, true);

    let seccion = Rc::new(Compresion {
        contexto: contexto.clone(),
        panel,
        formulario,
        contenido,
        operacion,
        formato,
        rotulo_elementos,
        elementos,
        agregar,
        destino,
        marco_parametros,
        interior: Cell::new(None),
        campos: RefCell::default(),
        ayuda,
        cifrar,
        clave,
        repetir,
        vista,
        memoria,
        panel_tarea,
        entorno: RefCell::default(),
        formatos: RefCell::default(),
        parametros: RefCell::default(),
        rutas: RefCell::default(),
        destino_propio: Cell::new(false),
        ultima_carpeta: RefCell::default(),
        armando: Cell::new(false),
        ocupado: Cell::new(false),
        detectando: Cell::new(false),
        siguiendo: RefCell::default(),
        en_curso: RefCell::default(),
        encargo: RefCell::default(),
        epoca: Cell::new(0),
    });
    seccion.ajustar_clave();

    // El formulario sigue al foco, y la ayuda de un parámetro se borra al
    // dejarlo.
    seccion.seguir_foco(&operacion, String::new());
    seccion.seguir_foco(&formato, String::new());
    seccion.seguir_foco(&elementos, String::new());
    for boton in [&agregar, &quitar, &limpiar, &examinar, &ejecutar] {
        seccion.seguir_foco(boton, String::new());
    }
    for campo in [&destino, &clave, &repetir, &vista] {
        seccion.seguir_foco(campo, String::new());
    }
    seccion.seguir_foco(&cifrar, String::new());

    let s = seccion.clone();
    operacion.on_selection_changed(move |_| s.al_cambiar_modo());
    let s = seccion.clone();
    formato.on_selection_changed(move |_| {
        if !s.armando.get() {
            s.al_cambiar_formato();
        }
    });
    let s = seccion.clone();
    agregar.on_click(move |_| s.agregar());
    let s = seccion.clone();
    quitar.on_click(move |_| s.quitar());
    let s = seccion.clone();
    limpiar.on_click(move |_| s.limpiar());
    // En la lista, Supr quita el elemento elegido.
    let s = seccion.clone();
    teclas::al_pulsar(&elementos, move |tecla| {
        let es_supr = tecla.codigo == WXK_DELETE && !tecla.control && !tecla.alt;
        if es_supr {
            s.quitar();
        }
        es_supr
    });
    let s = seccion.clone();
    destino.on_text_changed(move |_| {
        if !s.armando.get() {
            s.destino_propio.set(!s.destino.get_value().trim().is_empty());
            s.actualizar_vista();
        }
    });
    let s = seccion.clone();
    examinar.on_click(move |_| s.examinar());
    let s = seccion.clone();
    cifrar.on_toggled(move |_| {
        s.ajustar_clave();
        s.actualizar_vista();
    });
    let s = seccion.clone();
    ejecutar.on_click(move |_| s.ejecutar());

    let s = seccion.clone();
    contexto.al_cambiar_tareas(move || s.revisar_tarea());
    // Al desconectar, o al entrar o salir de un contenedor, las
    // herramientas y los archivos son los de otra máquina.
    let s = seccion.clone();
    let visto = RefCell::new(maquina(&contexto.sesion.resumen()));
    contexto.sesion.al_cambiar(move || {
        let ahora = maquina(&s.contexto.sesion.resumen());
        if *visto.borrow() == ahora {
            return;
        }
        let activa = ahora.0;
        visto.replace(ahora);
        s.descartar();
        if activa && s.panel.is_shown() {
            s.detectar();
        }
    });

    let s = seccion.clone();
    let acciones = vec![Accion {
        etiqueta: "Ejecutar la compresión",
        atajo: None,
        tecla_local: None,
        ejecutar: Rc::new(move || s.ejecutar()),
    }];
    let s = seccion.clone();
    let al_mostrar: Rc<dyn Fn()> = Rc::new(move || s.al_mostrar());

    SeccionCreada {
        panel,
        acciones,
        foco: Rc::new(operacion),
        rotulos: ROTULOS.to_vec(),
        al_mostrar: Some(al_mostrar),
        puede_salir: None,
        enfocar: None,
        pruebas: pruebas(&seccion),
    }
}

/// Un servidor de ejemplo, para la autoprueba.
fn entorno_de_ejemplo() -> Entorno {
    nucleo::compresion::entorno::detectar(
        "bin|tar|/usr/bin/tar|tar (GNU tar) 1.35\nbin|gzip|/usr/bin/gzip|gzip 1.12\n\
         bin|xz|/usr/bin/xz|xz (XZ Utils) 5.4.5\nbin|7z|/usr/bin/7z|\nbin|zip|/usr/bin/zip|zip 3.0\n\
         bin|unzip|/usr/bin/unzip|UnZip 6.00\ncpus|8\nmem|17179869184|17179869184\ncap|tar-gnu",
    )
}

/// Los pasos de la autoprueba, que corre sin conexión.
fn pruebas(seccion: &Rc<Compresion>) -> Vec<Prueba> {
    let s = seccion.clone();
    let paso: Prueba = Box::new(move || {
        dialogos::anotados();
        if s.formato.get_count() != 0 || !s.campos.borrow().is_empty() {
            return Err("sin entorno, la sección de compresión ofrece formatos".into());
        }
        // Sin motores no se ejecuta nada: se dice qué falta.
        s.poner_entorno(Some(Entorno::default()));
        s.ejecutar();
        if dialogos::anotados() != vec![(NOMBRE.to_owned(), SIN_MOTORES.to_owned())] {
            return Err("sin motores de compresión no se avisó".into());
        }

        s.poner_entorno(Some(entorno_de_ejemplo()));
        if s.formato.get_count() == 0 || s.formato.get_selection().is_none() || s.campos.borrow().is_empty() {
            return Err("con entorno no se ofrecen formatos con sus parámetros".into());
        }
        s.ejecutar();
        if dialogos::anotados() != vec![(NOMBRE.to_owned(), SIN_ELEMENTOS.to_owned())] {
            return Err("sin elementos se pudo pedir una compresión".into());
        }
        s.quitar();
        if s.contexto.anunciador.ultimo() != ELIJA_QUITAR {
            return Err("quitar sin elegir un elemento no lo dijo".into());
        }

        // El destino se propone, y la vista previa sigue a los parámetros.
        s.agregar_rutas(vec!["/datos/a b.txt".to_owned(), "/datos/c".to_owned()]);
        if s.elementos.get_count() != 2 || s.contexto.anunciador.ultimo() != "2 elementos para comprimir." {
            return Err("los elementos agregados no quedaron en la lista".into());
        }
        let destino = s.destino.get_value();
        let vista = s.vista.get_value();
        if !destino.starts_with("/datos/") || !vista.contains("'a b.txt'") {
            return Err(format!("destino «{destino}» o vista previa «{vista}» inesperados"));
        }
        let nivel = s.campos.borrow().iter().find_map(|(clave, campo)| match campo {
            Campo::Eleccion(control) if *clave == "nivel" => Some(*control),
            _ => None,
        });
        let Some(nivel) = nivel else {
            return Err("el formato preferido no tiene nivel de compresión".into());
        };
        nivel.set_selection(0);
        s.actualizar_vista();
        if s.vista.get_value() == vista {
            return Err("la vista previa no cambió con el nivel".into());
        }
        // Un destino escrito por el usuario no se pisa.
        s.destino.set_value("/tmp/mio.tar.gz");
        s.destino_propio.set(true);
        s.agregar_rutas(vec!["/datos/d".to_owned()]);
        if s.destino.get_value() != "/tmp/mio.tar.gz" {
            return Err("se pisó el destino que escribió el usuario".into());
        }

        // La contraseña no aparece nunca en la vista previa.
        let con_clave = s.formatos.borrow().iter().position(|f| *f == Formato::SieteZ);
        let Some(con_clave) = con_clave else {
            return Err("el entorno de ejemplo no ofrece 7z".into());
        };
        s.formato.set_selection(con_clave as u32);
        s.al_cambiar_formato();
        if !s.cifrar.is_enabled() || s.clave.is_enabled() {
            return Err("con 7z no se ofrece la contraseña, o el campo está activo sin pedirla".into());
        }
        s.cifrar.set_value(true);
        s.ajustar_clave();
        s.clave.set_value("Secreta $1 'x'");
        s.repetir.set_value("otra");
        s.actualizar_vista();
        if s.vista.get_value().contains("Secreta") || !s.repetir.is_enabled() {
            return Err("la contraseña se ve en la vista previa".into());
        }
        s.ejecutar();
        let avisos = dialogos::anotados();
        if avisos.len() != 1 || !avisos[0].1.starts_with("Las dos contraseñas no coinciden") {
            return Err(format!("con contraseñas distintas se dijo {avisos:?}"));
        }

        // Cambiar de modo empieza de cero y conserva las teclas de acceso.
        s.operacion.set_selection(1);
        s.al_cambiar_modo();
        if s.elementos.get_count() != 0 || !s.destino.get_value().is_empty() || !s.clave.get_value().is_empty() {
            return Err("al pasar a descomprimir quedaron datos del modo anterior".into());
        }
        if s.rotulo_elementos.get_label() != R_ARCHIVO || s.agregar.get_label() != R_ELEGIR {
            return Err("al descomprimir no cambiaron los rótulos".into());
        }
        if !crate::ventana::teclas_repetidas(&rotulos(false)).is_empty() {
            return Err("al descomprimir se repiten teclas de acceso".into());
        }
        if s.contexto.anunciador.ultimo() != anuncio_modo(false) || s.repetir.is_enabled() {
            return Err("el modo descomprimir no se anunció".into());
        }
        // Lo que llega de Archivos deja listo el formulario.
        s.encargo.replace(Some(Encargo::Compresion { comprimiendo: true, elementos: vec!["/datos/x".to_owned()] }));
        s.atender_encargo();
        if !s.comprimiendo() || s.elementos.get_count() != 1 || !s.destino.get_value().starts_with("/datos/x") {
            return Err("el encargo de Archivos no dejó listo el formulario".into());
        }
        s.descartar();
        s.epoca.set(0);
        if s.formato.get_count() != 0 || s.entorno.borrow().is_some() {
            return Err("al cambiar de máquina quedó el entorno anterior".into());
        }
        Ok(true)
    });
    vec![paso]
}
