//! La pantalla «Conectar a un servidor»: lo primero que se ve.
//!
//! Los rótulos y los textos son los del programa original. Cada control
//! lleva delante su rótulo con tecla de acceso; los campos de la forma de
//! autenticación que no está elegida se ocultan.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use nucleo::conexion::{
    Autenticacion, CampoConexion, DatosConexion, FalloConexion, LLAVE_FRASE_INCORRECTA, LLAVE_PROTEGIDA, validar,
};
use remoto::conexion::Conexion;
use remoto::credenciales::{AVISO_ILEGIBLE, Credenciales, Perfil};
use remoto::error::ErrorConexion;
use remoto::hosts::Hosts;
use wxdragon::prelude::*;
use zeroize::{Zeroize, Zeroizing};

use crate::anuncio::Anunciador;
use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};
use crate::{dialogos, estilo, hilo};

pub const TITULO: &str = "Conectar a un servidor";

const R_PERFILES: &str = "Credenciales &guardadas:";
const R_ELIMINAR: &str = "El&iminar";
const R_SERVIDOR: &str = "Ser&vidor:";
const R_PUERTO: &str = "&Puerto SSH:";
const R_USUARIO: &str = "Nombre de &usuario:";
const R_OPCION_CLAVE: &str = "Con&traseña";
const R_OPCION_LLAVE: &str = "&Llave SSH";
const R_CLAVE: &str = "Cont&raseña:";
const R_LLAVE: &str = "Arc&hivo de llave SSH:";
const R_EXAMINAR: &str = "Exa&minar…";
const R_FRASE: &str = "&Frase de paso de la llave (si tiene):";
const R_RECORDAR: &str = "Recor&dar estas credenciales";
const R_CONECTAR: &str = "Con&ectar";

/// Todos los rótulos con tecla de acceso de la pantalla.
pub const ROTULOS: &[&str] = &[
    R_PERFILES,
    R_ELIMINAR,
    R_SERVIDOR,
    R_PUERTO,
    R_USUARIO,
    R_OPCION_CLAVE,
    R_OPCION_LLAVE,
    R_CLAVE,
    R_LLAVE,
    R_EXAMINAR,
    R_FRASE,
    R_RECORDAR,
    R_CONECTAR,
];

const NINGUNA: &str = "(ninguna)";
const AVISO_GUARDADA: &str = "Si la deja vacía, se usa la contraseña guardada.";
const AVISO_ELEGIR: &str = "Elija primero las credenciales guardadas que quiere eliminar.";
const CONECTANDO: &str = "Conectando…";

/// Ancho máximo del formulario: más ancho se lee peor.
const ANCHO_MAXIMO: i32 = 680;

/// El texto de la confirmación cuando el servidor presenta otra llave.
pub fn texto_llave_cambiada(servidor: &str, anterior: &str, nueva: &str) -> String {
    format!(
        "La llave del servidor {servidor} no es la que se recordaba. Puede ser un cambio legítimo (se \
         reinstaló el servidor) o que alguien esté interceptando la conexión.\n\nHuella recordada: \
         {anterior}\nHuella recibida: {nueva}\n\n¿Conectar de todos modos y recordar la nueva?"
    )
}

/// Dónde va el foco después de un fallo al conectar.
pub fn campo_tras_error(error: &ErrorConexion, autenticacion: Autenticacion) -> CampoConexion {
    match (error, autenticacion) {
        (ErrorConexion::Fallo(FalloConexion::Autenticacion), Autenticacion::Clave) => CampoConexion::Clave,
        (ErrorConexion::Fallo(FalloConexion::Autenticacion), Autenticacion::Llave) => CampoConexion::Llave,
        (ErrorConexion::Llave(texto), _) if *texto == LLAVE_PROTEGIDA || *texto == LLAVE_FRASE_INCORRECTA => {
            CampoConexion::Frase
        }
        (ErrorConexion::Llave(_), _) => CampoConexion::Llave,
        _ => CampoConexion::Servidor,
    }
}

/// Si la contraseña guardada de `perfil` vale para estos datos: solo si
/// siguen siendo del mismo usuario en el mismo servidor y puerto. Una
/// contraseña guardada nunca se manda a otro servidor.
pub fn clave_guardada<'a>(perfil: Option<&'a Perfil>, datos: &DatosConexion) -> Option<&'a str> {
    let perfil = perfil?;
    let mismo = perfil.servidor == datos.servidor.trim()
        && u32::from(perfil.puerto) == datos.puerto
        && perfil.usuario == datos.usuario.trim();
    (mismo && datos.autenticacion == Autenticacion::Clave && !perfil.clave.is_empty()).then(|| perfil.clave.as_str())
}

/// Lo que devuelve el hilo que conecta: el resultado, lo que pasó al
/// guardar las credenciales (si se pidió) y los datos, por si hay que
/// reintentar.
type Intento = (
    Result<Arc<Conexion>, ErrorConexion>,
    Option<Result<Option<&'static str>, String>>,
    DatosConexion,
);

