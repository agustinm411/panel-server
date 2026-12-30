//! Sección «Discos»: la tabla de discos y particiones,
//! y lo que se puede hacer con cada uno (reconocer cambios, ampliar,
//! montar, desmontar, formatear).
//!
//! Qué se puede hacer con cada fila, y por qué no, lo dice `nucleo::discos`;
//! los comandos los arma `remoto::operaciones::discos`, que vuelve a leer
//! el estado antes de tocar nada. Aquí solo se elige y se confirma.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use nucleo::comando::CONEXION_PERDIDA;
use nucleo::discos::{Accion as AccionDisco, COLUMNAS, Fila};
use remoto::conexion::Conexion;
use remoto::error::ErrorRemoto;
use remoto::operaciones::ErrorOperacion;
use remoto::operaciones::discos::{self as operaciones, DatosFormatear, DatosMontar, Hecho, Trabajo, VistaPrevia};
use remoto::tareas::{Estado, Tarea};
use serde_json::json;
use wxdragon::prelude::*;

use crate::hilo::Vigencia;
use crate::panel_tarea::{self, PanelTarea};
use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};
use crate::{dialogos, dialogos_discos, estilo};

pub const NOMBRE: &str = "Discos";

/// Un disco con dos particiones, para las pruebas.
pub(crate) const EJEMPLO: &str = concat!(
    "==LSBLK==\n",
    r#"NAME="sda" KNAME="sda" PKNAME="" TYPE="disk" SIZE="21474836480" FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="0""#,
    "\n",
    r#"NAME="sda1" KNAME="sda1" PKNAME="sda" TYPE="part" SIZE="10240000000" FSTYPE="ext4" MOUNTPOINT="/" LABEL="" "#,
    r#"UUID="1111-aaaa" RO="0""#,
    "\n",
    r#"NAME="sda2" KNAME="sda2" PKNAME="sda" TYPE="part" SIZE="5120000000" FSTYPE="ext4" MOUNTPOINT="" "#,
    r#"LABEL="datos" UUID="2222-bbbb" RO="0""#,
    "\n",
    "==PARTICIONES==\nsda1 1 2048 20000000\nsda2 2 20002048 10000000\n",
    "==DF==\n==FSTAB==\nUUID=1111-aaaa / ext4 defaults 0 1\n",
    "==HERRAMIENTAS==\ngrowpart\nresize2fs\ne2fsck\n",
);

pub(crate) fn filas_de_ejemplo() -> Vec<Fila> {
    nucleo::discos::leer(EJEMPLO).filas
}

/// Las operaciones de discos comparten grupo: corre una sola a la vez.
const GRUPO: &str = "discos";

const R_ACTUALIZAR: &str = "Act&ualizar";
const R_RECONOCER: &str = "&Reconocer cambios";
const R_AMPLIAR: &str = "Am&pliar";
const R_MONTAR: &str = "&Montar";
const R_DESMONTAR: &str = "&Desmontar";
const R_FORMATEAR: &str = "&Formatear";
const R_TABLA: &str = "D&iscos y particiones:";

/// Los rótulos con tecla de acceso de la sección, con los del panel de
/// la operación.
pub const ROTULOS: &[&str] = &[
    R_ACTUALIZAR,
    R_RECONOCER,
    R_AMPLIAR,
    R_MONTAR,
    R_DESMONTAR,
    R_FORMATEAR,
    R_TABLA,
    panel_tarea::R_SALIDA,
    panel_tarea::R_CANCELAR,
];

/// Ancho inicial de cada columna de [`COLUMNAS`].
const ANCHOS: [i32; 8] = [170, 90, 90, 150, 170, 220, 110, 130];

const LEYENDO: &str = "Leyendo los discos…";
const TITULO_LISTA: &str = "No se pudo leer la lista de discos";
const TITULO_RECONOCER: &str = "Reconocer cambios";

/// Los botones de la sección.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boton {
    Actualizar,
    Reconocer,
    /// Una acción sobre la fila elegida.
    Sobre(AccionDisco),
}

/// Lo que, además de la fila elegida, decide qué se puede hacer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Situacion {
    /// Hay una operación de discos en curso.
    pub ocupado: bool,
    /// Se trabaja dentro de un contenedor: los discos son del servidor.
    pub en_contenedor: bool,
    /// La conexión se cayó.
    pub perdida: bool,
}

