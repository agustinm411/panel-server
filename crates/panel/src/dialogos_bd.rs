//! Los diálogos de la sección de bases de datos.
//!
//! Lo que devuelven es lo que se escribió: el SQL definitivo lo arma
//! `remoto::operaciones::bd`, después de volver a leer el servidor. Lo que
//! muestran como «SQL que se ejecutará» sale de las mismas funciones.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use nucleo::bd::filas::{Campo as CampoFila, Modo};
use nucleo::bd::privilegios::{self as permisos, CampoUsuario};
use nucleo::bd::tablas::{self as logica, Campo, Formulario};
use nucleo::bd::{Columna, Motor, Pred, Usuario, bases as textos};
use wxdragon::prelude::*;
use wxdragon::widgets::scrolled_window::ScrollBarConfig;
use zeroize::Zeroizing;

use crate::{dialogos, estilo, hilo, teclas};

#[cfg(test)]
mod tests;

pub const R_NOMBRE: &str = "&Nombre:";
pub const R_CODIFICACION: &str = "Co&dificación:";
pub const R_SQL: &str = "S&QL que se ejecutará:";
pub const R_CREAR: &str = "C&rear";
pub const R_FORMATO: &str = "&Formato del archivo";
pub const R_CONTENIDO: &str = "Con&tenido";
pub const R_EXPORTAR: &str = "&Exportar";
pub const R_ARCHIVO: &str = "&Archivo:";
pub const R_EXAMINAR: &str = "E&xaminar…";
pub const R_BASE_NUEVA: &str = "&Nombre de la base de datos nueva:";
pub const R_IMPORTAR: &str = "&Importar";
pub const R_TIPO: &str = "&Tipo:";
pub const R_PRED: &str = "Valor &predeterminado:";
pub const R_VALOR: &str = "&Valor o expresión:";
pub const R_NULO: &str = "Per&mitir valores nulos (NULL)";
pub const R_CLAVE_PRIMARIA: &str = "&Clave primaria";
pub const R_AUTO: &str = "A&utoincremental";
pub const R_ACEPTAR: &str = "&Aceptar";
pub const R_TABLA: &str = "&Nombre de la tabla:";
pub const R_COLUMNAS: &str = "Co&lumnas:";
pub const R_AGREGAR: &str = "A&gregar columna…";
pub const R_MODIFICAR: &str = "&Modificar…";
pub const R_QUITAR: &str = "Qui&tar";
pub const R_SUBIR: &str = "&Subir";
pub const R_BAJAR: &str = "&Bajar";
pub const R_CREAR_TABLA: &str = "C&rear tabla";
pub const R_GUARDAR: &str = "&Guardar";
pub const R_USUARIO: &str = "&Nombre de usuario:";
pub const R_HOST: &str = "&Equipo desde el que se conecta:";
pub const R_CLAVE: &str = "C&ontraseña:";
pub const R_CONFIRMAR: &str = "Con&firmar contraseña:";

pub const FORMATOS: [&str; 2] = ["SQL comprimido (.sql.gz)", "SQL sin comprimir (.sql)"];
pub const CONTENIDOS: [&str; 2] = ["Estructura y datos", "Solo la estructura (tablas vacías)"];
pub const PREDETERMINADOS: [(Pred, &str); 4] = [
    (Pred::Ninguno, "Ninguno"),
    (Pred::Valor, "Valor escrito"),
    (Pred::Nulo, "NULL"),
    (Pred::Expresion, "Expresión SQL (por ejemplo CURRENT_TIMESTAMP)"),
];
pub const NOTA_IMPORTAR: &str = "El archivo se importa en una base de datos nueva, que se crea para la ocasión. Sirve un volcado \
                                 en SQL de una sola base (.sql o .sql.gz), como el que hace Exportar base de datos. Si la \
                                 importación falla, la base nueva se elimina.";
pub const SIN_ARCHIVO: &str = "Elija el archivo que hay que importar.";
pub const SIN_COLUMNA: &str = "Seleccione una columna de la lista.";

const ANCHO: i32 = 480;
const ALTO_SQL: i32 = 110;
const ALTO_FILA: i32 = 420;
const PASO: i32 = 10;
const LADOS: SizerFlag = SizerFlag::Left.union(SizerFlag::Right);