struct Pantalla {
    marco: Frame,
    /// El panel de la pantalla entera; el formulario va dentro.
    exterior: Panel,
    panel: Panel,
    anunciador: Anunciador,
    credenciales: Arc<LazyLock<Credenciales>>,
    hosts: Hosts,
    al_conectar: Rc<dyn Fn(Arc<Conexion>)>,

    perfiles: Choice,
    servidor: TextCtrl,
    puerto: SpinCtrl,
    usuario: TextCtrl,
    opcion_clave: RadioButton,
    opcion_llave: RadioButton,
    rotulo_clave: StaticText,
    clave: TextCtrl,
    aviso: StaticText,
    rotulo_llave: StaticText,
    llave: TextCtrl,
    examinar: Button,
    rotulo_frase: StaticText,
    frase: TextCtrl,
    recordar: CheckBox,
    /// Por qué no se pudo conectar; oculto si no hay nada que decir.
    fallo: StaticText,
    conectar: Button,

    guardados: RefCell<Vec<Perfil>>,
    /// Hay una conexión en marcha: no se lanza otra.
    ocupado: Cell<bool>,
    /// Los perfiles terminaron de cargarse al menos una vez.
    cargados: Cell<bool>,
    carga: hilo::Vigencia,
}

impl Pantalla {
    fn autenticacion(&self) -> Autenticacion {
        if self.opcion_llave.get_value() { Autenticacion::Llave } else { Autenticacion::Clave }
    }

    fn perfil_elegido(&self) -> Option<Perfil> {
        let indice = self.perfiles.get_selection()? as usize;
        self.guardados.borrow().get(indice.checked_sub(1)?).cloned()
    }

    fn leer(&self) -> DatosConexion {
        DatosConexion {
            servidor: self.servidor.get_value(),
            puerto: u32::try_from(self.puerto.value()).unwrap_or(0),
            usuario: self.usuario.get_value(),
            autenticacion: self.autenticacion(),
            clave: self.clave.get_value(),
            ruta_llave: self.llave.get_value(),
            frase: self.frase.get_value(),
        }
    }

    fn enfocar(&self, campo: CampoConexion) {
        match campo {
            CampoConexion::Servidor => self.servidor.set_focus(),
            CampoConexion::Puerto => self.puerto.set_focus(),
            CampoConexion::Usuario => self.usuario.set_focus(),
            CampoConexion::Clave => self.clave.set_focus(),
            CampoConexion::Llave => self.llave.set_focus(),
            CampoConexion::Frase => self.frase.set_focus(),
        }
    }

    /// Dice por qué no se puede conectar: junto al botón, donde queda a la
    /// vista, y en voz alta. Vacío, quita lo que hubiera.
    fn poner_fallo(&self, motivo: &str) {
        // En un rótulo el «&» marca una tecla de acceso.
        self.fallo.show(!motivo.is_empty());
        self.fallo.set_label(&motivo.replace('&', "&&"));
        // Con el mismo ancho que la vez anterior, wxWidgets no vuelve a
        // partir el texto aunque sea otro: primero se deshace.
        self.fallo.wrap(-1);
        self.fallo.wrap(self.servidor.get_size().width);
        self.panel.layout();
        self.exterior.layout();
        if !motivo.is_empty() {
            self.anunciador.anunciar_urgente(motivo);
        }
    }

    /// Muestra los campos de la forma de autenticación elegida y oculta
    /// los de la otra.
    fn actualizar_metodo(&self) {
        let con_llave = self.autenticacion() == Autenticacion::Llave;
        self.rotulo_clave.show(!con_llave);
        self.clave.show(!con_llave);
        let guardada = !con_llave && self.perfil_elegido().is_some_and(|p| !p.clave.is_empty());
        self.aviso.show(guardada);
        self.rotulo_llave.show(con_llave);
        self.llave.show(con_llave);
        self.examinar.show(con_llave);
        self.rotulo_frase.show(con_llave);
        self.frase.show(con_llave);
        // El formulario cambia de alto: lo acomoda quien lo contiene.
        self.panel.layout();
        self.exterior.layout();
    }

    /// Vuelve a leer los perfiles guardados. Al terminar deja elegido el
    /// de nombre `elegir`, si está.
    fn cargar_perfiles(self: &Rc<Self>, elegir: Option<String>, al_terminar: impl FnOnce() + 'static) {
        let ficha = self.carga.renovar();
        let credenciales = self.credenciales.clone();
        let yo = self.clone();
        hilo::en_fondo(
            move || credenciales.cargar(),
            move |perfiles| {
                if !ficha.vigente() {
                    return;
                }
                yo.perfiles.clear();
                yo.perfiles.append(NINGUNA);
                let mut seleccion = 0;
                for (i, perfil) in perfiles.iter().enumerate() {
                    let nombre = perfil.nombre();
                    yo.perfiles.append(&nombre);
                    if elegir.as_deref() == Some(nombre.as_str()) {
                        seleccion = i as u32 + 1;
                    }
                }
                yo.perfiles.set_selection(seleccion);
                yo.guardados.replace(perfiles);
                yo.cargados.set(true);
                yo.actualizar_metodo();
                al_terminar();
            },
        );
    }