/// Si el botón se puede usar.
pub fn habilitado(boton: Boton, fila: Option<&Fila>, situacion: Situacion) -> bool {
    let libre = !situacion.ocupado && !situacion.en_contenedor && !situacion.perdida;
    match boton {
        Boton::Actualizar => !situacion.ocupado,
        Boton::Reconocer => libre,
        Boton::Sobre(accion) => libre && fila.is_some_and(|fila| fila.acciones.motivo(accion).is_none()),
    }
}

/// Lo que se dice debajo de la tabla: por qué no se puede lo que no se
/// puede con la fila elegida.
pub fn texto_detalle(fila: Option<&Fila>, aviso: Option<&str>, perdida: bool) -> String {
    match aviso {
        _ if perdida => CONEXION_PERDIDA.to_owned(),
        Some(aviso) => aviso.to_owned(),
        None => nucleo::discos::detalle(fila),
    }
}

/// Lo que encabeza la lista de comandos que se van a ejecutar.
pub fn encabezado_vista(avisos: &[String]) -> String {
    let avisos = if avisos.is_empty() { String::new() } else { format!("{} ", avisos.join(" ")) };
    format!("{avisos}Se ejecutará lo siguiente como root. ¿Continuar?")
}

pub fn texto_cantidad(filas: usize) -> String {
    format!("{filas} discos y particiones.")
}

/// Cuántas operaciones tienen ocupada la sección. Es una cuenta y no un sí
/// o no: si dos se superponen, la primera en terminar no la deja libre.
#[derive(Default)]
struct Ocupacion(Cell<u32>);

impl Ocupacion {
    fn tomar(&self) {
        self.0.set(self.0.get() + 1);
    }

    fn soltar(&self) {
        self.0.set(self.0.get().saturating_sub(1));
    }

    fn hay(&self) -> bool {
        self.0.get() > 0
    }
}

struct Discos {
    contexto: Contexto,
    panel: Panel,
    lista: ListCtrl,
    detalle: StaticText,
    /// Lo que dice el detalle, sin los saltos de renglón que se le agregan.
    dicho: RefCell<String>,
    botones: [(Boton, Button); 6],
    panel_tarea: PanelTarea,
    filas: RefCell<Vec<Fila>>,
    /// Por qué no hay discos, cuando se trabaja dentro de un contenedor.
    aviso: RefCell<Option<String>>,
    /// El contenedor (o ninguno) del que se pidió lo que se muestra.
    pedido_en: RefCell<Option<String>>,
    ocupacion: Ocupacion,
    /// Se está rehaciendo la tabla: los cambios de selección no cuentan.
    armando: Cell<bool>,
    /// Solo vale la respuesta del último pedido de la lista.
    vigencia: Vigencia,
    /// La ampliación o el formateo que se está siguiendo.
    siguiendo: RefCell<Option<Arc<Tarea>>>,
}

impl Discos {
    fn anunciar(&self, texto: &str) {
        self.contexto.anunciador.anunciar(texto);
    }

    fn situacion(&self) -> Situacion {
        let resumen = self.contexto.sesion.resumen();
        Situacion {
            ocupado: self.ocupacion.hay(),
            en_contenedor: self.aviso.borrow().is_some(),
            perdida: resumen.descripcion.is_some() && !resumen.activa,
        }
    }

    fn elegida(&self) -> Option<Fila> {
        let indice = self.lista.get_first_selected_item();
        if indice < 0 {
            return None;
        }
        self.filas.borrow().get(indice as usize).cloned()
    }

    fn texto_detalle(&self, fila: Option<&Fila>) -> String {
        texto_detalle(fila, self.aviso.borrow().as_deref(), self.situacion().perdida)
    }

    /// Activa los botones según la fila elegida y explica debajo por qué no
    /// se puede lo que no se puede. `contar` lo anuncia (al cambiar de fila).
    fn actualizar_disponibilidad(&self, contar: bool) {
        let fila = self.elegida();
        let situacion = self.situacion();
        for (boton, control) in &self.botones {
            let si = habilitado(*boton, fila.as_ref(), situacion);
            // Un botón deshabilitado no puede quedarse con el foco.
            if !si && control.has_focus() {
                self.lista.set_focus();
            }
            control.enable(si);
        }
        let detalle = self.texto_detalle(fila.as_ref());
        // Solo se toca si cambió: reescribirlo hace que el lector lo repita.
        if *self.dicho.borrow() != detalle {
            self.detalle.set_label(&detalle);
            // Los motivos pueden ser largos: se parten al ancho de la tabla.
            let ancho = self.lista.get_size().width;
            if ancho > 0 {
                self.detalle.wrap(ancho);
            }
            self.dicho.replace(detalle.clone());
            self.panel.layout();
        }
        if contar && !detalle.is_empty() {
            self.anunciar(&detalle);
        }
    }

