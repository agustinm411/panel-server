//! Sección «Bases de datos»: los motores del servidor (MySQL/MariaDB y
//! PostgreSQL), sus bases, tablas, estructura, filas y privilegios.
//!
//! Es una sola sección con cinco niveles y una ruta de migas: bases →
//! tablas → estructura, filas o privilegios. Cada nivel es un panel; se ve
//! uno por vez y las acciones del menú son las del nivel que se ve.
//!
//! Todo lo que se le pide a un motor va como root, y lo decide
//! `remoto::operaciones::bd`. Si el motor pide la contraseña de su root,
//! se la pide una vez y queda en memoria mientras dure la conexión.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use nucleo::bd::{Base, Columna, Motor, Tabla, Usuario, bases as textos};
use remoto::conexion::Conexion;
use remoto::operaciones::ErrorOperacion;
use remoto::operaciones::bd::{Acceso, ErrorMotor, Etapa, Lectura};
use remoto::tareas::Tarea;
use wxdragon::keycode::{WXK_BACK, WXK_DELETE, WXK_INSERT};
use wxdragon::prelude::*;
use zeroize::Zeroizing;

use crate::panel_tarea::{self, PanelTarea};
use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};
use crate::{dialogos, estilo, teclas};

mod bases;
mod filas;
mod privilegios;
mod tablas;
#[cfg(test)]
mod tests;

pub const NOMBRE: &str = "Bases de datos";

const GRUPO: &str = "bd";
/// Cuántas filas de una tabla se agregan a la lista por vez.
pub const TRAMO: usize = 200;

pub const OCUPADO: &str = "Hay una operación de bases de datos en curso.";
pub const SIN_BASE: &str = "Seleccione una base de datos de la lista.";
pub const SIN_TABLA: &str = "Seleccione una tabla de la lista.";
pub const SIN_COLUMNA: &str = "Seleccione una columna de la lista.";
pub const SIN_FILA: &str = "Seleccione una fila de la lista.";
pub const SIN_USUARIO: &str = "Elija un usuario para ver y cambiar sus privilegios.";

/// Los niveles de la sección.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nivel {
    Bases,
    Tablas,
    Estructura,
    Filas,
    Privilegios,
}

pub const NIVELES: [Nivel; 5] = [Nivel::Bases, Nivel::Tablas, Nivel::Estructura, Nivel::Filas, Nivel::Privilegios];

/// El nivel al que se sube desde `nivel`.
pub fn superior(nivel: Nivel) -> Option<Nivel> {
    match nivel {
        Nivel::Bases => None,
        Nivel::Tablas => Some(Nivel::Bases),
        Nivel::Estructura | Nivel::Filas | Nivel::Privilegios => Some(Nivel::Tablas),
    }
}

/// El título del nivel. `bd` y `tabla` son la base y la tabla (como se la
/// nombra) en las que se está.
pub fn titulo(nivel: Nivel, bd: &str, tabla: &str) -> String {
    match nivel {
        Nivel::Bases => NOMBRE.to_owned(),
        Nivel::Tablas => format!("Base de datos «{bd}»"),
        Nivel::Estructura => format!("Estructura de «{tabla}»"),
        Nivel::Filas => format!("Filas de «{tabla}»"),
        Nivel::Privilegios => format!("Privilegios sobre «{bd}»"),
    }
}

/// La ruta hasta el nivel: cada paso con el nivel al que lleva; el último,
/// que es donde se está, no lleva a ninguno.
pub fn migas(nivel: Nivel, bd: &str, tabla: &str) -> Vec<(String, Option<Nivel>)> {
    let mut ruta = vec![(NOMBRE.to_owned(), Some(Nivel::Bases))];
    if nivel != Nivel::Bases {
        ruta.push((bd.to_owned(), Some(Nivel::Tablas)));
    }
    match nivel {
        Nivel::Estructura => ruta.push((format!("Estructura de {tabla}"), None)),
        Nivel::Filas => ruta.push((format!("Filas de {tabla}"), None)),
        Nivel::Privilegios => ruta.push(("Privilegios".to_owned(), None)),
        Nivel::Bases | Nivel::Tablas => {}
    }
    if let Some(ultimo) = ruta.last_mut() {
        ultimo.1 = None;
    }
    ruta
}

/// Lo que se puede pedir en la sección.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pedido {
    Subir,
    Actualizar,
    IniciarServicio,
    CrearBase,
    AbrirBase,
    EliminarBase,
    Exportar,
    Importar,
    CrearTabla,
    Estructura,
    Filas,
    EliminarTabla,
    Privilegios,
    AgregarColumna,
    ModificarColumna,
    EliminarColumna,
    RenombrarTabla,
    AgregarFila,
    EditarFila,
    EliminarFila,
    MostrarMas,
    CrearUsuario,
    MarcarTodos,
    DesmarcarTodos,
    AplicarPrivilegios,
}

/// El nombre de lo que se pide: el del menú y el título de sus diálogos.
pub fn etiqueta(pedido: Pedido) -> &'static str {
    match pedido {
        Pedido::Subir => "Subir un nivel",
        Pedido::Actualizar => "Actualizar",
        Pedido::IniciarServicio => "Iniciar servicio",
        Pedido::CrearBase => "Crear base de datos…",
        Pedido::AbrirBase => "Abrir base de datos",
        Pedido::EliminarBase => "Eliminar base de datos",
        Pedido::Exportar => "Exportar base de datos…",
        Pedido::Importar => "Importar base de datos…",
        Pedido::CrearTabla => "Crear tabla…",
        Pedido::Estructura => "Estructura",
        Pedido::Filas => "Ver y editar filas",
        Pedido::EliminarTabla => "Eliminar tabla",
        Pedido::Privilegios => "Privilegios de la base…",
        Pedido::AgregarColumna => "Agregar columna…",
        Pedido::ModificarColumna => "Modificar columna…",
        Pedido::EliminarColumna => "Eliminar columna",
        Pedido::RenombrarTabla => "Renombrar tabla…",
        Pedido::AgregarFila => "Agregar fila…",
        Pedido::EditarFila => "Editar fila…",
        Pedido::EliminarFila => "Eliminar fila",
        Pedido::MostrarMas => "Mostrar más",
        Pedido::CrearUsuario => "Crear usuario…",
        Pedido::MarcarTodos => "Marcar todos",
        Pedido::DesmarcarTodos => "Desmarcar todos",
        Pedido::AplicarPrivilegios => "Aplicar cambios",
    }
}

/// El título de los diálogos de un pedido: su etiqueta sin los puntos.
pub fn titulo_pedido(pedido: Pedido) -> &'static str {
    etiqueta(pedido).trim_end_matches('…')
}

/// Un botón de un nivel: lo que pide, su rótulo con tecla de acceso y la
/// tecla que lo pide desde la lista.
pub type Boton = (Pedido, &'static str, Option<&'static str>);