    /// Elegir un perfil llena el formulario con sus datos.
    fn al_elegir(&self) {
        self.poner_fallo("");
        let Some(perfil) = self.perfil_elegido() else {
            self.actualizar_metodo();
            return;
        };
        self.servidor.set_value(&perfil.servidor);
        self.puerto.set_value(i32::from(perfil.puerto));
        self.usuario.set_value(&perfil.usuario);
        let con_llave = perfil.autenticacion == Autenticacion::Llave;
        self.opcion_llave.set_value(con_llave);
        self.opcion_clave.set_value(!con_llave);
        self.clave.set_value("");
        self.llave.set_value(&perfil.llave);
        self.recordar.set_value(true);
        self.actualizar_metodo();
        if perfil.ilegible {
            self.anunciador.anunciar_urgente(AVISO_ILEGIBLE);
        } else if !con_llave && !perfil.clave.is_empty() {
            self.anunciador.anunciar(AVISO_GUARDADA);
        }
    }

    fn al_eliminar(self: &Rc<Self>) {
        let Some(perfil) = self.perfil_elegido() else {
            self.poner_fallo(AVISO_ELEGIR);
            self.perfiles.set_focus();
            return;
        };
        let nombre = perfil.nombre();
        let pregunta = format!("¿Eliminar las credenciales guardadas de '{nombre}'?\n\nEsta acción no se puede deshacer.");
        if !dialogos::confirmar(&self.marco, "Eliminar credenciales", &pregunta, "Eliminar") {
            self.perfiles.set_focus();
            return;
        }
        let credenciales = self.credenciales.clone();
        let yo = self.clone();
        let buscado = nombre.clone();
        hilo::en_fondo(
            move || credenciales.eliminar(&buscado),
            move |resultado| match resultado {
                Err(motivo) => {
                    dialogos::error(&yo.marco, "Eliminar credenciales", &motivo);
                    yo.perfiles.set_focus();
                }
                Ok(_) => {
                    let otra = yo.clone();
                    yo.cargar_perfiles(None, move || {
                        otra.perfiles.set_focus();
                        otra.anunciador.anunciar(&format!("Credenciales '{nombre}' eliminadas"));
                    });
                }
            },
        );
    }

    fn al_examinar(&self) {
        if let Some(ruta) = dialogos::elegir_archivo(&self.marco, "Archivo de llave SSH") {
            self.llave.set_value(&ruta);
        }
        self.llave.set_focus();
    }

    fn al_pulsar_conectar(self: &Rc<Self>) {
        // El botón es el de por omisión de la ventana: con esta pantalla
        // oculta, un Enter en otro lado no tiene que conectar.
        if self.ocupado.get() || !self.exterior.is_shown() {
            return;
        }
        let mut datos = self.leer();
        let elegido = self.perfil_elegido();
        let guardada = if datos.clave.is_empty() { clave_guardada(elegido.as_ref(), &datos) } else { None };
        if let Err((campo, motivo)) = validar(&datos, guardada.is_some()) {
            // El foco va al campo culpable y el motivo se dice sin abrir
            // un diálogo.
            self.enfocar(campo);
            self.poner_fallo(motivo);
            return;
        }
        if let Some(guardada) = guardada {
            datos.clave = guardada.to_owned();
        }
        self.conectar_con(datos, None);
    }

    fn conectar_con(self: &Rc<Self>, datos: DatosConexion, aceptar_huella: Option<String>) {
        self.ocupado.set(true);
        self.conectar.enable(false);
        self.poner_fallo("");
        self.anunciador.anunciar(CONECTANDO);
        let recordar = self.recordar.is_checked();
        let hosts = self.hosts.clone();
        let credenciales = self.credenciales.clone();
        let yo = self.clone();
        hilo::en_fondo(
            move || -> Intento {
                match Conexion::conectar(&datos, &hosts, aceptar_huella.as_deref()) {
                    Err(error) => (Err(error), None, datos),
                    Ok(conexion) => {
                        // La contraseña se guarda solo ahora que se probó.
                        let guardado = recordar.then(|| {
                            credenciales.guardar(Perfil {
                                servidor: datos.servidor.trim().to_owned(),
                                puerto: u16::try_from(datos.puerto).unwrap_or(nucleo::conexion::PUERTO_POR_DEFECTO),
                                usuario: datos.usuario.trim().to_owned(),
                                autenticacion: datos.autenticacion,
                                llave: datos.ruta_llave.trim().to_owned(),
                                clave: Zeroizing::new(datos.clave.clone()),
                                ilegible: false,
                            })
                        });
                        (Ok(conexion), guardado, datos)
                    }
                }
            },
            move |(resultado, guardado, datos)| yo.al_volver(resultado, guardado, datos),
        );
    }