    /// Rehace la tabla. La fila elegida sigue elegida si sigue estando.
    fn poner_filas(&self, filas: Vec<Fila>) {
        let elegido = self.elegida().map(|fila| fila.id);
        self.armando.set(true);
        self.lista.delete_all_items();
        for (i, fila) in filas.iter().enumerate() {
            let celdas = fila.celdas();
            self.lista.insert_item(i as i64, &celdas[0], None);
            for (columna, celda) in celdas.iter().enumerate().skip(1) {
                self.lista.set_item_text_by_column(i as i64, columna as i32, celda);
            }
        }
        let posicion = elegido.and_then(|id| filas.iter().position(|fila| fila.id == id));
        self.filas.replace(filas);
        if let Some(posicion) = posicion {
            let estado = ListItemState::Selected | ListItemState::Focused;
            self.lista.set_item_state(posicion as i64, estado, estado);
            self.lista.ensure_visible(posicion as i64);
        }
        self.armando.set(false);
        self.actualizar_disponibilidad(false);
    }

    fn ocupar(&self, si: bool) {
        if si {
            self.ocupacion.tomar();
        } else {
            self.ocupacion.soltar();
        }
        self.actualizar_disponibilidad(false);
    }

    /// Lee la lista de discos y la muestra.
    fn cargar(self: &Rc<Self>) {
        let ficha = self.vigencia.renovar();
        self.anunciar(LEYENDO);
        self.pedido_en.replace(self.contexto.sesion.resumen().contenedor);
        let yo = self.clone();
        self.contexto.sesion.operar(
            |conexion| operaciones::listar(conexion),
            move |resultado| {
                if !ficha.vigente() {
                    return;
                }
                match resultado {
                    Ok(lista) => {
                        let dicho = lista.aviso.clone().unwrap_or_else(|| texto_cantidad(lista.filas.len()));
                        yo.aviso.replace(lista.aviso);
                        yo.poner_filas(lista.filas);
                        yo.anunciar(&dicho);
                    }
                    Err(error) => yo.contexto.sesion.mostrar_fallo(TITULO_LISTA, &error),
                }
            },
        );
    }

    /// Si no hay otra operación de discos en curso. Si la hay, lo dice.
    fn libre(&self, titulo: &str) -> bool {
        match self.contexto.tareas.exigir_libre(GRUPO) {
            Ok(()) => true,
            Err(ocupada) => {
                dialogos::error(&self.contexto.marco, titulo, &ocupada.to_string());
                false
            }
        }
    }

    /// Una operación corta: la pide como root, muestra la salida y vuelve a
    /// dibujar la tabla con lo que leyó el servidor. Si falla, la salida
    /// que haya llegado también se muestra.
    fn operar(
        self: &Rc<Self>,
        titulo: String,
        trabajo: impl Fn(&Conexion) -> Result<Hecho, ErrorOperacion> + Send + Sync + 'static,
        despues: impl FnOnce(&Hecho) + 'static,
    ) {
        if !self.libre(&titulo) {
            return;
        }
        self.ocupar(true);
        self.anunciar(&format!("{titulo}…"));
        let yo = self.clone();
        self.contexto.sesion.operar_como_root(trabajo, move |resultado| {
            yo.ocupar(false);
            match resultado {
                // No se quiso o no se pudo elevar.
                None => {}
                Some(Ok(hecho)) => {
                    yo.panel_tarea.mostrar_resultado(&titulo, &hecho.mensaje, &hecho.salida);
                    yo.poner_filas(hecho.filas.clone());
                    yo.anunciar(&hecho.mensaje);
                    despues(&hecho);
                }
                Some(Err(error)) => {
                    if let ErrorOperacion::Fallo { salida, .. } = &error
                        && !salida.is_empty()
                    {
                        yo.panel_tarea.mostrar_resultado(&titulo, "Falló.", salida);
                    }
                    yo.contexto.sesion.mostrar_fallo(&titulo, &error);
                }
            }
        });
    }

    /// Lee el estado actual para armar la vista previa. Mientras tanto la
    /// sección queda ocupada y lo dice: entre el diálogo y la vista previa
    /// no se puede empezar otra operación.
    fn con_vista(
        self: &Rc<Self>,
        titulo: &str,
        leer: impl Fn(&Conexion) -> Result<VistaPrevia, ErrorOperacion> + Send + Sync + 'static,
        luego: impl FnOnce(Result<VistaPrevia, ErrorOperacion>) + 'static,
    ) {
        self.ocupar(true);
        self.anunciar(&format!("{titulo}: preparando…"));
        let yo = self.clone();
        self.contexto.sesion.operar(leer, move |resultado| {
            yo.ocupar(false);
            luego(resultado);
        });
    }

