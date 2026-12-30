//! Sección «Archivos»: el administrador de archivos del servidor.
//!
//! La tabla es un `ListCtrl` virtual con selección múltiple, como la que se
//! ensayó en el prototipo. Los comandos y los textos son de `nucleo`; lo
//! que corre en el servidor, de `remoto::operaciones::archivos`. Aquí se
//! elige, se confirma y se dice cómo salió.
//!
//! Todo va primero con la identidad del usuario conectado; si falta
//! permiso se ofrece repetirlo como root ([`Sesion::con_permiso`]).
//!
//! [`Sesion::con_permiso`]: crate::sesion::Sesion::con_permiso

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use nucleo::archivos::{
    alcanza, descripcion, elementos, error_pegar, mensaje_supresion, plural, texto_ocupado, validar_nombre,
};
use nucleo::listado::{Entrada, Tamano, descripcion_tipo, es_navegable, tamano_bytes, tamano_legible};
use nucleo::rutas;
use remoto::conexion::Conexion;
use remoto::error::ErrorRemoto;
use remoto::operaciones::ErrorOperacion;
use nucleo::compresion::formatos;
use remoto::operaciones::archivos::{self as operaciones, Listado};
use remoto::operaciones::compresion as operaciones_compresion;
use remoto::operaciones::Remoto;
use remoto::operaciones::editor::{self as operaciones_editor, Abierto};
use remoto::tareas::{ErrorTarea, Estado, Progreso, Tarea};
use remoto::transferencia::{self, PlanSubida};
use serde_json::{Value, json};
use wxdragon::keycode::{WXK_BACK, WXK_DELETE, WXK_F2};
use wxdragon::prelude::*;

use crate::atajos::Otra;
use crate::editor::{self, Editor};
use crate::hilo::Vigencia;
use crate::panel_tarea::{self, PanelTarea};
use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};
use crate::compresion::{self, EnCurso};
use crate::{dialogos, dialogos_archivos, estilo, teclas};

#[cfg(test)]
mod tests;

pub const NOMBRE: &str = "Archivos";

/// Lo que deja una descarga como resultado de su tarea. Si faltó permiso
/// a mitad de camino no es un error: queda anotado, para ofrecer repetirla
/// como root cuando la tarea termina.
pub fn resultado_descarga(resultado: Result<Vec<String>, ErrorOperacion>, exito: &str) -> Result<Value, ErrorTarea> {
    match resultado {
        Ok(omitidos) => Ok(json!({ "exito": exito, "omitidos": omitidos })),
        Err(ErrorOperacion::FaltaPermiso { mensaje, pregunta }) => {
            Ok(json!({ "pide_root": crate::sesion::texto_permiso(&mensaje, &pregunta) }))
        }
        Err(error) => Err(error.into()),
    }
}

/// La pregunta que dejó una descarga a la que le faltó permiso.
pub fn pide_root(resultado: &Value) -> Option<&str> {
    resultado["pide_root"].as_str()
}

/// Las transferencias comparten grupo: corre una sola a la vez.
const GRUPO: &str = "archivos";

/// El primer identificador del menú contextual de la tabla. Queda por
/// debajo de los del menú «Acciones» de la ventana: si el pedido llegara
/// a ella, no haría nada.
const ID_CONTEXTUAL: Id = ID_HIGHEST + 80;

/// Cuántas carpetas se miden a la vez.
const MEDICIONES_A_LA_VEZ: usize = 4;

const R_RUTA: &str = "R&uta:";
const R_IR: &str = "Ir";
const R_TABLA: &str = "Cont&enido de la carpeta:";
const R_SUBIR_NIVEL: &str = "Subir ni&vel";
const R_ACTUALIZAR: &str = "Actuali&zar";
const R_SUBIR: &str = "Su&bir archivos…";
const R_DESCARGAR: &str = "&Descargar…";
const R_PEGAR: &str = "Pe&gar";
const R_RENOMBRAR: &str = "Reno&mbrar…";
const R_ELIMINAR: &str = "Elim&inar";
const R_PERMISOS: &str = "Pe&rmisos…";

/// Los rótulos con tecla de acceso de la sección, con los del panel de
/// la transferencia.
pub const ROTULOS: &[&str] = &[
    R_RUTA,
    R_TABLA,
    R_SUBIR_NIVEL,
    R_ACTUALIZAR,
    R_SUBIR,
    R_DESCARGAR,
    R_PEGAR,
    R_RENOMBRAR,
    R_ELIMINAR,
    R_PERMISOS,
    panel_tarea::R_SALIDA,
    panel_tarea::R_CANCELAR,
];

/// Lo que la tabla atiende además de las acciones.
const OTRAS_TECLAS: &[Otra] = &[("Abrir la carpeta o el archivo", "Intro"), ("Menú contextual", "Shift+F10")];

/// Encabezado y ancho inicial de cada columna.
const COLUMNAS: [(&str, i32); 7] = [
    ("Nombre", 220),
    ("Tipo", 170),
    ("Tamaño", 110),
    ("Permisos", 110),
    ("Propietario", 90),
    ("Grupo", 90),
    ("Modificado", 150),
];

const OCUPADO: &str = "Hay una operación en curso.";
const EDITANDO: &str = "Hay un archivo abierto en el editor. Ciérrelo para volver a la lista.";
const NADA_DESCARGADO: &str = "No se descargó nada.";
const SIN_SELECCION: &str = "Seleccione al menos un archivo o carpeta";
const UN_ARCHIVO: &str = "Para descomprimir, seleccione un solo archivo.";
const UN_ELEMENTO: &str = "Para renombrar, seleccione un solo elemento.";
const SIN_CAMBIOS: &str = "No se hizo ningún cambio.";
const TITULO_RENOMBRAR: &str = "Renombrar";
const TITULO_LISTA: &str = "No se pudo abrir la carpeta";
const TITULO_SUBIR: &str = "Subir al servidor";
const TITULO_DESCARGAR: &str = "Descargar del servidor";
const A_MEDIAS: &str = "Puede haber quedado contenido a medio copiar.";

// --- Lo que se muestra -----------------------------------------------------------

/// La primera fila de toda carpeta que no sea la raíz.
pub fn fila_padre() -> [String; 7] {
    let mut fila: [String; 7] = Default::default();
    fila[0] = "..".to_owned();
    fila[1] = "Carpeta contenedora".to_owned();
    fila
}

/// Las celdas de una entrada. `tamano` es lo que midió la carpeta, si ya
/// se midió.
pub fn fila_de(entrada: &Entrada, tamano: Option<&str>) -> [String; 7] {
    let tamano = if entrada.tipo == "d" {
        tamano.unwrap_or("Calculando…").to_owned()
    } else if es_navegable(entrada) {
        String::new()
    } else {
        tamano_legible(&entrada.tamano)
    };
    [
        // El nombre puede traer tabuladores o saltos de línea; en una celda
        // se muestran como espacios.
        entrada.nombre.replace(['\t', '\n', '\r'], " "),
        descripcion_tipo(entrada).to_owned(),
        tamano,
        entrada.permisos.clone(),
        entrada.usuario.clone(),
        entrada.grupo.clone(),
        entrada.fecha.clone(),
    ]
}

/// Lo que ocupa una carpeta, con el motivo por el que el número no es
/// exacto, si lo hay.
pub fn texto_tamano(tamano: &Tamano) -> String {
    if tamano.motivo.is_empty() { tamano.texto.clone() } else { format!("{} ({})", tamano.texto, tamano.motivo) }
}

fn avisos(aviso: &str) -> String {
    if aviso.is_empty() { String::new() } else { format!("  Avisos: {aviso}") }
}

/// Lo que se anuncia al listar.
pub fn texto_listado(cantidad: usize, ruta: &str, aviso: &str) -> String {
    format!("{cantidad} elemento{} en {ruta}{}", plural(cantidad), avisos(aviso))
}

/// Lo que se lee bajo la tabla.
pub fn texto_estado(cantidad: usize, ruta: &str, aviso: &str) -> String {
    if cantidad == 0 { format!("La carpeta está vacía.{}", avisos(aviso)) } else { texto_listado(cantidad, ruta, aviso) }
}

/// El rótulo de la tabla. Un «&» de la ruta no es una tecla de acceso.
pub fn rotulo_tabla(ruta: &str) -> String {
    format!("Cont&enido de {}:", ruta.replace('&', "&&"))
}

/// Qué filas quedan elegidas después de listar; la primera lleva el foco.
/// `filas` son los nombres de las filas nuevas; `antes`, los que estaban
/// elegidos (vacío si se cambió de carpeta); `preferida`, la carpeta de
/// la que se viene al subir un nivel; `foco_previo`, la fila que tenía el
/// foco.
pub fn seleccion_tras_listar(filas: &[&str], antes: &[String], preferida: Option<&str>, foco_previo: usize) -> Vec<usize> {
    if filas.is_empty() {
        return Vec::new();
    }
    if let Some(fila) = preferida.and_then(|nombre| filas.iter().position(|fila| *fila == nombre)) {
        return vec![fila];
    }
    if antes.is_empty() {
        return vec![0];
    }
    let siguen: Vec<usize> =
        filas.iter().enumerate().filter(|(_, fila)| antes.iter().any(|a| a == *fila)).map(|(i, _)| i).collect();
    if siguen.is_empty() { vec![foco_previo.min(filas.len() - 1)] } else { siguen }
}

/// Los botones de la sección.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boton {
    SubirNivel,
    Actualizar,
    SubirArchivos,
    SubirCarpeta,
    Descargar,
    Copiar,
    Cortar,
    Pegar,
    Renombrar,
    Eliminar,
    Permisos,
    Propietario,
    Comprimir,
    Descomprimir,
}

/// Las rutas de lo elegido en `carpeta` para comprimir o descomprimir, o
/// por qué no se puede.
pub fn pedido_compresion(elegidas: &[Entrada], carpeta: &str, comprimiendo: bool) -> Result<Vec<String>, &'static str> {
    if elegidas.is_empty() {
        return Err(SIN_SELECCION);
    }
    let es_carpeta = |e: &Entrada| e.tipo == "d" || (e.tipo == "l" && e.destino == "d");
    if !comprimiendo && (elegidas.len() != 1 || es_carpeta(&elegidas[0])) {
        return Err(UN_ARCHIVO);
    }
    Ok(elegidas.iter().map(|e| rutas::unir(carpeta, &e.nombre)).collect())
}