    fn al_volver(
        self: &Rc<Self>,
        resultado: Result<Arc<Conexion>, ErrorConexion>,
        guardado: Option<Result<Option<&'static str>, String>>,
        mut datos: DatosConexion,
    ) {
        let olvidar = |datos: &mut DatosConexion| {
            datos.clave.zeroize();
            datos.frase.zeroize();
        };
        let liberar = || {
            self.ocupado.set(false);
            self.conectar.enable(true);
        };
        match resultado {
            Ok(conexion) => {
                olvidar(&mut datos);
                liberar();
                self.clave.set_value("");
                self.frase.set_value("");
                let descripcion = conexion.descripcion().to_owned();
                let primera_vez = conexion.primera_vez();
                (self.al_conectar)(conexion);
                self.anunciador.anunciar(&texto_conectado(&descripcion, primera_vez));
                match &guardado {
                    Some(Ok(Some(aviso))) => dialogos::mensaje(&self.marco, "Credenciales", aviso),
                    Some(Err(motivo)) => dialogos::mensaje(
                        &self.marco,
                        "Credenciales",
                        &format!(
                            "La conexión se estableció, pero no se pudieron guardar las credenciales: {motivo}"
                        ),
                    ),
                    Some(Ok(None)) | None => {}
                }
                if guardado.is_some() {
                    let nombre = nucleo::conexion::nombre_perfil(
                        datos.usuario.trim(),
                        datos.servidor.trim(),
                        u16::try_from(datos.puerto).unwrap_or(nucleo::conexion::PUERTO_POR_DEFECTO),
                    );
                    self.cargar_perfiles(Some(nombre), || {});
                }
            }
            Err(ErrorConexion::LlaveDeServidorCambiada { anterior, nueva }) => {
                let pregunta = texto_llave_cambiada(datos.servidor.trim(), &anterior, &nueva);
                if dialogos::confirmar(
                    &self.marco,
                    "La identidad del servidor cambió",
                    &pregunta,
                    "Conectar de todos modos",
                ) {
                    self.conectar_con(datos, Some(nueva));
                } else {
                    olvidar(&mut datos);
                    liberar();
                    self.servidor.set_focus();
                    self.poner_fallo("No se conectó: la llave del servidor cambió.");
                }
            }
            Err(error) => {
                let con_llave = datos.autenticacion == Autenticacion::Llave;
                let puerto = u16::try_from(datos.puerto).unwrap_or(0);
                let mensaje = error.mensaje(datos.servidor.trim(), puerto, con_llave);
                let campo = campo_tras_error(&error, datos.autenticacion);
                olvidar(&mut datos);
                liberar();
                self.enfocar(campo);
                self.poner_fallo(&mensaje);
            }
        }
    }
}

/// Lo que se dice al conectar. La primera vez se confía en la llave que
/// presentó el servidor: se avisa dónde ver su huella.
fn texto_conectado(descripcion: &str, primera_vez: bool) -> String {
    let aviso = if primera_vez {
        " Servidor nuevo: compruebe su huella en «Conexión»."
    } else {
        ""
    };
    format!("Conectado a {descripcion}.{aviso}")
}

/// Agrega a la rejilla un rótulo y el control que nombra. El rótulo se
/// crea primero: de ahí sacan los tres sistemas el nombre del control.
fn fila<C: WxWidget>(
    rejilla: &FlexGridSizer,
    padre: &Panel,
    rotulo: &str,
    crear: impl FnOnce() -> C,
) -> (StaticText, C) {
    let etiqueta = StaticText::builder(padre).with_label(rotulo).build();
    let control = crear();
    rejilla.add(&etiqueta, 0, SizerFlag::AlignCenterVertical, 0);
    rejilla.add(&control, 1, SizerFlag::Expand, 0);
    (etiqueta, control)
}

/// Como `fila`, con un botón a la derecha del control.
fn fila_con_boton<C: WxWidget>(
    rejilla: &FlexGridSizer,
    padre: &Panel,
    rotulo: &str,
    rotulo_boton: &str,
    crear: impl FnOnce() -> C,
) -> (StaticText, C, Button) {
    let etiqueta = StaticText::builder(padre).with_label(rotulo).build();
    let control = crear();
    let boton = Button::builder(padre).with_label(rotulo_boton).build();
    let caja = BoxSizer::builder(Orientation::Horizontal).build();
    caja.add(&control, 1, SizerFlag::AlignCenterVertical | SizerFlag::Right, estilo::SEPARACION);
    caja.add(&boton, 0, SizerFlag::AlignCenterVertical, 0);
    rejilla.add(&etiqueta, 0, SizerFlag::AlignCenterVertical, 0);
    rejilla.add_sizer(&caja, 1, SizerFlag::Expand, 0);
    (etiqueta, control, boton)
}