    /// Muestra los comandos que se van a ejecutar y pregunta.
    fn confirmar_vista(&self, vista: &VistaPrevia) -> bool {
        dialogos::confirmar_texto(
            &self.contexto.marco,
            &vista.titulo,
            &encabezado_vista(&vista.avisos),
            &vista.comandos.join("\n"),
            "Continuar",
        )
    }

    fn reconocer(self: &Rc<Self>) {
        let marco = self.contexto.marco;
        self.operar(
            TITULO_RECONOCER.to_owned(),
            |conexion| operaciones::reconocer(conexion),
            move |hecho| dialogos::mensaje(&marco, TITULO_RECONOCER, &hecho.mensaje),
        );
    }

    /// Un trabajo largo: se prepara como root (lee, valida) y corre como
    /// tarea, con la salida a la vista.
    fn lanzar(
        self: &Rc<Self>,
        titulo: String,
        preparar: impl Fn(&Conexion) -> Result<Trabajo, ErrorOperacion> + Send + Sync + 'static,
    ) {
        if !self.libre(&titulo) {
            return;
        }
        self.ocupar(true);
        let yo = self.clone();
        self.contexto.sesion.operar_como_root(preparar, move |resultado| {
            yo.ocupar(false);
            let trabajo = match resultado {
                None => return,
                Some(Err(error)) => return yo.contexto.sesion.mostrar_fallo(&titulo, &error),
                Some(Ok(trabajo)) => trabajo,
            };
            let Some(conexion) = yo.contexto.sesion.conexion() else {
                return;
            };
            let titulo_tarea = trabajo.titulo.clone();
            let lanzada = yo.contexto.tareas.lanzar(GRUPO, &titulo_tarea, false, move |tarea| {
                let fin = trabajo.correr(&*conexion, &mut |linea| tarea.agregar(linea))?;
                Ok(json!({ "estado": fin.estado, "encabezado": fin.encabezado }))
            });
            match lanzada {
                Ok(tarea) => yo.seguir(tarea),
                Err(ocupada) => dialogos::error(&yo.contexto.marco, &titulo, &ocupada.to_string()),
            }
        });
    }

    /// Pasa a seguir una ampliación o un formateo en el panel.
    fn seguir(&self, tarea: Arc<Tarea>) {
        self.panel_tarea.seguir(tarea.clone(), false);
        self.anunciar(&format!(
            "{}: en curso. La salida del servidor se ve en el panel de la operación.",
            tarea.titulo()
        ));
        self.siguiendo.replace(Some(tarea));
        self.ocupar(true);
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
        // El final abre un diálogo: va fuera del reloj de las tareas, y solo
        // si para entonces no se desconectó.
        let yo = self.clone();
        self.contexto.sesion.en_fondo(|_| Ok(()), move |_| yo.al_terminar(&tarea));
    }

    fn al_terminar(self: &Rc<Self>, tarea: &Tarea) {
        self.panel_tarea.refrescar();
        self.ocupar(false);
        // El resultado se cuenta enseguida: el panel ya no hace falta.
        if tarea.estado() == Estado::Terminada {
            self.panel_tarea.ocultar();
        }
        let titulo = tarea.titulo();
        if tarea.estado() != Estado::Terminada {
            self.anunciar(&format!("{titulo}: falló."));
            if tarea.conexion_perdida() {
                self.contexto.sesion.mostrar_error(titulo, &ErrorRemoto::ConexionPerdida);
            } else {
                dialogos::error(&self.contexto.marco, titulo, &tarea.error().unwrap_or_default());
            }
            return;
        }
        let resultado = tarea.resultado().unwrap_or_default();
        let texto = |clave: &str| resultado[clave].as_str().unwrap_or_default().to_owned();
        self.anunciar(&texto("estado"));
        dialogos::texto_largo(&self.contexto.marco, titulo, &texto("encabezado"), self.panel_tarea.salida().trim());
        // El tamaño cambió (o puede haber quedado a medias): se vuelve a leer.
        self.cargar();
    }

