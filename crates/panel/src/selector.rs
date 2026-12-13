//! Selector de archivos del servidor.
//!
//! Un diálogo que recorre las carpetas del servidor con las mismas
//! operaciones que la sección «Archivos». Sirve para elegir un archivo que
//! ya existe, decidir dónde guardar uno nuevo, elegir varios archivos y
//! carpetas a la vez o elegir una carpeta. Intro sobre una carpeta entra en
//! ella; sobre un archivo, pone su nombre en el campo de abajo; Aceptar
//! confirma. Al elegir una carpeta vale la que está abierta.

use std::cell::RefCell;
use std::rc::Rc;

use nucleo::listado::{Entrada, descripcion_tipo, es_navegable, tamano_legible};
use nucleo::rutas;
use remoto::operaciones::archivos::{self as operaciones, Listado};
use wxdragon::keycode::{WXK_NUMPAD_ENTER, WXK_RETURN};
use wxdragon::prelude::*;

use crate::hilo::{self, Vigencia};
use crate::ventana::Contexto;
use crate::{dialogos, estilo, teclas};

#[cfg(test)]
mod tests;

/// Para qué se abre el selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    /// Un archivo que ya existe.
    Elegir,
    /// Dónde guardar un archivo nuevo.
    Guardar,
    /// Varios archivos y carpetas.
    Elementos,
    /// Una carpeta: la que está abierta.
    Carpeta,
}

/// Lo que se eligió.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Elegido {
    Ruta(String),
    Rutas(Vec<String>),
}

const R_RUTA: &str = "R&uta:";
const R_IR: &str = "&Ir";
const R_TABLA: &str = "Cont&enido de la carpeta:";

/// Los rótulos con tecla de acceso que el selector tiene siempre.
#[cfg(test)]
pub const ROTULOS: &[&str] = &[R_RUTA, R_IR, R_TABLA];

pub const SIN_CARPETA: &str = "Todavía no se abrió ninguna carpeta.";

const COLUMNAS: [(&str, i32); 4] = [("Nombre", 260), ("Tipo", 140), ("Tamaño", 100), ("Modificado", 150)];
const TAMANO: (i32, i32) = (720, 520);

/// El rótulo del campo del nombre, en los modos que lo tienen.
pub fn rotulo_nombre(modo: Modo) -> Option<&'static str> {
    match modo {
        Modo::Elegir => Some("Arc&hivo elegido:"),
        Modo::Guardar => Some("&Nombre del archivo:"),
        Modo::Elementos | Modo::Carpeta => None,
    }
}

/// Cómo se elige en cada modo.
pub fn ayuda(modo: Modo) -> &'static str {
    match modo {
        Modo::Elementos => {
            "Seleccione en la lista lo que quiere elegir; con Control o Mayúsculas se seleccionan varios. Intro \
             sobre una carpeta entra en ella."
        }
        Modo::Carpeta => "Se elige la carpeta que está abierta. Intro sobre una carpeta entra en ella.",
        Modo::Elegir | Modo::Guardar => {
            "Intro sobre una carpeta entra en ella. Intro sobre un archivo pone su nombre en el campo de abajo."
        }
    }
}

fn rotulo_tabla(ruta: &str) -> String {
    format!("Cont&enido de {}:", ruta.replace('&', "&&"))
}

/// Lo que se muestra de una entrada: nombre, tipo, tamaño y fecha.
pub fn celdas(entrada: &Entrada) -> [String; 4] {
    let tamano = if es_navegable(entrada) { String::new() } else { tamano_legible(&entrada.tamano) };
    [entrada.nombre.clone(), descripcion_tipo(entrada).to_owned(), tamano, entrada.fecha.clone()]
}

/// Lo escrito en el campo puede ser una ruta absoluta.
fn unir(carpeta: &str, nombre: &str) -> String {
    if nombre.starts_with('/') { nombre.to_owned() } else { rutas::unir(carpeta, nombre) }
}

