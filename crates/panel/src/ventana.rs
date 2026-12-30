//! La ventana principal: secciones en pestañas, menús y estado.

use crate::geometria::{self, Area, Geometria};
use crate::reloj::Reloj;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use remoto::conexion::Conexion;
use remoto::tareas::Tareas;
use wxdragon::prelude::*;
use wxdragon::event::{Event, EventType, WxEvtHandler};

use crate::anuncio::Anunciador;
use crate::atajos::{self, Otra};
use crate::sesion::{self, Sesion};
use crate::{
    dialogos, estilo, hilo, pantalla_conexion, seccion_archivos, seccion_bd, seccion_correo, seccion_conexion, seccion_contenedores, seccion_discos, seccion_info, seccion_programas,
    seccion_usuarios, teclas,
};

pub const NOMBRE_PROGRAMA: &str = "Panel de Administración";

const ID_SECCION: Id = ID_HIGHEST + 1;
const ID_ALTERNAR_FOCO: Id = ID_HIGHEST + 50;
const ID_SIGUIENTE: Id = ID_HIGHEST + 51;
const ID_ANTERIOR: Id = ID_HIGHEST + 52;
const ID_ELEVAR: Id = ID_HIGHEST + 60;
const ID_DESCONECTAR: Id = ID_HIGHEST + 61;
const ID_SALIR_CONTENEDOR: Id = ID_HIGHEST + 62;
const ID_ATAJOS: Id = ID_HIGHEST + 70;
const ID_ACCION: Id = ID_HIGHEST + 100;

/// Algo que se puede hacer en una sección. Figura en el menú «Acciones».
#[derive(Clone)]
pub struct Accion {
    pub etiqueta: &'static str,
    /// Atajo que vale en toda la ventana, con la sintaxis de wxWidgets
    /// («F5», «Ctrl+U», «Alt+Enter»).
    pub atajo: Option<&'static str>,
    /// Tecla que solo vale con el foco en un control de la sección (Supr,
    /// Insert…): la atiende ese control, y aquí solo se muestra. Una tecla
    /// así no puede ser atajo de la ventana porque dejaría de funcionar al
    /// escribir en un cuadro de texto.
    pub tecla_local: Option<&'static str>,
    /// Empieza un grupo: en el menú la precede un separador.
    pub inicia_grupo: bool,
    pub ejecutar: Rc<dyn Fn()>,
}

/// Un paso de la autoprueba. Se llama en cada vuelta hasta que devuelve
/// `Ok(true)`; `Err` hace fallar la autoprueba.
pub type Prueba = Box<dyn FnMut() -> Result<bool, String>>;

/// Lo que se hace con una conexión recién abierta.
type AlConectar = Rc<dyn Fn(Arc<Conexion>)>;

