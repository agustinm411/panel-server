//! El estado de la conexión en la interfaz: quién está conectado, si la
//! sesión está elevada, y el pedido de elevación con sudo.
//!
//! Todas las secciones trabajan a través de [`Sesion`]: corre su trabajo
//! en un hilo aparte con la conexión actual y devuelve el resultado al
//! hilo de la interfaz.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use nucleo::comando::CONEXION_PERDIDA;
use nucleo::conexion::ELEVACION_FALLIDA;
use nucleo::contenedores::{Fila, Motor};
use remoto::conexion::Conexion;
use remoto::error::ErrorRemoto;
use remoto::operaciones::ErrorOperacion;
use wxdragon::prelude::*;
use zeroize::Zeroizing;

use crate::anuncio::Anunciador;
use crate::{dialogos, hilo};

const TITULO_ELEVACION: &str = "Elevación de privilegios";

/// El primer campo de la barra de estado: a qué servidor se está conectado
/// y, solo si se trabaja dentro de uno, en qué contenedor. El contenedor va
/// primero: si falta lugar se corta el final.
pub fn texto_barra(descripcion: Option<&str>, contenedor: Option<&str>, root: bool, activa: bool) -> String {
    let servidor = match descripcion {
        None => "Sin conexión".to_owned(),
        Some(descripcion) if !activa => format!("{descripcion} (sin conexión)"),
        Some(descripcion) if root => format!("{descripcion} (root)"),
        Some(descripcion) => descripcion.to_owned(),
    };
    match contenedor {
        Some(nombre) => format!("Contenedor {nombre}, en {servidor}"),
        None => servidor,
    }
}

/// Dónde se está trabajando, dicho en una frase.
pub fn texto_destino(
    descripcion: &str,
    contenedor: Option<&str>,
    contenedor_perdido: bool,
    activa: bool,
) -> String {
    if !activa {
        return CONEXION_PERDIDA.to_owned();
    }
    match contenedor {
        Some(nombre) if contenedor_perdido => format!(
            "El contenedor {nombre} ya no está en marcha. Pulse «Salir del contenedor» para volver a trabajar en \
             el servidor."
        ),
        Some(nombre) => {
            format!(
                "Conectado a {descripcion}. Las acciones se ejecutan dentro del contenedor {nombre}."
            )
        }
        None => format!("Conectado a {descripcion}."),
    }
}

/// La etiqueta del pedido de contraseña de sudo.
pub fn etiqueta_clave(usuario: &str) -> String {
    let quien = if usuario.is_empty() {
        "el usuario remoto"
    } else {
        usuario
    };
    format!("Contraseña de sudo para {quien}:")
}

/// Lo que se pregunta cuando falta permiso: qué pasó y qué se ofrece.
pub fn texto_permiso(mensaje: &str, pregunta: &str) -> String {
    if pregunta.is_empty() { mensaje.to_owned() } else { format!("{mensaje}\n\n{pregunta}") }
}

/// Si tiene sentido pedir la elevación: con conexión viva, sin ser ya
/// root y fuera de un contenedor (dentro, lo de root va con `-u 0`).
pub fn puede_elevar(activa: bool, root: bool, en_contenedor: bool) -> bool {
    activa && !root && !en_contenedor
}

/// La pregunta antes de cortar una operación en curso. `accion` es
/// «Cerrar» o «Desconectar».
pub fn pregunta_con_tareas(titulo_tarea: &str, accion: &str) -> String {
    format!(
        "Hay una operación en curso: {titulo_tarea}. Si cierra el programa se interrumpe. ¿{accion} de todos \
         modos?"
    )
}

/// Lo que la interfaz muestra de la sesión.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Resumen {
    /// `usuario@servidor[:puerto]`, si hay conexión.
    pub descripcion: Option<String>,
    pub usuario: String,
    /// Falso si no hay conexión o se perdió.
    pub activa: bool,
    /// Elevada con sudo, o dentro de un contenedor.
    pub root: bool,
    /// Nombre del contenedor en el que se trabaja.
    pub contenedor: Option<String>,
    pub contenedor_perdido: bool,
    /// La huella de la llave del servidor.
    pub huella: Option<String>,
    /// Es la primera conexión con este servidor: la huella no se había
    /// visto antes.
    pub primera_vez: bool,
}