    fn ampliar(self: &Rc<Self>) {
        let Some(fila) = self.elegida() else {
            return;
        };
        let titulo = format!("Ampliar {}", fila.ruta);
        let (para_vista, para_trabajo) = (fila.id.clone(), fila.id);
        let yo = self.clone();
        self.con_vista(
            &titulo.clone(),
            move |conexion| operaciones::vista_previa_ampliar(conexion, &para_vista),
            move |resultado| match resultado {
                Err(error) => yo.contexto.sesion.mostrar_fallo(&titulo, &error),
                Ok(vista) => {
                    if yo.confirmar_vista(&vista) {
                        yo.lanzar(titulo, move |conexion| operaciones::preparar_ampliar(conexion, &para_trabajo));
                    }
                }
            },
        );
    }

    /// `previo` es lo que se había escrito, cuando el diálogo se vuelve a
    /// abrir porque no servía.
    fn montar(self: &Rc<Self>, previo: Option<DatosMontar>) {
        let Some(fila) = self.elegida() else {
            return;
        };
        let Some(datos) = dialogos_discos::pedir_montar(&self.contexto, &fila, previo.as_ref()) else {
            return;
        };
        let titulo = format!("Montar {}", fila.ruta);
        let para_vista = datos.clone();
        let yo = self.clone();
        self.con_vista(
            &titulo.clone(),
            move |conexion| operaciones::vista_previa_montar(conexion, &para_vista),
            move |resultado| match resultado {
                Err(error) => {
                    yo.contexto.sesion.mostrar_fallo(&titulo, &error);
                    if matches!(error, ErrorOperacion::Validacion(_)) {
                        yo.montar(Some(datos));
                    }
                }
                Ok(vista) => {
                    if yo.confirmar_vista(&vista) {
                        yo.operar(titulo, move |conexion| operaciones::montar(conexion, &datos), |_| {});
                    }
                }
            },
        );
    }

    fn desmontar(self: &Rc<Self>) {
        let Some(fila) = self.elegida() else {
            return;
        };
        let Some(quitar_fstab) = dialogos_discos::pedir_desmontar(&self.contexto.marco, &fila) else {
            return;
        };
        let id = fila.id;
        self.operar(
            format!("Desmontar {}", fila.ruta),
            move |conexion| operaciones::desmontar(conexion, &id, quitar_fstab),
            |_| {},
        );
    }

    fn formatear(self: &Rc<Self>, previo: Option<DatosFormatear>) {
        let Some(fila) = self.elegida() else {
            return;
        };
        let Some(datos) = dialogos_discos::pedir_formatear(&self.contexto.marco, &fila, previo.as_ref()) else {
            return;
        };
        let titulo = format!("Formatear {}", fila.ruta);
        let para_vista = datos.clone();
        let yo = self.clone();
        self.con_vista(
            &titulo.clone(),
            move |conexion| operaciones::vista_previa_formatear(conexion, &para_vista),
            move |resultado| match resultado {
                Err(error) => {
                    yo.contexto.sesion.mostrar_fallo(&titulo, &error);
                    if matches!(error, ErrorOperacion::Validacion(_)) {
                        yo.formatear(Some(datos));
                    }
                }
                Ok(vista) => {
                    if yo.confirmar_vista(&vista) {
                        yo.lanzar(titulo, move |conexion| operaciones::preparar_formatear(conexion, &datos));
                    }
                }
            },
        );
    }

    /// Lo pedido con un botón o desde el menú «Acciones». Desde el menú
    /// puede no corresponder: entonces se dice por qué.
    fn pedir(self: &Rc<Self>, boton: Boton) {
        let fila = self.elegida();
        if !habilitado(boton, fila.as_ref(), self.situacion()) {
            let motivo = if self.ocupacion.hay() {
                "Hay una operación de discos en curso.".to_owned()
            } else {
                self.texto_detalle(fila.as_ref())
            };
            return self.anunciar(&motivo);
        }
        match boton {
            Boton::Actualizar => self.cargar(),
            Boton::Reconocer => self.reconocer(),
            Boton::Sobre(AccionDisco::Ampliar) => self.ampliar(),
            Boton::Sobre(AccionDisco::Montar) => self.montar(None),
            Boton::Sobre(AccionDisco::Desmontar) => self.desmontar(),
            Boton::Sobre(AccionDisco::Formatear) => self.formatear(None),
        }
    }