/// Lo elegido, comprobado, o por qué no vale. `ruta` es la carpeta
/// abierta, `nombre` lo escrito en el campo y `marcadas` los nombres
/// seleccionados en la lista.
pub fn ruta_elegida(
    modo: Modo,
    ruta: &str,
    entradas: &[Entrada],
    nombre: &str,
    marcadas: &[String],
) -> Result<Elegido, String> {
    if ruta.is_empty() {
        return Err(SIN_CARPETA.to_owned());
    }
    match modo {
        Modo::Carpeta => Ok(Elegido::Ruta(ruta.to_owned())),
        Modo::Elementos if marcadas.is_empty() => Err("Marque al menos un archivo o carpeta de la lista.".to_owned()),
        Modo::Elementos => Ok(Elegido::Rutas(marcadas.iter().map(|nombre| unir(ruta, nombre)).collect())),
        Modo::Elegir | Modo::Guardar => {
            let nombre = nombre.trim();
            if nombre.is_empty() {
                let falta = if modo == Modo::Guardar { "Escriba el nombre del archivo." } else { "Elija un archivo de la lista." };
                return Err(falta.to_owned());
            }
            let entrada = entradas.iter().find(|e| e.nombre == nombre);
            if entrada.is_some_and(es_navegable) {
                return Err(format!("«{nombre}» es una carpeta."));
            }
            if modo == Modo::Elegir && !nombre.contains('/') && entrada.is_none() {
                return Err(format!("No existe «{nombre}» en {ruta}."));
            }
            Ok(Elegido::Ruta(unir(ruta, nombre)))
        }
    }
}

/// La carpeta que se ve.
#[derive(Default)]
struct Abierta {
    ruta: String,
    entradas: Vec<Entrada>,
}

impl Abierta {
    /// La fila «..» está siempre, salvo en la raíz.
    fn desfase(&self) -> usize {
        usize::from(!self.ruta.is_empty() && self.ruta != "/")
    }

    fn filas(&self) -> usize {
        if self.ruta.is_empty() { 0 } else { self.entradas.len() + self.desfase() }
    }

    fn entrada(&self, fila: usize) -> Option<&Entrada> {
        fila.checked_sub(self.desfase()).and_then(|i| self.entradas.get(i))
    }

    fn celdas(&self, fila: usize) -> Option<[String; 4]> {
        if fila < self.desfase() {
            return Some(["..".to_owned(), "Carpeta contenedora".to_owned(), String::new(), String::new()]);
        }
        self.entrada(fila).map(celdas)
    }
}

struct Selector {
    contexto: Contexto,
    dialogo: Dialog,
    modo: Modo,
    campo_ruta: TextCtrl,
    rotulo_tabla: StaticText,
    lista: ListCtrl,
    nombre: Option<TextCtrl>,
    error: StaticText,
    abierta: Rc<RefCell<Abierta>>,
    /// Solo vale la respuesta del último pedido de listado.
    vigencia: Vigencia,
    elegido: RefCell<Option<Elegido>>,
}

impl Selector {
    fn decir_error(&self, texto: &str) {
        self.error.set_label(&texto.replace('&', "&&"));
        self.dialogo.layout();
        if !texto.is_empty() {
            self.contexto.anunciador.anunciar(texto);
        }
    }

    /// Lee una carpeta. `enfocar` lleva el foco a la lista cuando llega;
    /// `respaldo` es la que se intenta si esta no se pudo abrir.
    fn cargar(self: &Rc<Self>, ruta: String, enfocar: bool, respaldo: Option<String>) {
        self.decir_error("");
        let ficha = self.vigencia.renovar();
        let ya_root = self.contexto.sesion.resumen().root;
        let yo = self.clone();
        self.contexto.sesion.con_permiso(
            move |conexion, root| operaciones::listar(conexion, &ruta, root || ya_root),
            move |resultado| {
                if !ficha.vigente() {
                    return;
                }
                match resultado {
                    Some(Ok(listado)) => yo.mostrar(listado, enfocar),
                    otro => {
                        // No se abrió: la ruta escrita vuelve a ser la que se ve.
                        let actual = yo.abierta.borrow().ruta.clone();
                        yo.campo_ruta.set_value(&actual);
                        match (otro, respaldo) {
                            (_, Some(respaldo)) => yo.cargar(respaldo, enfocar, None),
                            (Some(Err(error)), None) => yo.decir_error(&error.to_string()),
                            (_, None) => {}
                        }
                    }
                }
            },
        );
    }

    fn filas_elegidas(&self) -> Vec<usize> {
        let mut filas = Vec::new();
        let mut fila = -1;
        loop {
            fila = self.lista.get_next_item(i64::from(fila), ListNextItemFlag::All, ListItemState::Selected);
            if fila < 0 {
                return filas;
            }
            filas.push(fila as usize);
        }
    }