/// Cómo se ve una codificación en la lista.
pub fn texto_codificacion(nombre: &str, descripcion: &str) -> String {
    if descripcion.is_empty() || descripcion == nombre {
        nombre.to_owned()
    } else if descripcion.starts_with(nombre) {
        // MySQL ya pone el nombre delante de la descripción.
        descripcion.to_owned()
    } else {
        format!("{nombre} ({descripcion})")
    }
}

/// Cómo se ve una columna en la lista de la tabla que se está creando.
pub fn resumen_columna(columna: &Formulario) -> String {
    let mut partes = vec![columna.nombre.trim().to_owned(), columna.tipo.trim().to_owned()];
    if columna.clave {
        partes.push("clave primaria".to_owned());
    }
    if columna.auto {
        partes.push("autoincremental".to_owned());
    }
    partes.push(if columna.nulo { "admite nulos" } else { "no admite nulos" }.to_owned());
    match columna.modo {
        Pred::Ninguno => {}
        Pred::Nulo => partes.push("predeterminado NULL".to_owned()),
        Pred::Valor | Pred::Expresion => partes.push(format!("predeterminado {}", columna.valor)),
    }
    partes.join(", ")
}

/// La columna con la que empieza una tabla nueva: su identificador.
pub fn columna_id(motor: &Motor) -> Formulario {
    Formulario {
        nombre: "id".to_owned(),
        tipo: motor.tipo_id().to_owned(),
        nulo: false,
        clave: true,
        auto: true,
        modo: Pred::Ninguno,
        valor: String::new(),
    }
}

/// El rótulo del campo de una fila.
pub fn rotulo_campo(campo: &CampoFila) -> String {
    format!("{} ({}):", campo.nombre, campo.tipo).replace('&', "&&")
}

pub fn rotulo_modo(campo: &CampoFila) -> String {
    format!("Usar para {}:", campo.nombre).replace('&', "&&")
}

/// Lo que se manda de un campo de fila. Uno que no se tocó vuelve como se
/// leyó: el control puede devolver otra cosa (saltos CRLF que pasan a LF)
/// y eso no es un cambio.
pub fn entrada(campo: &CampoFila, tocado: bool, modo: Modo, texto: &str) -> (Modo, String) {
    if tocado { (modo, texto.to_owned()) } else { (campo.modo, campo.valor.clone().unwrap_or_default()) }
}

pub fn titulo_usuario(motor: &Motor) -> String {
    format!("Crear usuario de {}", motor.nombre)
}

/// Lo que se escribió para un usuario nuevo. Las contraseñas no salen de
/// la memoria.
pub struct UsuarioNuevo {
    pub nombre: String,
    pub host: Option<String>,
    pub clave: Zeroizing<String>,
    pub confirmacion: Zeroizing<String>,
}

// --- Piezas comunes --------------------------------------------------------------

/// Agrega un rótulo y, debajo, su control: el rótulo se crea justo antes,
/// y de ahí sale el nombre que dice el lector de pantalla.
fn con_rotulo<P: WxWidget, C: WxWidget>(padre: &P, caja: &BoxSizer, rotulo: &str, crear: impl FnOnce() -> C) -> C {
    let rotulo = StaticText::builder(padre).with_label(rotulo).build();
    let control = crear();
    caja.add(&rotulo, 0, LADOS | SizerFlag::Top, estilo::MARGEN);
    caja.add(&control, 0, LADOS | SizerFlag::Expand | SizerFlag::Top, estilo::SEPARACION / 4);
    control
}

fn nota(dialogo: &Dialog, caja: &BoxSizer, texto: &str) {
    let rotulo = StaticText::builder(dialogo).with_label(texto).build();
    rotulo.wrap(ANCHO);
    caja.add(&rotulo, 0, LADOS | SizerFlag::Top, estilo::MARGEN);
}

fn vista_sql(dialogo: &Dialog, caja: &BoxSizer) -> TextCtrl {
    con_rotulo(dialogo, caja, R_SQL, || {
        TextCtrl::builder(dialogo)
            .with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly)
            .with_size(Size::new(ANCHO, ALTO_SQL))
            .build()
    })
}