/// Cambia las acciones de la sección de ese nombre.
type PonerAcciones = Rc<dyn Fn(&'static str, Vec<Accion>, Vec<&'static str>, &'static [Otra])>;

/// Repite lo que pidió salir de una sección.
type Repetir = Rc<dyn Fn()>;

type Oyentes = Rc<RefCell<Vec<Rc<dyn Fn()>>>>;

/// Lo que una sección entrega al crearse.
pub struct SeccionCreada {
    pub panel: Panel,
    pub acciones: Vec<Accion>,
    /// El primer control útil: el que recibe el foco al entrar.
    pub foco: Rc<dyn WxWidget>,
    /// Los rótulos con tecla de acceso de la sección, para comprobar que
    /// ninguna se repite.
    pub rotulos: Vec<&'static str>,
    /// Las teclas que atiende y que no son de una acción, para la ayuda.
    pub otras_teclas: &'static [Otra],
    /// Se llama cada vez que la sección pasa a ser la visible.
    pub al_mostrar: Option<Rc<dyn Fn()>>,
    /// Se consulta antes de dejar la sección, desconectar o cerrar la
    /// ventana: `false` si el usuario prefiere quedarse (por ejemplo, con
    /// cambios sin guardar).
    pub puede_salir: Option<Rc<dyn Fn() -> bool>>,
    /// Para las secciones con más de una vista: lleva el foco al control
    /// que corresponde ahora y dice si lo hizo. Si no, vale `foco`.
    pub enfocar: Option<Rc<dyn Fn() -> bool>>,
    /// Pasos de la autoprueba de esta sección, en orden.
    pub pruebas: Vec<Prueba>,
}

/// Con qué abre la ventana.
pub enum Modo {
    /// El programa: empieza en la pantalla de conexión.
    Programa,
    /// Las secciones de ensayo, sin conexión a ningún servidor.
    Prototipo(Vec<Seccion>),
}

pub struct Seccion {
    pub nombre: &'static str,
    pub crear: fn(&Panel, &Contexto) -> SeccionCreada,
}

/// Lo que cada sección recibe de la ventana.
#[derive(Clone)]
pub struct Contexto {
    pub marco: Frame,
    pub anunciador: Anunciador,
    pub tareas: Arc<Tareas>,
    /// La conexión con el servidor y sus privilegios.
    pub sesion: Sesion,
    oyentes_tareas: Oyentes,
    /// Cómo se cambian las acciones de una sección.
    poner_acciones: Rc<RefCell<Option<PonerAcciones>>>,
    /// Mientras se consulta si se puede salir: cómo repetir lo que lo pidió.
    salida_pedida: Rc<RefCell<Option<Repetir>>>,
}

impl Contexto {
    /// Cambia las acciones y las teclas de `seccion`: las de una sección con
    /// varios niveles dependen de cuál se está viendo.
    pub fn poner_acciones(
        &self,
        seccion: &'static str,
        acciones: Vec<Accion>,
        rotulos: Vec<&'static str>,
        otras_teclas: &'static [Otra],
    ) {
        let poner = self.poner_acciones.borrow().clone();
        if let Some(poner) = poner {
            poner(seccion, acciones, rotulos, otras_teclas);
        }
    }

    /// Dentro de `puede_salir`: lo que repite el cambio de sección, la
    /// desconexión o el cierre que se está consultando. Para la sección que
    /// se queda solo hasta terminar algo, como guardar.
    pub fn salida_pedida(&self) -> Option<Repetir> {
        self.salida_pedida.borrow().clone()
    }

    /// Registra algo que se llama, en el hilo de la interfaz, cuando alguna
    /// tarea tuvo novedades (como mucho una vez por período de atención).
    pub fn al_cambiar_tareas(&self, oyente: impl Fn() + 'static) {
        self.oyentes_tareas.borrow_mut().push(Rc::new(oyente));
    }
}

struct Estado {
    marco: Frame,
    /// El fondo de la ventana: contiene las dos vistas.
    raiz: Panel,
    /// La vista principal: una pestaña por sección.
    cuaderno: Notebook,
    /// La vista «Conectar a un servidor», si el programa la tiene.
    conexion: Option<SeccionCreada>,
    /// Se está viendo la vista de conexión y no la principal.
    en_conexion: Cell<bool>,
    /// La página de cada pestaña, que contiene el panel de su sección.
    paginas: RefCell<Vec<Panel>>,
    barra_estado: StatusBar,
    /// Lo escrito en el campo de la conexión.
    texto_barra: RefCell<String>,
    anunciador: Anunciador,
    contexto: Contexto,
    /// Las secciones que se pueden crear. En el programa se crean al
    /// conectar y se destruyen al desconectar: su estado es de la conexión.
    disponibles: Vec<Seccion>,
    nombres: RefCell<Vec<&'static str>>,
    creadas: RefCell<Vec<SeccionCreada>>,
    actual: Cell<usize>,
    /// Posición de los menús «Sección» y «Acciones» en la barra.
    menu_seccion: usize,
    menu_acciones: usize,
}

impl Estado {
    /// Es el programa, y no las secciones de ensayo.
    fn es_programa(&self) -> bool {
        self.conexion.is_some()
    }

    /// Los rótulos con tecla de acceso de la ventana.
    fn rotulos(&self) -> &'static [&'static str] {
        if self.es_programa() {
            ROTULOS_PROGRAMA
        } else {
            ROTULOS
        }
    }

    /// Crea las secciones disponibles, ocultas, cada una en su pestaña.
    fn crear_secciones(&self) {
        for seccion in &self.disponibles {
            let pagina = Panel::builder(&self.cuaderno).build();
            let creada = (seccion.crear)(&pagina, &self.contexto);
            let caja = BoxSizer::builder(Orientation::Vertical).build();
            caja.add(&creada.panel, 1, SizerFlag::Expand | SizerFlag::All, estilo::MARGEN);
            pagina.set_sizer(caja, true);
            // El panel de la sección se oculta aparte: las secciones miran si
            // está a la vista, y el de una pestaña oculta dice que sí.
            creada.panel.show(false);
            self.cuaderno.add_page(&pagina, seccion.nombre, false, None);
            self.paginas.borrow_mut().push(pagina);
            self.nombres.borrow_mut().push(seccion.nombre);
            self.creadas.borrow_mut().push(creada);
        }
        self.poner_menu_seccion();
    }

    /// Destruye las secciones y lo que tenían registrado.
    fn destruir_secciones(&self) {
        self.contexto.oyentes_tareas.borrow_mut().clear();
        self.creadas.take();
        self.nombres.borrow_mut().clear();
        while self.cuaderno.get_page_count() > 0 {
            self.cuaderno.remove_page(0);
        }
        self.actual.set(0);
        for pagina in self.paginas.take() {
            pagina.destroy();
        }
        self.poner_menu_seccion();
    }

    /// Si ninguna sección tiene algo que retenga al usuario, o este
    /// prefiere salir igual. `repetir` vuelve a pedir lo mismo.
    fn puede_salir(self: &Rc<Self>, repetir: impl Fn(&Rc<Self>) + 'static) -> bool {
        let yo = Rc::downgrade(self);
        self.contexto.salida_pedida.replace(Some(Rc::new(move || {
            if let Some(yo) = yo.upgrade() {
                repetir(&yo);
            }
        })));
        // Se sacan antes de llamarlas: abren diálogos.
        let consultas: Vec<_> = self.creadas.borrow().iter().filter_map(|s| s.puede_salir.clone()).collect();
        let puede = consultas.iter().all(|consulta| consulta());
        self.contexto.salida_pedida.replace(None);
        puede
    }

    /// Cambia de sección por pedido del usuario, si la actual lo permite.
    /// Si no, vuelve a la pestaña de la sección en la que se sigue.
    fn cambiar_seccion(self: &Rc<Self>, indice: usize) {
        if indice == self.actual.get() {
            return;
        }
        if self.puede_salir(move |yo| yo.cambiar_seccion(indice)) {
            self.mostrar(indice, true);
        } else if self.cuaderno.selection() != self.actual.get() as i32 {
            self.cuaderno.change_selection(self.actual.get());
        }
    }

    fn mostrar(&self, indice: usize, anunciar: bool) {
        // Lo que se necesita de la sección se saca antes de llamar a nada
        // suyo, que puede volver a entrar aquí.
        let (nombre, acciones, al_mostrar) = {
            let creadas = self.creadas.borrow();
            let Some(seccion) = creadas.get(indice) else {
                return;
            };
            for (i, otra) in creadas.iter().enumerate() {
                otra.panel.show(i == indice);
            }
            (
                self.nombres.borrow()[indice],
                seccion.acciones.clone(),
                seccion.al_mostrar.clone(),
            )
        };
        // Si el foco estaba en el contenido, sigue en el contenido: no puede
        // quedarse en un control de la sección que se oculta.
        let seguir_en_contenido =
            self.marco.is_shown() && indice != self.actual.get() && !self.cuaderno.has_focus();
        self.actual.set(indice);
        if self.cuaderno.selection() != indice as i32 {
            self.cuaderno.change_selection(indice);
        }
        if let Some(pagina) = self.paginas.borrow().get(indice) {
            pagina.layout();
        }
        self.marco
            .set_title(&format!("{nombre} — {NOMBRE_PROGRAMA}"));
        self.poner_menu_acciones(&acciones);
        if anunciar {
            self.anunciador.anunciar(nombre);
        }
        if let Some(al_mostrar) = al_mostrar {
            al_mostrar();
        }
        if seguir_en_contenido {
            self.enfocar_contenido(indice);
        }
    }

    /// Lleva el foco al primer control útil de la sección. Si ese control
    /// no lo acepta (en macOS los botones solo lo aceptan con el acceso
    /// total por teclado activado), va al primero de la sección que sí.
    fn enfocar_contenido(&self, indice: usize) {
        let (foco, panel, enfocar) = match self.creadas.borrow().get(indice) {
            Some(seccion) => (seccion.foco.clone(), seccion.panel, seccion.enfocar.clone()),
            None => return,
        };
        if enfocar.is_some_and(|enfocar| enfocar()) {
            return;
        }
        foco.set_focus();
        if !foco.has_focus() {
            panel.set_focus();
        }
    }

    /// Pasa a la vista «Conectar a un servidor».
    fn mostrar_conexion(&self) {
        let Some(vista) = &self.conexion else {
            return;
        };
        self.en_conexion.set(true);
        self.cuaderno.show(false);
        vista.panel.show(true);
        self.raiz.layout();
        self.marco.set_title(&format!(
            "{} — {NOMBRE_PROGRAMA}",
            pantalla_conexion::TITULO
        ));
        self.poner_menu_acciones(&vista.acciones);
        if let Some(al_mostrar) = &vista.al_mostrar {
            al_mostrar();
        }
        vista.foco.set_focus();
    }

    /// Con la conexión recién abierta: crea las secciones y pasa a la
    /// vista principal, con el foco en las pestañas.
    fn al_conectar(&self, conexion: Arc<Conexion>) {
        self.contexto.sesion.poner(conexion);
        self.mostrar_principal();
        self.cuaderno.set_focus();
    }

    /// Crea las secciones y pasa de la vista de conexión a la principal.
    fn mostrar_principal(&self) {
        self.crear_secciones();
        self.en_conexion.set(false);
        if let Some(vista) = &self.conexion {
            vista.panel.show(false);
        }
        self.cuaderno.show(true);
        self.raiz.layout();
        self.mostrar(0, false);
    }

    /// Lo pedido con «Desconectar»: confirma si hay algo en curso y deja
    /// el resto para después del evento, porque destruye la sección cuyo
    /// botón pudo haberlo pedido.
    fn pedir_desconexion(self: &Rc<Self>) {
        if self.contexto.sesion.conexion().is_none() {
            return;
        }
        let en_curso = self.contexto.tareas.en_curso();
        let interrumpir = |titulo: &str| {
            let texto = sesion::pregunta_con_tareas(titulo, "Desconectar");
            dialogos::confirmar(&self.marco, "Desconectar", &texto, "Desconectar")
        };
        if !confirmar_salida(en_curso.first().map(|t| t.titulo()), interrumpir, || self.puede_salir(|yo| yo.pedir_desconexion())) {
            return;
        }
        for tarea in self.contexto.tareas.en_curso() {
            tarea.cancelar();
        }
        let yo = self.clone();
        hilo::luego(move || yo.desconectar());
    }

    fn desconectar(&self) {
        let Some(conexion) = self.contexto.sesion.quitar() else {
            return;
        };
        // Cerrar espera al servidor: no en el hilo de la interfaz. Antes se
        // deja que las tareas canceladas detengan lo que dejaron corriendo
        // en el servidor: cerrada la conexión ya no podrían.
        let tareas = self.contexto.tareas.clone();
        std::thread::spawn(move || {
            tareas.esperar_libre(ESPERA_TAREAS);
            conexion.cerrar();
        });
        self.destruir_secciones();
        self.mostrar_conexion();
        self.anunciador.anunciar("Desconectado correctamente");
    }

    /// Pone al día lo que depende de la sesión: la barra de estado y el
    /// menú «Conexión».
    fn reflejar_sesion(&self) {
        if !self.es_programa() {
            return;
        }
        let resumen = self.contexto.sesion.resumen();
        let conexion =
            sesion::texto_barra(
                resumen.descripcion.as_deref(),
                resumen.contenedor.as_deref(),
                resumen.root,
                resumen.activa,
            );
        // Solo se escribe si cambió: la barra no parpadea ni se relee.
        let mut texto = self.texto_barra.borrow_mut();
        if *texto != conexion {
            // El contenedor necesita lugar; sin él, es para los mensajes.
            let mensajes = if resumen.contenedor.is_some() { -1 } else { -2 };
            self.barra_estado.set_status_widths(&[-1, mensajes]);
            self.barra_estado.set_status_text(&conexion, 0);
            *texto = conexion;
        }
        drop(texto);
        if let Some(barra) = self.marco.get_menu_bar() {
            barra.enable_item(
                ID_ELEVAR,
                sesion::puede_elevar(resumen.activa, resumen.root, resumen.contenedor.is_some()),
            );
            barra.enable_item(ID_DESCONECTAR, resumen.descripcion.is_some());
            barra.enable_item(ID_SALIR_CONTENEDOR, resumen.contenedor.is_some());
        }
    }

    /// Las acciones de lo que se está viendo.
    fn acciones(&self) -> Vec<Accion> {
        match &self.conexion {
            Some(vista) if self.en_conexion.get() => vista.acciones.clone(),
            _ => self
                .creadas
                .borrow()
                .get(self.actual.get())
                .map(|s| s.acciones.clone())
                .unwrap_or_default(),
        }
    }

    /// Muestra las teclas de lo que se está viendo.
    fn mostrar_atajos(&self) {
        let (encabezado, texto) = self.atajos();
        dialogos::texto_largo(&self.marco, atajos::TITULO, &encabezado, &texto);
    }

    fn atajos(&self) -> (String, String) {
        let creadas = self.creadas.borrow();
        let (nombre, vista) = match &self.conexion {
            Some(vista) if self.en_conexion.get() => (pantalla_conexion::TITULO, Some(vista)),
            _ => {
                let actual = self.actual.get();
                (self.nombres.borrow().get(actual).copied().unwrap_or(NOMBRE_PROGRAMA), creadas.get(actual))
            }
        };
        let texto = atajos::texto(
            &atajos::Vista {
                nombre,
                acciones: vista.map_or(&[], |v| &v.acciones),
                rotulos: vista.map_or(&[], |v| &v.rotulos),
                otras: vista.map_or(&[], |v| v.otras_teclas),
                secciones: creadas.len(),
                con_conexion: self.conexion.is_some(),
            },
            cfg!(target_os = "macos"),
        );
        (atajos::encabezado(nombre), texto)
    }

    fn poner_menu_seccion(&self) {
        let Some(barra) = self.marco.get_menu_bar() else {
            return;
        };
        let nombres = self.nombres.borrow();
        let menu = Menu::builder().build();
        for (i, nombre) in nombres.iter().enumerate().take(9) {
            menu.append(
                ID_SECCION + i as Id,
                &format!("{nombre}\tCtrl+{}", i + 1),
                "",
                ItemKind::Normal,
            );
        }
        if nombres.is_empty() {
            if let Some(item) = menu.append(
                ID_SECCION,
                "(Conéctese a un servidor para ver las secciones)",
                "",
                ItemKind::Normal,
            ) {
                item.enable(false);
            }
        } else {
            menu.append_separator();
            // Control+Tab no puede ser atajo de un menú (GTK no lo acepta):
            // lo atiende la ventana, y aquí solo se dice.
            menu.append(ID_SIGUIENTE, "Pestaña siguiente (Ctrl+Tab)", "", ItemKind::Normal);
            menu.append(ID_ANTERIOR, "Pestaña anterior (Ctrl+Mayús+Tab)", "", ItemKind::Normal);
            menu.append(
                ID_ALTERNAR_FOCO,
                "Pasar de las pestañas al contenido\tF6",
                "",
                ItemKind::Normal,
            );
        }
        cambiar_menu(&barra, self.menu_seccion, menu, R_SECCION);
    }

    fn poner_menu_acciones(&self, acciones: &[Accion]) {
        let Some(barra) = self.marco.get_menu_bar() else {
            return;
        };
        let menu = Menu::builder().build();
        for (i, accion) in acciones.iter().enumerate() {
            if accion.inicia_grupo && i > 0 {
                menu.append_separator();
            }
            menu.append(
                ID_ACCION + i as Id,
                &rotulo_de_menu(accion),
                "",
                ItemKind::Normal,
            );
        }
        if acciones.is_empty()
            && let Some(item) = menu.append(
                ID_ACCION,
                "(Esta sección no tiene acciones)",
                "",
                ItemKind::Normal,
            )
        {
            item.enable(false);
        }
        cambiar_menu(&barra, self.menu_acciones, menu, R_ACCIONES);
    }

    fn ejecutar_accion(&self, indice: usize) {
        let accion = self.acciones().get(indice).map(|a| a.ejecutar.clone());
        if let Some(ejecutar) = accion {
            ejecutar();
        }
    }

    fn alternar_foco(&self) {
        if self.en_conexion.get() || self.creadas.borrow().is_empty() {
            return;
        }
        if self.cuaderno.has_focus() {
            self.enfocar_contenido(self.actual.get());
        } else {
            self.cuaderno.set_focus();
        }
    }

    /// Pasa a la pestaña siguiente o a la anterior, dando la vuelta.
    fn pasar_pestana(self: &Rc<Self>, adelante: bool) {
        let cantidad = self.creadas.borrow().len();
        if self.en_conexion.get() || cantidad == 0 {
            return;
        }
        self.cambiar_seccion(pestana_vecina(self.actual.get(), cantidad, adelante));
    }
}