const BOTONES_BASES: &[Boton] = &[
    (Pedido::CrearBase, "C&rear base de datos…", None),
    (Pedido::AbrirBase, "Abr&ir base de datos", Some("Intro")),
    (Pedido::EliminarBase, "&Eliminar base de datos", Some("Supr")),
    (Pedido::Exportar, "Ex&portar base de datos…", None),
    (Pedido::Importar, "Impor&tar base de datos…", None),
    (Pedido::Actualizar, "Act&ualizar", None),
];
const BOTONES_TABLAS: &[Boton] = &[
    (Pedido::CrearTabla, "C&rear tabla…", None),
    (Pedido::Estructura, "&Estructura", None),
    (Pedido::Filas, "&Ver y editar filas", Some("Intro")),
    (Pedido::EliminarTabla, "Eli&minar tabla", Some("Supr")),
    (Pedido::Privilegios, "&Privilegios de la base…", None),
    (Pedido::Actualizar, "Act&ualizar", None),
];
const BOTONES_ESTRUCTURA: &[Boton] = &[
    (Pedido::AgregarColumna, "A&gregar columna…", Some("Insert")),
    (Pedido::ModificarColumna, "Mo&dificar columna…", Some("Intro")),
    (Pedido::EliminarColumna, "&Eliminar columna", Some("Supr")),
    (Pedido::RenombrarTabla, "&Renombrar tabla…", None),
    (Pedido::Actualizar, "Act&ualizar", None),
];
const BOTONES_FILAS: &[Boton] = &[
    (Pedido::AgregarFila, "A&gregar fila…", Some("Insert")),
    (Pedido::EditarFila, "&Editar fila…", Some("Intro")),
    (Pedido::EliminarFila, "El&iminar fila", Some("Supr")),
    (Pedido::Actualizar, "Act&ualizar", None),
];
const BOTONES_PRIVILEGIOS: &[Boton] = &[
    (Pedido::CrearUsuario, "C&rear usuario…", None),
    (Pedido::MarcarTodos, "&Marcar todos", None),
    (Pedido::DesmarcarTodos, "&Desmarcar todos", None),
    (Pedido::AplicarPrivilegios, "Aplicar cam&bios", None),
    (Pedido::Actualizar, "Actuali&zar", None),
];

/// El botón del aviso, según lo que falte para ver las bases.
const R_INICIAR: &str = "Iniciar ser&vicio";
const R_VER: &str = "&Ver bases de datos";
const R_MOTOR: &str = "&Motor de base de datos:";
const R_BASES: &str = "&Bases de datos:";
const R_TABLAS: &str = "&Tablas:";
const R_COLUMNAS: &str = "Colu&mnas:";
const R_FILAS: &str = "&Filas:";
const R_MAS: &str = "Mostrar &más";
const R_USUARIOS: &str = "&Usuarios del motor:";
const R_PRIVILEGIOS: &str = "&Privilegios:";

pub fn botones(nivel: Nivel) -> &'static [Boton] {
    match nivel {
        Nivel::Bases => BOTONES_BASES,
        Nivel::Tablas => BOTONES_TABLAS,
        Nivel::Estructura => BOTONES_ESTRUCTURA,
        Nivel::Filas => BOTONES_FILAS,
        Nivel::Privilegios => BOTONES_PRIVILEGIOS,
    }
}

/// Los rótulos con tecla de acceso que se ven en un nivel.
pub fn rotulos(nivel: Nivel) -> Vec<&'static str> {
    let mut rotulos: Vec<&str> = botones(nivel).iter().map(|(_, rotulo, _)| *rotulo).collect();
    match nivel {
        Nivel::Bases => rotulos.extend([R_MOTOR, R_BASES, panel_tarea::R_SALIDA, panel_tarea::R_CANCELAR]),
        Nivel::Tablas => rotulos.push(R_TABLAS),
        Nivel::Estructura => rotulos.push(R_COLUMNAS),
        Nivel::Filas => rotulos.extend([R_FILAS, R_MAS]),
        Nivel::Privilegios => rotulos.extend([R_USUARIOS, R_PRIVILEGIOS]),
    }
    rotulos
}

/// Las acciones del menú en un nivel: (pedido, atajo de la ventana, tecla
/// que vale en la lista).
pub fn acciones_de(nivel: Nivel) -> Vec<(Pedido, Option<&'static str>, Option<&'static str>)> {
    let mut acciones: Vec<_> = botones(nivel)
        .iter()
        .map(|(pedido, _, tecla)| (*pedido, (*pedido == Pedido::Actualizar).then_some("F5"), *tecla))
        .collect();
    if nivel == Nivel::Filas {
        acciones.push((Pedido::MostrarMas, None, None));
    }
    if superior(nivel).is_some() {
        acciones.push((Pedido::Subir, None, Some("Retroceso")));
    }
    acciones
}

/// Lo que dice el panel de la operación mientras se importa.
pub fn detalle_importar(etapa: Etapa, porcentaje: u8) -> String {
    match etapa {
        Etapa::Revisando => format!("Revisando el archivo… {porcentaje} %"),
        Etapa::Creando => "Creando la base de datos…".to_owned(),
        Etapa::Importando => format!("Importando… {porcentaje} %"),
    }
}

/// Lo que dice el panel de la operación mientras se exporta.
pub fn detalle_exportar(bytes: u64) -> String {
    format!("{} exportados", textos::texto_tamano(bytes))
}

pub fn texto_agregadas(nuevas: usize, mostradas: usize, total: usize) -> String {
    format!("Se agregaron {nuevas} filas. Se muestran {mostradas} de {total}.")
}

/// El texto de una casilla de privilegio.
pub fn rotulo_privilegio(nombre: &str, descripcion: &str) -> String {
    format!("{nombre}: {descripcion}")
}

/// El trabajo que se le pide a un motor.
type Trabajo<T> = Arc<dyn Fn(&Conexion, &Acceso) -> Result<T, ErrorMotor> + Send + Sync>;

/// Lo que se hace con lo que el motor devolvió.
type AlTerminar<T> = Box<dyn FnOnce(&Rc<Bd>, T)>;

type AlFallar = Box<dyn FnOnce(&Rc<Bd>)>;

/// Los motores recién hallados, con la contraseña que ya se había dado
/// para cada uno, y la posición del que estaba elegido (o el primero).
pub fn fundir(antes: &[Acceso], hallados: Vec<Motor>, elegido: Option<usize>) -> (Vec<Acceso>, Option<usize>) {
    let mismo = |a: &Motor, b: &Motor| a.clase == b.clase && a.cliente == b.cliente;
    let era = elegido.and_then(|i| antes.get(i)).map(|acceso| acceso.motor.clone());
    let accesos: Vec<Acceso> = hallados
        .into_iter()
        .map(|motor| {
            let clave = antes.iter().find(|acceso| mismo(&acceso.motor, &motor)).and_then(|acceso| acceso.clave.clone());
            Acceso { motor, clave }
        })
        .collect();
    let elegido = (!accesos.is_empty())
        .then(|| era.and_then(|era| accesos.iter().position(|acceso| mismo(&acceso.motor, &era))).unwrap_or(0));
    (accesos, elegido)
}

/// El motor no contesta: se detuvo después de haberlo hallado en marcha.
pub fn sin_servicio(error: &ErrorMotor) -> bool {
    matches!(error, ErrorMotor::Bd(mensaje) if mensaje.starts_with(nucleo::bd::SIN_SERVICIO))
}

/// Dónde está en la lista la tabla que tiene que quedar elegida. En
/// PostgreSQL puede haber dos con el mismo nombre en esquemas distintos.
pub fn posicion_tabla(tablas: &[Tabla], esquema: Option<&str>, nombre: &str) -> Option<usize> {
    tablas.iter().position(|tabla| tabla.nombre == nombre && esquema.is_none_or(|esquema| tabla.esquema == esquema))
}