/// Agrega los botones. El que acepta no lleva el identificador del
/// sistema: el diálogo solo se cierra cuando lo escrito vale.
fn botones(dialogo: &Dialog, caja: &BoxSizer, etiqueta_si: &str) -> Button {
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let si = Button::builder(dialogo).with_label(etiqueta_si).build();
    let no = Button::builder(dialogo).with_id(ID_CANCEL).with_label("Cancelar").build();
    fila.add(&si, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&no, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&fila, 0, SizerFlag::All | SizerFlag::AlignRight, estilo::MARGEN);
    dialogo.set_escape_id(ID_CANCEL);
    si.set_default();
    si
}

/// Muestra el diálogo ya armado. Mientras está abierto, los avisos salen
/// sobre él.
fn mostrar(dialogo: &Dialog, caja: BoxSizer) -> bool {
    dialogo.set_sizer_and_fit(caja, true);
    dialogo.centre();
    let _encima = dialogos::Encima::nueva(dialogo);
    let _pausa = hilo::Pausa::nueva();
    dialogo.show_modal() == ID_OK
}

/// Dice por qué lo escrito no vale y deja el foco en lo que hay que
/// corregir.
fn rechazar(dialogo: &Dialog, titulo: &str, error: &str, control: &dyn WxWidget) {
    dialogos::error(dialogo, titulo, error);
    control.set_focus();
}

/// Desplaza el formulario lo justo para que `control` se vea entero.
fn acercar(formulario: &ScrolledWindow, control: &impl WxWidget) {
    let origen = Point::new(0, 0);
    let arriba = control.client_to_screen(origen).y - formulario.client_to_screen(origen).y;
    let abajo = arriba + control.get_size().height;
    let alto = formulario.get_client_size().height;
    let puntos = if arriba < 0 {
        arriba - 3 * estilo::MARGEN
    } else if abajo > alto {
        abajo - alto + estilo::SEPARACION
    } else {
        return;
    };
    let pasos = if puntos < 0 { (puntos - PASO + 1) / PASO } else { (puntos + PASO - 1) / PASO };
    let (x, y) = formulario.get_view_start();
    formulario.scroll_coords(x, (y + pasos).max(0));
}

fn automatico(titulo: &str) -> bool {
    dialogos::automatico(titulo, "").is_some()
}

// --- Bases -------------------------------------------------------------------------

/// Pide el nombre y la codificación de una base nueva.
pub fn crear_base(
    padre: &dyn WxWidget,
    motor: &Motor,
    codificaciones: &[(String, String)],
    predeterminada: &str,
    existentes: &[String],
) -> Option<(String, String)> {
    const TITULO: &str = "Crear base de datos";
    if automatico(TITULO) {
        return None;
    }
    let dialogo = Dialog::builder(padre, TITULO).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let nombre = con_rotulo(&dialogo, &caja, R_NOMBRE, || TextCtrl::builder(&dialogo).build());
    let codificacion = con_rotulo(&dialogo, &caja, R_CODIFICACION, || Choice::builder(&dialogo).build());
    for (nombre, descripcion) in codificaciones {
        codificacion.append(&texto_codificacion(nombre, descripcion));
    }
    let elegida = codificaciones.iter().position(|(nombre, _)| nombre == predeterminada).unwrap_or(0);
    if !codificaciones.is_empty() {
        codificacion.set_selection(elegida as u32);
    }
    let sql = vista_sql(&dialogo, &caja);
    let crear = botones(&dialogo, &caja, R_CREAR);

    let nombres: Rc<Vec<String>> = Rc::new(codificaciones.iter().map(|(nombre, _)| nombre.clone()).collect());
    let predeterminada = predeterminada.to_owned();
    let leer = {
        let nombres = nombres.clone();
        move || {
            let elegida = codificacion.get_selection().and_then(|i| nombres.get(i as usize).cloned());
            (nombre.get_value().trim().to_owned(), elegida.unwrap_or_else(|| predeterminada.clone()))
        }
    };
    let refrescar = {
        let (motor, leer) = (motor.clone(), leer.clone());
        move || {
            let (nombre, codificacion) = leer();
            sql.change_value(&motor.sql_crear_base(&nombre, &codificacion));
        }
    };
    refrescar();
    let r = refrescar.clone();
    nombre.on_text_changed(move |_| r());
    codificacion.on_selection_changed(move |_| refrescar());

    let aceptado = Rc::new(RefCell::new(None));
    let (a, motor, existentes) = (aceptado.clone(), motor.clone(), existentes.to_vec());
    crear.on_click(move |_| {
        let (escrito, codificacion) = leer();
        match textos::validar_base_nueva(&motor, &escrito, &existentes) {
            Some(error) => rechazar(&dialogo, TITULO, &error, &nombre),
            None => {
                a.replace(Some((escrito, codificacion)));
                dialogo.end_modal(ID_OK);
            }
        }
    });
    nombre.set_focus();
    mostrar(&dialogo, caja);
    dialogo.destroy();
    aceptado.take()
}

