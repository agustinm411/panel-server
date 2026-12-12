//! La ventana principal: lista de secciones, contenido, menús y estado.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use remoto::conexion::Conexion;
use remoto::tareas::Tareas;
use wxdragon::prelude::*;

use crate::anuncio::Anunciador;
use crate::{dialogos, estilo, hilo, pantalla_conexion};

pub const NOMBRE_PROGRAMA: &str = "Panel de Administración";

/// Cada cuánto se atienden los resultados de los hilos de trabajo y las
/// novedades de las tareas, en milisegundos.
const PERIODO_ATENCION: i32 = 50;

const ID_SECCION: Id = ID_HIGHEST + 1;
const ID_ALTERNAR_FOCO: Id = ID_HIGHEST + 50;
const ID_ACCION: Id = ID_HIGHEST + 100;

/// Posición del menú «Acciones» en la barra.
const MENU_ACCIONES: usize = 2;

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
    pub ejecutar: Rc<dyn Fn()>,
}

/// Un paso de la autoprueba. Se llama en cada vuelta hasta que devuelve
/// `Ok(true)`; `Err` hace fallar la autoprueba.
pub type Prueba = Box<dyn FnMut() -> Result<bool, String>>;

/// Lo que se hace con una conexión recién abierta.
type AlConectar = Rc<dyn Fn(Arc<Conexion>)>;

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
    /// Se llama cada vez que la sección pasa a ser la visible.
    pub al_mostrar: Option<Rc<dyn Fn()>>,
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
    oyentes_tareas: Oyentes,
}

impl Contexto {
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
    /// La vista principal: lista de secciones y contenido.
    divisor: SplitterWindow,
    /// La vista «Conectar a un servidor», si el programa la tiene.
    conexion: Option<SeccionCreada>,
    /// Se está viendo la vista de conexión y no la principal.
    en_conexion: Cell<bool>,
    /// La conexión abierta.
    abierta: RefCell<Option<Arc<Conexion>>>,
    lista: ListBox,
    contenedor: Panel,
    anunciador: Anunciador,
    nombres: Vec<&'static str>,
    creadas: Vec<SeccionCreada>,
    actual: Cell<usize>,
}