type Oyentes = RefCell<Vec<Rc<dyn Fn()>>>;

/// Lo que se llama con el resultado de una elevación.
type AlElevar = Box<dyn FnOnce(bool)>;

/// Los que esperan el resultado de la elevación en curso. Mientras hay
/// una, los pedidos nuevos se suman a ella: la contraseña se pide una
/// sola vez aunque varias operaciones necesiten root a la vez.
#[derive(Default)]
struct Espera(RefCell<Option<Vec<AlElevar>>>);

impl Espera {
    /// Anota a quien espera. Dice si le toca empezar la elevación.
    fn anotar(&self, al_terminar: AlElevar) -> bool {
        let mut lista = self.0.borrow_mut();
        match lista.as_mut() {
            Some(lista) => {
                lista.push(al_terminar);
                false
            }
            None => {
                *lista = Some(vec![al_terminar]);
                true
            }
        }
    }

    /// Entrega el resultado a todos los que esperaban.
    fn terminar(&self, elevada: bool) {
        let lista = self.0.borrow_mut().take();
        for al_terminar in lista.into_iter().flatten() {
            al_terminar(elevada);
        }
    }

    /// Deja de esperar sin avisar a nadie: la conexión ya no existe.
    fn olvidar(&self) {
        self.0.borrow_mut().take();
    }
}

struct Interior {
    marco: Frame,
    anunciador: Anunciador,
    conexion: RefCell<Option<Arc<Conexion>>>,
    /// La conexión se cayó: sigue anotada hasta que el usuario desconecte.
    perdida: Cell<bool>,
    /// Cambia al conectar y al desconectar: lo que llega de una conexión
    /// anterior se descarta.
    epoca: Cell<u64>,
    /// Cuántos trabajos en fondo de esta conexión no han vuelto.
    en_vuelo: Cell<usize>,
    /// Los que esperan la elevación en curso.
    espera: Espera,
    /// Los de las secciones: se olvidan al desconectar.
    oyentes: Oyentes,
    /// Los de la ventana: quedan siempre.
    fijos: Oyentes,
    al_desconectar: RefCell<Option<Rc<dyn Fn()>>>,
}

/// Lo que se dice si un trabajo en fondo se rompe por un defecto del programa.
pub const ERROR_INTERNO: &str = "El programa tuvo un error interno y la operación no terminó. Vuelva a intentarlo.";

/// Corre `trabajo`; si entra en pánico lo devuelve como error, para que
/// quien espera la respuesta no se quede ocupado para siempre.
fn sin_panico<T>(trabajo: impl FnOnce() -> Result<T, ErrorRemoto>) -> Result<T, ErrorRemoto> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(trabajo))
        .unwrap_or_else(|_| Err(ErrorRemoto::Otro(ERROR_INTERNO.to_owned())))
}

/// Aparta el fallo de la conexión, que la sesión atiende (perder la
/// conexión, elevar), del de la operación, que solo se le dice a la persona.
fn separar<T>(resultado: Result<T, ErrorOperacion>) -> Result<Result<T, ErrorOperacion>, ErrorRemoto> {
    match resultado {
        Err(ErrorOperacion::Remoto(error)) => Err(error),
        otro => Ok(otro),
    }
}

fn juntar<T>(resultado: Result<Result<T, ErrorOperacion>, ErrorRemoto>) -> Result<T, ErrorOperacion> {
    resultado.unwrap_or_else(|error| Err(error.into()))
}

/// La sesión con el servidor, vista desde la interfaz. Se copia; todas
/// las copias comparten estado.
#[derive(Clone)]
pub struct Sesion(Rc<Interior>);

/// Qué hace falta para elevar.
enum Paso {
    YaEsRoot,
    SinClave,
    PideClave,
}