/// Lo que falta para poder trabajar con las bases del motor elegido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Falta {
    Nada,
    /// No hay ningún motor instalado.
    Motor,
    /// El servicio está detenido.
    Servicio,
    /// Hay que pedir la contraseña de sudo.
    Root,
}

/// El rótulo del botón que resuelve lo que falta, si hay cómo.
pub fn rotulo_falta(falta: Falta) -> Option<&'static str> {
    match falta {
        Falta::Nada | Falta::Motor => None,
        Falta::Servicio => Some(R_INICIAR),
        Falta::Root => Some(R_VER),
    }
}

/// Si el botón de un pedido del primer nivel se puede usar. Actualizar
/// siempre: vuelve a buscar los motores.
pub fn disponible(pedido: Pedido, hay_motor: bool, falta: Falta) -> bool {
    pedido == Pedido::Actualizar || (hay_motor && falta == Falta::Nada)
}

/// Los controles de un nivel con lista.
struct Vista {
    panel: Panel,
    lista: ListCtrl,
    leyenda: StaticText,
}

struct Bd {
    contexto: Contexto,
    panel: Panel,
    /// Los botones de la ruta: «Bases de datos» y la base abierta.
    miga_bases: Button,
    miga_bd: Button,
    titulo: StaticText,
    nivel: Cell<Nivel>,
    /// Los motores del servidor, con la contraseña de su root si la pidieron.
    accesos: RefCell<Vec<Acceso>>,
    /// Ya se buscaron los motores en esta máquina.
    detectado: Cell<bool>,
    /// Lo que hay que deshacer si el pedido en curso no sale bien.
    al_fallar: RefCell<Option<AlFallar>>,
    /// Hay un pedido al servidor sin contestar: no se empieza otro.
    ocupado: Cell<bool>,
    /// La base y la tabla en las que se está.
    bd: RefCell<Option<String>>,
    tabla: RefCell<Option<Tabla>>,

    // --- Bases ---
    motor: Choice,
    /// El motor con el que se está trabajando, para volver a él.
    motor_actual: Cell<Option<u32>>,
    /// Qué falta para ver las bases, y el botón que lo resuelve.
    falta: Cell<Falta>,
    aviso: StaticText,
    resolver: Button,
    botones_bases: Vec<(Pedido, Button)>,
    v_bases: Vista,
    bases: RefCell<Vec<Base>>,
    panel_tarea: PanelTarea,
    siguiendo: RefCell<Option<Arc<Tarea>>>,
    // --- Tablas ---
    v_tablas: Vista,
    tablas: RefCell<Vec<Tabla>>,
    // --- Estructura ---
    v_columnas: Vista,
    columnas: RefCell<Vec<Columna>>,
    // --- Filas ---
    v_filas: Vista,
    nota_binarias: StaticText,
    mas: Button,
    lectura: RefCell<Option<Arc<Lectura>>>,
    mostradas: Cell<usize>,
    // --- Privilegios ---
    p_privilegios: Panel,
    lista_usuarios: ListBox,
    casillas: CheckListBox,
    nota_privilegios: StaticText,
    usuarios: RefCell<Vec<Usuario>>,
    /// El usuario elegido y los privilegios que tiene en el servidor.
    usuario: Cell<Option<usize>>,
    originales: RefCell<BTreeSet<String>>,
}

/// La fila elegida de una lista.
fn elegida(lista: &ListCtrl) -> Option<usize> {
    usize::try_from(lista.get_first_selected_item()).ok()
}

/// Elige la fila `indice` y la deja a la vista.
fn elegir(lista: &ListCtrl, indice: usize) {
    if (indice as i32) < lista.get_item_count() {
        let estado = ListItemState::Selected | ListItemState::Focused;
        lista.set_item_state(indice as i64, estado, estado);
        lista.ensure_visible(indice as i64);
    }
}

/// Agrega `filas` al final de la lista.
fn agregar(lista: &ListCtrl, filas: impl Iterator<Item = Vec<String>>) {
    let desde = lista.get_item_count() as i64;
    for (i, celdas) in filas.enumerate() {
        let fila = desde + i as i64;
        lista.insert_item(fila, celdas.first().map_or("", String::as_str), None);
        for (columna, celda) in celdas.iter().enumerate().skip(1) {
            lista.set_item_text_by_column(fila, columna as i32, celda);
        }
    }
}

/// Un texto que va a un rótulo, donde «&» marcaría una tecla de acceso.
fn literal(texto: &str) -> String {
    texto.replace('&', "&&")
}

impl Bd {
    fn anunciar(&self, texto: &str) {
        if !texto.is_empty() {
            self.contexto.anunciador.anunciar(texto);
        }
    }

    fn mensaje(&self, pedido: Pedido, texto: &str) {
        dialogos::mensaje(&self.contexto.marco, titulo_pedido(pedido), texto);
    }

    fn vista(&self, nivel: Nivel) -> Option<&Vista> {
        match nivel {
            Nivel::Bases => Some(&self.v_bases),
            Nivel::Tablas => Some(&self.v_tablas),
            Nivel::Estructura => Some(&self.v_columnas),
            Nivel::Filas => Some(&self.v_filas),
            Nivel::Privilegios => None,
        }
    }

    fn panel_de(&self, nivel: Nivel) -> Panel {
        self.vista(nivel).map_or(self.p_privilegios, |vista| vista.panel)
    }

    /// El acceso al motor elegido.
    fn acceso(&self) -> Option<Acceso> {
        let indice = self.motor.get_selection()? as usize;
        self.accesos.borrow().get(indice).cloned()
    }

    fn nombre_bd(&self) -> String {
        self.bd.borrow().clone().unwrap_or_default()
    }

    /// Cómo se nombra la tabla en la que se está.
    fn etiqueta_tabla(&self) -> String {
        match (self.acceso(), self.tabla.borrow().as_ref()) {
            (Some(acceso), Some(tabla)) => acceso.motor.etiqueta_tabla(tabla),
            (None, Some(tabla)) => tabla.nombre.clone(),
            _ => String::new(),
        }
    }

    fn titulo_actual(&self) -> String {
        titulo(self.nivel.get(), &self.nombre_bd(), &self.etiqueta_tabla())
    }

    // --- Niveles -------------------------------------------------------------

    /// Muestra el panel del nivel, con su ruta y sus acciones. No carga nada.
    fn mostrar_nivel(self: &Rc<Self>, nivel: Nivel) {
        self.nivel.set(nivel);
        for otro in NIVELES {
            if otro != nivel {
                self.panel_de(otro).show(false);
            }
        }
        self.panel_de(nivel).show(true);
        self.poner_ruta();
        self.contexto.poner_acciones(NOMBRE, self.acciones(nivel), rotulos(nivel), &[]);
    }

    /// Pone la ruta de migas y el título del nivel en el que se está.
    fn poner_ruta(&self) {
        let nivel = self.nivel.get();
        let ruta = migas(nivel, &self.nombre_bd(), &self.etiqueta_tabla());
        let lleva_a = |destino: Nivel| ruta.iter().find(|(_, a)| *a == Some(destino)).map(|(texto, _)| texto.clone());
        for (boton, destino) in [(&self.miga_bases, Nivel::Bases), (&self.miga_bd, Nivel::Tablas)] {
            match lleva_a(destino) {
                Some(texto) => {
                    boton.set_label(&literal(&texto));
                    boton.show(true);
                }
                None => boton.show(false),
            }
        }
        self.titulo.set_label(&literal(&self.titulo_actual()));
        self.panel.layout();
    }