/// Por qué lo elegido no puede pasar a llamarse `nuevo`, si no puede.
/// `nombres` son los de la carpeta.
pub fn problema_nombre(nuevo: &str, nombres: &[&str]) -> Option<String> {
    match validar_nombre(nuevo) {
        Err(problema) => Some(problema),
        Ok(()) => nombres.contains(&nuevo).then(|| texto_ocupado(nuevo)),
    }
}

/// Lo que decide qué se puede hacer. La selección no cuenta: si falta, se
/// dice al pedir la acción.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Situacion {
    /// Hay conexión y no se cayó.
    pub activa: bool,
    /// Ya se listó alguna carpeta.
    pub listada: bool,
    pub en_raiz: bool,
    pub hay_portapapeles: bool,
    /// Hay una operación corta en curso.
    pub ocupado: bool,
    /// Hay una subida o una descarga en curso.
    pub transfiriendo: bool,
}

/// Por qué no se puede usar el botón; vacío si se puede.
pub fn motivo(boton: Boton, situacion: Situacion) -> &'static str {
    if !situacion.activa {
        return "No hay conexión con el servidor.";
    }
    if boton == Boton::Actualizar {
        return "";
    }
    if situacion.ocupado {
        return OCUPADO;
    }
    if !situacion.listada {
        return "Todavía no se abrió ninguna carpeta.";
    }
    match boton {
        Boton::SubirNivel if situacion.en_raiz => "Ya está en la carpeta raíz.",
        Boton::Pegar if !situacion.hay_portapapeles => "No hay nada copiado ni cortado.",
        Boton::SubirArchivos | Boton::SubirCarpeta | Boton::Descargar if situacion.transfiriendo => {
            "Hay una transferencia en curso."
        }
        _ => "",
    }
}

/// Si el botón se puede usar.
pub fn habilitado(boton: Boton, situacion: Situacion) -> bool {
    motivo(boton, situacion).is_empty()
}

/// Lo que se dice al copiar o cortar.
pub fn texto_recordado(cantidad: usize, cortar: bool) -> String {
    format!("{}. Abra la carpeta de destino y elija Pegar.", elementos(cantidad, if cortar { "cortado" } else { "copiado" }))
}

/// Las acciones de la tabla, en el orden del menú «Acciones» (sin un archivo
/// abierto en el editor) y del menú contextual: rótulo, atajo de la ventana, tecla de la tabla y botón.
pub const ACCIONES: [(&str, Option<&str>, Option<&str>, Boton); 14] = [
    ("Subir nivel", None, Some("Retroceso"), Boton::SubirNivel),
    ("Actualizar", Some("F5"), None, Boton::Actualizar),
    ("Subir archivos…", Some("Ctrl+U"), None, Boton::SubirArchivos),
    ("Subir carpeta…", Some("Ctrl+Shift+U"), None, Boton::SubirCarpeta),
    ("Descargar…", Some("Ctrl+D"), None, Boton::Descargar),
    ("Copiar", None, Some("Ctrl+C"), Boton::Copiar),
    ("Cortar", None, Some("Ctrl+X"), Boton::Cortar),
    ("Pegar", None, Some("Ctrl+V"), Boton::Pegar),
    ("Renombrar…", None, Some("F2"), Boton::Renombrar),
    ("Eliminar", None, Some("Supr"), Boton::Eliminar),
    ("Permisos…", None, None, Boton::Permisos),
    ("Propietario…", None, None, Boton::Propietario),
    ("Comprimir…", None, None, Boton::Comprimir),
    ("Descomprimir…", None, None, Boton::Descomprimir),
];

/// Las acciones que empiezan un grupo en los dos menús: transferir, el
/// portapapeles, cambiar lo elegido, sus permisos y comprimir.
const INICIAN_GRUPO: [Boton; 5] =
    [Boton::SubirArchivos, Boton::Copiar, Boton::Renombrar, Boton::Permisos, Boton::Comprimir];

/// Los rótulos del menú contextual de la tabla: los del menú «Acciones»,
/// con la tecla de cada acción a la vista.
pub fn rotulos_contextual() -> Vec<String> {
    ACCIONES.iter().map(|(etiqueta, atajo, tecla, _)| crate::ventana::rotulo(etiqueta, *atajo, *tecla)).collect()
}

/// La acción del elemento `id` del menú contextual.
pub fn boton_de_contextual(id: Id) -> Option<Boton> {
    usize::try_from(id - ID_CONTEXTUAL).ok().and_then(|i| ACCIONES.get(i)).map(|(_, _, _, boton)| *boton)
}

/// Las teclas que la tabla atiende por su cuenta. En el cuadro de la
/// ruta esas mismas teclas editan texto.
pub fn boton_de_tecla(codigo: i32, control: bool, alt: bool) -> Option<Boton> {
    match (codigo, control, alt) {
        (WXK_BACK, false, false) => Some(Boton::SubirNivel),
        (WXK_F2, false, false) => Some(Boton::Renombrar),
        (WXK_DELETE, false, false) => Some(Boton::Eliminar),
        (67, true, false) => Some(Boton::Copiar),
        (88, true, false) => Some(Boton::Cortar),
        (86, true, false) => Some(Boton::Pegar),
        _ => None,
    }
}

// --- Transferencias --------------------------------------------------------------

/// El avance de una transferencia. Al bajar no se conoce el total: se
/// dice cuánto va.
pub fn progreso_de(hechos: u64, total: u64, actual: &str) -> Progreso {
    if total == 0 {
        return Progreso { porcentaje: None, detalle: format!("{actual} — {}", tamano_bytes(hechos)) };
    }
    let porcentaje = (hechos.min(total) as f64 * 100.0 / total as f64).floor();
    Progreso { porcentaje: Some(porcentaje), detalle: actual.to_owned() }
}

/// Si la carpeta elegida para subir no tiene nada: ni archivos ni
/// subcarpetas.
pub fn carpeta_vacia(plan: &PlanSubida) -> bool {
    plan.archivos.is_empty() && plan.carpetas.len() <= 1 && plan.omitidos.is_empty()
}

/// Los nombres de lo que se va a bajar que ya existen en la carpeta
/// elegida. Un nombre que este equipo no admite no se busca: la descarga
/// lo va a omitir.
pub fn existentes(carpeta: &Path, rutas: &[String]) -> Vec<String> {
    rutas
        .iter()
        .map(|ruta| rutas::nombre(ruta))
        .filter(|nombre| transferencia::nombre_seguro(nombre, cfg!(windows)).is_ok())
        .filter(|nombre| carpeta.join(nombre).symlink_metadata().is_ok())
        .map(str::to_owned)
        .collect()
}

pub fn pregunta_reemplazo(existentes: &[String], carpeta: &Path) -> String {
    match existentes {
        [unico] => format!("Ya existe '{unico}' en {}. ¿Desea reemplazarlo?", carpeta.display()),
        varios => format!(
            "Ya existen {} elementos en {}:\n\n{}\n\n¿Desea reemplazarlos?",
            varios.len(),
            carpeta.display(),
            varios.join("\n")
        ),
    }
}

/// Lo que se anuncia cuando la transferencia terminó.
pub fn anuncio_final(exito: &str, omitidos: usize) -> String {
    if omitidos == 0 { exito.to_owned() } else { format!("{exito}. Se omitió {omitidos} archivo{}.", plural(omitidos)) }
}

/// Lo que se dice de una transferencia que no terminó.
pub fn texto_interrumpida(estado: Estado, error: Option<&str>) -> String {
    match (estado, error) {
        (Estado::Cancelada, _) => format!("Transferencia cancelada. {A_MEDIAS}"),
        (_, Some(error)) => format!("{error}\n\n{A_MEDIAS}"),
        (_, None) => format!("La transferencia falló.\n\n{A_MEDIAS}"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clase {
    Subida,
    Descarga,
}

impl Clase {
    /// Por el título de la tarea, que es lo que queda de ella.
    pub fn de_titulo(titulo: &str) -> Clase {
        if titulo.starts_with("Subir") { Clase::Subida } else { Clase::Descarga }
    }

    pub fn titulo(self) -> &'static str {
        match self {
            Clase::Subida => TITULO_SUBIR,
            Clase::Descarga => TITULO_DESCARGAR,
        }
    }

    pub fn incompleta(self) -> &'static str {
        match self {
            Clase::Subida => "La subida quedó incompleta.",
            Clase::Descarga => "La descarga quedó incompleta.",
        }
    }

    pub fn encabezado_omitidos(self) -> &'static str {
        match self {
            Clase::Subida => "Estos archivos no se subieron:",
            Clase::Descarga => "Se omitieron estos elementos:",
        }
    }
}

// --- La sección ------------------------------------------------------------------

/// Lo que muestra la tabla. Lo comparte con el control, que pide el texto
/// de cada celda a medida que la dibuja.
#[derive(Default)]
struct Datos {
    ruta: String,
    listada: bool,
    /// La carpeta se listó como root: releerla y medirla van igual.
    como_root: bool,
    entradas: Vec<Entrada>,
    aviso: String,
    /// Lo que ocupa cada carpeta ya medida, por nombre.
    tamanos: HashMap<String, String>,
    /// Las carpetas que faltan medir.
    pendientes: VecDeque<String>,
    midiendo: usize,
}

impl Datos {
    /// Cuántas filas hay antes de las entradas: la de «..», salvo en la raíz.
    fn desfase(&self) -> usize {
        usize::from(self.listada && self.ruta != "/")
    }

    fn filas(&self) -> usize {
        if self.listada { self.entradas.len() + self.desfase() } else { 0 }
    }

    fn entrada(&self, fila: usize) -> Option<&Entrada> {
        self.entradas.get(fila.checked_sub(self.desfase())?)
    }