pub fn crear(padre: &Panel, contexto: &Contexto, al_conectar: Rc<dyn Fn(Arc<Conexion>)>) -> SeccionCreada {
    let exterior = Panel::builder(padre).build();
    let caja_exterior = BoxSizer::builder(Orientation::Vertical).build();
    let panel = Panel::builder(&exterior).build();
    panel.set_max_size(Size::new(ANCHO_MAXIMO, -1));
    let rejilla = FlexGridSizer::builder(0, 2).with_vgap(estilo::SEPARACION).with_hgap(estilo::SEPARACION).build();
    rejilla.add_growable_col(1, 1);

    // El orden de creación es el orden de tabulación.
    let (_, perfiles, eliminar) =
        fila_con_boton(&rejilla, &panel, R_PERFILES, R_ELIMINAR, || Choice::builder(&panel).build());
    perfiles.append(NINGUNA);
    perfiles.set_selection(0);
    let (_, servidor) = fila(&rejilla, &panel, R_SERVIDOR, || TextCtrl::builder(&panel).build());
    // El 0 se admite para poder decir por qué no vale, en vez de cambiarlo
    // en silencio.
    let (_, puerto) = fila(&rejilla, &panel, R_PUERTO, || {
        SpinCtrl::builder(&panel).with_range(0, 65535).with_initial_value(22).build()
    });
    let (_, usuario) = fila(&rejilla, &panel, R_USUARIO, || TextCtrl::builder(&panel).build());

    // Un grupo con título: el lector dice a qué pertenece cada opción.
    let grupo = StaticBoxSizerBuilder::new_with_label(Orientation::Horizontal, &panel, "Autenticación").build();
    let recuadro = grupo.get_static_box().expect("el grupo tiene su recuadro");
    let opcion_clave = RadioButton::builder(&recuadro)
        .with_label(R_OPCION_CLAVE)
        .with_style(RadioButtonStyle::GroupStart)
        .build();
    let opcion_llave = RadioButton::builder(&recuadro).with_label(R_OPCION_LLAVE).build();
    opcion_clave.set_value(true);
    grupo.add(&opcion_clave, 0, SizerFlag::All, estilo::SEPARACION / 2);
    grupo.add(&opcion_llave, 0, SizerFlag::All, estilo::SEPARACION / 2);
    rejilla.add_spacer(1);
    rejilla.add_sizer(&grupo, 1, SizerFlag::Expand, 0);

    // El aviso va en la misma celda que la contraseña, debajo.
    let rotulo_clave = StaticText::builder(&panel).with_label(R_CLAVE).build();
    let clave = TextCtrl::builder(&panel).with_style(TextCtrlStyle::Password).build();
    let aviso = StaticText::builder(&panel).with_label(AVISO_GUARDADA).build();
    let celda_clave = BoxSizer::builder(Orientation::Vertical).build();
    celda_clave.add(&clave, 0, SizerFlag::Expand, 0);
    celda_clave.add(&aviso, 0, SizerFlag::Expand | SizerFlag::Top, estilo::SEPARACION / 2);
    rejilla.add(&rotulo_clave, 0, SizerFlag::Top, estilo::SEPARACION / 2);
    rejilla.add_sizer(&celda_clave, 1, SizerFlag::Expand, 0);
    let (rotulo_llave, llave, examinar) =
        fila_con_boton(&rejilla, &panel, R_LLAVE, R_EXAMINAR, || TextCtrl::builder(&panel).build());
    let (rotulo_frase, frase) = fila(&rejilla, &panel, R_FRASE, || {
        TextCtrl::builder(&panel).with_style(TextCtrlStyle::Password).build()
    });

    let recordar = CheckBox::builder(&panel).with_label(R_RECORDAR).build();
    rejilla.add_spacer(1);
    rejilla.add(&recordar, 1, SizerFlag::Expand, 0);
    let fallo = StaticText::builder(&panel).with_label("").build();
    fallo.show(false);
    rejilla.add_spacer(1);
    rejilla.add(&fallo, 1, SizerFlag::Expand | SizerFlag::Top, estilo::SEPARACION);
    let conectar = Button::builder(&panel).with_label(R_CONECTAR).build();
    rejilla.add_spacer(1);
    rejilla.add(&conectar, 0, SizerFlag::Top, estilo::SEPARACION);

    panel.set_sizer(rejilla, true);
    caja_exterior.add(&panel, 0, SizerFlag::Expand | SizerFlag::All, estilo::MARGEN);
    exterior.set_sizer(caja_exterior, true);
    // Enter en cualquier campo conecta.
    conectar.set_default();

    let pantalla = Rc::new(Pantalla {
        marco: contexto.marco,
        exterior,
        panel,
        anunciador: contexto.anunciador.clone(),
        // El almacén de contraseñas se abre en un hilo de trabajo, la
        // primera vez que hace falta: puede tardar.
        credenciales: Arc::new(LazyLock::new(Credenciales::del_sistema)),
        hosts: Hosts::del_programa(),
        al_conectar,
        perfiles,
        servidor,
        puerto,
        usuario,
        opcion_clave,
        opcion_llave,
        rotulo_clave,
        clave,
        aviso,
        rotulo_llave,
        llave,
        examinar,
        rotulo_frase,
        frase,
        recordar,
        fallo,
        conectar,
        guardados: RefCell::default(),
        ocupado: Cell::new(false),
        cargados: Cell::new(false),
        carga: hilo::Vigencia::default(),
    });
    pantalla.actualizar_metodo();

    let p = pantalla.clone();
    perfiles.on_selection_changed(move |_| p.al_elegir());
    let p = pantalla.clone();
    opcion_clave.on_selected(move |_| p.actualizar_metodo());
    let p = pantalla.clone();
    opcion_llave.on_selected(move |_| p.actualizar_metodo());
    let p = pantalla.clone();
    let al_eliminar: Rc<dyn Fn()> = Rc::new(move || p.al_eliminar());
    let f = al_eliminar.clone();
    eliminar.on_click(move |_| f());
    let p = pantalla.clone();
    let al_examinar: Rc<dyn Fn()> = Rc::new(move || {
        // Desde el menú, con la contraseña elegida, primero se pasa a llave.
        if p.autenticacion() != Autenticacion::Llave {
            p.opcion_llave.set_value(true);
            p.opcion_clave.set_value(false);
            p.actualizar_metodo();
        }
        p.al_examinar();
    });
    let f = al_examinar.clone();
    examinar.on_click(move |_| f());
    let p = pantalla.clone();
    let al_conectar_pulsado: Rc<dyn Fn()> = Rc::new(move || p.al_pulsar_conectar());
    let f = al_conectar_pulsado.clone();
    conectar.on_click(move |_| f());

    pantalla.cargar_perfiles(None, || {});

    let pruebas = pruebas(&pantalla, &al_eliminar);
    SeccionCreada {
        panel: exterior,
        acciones: vec![
            Accion {
                etiqueta: "Conectar",
                atajo: Some("Ctrl+Enter"),
                tecla_local: None,
                inicia_grupo: false,
                ejecutar: al_conectar_pulsado,
            },
            Accion {
                etiqueta: "Eliminar credenciales guardadas",
                atajo: None,
                tecla_local: None,
                inicia_grupo: false,
                ejecutar: al_eliminar,
            },
            Accion { etiqueta: "Examinar llave…", atajo: None, tecla_local: None, inicia_grupo: false, ejecutar: al_examinar },
        ],
        foco: Rc::new(servidor),
        rotulos: ROTULOS.to_vec(),
        otras_teclas: &[],
        al_mostrar: None,
        puede_salir: None,
        enfocar: None,
        pruebas,
    }
}

