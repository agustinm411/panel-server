//! El editor de archivos de texto: la segunda vista de la sección
//! «Archivos».
//!
//! Es un cuadro de texto común, el control que mejor leen los lectores de
//! pantalla. Al guardar va la firma (fecha y tamaño) que tenía el archivo
//! al abrirlo: si en el servidor cambió desde entonces, se pregunta antes
//! de pisarlo. Lo que corre en el servidor es de
//! `remoto::operaciones::editor`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use remoto::conexion::Conexion;
use remoto::operaciones::archivos::abrir_sftp;
use remoto::operaciones::editor::{self as operaciones, Abierto, Guardado, Guardar};
use remoto::operaciones::ErrorOperacion;
use wxdragon::prelude::*;

use crate::dialogos::SinGuardar;
use crate::reloj::Reloj;
use crate::ventana::{Accion, Contexto};
use crate::{dialogos, estilo, hilo};

#[cfg(test)]
mod tests;

const R_CONTENIDO: &str = "Con&tenido:";
const R_GUARDAR: &str = "&Guardar";
const R_CERRAR: &str = "C&errar";

/// Los rótulos con tecla de acceso del editor.
#[cfg(test)]
pub const ROTULOS: &[&str] = &[R_GUARDAR, R_CERRAR];

/// Lo que se puede pedir desde el menú «Acciones» con un archivo abierto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pedido {
    Guardar,
    IrAlTexto,
    Cerrar,
}

/// Las acciones del menú con un archivo abierto: rótulo, atajo de la
/// ventana, tecla de acceso del control y pedido. Las teclas de acceso ya
/// las atienden los rótulos: en el menú solo se muestran.
pub const ACCIONES: [(&str, Option<&str>, Option<&str>, Pedido); 3] = [
    ("Guardar archivo", Some("Ctrl+S"), None, Pedido::Guardar),
    ("Ir al texto", None, Some("Alt+T"), Pedido::IrAlTexto),
    ("Cerrar archivo", None, Some("Alt+E"), Pedido::Cerrar),
];

const SIN_ARCHIVO: &str = "No hay ningún archivo abierto.";
const TITULO_CAMBIOS: &str = "Cambios sin guardar";
/// Cuánto se espera sin escribir antes de comparar con lo guardado: con un
/// archivo grande, hacerlo en cada tecla se notaría.
const ESPERA_MARCA_MS: i32 = 300;

/// Si lo escrito difiere de lo que hay en el servidor. El control puede
/// devolver los saltos a su manera: no cuentan.
pub fn hay_cambios(guardado: &str, actual: &str) -> bool {
    if guardado == actual {
        return false;
    }
    guardado.replace("\r\n", "\n") != actual.replace("\r\n", "\n")
}

pub fn rotulo_contenido(nombre: &str, sin_guardar: bool) -> String {
    let marca = if sin_guardar { " (sin guardar)" } else { "" };
    format!("Con&tenido de {}{marca}:", nombre.replace('&', "&&"))
}

pub fn texto_ruta(ruta: &str) -> String {
    format!("Ruta: {ruta}")
}

pub fn texto_abierto(nombre: &str) -> String {
    format!("Se abrió '{nombre}'. Control+S guarda en el servidor.")
}

pub fn pregunta_salir(nombre: &str) -> String {
    format!("'{nombre}' tiene cambios sin guardar.\n\nSi sale sin guardar, esos cambios se pierden. ¿Desea guardarlos antes de salir?")
}

/// Por qué no se guardó.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motivo {
    /// No se quiso o no se pudo conseguir root.
    SinRoot,
    /// El archivo cambió en el servidor y no se quiso pisarlo.
    Conflicto,
    /// Falta permiso y no se quiso guardar como root.
    FaltaPermiso,
    Fallo,
}

pub fn no_guardado(nombre: &str, motivo: Motivo) -> String {
    match motivo {
        Motivo::SinRoot => format!("No se guardó '{nombre}' en el servidor."),
        Motivo::Conflicto => format!("No se guardó '{nombre}' en el servidor. Los cambios siguen en el editor."),
        Motivo::FaltaPermiso => format!("No se guardó '{nombre}' en el servidor: falta permiso de escritura."),
        Motivo::Fallo => format!("No se pudo guardar '{nombre}'. Los cambios siguen en el editor."),
    }
}

/// Lo que sigue a un intento de guardar que no salió.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sigue {
    /// Preguntar si se pisa lo que cambió en el servidor.
    PreguntarConflicto(String),
    /// Preguntar si se guarda como root.
    PreguntarRoot(String),
    /// Repetirlo como root sin preguntar: la sesión ya está elevada.
    ComoRoot,
    Fallo,
}