    fn celdas(&self, fila: usize) -> Option<[String; 7]> {
        if fila < self.desfase() {
            return Some(fila_padre());
        }
        let entrada = self.entrada(fila)?;
        Some(fila_de(entrada, self.tamanos.get(&entrada.nombre).map(String::as_str)))
    }

    fn nombres_de_filas(&self) -> Vec<&str> {
        let padre = (self.desfase() == 1).then_some("..");
        padre.into_iter().chain(self.entradas.iter().map(|e| e.nombre.as_str())).collect()
    }

    fn fila_de_nombre(&self, nombre: &str) -> Option<usize> {
        self.entradas.iter().position(|e| e.nombre == nombre).map(|i| i + self.desfase())
    }
}

struct Portapapeles {
    rutas: Vec<String>,
    cortar: bool,
}

/// Lo que se elige para subir.
enum Origen {
    Archivos(Vec<PathBuf>),
    Carpeta(PathBuf),
}

struct Archivos {
    contexto: Contexto,
    /// Contiene las dos vistas: la lista y el editor.
    exterior: Panel,
    /// La vista de la lista.
    panel: Panel,
    editor: Rc<Editor>,
    campo_ruta: TextCtrl,
    ir: Button,
    rotulo_tabla: StaticText,
    lista: ListCtrl,
    estado: StaticText,
    botones: Vec<(Boton, Button)>,
    panel_tarea: PanelTarea,
    datos: Rc<RefCell<Datos>>,
    /// Solo vale la respuesta del último pedido de listado.
    vigencia: Vigencia,
    /// Cambia con cada listado: las mediciones del anterior se descartan.
    generacion: Cell<u64>,
    portapapeles: RefCell<Option<Portapapeles>>,
    /// Cuántas operaciones cortas hay en curso.
    ocupacion: Cell<u32>,
    /// La subida, la descarga o la compresión que se está siguiendo.
    siguiendo: RefCell<Option<Arc<Tarea>>>,
    /// La compresión en curso, si la tarea que se sigue es una.
    compresion: RefCell<Option<EnCurso>>,
    /// El contenedor (o ninguno) del que se pidió lo que se muestra.
    pedido_en: RefCell<Option<String>>,
    /// Lo que pidió la última descarga, por si hay que repetirla como root.
    descarga: RefCell<Option<(Vec<String>, PathBuf)>>,
}

impl Archivos {
    fn anunciar(&self, texto: &str) {
        self.contexto.anunciador.anunciar(texto);
    }

    fn situacion(&self) -> Situacion {
        let datos = self.datos.borrow();
        Situacion {
            activa: self.contexto.sesion.resumen().activa,
            listada: datos.listada,
            en_raiz: datos.ruta == "/",
            hay_portapapeles: self.portapapeles.borrow().is_some(),
            ocupado: self.ocupacion.get() > 0,
            transfiriendo: self.siguiendo.borrow().is_some(),
        }
    }

    /// Abre el menú contextual de la tabla. Desde el teclado no hay
    /// posición: se abre en la esquina de la tabla.
    fn menu_contextual(&self, posicion: Option<Point>) {
        let mut menu = Menu::builder().build();
        for (i, rotulo) in rotulos_contextual().iter().enumerate() {
            if INICIAN_GRUPO.contains(&ACCIONES[i].3) {
                menu.append_separator();
            }
            menu.append(ID_CONTEXTUAL + i as Id, rotulo, "", ItemKind::Normal);
        }
        let posicion = posicion.unwrap_or_else(|| self.lista.client_to_screen(Point { x: 0, y: 0 }));
        self.lista.popup_menu(&mut menu, Some(posicion));
    }

    fn actualizar_disponibilidad(&self) {
        let situacion = self.situacion();
        for (boton, control) in &self.botones {
            let si = habilitado(*boton, situacion);
            // Un botón deshabilitado no puede quedarse con el foco.
            if !si && control.has_focus() {
                self.lista.set_focus();
            }
            control.enable(si);
        }
    }