const R_ARCHIVO: &str = "&Archivo";
const R_CONEXION: &str = "Cone&xión";
const R_SECCION: &str = "&Sección";
const R_ACCIONES: &str = "A&cciones";
const R_AYUDA: &str = "A&yuda";

/// Los rótulos con tecla de acceso que están a la vista en toda sección.
pub const ROTULOS: &[&str] = &[R_ARCHIVO, R_SECCION, R_ACCIONES, R_AYUDA];

/// Lo mismo en el programa, que además tiene el menú «Conexión».
pub const ROTULOS_PROGRAMA: &[&str] = &[
    R_ARCHIVO,
    R_CONEXION,
    R_SECCION,
    R_ACCIONES,
    R_AYUDA,
];

/// Si se puede salir (cerrar o desconectar). Primero se pregunta por la
/// operación en curso y recién después a las secciones: así, si se decide
/// no salir, ninguna sección descartó cambios sin guardar.
fn confirmar_salida(
    tarea_en_curso: Option<&str>,
    interrumpir: impl FnOnce(&str) -> bool,
    secciones: impl FnOnce() -> bool,
) -> bool {
    tarea_en_curso.is_none_or(interrumpir) && secciones()
}

/// Las secciones del programa.
fn secciones_del_programa() -> Vec<Seccion> {
    vec![
        Seccion {
            nombre: seccion_conexion::NOMBRE,
            crear: seccion_conexion::crear,
        },
        Seccion {
            nombre: seccion_archivos::NOMBRE,
            crear: seccion_archivos::crear,
        },
        Seccion {
            nombre: seccion_info::NOMBRE,
            crear: seccion_info::crear,
        },
        Seccion {
            nombre: seccion_discos::NOMBRE,
            crear: seccion_discos::crear,
        },
        Seccion {
            nombre: seccion_usuarios::NOMBRE,
            crear: seccion_usuarios::crear,
        },
        Seccion {
            nombre: seccion_programas::NOMBRE,
            crear: seccion_programas::crear,
        },
        Seccion {
            nombre: seccion_bd::NOMBRE,
            crear: seccion_bd::crear,
        },
        Seccion {
            nombre: seccion_correo::NOMBRE,
            crear: seccion_correo::crear,
        },
        Seccion {
            nombre: seccion_contenedores::NOMBRE,
            crear: seccion_contenedores::crear,
        },
    ]
}