impl Sesion {
    pub fn nueva(marco: &Frame, anunciador: &Anunciador) -> Sesion {
        Sesion(Rc::new(Interior {
            marco: *marco,
            anunciador: anunciador.clone(),
            conexion: RefCell::new(None),
            perdida: Cell::new(false),
            epoca: Cell::new(0),
            en_vuelo: Cell::new(0),
            espera: Espera::default(),
            oyentes: RefCell::default(),
            fijos: RefCell::default(),
            al_desconectar: RefCell::new(None),
        }))
    }

    /// La conexión abierta, si hay.
    pub fn conexion(&self) -> Option<Arc<Conexion>> {
        self.0.conexion.borrow().clone()
    }

    /// Lo que hay que mostrar de la sesión en este momento.
    pub fn resumen(&self) -> Resumen {
        let Some(conexion) = self.conexion() else {
            return Resumen::default();
        };
        let contenedor = conexion.contenedor();
        Resumen {
            descripcion: Some(conexion.descripcion().to_owned()),
            usuario: conexion.usuario_remoto().to_owned(),
            activa: !self.0.perdida.get(),
            root: conexion.es_root(),
            contenedor: contenedor.map(|c| c.nombre),
            contenedor_perdido: conexion.contenedor_perdido(),
            huella: conexion.huella().map(str::to_owned),
            primera_vez: conexion.primera_vez(),
        }
    }

    /// Empieza a trabajar con una conexión recién abierta.
    pub(crate) fn poner(&self, conexion: Arc<Conexion>) {
        self.0.conexion.replace(Some(conexion));
        self.0.perdida.set(false);
        self.0.epoca.set(self.0.epoca.get() + 1);
        self.0.en_vuelo.set(0);
        self.avisar();
    }

    /// Deja de usar la conexión y la entrega para cerrarla. Los oyentes
    /// de las secciones se olvidan: su estado era de esa conexión.
    pub(crate) fn quitar(&self) -> Option<Arc<Conexion>> {
        let conexion = self.0.conexion.take();
        self.0.perdida.set(false);
        self.0.epoca.set(self.0.epoca.get() + 1);
        self.0.en_vuelo.set(0);
        self.0.oyentes.borrow_mut().clear();
        self.0.espera.olvidar();
        self.avisar();
        conexion
    }