/// Pide cómo exportar: (comprimir, solo la estructura).
pub fn exportar(padre: &dyn WxWidget, bd: &str) -> Option<(bool, bool)> {
    let titulo = format!("Exportar «{bd}»");
    if automatico(&titulo) {
        return None;
    }
    let dialogo = Dialog::builder(padre, &titulo).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let formato = RadioBox::builder(&dialogo, &FORMATOS).with_label(R_FORMATO).build();
    let contenido = RadioBox::builder(&dialogo, &CONTENIDOS).with_label(R_CONTENIDO).build();
    caja.add(&formato, 0, LADOS | SizerFlag::Expand | SizerFlag::Top, estilo::MARGEN);
    caja.add(&contenido, 0, LADOS | SizerFlag::Expand | SizerFlag::Top, estilo::MARGEN);
    let aceptar = botones(&dialogo, &caja, R_EXPORTAR);
    aceptar.on_click(move |_| dialogo.end_modal(ID_OK));
    formato.set_focus();
    let elegido = mostrar(&dialogo, caja).then(|| (formato.get_selection() == 0, contenido.get_selection() == 1));
    dialogo.destroy();
    elegido
}

/// Pide dónde guardar un archivo, con el diálogo del sistema, que
/// pregunta antes de reemplazar uno que exista.
pub fn guardar_como(padre: &dyn WxWidget, titulo: &str, propuesto: &str) -> Option<PathBuf> {
    if automatico(titulo) {
        return None;
    }
    let dialogo = FileDialog::builder(padre)
        .with_message(titulo)
        .with_default_file(propuesto)
        .with_style(FileDialogStyle::Save | FileDialogStyle::OverwritePrompt)
        .build();
    let _pausa = hilo::Pausa::nueva();
    if dialogo.show_modal() == ID_OK { dialogo.get_path().filter(|ruta| !ruta.is_empty()).map(PathBuf::from) } else { None }
}

/// Pide el archivo que se importa y el nombre de la base nueva.
pub fn importar(padre: &dyn WxWidget, motor: &Motor, existentes: &[String]) -> Option<(PathBuf, String)> {
    const TITULO: &str = "Importar base de datos";
    if automatico(TITULO) {
        return None;
    }
    let dialogo = Dialog::builder(padre, TITULO).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    nota(&dialogo, &caja, NOTA_IMPORTAR);
    let archivo = con_rotulo(&dialogo, &caja, R_ARCHIVO, || TextCtrl::builder(&dialogo).build());
    let examinar = Button::builder(&dialogo).with_label(R_EXAMINAR).build();
    caja.add(&examinar, 0, LADOS | SizerFlag::Top, estilo::SEPARACION);
    let nombre = con_rotulo(&dialogo, &caja, R_BASE_NUEVA, || TextCtrl::builder(&dialogo).build());
    let aceptar = botones(&dialogo, &caja, R_IMPORTAR);

    let m = motor.clone();
    examinar.on_click(move |_| {
        if let Some(elegido) = dialogos::elegir_archivo(&dialogo, "Archivo que se importa") {
            archivo.set_value(&elegido);
            // El nombre se propone solo si no se escribió uno.
            if nombre.get_value().trim().is_empty() {
                let base = PathBuf::from(&elegido).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                nombre.set_value(&textos::nombre_propuesto(&base, &m));
            }
            nombre.set_focus();
        }
    });
    let aceptado = Rc::new(RefCell::new(None));
    let (a, motor, existentes) = (aceptado.clone(), motor.clone(), existentes.to_vec());
    aceptar.on_click(move |_| {
        let (origen, escrito) = (archivo.get_value().trim().to_owned(), nombre.get_value().trim().to_owned());
        if origen.is_empty() {
            return rechazar(&dialogo, TITULO, SIN_ARCHIVO, &archivo);
        }
        match textos::validar_base_nueva(&motor, &escrito, &existentes) {
            Some(error) => rechazar(&dialogo, TITULO, &error, &nombre),
            None => {
                a.replace(Some((PathBuf::from(origen), escrito)));
                dialogo.end_modal(ID_OK);
            }
        }
    });
    archivo.set_focus();
    mostrar(&dialogo, caja);
    dialogo.destroy();
    aceptado.take()
}