/// Los pasos de la autoprueba de la pantalla.
fn pruebas(pantalla: &Rc<Pantalla>, al_eliminar: &Rc<dyn Fn()>) -> Vec<Prueba> {
    let mut pasos: Vec<Prueba> = Vec::new();

    // Cada control tiene su rótulo justo antes, y al abrir se ven los
    // campos de la contraseña y no los de la llave.
    let p = pantalla.clone();
    pasos.push(Box::new(move || {
        let rotulados: [(&str, Option<Window>); 7] = [
            (R_PERFILES, p.perfiles.get_prev_sibling()),
            (R_SERVIDOR, p.servidor.get_prev_sibling()),
            (R_PUERTO, p.puerto.get_prev_sibling()),
            (R_USUARIO, p.usuario.get_prev_sibling()),
            (R_CLAVE, p.clave.get_prev_sibling()),
            (R_LLAVE, p.llave.get_prev_sibling()),
            (R_FRASE, p.frase.get_prev_sibling()),
        ];
        for (rotulo, anterior) in &rotulados {
            let hallado = anterior.as_ref().and_then(|v| v.get_label()).unwrap_or_default();
            if hallado != *rotulo {
                return Err(format!("el control de «{rotulo}» tiene delante «{hallado}»"));
            }
        }
        if !p.clave.is_shown() || p.llave.is_shown() || p.frase.is_shown() || p.examinar.is_shown() {
            return Err("al abrir no se ven los campos de la contraseña y solo esos".into());
        }
        if p.aviso.is_shown() {
            return Err("el aviso de contraseña guardada se ve sin perfil elegido".into());
        }
        Ok(true)
    }));

    // Validación: el motivo se anuncia y el foco va al campo culpable.
    let p = pantalla.clone();
    pasos.push(Box::new(move || {
        let esperar = |texto: &str, enfocado: bool, campo: &str| -> Result<(), String> {
            let dicho = p.anunciador.ultimo();
            if dicho != texto {
                return Err(format!("se esperaba el anuncio «{texto}» y fue «{dicho}»"));
            }
            if !p.fallo.is_shown() || p.fallo.get_label().replace('\n', " ") != texto {
                return Err(format!("«{texto}» no quedó a la vista en el formulario"));
            }
            if !enfocado {
                return Err(format!("tras «{texto}» el foco no quedó en {campo}"));
            }
            Ok(())
        };
        p.servidor.set_value("");
        p.usuario.set_value("ana");
        p.usuario.set_focus();
        p.al_pulsar_conectar();
        esperar("Escriba el nombre o la dirección del servidor.", p.servidor.has_focus(), "el servidor")?;
        p.servidor.set_value("srv.example");
        p.puerto.set_value(0);
        p.al_pulsar_conectar();
        // El campo numérico es un control compuesto: alcanza con que el
        // foco haya salido del servidor.
        esperar(
            "El puerto debe estar entre 1 y 65535.",
            p.puerto.has_focus() || !p.servidor.has_focus(),
            "el puerto",
        )?;
        p.puerto.set_value(22);
        p.clave.set_value("");
        p.al_pulsar_conectar();
        esperar("Escriba la contraseña.", p.clave.has_focus(), "la contraseña")?;
        if p.ocupado.get() || !p.conectar.is_enabled() {
            return Err("una validación fallida dejó el botón Conectar deshabilitado".into());
        }
        Ok(true)
    }));

    // Cambiar la forma de autenticación muestra unos campos y oculta otros.
    let p = pantalla.clone();
    pasos.push(Box::new(move || {
        p.opcion_llave.set_value(true);
        p.opcion_clave.set_value(false);
        p.actualizar_metodo();
        if p.clave.is_shown() || !p.llave.is_shown() || !p.frase.is_shown() || !p.examinar.is_shown() {
            return Err("con «Llave SSH» no quedaron a la vista el archivo y la frase, y solo ellos".into());
        }
        p.al_pulsar_conectar();
        if p.anunciador.ultimo() != "Elija el archivo de la llave SSH." || !p.llave.has_focus() {
            return Err("sin archivo de llave no se pidió elegirlo".into());
        }
        p.opcion_clave.set_value(true);
        p.opcion_llave.set_value(false);
        p.actualizar_metodo();
        if !p.clave.is_shown() || p.llave.is_shown() || p.frase.is_shown() || p.examinar.is_shown() {
            return Err("al volver a «Contraseña» no se ocultaron los campos de la llave".into());
        }
        Ok(true)
    }));

    // Conectar a un puerto donde nadie escucha: el botón se deshabilita,
    // la interfaz sigue viva y el fallo se anuncia.
    let p = pantalla.clone();
    let mut puerto_cerrado: Option<u16> = None;
    pasos.push(Box::new(move || {
        let Some(puerto) = puerto_cerrado else {
            let escucha = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
            let puerto = escucha.local_addr().map_err(|e| e.to_string())?.port();
            drop(escucha);
            p.servidor.set_value("127.0.0.1");
            p.puerto.set_value(i32::from(puerto));
            p.usuario.set_value("ana");
            p.clave.set_value("x");
            p.recordar.set_value(false);
            p.al_pulsar_conectar();
            if p.anunciador.ultimo() != CONECTANDO {
                return Err(format!("al conectar se anunció «{}»", p.anunciador.ultimo()));
            }
            if p.conectar.is_enabled() {
                return Err("el botón Conectar siguió habilitado mientras conectaba".into());
            }
            if p.fallo.is_shown() {
                return Err("mientras conectaba siguió a la vista el fallo anterior".into());
            }
            puerto_cerrado = Some(puerto);
            return Ok(false);
        };
        if p.ocupado.get() {
            return Ok(false);
        }
        let esperado = format!(
            "El servidor rechazó la conexión en el puerto {puerto}. Revise el puerto y que el servidor tenga SSH activo."
        );
        if p.fallo.get_best_size().width > p.servidor.get_size().width.max(1) + 1 {
            return Err("el motivo del rechazo no entra en el ancho del formulario".into());
        }
        if p.anunciador.ultimo() != esperado {
            return Err(format!("tras el rechazo se anunció «{}»", p.anunciador.ultimo()));
        }
        if !p.conectar.is_enabled() {
            return Err("tras el rechazo el botón Conectar no se volvió a habilitar".into());
        }
        if !p.servidor.has_focus() {
            return Err("tras el rechazo el foco no quedó en el servidor".into());
        }
        Ok(true)
    }));

    // Los perfiles guardados: se ofrecen, llenan el formulario y se
    // eliminan con confirmación.
    let p = pantalla.clone();
    let eliminar = al_eliminar.clone();
    let mut etapa = 0;
    pasos.push(Box::new(move || {
        match etapa {
            0 => {
                if !p.cargados.get() {
                    return Ok(false);
                }
                let nombres: Vec<String> =
                    (0..p.perfiles.get_count()).filter_map(|i| p.perfiles.get_string(i)).collect();
                if nombres != [NINGUNA, "ana@alfa", "root@zeta:2222"] {
                    return Err(format!("la lista de credenciales guardadas trae {nombres:?}"));
                }
                // Sin perfil elegido, eliminar pide elegir uno. (En macOS la lista
                // solo toma el foco con el acceso total por teclado.)
                p.perfiles.set_selection(0);
                p.al_elegir();
                eliminar();
                if p.anunciador.ultimo() != AVISO_ELEGIR
                    || (p.perfiles.can_accept_focus() && !p.perfiles.has_focus()) {
                    return Err("eliminar sin perfil elegido no pidió elegir uno".into());
                }
                p.perfiles.set_selection(2);
                p.al_elegir();
                let leido = p.leer();
                if leido.servidor != "zeta"
                    || leido.puerto != 2222
                    || leido.usuario != "root"
                    || leido.autenticacion != Autenticacion::Llave
                    || leido.ruta_llave != "/ruta/de/prueba/id_ed25519"
                    || !p.recordar.is_checked()
                    || !p.llave.is_shown()
                {
                    return Err(format!("elegir «root@zeta:2222» no llenó el formulario: {leido:?}"));
                }
                p.perfiles.set_selection(1);
                p.al_elegir();
                let leido = p.leer();
                if leido.servidor != "alfa" || leido.puerto != 22 || leido.autenticacion != Autenticacion::Clave {
                    return Err(format!("elegir «ana@alfa» no llenó el formulario: {leido:?}"));
                }
                dialogos::anotados();
                dialogos::automatizar(true);
                p.cargados.set(false);
                eliminar();
                dialogos::automatizar(false);
                let esperado = "¿Eliminar las credenciales guardadas de 'ana@alfa'?\n\nEsta acción no se puede deshacer.";
                match dialogos::anotados().as_slice() {
                    [(titulo, texto)] if titulo == "Eliminar credenciales" && texto == esperado => {}
                    otros => return Err(format!("eliminar no pidió la confirmación esperada: {otros:?}")),
                }
                etapa = 1;
                Ok(false)
            }
            _ => {
                if !p.cargados.get() {
                    return Ok(false);
                }
                let nombres: Vec<String> =
                    (0..p.perfiles.get_count()).filter_map(|i| p.perfiles.get_string(i)).collect();
                if nombres != [NINGUNA, "root@zeta:2222"] {
                    return Err(format!("después de eliminar la lista trae {nombres:?}"));
                }
                if p.anunciador.ultimo() != "Credenciales 'ana@alfa' eliminadas" {
                    return Err(format!("después de eliminar se anunció «{}»", p.anunciador.ultimo()));
                }
                Ok(true)
            }
        }
    }));

    pasos
}