    /// Corre `trabajo` en un hilo aparte con la conexión actual y entrega
    /// el resultado a `al_volver` en el hilo de la interfaz. Sin conexión
    /// entrega `SinSesion`. Si entre tanto se desconectó, no entrega nada.
    pub fn en_fondo<T: Send + 'static>(
        &self,
        trabajo: impl FnOnce(&Conexion) -> Result<T, ErrorRemoto> + Send + 'static,
        al_volver: impl FnOnce(Result<T, ErrorRemoto>) + 'static,
    ) {
        let Some(conexion) = self.conexion() else {
            al_volver(Err(ErrorRemoto::SinSesion));
            return;
        };
        let epoca = self.0.epoca.get();
        let yo = self.clone();
        self.0.en_vuelo.set(self.0.en_vuelo.get() + 1);
        hilo::en_fondo(
            move || sin_panico(|| trabajo(&conexion)),
            move |resultado| {
                if yo.0.epoca.get() != epoca {
                    return;
                }
                yo.0.en_vuelo.set(yo.0.en_vuelo.get().saturating_sub(1));
                if matches!(resultado, Err(ErrorRemoto::ConexionPerdida)) {
                    yo.perder();
                }
                al_volver(resultado);
            },
        );
    }

    /// Hay algún trabajo en fondo de esta conexión que no ha vuelto.
    pub fn hay_en_vuelo(&self) -> bool {
        self.0.en_vuelo.get() > 0
    }

    /// Anota que la conexión se cayó. La primera vez lo anuncia con
    /// urgencia y avisa a los oyentes.
    fn perder(&self) {
        if self.0.perdida.get() || self.0.conexion.borrow().is_none() {
            return;
        }
        self.0.perdida.set(true);
        if let Some(conexion) = self.conexion() {
            // La elevación de una conexión que ya no existe no vale nada.
            conexion.olvidar_elevacion();
        }
        self.0.anunciador.anunciar_urgente(CONEXION_PERDIDA);
        self.avisar();
    }

    /// Se llama cada tanto: nota una conexión que se cayó estando ociosa.
    pub(crate) fn vigilar(&self) {
        if !self.0.perdida.get() && self.conexion().is_some_and(|conexion| !conexion.activa()) {
            self.perder();
        }
    }

    /// Dice un error. La conexión perdida y la cancelación no abren un
    /// diálogo por cada operación que falle: se anuncian.
    pub fn mostrar_error(&self, titulo: &str, error: &ErrorRemoto) {
        match error {
            ErrorRemoto::ConexionPerdida => {
                let ya_anotada = self.0.perdida.get();
                self.perder();
                if ya_anotada || self.0.conexion.borrow().is_none() {
                    self.0.anunciador.anunciar_urgente(CONEXION_PERDIDA);
                }
            }
            ErrorRemoto::Cancelada => self.0.anunciador.anunciar(&error.to_string()),
            otro => dialogos::error(&self.0.marco, titulo, &otro.to_string()),
        }
    }

    /// Averigua si se puede trabajar como root sin pedir la contraseña.
    /// Para lo que se lee solo, al entrar a una sección: ahí no se abre un
    /// diálogo que nadie pidió.
    pub fn root_sin_preguntar(&self, al_volver: impl FnOnce(Result<bool, ErrorRemoto>) + 'static) {
        self.en_fondo(|conexion| Ok(conexion.es_root() || conexion.sudo_sin_clave()?), al_volver);
    }

    /// Consigue privilegios de root, pidiendo la contraseña de sudo si
    /// hace falta. `al_terminar` recibe si quedaron disponibles.
    /// Si ya hay una elevación en curso, se suma a ella.
    pub fn elevar(&self, al_terminar: impl FnOnce(bool) + 'static) {
        if !self.0.espera.anotar(Box::new(al_terminar)) {
            return;
        }
        let yo = self.clone();
        self.empezar_elevacion(move |elevada| yo.0.espera.terminar(elevada));
    }

    fn empezar_elevacion(&self, al_terminar: impl FnOnce(bool) + 'static) {
        let yo = self.clone();
        self.en_fondo(
            |conexion| {
                if conexion.es_root() {
                    Ok(Paso::YaEsRoot)
                } else if conexion.sudo_sin_clave()? {
                    Ok(Paso::SinClave)
                } else {
                    Ok(Paso::PideClave)
                }
            },
            move |paso| match paso {
                Err(error) => {
                    yo.mostrar_error(TITULO_ELEVACION, &error);
                    al_terminar(false);
                }
                Ok(Paso::YaEsRoot) => al_terminar(true),
                Ok(Paso::SinClave) => yo.verificar(None, al_terminar),
                Ok(Paso::PideClave) => {
                    let usuario = yo.resumen().usuario;
                    match dialogos::pedir_clave(
                        &yo.0.marco,
                        TITULO_ELEVACION,
                        &etiqueta_clave(&usuario),
                    ) {
                        Some(clave) => yo.verificar(Some(Zeroizing::new(clave)), al_terminar),
                        None => al_terminar(false),
                    }
                }
            },
        );
    }

    fn verificar(
        &self,
        clave: Option<Zeroizing<String>>,
        al_terminar: impl FnOnce(bool) + 'static,
    ) {
        self.0.anunciador.anunciar("Verificando privilegios…");
        let yo = self.clone();
        self.en_fondo(
            move |conexion| conexion.elevar(clave.as_ref().map(|c| c.as_str())),
            move |resultado| match resultado {
                Ok(true) => {
                    yo.0.anunciador.anunciar("Sesión con privilegios de root.");
                    yo.avisar();
                    al_terminar(true);
                }
                Ok(false) => {
                    dialogos::error(&yo.0.marco, TITULO_ELEVACION, ELEVACION_FALLIDA);
                    al_terminar(false);
                }
                Err(error) => {
                    yo.mostrar_error(TITULO_ELEVACION, &error);
                    al_terminar(false);
                }
            },
        );
    }

    /// La elevación pedida a mano, desde el menú o el botón: además dice
    /// que se consiguió.
    pub fn solicitar_elevacion(&self) {
        let yo = self.clone();
        self.elevar(move |elevada| {
            if elevada {
                dialogos::mensaje(
                    &yo.0.marco,
                    TITULO_ELEVACION,
                    "Privilegios de root obtenidos correctamente",
                );
            }
        });
    }

    /// Corre `trabajo`; si pide root y la sesión no está elevada, eleva y
    /// lo repite. Entrega `None` si no se quiso o no se pudo elevar.
    pub fn como_root<T: Send + 'static>(
        &self,
        trabajo: impl Fn(&Conexion) -> Result<T, ErrorRemoto> + Send + Sync + 'static,
        al_volver: impl FnOnce(Option<Result<T, ErrorRemoto>>) + 'static,
    ) {
        let trabajo = Arc::new(trabajo);
        let primero = trabajo.clone();
        let yo = self.clone();
        self.en_fondo(
            move |conexion| primero(conexion),
            move |resultado| match resultado {
                Err(ErrorRemoto::NecesitaRoot) => {
                    let otra = yo.clone();
                    yo.elevar(move |elevada| {
                        if elevada {
                            otra.en_fondo(
                                move |conexion| trabajo(conexion),
                                move |r| al_volver(Some(r)),
                            );
                        } else {
                            al_volver(None);
                        }
                    });
                }
                otro => al_volver(Some(otro)),
            },
        );
    }

    /// Como `en_fondo`, para las operaciones de `remoto::operaciones`.
    pub fn operar<T: Send + 'static>(
        &self,
        trabajo: impl FnOnce(&Conexion) -> Result<T, ErrorOperacion> + Send + 'static,
        al_volver: impl FnOnce(Result<T, ErrorOperacion>) + 'static,
    ) {
        self.en_fondo(move |conexion| separar(trabajo(conexion)), move |resultado| al_volver(juntar(resultado)));
    }

    /// Como `como_root`, para las operaciones de `remoto::operaciones`.
    pub fn operar_como_root<T: Send + 'static>(
        &self,
        trabajo: impl Fn(&Conexion) -> Result<T, ErrorOperacion> + Send + Sync + 'static,
        al_volver: impl FnOnce(Option<Result<T, ErrorOperacion>>) + 'static,
    ) {
        self.como_root(move |conexion| separar(trabajo(conexion)), move |resultado| al_volver(resultado.map(juntar)));
    }

    /// Corre `trabajo(conexion, false)`, con la identidad del usuario
    /// conectado; si falta permiso, pregunta y lo repite como root
    /// (`trabajo(conexion, true)`), elevando si hace falta. Entrega `None`
    /// si no se quiso o no se pudo elevar.
    pub fn con_permiso<T: Send + 'static>(
        &self,
        trabajo: impl Fn(&Conexion, bool) -> Result<T, ErrorOperacion> + Send + Sync + 'static,
        al_volver: impl FnOnce(Option<Result<T, ErrorOperacion>>) + 'static,
    ) {
        let trabajo = Arc::new(trabajo);
        let primero = trabajo.clone();
        let yo = self.clone();
        self.operar_como_root(
            move |conexion| primero(conexion, false),
            move |resultado| match resultado {
                Some(Err(ErrorOperacion::FaltaPermiso { mensaje, pregunta })) => {
                    let texto = texto_permiso(&mensaje, &pregunta);
                    if dialogos::confirmar(&yo.0.marco, "Permiso denegado", &texto, "Usar root") {
                        yo.operar_como_root(move |conexion| trabajo(conexion, true), al_volver);
                    } else {
                        al_volver(None);
                    }
                }
                otro => al_volver(otro),
            },
        );
    }

    /// Dice por qué no se hizo una operación. Si el servidor respondió
    /// algo, se muestra entero, para leerlo con calma.
    pub fn mostrar_fallo(&self, titulo: &str, error: &ErrorOperacion) {
        match error {
            ErrorOperacion::Remoto(error) => self.mostrar_error(titulo, error),
            ErrorOperacion::Fallo { mensaje, salida } if !salida.is_empty() => {
                dialogos::texto_largo(&self.0.marco, titulo, mensaje, salida)
            }
            otro => dialogos::error(&self.0.marco, titulo, &otro.to_string()),
        }
    }

    /// Pasa a trabajar dentro del contenedor de `fila` y avisa a las
    /// secciones. Devuelve lo que se anuncia.
    pub fn entrar_contenedor(&self, fila: &Fila, motor: &Motor, usuario: &str) -> Option<String> {
        let mensaje = self.conexion()?.entrar_en(fila, motor, usuario);
        self.avisar();
        Some(mensaje)
    }

    /// Vuelve a trabajar en el servidor y avisa a las secciones. Devuelve
    /// lo que se anuncia; nada si no se estaba dentro de un contenedor.
    pub fn salir_contenedor(&self) -> Option<String> {
        let mensaje = self.conexion()?.salir_de()?;
        self.avisar();
        Some(mensaje)
    }

    /// Registra algo que se llama al conectar, elevar, perder la conexión
    /// y entrar o salir de un contenedor. Se olvida al desconectar.
    pub fn al_cambiar(&self, oyente: impl Fn() + 'static) {
        self.0.oyentes.borrow_mut().push(Rc::new(oyente));
    }

    /// Como `al_cambiar`, para la ventana: no se olvida nunca.
    pub(crate) fn al_cambiar_siempre(&self, oyente: impl Fn() + 'static) {
        self.0.fijos.borrow_mut().push(Rc::new(oyente));
    }

    /// Avisa a los oyentes de que algo de la sesión cambió.
    pub fn avisar(&self) {
        let oyentes: Vec<Rc<dyn Fn()>> = self
            .0
            .fijos
            .borrow()
            .iter()
            .chain(self.0.oyentes.borrow().iter())
            .cloned()
            .collect();
        for oyente in oyentes {
            oyente();
        }
    }

    /// Lo que hace la ventana cuando se pide desconectar.
    pub(crate) fn poner_desconexion(&self, hacer: impl Fn() + 'static) {
        self.0.al_desconectar.replace(Some(Rc::new(hacer)));
    }

    /// Cierra la conexión y vuelve a la pantalla de conexión.
    pub fn desconectar(&self) {
        let hacer = self.0.al_desconectar.borrow().clone();
        if let Some(hacer) = hacer {
            hacer();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_fallo_de_la_conexion_se_separa_del_fallo_de_la_operacion() {
        let de_conexion: Result<u8, ErrorOperacion> = Err(ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot));
        assert_eq!(separar(de_conexion.clone()), Err(ErrorRemoto::NecesitaRoot));
        assert_eq!(juntar(separar(de_conexion.clone())), de_conexion);
        let de_operacion: Result<u8, ErrorOperacion> = Err(ErrorOperacion::Validacion("no".into()));
        assert_eq!(separar(de_operacion.clone()), Ok(de_operacion.clone()));
        assert_eq!(juntar(separar(de_operacion.clone())), de_operacion);
        assert_eq!(juntar(separar(Ok::<u8, ErrorOperacion>(7))), Ok(7));
    }

    #[test]
    fn un_trabajo_que_entra_en_panico_vuelve_como_error() {
        assert_eq!(sin_panico(|| Ok::<u8, ErrorRemoto>(7)), Ok(7));
        let roto = sin_panico(|| -> Result<u8, ErrorRemoto> { panic!("a propósito") });
        assert_eq!(roto, Err(ErrorRemoto::Otro(ERROR_INTERNO.to_owned())));
    }

    #[test]
    fn la_pregunta_por_falta_de_permiso_junta_el_mensaje_y_la_pregunta() {
        assert_eq!(texto_permiso("No se pudo abrir.", "¿Desea reintentarlo?"), "No se pudo abrir.\n\n¿Desea reintentarlo?");
        assert_eq!(texto_permiso("No se pudo abrir.", ""), "No se pudo abrir.");
    }

    #[test]
    fn la_barra_dice_a_quien_se_esta_conectado_y_como() {
        assert_eq!(texto_barra(Some("ana@srv"), None, false, true), "ana@srv");
        assert_eq!(texto_barra(Some("ana@srv"), None, true, true), "ana@srv (root)");
        assert_eq!(
            texto_barra(Some("ana@srv"), None, true, false),
            "ana@srv (sin conexión)"
        );
        assert_eq!(texto_barra(None, None, false, false), "Sin conexión");
    }

    #[test]
    fn la_barra_nombra_el_contenedor_solo_si_se_esta_en_uno() {
        assert_eq!(texto_barra(Some("ana@srv"), Some("web"), true, true), "Contenedor web, en ana@srv (root)");
    }

    #[test]
    fn el_texto_del_destino_tiene_los_cuatro_casos() {
        assert_eq!(
            texto_destino("ana@srv", None, false, true),
            "Conectado a ana@srv."
        );
        assert_eq!(
            texto_destino("ana@srv", Some("web"), false, true),
            "Conectado a ana@srv. Las acciones se ejecutan dentro del contenedor web."
        );
        assert_eq!(
            texto_destino("ana@srv", Some("web"), true, true),
            "El contenedor web ya no está en marcha. Pulse «Salir del contenedor» para volver a trabajar en el \
             servidor."
        );
        assert_eq!(
            texto_destino("ana@srv", Some("web"), false, false),
            CONEXION_PERDIDA
        );
        assert_eq!(
            texto_destino("ana@srv", None, false, false),
            CONEXION_PERDIDA
        );
    }

    #[test]
    fn la_etiqueta_de_la_clave_nombra_al_usuario() {
        assert_eq!(etiqueta_clave("ana"), "Contraseña de sudo para ana:");
        assert_eq!(
            etiqueta_clave(""),
            "Contraseña de sudo para el usuario remoto:"
        );
    }

    #[test]
    fn solo_se_puede_pedir_elevar_con_conexion_viva_sin_root_y_fuera_de_un_contenedor() {
        assert!(puede_elevar(true, false, false));
        assert!(!puede_elevar(false, false, false));
        assert!(!puede_elevar(true, true, false));
        assert!(!puede_elevar(true, false, true));
    }

    #[test]
    fn la_pregunta_al_desconectar_nombra_la_operacion() {
        assert_eq!(
            pregunta_con_tareas("Comprimir", "Desconectar"),
            "Hay una operación en curso: Comprimir. Si cierra el programa se interrumpe. ¿Desconectar de todos \
             modos?"
        );
        assert_eq!(
            pregunta_con_tareas("Comprimir", "Cerrar"),
            "Hay una operación en curso: Comprimir. Si cierra el programa se interrumpe. ¿Cerrar de todos modos?"
        );
    }

    #[test]
    fn varios_pedidos_de_elevacion_comparten_una_sola() {
        let espera = Espera::default();
        let vistos = Rc::new(RefCell::new(Vec::new()));
        let anotar = |nombre: &'static str| {
            let vistos = vistos.clone();
            espera.anotar(Box::new(move |elevada| vistos.borrow_mut().push((nombre, elevada))))
        };
        assert!(anotar("primero"), "al primero le toca empezar la elevación");
        assert!(!anotar("segundo"), "el segundo espera a la que ya está en curso");
        assert!(vistos.borrow().is_empty());
        espera.terminar(true);
        assert_eq!(*vistos.borrow(), vec![("primero", true), ("segundo", true)]);
        assert!(anotar("tercero"), "terminada la anterior, se puede empezar otra");
    }

    #[test]
    fn al_desconectar_los_que_esperaban_la_elevacion_se_olvidan() {
        let espera = Espera::default();
        let llamado = Rc::new(Cell::new(false));
        let l = llamado.clone();
        assert!(espera.anotar(Box::new(move |_| l.set(true))));
        espera.olvidar();
        espera.terminar(true);
        assert!(!llamado.get());
        assert!(espera.anotar(Box::new(|_| {})));
    }
}