// --- Columnas y tablas ----------------------------------------------------------------

/// Pide los datos de una columna. `original` es la que se modifica;
/// `existentes`, los nombres de las otras columnas de la tabla.
pub fn columna(
    padre: &dyn WxWidget,
    motor: &Motor,
    titulo: &str,
    inicial: &Formulario,
    original: Option<&Columna>,
    existentes: &[String],
) -> Option<Formulario> {
    if automatico(titulo) {
        return None;
    }
    let dialogo = Dialog::builder(padre, titulo).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let nombre = con_rotulo(&dialogo, &caja, R_NOMBRE, || TextCtrl::builder(&dialogo).with_value(&inicial.nombre).build());
    let tipo = con_rotulo(&dialogo, &caja, R_TIPO, || {
        ComboBox::builder(&dialogo).with_value(&inicial.tipo).with_string_choices(motor.tipos()).build()
    });
    let modo = con_rotulo(&dialogo, &caja, R_PRED, || Choice::builder(&dialogo).build());
    for (_, texto) in PREDETERMINADOS {
        modo.append(texto);
    }
    modo.set_selection(PREDETERMINADOS.iter().position(|(m, _)| *m == inicial.modo).unwrap_or(0) as u32);
    let valor = con_rotulo(&dialogo, &caja, R_VALOR, || TextCtrl::builder(&dialogo).with_value(&inicial.valor).build());
    let casilla = |rotulo: &str, marcada: bool| {
        let casilla = CheckBox::builder(&dialogo).with_label(rotulo).build();
        casilla.set_value(marcada);
        caja.add(&casilla, 0, LADOS | SizerFlag::Top, estilo::SEPARACION);
        casilla
    };
    let nulo = casilla(R_NULO, inicial.nulo);
    let clave = casilla(R_CLAVE_PRIMARIA, inicial.clave);
    let auto = casilla(R_AUTO, inicial.auto);
    let aceptar = botones(&dialogo, &caja, R_ACEPTAR);

    let modo_elegido = move || PREDETERMINADOS[(modo.get_selection().unwrap_or(0) as usize).min(PREDETERMINADOS.len() - 1)].0;
    // El valor solo se escribe en los modos que lo usan.
    valor.enable(logica::usa_valor(modo_elegido()));
    modo.on_selection_changed(move |_| valor.enable(logica::usa_valor(modo_elegido())));

    let aceptado = Rc::new(RefCell::new(None));
    let (a, motor, existentes, titulo) = (aceptado.clone(), motor.clone(), existentes.to_vec(), titulo.to_owned());
    let original = original.cloned();
    aceptar.on_click(move |_| {
        let formulario = Formulario {
            nombre: nombre.get_value(),
            tipo: tipo.get_value(),
            nulo: nulo.get_value(),
            clave: clave.get_value(),
            auto: auto.get_value(),
            modo: modo_elegido(),
            valor: valor.get_value(),
        };
        let base = original.clone().unwrap_or_else(Columna::vacia);
        let armada = logica::armar_columna(&base, &formulario);
        match logica::validar_columna(&motor, &armada, &base, &existentes, original.is_some()) {
            Some((error, campo)) => {
                let control: &dyn WxWidget = match campo {
                    Campo::Nombre => &nombre,
                    Campo::Tipo => &tipo,
                    Campo::Valor => &valor,
                    Campo::Modo => &modo,
                };
                rechazar(&dialogo, &titulo, &error, control);
            }
            None => {
                a.replace(Some(formulario));
                dialogo.end_modal(ID_OK);
            }
        }
    });
    nombre.set_focus();
    mostrar(&dialogo, caja);
    dialogo.destroy();
    aceptado.take()
}