/// La pestaña que sigue a `actual` (o la que la precede), dando la vuelta.
pub fn pestana_vecina(actual: usize, cantidad: usize, adelante: bool) -> usize {
    if cantidad == 0 {
        return 0;
    }
    if adelante { (actual + 1) % cantidad } else { (actual + cantidad - 1) % cantidad }
}

/// La tecla de acceso de un rótulo: la letra que sigue a «&».
pub fn tecla_de_acceso(rotulo: &str) -> Option<char> {
    let mut letras = rotulo.chars();
    while let Some(letra) = letras.next() {
        if letra == '&' {
            match letras.next() {
                // «&&» es un «&» a la vista, no una tecla.
                Some('&') => continue,
                otra => return otra.and_then(|l| l.to_lowercase().next()),
            }
        }
    }
    None
}

/// Las teclas de acceso que usa más de un rótulo.
pub fn teclas_repetidas(rotulos: &[&str]) -> Vec<char> {
    let mut vistas = Vec::new();
    let mut repetidas = Vec::new();
    for tecla in rotulos.iter().filter_map(|r| tecla_de_acceso(r)) {
        if vistas.contains(&tecla) {
            if !repetidas.contains(&tecla) {
                repetidas.push(tecla);
            }
        } else {
            vistas.push(tecla);
        }
    }
    repetidas
}

/// El texto de una acción en el menú, con su atajo.
pub fn rotulo_de_menu(accion: &Accion) -> String {
    rotulo(accion.etiqueta, accion.atajo, accion.tecla_local)
}

/// El texto de una acción en un menú: el atajo de la ventana va tras un
/// tabulador; la tecla que solo atiende un control, entre paréntesis.
pub fn rotulo(etiqueta: &str, atajo: Option<&str>, tecla_local: Option<&str>) -> String {
    match (atajo, tecla_local) {
        (Some(atajo), _) => format!("{etiqueta}\t{atajo}"),
        (None, Some(tecla)) => format!("{etiqueta} ({tecla})"),
        (None, None) => etiqueta.to_string(),
    }
}

/// Pone `menu` en lugar del que está en `posicion`.
fn cambiar_menu(barra: &MenuBar, posicion: usize, menu: Menu, titulo: &str) {
    if let Some(mut anterior) = barra.replace(posicion, menu, titulo) {
        anterior.destroy_menu();
    }
    // En macOS, wxWidgets no le pasa el título al menú que entra: quedaría
    // sin nombre.
    if cfg!(target_os = "macos") {
        barra.set_menu_label(posicion, titulo);
    }
}

fn area_de(marco: &Frame) -> Area {
    let (posicion, tamano) = (marco.get_position(), marco.get_size());
    Area { x: posicion.x, y: posicion.y, ancho: tamano.width, alto: tamano.height }
}

/// Cómo quedó la ventana la última vez, si todavía se puede ver así.
fn ventana_recordada(minimo: (i32, i32)) -> Option<Geometria> {
    let guardada = geometria::leer(&geometria::ruta())?;
    let pantallas: Vec<Area> = Display::all()
        .map(|pantalla| pantalla.client_area())
        .map(|r| Area { x: r.x, y: r.y, ancho: r.width, alto: r.height })
        .collect();
    let area = geometria::ajustar(guardada.area, &pantallas, minimo)?;
    Some(Geometria { area, ..guardada })
}

/// Hay novedades de tareas sin atender. Lo marca el hilo de cada tarea.
static TAREAS_CON_NOVEDADES: AtomicBool = AtomicBool::new(false);