impl Estado {
    fn mostrar(&self, indice: usize, anunciar: bool) {
        if indice >= self.creadas.len() {
            return;
        }
        // Si el foco estaba en el contenido, sigue en el contenido: no puede
        // quedarse en un control de la sección que se oculta.
        let seguir_en_contenido = self.marco.is_shown() && indice != self.actual.get() && !self.lista.has_focus();
        for (i, seccion) in self.creadas.iter().enumerate() {
            seccion.panel.show(i == indice);
        }
        self.actual.set(indice);
        self.contenedor.layout();
        if self.lista.get_selection() != Some(indice as u32) {
            self.lista.set_selection(indice as u32, true);
        }
        self.marco.set_title(&format!("{} — {NOMBRE_PROGRAMA}", self.nombres[indice]));
        self.poner_menu_acciones(&self.creadas[indice].acciones);
        if anunciar {
            self.anunciador.anunciar(self.nombres[indice]);
        }
        if let Some(al_mostrar) = &self.creadas[indice].al_mostrar {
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
        let seccion = &self.creadas[indice];
        seccion.foco.set_focus();
        if !seccion.foco.has_focus() {
            seccion.panel.set_focus();
        }
    }

    /// Pasa a la vista «Conectar a un servidor».
    fn mostrar_conexion(&self) {
        let Some(vista) = &self.conexion else {
            return;
        };
        self.en_conexion.set(true);
        self.divisor.show(false);
        vista.panel.show(true);
        self.raiz.layout();
        self.marco.set_title(&format!("{} — {NOMBRE_PROGRAMA}", pantalla_conexion::TITULO));
        self.poner_menu_acciones(&vista.acciones);
        if let Some(al_mostrar) = &vista.al_mostrar {
            al_mostrar();
        }
        vista.foco.set_focus();
    }

    /// Las acciones de lo que se está viendo.
    fn acciones(&self) -> &[Accion] {
        match &self.conexion {
            Some(vista) if self.en_conexion.get() => &vista.acciones,
            _ => self.creadas.get(self.actual.get()).map_or(&[], |seccion| &seccion.acciones),
        }
    }

    fn poner_menu_acciones(&self, acciones: &[Accion]) {
        let Some(barra) = self.marco.get_menu_bar() else {
            return;
        };
        let menu = Menu::builder().build();
        for (i, accion) in acciones.iter().enumerate() {
            menu.append(ID_ACCION + i as Id, &rotulo_de_menu(accion), "", ItemKind::Normal);
        }
        if acciones.is_empty()
            && let Some(item) = menu.append(ID_ACCION, "(Esta sección no tiene acciones)", "", ItemKind::Normal)
        {
            item.enable(false);
        }
        if let Some(mut anterior) = barra.replace(MENU_ACCIONES, menu, R_ACCIONES) {
            anterior.destroy_menu();
        }
    }

    fn ejecutar_accion(&self, indice: usize) {
        let accion = self.acciones().get(indice).map(|a| a.ejecutar.clone());
        if let Some(ejecutar) = accion {
            ejecutar();
        }
    }

    fn alternar_foco(&self) {
        if self.en_conexion.get() || self.creadas.is_empty() {
            return;
        }
        if self.lista.has_focus() {
            self.enfocar_contenido(self.actual.get());
        } else {
            self.lista.set_focus();
        }
    }
}

const R_ARCHIVO: &str = "&Archivo";
const R_SECCION: &str = "&Sección";
const R_ACCIONES: &str = "A&cciones";
const R_AYUDA: &str = "A&yuda";
const R_SECCIONES: &str = "Secci&ones";

/// Los rótulos con tecla de acceso que están a la vista en toda sección.
pub const ROTULOS: &[&str] = &[R_ARCHIVO, R_SECCION, R_ACCIONES, R_AYUDA, R_SECCIONES];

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
    match (accion.atajo, accion.tecla_local) {
        (Some(atajo), _) => format!("{}\t{atajo}", accion.etiqueta),
        (None, Some(tecla)) => format!("{} ({tecla})", accion.etiqueta),
        (None, None) => accion.etiqueta.to_string(),
    }
}

/// Hay novedades de tareas sin atender. Lo marca el hilo de cada tarea.
static TAREAS_CON_NOVEDADES: AtomicBool = AtomicBool::new(false);