/// Pide el nombre y las columnas de una tabla nueva.
pub fn crear_tabla(padre: &dyn WxWidget, motor: &Motor, bd: &str, existentes: &[String]) -> Option<(String, Vec<Formulario>)> {
    const TITULO: &str = "Crear tabla";
    if automatico(TITULO) {
        return None;
    }
    let dialogo = Dialog::builder(padre, TITULO).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let nombre = con_rotulo(&dialogo, &caja, R_TABLA, || TextCtrl::builder(&dialogo).build());
    let lista = con_rotulo(&dialogo, &caja, R_COLUMNAS, || ListBox::builder(&dialogo).with_size(Size::new(ANCHO, ALTO_SQL)).build());
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let boton = |rotulo: &str| {
        let boton = Button::builder(&dialogo).with_label(rotulo).build();
        fila.add(&boton, 0, SizerFlag::Right, estilo::SEPARACION);
        boton
    };
    let (agregar, modificar, quitar, subir, bajar) = (boton(R_AGREGAR), boton(R_MODIFICAR), boton(R_QUITAR), boton(R_SUBIR), boton(R_BAJAR));
    caja.add_sizer(&fila, 0, LADOS | SizerFlag::Top, estilo::SEPARACION);
    let sql = vista_sql(&dialogo, &caja);
    let crear = botones(&dialogo, &caja, R_CREAR_TABLA);

    let columnas = Rc::new(RefCell::new(vec![columna_id(motor)]));
    let armadas = |columnas: &[Formulario]| -> Vec<Columna> {
        let vacia = Columna::vacia();
        columnas.iter().map(|f| logica::armar_columna(&vacia, f)).collect()
    };
    // Rehace la lista y el SQL, y deja elegida la columna `elegir`.
    let refrescar: Rc<dyn Fn(Option<usize>)> = {
        let (columnas, motor, bd) = (columnas.clone(), motor.clone(), bd.to_owned());
        Rc::new(move |elegir| {
            let columnas = columnas.borrow();
            if let Some(elegir) = elegir {
                lista.clear();
                for columna in columnas.iter() {
                    lista.append(&resumen_columna(columna));
                }
                if !columnas.is_empty() {
                    lista.set_selection(elegir.min(columnas.len() - 1) as u32, true);
                }
            }
            sql.change_value(&logica::sql_crear_tabla(&motor, &bd, nombre.get_value().trim(), &armadas(&columnas)));
        })
    };
    refrescar(Some(0));
    let r = refrescar.clone();
    nombre.on_text_changed(move |_| r(None));

    let elegida = move || lista.get_selection().map(|i| i as usize);
    let otras = |columnas: &[Formulario], salvo: Option<usize>| -> Vec<String> {
        columnas.iter().enumerate().filter(|(i, _)| Some(*i) != salvo).map(|(_, c)| c.nombre.trim().to_owned()).collect()
    };
    let (c, r, m) = (columnas.clone(), refrescar.clone(), motor.clone());
    agregar.on_click(move |_| {
        let existentes = otras(&c.borrow(), None);
        let nueva = Formulario { nombre: String::new(), tipo: String::new(), nulo: true, clave: false, auto: false, modo: Pred::Ninguno, valor: String::new() };
        if let Some(nueva) = columna(&dialogo, &m, "Agregar columna", &nueva, None, &existentes) {
            c.borrow_mut().push(nueva);
            let ultima = c.borrow().len() - 1;
            r(Some(ultima));
        }
        lista.set_focus();
    });
    let (c, r, m) = (columnas.clone(), refrescar.clone(), motor.clone());
    let modificar_elegida = Rc::new(move || {
        let Some(indice) = elegida().filter(|i| *i < c.borrow().len()) else {
            return dialogos::mensaje(&dialogo, TITULO, SIN_COLUMNA);
        };
        let (actual, existentes) = (c.borrow()[indice].clone(), otras(&c.borrow(), Some(indice)));
        if let Some(nueva) = columna(&dialogo, &m, "Modificar columna", &actual, None, &existentes) {
            c.borrow_mut()[indice] = nueva;
            r(Some(indice));
        }
        lista.set_focus();
    });
    let m = modificar_elegida.clone();
    modificar.on_click(move |_| m());
    lista.on_item_double_clicked(move |_| modificar_elegida());
    let (c, r) = (columnas.clone(), refrescar.clone());
    quitar.on_click(move |_| {
        let Some(indice) = elegida().filter(|i| *i < c.borrow().len()) else {
            return dialogos::mensaje(&dialogo, TITULO, SIN_COLUMNA);
        };
        c.borrow_mut().remove(indice);
        r(Some(indice));
        lista.set_focus();
    });
    for (boton, paso) in [(subir, -1isize), (bajar, 1)] {
        let (c, r) = (columnas.clone(), refrescar.clone());
        boton.on_click(move |_| {
            let Some(indice) = elegida().filter(|i| *i < c.borrow().len()) else {
                return dialogos::mensaje(&dialogo, TITULO, SIN_COLUMNA);
            };
            let Some(destino) = indice.checked_add_signed(paso).filter(|d| *d < c.borrow().len()) else {
                return;
            };
            c.borrow_mut().swap(indice, destino);
            r(Some(destino));
        });
    }

    let aceptado = Rc::new(RefCell::new(None));
    let (a, c, motor, existentes) = (aceptado.clone(), columnas.clone(), motor.clone(), existentes.to_vec());
    crear.on_click(move |_| {
        let escrito = nombre.get_value().trim().to_owned();
        match logica::validar_creacion(&motor, &escrito, &existentes, &armadas(&c.borrow())) {
            Some((error, campo)) => {
                let control: &dyn WxWidget = if campo == Some(Campo::Nombre) { &nombre } else { &lista };
                rechazar(&dialogo, TITULO, &error, control);
            }
            None => {
                a.replace(Some((escrito, c.borrow().clone())));
                dialogo.end_modal(ID_OK);
            }
        }
    });
    nombre.set_focus();
    mostrar(&dialogo, caja);
    dialogo.destroy();
    aceptado.take()
}