/// Abre la ventana. En modo programa empieza en la pantalla de conexión;
/// con las secciones de ensayo, en la de índice `inicial`. Con
/// `autoprueba`, la ventana se recorre sola, informa el resultado por la
/// salida y se cierra.
pub fn abrir(modo: Modo, inicial: usize, autoprueba: bool) {
    let (secciones, con_conexion) = match modo {
        Modo::Programa => (secciones_del_programa(), true),
        Modo::Prototipo(secciones) => (secciones, false),
    };
    hilo::iniciar();
    if autoprueba {
        dialogos::automatizar(false);
    }

    let (ancho, alto) = estilo::TAMANO_INICIAL;
    let marco = Frame::builder()
        .with_title(NOMBRE_PROGRAMA)
        .with_size(Size::new(ancho, alto))
        .build();
    let (ancho_minimo, alto_minimo) = estilo::TAMANO_MINIMO;
    marco.set_min_size(Size::new(ancho_minimo, alto_minimo));
    // Solo el programa recuerda la ventana: ni las secciones de ensayo ni
    // la autoprueba tocan lo del usuario.
    let recordar_ventana = con_conexion && !autoprueba;
    let recordada = recordar_ventana.then(|| ventana_recordada(estilo::TAMANO_MINIMO)).flatten();
    if let Some(Geometria { area, .. }) = recordada {
        marco.set_size_with_pos(area.x, area.y, area.ancho, area.alto);
    }
    // El área de la ventana sin maximizar, que es la que se guarda.
    let normal = Rc::new(Cell::new(recordada.map_or_else(|| area_de(&marco), |g| g.area)));

    // En el programa la barra dice, además del último anuncio, a qué
    // servidor se está conectado y, si es el caso, en qué contenedor.
    let campos = if con_conexion { 2 } else { 1 };
    let barra_estado = marco.create_status_bar(campos, 0, ID_ANY as Id, "estado");
    if con_conexion {
        barra_estado.set_status_widths(&[-1, -2]);
    }
    let anunciador = Anunciador::nuevo(&marco, &barra_estado, campos as usize - 1);
    let tareas = Arc::new(Tareas::nuevas(|_| {
        TAREAS_CON_NOVEDADES.store(true, Ordering::SeqCst)
    }));
    let contexto = Contexto {
        marco,
        anunciador: anunciador.clone(),
        tareas: tareas.clone(),
        sesion: Sesion::nueva(&marco, &anunciador),
        oyentes_tareas: Rc::new(RefCell::new(Vec::new())),
        poner_acciones: Rc::default(),
        salida_pedida: Rc::default(),
    };

    // --- Una pestaña por sección -------------------------------------------
    let raiz = Panel::builder(&marco).build();
    let caja_raiz = BoxSizer::builder(Orientation::Vertical).build();
    let cuaderno = Notebook::builder(&raiz).build();

    // --- La vista de conexión, en el mismo marco --------------------------
    // Lo que se hace al conectar se conoce recién con el estado armado.
    let al_conectar: Rc<RefCell<Option<AlConectar>>> = Rc::default();
    let mut vista_conexion = con_conexion.then(|| {
        let puente = al_conectar.clone();
        pantalla_conexion::crear(
            &raiz,
            &contexto,
            Rc::new(move |conexion| {
                let destino = puente.borrow().clone();
                if let Some(destino) = destino {
                    destino(conexion);
                }
            }),
        )
    });
    if let Some(vista) = &vista_conexion {
        caja_raiz.add(&vista.panel, 1, SizerFlag::Expand, 0);
        cuaderno.show(false);
    }
    caja_raiz.add(&cuaderno, 1, SizerFlag::Expand, 0);
    raiz.set_sizer(caja_raiz, true);

    // --- Menús -----------------------------------------------------------
    // «Sección» y «Acciones» se arman después, con lo que haya a la vista.
    let menu_archivo = Menu::builder().build();
    menu_archivo.append(ID_EXIT, "&Salir\tCtrl+Q", "", ItemKind::Normal);
    let menu_ayuda = Menu::builder().build();
    menu_ayuda.append(ID_ATAJOS, "A&tajos de teclado\tF1", "", ItemKind::Normal);
    menu_ayuda.append(ID_ABOUT, "&Acerca de", "", ItemKind::Normal);
    let mut barra_menus = MenuBar::builder().append(menu_archivo, R_ARCHIVO);
    if con_conexion {
        let menu_conexion = Menu::builder().build();
        menu_conexion.append(
            ID_ELEVAR,
            "Solicitar &elevación de privilegios\tCtrl+L",
            "",
            ItemKind::Normal,
        );
        menu_conexion.append(
            ID_SALIR_CONTENEDOR,
            "Salir del &contenedor\tCtrl+Shift+K",
            "",
            ItemKind::Normal,
        );
        menu_conexion.append(
            ID_DESCONECTAR,
            "&Desconectar\tCtrl+Shift+D",
            "",
            ItemKind::Normal,
        );
        barra_menus = barra_menus.append(menu_conexion, R_CONEXION);
    }
    let menu_seccion = if con_conexion { 2 } else { 1 };
    let barra_menus = barra_menus
        .append(Menu::builder().build(), R_SECCION)
        .append(Menu::builder().build(), R_ACCIONES)
        .append(menu_ayuda, R_AYUDA)
        .build();
    marco.set_menu_bar(barra_menus);

    // Las pruebas de la vista de conexión se sacan antes de compartirla.
    let mut pruebas: Vec<(Option<usize>, Prueba)> = Vec::new();
    if let Some(vista) = vista_conexion.as_mut() {
        for prueba in vista.pruebas.drain(..) {
            pruebas.push((None, prueba));
        }
    }

    let estado = Rc::new(Estado {
        marco,
        raiz,
        cuaderno,
        conexion: vista_conexion,
        en_conexion: Cell::new(false),
        paginas: RefCell::default(),
        barra_estado,
        texto_barra: RefCell::default(),
        anunciador,
        contexto: contexto.clone(),
        disponibles: secciones,
        nombres: RefCell::default(),
        creadas: RefCell::default(),
        actual: Cell::new(0),
        menu_seccion,
        menu_acciones: menu_seccion + 1,
    });

    // Referencia débil: el contexto vive dentro del estado.
    let debil = Rc::downgrade(&estado);
    contexto.poner_acciones.replace(Some(Rc::new(move |nombre, acciones, rotulos, otras_teclas| {
        let Some(estado) = debil.upgrade() else {
            return;
        };
        let Some(indice) = estado.nombres.borrow().iter().position(|n| *n == nombre) else {
            return;
        };
        // Mientras se crean las secciones la lista de creadas está tomada: la sección
        // que se está creando ya entrega sus acciones al terminar.
        let Ok(mut creadas) = estado.creadas.try_borrow_mut() else {
            return;
        };
        let Some(creada) = creadas.get_mut(indice) else {
            return;
        };
        creada.acciones = acciones.clone();
        creada.rotulos = rotulos;
        creada.otras_teclas = otras_teclas;
        drop(creadas);
        if indice == estado.actual.get() && !estado.en_conexion.get() {
            estado.poner_menu_acciones(&acciones);
        }
    })));

    if con_conexion {
        estado.poner_menu_seccion();
    } else {
        // Las secciones de ensayo no esperan a ninguna conexión.
        estado.crear_secciones();
        for (i, creada) in estado.creadas.borrow_mut().iter_mut().enumerate() {
            for prueba in creada.pruebas.drain(..) {
                pruebas.push((Some(i), prueba));
            }
        }
    }

    // La sesión avisa a la ventana de cada cambio; las referencias son
    // débiles porque el estado contiene a la sesión.
    let e = Rc::downgrade(&estado);
    al_conectar.replace(Some(Rc::new(move |conexion| {
        if let Some(e) = e.upgrade() {
            e.al_conectar(conexion);
        }
    })));
    let e = Rc::downgrade(&estado);
    contexto.sesion.al_cambiar_siempre(move || {
        if let Some(e) = e.upgrade() {
            e.reflejar_sesion();
        }
    });
    let e = Rc::downgrade(&estado);
    contexto.sesion.poner_desconexion(move || {
        if let Some(e) = e.upgrade() {
            e.pedir_desconexion();
        }
    });
    estado.reflejar_sesion();

    // Cambiar de pestaña (con el ratón, las flechas o Control+Tab) cambia
    // de sección, si la actual lo permite.
    let e = estado.clone();
    cuaderno.on_page_changed(move |evento| {
        if let Some(indice) = evento.get_selection()
            && indice >= 0
        {
            e.cambiar_seccion(indice as usize);
        }
    });

    // Control+Tab y Control+Mayúsculas+Tab cambian de pestaña desde donde
    // esté el foco. Antes que nada: así ningún control se las queda.
    let e = estado.clone();
    marco.bind_internal(EventType::CHAR_HOOK, move |evento: Event| {
        let interna = dentro_de_otras_pestanas(evento.get_event_object(), &e.cuaderno);
        let datos = WindowEventData::new(evento);
        let pestana = match &datos {
            _ if interna => None,
            WindowEventData::Keyboard(tecla) => {
                let codigo = tecla.get_key_code();
                (matches!(codigo, Some(wxdragon::keycode::WXK_TAB)) && tecla.control_down() && !tecla.alt_down())
                    .then(|| !tecla.shift_down())
            }
            _ => None,
        };
        match pestana {
            Some(adelante) if !e.en_conexion.get() && !e.creadas.borrow().is_empty() => {
                e.pasar_pestana(adelante);
                datos.skip(false);
            }
            _ => datos.skip(true),
        }
    });

    // Intro en las pestañas pasa al contenido de la sección elegida.
    let e = estado.clone();
    teclas::al_pulsar(&cuaderno, move |tecla| {
        let es_intro = matches!(tecla.codigo, wxdragon::keycode::WXK_RETURN | wxdragon::keycode::WXK_NUMPAD_ENTER);
        if es_intro && e.cuaderno.has_focus() {
            e.enfocar_contenido(e.actual.get());
            return true;
        }
        false
    });

    let e = estado.clone();
    marco.on_menu(move |evento| {
        let id = evento.get_id();
        if id == ID_EXIT {
            e.marco.close(false);
        } else if id == ID_ABOUT {
            dialogos::mensaje(
                &e.marco,
                "Acerca de",
                &format!(
                    "{NOMBRE_PROGRAMA} {}\n\nSoftware libre, bajo la licencia GPL, versión 2 o posterior. Los avisos \
                     de las bibliotecas de terceros están en el archivo:\n{}",
                    env!("CARGO_PKG_VERSION"),
                    std::env::current_exe()
                        .map(|exe| ruta_terceros(&exe).display().to_string())
                        .unwrap_or_else(|_| "TERCEROS.md".to_string())
                ),
            );
        } else if id == ID_ATAJOS {
            e.mostrar_atajos();
        } else if id == ID_ALTERNAR_FOCO {
            e.alternar_foco();
        } else if id == ID_SIGUIENTE || id == ID_ANTERIOR {
            e.pasar_pestana(id == ID_SIGUIENTE);
        } else if id == ID_ELEVAR {
            e.contexto.sesion.solicitar_elevacion();
        } else if id == ID_SALIR_CONTENEDOR {
            crate::seccion_contenedores::salir_del_contenedor(&e.contexto);
        } else if id == ID_DESCONECTAR {
            e.pedir_desconexion();
        } else if (ID_SECCION..ID_SECCION + e.creadas.borrow().len() as Id).contains(&id) {
            e.cambiar_seccion((id - ID_SECCION) as usize);
        } else if id >= ID_ACCION {
            e.ejecutar_accion((id - ID_ACCION) as usize);
        }
    });

    // --- Cerrar con una tarea en curso ------------------------------------
    let t = tareas.clone();
    let sesion_al_cerrar = contexto.sesion.clone();
    let normal_al_cerrar = normal.clone();
    let e = estado.clone();
    marco.on_close(move |datos| {
        let WindowEventData::General(evento) = &datos else {
            datos.skip(true);
            return;
        };
        if evento.can_veto() {
            let en_curso = t.en_curso();
            let interrumpir = |titulo: &str| {
                let texto = sesion::pregunta_con_tareas(titulo, "Cerrar");
                dialogos::confirmar(&marco, "Cerrar", &texto, "Cerrar")
            };
            if !confirmar_salida(en_curso.first().map(|t| t.titulo()), interrumpir, || e.puede_salir(|yo| yo.marco.close(false))) {
                evento.veto();
                return;
            }
        }
        if recordar_ventana {
            let area = normal_al_cerrar.get();
            // Si no se puede anotar, la próxima vez abre como siempre: no es
            // motivo para retener el cierre.
            let _ = geometria::guardar(&geometria::ruta(), &Geometria { area, maximizada: marco.is_maximized() });
        }
        // La conexión se cierra con la ventana ya fuera de la vista, y sin
        // esperar más de un momento a un servidor que no responde.
        if let Some(conexion) = sesion_al_cerrar.quitar() {
            marco.show(false);
            // Lo que estaba en curso se cancela y se le da tiempo a detener
            // sus procesos del servidor antes de cortar la conexión.
            let en_curso = t.en_curso();
            for tarea in &en_curso {
                tarea.cancelar();
            }
            let plazo = if en_curso.is_empty() { ESPERA_AL_CERRAR } else { ESPERA_TAREAS + ESPERA_AL_CERRAR };
            let tareas = t.clone();
            let (listo, espera) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                tareas.esperar_libre(ESPERA_TAREAS);
                conexion.cerrar();
                let _ = listo.send(());
            });
            let _ = espera.recv_timeout(plazo);
        }
        datos.skip(true);
    });

    // --- Atención periódica: hilos de trabajo, tareas y autoprueba --------
    let reloj = Rc::new(Reloj::nuevo(&marco));
    let oyentes = contexto.oyentes_tareas.clone();
    let mut prueba = autoprueba.then(|| Autoprueba::nueva(estado.clone(), tareas.clone(), pruebas));
    let reloj_vivo = reloj.clone();
    let tareas_reloj = tareas.clone();
    let ultimo_aviso = Cell::new(Instant::now());
    let ultima_vigilancia = Cell::new(Instant::now());
    let sesion_vigilada = contexto.sesion.clone();
    reloj.on_tick(move |_| {
        let _ = &reloj_vivo;
        // Una conexión que se cae estando ociosa se nota aquí.
        if ultima_vigilancia.get().elapsed() >= Duration::from_secs(1) {
            ultima_vigilancia.set(Instant::now());
            sesion_vigilada.vigilar();
        }
        if recordar_ventana && marco.is_shown() && !marco.is_maximized() && !marco.is_iconized() {
            normal.set(area_de(&marco));
        }
        // Sin novedades también se avisa una vez por segundo mientras haya
        // tareas corriendo, para que el tiempo transcurrido avance.
        let novedades = TAREAS_CON_NOVEDADES.swap(false, Ordering::SeqCst);
        let toca =
            tareas_reloj.hay_en_curso() && ultimo_aviso.get().elapsed() >= Duration::from_secs(1);
        if novedades || toca {
            ultimo_aviso.set(Instant::now());
            let lista: Vec<_> = oyentes.borrow().clone();
            for oyente in lista {
                oyente();
            }
        }
        if let Some(p) = prueba.as_mut() {
            p.avanzar();
        }
    });
    reloj.start(crate::reloj::PERIODO_ATENCION, false);

    // Los resultados de los trabajos en fondo van por un reloj propio: una
    // continuación puede abrir un diálogo, y mientras está abierto este
    // reloj no vuelve a entrar, pero el de las tareas sigue andando.
    let reloj_hilos = Rc::new(Reloj::nuevo(&marco));
    let reloj_vivo = reloj_hilos.clone();
    reloj_hilos.on_tick(move |_| {
        let _ = &reloj_vivo;
        hilo::atender();
    });
    reloj_hilos.start(crate::reloj::PERIODO_ATENCION, false);

    if con_conexion {
        marco.show(true);
        match recordada {
            None => marco.centre(),
            Some(Geometria { area, maximizada }) => {
                // En Linux el gestor de ventanas puede no hacer caso de la
                // posición dada antes de mostrarla: se corrige ya colocada.
                hilo::luego(move || {
                    if area_de(&marco) != area {
                        marco.set_size_with_pos(area.x, area.y, area.ancho, area.alto);
                    }
                    if maximizada {
                        marco.maximize(true);
                    }
                });
            }
        }
        estado.mostrar_conexion();
    } else {
        let cantidad = estado.creadas.borrow().len();
        estado.mostrar(inicial.min(cantidad.saturating_sub(1)), false);
        marco.show(true);
        marco.centre();
        estado.cuaderno.set_focus();
    }
}