pub fn tras_error(error: &ErrorOperacion, como_root: bool, sesion_root: bool) -> Sigue {
    match error {
        ErrorOperacion::Conflicto(pregunta) => Sigue::PreguntarConflicto(pregunta.clone()),
        ErrorOperacion::FaltaPermiso { .. } if como_root => Sigue::Fallo,
        ErrorOperacion::FaltaPermiso { .. } if sesion_root => Sigue::ComoRoot,
        ErrorOperacion::FaltaPermiso { mensaje, .. } => Sigue::PreguntarRoot(mensaje.clone()),
        _ => Sigue::Fallo,
    }
}

/// Lo que se hace al cerrar el archivo, con lo que haya para decir.
type AlCerrar = Rc<dyn Fn(Option<String>)>;

/// Lo que quedó pendiente de que se guarde.
enum Salida {
    /// Cerrar el archivo y volver a la lista.
    Cerrar,
    /// Repetir lo que pidió salir: cambiar de sección, desconectar, cerrar.
    Repetir(Rc<dyn Fn()>),
}

/// El archivo abierto y cómo está en el servidor.
struct Archivo {
    ruta: String,
    nombre: String,
    /// El texto tal como está en el servidor.
    guardado: String,
    firma: Option<nucleo::edicion::Firma>,
    crlf: bool,
    bom: bool,
    /// Se aceptó guardar como root: no se vuelve a preguntar.
    como_root: bool,
}

pub struct Editor {
    contexto: Contexto,
    panel: Panel,
    ruta: StaticText,
    rotulo: StaticText,
    texto: TextCtrl,
    guardar: Button,
    b_cerrar: Button,
    archivo: RefCell<Option<Archivo>>,
    guardando: Cell<bool>,
    /// Cambia con cada archivo: la respuesta de un guardado anterior no
    /// toca al que se abrió después.
    apertura: Cell<u64>,
    al_cerrar: RefCell<Option<AlCerrar>>,
    /// Se eligió guardar antes de salir: lo que sigue si se guarda bien.
    salida: RefCell<Option<Salida>>,
    /// El rótulo dice que hay cambios sin guardar.
    marcado: Cell<bool>,
    espera_marca: Reloj<Panel>,
}