/// Abre la ventana. En modo programa empieza en la pantalla de conexión;
/// con las secciones de ensayo, en la de índice `inicial`. Con
/// `autoprueba`, la ventana se recorre sola, informa el resultado por la
/// salida y se cierra.
pub fn abrir(modo: Modo, inicial: usize, autoprueba: bool) {
    let (secciones, con_conexion) = match modo {
        Modo::Programa => (Vec::new(), true),
        Modo::Prototipo(secciones) => (secciones, false),
    };
    hilo::iniciar();
    if autoprueba {
        dialogos::automatizar(false);
    }

    let (ancho, alto) = estilo::TAMANO_INICIAL;
    let marco = Frame::builder().with_title(NOMBRE_PROGRAMA).with_size(Size::new(ancho, alto)).build();
    let (ancho_minimo, alto_minimo) = estilo::TAMANO_MINIMO;
    marco.set_min_size(Size::new(ancho_minimo, alto_minimo));

    let barra_estado = marco.create_status_bar(1, 0, ID_ANY as Id, "estado");
    let anunciador = Anunciador::nuevo(&marco, &barra_estado);
    let tareas = Arc::new(Tareas::nuevas(|_| TAREAS_CON_NOVEDADES.store(true, Ordering::SeqCst)));
    let contexto = Contexto {
        marco,
        anunciador: anunciador.clone(),
        tareas: tareas.clone(),
        oyentes_tareas: Rc::new(RefCell::new(Vec::new())),
    };

    // --- Lista de secciones a la izquierda, contenido a la derecha -------
    let raiz = Panel::builder(&marco).build();
    let caja_raiz = BoxSizer::builder(Orientation::Vertical).build();
    let divisor = SplitterWindow::builder(&raiz).with_style(SplitterWindowStyle::LiveUpdate).build();
    let lateral = Panel::builder(&divisor).build();
    let caja_lateral = BoxSizer::builder(Orientation::Vertical).build();
    let rotulo = StaticText::builder(&lateral).with_label(R_SECCIONES).build();
    let lista = ListBox::builder(&lateral).build();
    caja_lateral.add(
        &rotulo,
        0,
        SizerFlag::Left | SizerFlag::Top | SizerFlag::Right,
        estilo::MARGEN,
    );
    caja_lateral.add_spacer(estilo::SEPARACION);
    caja_lateral.add(
        &lista,
        1,
        SizerFlag::Left | SizerFlag::Bottom | SizerFlag::Expand,
        estilo::MARGEN,
    );
    lateral.set_sizer(caja_lateral, true);

    let contenedor = Panel::builder(&divisor).build();
    let caja_contenido = BoxSizer::builder(Orientation::Vertical).build();
    let mut creadas = Vec::new();
    let mut nombres = Vec::new();
    for seccion in &secciones {
        let creada = (seccion.crear)(&contenedor, &contexto);
        caja_contenido.add(&creada.panel, 1, SizerFlag::Expand | SizerFlag::All, estilo::MARGEN);
        creada.panel.show(false);
        lista.append(seccion.nombre);
        nombres.push(seccion.nombre);
        creadas.push(creada);
    }
    contenedor.set_sizer(caja_contenido, true);
    divisor.split_vertically(&lateral, &contenedor, estilo::ANCHO_LISTA_SECCIONES);
    divisor.set_minimum_pane_size(140);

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
        divisor.show(false);
    }
    caja_raiz.add(&divisor, 1, SizerFlag::Expand, 0);
    raiz.set_sizer(caja_raiz, true);

    // --- Menús -----------------------------------------------------------
    let menu_archivo = Menu::builder().build();
    menu_archivo.append(ID_EXIT, "&Salir\tCtrl+Q", "", ItemKind::Normal);
    let menu_seccion = Menu::builder().build();
    for (i, nombre) in nombres.iter().enumerate().take(9) {
        menu_seccion.append(ID_SECCION + i as Id, &format!("{nombre}\tCtrl+{}", i + 1), "", ItemKind::Normal);
    }
    if nombres.is_empty() {
        if let Some(item) =
            menu_seccion.append(ID_SECCION, "(Conéctese a un servidor para ver las secciones)", "", ItemKind::Normal)
        {
            item.enable(false);
        }
    } else {
        menu_seccion.append_separator();
        menu_seccion.append(
            ID_ALTERNAR_FOCO,
            "Pasar de la lista de secciones al contenido\tF6",
            "",
            ItemKind::Normal,
        );
    }
    let menu_ayuda = Menu::builder().build();
    menu_ayuda.append(ID_ABOUT, "&Acerca de", "", ItemKind::Normal);
    let barra_menus = MenuBar::builder()
        .append(menu_archivo, R_ARCHIVO)
        .append(menu_seccion, R_SECCION)
        .append(Menu::builder().build(), R_ACCIONES)
        .append(menu_ayuda, R_AYUDA)
        .build();
    marco.set_menu_bar(barra_menus);

    // Las pruebas de cada sección se sacan antes de compartir el estado.
    let mut pruebas: Vec<(Option<usize>, Prueba)> = Vec::new();
    if let Some(vista) = vista_conexion.as_mut() {
        for prueba in vista.pruebas.drain(..) {
            pruebas.push((None, prueba));
        }
    }
    for (i, creada) in creadas.iter_mut().enumerate() {
        for prueba in creada.pruebas.drain(..) {
            pruebas.push((Some(i), prueba));
        }
    }

    let cantidad = creadas.len();
    let estado = Rc::new(Estado {
        marco,
        raiz,
        divisor,
        conexion: vista_conexion,
        en_conexion: Cell::new(false),
        abierta: RefCell::new(None),
        lista,
        contenedor,
        anunciador,
        nombres,
        creadas,
        actual: Cell::new(0),
    });

    // Al conectar, la ventana se queda con la conexión.
    let e = Rc::downgrade(&estado);
    al_conectar.replace(Some(Rc::new(move |conexion| {
        if let Some(e) = e.upgrade() {
            e.abierta.replace(Some(conexion));
        }
    })));

    let e = estado.clone();
    lista.on_selection_changed(move |evento| {
        if let Some(indice) = evento.get_selection()
            && indice >= 0
            && indice as usize != e.actual.get()
        {
            e.mostrar(indice as usize, true);
        }
    });

    // Enter en la lista pasa al contenido de la sección elegida.
    let e = estado.clone();
    lista.on_key_down(move |evento| {
        if let WindowEventData::Keyboard(tecla) = &evento
            && matches!(
                tecla.get_key_code(),
                Some(wxdragon::keycode::WXK_RETURN | wxdragon::keycode::WXK_NUMPAD_ENTER)
            )
        {
            e.enfocar_contenido(e.actual.get());
            evento.skip(false);
        }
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
                    "{NOMBRE_PROGRAMA} {}\n\nSoftware propietario. Los avisos de las bibliotecas de \
                     terceros están en el archivo:\n{}",
                    env!("CARGO_PKG_VERSION"),
                    std::env::current_exe()
                        .map(|exe| ruta_terceros(&exe).display().to_string())
                        .unwrap_or_else(|_| "TERCEROS.md".to_string())
                ),
            );
        } else if id == ID_ALTERNAR_FOCO {
            e.alternar_foco();
        } else if (ID_SECCION..ID_SECCION + cantidad as Id).contains(&id) {
            e.mostrar((id - ID_SECCION) as usize, true);
        } else if id >= ID_ACCION {
            e.ejecutar_accion((id - ID_ACCION) as usize);
        }
    });

    // --- Cerrar con una tarea en curso ------------------------------------
    let t = tareas.clone();
    marco.on_close(move |datos| {
        let WindowEventData::General(evento) = &datos else {
            datos.skip(true);
            return;
        };
        if evento.can_veto()
            && let Some(tarea) = t.en_curso().first()
        {
            let texto = format!(
                "Hay una operación en curso: {}. Si cierra el programa se interrumpe. \
                 ¿Cerrar de todos modos?",
                tarea.titulo()
            );
            if !dialogos::confirmar(&marco, "Cerrar", &texto, "Cerrar") {
                evento.veto();
                return;
            }
        }
        datos.skip(true);
    });

    // --- Atención periódica: hilos de trabajo, tareas y autoprueba --------
    let reloj = Rc::new(Timer::new(&marco));
    let oyentes = contexto.oyentes_tareas.clone();
    let mut prueba = autoprueba.then(|| Autoprueba::nueva(estado.clone(), tareas.clone(), pruebas));
    let reloj_vivo = reloj.clone();
    let tareas_reloj = tareas.clone();
    let ultimo_aviso = Cell::new(Instant::now());
    reloj.on_tick(move |_| {
        let _ = &reloj_vivo;
        // Sin novedades también se avisa una vez por segundo mientras haya
        // tareas corriendo, para que el tiempo transcurrido avance.
        let novedades = TAREAS_CON_NOVEDADES.swap(false, Ordering::SeqCst);
        let toca = tareas_reloj.hay_en_curso() && ultimo_aviso.get().elapsed() >= Duration::from_secs(1);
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
    reloj.start(PERIODO_ATENCION, false);

    // Los resultados de los trabajos en fondo van por un reloj propio: una
    // continuación puede abrir un diálogo, y mientras está abierto este
    // reloj no vuelve a entrar, pero el de las tareas sigue andando.
    let reloj_hilos = Rc::new(Timer::new(&marco));
    let reloj_vivo = reloj_hilos.clone();
    reloj_hilos.on_tick(move |_| {
        let _ = &reloj_vivo;
        hilo::atender();
    });
    reloj_hilos.start(PERIODO_ATENCION, false);

    if con_conexion {
        marco.show(true);
        marco.centre();
        estado.mostrar_conexion();
    } else {
        estado.mostrar(inicial.min(cantidad.saturating_sub(1)), false);
        marco.show(true);
        marco.centre();
        estado.lista.set_focus();
    }
}

/// Recorre la ventana sola para comprobar que arma y responde.
struct Autoprueba {
    estado: Rc<Estado>,
    tareas: Arc<Tareas>,
    pruebas: Vec<(Option<usize>, Prueba)>,
    paso: usize,
    vista_revisada: bool,
    inicio: Instant,
    ultima_vuelta: Instant,
    mayor_pausa: Duration,
    terminada: bool,
}

/// Tiempo máximo que la interfaz puede pasar sin atender eventos.
const PAUSA_MAXIMA: Duration = Duration::from_millis(500);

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
            vista_revisada: false,
            inicio: ahora,
            ultima_vuelta: ahora,
            mayor_pausa: Duration::ZERO,
            terminada: false,
        }
    }

    fn avanzar(&mut self) {
        if self.terminada {
            return;
        }
        let ahora = Instant::now();
        self.mayor_pausa = self.mayor_pausa.max(ahora - self.ultima_vuelta);
        if let Err(motivo) = self.vuelta() {
            self.terminar(Err(motivo));
        }
        // El tiempo de la propia prueba no cuenta como pausa de la interfaz.
        self.ultima_vuelta = Instant::now();
    }

    fn vuelta(&mut self) -> Result<(), String> {
        if self.inicio.elapsed() > DURACION_MAXIMA {
            return Err(format!("no terminó en {} s (paso {})", DURACION_MAXIMA.as_secs(), self.paso));
        }
        let secciones = self.estado.creadas.len();

        // Primero se recorren todas las secciones.
        if self.paso < secciones {
            let indice = self.paso;
            let repetidas = teclas_repetidas(
                &ROTULOS.iter().chain(&self.estado.creadas[indice].rotulos).copied().collect::<Vec<_>>(),
            );
            if !repetidas.is_empty() {
                return Err(format!(
                    "en «{}» se repiten las teclas de acceso {repetidas:?}",
                    self.estado.nombres[indice]
                ));
            }
            // Con el foco en el contenido, cambiar de sección lo deja en el
            // primer control de la nueva, no en uno que ya no se ve.
            let anterior = self.estado.actual.get();
            self.estado.creadas[anterior].foco.set_focus();
            let habia_foco = self.estado.creadas[anterior].foco.has_focus();
            self.estado.mostrar(indice, true);
            // Donde el primer control no acepta el foco, alcanza con que
            // no se haya quedado en la sección anterior.
            let nuevo = &self.estado.creadas[indice].foco;
            let quedo_bien = if nuevo.can_accept_focus() {
                nuevo.has_focus()
            } else {
                !self.estado.creadas[anterior].foco.has_focus()
            };
            if habia_foco && indice != anterior && !quedo_bien {
                return Err(format!(
                    "al pasar a «{}» el foco no quedó en su primer control",
                    self.estado.nombres[indice]
                ));
            }
            let esperado = format!("{} — {NOMBRE_PROGRAMA}", self.estado.nombres[indice]);
            if self.estado.marco.get_title() != esperado {
                return Err(format!("el título no cambió a «{esperado}»"));
            }
            if !self.estado.creadas[indice].panel.is_shown() {
                return Err(format!("la sección «{}» no se mostró", self.estado.nombres[indice]));
            }
            self.paso += 1;
            return Ok(());
        }

        // Luego las pruebas de la vista de conexión y de cada sección, en
        // orden.
        if self.paso == secciones && !self.vista_revisada {
            self.vista_revisada = true;
            self.revisar_vista_conexion()?;
        }
        if let Some((indice, prueba)) = self.pruebas.get_mut(self.paso - secciones) {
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

        // Por último, cerrar con una tarea corriendo tiene que preguntar.
        self.probar_cierre()?;
        if self.mayor_pausa > PAUSA_MAXIMA {
            return Err(format!(
                "la interfaz estuvo {} ms sin atender eventos",
                self.mayor_pausa.as_millis()
            ));
        }
        self.terminar(Ok(()));
        Ok(())
    }

    /// La vista de conexión, si es la que se ve: título, teclas de acceso
    /// y foco.
    fn revisar_vista_conexion(&self) -> Result<(), String> {
        let Some(vista) = self.estado.conexion.as_ref().filter(|_| self.estado.en_conexion.get()) else {
            return Ok(());
        };
        let repetidas = teclas_repetidas(&ROTULOS.iter().chain(&vista.rotulos).copied().collect::<Vec<_>>());
        if !repetidas.is_empty() {
            return Err(format!("en la pantalla de conexión se repiten las teclas de acceso {repetidas:?}"));
        }
        let esperado = format!("{} — {NOMBRE_PROGRAMA}", pantalla_conexion::TITULO);
        if self.estado.marco.get_title() != esperado {
            return Err(format!("el título no es «{esperado}»"));
        }
        if !vista.panel.is_shown() || self.estado.divisor.is_shown() {
            return Err("al abrir no se ve la pantalla de conexión, o se ve también la lista de secciones".into());
        }
        if vista.foco.can_accept_focus() && !vista.foco.has_focus() {
            return Err("al abrir el foco no quedó en el servidor".into());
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
                Err(remoto::tareas::ErrorTarea::Cancelada("Operación cancelada".into()))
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
            otros => Err(format!("al cerrar con una tarea en curso no se pidió confirmación: {otros:?}")),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn accion(atajo: Option<&'static str>, tecla_local: Option<&'static str>) -> Accion {
        Accion { etiqueta: "Eliminar", atajo, tecla_local, ejecutar: Rc::new(|| {}) }
    }

    #[test]
    fn la_tecla_de_acceso_es_la_letra_tras_el_ampersand() {
        assert_eq!(tecla_de_acceso("&Archivo"), Some('a'));
        assert_eq!(tecla_de_acceso("Re&nombrar…"), Some('n'));
        assert_eq!(tecla_de_acceso("Altas && bajas"), None);
        assert_eq!(tecla_de_acceso("Sin tecla"), None);
        assert_eq!(teclas_repetidas(&["&Uno", "&Dos", "D&uo", "&Unir"]), vec!['u']);
    }

    #[test]
    fn terceros_junto_al_ejecutable_o_en_recursos_de_la_app() {
        use std::path::{Path, PathBuf};
        assert_eq!(
            ruta_terceros(Path::new("/opt/panel/panel-admin")),
            PathBuf::from("/opt/panel/TERCEROS.md")
        );
        assert_eq!(
            ruta_terceros(Path::new("/Applications/Panel.app/Contents/MacOS/panel-admin")),
            PathBuf::from("/Applications/Panel.app/Contents/Resources/TERCEROS.md")
        );
    }

    #[test]
    fn el_atajo_de_ventana_va_tras_un_tabulador() {
        assert_eq!(rotulo_de_menu(&accion(Some("F5"), None)), "Eliminar\tF5");
    }

    #[test]
    fn la_tecla_local_va_entre_parentesis() {
        assert_eq!(rotulo_de_menu(&accion(None, Some("Supr"))), "Eliminar (Supr)");
    }

    #[test]
    fn sin_atajo_queda_solo_la_etiqueta() {
        assert_eq!(rotulo_de_menu(&accion(None, None)), "Eliminar");
    }
}