/// Por dónde va la prueba de las secciones del programa, que se crean sin
/// conexión, se recorren, corren sus pruebas y se destruyen.
enum SinConexion {
    Pendiente,
    Recorriendo(usize),
    Probando(Vec<(usize, Prueba)>, usize),
    Hecha,
}

/// Recorre la ventana sola para comprobar que arma y responde.
struct Autoprueba {
    estado: Rc<Estado>,
    tareas: Arc<Tareas>,
    pruebas: Vec<(Option<usize>, Prueba)>,
    paso: usize,
    /// Cuántas secciones se recorrieron al empezar (las del prototipo).
    recorridas: usize,
    vista_revisada: bool,
    sin_conexion: SinConexion,
    inicio: Instant,
    ultima_vuelta: Instant,
    mayor_pausa: Duration,
    /// Paso que se había dado justo antes de la pausa más larga.
    paso_pausa: usize,
    vueltas: u64,
    terminada: bool,
}

/// Tiempo máximo que la interfaz puede pasar sin atender eventos. En las
/// máquinas virtuales de macOS de la integración continua, sin aceleración
/// gráfica, mostrar por primera vez una sección con varias listas lleva
/// entre 600 y 800 ms: ahí el límite es más holgado.
const PAUSA_MAXIMA: Duration = Duration::from_millis(if cfg!(target_os = "macos") { 1200 } else { 500 });

/// Cuánto se espera, al cerrar la ventana, a que el servidor se despida.
const ESPERA_AL_CERRAR: Duration = Duration::from_secs(1);

/// Cuánto se espera, al desconectar o cerrar, a que las tareas canceladas
/// terminen de detener sus procesos del servidor.
const ESPERA_TAREAS: Duration = Duration::from_secs(8);

/// Tiempo máximo de toda la autoprueba.
const DURACION_MAXIMA: Duration = Duration::from_secs(120);

impl Autoprueba {
    fn nueva(
        estado: Rc<Estado>,
        tareas: Arc<Tareas>,
        pruebas: Vec<(Option<usize>, Prueba)>,
    ) -> Self {
        let ahora = Instant::now();
        Self {
            estado,
            tareas,
            pruebas,
            paso: 0,
            recorridas: 0,
            vista_revisada: false,
            sin_conexion: SinConexion::Pendiente,
            inicio: ahora,
            ultima_vuelta: ahora,
            mayor_pausa: Duration::ZERO,
            paso_pausa: 0,
            vueltas: 0,
            terminada: false,
        }
    }

    fn avanzar(&mut self) {
        if self.terminada {
            return;
        }
        let ahora = Instant::now();
        let pausa = ahora - self.ultima_vuelta;
        // Hasta la primera vuelta la ventana se está creando: eso es el
        // arranque, no una pausa de la interfaz.
        if self.vueltas > 0 && pausa > self.mayor_pausa {
            self.mayor_pausa = pausa;
            self.paso_pausa = self.paso;
        }
        if let Err(motivo) = self.vuelta() {
            self.terminar(Err(motivo));
        }
        self.vueltas += 1;
        // El tiempo de la propia prueba no cuenta como pausa de la interfaz.
        self.ultima_vuelta = Instant::now();
    }