    fn mostrar(&self, listado: Listado, enfocar: bool) {
        for fila in self.filas_elegidas() {
            self.lista.set_item_state(fila as i64, ListItemState::None, ListItemState::Selected);
        }
        let (total, dicho) = {
            let mut abierta = self.abierta.borrow_mut();
            abierta.ruta = listado.ruta;
            abierta.entradas = listado.entradas;
            let cantidad = abierta.entradas.len();
            let plural = if cantidad == 1 { "" } else { "s" };
            (abierta.filas(), format!("{cantidad} elemento{plural} en {}", abierta.ruta))
        };
        self.lista.set_item_count(total as i64);
        if total > 0 {
            self.lista.refresh_items(0, total as i64 - 1);
            let estado = ListItemState::Selected | ListItemState::Focused;
            self.lista.set_item_state(0, estado, estado);
            self.lista.ensure_visible(0);
        }
        let ruta = self.abierta.borrow().ruta.clone();
        self.campo_ruta.set_value(&ruta);
        self.rotulo_tabla.set_label(&rotulo_tabla(&ruta));
        self.dialogo.layout();
        if enfocar {
            self.lista.set_focus();
        }
        self.contexto.anunciador.anunciar(&dicho);
    }

    fn ir(self: &Rc<Self>) {
        self.cargar(self.campo_ruta.get_value().trim().to_owned(), true, None);
    }

    /// Intro o doble clic en una fila.
    fn activar(self: &Rc<Self>, fila: usize) {
        let (padre, entrada, ruta) = {
            let abierta = self.abierta.borrow();
            (fila < abierta.desfase(), abierta.entrada(fila).cloned(), abierta.ruta.clone())
        };
        if padre {
            return self.cargar(rutas::padre(&ruta), true, None);
        }
        let Some(entrada) = entrada else {
            return;
        };
        if es_navegable(&entrada) {
            return self.cargar(rutas::unir(&ruta, &entrada.nombre), true, None);
        }
        // Un archivo no se abre: al elegir varios o una carpeta, no cuenta.
        if let Some(campo) = &self.nombre {
            campo.set_value(&entrada.nombre);
            campo.set_focus();
            self.decir_error("");
            self.contexto.anunciador.anunciar(&format!("Elegido {}. Pulse Aceptar.", entrada.nombre));
        }
    }

    fn aceptar(&self) {
        let resultado = {
            let abierta = self.abierta.borrow();
            let escrito = self.nombre.as_ref().map(|campo| campo.get_value()).unwrap_or_default();
            let marcadas: Vec<String> =
                self.filas_elegidas().into_iter().filter_map(|f| abierta.entrada(f)).map(|e| e.nombre.clone()).collect();
            ruta_elegida(self.modo, &abierta.ruta, &abierta.entradas, &escrito, &marcadas)
        };
        match resultado {
            Ok(elegido) => {
                self.elegido.replace(Some(elegido));
                self.dialogo.end_modal(ID_OK);
            }
            Err(motivo) => {
                self.decir_error(&motivo);
                match &self.nombre {
                    Some(campo) => campo.set_focus(),
                    None => self.lista.set_focus(),
                }
            }
        }
    }
}