#[cfg(test)]
mod tests {
    use super::*;

    fn datos(servidor: &str, puerto: u32, usuario: &str) -> DatosConexion {
        DatosConexion {
            servidor: servidor.into(),
            puerto,
            usuario: usuario.into(),
            autenticacion: Autenticacion::Clave,
            clave: String::new(),
            ruta_llave: String::new(),
            frase: String::new(),
        }
    }

    fn perfil(clave: &str) -> Perfil {
        Perfil {
            servidor: "srv".into(),
            puerto: 22,
            usuario: "ana".into(),
            autenticacion: Autenticacion::Clave,
            llave: String::new(),
            clave: Zeroizing::new(clave.into()),
            ilegible: false,
        }
    }

    #[test]
    fn la_clave_guardada_solo_vale_para_el_mismo_servidor_y_usuario() {
        let guardado = perfil("s3creta");
        assert_eq!(clave_guardada(Some(&guardado), &datos(" srv ", 22, "ana")), Some("s3creta"));
        assert_eq!(clave_guardada(Some(&guardado), &datos("otro", 22, "ana")), None);
        assert_eq!(clave_guardada(Some(&guardado), &datos("srv", 2222, "ana")), None);
        assert_eq!(clave_guardada(Some(&guardado), &datos("srv", 22, "root")), None);
        assert_eq!(clave_guardada(None, &datos("srv", 22, "ana")), None);
        assert_eq!(clave_guardada(Some(&perfil("")), &datos("srv", 22, "ana")), None);
        let mut con_llave = datos("srv", 22, "ana");
        con_llave.autenticacion = Autenticacion::Llave;
        assert_eq!(clave_guardada(Some(&guardado), &con_llave), None);
    }