    fn vuelta(&mut self) -> Result<(), String> {
        if self.inicio.elapsed() > DURACION_MAXIMA {
            return Err(format!(
                "no terminó en {} s (paso {})",
                DURACION_MAXIMA.as_secs(),
                self.paso
            ));
        }
        let secciones = self.estado.creadas.borrow().len();

        // Primero se recorren todas las secciones.
        if self.paso < secciones && matches!(self.sin_conexion, SinConexion::Pendiente) {
            self.recorrer(self.paso)?;
            self.recorridas = self.paso + 1;
            self.paso += 1;
            return Ok(());
        }

        // Luego las pruebas de la vista de conexión y de cada sección, en
        // orden.
        if !self.vista_revisada {
            self.vista_revisada = true;
            self.revisar_vista_conexion()?;
        }
        if let Some((indice, prueba)) = self.pruebas.get_mut(self.paso.saturating_sub(self.recorridas)) {
            if let Some(indice) = *indice
                && self.estado.actual.get() != indice
            {
                self.estado.mostrar(indice, false);
            }
            if prueba()? {
                self.paso += 1;
            }
            return Ok(());
        }

        if self.estado.es_programa() {
            if !self.probar_secciones_sin_conexion()? {
                return Ok(());
            }
            self.probar_sin_conexion()?;
        }

        // Por último, cerrar con una tarea corriendo tiene que preguntar.
        self.probar_cierre()?;
        if self.mayor_pausa > PAUSA_MAXIMA {
            return Err(format!(
                "la interfaz estuvo {} ms sin atender eventos (antes del paso {})",
                self.mayor_pausa.as_millis(),
                self.paso_pausa
            ));
        }
        self.terminar(Ok(()));
        Ok(())
    }

    /// La ayuda de teclas nombra la sección y dice las de sus acciones.
    fn revisar_atajos(&self, nombre: &str) -> Result<(), String> {
        dialogos::anotados();
        self.estado.mostrar_atajos();
        let anotados = dialogos::anotados();
        let [(titulo, texto)] = anotados.as_slice() else {
            return Err(format!("en «{nombre}», la ayuda de teclas no se mostró: {anotados:?}"));
        };
        let acciones = self.estado.acciones();
        let con_f5 = acciones.iter().any(|a| a.atajo == Some("F5"));
        // Sin teclas de acceso (macOS), una sección puede no tener ninguna
        // propia: entonces la ayuda empieza por las comunes.
        let con_propias = !cfg!(target_os = "macos") || acciones.iter().any(|a| a.atajo.or(a.tecla_local).is_some());
        if titulo != atajos::TITULO || (con_propias && !texto.starts_with(nombre)) || (con_f5 && !texto.contains(": F5")) {
            return Err(format!("en «{nombre}», la ayuda de teclas dice: {texto}"));
        }
        Ok(())
    }

    /// Pasa a una sección y comprueba teclas de acceso, foco y título.
    fn recorrer(&self, indice: usize) -> Result<(), String> {
        let nombre = self.estado.nombres.borrow()[indice];
        let rotulos: Vec<&str> = self
            .estado
            .rotulos()
            .iter()
            .chain(&self.estado.creadas.borrow()[indice].rotulos)
            .copied()
            .collect();
        let repetidas = teclas_repetidas(&rotulos);
        if !repetidas.is_empty() {
            return Err(format!(
                "en «{nombre}» se repiten las teclas de acceso {repetidas:?}"
            ));
        }
        // Con el foco en el contenido, cambiar de sección lo deja en el
        // primer control de la nueva, no en uno que ya no se ve.
        let anterior = self.estado.actual.get();
        let foco_anterior = self.estado.creadas.borrow()[anterior].foco.clone();
        foco_anterior.set_focus();
        let habia_foco = foco_anterior.has_focus();
        self.estado.mostrar(indice, true);
        // Donde el primer control no acepta el foco, alcanza con que
        // no se haya quedado en la sección anterior.
        let (nuevo, panel) = {
            let creadas = self.estado.creadas.borrow();
            (creadas[indice].foco.clone(), creadas[indice].panel)
        };
        let quedo_bien = if nuevo.can_accept_focus() {
            nuevo.has_focus()
        } else {
            !foco_anterior.has_focus()
        };
        if habia_foco && indice != anterior && !quedo_bien {
            return Err(format!(
                "al pasar a «{nombre}» el foco no quedó en su primer control"
            ));
        }
        let esperado = format!("{nombre} — {NOMBRE_PROGRAMA}");
        if self.estado.marco.get_title() != esperado {
            return Err(format!("el título no cambió a «{esperado}»"));
        }
        if !panel.is_shown() {
            return Err(format!("la sección «{nombre}» no se mostró"));
        }
        self.revisar_atajos(nombre)
    }

    /// Las secciones del programa, sin conexión: se crean, se recorren,
    /// corren sus pruebas y se destruyen. Devuelve si ya terminó.
    fn probar_secciones_sin_conexion(&mut self) -> Result<bool, String> {
        match std::mem::replace(&mut self.sin_conexion, SinConexion::Hecha) {
            SinConexion::Pendiente => {
                self.estado.mostrar_principal();
                self.sin_conexion = SinConexion::Recorriendo(0);
            }
            SinConexion::Recorriendo(indice) => {
                if indice < self.estado.creadas.borrow().len() {
                    self.recorrer(indice)?;
                    self.sin_conexion = SinConexion::Recorriendo(indice + 1);
                } else {
                    let mut pruebas = Vec::new();
                    for (i, creada) in self.estado.creadas.borrow_mut().iter_mut().enumerate() {
                        pruebas.extend(creada.pruebas.drain(..).map(|prueba| (i, prueba)));
                    }
                    self.sin_conexion = SinConexion::Probando(pruebas, 0);
                }
            }
            SinConexion::Probando(mut pruebas, mut paso) => {
                if let Some((indice, prueba)) = pruebas.get_mut(paso) {
                    if self.estado.actual.get() != *indice {
                        self.estado.mostrar(*indice, false);
                    }
                    if prueba()? {
                        paso += 1;
                    }
                    self.sin_conexion = SinConexion::Probando(pruebas, paso);
                } else {
                    // Los oyentes de la sesión eran de las secciones.
                    self.estado.contexto.sesion.quitar();
                    self.estado.destruir_secciones();
                    self.estado.mostrar_conexion();
                    dialogos::anotados();
                    return Ok(true);
                }
            }
            SinConexion::Hecha => return Ok(true),
        }
        Ok(false)
    }

    /// La vista de conexión, si es la que se ve: título, teclas de acceso
    /// y foco.
    fn revisar_vista_conexion(&self) -> Result<(), String> {
        let Some(vista) = self
            .estado
            .conexion
            .as_ref()
            .filter(|_| self.estado.en_conexion.get())
        else {
            return Ok(());
        };
        let repetidas = teclas_repetidas(
            &self
                .estado
                .rotulos()
                .iter()
                .chain(&vista.rotulos)
                .copied()
                .collect::<Vec<_>>(),
        );
        if !repetidas.is_empty() {
            return Err(format!(
                "en la pantalla de conexión se repiten las teclas de acceso {repetidas:?}"
            ));
        }
        let esperado = format!("{} — {NOMBRE_PROGRAMA}", pantalla_conexion::TITULO);
        if self.estado.marco.get_title() != esperado {
            return Err(format!("el título no es «{esperado}»"));
        }
        if !vista.panel.is_shown() || self.estado.cuaderno.is_shown() {
            return Err(
                "al abrir no se ve la pantalla de conexión, o se ven también las pestañas"
                    .into(),
            );
        }
        if vista.foco.can_accept_focus() && !vista.foco.has_focus() {
            // Donde la ventana no llega a estar activa (macOS sin sesión de
            // escritorio) ningún control tiene el foco: solo es un fallo si
            // el control puede tenerlo y al abrir no lo tenía.
            vista.foco.set_focus();
            if vista.foco.has_focus() {
                return Err("al abrir el foco no quedó en el servidor".into());
            }
        }
        self.revisar_atajos(pantalla_conexion::TITULO)
    }