    fn acciones(self: &Rc<Self>, nivel: Nivel) -> Vec<Accion> {
        acciones_de(nivel)
            .into_iter()
            .map(|(pedido, atajo, tecla_local)| {
                let yo = self.clone();
                Accion { etiqueta: etiqueta(pedido), atajo, tecla_local, inicia_grupo: false, ejecutar: Rc::new(move || yo.pedir(pedido)) }
            })
            .collect()
    }

    /// Lleva el foco a la lista del nivel.
    fn enfocar(&self) -> bool {
        match self.vista(self.nivel.get()) {
            Some(vista) => vista.lista.set_focus(),
            None => self.lista_usuarios.set_focus(),
        }
        true
    }

    /// Marca si hay un pedido al servidor sin contestar. Mientras lo hay no
    /// se cambia de motor ni de nivel: lo que vuelva es para lo que se ve.
    /// Los controles no se deshabilitan, para no sacarles el foco.
    fn ocupar(&self, ocupado: bool) {
        self.ocupado.set(ocupado);
    }

    /// Cambió la lista de motores. Con un pedido en curso se la deja como
    /// estaba.
    fn al_cambiar_motor(self: &Rc<Self>) {
        if self.ocupado.get() {
            if let Some(anterior) = self.motor_actual.get() {
                self.motor.set_selection(anterior);
            }
            return self.anunciar(OCUPADO);
        }
        self.elegir_motor();
    }

    /// Deja el nivel sin nada de lo que mostraba: si su carga falla, no
    /// queda a la vista (ni se puede cambiar) lo de otra base u otra tabla.
    fn vaciar(&self, nivel: Nivel) {
        match nivel {
            Nivel::Bases => self.poner_bases(Vec::new(), None, false),
            Nivel::Tablas => self.poner_tablas(Vec::new(), None),
            Nivel::Estructura => self.poner_columnas(Vec::new(), None),
            Nivel::Filas => {
                self.lectura.replace(None);
                self.mostradas.set(0);
                self.v_filas.lista.clear_all();
                self.nota_binarias.show(false);
                self.mas.show(false);
                self.v_filas.panel.layout();
            }
            Nivel::Privilegios => self.poner_usuarios(Vec::new()),
        }
        if let Some(vista) = self.vista(nivel) {
            vista.leyenda.set_label("");
        }
    }

    /// Pasa a `nivel` y lo carga.
    fn ir(self: &Rc<Self>, nivel: Nivel) {
        self.vaciar(nivel);
        self.mostrar_nivel(nivel);
        if self.panel.is_shown() {
            self.enfocar();
        }
        self.cargar(&format!("{}.", self.titulo_actual()));
    }

    /// Sube un nivel. Devuelve si había adónde.
    fn subir(self: &Rc<Self>) -> bool {
        let Some(destino) = superior(self.nivel.get()) else {
            return false;
        };
        self.ir_a(destino);
        true
    }

    /// Pasa a un nivel superior, si se acepta dejar lo que haya sin aplicar.
    fn ir_a(self: &Rc<Self>, destino: Nivel) {
        if self.ocupado.get() {
            return self.anunciar(OCUPADO);
        }
        if destino != self.nivel.get() && self.puede_salir() {
            self.ir(destino);
        }
    }

    /// Lee del servidor lo que muestra el nivel en el que se está.
    fn cargar(self: &Rc<Self>, aviso: &str) {
        match self.nivel.get() {
            Nivel::Bases => self.cargar_bases(aviso, None),
            Nivel::Tablas => self.cargar_tablas(aviso, None),
            Nivel::Estructura => self.cargar_columnas(aviso, None),
            Nivel::Filas => self.cargar_filas(aviso, None),
            Nivel::Privilegios => self.cargar_usuarios(aviso, None),
        }
    }

    /// Si se puede dejar el nivel: en privilegios, con cambios sin aplicar
    /// se pregunta.
    fn puede_salir(&self) -> bool {
        self.nivel.get() != Nivel::Privilegios || self.descartar_pendientes()
    }

    // --- Pedidos al motor --------------------------------------------------------