// --- Filas ------------------------------------------------------------------------------

/// Pide los valores de una fila: por cada columna, lo escrito y qué se
/// usa (el valor, NULL, el predeterminado…). Con muchas columnas el
/// formulario se desplaza.
pub fn fila(padre: &dyn WxWidget, titulo: &str, campos: &[CampoFila]) -> Option<Vec<(Modo, String)>> {
    if automatico(titulo) {
        return None;
    }
    let dialogo = Dialog::builder(padre, titulo).with_style(DialogStyle::DefaultDialogStyle | DialogStyle::ResizeBorder).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let formulario = ScrolledWindow::builder(&dialogo).build();
    formulario.set_scroll_rate(PASO, PASO);
    // Lo que se desplaza dentro del formulario.
    let contenido = Panel::builder(&formulario).build();
    let forma = BoxSizer::builder(Orientation::Vertical).build();

    let mut controles: Vec<(TextCtrl, Choice, Rc<Cell<bool>>)> = Vec::new();
    for campo in campos {
        let texto = con_rotulo(&contenido, &forma, &rotulo_campo(campo), || {
            let cuadro = TextCtrl::builder(&contenido).with_value(campo.valor.as_deref().unwrap_or_default());
            if campo.largo { cuadro.with_style(TextCtrlStyle::MultiLine).with_size(Size::new(-1, 90)).build() } else { cuadro.build() }
        });
        let modo = con_rotulo(&contenido, &forma, &rotulo_modo(campo), || Choice::builder(&contenido).build());
        for opcion in &campo.modos {
            modo.append(opcion.etiqueta());
        }
        modo.set_selection(campo.modos.iter().position(|m| *m == campo.modo).unwrap_or(0) as u32);
        // Escribir es elegir «el valor escrito», si la columna lo admite.
        let tocado = Rc::new(Cell::new(false));
        match campo.modos.iter().position(|m| *m == Modo::Valor) {
            Some(valor) => {
                let t = tocado.clone();
                texto.on_text_changed(move |_| {
                    t.set(true);
                    modo.set_selection(valor as u32);
                });
            }
            None => texto.enable(false),
        }
        let t = tocado.clone();
        modo.on_selection_changed(move |_| t.set(true));
        // El formulario sigue al foco.
        teclas::al_enfocar(&texto, move || acercar(&formulario, &texto));
        teclas::al_enfocar(&modo, move || acercar(&formulario, &modo));
        controles.push((texto, modo, tocado));
    }
    forma.add_spacer(estilo::MARGEN);
    contenido.set_sizer(forma, true);
    let ocupa = contenido.get_best_size();
    let pasos = |puntos: i32| (puntos + PASO - 1) / PASO;
    formulario.set_scrollbars(ScrollBarConfig {
        pixels_per_unit_x: PASO,
        pixels_per_unit_y: PASO,
        no_units_x: 0,
        no_units_y: pasos(ocupa.height),
        x_pos: 0,
        y_pos: 0,
        no_refresh: false,
    });
    let exterior = BoxSizer::builder(Orientation::Vertical).build();
    exterior.add(&contenido, 1, SizerFlag::Expand, 0);
    formulario.set_sizer(exterior, true);
    formulario.set_min_size(Size::new(ANCHO + 4 * estilo::MARGEN, ocupa.height.clamp(120, ALTO_FILA)));
    caja.add(&formulario, 1, SizerFlag::Expand, 0);
    let guardar = botones(&dialogo, &caja, R_GUARDAR);
    guardar.on_click(move |_| dialogo.end_modal(ID_OK));
    if let Some((primero, _, _)) = controles.iter().find(|(texto, _, _)| texto.is_enabled()) {
        primero.set_focus();
    }

    let entradas = mostrar(&dialogo, caja).then(|| {
        controles
            .iter()
            .zip(campos)
            .map(|((texto, modo, tocado), campo)| {
                let elegido = campo.modos.get(modo.get_selection().unwrap_or(0) as usize).copied().unwrap_or(campo.modo);
                entrada(campo, tocado.get(), elegido, &texto.get_value())
            })
            .collect()
    });
    dialogo.destroy();
    entradas
}