    fn ocupar(&self, si: bool) {
        let cuenta = self.ocupacion.get();
        self.ocupacion.set(if si { cuenta + 1 } else { cuenta.saturating_sub(1) });
        self.actualizar_disponibilidad();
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

    /// Las entradas elegidas. La fila de «..» no es una entrada.
    fn elegidas(&self) -> Vec<Entrada> {
        let datos = self.datos.borrow();
        self.filas_elegidas().into_iter().filter_map(|fila| datos.entrada(fila).cloned()).collect()
    }

    /// Las entradas elegidas, o un aviso si no hay ninguna.
    fn exigir_seleccion(&self, accion: &str) -> Option<Vec<Entrada>> {
        let elegidas = self.elegidas();
        if elegidas.is_empty() {
            dialogos::mensaje(&self.contexto.marco, accion, SIN_SELECCION);
            self.lista.set_focus();
            return None;
        }
        Some(elegidas)
    }

    fn rutas_de(&self, entradas: &[Entrada]) -> Vec<String> {
        let datos = self.datos.borrow();
        entradas.iter().map(|e| rutas::unir(&datos.ruta, &e.nombre)).collect()
    }

    fn fila_con_foco(&self) -> usize {
        self.lista.get_next_item(-1, ListNextItemFlag::All, ListItemState::Focused).max(0) as usize
    }

    /// El foco está en la ruta o en un botón de la sección.
    fn foco_fuera_de_la_tabla(&self) -> bool {
        self.campo_ruta.has_focus() || self.ir.has_focus() || self.botones.iter().any(|(_, control)| control.has_focus())
    }

    // --- Listado ---------------------------------------------------------

    /// Lee una carpeta y la muestra. `preferida` es la fila que conviene
    /// dejar elegida; `decir` se anuncia antes que la cantidad.
    fn cargar(self: &Rc<Self>, ruta: String, preferida: Option<String>, decir: Option<String>) {
        let ficha = self.vigencia.renovar();
        self.pedido_en.replace(self.contexto.sesion.resumen().contenedor);
        let como_root = {
            let datos = self.datos.borrow();
            datos.listada && datos.como_root && datos.ruta == ruta
        };
        let yo = self.clone();
        self.contexto.sesion.con_permiso(
            move |conexion, root| operaciones::listar(conexion, &ruta, root || como_root),
            move |resultado| {
                if !ficha.vigente() {
                    return;
                }
                match resultado {
                    Some(Ok(listado)) => yo.mostrar(listado, preferida.as_deref(), decir.as_deref()),
                    otro => {
                        // No se abrió: la ruta escrita vuelve a ser la que se ve.
                        let actual = yo.datos.borrow().ruta.clone();
                        yo.campo_ruta.set_value(&actual);
                        if let Some(decir) = decir {
                            yo.anunciar(&decir);
                        }
                        if let Some(Err(error)) = otro {
                            yo.contexto.sesion.mostrar_fallo(TITULO_LISTA, &error);
                        }
                    }
                }
            },
        );
    }

    /// Vuelve a leer la carpeta que se ve, sin mover el foco.
    fn recargar(self: &Rc<Self>, decir: Option<String>) {
        let ruta = self.datos.borrow().ruta.clone();
        self.cargar(ruta, None, decir);
    }

    fn mostrar(self: &Rc<Self>, listado: Listado, preferida: Option<&str>, decir: Option<&str>) {
        let (cambio, antes) = {
            let datos = self.datos.borrow();
            let cambio = !datos.listada || datos.ruta != listado.ruta;
            let elegidos = || self.filas_elegidas().into_iter().filter_map(|fila| datos.entrada(fila));
            (cambio, if cambio { Vec::new() } else { elegidos().map(|e| e.nombre.clone()).collect() })
        };
        let foco_previo = self.fila_con_foco();
        // Se quita la selección antes de cambiar las filas: si no, las que
        // ocupen esos lugares quedarían elegidas.
        for fila in self.filas_elegidas() {
            self.lista.set_item_state(fila as i64, ListItemState::None, ListItemState::Selected);
        }
        self.generacion.set(self.generacion.get() + 1);
        let (total, seleccion) = {
            let mut datos = self.datos.borrow_mut();
            datos.pendientes = listado.entradas.iter().filter(|e| e.tipo == "d").map(|e| e.nombre.clone()).collect();
            datos.midiendo = 0;
            datos.tamanos.clear();
            datos.ruta = listado.ruta;
            datos.listada = true;
            datos.como_root = listado.como_root;
            datos.entradas = listado.entradas;
            datos.aviso = listado.aviso;
            (datos.filas(), seleccion_tras_listar(&datos.nombres_de_filas(), &antes, preferida, foco_previo))
        };
        self.lista.set_item_count(total as i64);
        if total > 0 {
            self.lista.refresh_items(0, total as i64 - 1);
        }
        for (i, fila) in seleccion.iter().enumerate() {
            let estado = if i == 0 { ListItemState::Selected | ListItemState::Focused } else { ListItemState::Selected };
            self.lista.set_item_state(*fila as i64, estado, estado);
        }
        if let Some(primera) = seleccion.first() {
            self.lista.ensure_visible(*primera as i64);
        }

        let (dicho, estado, ruta) = {
            let datos = self.datos.borrow();
            let cantidad = datos.entradas.len();
            (
                texto_listado(cantidad, &datos.ruta, &datos.aviso),
                texto_estado(cantidad, &datos.ruta, &datos.aviso),
                datos.ruta.clone(),
            )
        };
        self.campo_ruta.set_value(&ruta);
        self.rotulo_tabla.set_label(&rotulo_tabla(&ruta));
        self.estado.set_label(&estado);
        self.panel.layout();
        // Al entrar a otra carpeta desde la ruta o un botón, se sigue en la tabla.
        if cambio && self.foco_fuera_de_la_tabla() {
            self.lista.set_focus();
        }
        self.actualizar_disponibilidad();
        self.medir_siguientes();
        // Tras una operación, en la barra queda cómo salió: la cantidad ya
        // se ve bajo la tabla y solo la dice el lector.
        match decir {
            Some(decir) => {
                self.anunciar(decir);
                self.contexto.anunciador.agregar(&dicho);
            }
            None => self.anunciar(&dicho),
        }
    }

    /// Medir una carpeta es recorrerla entera, así que no va en el listado:
    /// se pide después, de a pocas, y cada celda se completa al llegar su
    /// valor. Un listado nuevo abandona lo pendiente.
    fn medir_siguientes(self: &Rc<Self>) {
        loop {
            let (nombre, ruta, como_root) = {
                let mut datos = self.datos.borrow_mut();
                if datos.midiendo >= MEDICIONES_A_LA_VEZ {
                    return;
                }
                let Some(nombre) = datos.pendientes.pop_front() else {
                    return;
                };
                datos.midiendo += 1;
                let ruta = rutas::unir(&datos.ruta, &nombre);
                (nombre, ruta, datos.como_root)
            };
            let generacion = self.generacion.get();
            let yo = self.clone();
            self.contexto.sesion.operar(
                move |conexion| operaciones::tamano(conexion, &ruta, como_root),
                move |resultado| {
                    if yo.generacion.get() != generacion {
                        return;
                    }
                    let cambiadas: Vec<usize> = {
                        let mut datos = yo.datos.borrow_mut();
                        datos.midiendo = datos.midiendo.saturating_sub(1);
                        let mut medidas = vec![nombre];
                        let texto = match &resultado {
                            Ok(tamano) => texto_tamano(tamano),
                            // Sin conexión no tiene sentido insistir con las demás.
                            Err(ErrorOperacion::Remoto(_)) => {
                                medidas.extend(datos.pendientes.drain(..));
                                "—".to_owned()
                            }
                            Err(error) => format!("— ({error})"),
                        };
                        for nombre in &medidas {
                            datos.tamanos.insert(nombre.clone(), texto.clone());
                        }
                        medidas.iter().filter_map(|nombre| datos.fila_de_nombre(nombre)).collect()
                    };
                    for fila in cambiadas {
                        yo.lista.refresh_item(fila as i64);
                    }
                    yo.medir_siguientes();
                },
            );
        }
    }

    fn ir(self: &Rc<Self>) {
        self.cargar(self.campo_ruta.get_value().trim().to_owned(), None, None);
    }

    fn subir_nivel(self: &Rc<Self>) {
        let ruta = self.datos.borrow().ruta.clone();
        self.cargar(rutas::padre(&ruta), Some(rutas::nombre(&ruta).to_owned()), None);
    }

    /// Intro o doble clic en una fila.
    fn abrir(self: &Rc<Self>, fila: usize) {
        let (padre, entrada, ruta) = {
            let datos = self.datos.borrow();
            (fila < datos.desfase(), datos.entrada(fila).cloned(), datos.ruta.clone())
        };
        if padre {
            return self.pedir(Boton::SubirNivel);
        }
        let Some(entrada) = entrada else {
            return;
        };
        let destino = rutas::unir(&ruta, &entrada.nombre);
        if es_navegable(&entrada) {
            self.cargar(destino, None, None);
        } else {
            self.abrir_archivo(&destino);
        }
    }

    /// Lee el archivo y pasa al editor. Si no es texto editable, se dice
    /// por qué y se sigue en la lista.
    fn abrir_archivo(self: &Rc<Self>, ruta: &str) {
        const TITULO: &str = "Abrir archivo";
        if self.ocupacion.get() > 0 {
            return self.anunciar(OCUPADO);
        }
        self.ocupar(true);
        self.anunciar("Abriendo el archivo…");
        let (yo, ruta) = (self.clone(), ruta.to_owned());
        self.contexto.sesion.operar(
            move |conexion| {
                let sftp = operaciones::abrir_sftp(conexion, TITULO)?;
                operaciones_editor::abrir(conexion, &*sftp, &ruta)
            },
            move |resultado| {
                yo.ocupar(false);
                match resultado {
                    Ok(abierto) => yo.mostrar_editor(abierto),
                    Err(error) => {
                        yo.anunciar("No se abrió el archivo.");
                        yo.contexto.sesion.mostrar_fallo(TITULO, &error);
                    }
                }
            },
        );
    }

    /// Las acciones del menú: las del editor con un archivo abierto, y si
    /// no las de la lista.
    fn acciones(self: &Rc<Self>) -> Vec<Accion> {
        if self.editor.abierto() {
            return self.editor.acciones();
        }
        ACCIONES
            .iter()
            .map(|(etiqueta, atajo, tecla_local, boton)| {
                let (yo, boton) = (self.clone(), *boton);
                Accion { etiqueta, atajo: *atajo, tecla_local: *tecla_local, inicia_grupo: INICIAN_GRUPO.contains(&boton), ejecutar: Rc::new(move || yo.pedir(boton)) }
            })
            .collect()
    }

    /// Para la autoprueba: lo que dice el menú «Acciones» de la ventana, sin
    /// los atajos ni los separadores.
    fn acciones_del_menu(&self) -> Vec<String> {
        let Some(barra) = self.contexto.marco.get_menu_bar() else {
            return Vec::new();
        };
        let menu = usize::try_from(barra.find_menu("Acciones")).ok().and_then(|i| barra.get_menu(i));
        let rotulos = menu.map(|menu| menu.get_menu_items().iter().map(MenuItem::get_label).filter(|r| !r.is_empty()).collect::<Vec<_>>());
        rotulos.unwrap_or_default().iter().map(|r| r.split('\t').next().unwrap_or_default().to_owned()).collect()
    }

    fn mostrar_editor(self: &Rc<Self>, abierto: Abierto) {
        self.panel.show(false);
        self.editor.panel().show(true);
        self.exterior.layout();
        // Si mientras se leía se pasó a otra sección, el foco no se mueve:
        // iría a un control que no se ve.
        self.editor.poner(abierto, self.exterior.is_shown());
        self.contexto.poner_acciones(NOMBRE, self.acciones(), editor::ROTULOS.to_vec(), &[]);
    }

    /// Vuelve del editor a la lista. `enfocar` es falso cuando se está
    /// saliendo de la sección: el foco va a otra parte. `decir` se anuncia
    /// al terminar de leer la carpeta.
    fn mostrar_lista(self: &Rc<Self>, enfocar: bool, decir: Option<String>) {
        self.editor.panel().show(false);
        self.panel.show(true);
        self.exterior.layout();
        self.contexto.poner_acciones(NOMBRE, self.acciones(), ROTULOS.to_vec(), OTRAS_TECLAS);
        if enfocar {
            self.lista.set_focus();
            // El archivo pudo cambiar de tamaño y de fecha.
            self.recargar(decir);
        }
    }

    /// Antes de dejar la sección, desconectar o cerrar: con cambios sin
    /// guardar se pregunta, y si se sale igual se descartan.
    fn puede_salir(self: &Rc<Self>) -> bool {
        if !self.editor.hay_cambios() {
            return true;
        }
        if !self.editor.puede_salir() {
            return false;
        }
        self.editor.olvidar();
        self.mostrar_lista(false, None);
        true
    }

    // --- Operaciones cortas ----------------------------------------------

    /// Lo que sigue a una operación: bien o mal, se vuelve a leer la
    /// carpeta sin mover el foco y se dice cómo salió. `despues` corre si
    /// salió bien, y da la fila que conviene dejar elegida.
    fn terminar(
        self: &Rc<Self>,
        titulo_error: &str,
        resultado: Option<Result<String, ErrorOperacion>>,
        despues: impl FnOnce() -> Option<String>,
    ) {
        self.ocupar(false);
        match resultado {
            // No se quiso o no se pudo usar root.
            None => self.anunciar(SIN_CAMBIOS),
            Some(Ok(mensaje)) => {
                let preferida = despues();
                self.actualizar_disponibilidad();
                let ruta = self.datos.borrow().ruta.clone();
                self.cargar(ruta, preferida, Some(mensaje));
            }
            Some(Err(error)) => {
                self.recargar(None);
                self.contexto.sesion.mostrar_fallo(titulo_error, &error);
            }
        }
    }

    /// Una operación que va con el usuario conectado y, si falta permiso,
    /// ofrece repetirse como root.
    fn aplicar(
        self: &Rc<Self>,
        en_curso: &str,
        titulo_error: &'static str,
        trabajo: impl Fn(&Conexion, bool) -> Result<String, ErrorOperacion> + Send + Sync + 'static,
        despues: impl FnOnce() -> Option<String> + 'static,
    ) {
        self.ocupar(true);
        self.anunciar(en_curso);
        let yo = self.clone();
        self.contexto.sesion.con_permiso(trabajo, move |resultado| yo.terminar(titulo_error, resultado, despues));
    }

    fn recordar(&self, cortar: bool) {
        let Some(elegidas) = self.exigir_seleccion(if cortar { "Cortar" } else { "Copiar" }) else {
            return;
        };
        self.portapapeles.replace(Some(Portapapeles { rutas: self.rutas_de(&elegidas), cortar }));
        self.actualizar_disponibilidad();
        self.anunciar(&texto_recordado(elegidas.len(), cortar));
    }

    fn pegar(self: &Rc<Self>) {
        let Some((origenes, cortar)) = self.portapapeles.borrow().as_ref().map(|p| (p.rutas.clone(), p.cortar)) else {
            return;
        };
        let destino = self.datos.borrow().ruta.clone();
        let yo = self.clone();
        self.aplicar(
            if cortar { "Moviendo…" } else { "Copiando…" },
            error_pegar(cortar),
            move |conexion, root| operaciones::pegar(conexion, &origenes, &destino, cortar, root),
            move || {
                // Lo cortado ya no está en su lugar: pegarlo otra vez fallaría.
                if cortar {
                    yo.portapapeles.replace(None);
                }
                None
            },
        );
    }

    fn renombrar(self: &Rc<Self>) {
        let Some(elegidas) = self.exigir_seleccion(TITULO_RENOMBRAR) else {
            return;
        };
        let marco = &self.contexto.marco;
        let [elegida] = elegidas.as_slice() else {
            return dialogos::mensaje(marco, TITULO_RENOMBRAR, UN_ELEMENTO);
        };
        let mut escrito = elegida.nombre.clone();
        // Se vuelve a preguntar, con lo escrito, hasta que el nombre sirva.
        let nuevo = loop {
            let Some(nuevo) = dialogos::pedir_texto(marco, TITULO_RENOMBRAR, "Nuevo nombre:", &escrito) else {
                return;
            };
            if nuevo == elegida.nombre {
                return self.anunciar(SIN_CAMBIOS);
            }
            let problema = {
                let datos = self.datos.borrow();
                problema_nombre(&nuevo, &datos.entradas.iter().map(|e| e.nombre.as_str()).collect::<Vec<_>>())
            };
            let Some(problema) = problema else {
                break nuevo;
            };
            dialogos::mensaje(marco, TITULO_RENOMBRAR, &problema);
            escrito = nuevo;
        };
        let origen = rutas::unir(&self.datos.borrow().ruta, &elegida.nombre);
        let (yo, vieja, preferida) = (self.clone(), origen.clone(), nuevo.clone());
        self.aplicar(
            "Renombrando…",
            "No se pudo renombrar",
            move |conexion, root| operaciones::renombrar(conexion, &origen, &nuevo, root),
            move || {
                yo.olvidar_copiado(&vieja);
                Some(preferida)
            },
        );
    }

    /// Olvida lo copiado o cortado si estaba en `vieja`, una ruta que ya no
    /// existe: pegarlo fallaría.
    fn olvidar_copiado(&self, vieja: &str) {
        let estaba = self.portapapeles.borrow().as_ref().is_some_and(|p| p.rutas.iter().any(|r| alcanza(vieja, r)));
        if estaba {
            self.portapapeles.replace(None);
        }
    }

    fn eliminar(self: &Rc<Self>) {
        let Some(elegidas) = self.exigir_seleccion("Eliminar") else {
            return;
        };
        let pregunta = mensaje_supresion(&elegidas.iter().collect::<Vec<_>>());
        if !dialogos::confirmar(&self.contexto.marco, "Eliminar", &pregunta, "Eliminar") {
            return;
        }
        let rutas = self.rutas_de(&elegidas);
        self.aplicar(
            "Eliminando…",
            "No se pudieron eliminar los elementos",
            move |conexion, root| operaciones::eliminar(conexion, &rutas, root),
            || None,
        );
    }

    fn permisos(self: &Rc<Self>) {
        let Some(elegidas) = self.exigir_seleccion(dialogos_archivos::TITULO_PERMISOS) else {
            return;
        };
        let sobre = descripcion(&elegidas.iter().collect::<Vec<_>>());
        let hay_carpetas = elegidas.iter().any(|e| e.tipo == "d");
        let pedido = dialogos_archivos::pedir_permisos(&self.contexto.marco, &sobre, elegidas[0].modo, hay_carpetas);
        let Some(datos) = pedido else {
            return;
        };
        let rutas = self.rutas_de(&elegidas);
        self.aplicar(
            "Cambiando los permisos…",
            "No se pudieron cambiar los permisos",
            move |conexion, root| operaciones::cambiar_permisos(conexion, &rutas, &datos.modo, datos.recursivo, root),
            || None,
        );
    }

    fn propietario(self: &Rc<Self>) {
        const ERROR: &str = "No se pudo cambiar el propietario";
        let Some(elegidas) = self.exigir_seleccion(dialogos_archivos::TITULO_PROPIETARIO) else {
            return;
        };
        let rutas = self.rutas_de(&elegidas);
        // Las cuentas y los grupos del servidor, para elegir de la lista.
        // Si no se pueden leer, igual se puede escribir el nombre.
        self.ocupar(true);
        let yo = self.clone();
        self.contexto.sesion.operar(
            |conexion| Ok(operaciones::nombres(conexion)),
            move |nombres| {
                let (usuarios, grupos) = nombres.unwrap_or_default();
                let sobre = descripcion(&elegidas.iter().collect::<Vec<_>>());
                let pedido = dialogos_archivos::pedir_propietario(
                    &yo.contexto.marco,
                    &sobre,
                    (&elegidas[0].usuario, &elegidas[0].grupo),
                    &usuarios,
                    &grupos,
                    elegidas.iter().any(|e| e.tipo == "d"),
                );
                let Some(datos) = pedido else {
                    return yo.ocupar(false);
                };
                yo.anunciar("Cambiando el propietario…");
                let otra = yo.clone();
                // chown siempre necesita root: se va directo a elevar.
                yo.contexto.sesion.operar_como_root(
                    move |conexion| {
                        operaciones::cambiar_propietario(conexion, &rutas, &datos.usuario, &datos.grupo, datos.recursivo)
                    },
                    move |resultado| otra.terminar(ERROR, resultado, || None),
                );
            },
        );
    }

    // --- Subir y descargar -----------------------------------------------

    /// Si no hay otra transferencia en curso. Si la hay, lo dice.
    fn libre(&self, titulo: &str) -> bool {
        match self.contexto.tareas.exigir_libre(GRUPO) {
            Ok(()) => true,
            Err(ocupada) => {
                dialogos::error(&self.contexto.marco, titulo, &ocupada.to_string());
                false
            }
        }
    }

    /// Lanza la transferencia como tarea y pasa a seguirla.
    fn lanzar(
        self: &Rc<Self>,
        titulo: &str,
        inicio: &str,
        trabajo: impl FnOnce(&Conexion, &Tarea) -> Result<Value, ErrorTarea> + Send + 'static,
    ) -> bool {
        let Some(conexion) = self.contexto.sesion.conexion() else {
            return false;
        };
        match self.contexto.tareas.lanzar(GRUPO, titulo, true, move |tarea| trabajo(&conexion, tarea)) {
            Ok(tarea) => {
                self.seguir(tarea);
                self.anunciar(inicio);
                // Cancelar queda a una tecla.
                if self.panel.is_shown() {
                    self.panel_tarea.enfocar_cancelar();
                }
                true
            }
            Err(ocupada) => {
                dialogos::error(&self.contexto.marco, titulo, &ocupada.to_string());
                false
            }
        }
    }

    fn seguir(&self, tarea: Arc<Tarea>) {
        self.panel_tarea.seguir(tarea.clone(), false);
        self.siguiendo.replace(Some(tarea));
        self.actualizar_disponibilidad();
    }

    fn subir(self: &Rc<Self>, carpeta: bool) {
        let marco = &self.contexto.marco;
        let origen = if carpeta {
            match dialogos::elegir_carpeta(marco, "Subir carpeta") {
                Some(carpeta) => Origen::Carpeta(carpeta),
                None => return,
            }
        } else {
            match dialogos::elegir_archivos(marco, "Subir archivos") {
                archivos if archivos.is_empty() => return,
                archivos => Origen::Archivos(archivos),
            }
        };
        if !self.libre(TITULO_SUBIR) {
            return;
        }
        let destino = self.datos.borrow().ruta.clone();
        let nombre_carpeta = match &origen {
            Origen::Carpeta(carpeta) => Some(carpeta.file_name().unwrap_or_default().to_string_lossy().into_owned()),
            Origen::Archivos(_) => None,
        };
        self.ocupar(true);
        match &nombre_carpeta {
            Some(nombre) => self.anunciar(&format!("Leyendo la carpeta '{nombre}'…")),
            None => self.anunciar("Preparando la subida…"),
        }
        let para_comprobar = destino.clone();
        let yo = self.clone();
        self.contexto.sesion.operar(
            move |conexion| {
                // Recorrer la carpeta de este equipo puede tardar: va en fondo.
                let (plan, es_carpeta) = match &origen {
                    Origen::Carpeta(carpeta) => (transferencia::plan_de_carpeta(carpeta), true),
                    Origen::Archivos(archivos) => (transferencia::plan_de_archivos(archivos), false),
                };
                // Antes de mandar nada: si no se puede escribir, subirlo sería en vano.
                if !plan.vacio() && !(es_carpeta && carpeta_vacia(&plan)) {
                    operaciones::comprobar_subida(conexion, &para_comprobar, &plan.primer_nivel())?;
                }
                Ok(plan)
            },
            move |resultado| {
                yo.ocupar(false);
                let marco = &yo.contexto.marco;
                let plan = match resultado {
                    Ok(plan) => plan,
                    Err(error) => return yo.contexto.sesion.mostrar_fallo(TITULO_SUBIR, &error),
                };
                if nombre_carpeta.is_some() && carpeta_vacia(&plan) {
                    yo.anunciar("No se subió nada.");
                    return dialogos::mensaje(marco, TITULO_SUBIR, "La carpeta elegida está vacía: no hay nada que subir.");
                }
                if plan.vacio() {
                    yo.anunciar("No se subió nada.");
                    let omitidos = plan.omitidos.join("\n");
                    return dialogos::texto_largo(marco, TITULO_SUBIR, Clase::Subida.encabezado_omitidos(), &omitidos);
                }
                let exito = match &nombre_carpeta {
                    Some(nombre) => operaciones::exito_carpeta(nombre, plan.archivos.len(), &destino),
                    None => operaciones::exito_archivos(plan.archivos.len(), &destino),
                };
                yo.lanzar(
                    &format!("Subir a {destino}"),
                    &format!("Subiendo a {destino}…"),
                    move |conexion, tarea| {
                        let sftp = operaciones::abrir_sftp(conexion, TITULO_SUBIR)?;
                        let mut informar =
                            |hechos: u64, total: u64, actual: &str| tarea.fijar_progreso(progreso_de(hechos, total, actual));
                        let cancelacion = tarea.cancelacion();
                        let mut omitidos = plan.omitidos.clone();
                        omitidos.extend(operaciones::subir(
                            conexion,
                            &*sftp,
                            &plan,
                            &destino,
                            cancelacion.as_ref(),
                            &mut informar,
                        )?);
                        Ok(json!({ "exito": exito, "omitidos": omitidos }))
                    },
                );
            },
        );
    }

    fn descargar(self: &Rc<Self>) {
        let Some(elegidas) = self.exigir_seleccion("Descargar") else {
            return;
        };
        let marco = &self.contexto.marco;
        let rutas = self.rutas_de(&elegidas);
        let Some(carpeta) = dialogos::elegir_carpeta(marco, "Descargar a esta carpeta") else {
            return;
        };
        let ya_estan = existentes(&carpeta, &rutas);
        if !ya_estan.is_empty()
            && !dialogos::confirmar(marco, TITULO_DESCARGAR, &pregunta_reemplazo(&ya_estan, &carpeta), "Reemplazar")
        {
            return;
        }
        if !self.libre(TITULO_DESCARGAR) {
            return;
        }
        self.ocupar(true);
        self.anunciar("Preparando la descarga…");
        let para_comprobar = rutas.clone();
        let yo = self.clone();
        // Va primero por SFTP, que es más rápido; como root solo si falta
        // permiso (con la sesión ya elevada, sin preguntar).
        self.contexto.sesion.con_permiso(
            move |conexion, root| {
                if root {
                    conexion.exigir_root()?;
                    return Ok(true);
                }
                operaciones::comprobar_descarga(conexion, &para_comprobar)
            },
            move |resultado| {
                yo.ocupar(false);
                match resultado {
                    None => yo.anunciar(NADA_DESCARGADO),
                    Some(Err(error)) => yo.contexto.sesion.mostrar_fallo(TITULO_DESCARGAR, &error),
                    Some(Ok(como_root)) => yo.lanzar_descarga(rutas, carpeta, como_root),
                }
            },
        );
    }

    fn lanzar_descarga(self: &Rc<Self>, rutas: Vec<String>, carpeta: PathBuf, como_root: bool) {
        let lugar = carpeta.display().to_string();
        let exito = operaciones::exito_descarga(rutas.len(), &lugar);
        // Por si falta permiso a mitad de camino y hay que repetirla.
        self.descarga.replace(Some((rutas.clone(), carpeta.clone())));
        self.lanzar(&format!("Descargar a {lugar}"), &format!("Descargando a {lugar}…"), move |conexion, tarea| {
            let sftp = operaciones::abrir_sftp(conexion, TITULO_DESCARGAR)?;
            let mut informar =
                |hechos: u64, total: u64, actual: &str| tarea.fijar_progreso(progreso_de(hechos, total, actual));
            let cancelacion = tarea.cancelacion();
            let bajado =
                operaciones::descargar(conexion, &*sftp, &rutas, &carpeta, como_root, cancelacion.as_ref(), &mut informar);
            resultado_descarga(bajado, &exito)
        });
    }

    /// A la descarga le faltó permiso a mitad de camino (la comprobación
    /// previa no sigue los enlaces): se ofrece repetirla como root.
    fn repetir_descarga_como_root(self: &Rc<Self>, pregunta: &str) {
        let Some((rutas, carpeta)) = self.descarga.take() else {
            return;
        };
        if !dialogos::confirmar(&self.contexto.marco, "Permiso denegado", pregunta, "Usar root") {
            return self.anunciar(Clase::Descarga.incompleta());
        }
        let yo = self.clone();
        self.contexto.sesion.operar_como_root(
            |conexion| Ok(conexion.exigir_root()?),
            move |resultado| match resultado {
                Some(Ok(())) if yo.libre(TITULO_DESCARGAR) => yo.lanzar_descarga(rutas, carpeta, true),
                Some(Ok(())) => {}
                Some(Err(error)) => yo.contexto.sesion.mostrar_fallo(TITULO_DESCARGAR, &error),
                None => yo.anunciar(Clase::Descarga.incompleta()),
            },
        );
    }

    /// Se llama con cada novedad de las tareas: nota el final de la
    /// transferencia que se sigue.
    fn revisar_tarea(self: &Rc<Self>) {
        let termino = self.siguiendo.borrow().as_ref().is_some_and(|tarea| tarea.estado() != Estado::Corriendo);
        if !termino {
            return;
        }
        let Some(tarea) = self.siguiendo.take() else {
            return;
        };
        // El final abre un diálogo: va fuera del reloj de las tareas, y solo
        // si para entonces no se desconectó.
        let yo = self.clone();
        self.contexto.sesion.en_fondo(|_| Ok(()), move |_| yo.al_terminar(&tarea));
    }

    fn al_terminar(self: &Rc<Self>, tarea: &Tarea) {
        let clase = Clase::de_titulo(tarea.titulo());
        let marco = &self.contexto.marco;
        self.panel_tarea.refrescar();
        self.actualizar_disponibilidad();
        // El resultado se cuenta enseguida: el panel ya no hace falta.
        if tarea.estado() == Estado::Terminada {
            self.panel_tarea.ocultar();
        }
        if self.panel_tarea.foco_en_salida() {
            self.lista.set_focus();
        }
        if let Some(en_curso) = self.compresion.take() {
            if let Some(otra_vez) = compresion::al_terminar(&self.contexto, tarea, en_curso) {
                return self.lanzar_compresion(otra_vez);
            }
            // Lo comprimido o lo extraído puede estar en esta carpeta.
            return self.recargar(None);
        }
        let estado = tarea.estado();
        if estado != Estado::Terminada {
            if tarea.conexion_perdida() {
                self.contexto.sesion.mostrar_error(clase.titulo(), &ErrorRemoto::ConexionPerdida);
            }
            let texto = texto_interrumpida(estado, tarea.error().as_deref());
            if estado == Estado::Cancelada {
                dialogos::mensaje(marco, clase.titulo(), &texto);
            } else {
                dialogos::error(marco, clase.titulo(), &texto);
            }
            // Una subida interrumpida deja contenido a medias que conviene ver.
            return match clase {
                Clase::Subida => self.recargar(Some(clase.incompleta().to_owned())),
                Clase::Descarga => self.anunciar(clase.incompleta()),
            };
        }
        let resultado = tarea.resultado().unwrap_or_default();
        if let Some(pregunta) = pide_root(&resultado) {
            return self.repetir_descarga_como_root(pregunta);
        }
        let omitidos: Vec<&str> =
            resultado["omitidos"].as_array().map(|lista| lista.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let dicho = anuncio_final(resultado["exito"].as_str().unwrap_or_default(), omitidos.len());
        match clase {
            Clase::Subida => self.recargar(Some(dicho)),
            Clase::Descarga => self.anunciar(&dicho),
        }
        if !omitidos.is_empty() {
            dialogos::texto_largo(marco, clase.titulo(), clase.encabezado_omitidos(), &omitidos.join("\n"));
        }
    }

    // --- Pedidos -----------------------------------------------------------

    /// Lo pedido con un botón, una tecla o desde el menú «Acciones». Si no
    /// corresponde, se dice por qué.
    fn pedir(self: &Rc<Self>, boton: Boton) {
        if self.editor.abierto() {
            return self.anunciar(EDITANDO);
        }
        let motivo = motivo(boton, self.situacion());
        if !motivo.is_empty() {
            return self.anunciar(motivo);
        }
        match boton {
            Boton::SubirNivel => self.subir_nivel(),
            Boton::Actualizar => self.recargar(None),
            Boton::SubirArchivos => self.subir(false),
            Boton::SubirCarpeta => self.subir(true),
            Boton::Descargar => self.descargar(),
            Boton::Copiar => self.recordar(false),
            Boton::Cortar => self.recordar(true),
            Boton::Pegar => self.pegar(),
            Boton::Renombrar => self.renombrar(),
            Boton::Eliminar => self.eliminar(),
            Boton::Permisos => self.permisos(),
            Boton::Propietario => self.propietario(),
            Boton::Comprimir => self.a_compresion(true),
            Boton::Descomprimir => self.a_compresion(false),
        }
    }

    // --- Comprimir y descomprimir ------------------------------------------

    /// Abre el diálogo con lo elegido, después de ver qué herramientas de
    /// compresión tiene el servidor.
    fn a_compresion(self: &Rc<Self>, comprimiendo: bool) {
        let titulo = compresion::titulo(comprimiendo);
        let carpeta = self.datos.borrow().ruta.clone();
        let elementos = match pedido_compresion(&self.elegidas(), &carpeta, comprimiendo) {
            Ok(elementos) => elementos,
            Err(motivo) => {
                dialogos::mensaje(&self.contexto.marco, titulo, motivo);
                self.lista.set_focus();
                return;
            }
        };
        if !self.libre(titulo) {
            return;
        }
        self.anunciar(compresion::BUSCANDO);
        let yo = self.clone();
        self.contexto.sesion.operar(
            |conexion| operaciones_compresion::detectar(conexion),
            move |resultado| {
                let entorno = match resultado {
                    Ok(entorno) => Arc::new(entorno),
                    Err(error) => return yo.contexto.sesion.mostrar_fallo(titulo, &error),
                };
                if !formatos::hay_motores(&entorno) {
                    return dialogos::mensaje(&yo.contexto.marco, titulo, compresion::SIN_MOTORES);
                }
                let pedido = compresion::pedir(&yo.contexto, entorno.clone(), comprimiendo, elementos);
                yo.lista.set_focus();
                if let Some(pedido) = pedido {
                    yo.preparar_compresion(EnCurso { entorno, datos: pedido.datos, clave: pedido.clave, root: false });
                }
            },
        );
    }

    /// Revisa permisos, memoria y destino, y pregunta lo que haga falta
    /// antes de empezar.
    fn preparar_compresion(self: &Rc<Self>, en_curso: EnCurso) {
        self.anunciar(compresion::COMPROBANDO);
        let yo = self.clone();
        let (entorno, datos) = (en_curso.entorno.clone(), en_curso.datos.clone());
        let titulo = compresion::titulo(datos.comprimiendo);
        self.contexto.sesion.operar(
            move |conexion| operaciones_compresion::preparar(conexion, &entorno, &datos, false),
            move |resultado| {
                let previa = match resultado {
                    Ok(previa) => previa,
                    Err(error) => return yo.contexto.sesion.mostrar_fallo(titulo, &error),
                };
                if previa.permiso_incompleto {
                    yo.anunciar(compresion::INCOMPLETO);
                }
                for (titulo, texto, acepta) in compresion::preguntas(&previa) {
                    if !dialogos::confirmar(&yo.contexto.marco, titulo, &texto, acepta) {
                        return yo.anunciar(compresion::CANCELADA);
                    }
                }
                yo.lanzar_compresion(EnCurso { root: previa.permiso.is_some(), ..en_curso });
            },
        );
    }

    /// Lanza la operación ya confirmada. Como root, antes eleva la sesión.
    fn lanzar_compresion(self: &Rc<Self>, en_curso: EnCurso) {
        if !en_curso.root {
            return self.correr_compresion(en_curso);
        }
        let yo = self.clone();
        let titulo = compresion::titulo(en_curso.datos.comprimiendo);
        self.contexto.sesion.operar_como_root(
            |conexion| Ok(Remoto::exigir_root(conexion)?),
            move |resultado| match resultado {
                None => yo.anunciar(compresion::CANCELADA),
                Some(Err(error)) => yo.contexto.sesion.mostrar_fallo(titulo, &error),
                Some(Ok(())) => yo.correr_compresion(en_curso),
            },
        );
    }

    fn correr_compresion(self: &Rc<Self>, en_curso: EnCurso) {
        let titulo = en_curso.titulo();
        let trabajo = en_curso.trabajo();
        if self.lanzar(&titulo, &format!("{titulo}…"), trabajo) {
            self.compresion.replace(Some(en_curso));
        }
    }

    /// Al volver a la sección: se lee la carpeta (la primera vez, la
    /// personal) y se retoma la transferencia que siga corriendo.
    fn al_mostrar(self: &Rc<Self>) {
        self.actualizar_disponibilidad();
        let resumen = self.contexto.sesion.resumen();
        let otra_maquina = resumen.contenedor != *self.pedido_en.borrow();
        if !resumen.activa || (self.editor.abierto() && !otra_maquina) {
            return;
        }
        if otra_maquina {
            // Mientras se estaba en otra sección se entró o se salió de un
            // contenedor: la carpeta que se veía es de otra máquina.
            self.empezar_de_nuevo();
        } else {
            self.recargar(None);
        }
        if self.siguiendo.borrow().is_none()
            && let Some(tarea) = self.contexto.tareas.del_grupo(GRUPO)
            && tarea.estado() == Estado::Corriendo
        {
            self.seguir(tarea);
        }
    }

    /// Los archivos son de otra máquina: se empieza de nuevo, en la
    /// carpeta en la que se entra allí.
    fn empezar_de_nuevo(self: &Rc<Self>) {
        if self.editor.abierto() {
            self.editor.olvidar();
            self.mostrar_lista(false, None);
        }
        self.datos.borrow_mut().listada = false;
        self.portapapeles.replace(None);
        self.cargar(String::new(), None, None);
    }

    /// Al conectar, elevar, perder la conexión o entrar o salir de un
    /// contenedor.
    fn al_cambiar_sesion(self: &Rc<Self>) {
        let resumen = self.contexto.sesion.resumen();
        if resumen.activa && resumen.contenedor != *self.pedido_en.borrow() && self.exterior.is_shown() {
            self.empezar_de_nuevo();
        } else {
            self.actualizar_disponibilidad();
        }
    }
}

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let exterior = Panel::builder(padre).build();
    let panel = Panel::builder(&exterior).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();

    // --- La ruta ----------------------------------------------------------
    let fila_ruta = BoxSizer::builder(Orientation::Horizontal).build();
    let rotulo_ruta = StaticText::builder(&panel).with_label(R_RUTA).build();
    let campo_ruta = TextCtrl::builder(&panel).with_style(TextCtrlStyle::ProcessEnter).build();
    let ir = Button::builder(&panel).with_label(R_IR).build();
    fila_ruta.add(&rotulo_ruta, 0, SizerFlag::AlignCenterVertical | SizerFlag::Right, estilo::SEPARACION);
    fila_ruta.add(&campo_ruta, 1, SizerFlag::AlignCenterVertical | SizerFlag::Right, estilo::SEPARACION);
    fila_ruta.add(&ir, 0, SizerFlag::AlignCenterVertical, 0);
    caja.add_sizer(&fila_ruta, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);

    // --- Botones ----------------------------------------------------------
    // Tiene botón lo más frecuente; subir una carpeta, copiar, cortar, el
    // propietario y comprimir están en el menú «Acciones» y en el
    // contextual. Los que no entran pasan al renglón siguiente.
    let fila_botones = WrapSizer::builder(Orientation::Horizontal).with_flags(WrapSizerFlag::RemoveLeadingSpaces).build();
    let botones: Vec<(Boton, Button)> = [
        (Boton::SubirNivel, R_SUBIR_NIVEL),
        (Boton::Actualizar, R_ACTUALIZAR),
        (Boton::SubirArchivos, R_SUBIR),
        (Boton::Descargar, R_DESCARGAR),
        (Boton::Pegar, R_PEGAR),
        (Boton::Renombrar, R_RENOMBRAR),
        (Boton::Eliminar, R_ELIMINAR),
        (Boton::Permisos, R_PERMISOS),
    ]
    .into_iter()
    .map(|(boton, rotulo)| {
        let control = Button::builder(&panel).with_label(rotulo).build();
        fila_botones.add(&control, 0, SizerFlag::Right | SizerFlag::Bottom, estilo::SEPARACION);
        (boton, control)
    })
    .collect();
    caja.add_sizer(&fila_botones, 0, SizerFlag::Expand, 0);

    // --- La tabla ---------------------------------------------------------
    // El rótulo se crea justo antes que la tabla: de ahí sale su nombre.
    let rotulo = StaticText::builder(&panel).with_label(R_TABLA).build();
    caja.add(&rotulo, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
    let lista = ListCtrl::builder(&panel).with_style(ListCtrlStyle::Report | ListCtrlStyle::Virtual).build();
    for (i, (titulo, ancho)) in COLUMNAS.iter().enumerate() {
        lista.insert_column(i as i64, titulo, ListColumnFormat::Left, *ancho);
    }
    caja.add(&lista, 3, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
    let estado = StaticText::builder(&panel).with_label("").build();
    caja.add(&estado, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);

    let datos: Rc<RefCell<Datos>> = Rc::default();
    let visibles = datos.clone();
    lista.set_virtual_text_callback(move |fila, columna| {
        let celdas = visibles.borrow().celdas(fila as usize);
        celdas.and_then(|celdas| celdas.get(columna as usize).cloned()).unwrap_or_default()
    });

    // --- La transferencia -------------------------------------------------
    lista.set_min_size(Size::new(-1, estilo::ALTO_LISTA));
    let panel_tarea = PanelTarea::nuevo(&panel, contexto, move || lista.set_focus());
    caja.add(&panel_tarea.panel(), 1, SizerFlag::Expand, 0);
    panel.set_sizer(caja, true);

    // --- Las dos vistas ---------------------------------------------------
    let editor = Editor::nuevo(&exterior, contexto);
    editor.panel().show(false);
    let vistas = BoxSizer::builder(Orientation::Vertical).build();
    vistas.add(&panel, 1, SizerFlag::Expand, 0);
    vistas.add(&editor.panel(), 1, SizerFlag::Expand, 0);
    exterior.set_sizer(vistas, true);

    let archivos = Rc::new(Archivos {
        contexto: contexto.clone(),
        exterior,
        panel,
        editor,
        campo_ruta,
        ir,
        rotulo_tabla: rotulo,
        lista,
        estado,
        botones,
        panel_tarea,
        datos,
        vigencia: Vigencia::default(),
        generacion: Cell::new(0),
        portapapeles: RefCell::default(),
        ocupacion: Cell::new(0),
        siguiendo: RefCell::default(),
        compresion: RefCell::default(),
        pedido_en: RefCell::default(),
        descarga: RefCell::default(),
    });
    archivos.actualizar_disponibilidad();

    for (boton, control) in &archivos.botones {
        let (a, boton) = (archivos.clone(), *boton);
        control.on_click(move |_| a.pedir(boton));
    }
    let a = archivos.clone();
    ir.on_click(move |_| a.ir());
    let a = archivos.clone();
    campo_ruta.on_enter_pressed(move |_| a.ir());
    let a = archivos.clone();
    lista.on_item_activated(move |evento| {
        if let Ok(fila) = usize::try_from(evento.get_item_index()) {
            a.abrir(fila);
        }
    });
    // Las teclas de la tabla. Las atiende ella y no la ventana: en el
    // cuadro de la ruta, Retroceso y Control+V editan texto.
    let a = archivos.clone();
    teclas::al_pulsar(&lista, move |tecla| match boton_de_tecla(tecla.codigo, tecla.control, tecla.alt) {
        Some(boton) => {
            a.pedir(boton);
            true
        }
        None => false,
    });
    // El menú contextual: la tecla Aplicaciones, Mayúsculas+F10 o el botón
    // derecho del ratón. Lo elegido se atiende en la tabla y no sigue a
    // la ventana.
    let a = archivos.clone();
    teclas::al_pedir_menu(&lista, move |posicion| a.menu_contextual(posicion));
    let a = archivos.clone();
    teclas::al_elegir_del_menu(&lista, move |id| match boton_de_contextual(id) {
        Some(boton) => {
            a.pedir(boton);
            true
        }
        None => false,
    });
    let a = archivos.clone();
    archivos.editor.al_cerrar(move |decir| a.mostrar_lista(true, decir));
    let a = archivos.clone();
    contexto.al_cambiar_tareas(move || a.revisar_tarea());
    let a = archivos.clone();
    contexto.sesion.al_cambiar(move || a.al_cambiar_sesion());

    let a = archivos.clone();
    let al_mostrar: Rc<dyn Fn()> = Rc::new(move || a.al_mostrar());
    let a = archivos.clone();
    let puede_salir: Rc<dyn Fn() -> bool> = Rc::new(move || a.puede_salir());
    let e = archivos.editor.clone();
    let enfocar: Rc<dyn Fn() -> bool> = Rc::new(move || e.enfocar());

    SeccionCreada {
        panel: exterior,
        acciones: archivos.acciones(),
        foco: Rc::new(lista),
        rotulos: ROTULOS.to_vec(),
        otras_teclas: OTRAS_TECLAS,
        al_mostrar: Some(al_mostrar),
        puede_salir: Some(puede_salir),
        enfocar: Some(enfocar),
        pruebas: pruebas(&archivos),
    }
}

/// Un listado de ejemplo, para la autoprueba.
fn listado_de_ejemplo() -> Listado {
    let entrada = |nombre: &str, tipo: &str, modo: u32, permisos: &str| Entrada {
        nombre: nombre.to_owned(),
        tipo: tipo.to_owned(),
        destino: tipo.to_owned(),
        modo,
        permisos: permisos.to_owned(),
        usuario: "ana".to_owned(),
        grupo: "web".to_owned(),
        tamano: "2048".to_owned(),
        fecha: "2026-11-03 09:15".to_owned(),
    };
    Listado {
        ruta: "/srv/sitio".to_owned(),
        entradas: vec![entrada("fotos", "d", 0o755, "drwxr-xr-x"), entrada("notas.txt", "f", 0o640, "-rw-r-----")],
        aviso: String::new(),
        como_root: false,
    }
}

/// Los pasos de la autoprueba, que corre sin conexión.
fn pruebas(archivos: &Rc<Archivos>) -> Vec<Prueba> {
    let habilitados = |a: &Archivos| a.botones.iter().filter(|(_, control)| control.is_enabled()).count();

    let a = archivos.clone();
    let vacia: Prueba = Box::new(move || {
        if a.lista.get_item_count() != 0 {
            return Err("sin conexión la tabla de archivos no quedó vacía".into());
        }
        if habilitados(&a) != 0 {
            return Err("sin conexión hay botones de archivos habilitados".into());
        }
        a.anunciar("Otra cosa");
        a.pedir(Boton::Eliminar);
        if a.contexto.anunciador.ultimo() != "No hay conexión con el servidor." {
            return Err("pedir «Eliminar» sin conexión no dijo por qué no se puede".into());
        }
        Ok(true)
    });

    let a = archivos.clone();
    let mut mostrada = false;
    let con_filas: Prueba = Box::new(move || {
        if !mostrada {
            mostrada = true;
            a.mostrar(listado_de_ejemplo(), None, None);
            return Ok(false);
        }
        if a.lista.get_item_count() != 3 {
            return Err(format!("la tabla tiene {} filas y no 3", a.lista.get_item_count()));
        }
        let celdas = |fila: usize| a.datos.borrow().celdas(fila).map(|celdas| celdas.join("|")).unwrap_or_default();
        if celdas(0) != "..|Carpeta contenedora|||||" || !celdas(2).starts_with("notas.txt|Archivo|2.0 KB|-rw-r-----|ana|web|") {
            return Err(format!("las filas dicen «{}» y «{}»", celdas(0), celdas(2)));
        }
        // Sin conexión la carpeta no se pudo medir, y no quedó «Calculando…».
        if !celdas(1).starts_with("fotos|Carpeta|—|") {
            return Err(format!("la carpeta sin medir dice «{}»", celdas(1)));
        }
        if a.contexto.anunciador.ultimo() != "2 elementos en /srv/sitio" || a.estado.get_label() != "2 elementos en /srv/sitio" {
            return Err(format!("al listar se anunció «{}»", a.contexto.anunciador.ultimo()));
        }
        if a.rotulo_tabla.get_label() != "Cont&enido de /srv/sitio:" || a.campo_ruta.get_value() != "/srv/sitio" {
            return Err(format!("el rótulo de la tabla dice «{}»", a.rotulo_tabla.get_label()));
        }
        if a.filas_elegidas() != [0] {
            return Err(format!("al entrar a la carpeta quedaron elegidas las filas {:?}", a.filas_elegidas()));
        }
        // Con solo «..» elegido no hay sobre qué operar.
        dialogos::anotados();
        a.recordar(false);
        if dialogos::anotados() != [("Copiar".to_owned(), SIN_SELECCION.to_owned())] {
            return Err("copiar sin nada elegido no avisó".into());
        }
        a.lista.set_item_state(0, ListItemState::None, ListItemState::Selected);
        a.lista.set_item_state(2, ListItemState::Selected, ListItemState::Selected);
        a.recordar(true);
        let dicho = a.contexto.anunciador.ultimo();
        if dicho != "1 elemento cortado. Abra la carpeta de destino y elija Pegar." {
            return Err(format!("al cortar se anunció «{dicho}»"));
        }
        if a.portapapeles.borrow().as_ref().map(|p| p.rutas.clone()) != Some(vec!["/srv/sitio/notas.txt".to_owned()]) {
            return Err("lo cortado no quedó recordado con su ruta".into());
        }
        // Renombrar otra cosa conserva lo cortado; renombrarlo a él lo olvida.
        a.olvidar_copiado("/srv/sitio/fotos");
        if a.portapapeles.borrow().is_none() {
            return Err("renombrar otro elemento olvidó lo cortado".into());
        }
        a.olvidar_copiado("/srv/sitio/notas.txt");
        if a.portapapeles.borrow().is_some() {
            return Err("renombrar lo cortado no lo olvidó".into());
        }
        a.renombrar();
        if dialogos::anotados() != [(TITULO_RENOMBRAR.to_owned(), "Nuevo nombre:".to_owned())] {
            return Err("«Renombrar» no pidió el nombre nuevo".into());
        }
        a.lista.set_item_state(1, ListItemState::Selected, ListItemState::Selected);
        a.renombrar();
        if dialogos::anotados() != [(TITULO_RENOMBRAR.to_owned(), UN_ELEMENTO.to_owned())] {
            return Err("renombrar con dos elementos elegidos no avisó".into());
        }
        a.lista.set_item_state(1, ListItemState::None, ListItemState::Selected);
        // El diálogo de permisos parte del modo del elemento elegido.
        a.permisos();
        let esperado = dialogos_archivos::texto_permisos("Elemento: notas.txt", 0o640);
        if dialogos::anotados() != [(dialogos_archivos::TITULO_PERMISOS.to_owned(), esperado)] {
            return Err("«Permisos» no abrió su diálogo con el modo del archivo".into());
        }
        // Releer la misma carpeta conserva lo elegido.
        a.mostrar(listado_de_ejemplo(), None, Some("Hecho"));
        if a.filas_elegidas() != [2] {
            return Err(format!("al releer quedaron elegidas las filas {:?}", a.filas_elegidas()));
        }
        if a.contexto.anunciador.ultimo() != "Hecho" {
            return Err(format!("el recuento tapó el resultado: la barra dice «{}»", a.contexto.anunciador.ultimo()));
        }
        // Sin conexión, igual, no se puede nada.
        if habilitados(&a) != 0 {
            return Err("sin conexión quedaron botones habilitados tras listar".into());
        }
        Ok(true)
    });

    // El editor, con un archivo de ejemplo: nada va al servidor.
    let a = archivos.clone();
    let editor: Prueba = Box::new(move || {
        let e = &a.editor;
        if e.abierto() || e.panel().is_shown() {
            return Err("el editor está a la vista sin haber abierto nada".into());
        }
        a.mostrar_editor(Abierto {
            ruta: "/srv/sitio/a&b.txt".to_owned(),
            nombre: "a&b.txt".to_owned(),
            texto: "uno\ndos\n".to_owned(),
            firma: None,
            crlf: false,
            bom: false,
        });
        if !e.panel().is_shown() || a.panel.is_shown() {
            return Err("al abrir un archivo no se cambió la lista por el editor".into());
        }
        let esperado = ("Ruta: /srv/sitio/a&&b.txt".to_owned(), "Con&tenido de a&&b.txt:".to_owned(), "uno\ndos\n".to_owned());
        if e.a_la_vista() != esperado {
            return Err(format!("el editor muestra {:?}", e.a_la_vista()));
        }
        let dicho = a.contexto.anunciador.ultimo();
        if dicho != "Se abrió 'a&b.txt'. Control+S guarda en el servidor." {
            return Err(format!("al abrir el archivo se anunció «{dicho}»"));
        }
        // El menú «Acciones» tiene las del editor, y solo esas.
        let del_menu = a.acciones_del_menu();
        if del_menu != ["Guardar archivo", "Ir al texto (Alt+T)", "Cerrar archivo (Alt+E)"] {
            return Err(format!("con un archivo abierto, el menú «Acciones» tiene {del_menu:?}"));
        }
        // Con el editor abierto la lista no se toca.
        a.pedir(Boton::Eliminar);
        if a.contexto.anunciador.ultimo() != EDITANDO {
            return Err("con el editor abierto se pudo pedir «Eliminar»".into());
        }
        // Sin cambios se sale sin preguntar, y el archivo sigue abierto.
        dialogos::anotados();
        if !a.puede_salir() || !dialogos::anotados().is_empty() || !e.abierto() {
            return Err("salir del editor sin cambios preguntó o cerró el archivo".into());
        }
        // Con cambios se pregunta; si se elige quedarse, no se pierde nada.
        e.escribir("uno\ndos\ntres\n");
        if !e.hay_cambios() {
            return Err("escribir en el editor no contó como cambio".into());
        }
        if e.a_la_vista().1 != "Con&tenido de a&&b.txt (sin guardar):" {
            return Err(format!("con cambios sin guardar el rótulo dice «{}»", e.a_la_vista().1));
        }
        let pregunta = ("Cambios sin guardar".to_owned(), crate::editor::pregunta_salir("a&b.txt"));
        let salio = a.puede_salir();
        let anotados = dialogos::anotados();
        dialogos::automatizar(true);
        if salio || anotados != [pregunta.clone()] || e.a_la_vista().2 != "uno\ndos\ntres\n" {
            return Err(format!("salir con cambios sin guardar no preguntó bien: {anotados:?}"));
        }
        // Si se sale igual, se descartan y vuelve la lista.
        let salio = a.puede_salir();
        dialogos::automatizar(false);
        if !salio || dialogos::anotados() != [pregunta] {
            return Err("no se pudo salir del editor aceptando perder los cambios".into());
        }
        if e.abierto() || e.panel().is_shown() || !a.panel.is_shown() {
            return Err("al salir del editor no volvió la lista".into());
        }
        let del_menu = a.acciones_del_menu();
        if del_menu.len() != ACCIONES.len() || del_menu[0] != "Subir nivel (Retroceso)" {
            return Err(format!("al salir del editor, el menú «Acciones» tiene {del_menu:?}"));
        }
        Ok(true)
    });

    vec![vacia, con_filas, editor, compresion::prueba(&archivos.contexto)]
}