    /// Corre `trabajo` con el motor elegido, como root, y entrega lo que
    /// devuelva. Si el motor pide su contraseña, se la pide y se repite.
    /// Los errores se muestran aquí.
    fn con_motor<T: Send + 'static>(
        self: &Rc<Self>,
        pedido: Pedido,
        trabajo: impl Fn(&Conexion, &Acceso) -> Result<T, ErrorMotor> + Send + Sync + 'static,
        al_terminar: impl FnOnce(&Rc<Self>, T) + 'static,
    ) {
        self.intentar(pedido, Arc::new(trabajo), Box::new(al_terminar));
    }

    fn intentar<T: Send + 'static>(
        self: &Rc<Self>,
        pedido: Pedido,
        trabajo: Trabajo<T>,
        al_terminar: AlTerminar<T>,
    ) {
        let Some(acceso) = self.acceso() else {
            self.fallar(self.al_fallar.take());
            return self.mensaje(pedido, textos::SIN_MOTORES);
        };
        let indice = self.motor.get_selection().unwrap_or_default() as usize;
        let con_clave = acceso.clave.is_some();
        let nombre = acceso.motor.nombre.clone();
        self.ocupar(true);
        let (yo, repetir) = (self.clone(), trabajo.clone());
        self.contexto.sesion.operar_como_root(
            // La falta de root sale como error de la operación, que es lo
            // que hace que se pida elevar; lo demás es asunto del motor.
            move |conexion| match trabajo(conexion, &acceso) {
                Err(ErrorMotor::Operacion(error @ ErrorOperacion::Remoto(_))) => Err(error),
                otro => Ok(otro),
            },
            move |resultado| {
                yo.ocupar(false);
                let titulo = titulo_pedido(pedido);
                let marco = &yo.contexto.marco;
                let al_fallar = yo.al_fallar.take();
                match resultado {
                    // No se quiso elevar: no se hace nada.
                    None => yo.fallar(al_fallar),
                    Some(Err(error)) => {
                        yo.fallar(al_fallar);
                        yo.contexto.sesion.mostrar_fallo(titulo, &error)
                    }
                    Some(Ok(Ok(valor))) => al_terminar(&yo, valor),
                    Some(Ok(Err(ErrorMotor::Clave))) => {
                        let motor = yo.accesos.borrow().get(indice).map(|a| a.motor.clone());
                        let Some(motor) = motor else {
                            return yo.fallar(al_fallar);
                        };
                        let texto = textos::pedido_clave(&motor, con_clave);
                        match dialogos::pedir_clave(marco, &textos::titulo_clave(&motor), &texto) {
                            Some(clave) => {
                                if let Some(acceso) = yo.accesos.borrow_mut().get_mut(indice) {
                                    acceso.clave = Some(Zeroizing::new(clave));
                                }
                                yo.al_fallar.replace(al_fallar);
                                yo.intentar(pedido, repetir, al_terminar);
                            }
                            None => {
                                yo.fallar(al_fallar);
                                // La que se tenía no servía: no se guarda.
                                if let Some(acceso) = yo.accesos.borrow_mut().get_mut(indice) {
                                    acceso.clave = None;
                                }
                                yo.anunciar(&format!("No se pudo acceder a {nombre}."));
                            }
                        }
                    }
                    Some(Ok(Err(error))) if sin_servicio(&error) => {
                        yo.fallar(al_fallar);
                        // El motor se detuvo después de hallarlo en
                        // marcha: se anota, y desde la lista de bases se
                        // ofrece iniciarlo.
                        if let Some(acceso) = yo.accesos.borrow_mut().get_mut(indice) {
                            acceso.motor.activo = false;
                        }
                        yo.rehacer_motores(Some(indice));
                        if yo.nivel.get() == Nivel::Bases { yo.elegir_motor() } else { yo.ir(Nivel::Bases) }
                    }
                    Some(Ok(Err(ErrorMotor::Operacion(error)))) => {
                        yo.fallar(al_fallar);
                        let ya_no_esta = matches!(error, ErrorOperacion::NoExiste(_));
                        yo.contexto.sesion.mostrar_fallo(titulo, &error);
                        if ya_no_esta {
                            // Lo que se muestra ya no es lo que hay.
                            yo.al_no_existir();
                        }
                    }
                    Some(Ok(Err(otro))) => {
                        yo.fallar(al_fallar);
                        dialogos::error(marco, titulo, &otro.to_string())
                    }
                }
            },
        );
    }

    fn fallar(self: &Rc<Self>, al_fallar: Option<AlFallar>) {
        if let Some(deshacer) = al_fallar {
            deshacer(self);
        }
    }

    /// Vuelve a escribir la lista de motores, que dice cuáles corren, y
    /// deja elegido el de esa posición.
    fn rehacer_motores(&self, elegido: Option<usize>) {
        let etiquetas: Vec<String> = self.accesos.borrow().iter().map(|acceso| acceso.motor.etiqueta()).collect();
        self.motor.clear();
        for etiqueta in &etiquetas {
            self.motor.append(etiqueta);
        }
        let elegido = elegido.map(|indice| indice as u32);
        if let Some(indice) = elegido {
            self.motor.set_selection(indice);
        }
        self.motor_actual.set(elegido);
    }

    /// Aquello sobre lo que se pidió algo ya no está: se vuelve a leer, y
    /// si lo que falta es la tabla o la base, desde el nivel de arriba.
    fn al_no_existir(self: &Rc<Self>) {
        match self.nivel.get() {
            Nivel::Estructura | Nivel::Filas => self.ir(Nivel::Tablas),
            _ => self.cargar(""),
        }
    }

    // --- Pedidos del usuario -------------------------------------------------------

    fn pedir(self: &Rc<Self>, pedido: Pedido) {
        if self.ocupado.get() {
            return self.anunciar(OCUPADO);
        }
        if !acciones_de(self.nivel.get()).iter().any(|(otro, _, _)| *otro == pedido) {
            return;
        }
        match pedido {
            Pedido::Subir => {
                self.subir();
            }
            // En la lista de bases, de paso se vuelven a buscar los
            // motores: puede haberse instalado o detenido alguno.
            Pedido::Actualizar if self.nivel.get() == Nivel::Bases => self.volver_a_detectar(),
            Pedido::Actualizar => {
                if self.puede_salir() {
                    self.cargar("");
                }
            }
            // No está en el menú: lo pide el botón del aviso.
            Pedido::IniciarServicio => self.iniciar_servicio(),
            Pedido::CrearBase => self.crear_base(),
            Pedido::AbrirBase => self.abrir_base(),
            Pedido::EliminarBase => self.eliminar_base(),
            Pedido::Exportar => self.exportar(),
            Pedido::Importar => self.importar(),
            Pedido::CrearTabla => self.crear_tabla(),
            Pedido::Estructura => self.abrir_tabla(pedido, Nivel::Estructura),
            Pedido::Filas => self.abrir_tabla(pedido, Nivel::Filas),
            Pedido::EliminarTabla => self.eliminar_tabla(),
            Pedido::Privilegios => {
                self.tabla.replace(None);
                self.ir(Nivel::Privilegios);
            }
            Pedido::AgregarColumna => self.agregar_columna(),
            Pedido::ModificarColumna => self.modificar_columna(),
            Pedido::EliminarColumna => self.eliminar_columna(),
            Pedido::RenombrarTabla => self.renombrar_tabla(),
            Pedido::AgregarFila => self.agregar_fila(),
            Pedido::EditarFila => self.editar_fila(),
            Pedido::EliminarFila => self.eliminar_fila(),
            Pedido::MostrarMas => self.mostrar_mas(),
            Pedido::CrearUsuario => self.crear_usuario(),
            Pedido::MarcarTodos => self.marcar_todos(true),
            Pedido::DesmarcarTodos => self.marcar_todos(false),
            Pedido::AplicarPrivilegios => self.aplicar_privilegios(),
        }
    }

    /// La sesión cambió: sin conexión se olvidan las contraseñas, y en
    /// otra máquina (otro contenedor) los motores son otros.
    fn al_cambiar_sesion(self: &Rc<Self>, otra_maquina: bool) {
        if !self.contexto.sesion.resumen().activa {
            for acceso in self.accesos.borrow_mut().iter_mut() {
                acceso.clave = None;
            }
        }
        if otra_maquina {
            self.olvidar();
            if self.panel.is_shown() {
                self.al_mostrar();
            }
        }
    }

    /// Vuelve al principio, sin motores: hay que buscarlos de nuevo.
    fn olvidar(self: &Rc<Self>) {
        self.accesos.borrow_mut().clear();
        self.detectado.set(false);
        self.motor.clear();
        self.motor_actual.set(None);
        self.poner_falta(Falta::Nada, "");
        self.bd.replace(None);
        self.tabla.replace(None);
        self.poner_bases(Vec::new(), None, false);
        self.usuario.set(None);
        self.originales.borrow_mut().clear();
        self.mostrar_nivel(Nivel::Bases);
    }
}