    /// Sin conexión: no se puede elevar ni desconectar, nada corre en el
    /// servidor, y la conexión perdida se anuncia sin abrir un diálogo.
    fn probar_sin_conexion(&self) -> Result<(), String> {
        use remoto::error::ErrorRemoto;
        let barra = self
            .estado
            .marco
            .get_menu_bar()
            .ok_or("la ventana no tiene barra de menús")?;
        if barra.is_item_enabled(ID_ELEVAR) || barra.is_item_enabled(ID_DESCONECTAR) {
            return Err(
                "sin conexión, «Solicitar elevación» o «Desconectar» están habilitadas".into(),
            );
        }
        if barra.is_item_enabled(ID_SALIR_CONTENEDOR) {
            return Err("sin estar en un contenedor, «Salir del contenedor» está habilitada".into());
        }
        let texto = self.estado.texto_barra.borrow().clone();
        if texto != "Sin conexión" {
            return Err(format!("sin conexión, la barra de estado dice «{texto}»"));
        }
        let sesion = &self.estado.contexto.sesion;
        let entregado = Rc::new(Cell::new(false));
        let e = entregado.clone();
        sesion.en_fondo(
            |_| Ok(()),
            move |resultado| e.set(matches!(resultado, Err(ErrorRemoto::SinSesion))),
        );
        if !entregado.get() {
            return Err("sin conexión, el trabajo en fondo no entregó «sin sesión»".into());
        }
        dialogos::anotados();
        sesion.mostrar_error("Prueba", &ErrorRemoto::ConexionPerdida);
        let anotados = dialogos::anotados();
        if !anotados.is_empty() {
            return Err(format!(
                "la conexión perdida abrió un diálogo: {anotados:?}"
            ));
        }
        let ultimo = self.estado.anunciador.ultimo();
        if ultimo != nucleo::comando::CONEXION_PERDIDA {
            return Err(format!(
                "la conexión perdida no se anunció; lo último fue «{ultimo}»"
            ));
        }
        Ok(())
    }

    fn probar_cierre(&mut self) -> Result<(), String> {
        let tarea = self
            .tareas
            .lanzar("autoprueba", "Operación de prueba", true, |tarea| {
                let cancelacion = tarea.cancelacion().expect("la tarea es cancelable");
                while !cancelacion.cancelada() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(remoto::tareas::ErrorTarea::Cancelada(
                    "Operación cancelada".into(),
                ))
            })
            .map_err(|e| e.to_string())?;
        dialogos::anotados();
        dialogos::automatizar(false);
        self.estado.marco.close(false);
        let anotados = dialogos::anotados();
        tarea.cancelar();
        let esperado = "Hay una operación en curso: Operación de prueba. Si cierra el programa se \
                        interrumpe. ¿Cerrar de todos modos?";
        match anotados.as_slice() {
            [(titulo, texto)] if titulo == "Cerrar" && texto == esperado => Ok(()),
            otros => Err(format!(
                "al cerrar con una tarea en curso no se pidió confirmación: {otros:?}"
            )),
        }
    }

    fn terminar(&mut self, resultado: Result<(), String>) {
        self.terminada = true;
        match resultado {
            Ok(()) => {
                println!("autoprueba ok");
                self.estado.marco.close(true);
            }
            Err(motivo) => {
                eprintln!("autoprueba falló: {motivo}");
                std::process::exit(1);
            }
        }
    }
}

/// Dónde está el archivo de avisos de terceros: junto al ejecutable o, en
/// una aplicación de macOS, en la carpeta de recursos.
fn ruta_terceros(ejecutable: &std::path::Path) -> std::path::PathBuf {
    let carpeta = ejecutable.parent().unwrap_or(std::path::Path::new("."));
    if carpeta.ends_with("Contents/MacOS") {
        carpeta.with_file_name("Resources").join("TERCEROS.md")
    } else {
        carpeta.join("TERCEROS.md")
    }
}

/// Si `ventana` es o está dentro de unas pestañas propias de la sección
/// (Correo, Compose, el prototipo): ahí Ctrl+Tab es de ellas.
fn dentro_de_otras_pestanas(ventana: Option<Window>, cuaderno: &Notebook) -> bool {
    let mut actual = ventana;
    while let Some(v) = actual {
        if v.handle_ptr() == cuaderno.handle_ptr() {
            return false;
        }
        if v.get_class_name().as_deref() == Some("wxNotebook") {
            return true;
        }
        actual = v.get_parent();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_pestanas_dan_la_vuelta() {
        assert_eq!(pestana_vecina(0, 9, true), 1);
        assert_eq!(pestana_vecina(8, 9, true), 0);
        assert_eq!(pestana_vecina(0, 9, false), 8);
        assert_eq!(pestana_vecina(3, 9, false), 2);
        assert_eq!(pestana_vecina(0, 0, true), 0);
    }

    fn accion(atajo: Option<&'static str>, tecla_local: Option<&'static str>) -> Accion {
        Accion {
            etiqueta: "Eliminar",
            atajo,
            tecla_local,
            inicia_grupo: false,
            ejecutar: Rc::new(|| {}),
        }
    }

    #[test]
    fn al_salir_primero_se_pregunta_por_la_operacion_en_curso() {
        // Si se decide no salir por la operación, a las secciones no se
        // les pregunta nada: no llegan a descartar cambios sin guardar.
        let consultadas = std::cell::Cell::new(0);
        let secciones = || {
            consultadas.set(consultadas.get() + 1);
            true
        };
        assert!(!confirmar_salida(Some("Subir"), |tarea| {
            assert_eq!(tarea, "Subir");
            false
        }, secciones));
        assert_eq!(consultadas.get(), 0);
        assert!(confirmar_salida(Some("Subir"), |_| true, secciones));
        assert_eq!(consultadas.get(), 1);
        // Sin operación en curso solo deciden las secciones.
        assert!(confirmar_salida(None, |_| unreachable!(), secciones));
        assert!(!confirmar_salida(None, |_| unreachable!(), || false));
    }

    #[test]
    fn la_tecla_de_acceso_es_la_letra_tras_el_ampersand() {
        assert_eq!(tecla_de_acceso("&Archivo"), Some('a'));
        assert_eq!(tecla_de_acceso("Re&nombrar…"), Some('n'));
        assert_eq!(tecla_de_acceso("Altas && bajas"), None);
        assert_eq!(tecla_de_acceso("Sin tecla"), None);
        assert_eq!(
            teclas_repetidas(&["&Uno", "&Dos", "D&uo", "&Unir"]),
            vec!['u']
        );
    }

    #[test]
    fn terceros_junto_al_ejecutable_o_en_recursos_de_la_app() {
        use std::path::{Path, PathBuf};
        assert_eq!(
            ruta_terceros(Path::new("/opt/panel/panel-admin")),
            PathBuf::from("/opt/panel/TERCEROS.md")
        );
        assert_eq!(
            ruta_terceros(Path::new(
                "/Applications/Panel.app/Contents/MacOS/panel-admin"
            )),
            PathBuf::from("/Applications/Panel.app/Contents/Resources/TERCEROS.md")
        );
    }

    #[test]
    fn el_atajo_de_ventana_va_tras_un_tabulador() {
        assert_eq!(rotulo_de_menu(&accion(Some("F5"), None)), "Eliminar\tF5");
    }

    #[test]
    fn la_tecla_local_va_entre_parentesis() {
        assert_eq!(
            rotulo_de_menu(&accion(None, Some("Supr"))),
            "Eliminar (Supr)"
        );
    }

    #[test]
    fn sin_atajo_queda_solo_la_etiqueta() {
        assert_eq!(rotulo_de_menu(&accion(None, None)), "Eliminar");
    }
}