    #[test]
    fn el_foco_tras_un_fallo_va_al_campo_que_hay_que_corregir() {
        use nucleo::conexion::LLAVE_NO_RECONOCIDA;
        let auth = ErrorConexion::Fallo(FalloConexion::Autenticacion);
        assert_eq!(campo_tras_error(&auth, Autenticacion::Clave), CampoConexion::Clave);
        assert_eq!(campo_tras_error(&auth, Autenticacion::Llave), CampoConexion::Llave);
        let protegida = ErrorConexion::Llave(LLAVE_PROTEGIDA);
        assert_eq!(campo_tras_error(&protegida, Autenticacion::Llave), CampoConexion::Frase);
        let frase = ErrorConexion::Llave(LLAVE_FRASE_INCORRECTA);
        assert_eq!(campo_tras_error(&frase, Autenticacion::Llave), CampoConexion::Frase);
        let rara = ErrorConexion::Llave(LLAVE_NO_RECONOCIDA);
        assert_eq!(campo_tras_error(&rara, Autenticacion::Llave), CampoConexion::Llave);
        let red = ErrorConexion::Fallo(FalloConexion::Rechazada);
        assert_eq!(campo_tras_error(&red, Autenticacion::Clave), CampoConexion::Servidor);
    }

    #[test]
    fn la_pregunta_de_llave_cambiada_trae_las_dos_huellas() {
        assert_eq!(
            texto_llave_cambiada("srv", "SHA256:aaa", "SHA256:bbb"),
            "La llave del servidor srv no es la que se recordaba. Puede ser un cambio legítimo (se reinstaló \
             el servidor) o que alguien esté interceptando la conexión.\n\nHuella recordada: SHA256:aaa\nHuella \
             recibida: SHA256:bbb\n\n¿Conectar de todos modos y recordar la nueva?"
        );
    }

    #[test]
    fn las_teclas_de_acceso_de_la_pantalla_no_se_repiten() {
        let todos: Vec<&str> = crate::ventana::ROTULOS_PROGRAMA.iter().chain(ROTULOS).copied().collect();
        assert_eq!(crate::ventana::teclas_repetidas(&todos), Vec::<char>::new());
    }
}