/// Arma un nivel con lista: la botonera, el rótulo con la leyenda y la
/// lista. Devuelve también la caja, para lo que el nivel agregue.
fn nivel_con_lista(
    padre: &Panel,
    nivel: Nivel,
    rotulo: &str,
    columnas: &[(&str, i32)],
    antes: impl FnOnce(&Panel, &BoxSizer),
) -> (Vista, BoxSizer, Vec<(Pedido, Button)>) {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    antes(&panel, &caja);
    let (fila, creados) = botonera(&panel, nivel);
    caja.add_sizer(&fila, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
    // El rótulo se crea justo antes que la lista: de ahí sale su nombre.
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let rotulo = StaticText::builder(&panel).with_label(rotulo).build();
    let lista = ListCtrl::builder(&panel).with_style(ListCtrlStyle::Report | ListCtrlStyle::SingleSel).build();
    let leyenda = StaticText::builder(&panel).with_label("").build();
    fila.add(&rotulo, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&leyenda, 1, SizerFlag::empty(), 0);
    for (i, (columna, ancho)) in columnas.iter().enumerate() {
        lista.insert_column(i as i64, columna, ListColumnFormat::Left, *ancho);
    }
    caja.add_sizer(&fila, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
    caja.add(&lista, 3, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
    (Vista { panel, lista, leyenda }, caja, creados)
}

/// Los botones de un nivel. Pasan al renglón siguiente cuando no entran.
fn botonera(panel: &Panel, nivel: Nivel) -> (WrapSizer, Vec<(Pedido, Button)>) {
    let fila = WrapSizer::builder(Orientation::Horizontal).with_flags(WrapSizerFlag::RemoveLeadingSpaces).build();
    let creados = botones(nivel)
        .iter()
        .map(|(pedido, rotulo, _)| {
            let boton = Button::builder(panel).with_label(rotulo).build();
            fila.add(&boton, 0, SizerFlag::Right | SizerFlag::Bottom, estilo::SEPARACION / 2);
            (*pedido, boton)
        })
        .collect();
    (fila, creados)
}

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();

    // --- La ruta ----------------------------------------------------------------
    let ruta = BoxSizer::builder(Orientation::Horizontal).build();
    let miga_bases = Button::builder(&panel).with_label(NOMBRE).build();
    let miga_bd = Button::builder(&panel).with_label("").build();
    let titulo_nivel = StaticText::builder(&panel).with_label(NOMBRE).build();
    let centrado = SizerFlag::AlignCenterVertical | SizerFlag::Right;
    ruta.add(&miga_bases, 0, centrado, estilo::SEPARACION);
    ruta.add(&miga_bd, 0, centrado, estilo::SEPARACION);
    ruta.add(&titulo_nivel, 1, SizerFlag::AlignCenterVertical, 0);
    caja.add_sizer(&ruta, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
    miga_bases.show(false);
    miga_bd.show(false);

    let mut todos: Vec<(Pedido, Button)> = Vec::new();

    // --- Bases ------------------------------------------------------------------
    let mut motor = None;
    let mut de_aviso = None;
    let (v_bases, caja_bases, creados) = nivel_con_lista(
        &panel,
        Nivel::Bases,
        R_BASES,
        &[("Nombre", 260), ("Codificación", 160), ("Intercalación", 220)],
        |nivel, caja| {
            let fila = BoxSizer::builder(Orientation::Horizontal).build();
            let rotulo = StaticText::builder(nivel).with_label(R_MOTOR).build();
            let lista = Choice::builder(nivel).build();
            fila.add(&rotulo, 0, centrado, estilo::SEPARACION / 2);
            fila.add(&lista, 1, SizerFlag::AlignCenterVertical, 0);
            caja.add_sizer(&fila, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
            motor = Some(lista);
            let aviso = StaticText::builder(nivel).with_label("").build();
            let resolver = Button::builder(nivel).with_label(R_INICIAR).build();
            caja.add(&aviso, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
            caja.add(&resolver, 0, SizerFlag::Bottom, estilo::SEPARACION);
            aviso.show(false);
            resolver.show(false);
            de_aviso = Some((aviso, resolver));
        },
    );
    let botones_bases = creados.clone();
    todos.extend(creados);
    let (aviso, resolver) = de_aviso.expect("el nivel de bases crea el aviso");
    let motor = motor.expect("el nivel de bases crea la lista de motores");
    let lista_bases = v_bases.lista;
    lista_bases.set_min_size(Size::new(-1, estilo::ALTO_LISTA));
    let panel_tarea = PanelTarea::nuevo(&v_bases.panel, contexto, move || lista_bases.set_focus());
    caja_bases.add(&panel_tarea.panel(), 2, SizerFlag::Expand, 0);
    v_bases.panel.set_sizer(caja_bases, true);

    // --- Tablas -----------------------------------------------------------------
    let (v_tablas, caja_tablas, creados) =
        nivel_con_lista(&panel, Nivel::Tablas, R_TABLAS, &[("Tabla", 320), ("Filas (estimación)", 160)], |_, _| {});
    todos.extend(creados);
    v_tablas.panel.set_sizer(caja_tablas, true);

    // --- Estructura -------------------------------------------------------------
    let (v_columnas, caja_columnas, creados) = nivel_con_lista(
        &panel,
        Nivel::Estructura,
        R_COLUMNAS,
        &[("Nombre", 180), ("Tipo", 160), ("Nulo", 60), ("Clave", 90), ("Predeterminado", 160), ("Extra", 160)],
        |_, _| {},
    );
    todos.extend(creados);
    v_columnas.panel.set_sizer(caja_columnas, true);

    // --- Filas ------------------------------------------------------------------
    let mut nota_binarias = None;
    let (v_filas, caja_filas, creados) = nivel_con_lista(&panel, Nivel::Filas, R_FILAS, &[], |nivel, caja| {
        let nota = StaticText::builder(nivel).with_label("").build();
        caja.add(&nota, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
        nota.show(false);
        nota_binarias = Some(nota);
    });
    todos.extend(creados);
    let nota_binarias = nota_binarias.expect("el nivel de filas crea su nota");
    let mas = Button::builder(&v_filas.panel).with_label(R_MAS).build();
    mas.show(false);
    caja_filas.add(&mas, 0, SizerFlag::empty(), 0);
    v_filas.panel.set_sizer(caja_filas, true);

    // --- Privilegios ------------------------------------------------------------
    let p_privilegios = Panel::builder(&panel).build();
    let caja_privilegios = BoxSizer::builder(Orientation::Vertical).build();
    let rotulo = StaticText::builder(&p_privilegios).with_label(R_USUARIOS).build();
    let lista_usuarios = ListBox::builder(&p_privilegios).build();
    caja_privilegios.add(&rotulo, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
    caja_privilegios.add(&lista_usuarios, 1, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
    let rotulo = StaticText::builder(&p_privilegios).with_label(R_PRIVILEGIOS).build();
    let casillas = CheckListBox::builder(&p_privilegios).build();
    caja_privilegios.add(&rotulo, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
    caja_privilegios.add(&casillas, 2, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
    let nota_privilegios = StaticText::builder(&p_privilegios).with_label("").build();
    caja_privilegios.add(&nota_privilegios, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
    let (fila, creados) = botonera(&p_privilegios, Nivel::Privilegios);
    todos.extend(creados);
    caja_privilegios.add_sizer(&fila, 0, SizerFlag::Expand, 0);
    p_privilegios.set_sizer(caja_privilegios, true);

    for nivel in [v_bases.panel, v_tablas.panel, v_columnas.panel, v_filas.panel, p_privilegios] {
        caja.add(&nivel, 1, SizerFlag::Expand, 0);
        nivel.show(false);
    }
    v_bases.panel.show(true);
    panel.set_sizer(caja, true);

    let seccion = Rc::new(Bd {
        contexto: contexto.clone(),
        panel,
        miga_bases,
        miga_bd,
        titulo: titulo_nivel,
        nivel: Cell::new(Nivel::Bases),
        accesos: RefCell::default(),
        detectado: Cell::new(false),
        al_fallar: RefCell::default(),
        ocupado: Cell::new(false),
        bd: RefCell::default(),
        tabla: RefCell::default(),
        motor,
        motor_actual: Cell::new(None),
        falta: Cell::new(Falta::Nada),
        aviso,
        resolver,
        botones_bases,
        v_bases,
        bases: RefCell::default(),
        panel_tarea,
        siguiendo: RefCell::default(),
        v_tablas,
        tablas: RefCell::default(),
        v_columnas,
        columnas: RefCell::default(),
        v_filas,
        nota_binarias,
        mas,
        lectura: RefCell::default(),
        mostradas: Cell::new(0),
        p_privilegios,
        lista_usuarios,
        casillas,
        nota_privilegios,
        usuarios: RefCell::default(),
        usuario: Cell::new(None),
        originales: RefCell::default(),
    });

    for (pedido, boton) in todos {
        let s = seccion.clone();
        boton.on_click(move |_| s.pedir(pedido));
    }
    seccion.habilitar_bases();
    let s = seccion.clone();
    seccion.resolver.on_click(move |_| s.resolver_falta());
    let s = seccion.clone();
    seccion.mas.on_click(move |_| s.pedir(Pedido::MostrarMas));
    let s = seccion.clone();
    seccion.miga_bases.on_click(move |_| s.ir_a(Nivel::Bases));
    let s = seccion.clone();
    seccion.miga_bd.on_click(move |_| s.ir_a(Nivel::Tablas));
    let s = seccion.clone();
    seccion.motor.on_selection_changed(move |_| s.al_cambiar_motor());

    // En cada lista: Intro, Supr e Insert piden lo que dice su botón, y
    // Retroceso sube un nivel.
    for nivel in NIVELES {
        let Some(vista) = seccion.vista(nivel) else {
            continue;
        };
        let de_tecla = |tecla: &str| botones(nivel).iter().find(|(_, _, t)| *t == Some(tecla)).map(|(pedido, _, _)| *pedido);
        let (con_supr, con_insert) = (de_tecla("Supr"), de_tecla("Insert"));
        if let Some(pedido) = de_tecla("Intro") {
            let s = seccion.clone();
            vista.lista.on_item_activated(move |_| s.pedir(pedido));
        }
        let s = seccion.clone();
        teclas::al_pulsar(&vista.lista, move |tecla| {
            if tecla.control || tecla.alt {
                return false;
            }
            let pedido = match tecla.codigo {
                WXK_DELETE => con_supr,
                WXK_INSERT => con_insert,
                WXK_BACK => Some(Pedido::Subir),
                _ => None,
            };
            pedido.is_some_and(|pedido| {
                s.pedir(pedido);
                true
            })
        });
    }
    let s = seccion.clone();
    teclas::al_pulsar(&seccion.lista_usuarios, move |tecla| {
        let sube = tecla.codigo == WXK_BACK && !tecla.control && !tecla.alt;
        if sube {
            s.pedir(Pedido::Subir);
        }
        sube
    });
    let s = seccion.clone();
    seccion.lista_usuarios.on_selection_changed(move |_| s.al_elegir_usuario());

    let s = seccion.clone();
    contexto.al_cambiar_tareas(move || s.revisar_tarea());
    let s = seccion.clone();
    let maquina = |contexto: &Contexto| {
        let resumen = contexto.sesion.resumen();
        (resumen.descripcion.is_some(), resumen.contenedor)
    };
    let vista = RefCell::new(maquina(contexto));
    contexto.sesion.al_cambiar(move || {
        let ahora = maquina(&s.contexto);
        let otra = *vista.borrow() != ahora;
        vista.replace(ahora);
        s.al_cambiar_sesion(otra);
    });

    let acciones = seccion.acciones(Nivel::Bases);
    let s = seccion.clone();
    let al_mostrar: Rc<dyn Fn()> = Rc::new(move || s.al_mostrar());
    let s = seccion.clone();
    let puede_salir: Rc<dyn Fn() -> bool> = Rc::new(move || s.puede_salir());
    let s = seccion.clone();
    let enfocar: Rc<dyn Fn() -> bool> = Rc::new(move || s.enfocar());

    SeccionCreada {
        panel,
        acciones,
        foco: Rc::new(seccion.v_bases.lista),
        // Solo se ve un nivel por vez: a la ventana se le dan los rótulos
        // del primero; los de cada nivel se comprueban en las pruebas.
        rotulos: rotulos(Nivel::Bases),
        otras_teclas: &[],
        al_mostrar: Some(al_mostrar),
        puede_salir: Some(puede_salir),
        enfocar: Some(enfocar),
        pruebas: pruebas(&seccion),
    }
}

/// Los pasos de la autoprueba, que corre sin conexión: cada nivel con datos
/// de ejemplo.
fn pruebas(seccion: &Rc<Bd>) -> Vec<Prueba> {
    use nucleo::bd::{Clase, Fila, Motor};

    let s = seccion.clone();
    let niveles: Prueba = Box::new(move || {
        let falla = |texto: &str| Err(format!("bases de datos: {texto}"));
        dialogos::anotados();
        // Sin motores, pedir algo lo dice.
        s.pedir(Pedido::CrearBase);
        if dialogos::anotados() != vec![("Crear base de datos".to_owned(), textos::SIN_MOTORES.to_owned())] {
            return falla("sin motores se pudo pedir crear una base");
        }
        let motor = Motor {
            clase: Clase::PostgreSql,
            cliente: "psql".to_owned(),
            activo: true,
            nombre: "PostgreSQL".to_owned(),
            version: "16.1".to_owned(),
            es_mariadb: false,
        };
        let otro = Motor { clase: Clase::MySql, cliente: "mariadb".to_owned(), nombre: "MariaDB".to_owned(), es_mariadb: true, ..motor.clone() };
        s.poner_motores(vec![motor.clone(), otro]);
        if s.motor.get_count() != 2 || s.acceso().is_none_or(|a| a.motor != motor) {
            return falla("no quedó elegido el motor de ejemplo");
        }
        // Sin motores no se puede crear nada; con uno detenido, tampoco,
        // y el aviso ofrece iniciarlo sin abrir ningún diálogo.
        let habilitados = || s.botones_bases.iter().filter(|(_, boton)| boton.is_enabled()).count();
        if habilitados() != s.botones_bases.len() || s.resolver.is_shown() {
            return falla("con un motor en marcha hay botones sin habilitar");
        }
        s.accesos.borrow_mut()[0].motor.activo = false;
        s.elegir_motor();
        if habilitados() != 1 || !s.resolver.is_shown() || s.resolver.get_label() != R_INICIAR || !s.aviso.is_shown() {
            return falla("con el servicio detenido no se ofrece iniciarlo en la pantalla");
        }
        if !dialogos::anotados().is_empty() {
            return falla("elegir un motor detenido abrió un diálogo");
        }
        s.accesos.borrow_mut()[0].motor.activo = true;
        s.poner_falta(Falta::Nada, "");
        if habilitados() != s.botones_bases.len() || s.resolver.is_shown() || s.aviso.is_shown() {
            return falla("iniciado el servicio, el aviso siguió a la vista");
        }
        let base = |nombre: &str| Base { nombre: nombre.to_owned(), codificacion: "UTF8".to_owned(), intercalacion: "es_AR.UTF-8".to_owned() };
        // Antes de que el motor conteste no se dice que no hay bases.
        s.poner_bases(Vec::new(), None, false);
        if !s.v_bases.leyenda.get_label().is_empty() {
            return falla("sin haber leído las bases se dijo que no hay ninguna");
        }
        s.poner_bases(vec![base("tienda"), base("wiki")], Some("wiki"), true);
        if s.v_bases.lista.get_item_count() != 2 || elegida(&s.v_bases.lista) != Some(1) {
            return falla("la lista de bases no muestra las dos de ejemplo con la segunda elegida");
        }
        if s.v_bases.leyenda.get_label() != "2 bases de datos." {
            return falla("la leyenda de bases no dice cuántas hay");
        }
        // Sin base elegida, abrir pide elegir una.
        s.v_bases.lista.set_item_state(1, ListItemState::empty(), ListItemState::Selected);
        s.pedir(Pedido::AbrirBase);
        if dialogos::anotados() != vec![("Abrir base de datos".to_owned(), SIN_BASE.to_owned())] {
            return falla("sin elegir una base no se pidió elegir una");
        }

        // Tablas.
        s.bd.replace(Some("tienda".to_owned()));
        s.mostrar_nivel(Nivel::Tablas);
        let tabla = Tabla { esquema: "public".to_owned(), nombre: "clientes".to_owned(), filas: 12 };
        s.poner_tablas(vec![tabla.clone()], None);
        if !s.v_tablas.panel.is_shown() || s.v_bases.panel.is_shown() || !s.miga_bases.is_shown() || s.miga_bd.is_shown() {
            return falla("el nivel de tablas no quedó a la vista con su ruta");
        }
        if s.titulo.get_label() != "Base de datos «tienda»" || s.v_tablas.lista.get_item_text(0, 1) != "12" {
            return falla("el nivel de tablas no muestra su título y sus filas");
        }
        s.pedir(Pedido::EliminarTabla);
        if dialogos::anotados() != vec![("Eliminar tabla".to_owned(), SIN_TABLA.to_owned())] {
            return falla("sin elegir una tabla no se pidió elegir una");
        }
        // Un pedido de otro nivel no hace nada.
        s.pedir(Pedido::CrearBase);
        if !dialogos::anotados().is_empty() {
            return falla("en el nivel de tablas se pudo pedir crear una base");
        }

        // Estructura.
        s.tabla.replace(Some(tabla.clone()));
        s.mostrar_nivel(Nivel::Estructura);
        let columna = |nombre: &str, clave: bool| Columna {
            nombre: nombre.to_owned(),
            tipo: "integer".to_owned(),
            clave,
            nulo: !clave,
            extra: Some(String::new()),
            ..Columna::vacia()
        };
        let columnas = vec![columna("id", true), columna("edad", false)];
        s.poner_columnas(columnas.clone(), Some("edad"));
        if s.titulo.get_label() != "Estructura de «clientes»" || !s.miga_bd.is_shown() || s.miga_bd.get_label() != "tienda" {
            return falla("el nivel de estructura no muestra su ruta");
        }
        if s.v_columnas.lista.get_item_count() != 2 || s.v_columnas.lista.get_item_text(0, 3) != "Primaria" {
            return falla("la lista de columnas no muestra las de ejemplo");
        }
        if elegida(&s.v_columnas.lista) != Some(1) {
            return falla("no quedó elegida la columna pedida");
        }

        // Filas: más de un tramo.
        s.mostrar_nivel(Nivel::Filas);
        let filas = (0..450).map(|i| Fila { id: Some(format!("(0,{i})")), valores: vec![Some(i.to_string()), None] }).collect();
        s.poner_lectura(Lectura { bd: "tienda".to_owned(), tabla, columnas, filas, hay_mas: false }, None);
        if s.v_filas.lista.get_column_count() != 2 || s.v_filas.lista.get_item_count() != 200 || !s.mas.is_shown() {
            return falla("la lista de filas no muestra el primer tramo");
        }
        if s.v_filas.lista.get_item_text(3, 1) != "(NULL)" {
            return falla("un valor nulo no se muestra como (NULL)");
        }
        s.mostrar_mas();
        s.mostrar_mas();
        if s.v_filas.lista.get_item_count() != 450 || s.mas.is_shown() {
            return falla("«Mostrar más» no completó la lista de filas");
        }
        if s.contexto.anunciador.ultimo() != "Se agregaron 50 filas. Se muestran 450 de 450." {
            return falla("no se anunció el último tramo de filas");
        }
        s.v_filas.lista.set_item_state(400, ListItemState::empty(), ListItemState::Selected);
        s.pedir(Pedido::EditarFila);
        if dialogos::anotados() != vec![("Editar fila".to_owned(), SIN_FILA.to_owned())] {
            return falla("sin elegir una fila no se pidió elegir una");
        }

        // Al entrar a un nivel no queda lo que mostraba antes: si la carga
        // falla, no se puede editar una fila de otra tabla.
        s.vaciar(Nivel::Filas);
        if s.v_filas.lista.get_item_count() != 0 || s.lectura.borrow().is_some() || s.mas.is_shown() {
            return falla("al entrar al nivel de filas quedó lo de la tabla anterior");
        }
        s.pedir(Pedido::EditarFila);
        dialogos::anotados();
        s.mostrar_nivel(Nivel::Tablas);
        s.vaciar(Nivel::Tablas);
        if s.v_tablas.lista.get_item_count() != 0 || !s.v_tablas.leyenda.get_label().is_empty() {
            return falla("al entrar al nivel de tablas quedó lo de la base anterior");
        }
        // Con un pedido en curso no se cambia de motor ni de nivel.
        s.ocupar(true);
        s.ir_a(Nivel::Bases);
        s.motor.set_selection(1);
        s.al_cambiar_motor();
        s.ocupar(false);
        if s.motor.get_selection() != Some(0) || s.nivel.get() != Nivel::Tablas {
            return falla("con un pedido en curso se pudo cambiar de motor o de nivel");
        }

        // Privilegios.
        s.mostrar_nivel(Nivel::Privilegios);
        let usuario = Usuario { nombre: "ana".to_owned(), host: None, etiqueta: "ana".to_owned() };
        s.poner_usuarios(vec![usuario]);
        if s.titulo.get_label() != "Privilegios sobre «tienda»" || s.lista_usuarios.get_count() != 1 {
            return falla("el nivel de privilegios no muestra su título y sus usuarios");
        }
        if s.casillas.get_count() as usize != motor.privilegios().len() {
            return falla("no hay una casilla por privilegio");
        }
        s.pedir(Pedido::AplicarPrivilegios);
        if dialogos::anotados() != vec![("Aplicar cambios".to_owned(), SIN_USUARIO.to_owned())] {
            return falla("sin elegir un usuario se pudo pedir aplicar privilegios");
        }
        // Con un usuario elegido y una casilla cambiada, salir pregunta.
        s.poner_privilegios(0, ["SELECT".to_owned()].into());
        if !s.casillas.is_checked(3) || s.hay_pendientes() {
            return falla("no quedó marcado el privilegio que el usuario tiene");
        }
        s.marcar_todos(true);
        dialogos::automatizar(false);
        let sale = s.puede_salir();
        dialogos::automatizar(true);
        let preguntas = dialogos::anotados();
        if sale || preguntas.len() != 1 || preguntas[0].0 != "Cambios sin aplicar" {
            return falla("con privilegios sin aplicar no se preguntó antes de salir");
        }
        // Subir desde cada nivel.
        s.marcar_todos(false);
        s.casillas.check(3, true);
        s.ocupado.set(true);
        s.pedir(Pedido::Subir);
        s.ocupado.set(false);
        if s.nivel.get() != Nivel::Privilegios || s.contexto.anunciador.ultimo() != OCUPADO {
            return falla("con un pedido en curso se pudo cambiar de nivel");
        }
        s.olvidar();
        if s.nivel.get() != Nivel::Bases || s.motor.get_count() != 0 || s.v_bases.lista.get_item_count() != 0 {
            return falla("al olvidar los motores la sección no volvió al principio");
        }
        s.detectado.set(false);
        Ok(true)
    });
    vec![niveles]
}