    /// Al volver a la sección: se lee la lista y se retoma la operación
    /// que siga corriendo.
    fn al_mostrar(self: &Rc<Self>) {
        self.cargar();
        if self.siguiendo.borrow().is_none()
            && let Some(tarea) = self.contexto.tareas.del_grupo(GRUPO)
            && tarea.estado() == Estado::Corriendo
        {
            self.seguir(tarea);
        }
    }
}

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();

    // --- Botones ----------------------------------------------------------
    let fila_botones = BoxSizer::builder(Orientation::Horizontal).build();
    let botones = [
        (Boton::Actualizar, R_ACTUALIZAR),
        (Boton::Reconocer, R_RECONOCER),
        (Boton::Sobre(AccionDisco::Ampliar), R_AMPLIAR),
        (Boton::Sobre(AccionDisco::Montar), R_MONTAR),
        (Boton::Sobre(AccionDisco::Desmontar), R_DESMONTAR),
        (Boton::Sobre(AccionDisco::Formatear), R_FORMATEAR),
    ]
    .map(|(boton, rotulo)| {
        let control = Button::builder(&panel).with_label(rotulo).build();
        fila_botones.add(&control, 0, SizerFlag::Right, estilo::SEPARACION);
        (boton, control)
    });
    caja.add_sizer(&fila_botones, 0, SizerFlag::Bottom, estilo::SEPARACION);

    // --- La tabla ---------------------------------------------------------
    // El rótulo se crea justo antes que la tabla: de ahí sale su nombre.
    let rotulo_tabla = StaticText::builder(&panel).with_label(R_TABLA).build();
    let lista = ListCtrl::builder(&panel).with_style(ListCtrlStyle::Report | ListCtrlStyle::SingleSel).build();
    for (i, (titulo, ancho)) in COLUMNAS.iter().zip(ANCHOS).enumerate() {
        lista.insert_column(i as i64, titulo, ListColumnFormat::Left, ancho);
    }
    caja.add(&rotulo_tabla, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
    caja.add(&lista, 2, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
    let detalle = StaticText::builder(&panel).with_label("").build();
    caja.add(&detalle, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);

    // --- La última operación ----------------------------------------------
    lista.set_min_size(Size::new(-1, estilo::ALTO_LISTA));
    let panel_tarea = PanelTarea::nuevo(&panel, contexto, move || lista.set_focus());
    caja.add(&panel_tarea.panel(), 1, SizerFlag::Expand, 0);
    panel.set_sizer(caja, true);

    let discos = Rc::new(Discos {
        contexto: contexto.clone(),
        panel,
        lista,
        detalle,
        dicho: RefCell::new("\u{0}".to_owned()),
        botones,
        panel_tarea,
        filas: RefCell::default(),
        aviso: RefCell::default(),
        pedido_en: RefCell::default(),
        ocupacion: Ocupacion::default(),
        armando: Cell::new(false),
        vigencia: Vigencia::default(),
        siguiendo: RefCell::default(),
    });
    discos.actualizar_disponibilidad(false);

    for (boton, control) in &discos.botones {
        let (d, boton) = (discos.clone(), *boton);
        control.on_click(move |_| d.pedir(boton));
    }
    let d = discos.clone();
    lista.on_item_selected(move |_| {
        if !d.armando.get() {
            d.actualizar_disponibilidad(true);
        }
    });
    let d = discos.clone();
    lista.on_item_deselected(move |_| {
        if !d.armando.get() {
            d.actualizar_disponibilidad(false);
        }
    });
    let d = discos.clone();
    contexto.al_cambiar_tareas(move || d.revisar_tarea());
    // Al entrar o salir de un contenedor los discos son de otra máquina; al
    // caerse la conexión ya no se puede nada.
    let d = discos.clone();
    contexto.sesion.al_cambiar(move || {
        let resumen = d.contexto.sesion.resumen();
        if resumen.activa && resumen.contenedor != *d.pedido_en.borrow() && d.panel.is_shown() {
            d.cargar();
        } else {
            d.actualizar_disponibilidad(false);
        }
    });

    let accion = |etiqueta: &'static str, atajo: Option<&'static str>, boton: Boton| {
        let d = discos.clone();
        Accion { etiqueta, atajo, tecla_local: None, inicia_grupo: boton == Boton::Sobre(AccionDisco::Ampliar), ejecutar: Rc::new(move || d.pedir(boton)) }
    };
    let acciones = vec![
        accion("Actualizar", Some("F5"), Boton::Actualizar),
        accion("Reconocer cambios", None, Boton::Reconocer),
        accion("Ampliar", None, Boton::Sobre(AccionDisco::Ampliar)),
        accion("Montar", None, Boton::Sobre(AccionDisco::Montar)),
        accion("Desmontar", None, Boton::Sobre(AccionDisco::Desmontar)),
        accion("Formatear", None, Boton::Sobre(AccionDisco::Formatear)),
    ];

    let d = discos.clone();
    let al_mostrar: Rc<dyn Fn()> = Rc::new(move || d.al_mostrar());

    SeccionCreada {
        panel,
        acciones,
        foco: Rc::new(lista),
        rotulos: ROTULOS.to_vec(),
        otras_teclas: &[],
        al_mostrar: Some(al_mostrar),
        puede_salir: None,
        enfocar: None,
        pruebas: pruebas(&discos),
    }
}

/// Los pasos de la autoprueba, que corre sin conexión.
fn pruebas(discos: &Rc<Discos>) -> Vec<Prueba> {
    let sobre = |d: &Discos| -> Vec<bool> {
        d.botones.iter().filter(|(boton, _)| matches!(boton, Boton::Sobre(_))).map(|(_, c)| c.is_enabled()).collect()
    };

    let d = discos.clone();
    let vacia: Prueba = Box::new(move || {
        if d.lista.get_item_count() != 0 {
            return Err("sin conexión la tabla de discos no quedó vacía".into());
        }
        if sobre(&d).contains(&true) {
            return Err("sin fila elegida hay acciones de discos habilitadas".into());
        }
        let detalle = d.dicho.borrow().clone();
        if detalle != "Elija un disco o una partición de la tabla." || d.detalle.get_label() != detalle {
            return Err(format!("sin fila elegida el detalle dice «{detalle}»"));
        }
        Ok(true)
    });

    let d = discos.clone();
    let mut elegida = false;
    let con_filas: Prueba = Box::new(move || {
        let filas = filas_de_ejemplo();
        if !elegida {
            elegida = true;
            d.poner_filas(filas.clone());
            for (i, fila) in filas.iter().enumerate() {
                for (columna, celda) in fila.celdas().iter().enumerate() {
                    let puesto = d.lista.get_item_text(i as i64, columna as i32);
                    if puesto != *celda {
                        return Err(format!("la celda {columna} de {} dice «{puesto}» y no «{celda}»", fila.ruta));
                    }
                }
            }
            if sobre(&d).contains(&true) {
                return Err("al cargar la tabla, sin elegir fila, hay acciones habilitadas".into());
            }
            d.lista.set_item_state(2, ListItemState::Selected, ListItemState::Selected);
            return Ok(false);
        }
        // La partición de datos: se puede ampliar y montar, y nada más.
        let fila = &filas[2];
        if sobre(&d) != [true, true, false, false] {
            return Err(format!("con {} elegida las acciones quedaron {:?}", fila.ruta, sobre(&d)));
        }
        let detalle = nucleo::discos::detalle(Some(fila));
        if *d.dicho.borrow() != detalle || d.detalle.get_label().replace('\n', " ") != detalle {
            return Err(format!("con {} elegida el detalle dice «{}»", fila.ruta, d.detalle.get_label()));
        }
        if d.contexto.anunciador.ultimo() != detalle {
            return Err(format!("al elegir {} se anunció «{}»", fila.ruta, d.contexto.anunciador.ultimo()));
        }
        // «Montar» pide los datos de esa fila; lo que no corresponde se explica.
        dialogos::anotados();
        d.pedir(Boton::Sobre(AccionDisco::Montar));
        let esperado = vec![("Montar /dev/sda2".to_owned(), dialogos_discos::texto_montar(fila))];
        let anotados = dialogos::anotados();
        if anotados != esperado {
            return Err(format!("«Montar» no abrió su diálogo: {anotados:?}"));
        }
        d.anunciar("Otra cosa");
        d.pedir(Boton::Sobre(AccionDisco::Formatear));
        if !dialogos::anotados().is_empty() || d.contexto.anunciador.ultimo() != detalle {
            return Err("«Formatear» sobre el disco del sistema no dijo por qué no se puede".into());
        }
        // Una operación corta que falla deja a la vista lo que respondió el servidor.
        d.panel_tarea.mostrar_resultado("Montar /dev/sda2", "Falló.", "$ mount /dev/sda2 /mnt/datos\nmount: error");
        if d.panel_tarea.resumen() != "Falló." || !d.panel_tarea.salida().contains("mount: error") {
            return Err("el panel de la operación no mostró el resultado".into());
        }
        d.poner_filas(Vec::new());
        if sobre(&d).contains(&true) || d.lista.get_item_count() != 0 {
            return Err("al vaciar la tabla quedaron acciones habilitadas".into());
        }
        Ok(true)
    });

    vec![vacia, con_filas]
}

#[cfg(test)]
mod tests {
    use super::*;

    const OTRAS: [Boton; 4] = [
        Boton::Sobre(AccionDisco::Ampliar),
        Boton::Sobre(AccionDisco::Montar),
        Boton::Sobre(AccionDisco::Desmontar),
        Boton::Sobre(AccionDisco::Formatear),
    ];

    #[test]
    fn dos_operaciones_superpuestas_ocupan_hasta_que_termina_la_ultima() {
        let ocupacion = Ocupacion::default();
        assert!(!ocupacion.hay());
        ocupacion.tomar();
        ocupacion.tomar();
        ocupacion.soltar();
        assert!(ocupacion.hay());
        ocupacion.soltar();
        assert!(!ocupacion.hay());
        ocupacion.soltar();
        ocupacion.tomar();
        assert!(ocupacion.hay());
    }

    fn libre() -> Situacion {
        Situacion { ocupado: false, en_contenedor: false, perdida: false }
    }

    #[test]
    fn sin_fila_elegida_solo_se_puede_actualizar_y_reconocer() {
        assert!(habilitado(Boton::Actualizar, None, libre()));
        assert!(habilitado(Boton::Reconocer, None, libre()));
        for boton in OTRAS {
            assert!(!habilitado(boton, None, libre()), "{boton:?}");
        }
    }

    #[test]
    fn cada_fila_habilita_lo_que_no_tiene_motivo_en_contra() {
        let filas = filas_de_ejemplo();
        let de = |fila: &Fila| OTRAS.map(|boton| habilitado(boton, Some(fila), libre()));
        // El disco tiene particiones: nada. La raíz: solo ampliar. La de datos: ampliar y montar.
        assert_eq!(de(&filas[0]), [false, false, false, false]);
        assert_eq!(de(&filas[1]), [true, false, false, false]);
        assert_eq!(de(&filas[2]), [true, true, false, false]);
    }

    #[test]
    fn con_una_operacion_en_curso_no_se_puede_nada() {
        let filas = filas_de_ejemplo();
        let ocupado = Situacion { ocupado: true, ..libre() };
        assert!(!habilitado(Boton::Actualizar, Some(&filas[2]), ocupado));
        assert!(!habilitado(Boton::Reconocer, Some(&filas[2]), ocupado));
        for boton in OTRAS {
            assert!(!habilitado(boton, Some(&filas[2]), ocupado));
        }
    }

    #[test]
    fn en_un_contenedor_o_sin_conexion_solo_se_puede_actualizar() {
        let filas = filas_de_ejemplo();
        for situacion in [Situacion { en_contenedor: true, ..libre() }, Situacion { perdida: true, ..libre() }] {
            assert!(habilitado(Boton::Actualizar, Some(&filas[2]), situacion));
            assert!(!habilitado(Boton::Reconocer, Some(&filas[2]), situacion));
            for boton in OTRAS {
                assert!(!habilitado(boton, Some(&filas[2]), situacion));
            }
        }
    }

    #[test]
    fn el_detalle_dice_por_que_no_se_puede() {
        let filas = filas_de_ejemplo();
        assert_eq!(texto_detalle(None, None, false), "Elija un disco o una partición de la tabla.");
        assert_eq!(texto_detalle(Some(&filas[1]), None, false), nucleo::discos::detalle(Some(&filas[1])));
        assert!(texto_detalle(Some(&filas[1]), None, false).starts_with("/dev/sda1. No se puede montar: "));
        assert_eq!(texto_detalle(Some(&filas[1]), Some("Está en un contenedor."), false), "Está en un contenedor.");
        assert_eq!(texto_detalle(Some(&filas[1]), None, true), nucleo::comando::CONEXION_PERDIDA);
    }

    #[test]
    fn el_encabezado_de_la_vista_previa_lleva_los_avisos() {
        assert_eq!(encabezado_vista(&[]), "Se ejecutará lo siguiente como root. ¿Continuar?");
        assert_eq!(
            encabezado_vista(&["Uno.".to_owned(), "Dos.".to_owned()]),
            "Uno. Dos. Se ejecutará lo siguiente como root. ¿Continuar?"
        );
    }

    #[test]
    fn cuenta_los_discos_leidos() {
        assert_eq!(texto_cantidad(3), "3 discos y particiones.");
    }

    #[test]
    fn las_teclas_de_acceso_no_chocan_con_las_de_la_ventana() {
        let todos: Vec<&str> = crate::ventana::ROTULOS_PROGRAMA.iter().chain(ROTULOS).copied().collect();
        assert_eq!(crate::ventana::teclas_repetidas(&todos), Vec::<char>::new());
        assert!(crate::panel_tarea::ROTULOS.iter().all(|r| ROTULOS.contains(r)));
    }
}