// --- Usuarios ---------------------------------------------------------------------------

/// Pide los datos de un usuario nuevo del motor.
pub fn usuario(padre: &dyn WxWidget, motor: &Motor, existentes: &[Usuario]) -> Option<UsuarioNuevo> {
    let titulo = titulo_usuario(motor);
    if automatico(&titulo) {
        return None;
    }
    let dialogo = Dialog::builder(padre, &titulo).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let nombre = con_rotulo(&dialogo, &caja, R_USUARIO, || TextCtrl::builder(&dialogo).build());
    let host = motor.usa_host().then(|| {
        let host = con_rotulo(&dialogo, &caja, R_HOST, || {
            ComboBox::builder(&dialogo).with_value(permisos::HOSTS_SUGERIDOS[0]).with_string_choices(&permisos::HOSTS_SUGERIDOS).build()
        });
        host.set_tooltip(permisos::AYUDA_HOST);
        host.set_accessibility_description(permisos::AYUDA_HOST);
        nota(&dialogo, &caja, permisos::AYUDA_HOST);
        host
    });
    let secreto = |rotulo: &str| {
        con_rotulo(&dialogo, &caja, rotulo, || TextCtrl::builder(&dialogo).with_style(TextCtrlStyle::Password).build())
    };
    let (clave, confirmacion) = (secreto(R_CLAVE), secreto(R_CONFIRMAR));
    let crear = botones(&dialogo, &caja, R_CREAR);

    let aceptado = Rc::new(RefCell::new(None));
    let (a, motor, existentes, t) = (aceptado.clone(), motor.clone(), existentes.to_vec(), titulo.clone());
    crear.on_click(move |_| {
        let nuevo = UsuarioNuevo {
            nombre: nombre.get_value().trim().to_owned(),
            host: host.map(|h| h.get_value().trim().to_owned()),
            clave: Zeroizing::new(clave.get_value()),
            confirmacion: Zeroizing::new(confirmacion.get_value()),
        };
        let error =
            permisos::validar_usuario_nuevo(&motor, &nuevo.nombre, nuevo.host.as_deref(), &nuevo.clave, &nuevo.confirmacion, &existentes);
        match error {
            Some((error, campo)) => {
                let control: &dyn WxWidget = match (campo, &host) {
                    (CampoUsuario::Host, Some(host)) => host,
                    (CampoUsuario::Clave, _) => &clave,
                    (CampoUsuario::Confirmacion, _) => &confirmacion,
                    _ => &nombre,
                };
                rechazar(&dialogo, &t, &error, control);
            }
            None => {
                a.replace(Some(nuevo));
                dialogo.end_modal(ID_OK);
            }
        }
    });
    nombre.set_focus();
    mostrar(&dialogo, caja);
    // Lo escrito no queda en los controles.
    clave.change_value("");
    confirmacion.change_value("");
    dialogo.destroy();
    aceptado.take()
}