impl Editor {
    pub fn nuevo(padre: &Panel, contexto: &Contexto) -> Rc<Editor> {
        let panel = Panel::builder(padre).build();
        let caja = BoxSizer::builder(Orientation::Vertical).build();
        let ruta = StaticText::builder(&panel).with_label("").build();
        caja.add(&ruta, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
        // El rótulo se crea justo antes que el cuadro: de ahí sale su nombre.
        let rotulo = StaticText::builder(&panel).with_label(R_CONTENIDO).build();
        caja.add(&rotulo, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
        let texto = TextCtrl::builder(&panel).with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::DontWrap).build();
        if let Some(mut fuente) = texto.get_font() {
            fuente.set_family(FontFamily::Teletype);
            texto.set_font(&fuente);
        }
        caja.add(&texto, 1, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
        let fila = BoxSizer::builder(Orientation::Horizontal).build();
        let guardar = Button::builder(&panel).with_label(R_GUARDAR).build();
        let cerrar = Button::builder(&panel).with_label(R_CERRAR).build();
        fila.add(&guardar, 0, SizerFlag::Right, estilo::SEPARACION);
        fila.add(&cerrar, 0, SizerFlag::empty(), 0);
        caja.add_sizer(&fila, 0, SizerFlag::empty(), 0);
        panel.set_sizer(caja, true);

        let editor = Rc::new(Editor {
            contexto: contexto.clone(),
            panel,
            ruta,
            rotulo,
            texto,
            guardar,
            b_cerrar: cerrar,
            archivo: RefCell::default(),
            guardando: Cell::new(false),
            apertura: Cell::new(0),
            al_cerrar: RefCell::default(),
            salida: RefCell::default(),
            marcado: Cell::new(false),
            espera_marca: Reloj::nuevo(&panel),
        });
        let e = Rc::downgrade(&editor);
        editor.espera_marca.on_tick(move |_| {
            if let Some(e) = e.upgrade() {
                e.marcar();
            }
        });
        let e = Rc::downgrade(&editor);
        editor.texto.on_text_updated(move |_| {
            if let Some(e) = e.upgrade() {
                e.espera_marca.start(ESPERA_MARCA_MS, true);
            }
        });
        let e = editor.clone();
        editor.guardar.on_click(move |_| e.guardar());
        let e = editor.clone();
        editor.b_cerrar.on_click(move |_| e.pedir_cierre());
        editor
    }

    pub fn panel(&self) -> Panel {
        self.panel
    }

    /// Lo que se hace al cerrar el archivo: volver a la lista y decir lo
    /// que se le pase.
    pub fn al_cerrar(&self, hacer: impl Fn(Option<String>) + 'static) {
        self.al_cerrar.replace(Some(Rc::new(hacer)));
    }

    /// Las acciones del menú mientras hay un archivo abierto.
    pub fn acciones(self: &Rc<Self>) -> Vec<Accion> {
        ACCIONES
            .iter()
            .map(|(etiqueta, atajo, tecla_local, pedido)| {
                let (e, pedido) = (self.clone(), *pedido);
                Accion { etiqueta, atajo: *atajo, tecla_local: *tecla_local, inicia_grupo: false, ejecutar: Rc::new(move || e.pedir(pedido)) }
            })
            .collect()
    }

    fn pedir(self: &Rc<Self>, pedido: Pedido) {
        match pedido {
            Pedido::Guardar => self.guardar(),
            Pedido::IrAlTexto => {
                self.enfocar();
            }
            Pedido::Cerrar => self.pedir_cierre(),
        }
    }

    pub fn abierto(&self) -> bool {
        self.archivo.borrow().is_some()
    }

    fn nombre(&self) -> Option<String> {
        self.archivo.borrow().as_ref().map(|a| a.nombre.clone())
    }

    fn anunciar(&self, texto: &str) {
        self.contexto.anunciador.anunciar(texto);
    }

    /// Muestra un archivo recién leído, con el cursor al principio.
    /// `enfocar` lleva el foco al texto: solo si el editor está a la vista.
    pub fn poner(&self, abierto: Abierto, enfocar: bool) {
        self.apertura.set(self.apertura.get() + 1);
        self.guardando.set(false);
        self.salida.replace(None);
        self.marcado.set(false);
        self.ruta.set_label(&texto_ruta(&abierto.ruta).replace('&', "&&"));
        self.rotulo.set_label(&rotulo_contenido(&abierto.nombre, false));
        self.texto.change_value(&abierto.texto);
        self.texto.set_insertion_point(0);
        let dicho = texto_abierto(&abierto.nombre);
        self.archivo.replace(Some(Archivo {
            ruta: abierto.ruta,
            nombre: abierto.nombre,
            guardado: abierto.texto,
            firma: abierto.firma,
            crlf: abierto.crlf,
            bom: abierto.bom,
            como_root: false,
        }));
        self.panel.layout();
        if enfocar {
            self.texto.set_focus();
        }
        self.anunciar(&dicho);
    }

    /// Lleva el foco al texto, si hay un archivo abierto.
    pub fn enfocar(&self) -> bool {
        if self.abierto() {
            self.texto.set_focus();
        }
        self.abierto()
    }

    pub fn hay_cambios(&self) -> bool {
        match self.archivo.borrow().as_ref() {
            Some(archivo) => hay_cambios(&archivo.guardado, &self.texto.get_value()),
            None => false,
        }
    }

    /// Pone al día el rótulo: dice si hay cambios sin guardar.
    fn marcar(&self) {
        let Some(nombre) = self.nombre() else {
            return;
        };
        let hay = self.hay_cambios();
        // Solo se toca si cambió: así el lector no lo relee.
        if self.marcado.replace(hay) != hay {
            self.rotulo.set_label(&rotulo_contenido(&nombre, hay));
            self.panel.layout();
        }
    }

    /// Antes de dejar la sección: si hay cambios sin guardar, pregunta. Si
    /// se elige guardar no se sale todavía: guardado el archivo, se repite
    /// lo que pidió salir.
    pub fn puede_salir(self: &Rc<Self>) -> bool {
        let repetir = self.contexto.salida_pedida();
        self.consultar_salida(repetir.map(Salida::Repetir))
    }

    fn consultar_salida(self: &Rc<Self>, salida: Option<Salida>) -> bool {
        if !self.hay_cambios() {
            return true;
        }
        let nombre = self.nombre().unwrap_or_default();
        match dialogos::sin_guardar(&self.contexto.marco, TITULO_CAMBIOS, &pregunta_salir(&nombre), "Salir sin guardar") {
            SinGuardar::Descartar => true,
            SinGuardar::Quedarse => {
                self.salida.replace(None);
                false
            }
            SinGuardar::Guardar => {
                self.salida.replace(salida);
                self.guardar();
                false
            }
        }
    }

    /// Olvida el archivo, sin preguntar ni avisar a nadie.
    pub fn olvidar(&self) {
        self.apertura.set(self.apertura.get() + 1);
        self.guardando.set(false);
        self.salida.replace(None);
        self.archivo.replace(None);
        self.texto.change_value("");
    }

    /// «Cerrar»: pregunta si hay cambios y vuelve a la lista.
    pub fn pedir_cierre(self: &Rc<Self>) {
        if self.abierto() && self.consultar_salida(Some(Salida::Cerrar)) {
            self.cerrar(None);
        }
    }

    fn cerrar(&self, decir: Option<String>) {
        self.olvidar();
        let al_cerrar = self.al_cerrar.borrow().clone();
        if let Some(al_cerrar) = al_cerrar {
            al_cerrar(decir);
        }
    }

    /// Lo que sigue a guardar bien. Lo escrito mientras se guardaba sigue
    /// sin guardar: salir vuelve a preguntar.
    fn tras_guardar(self: &Rc<Self>, mensaje: String) {
        self.guardando.set(false);
        self.marcar();
        match self.salida.take() {
            Some(Salida::Cerrar) if !self.hay_cambios() => self.cerrar(Some(mensaje)),
            Some(Salida::Cerrar) => {
                self.anunciar(&mensaje);
                self.pedir_cierre();
            }
            Some(Salida::Repetir(repetir)) => {
                self.anunciar(&mensaje);
                hilo::luego(move || repetir());
            }
            None => self.anunciar(&mensaje),
        }
    }

    /// «Guardar»: manda el texto al servidor.
    pub fn guardar(self: &Rc<Self>) {
        if !self.abierto() {
            return self.anunciar(SIN_ARCHIVO);
        }
        if self.guardando.get() {
            return;
        }
        self.guardando.set(true);
        self.anunciar("Guardando…");
        self.intentar(false);
    }

    fn intentar(self: &Rc<Self>, forzar: bool) {
        let texto = self.texto.get_value().replace("\r\n", "\n");
        let pedido = match self.archivo.borrow().as_ref() {
            Some(archivo) => Guardar {
                ruta: archivo.ruta.clone(),
                texto: texto.clone(),
                firma: archivo.firma,
                crlf: archivo.crlf,
                bom: archivo.bom,
                forzar,
                como_root: archivo.como_root,
            },
            None => return self.guardando.set(false),
        };
        let como_root = pedido.como_root;
        let trabajo = move |conexion: &Conexion| {
            let sftp = abrir_sftp(conexion, "Guardar")?;
            operaciones::guardar(conexion, &*sftp, &pedido)
        };
        let (yo, apertura) = (self.clone(), self.apertura.get());
        let al_volver = move |resultado: Option<Result<Guardado, ErrorOperacion>>| {
            if yo.apertura.get() == apertura {
                yo.tras_intento(resultado, texto, forzar);
            }
        };
        if como_root {
            self.contexto.sesion.operar_como_root(trabajo, al_volver);
        } else {
            self.contexto.sesion.operar(trabajo, move |resultado| al_volver(Some(resultado)));
        }
    }

    fn tras_intento(self: &Rc<Self>, resultado: Option<Result<Guardado, ErrorOperacion>>, texto: String, forzar: bool) {
        let nombre = self.nombre().unwrap_or_default();
        let dejar = |motivo: Motivo| {
            self.guardando.set(false);
            self.salida.replace(None);
            self.anunciar(&no_guardado(&nombre, motivo));
        };
        let error = match resultado {
            None => return dejar(Motivo::SinRoot),
            Some(Ok(guardado)) => {
                if let Some(archivo) = self.archivo.borrow_mut().as_mut() {
                    archivo.firma = guardado.firma;
                    archivo.guardado = texto;
                }
                return self.tras_guardar(guardado.mensaje);
            }
            Some(Err(error)) => error,
        };
        let como_root = self.archivo.borrow().as_ref().is_some_and(|a| a.como_root);
        let marco = &self.contexto.marco;
        match tras_error(&error, como_root, self.contexto.sesion.resumen().root) {
            Sigue::PreguntarConflicto(pregunta) => {
                if !dialogos::confirmar(marco, "Conflicto al guardar", &pregunta, "Sí") {
                    return dejar(Motivo::Conflicto);
                }
                self.intentar(true);
            }
            Sigue::PreguntarRoot(pregunta) => {
                if !dialogos::confirmar(marco, "Permiso denegado", &pregunta, "Usar root") {
                    return dejar(Motivo::FaltaPermiso);
                }
                self.usar_root(forzar);
            }
            Sigue::ComoRoot => self.usar_root(forzar),
            Sigue::Fallo => {
                self.contexto.sesion.mostrar_fallo("Guardar", &error);
                dejar(Motivo::Fallo);
            }
        }
    }

    fn usar_root(self: &Rc<Self>, forzar: bool) {
        if let Some(archivo) = self.archivo.borrow_mut().as_mut() {
            archivo.como_root = true;
        }
        self.intentar(forzar);
    }

    /// Para la autoprueba: lo que dicen los rótulos y el cuadro.
    pub fn a_la_vista(&self) -> (String, String, String) {
        (self.ruta.get_label(), self.rotulo.get_label(), self.texto.get_value())
    }

    /// Para la autoprueba: escribe como lo haría el usuario, con la marca
    /// puesta sin esperar.
    pub fn escribir(&self, texto: &str) {
        self.texto.set_value(texto);
        self.marcar();
    }
}