/// Abre el selector sobre `ruta` (vacía: la carpeta personal) y devuelve
/// lo elegido, o `None` si se canceló. `nombre` es lo que se propone en el
/// campo del nombre.
pub fn abrir(
    padre: &dyn WxWidget,
    contexto: &Contexto,
    modo: Modo,
    titulo: &str,
    ruta: &str,
    nombre: &str,
) -> Option<Elegido> {
    dialogos::automatico(titulo, ayuda(modo)).map_or(Some(()), |_| None)?;

    let dialogo = Dialog::builder(padre, titulo)
        .with_style(DialogStyle::DefaultDialogStyle | DialogStyle::ResizeBorder)
        .with_size(TAMANO.0, TAMANO.1)
        .build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let lados = SizerFlag::Left | SizerFlag::Right;

    let fila_ruta = BoxSizer::builder(Orientation::Horizontal).build();
    let rotulo_ruta = StaticText::builder(&dialogo).with_label(R_RUTA).build();
    let campo_ruta = TextCtrl::builder(&dialogo).with_style(TextCtrlStyle::ProcessEnter).build();
    let ir = Button::builder(&dialogo).with_label(R_IR).build();
    fila_ruta.add(&rotulo_ruta, 0, SizerFlag::AlignCenterVertical | SizerFlag::Right, estilo::SEPARACION);
    fila_ruta.add(&campo_ruta, 1, SizerFlag::AlignCenterVertical | SizerFlag::Right, estilo::SEPARACION);
    fila_ruta.add(&ir, 0, SizerFlag::AlignCenterVertical, 0);
    caja.add_sizer(&fila_ruta, 0, SizerFlag::Expand | lados | SizerFlag::Top, estilo::MARGEN);

    // El rótulo se crea justo antes que la tabla: de ahí sale su nombre.
    let rotulo = StaticText::builder(&dialogo).with_label(R_TABLA).build();
    caja.add(&rotulo, 0, SizerFlag::Expand | lados | SizerFlag::Top, estilo::SEPARACION);
    let mut estilo_lista = ListCtrlStyle::Report | ListCtrlStyle::Virtual;
    if modo != Modo::Elementos {
        estilo_lista |= ListCtrlStyle::SingleSel;
    }
    let lista = ListCtrl::builder(&dialogo).with_style(estilo_lista).build();
    for (i, (columna, ancho)) in COLUMNAS.iter().enumerate() {
        lista.insert_column(i as i64, columna, ListColumnFormat::Left, *ancho);
    }
    caja.add(&lista, 1, SizerFlag::Expand | lados | SizerFlag::Top, estilo::SEPARACION / 2);
    let abierta: Rc<RefCell<Abierta>> = Rc::default();
    let visibles = abierta.clone();
    lista.set_virtual_text_callback(move |fila, columna| {
        let celdas = visibles.borrow().celdas(fila as usize);
        celdas.and_then(|celdas| celdas.get(columna as usize).cloned()).unwrap_or_default()
    });

    let texto_ayuda = StaticText::builder(&dialogo).with_label(ayuda(modo)).build();
    texto_ayuda.wrap(TAMANO.0 - 4 * estilo::MARGEN);
    caja.add(&texto_ayuda, 0, lados | SizerFlag::Top, estilo::SEPARACION);

    let campo_nombre = rotulo_nombre(modo).map(|rotulo| {
        let rotulo = StaticText::builder(&dialogo).with_label(rotulo).build();
        let campo = TextCtrl::builder(&dialogo).with_value(nombre).build();
        caja.add(&rotulo, 0, lados | SizerFlag::Top, estilo::SEPARACION);
        caja.add(&campo, 0, SizerFlag::Expand | lados, estilo::MARGEN);
        campo
    });
    let error = StaticText::builder(&dialogo).with_label("").build();
    caja.add(&error, 0, SizerFlag::Expand | lados | SizerFlag::Top, estilo::SEPARACION);

    let fila_botones = BoxSizer::builder(Orientation::Horizontal).build();
    // Sin el identificador de «Aceptar» del sistema: el diálogo solo se
    // cierra cuando lo elegido vale.
    let aceptar = Button::builder(&dialogo).with_label("Aceptar").build();
    let cancelar = Button::builder(&dialogo).with_id(ID_CANCEL).with_label("Cancelar").build();
    fila_botones.add(&aceptar, 0, SizerFlag::Right, estilo::SEPARACION);
    fila_botones.add(&cancelar, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&fila_botones, 0, SizerFlag::All | SizerFlag::AlignRight, estilo::MARGEN);
    dialogo.set_escape_id(ID_CANCEL);
    aceptar.set_default();
    dialogo.set_sizer(caja, true);
    dialogo.centre();

    let selector = Rc::new(Selector {
        contexto: contexto.clone(),
        dialogo,
        modo,
        campo_ruta,
        rotulo_tabla: rotulo,
        lista,
        nombre: campo_nombre,
        error,
        abierta,
        vigencia: Vigencia::default(),
        elegido: RefCell::default(),
    });
    let s = selector.clone();
    ir.on_click(move |_| s.ir());
    // Intro en la ruta va a esa carpeta; no acepta el diálogo.
    let s = selector.clone();
    teclas::al_pulsar(&campo_ruta, move |tecla| {
        let es_intro = tecla.codigo == WXK_RETURN || tecla.codigo == WXK_NUMPAD_ENTER;
        if es_intro {
            s.ir();
        }
        es_intro
    });
    let s = selector.clone();
    lista.on_item_activated(move |evento| {
        if let Ok(fila) = usize::try_from(evento.get_item_index()) {
            s.activar(fila);
        }
    });
    let s = selector.clone();
    aceptar.on_click(move |_| s.aceptar());

    // Si la carpeta pedida no se puede abrir, se empieza en la personal.
    let respaldo = (!ruta.is_empty()).then(String::new);
    selector.cargar(ruta.to_owned(), false, respaldo);
    campo_ruta.set_focus();
    {
        // El listado llega con el diálogo abierto, aunque este se haya
        // abierto desde otro diálogo.
        let _reanudar = hilo::Reanudar::nueva();
        let _reloj = crate::reloj::atender_en(&dialogo);
        let _encima = dialogos::Encima::nueva(&dialogo);
        dialogo.show_modal();
    }
    // Una respuesta que llegue tarde no encuentra a quién avisar.
    selector.vigencia.renovar();
    let elegido = selector.elegido.take();
    dialogo.destroy();
    elegido
}
