//! La sección «Correo»: la configuración de Postfix y Dovecot, por
//! pestañas. Nada se guarda hasta revisar los cambios y aplicarlos.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use nucleo::correo::validacion::texto_errores;
use nucleo::correo::valores::Valores;
use nucleo::correo::{esquema, lectura};
use remoto::error::ErrorRemoto;
use remoto::operaciones::correo::{self as operaciones, Certificado, Leido, Revision, Trabajo, TrabajoCertbot};
use remoto::operaciones::ErrorOperacion;
use remoto::tareas::{Estado, Tarea};
use serde_json::json;
use wxdragon::prelude::*;

use crate::formulario_correo::{Entorno, Formulario};
use crate::panel_tarea::PanelTarea;
use crate::seccion_programas::maquina;
use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};
use crate::{dialogos, estilo};

#[cfg(test)]
mod tests;

pub const NOMBRE: &str = "Correo";

const R_APLICAR: &str = "&Revisar y aplicar…";
const R_RELEER: &str = "&Volver a leer";
/// El mismo botón mientras no se pudo leer nada.
const R_LEER: &str = "&Ver configuración";

/// Los rótulos con tecla de acceso de la sección.
pub const ROTULOS: &[&str] = &[R_APLICAR, R_RELEER];

const T_APLICAR: &str = "Revisar y aplicar";
const T_RELEER: &str = "Volver a leer";
const T_CERTIFICADO: &str = "Obtener certificado";

const LEYENDO: &str = "Leyendo la configuración del servidor…";
const SIN_ROOT: &str = "Para ver y cambiar la configuración del correo hacen falta privilegios de root. Pulse «Ver configuración» y escriba la contraseña de sudo.";
const NADA: &str = "No hay nada que cambiar: la configuración del servidor ya es esa.";
const CONFIRMA_APLICAR: &str = "Estos son los cambios. Antes de escribir se hace una copia de seguridad de cada archivo, y si la configuración nueva no es válida se restaura. ¿Aplicarlos?";
const CONFIRMA_CERTIFICADO: &str = "Se va a pedir el certificado a Let's Encrypt con certbot. Si falla varias veces seguidas, Let's Encrypt bloquea los intentos durante un rato: revise antes los datos y, si usa el proxy inverso, que el reenvío ya esté configurado.\n\n¿Continuar?";
const CONFIRMA_RELEER: &str = "Se descartan los cambios que no aplicó y se vuelve a leer la configuración del servidor. ¿Continuar?";
const LEIDA: &str = "Configuración leída del servidor.";
pub const OCUPADO: &str = "Hay una operación del correo en curso.";
/// La clave del campo de acción que pide el certificado.
const ACCION_CERTIFICADO: &str = "obtener_cert";

/// El encabezado de la vista previa: la pregunta y los avisos.
pub fn texto_confirmacion(avisos: &[String]) -> String {
    if avisos.is_empty() {
        return CONFIRMA_APLICAR.to_owned();
    }
    let lineas: Vec<String> = avisos.iter().map(|aviso| format!("• {aviso}")).collect();
    format!("{CONFIRMA_APLICAR}\n\nAtención:\n{}", lineas.join("\n"))
}

/// Lo que se dice de una tarea que terminó sin que se la viera: su
/// mensaje si salió bien y su error si no. `None` si no hay nada que decir.
pub fn mensaje_tardio(estado: Estado, mensaje: Option<&str>, error: Option<&str>) -> Option<String> {
    let texto = match estado {
        Estado::Corriendo => None,
        Estado::Terminada => mensaje,
        Estado::Fallida | Estado::Cancelada => error,
    };
    texto.filter(|texto| !texto.is_empty()).map(|texto| format!("Terminó mientras estaba en otra pantalla. {texto}"))
}

/// Qué se puede usar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Botones {
    pub aplicar: bool,
    pub releer: bool,
    pub formulario: bool,
}

/// Qué se puede usar según haya configuración leída y una tarea en curso.
pub fn disponibles(cargado: bool, en_tarea: bool) -> Botones {
    Botones { aplicar: cargado && !en_tarea, releer: !en_tarea, formulario: cargado && !en_tarea }
}

/// Tras obtener un certificado todavía falta aplicarlo: al releer se
/// conserva lo que el usuario eligió.
pub fn conserva(titulo: &str) -> bool {
    titulo == operaciones::TITULO_CERTIFICADO
}

/// Si lo que se calculó en la época `pedida` sigue valiendo: entre tanto
/// se pudo desconectar, o entrar o salir de un contenedor, y entonces es
/// de otra máquina.
pub fn vigente(pedida: u64, actual: u64) -> bool {
    pedida == actual
}

fn mensaje_de(tarea: &Tarea) -> Option<String> {
    tarea.resultado().and_then(|resultado| resultado["mensaje"].as_str().map(str::to_owned))
}

struct Correo {
    contexto: Contexto,
    panel: Panel,
    resumen: StaticText,
    /// Lo que contiene el formulario: no se ve hasta leer el servidor.
    contenido: Panel,
    formulario: Rc<Formulario>,
    aplicar: Button,
    releer: Button,
    panel_tarea: PanelTarea,
    /// El formulario muestra lo que se leyó del servidor.
    cargado: Cell<bool>,
    /// Se está leyendo el servidor.
    leyendo: Cell<bool>,
    /// Hay una comprobación previa en curso: no se empieza otra operación.
    ocupado: Cell<bool>,
    /// La tarea de este grupo que se está siguiendo.
    siguiendo: RefCell<Option<Arc<Tarea>>>,
    /// Las tareas cuyo final ya se contó.
    vistas: RefCell<HashSet<u64>>,
    /// Cambia con la sesión: lo leído de otro servidor (o de otro
    /// contenedor) no sirve.
    epoca: Cell<u64>,
    /// Se pidió leer mientras ya se estaba leyendo: al terminar se lee
    /// otra vez (conservando lo escrito, o no), porque lo que llegue puede
    /// ser de antes de que terminara una tarea.
    relectura: Cell<Option<bool>>,
}

impl Correo {
    fn anunciar(&self, texto: &str) {
        self.contexto.anunciador.anunciar(texto);
    }

    fn decir(&self, texto: &str) {
        self.resumen.set_label(texto);
        self.resumen.wrap(self.panel.get_size().width.max(200) - 2 * estilo::MARGEN);
        self.panel.layout();
    }

    fn habilitar(&self) {
        let botones = disponibles(self.cargado.get(), self.siguiendo.borrow().is_some());
        self.aplicar.enable(botones.aplicar);
        self.releer.enable(botones.releer);
        self.releer.set_label(if self.cargado.get() { R_RELEER } else { R_LEER });
        if self.cargado.get() {
            self.formulario.habilitar(botones.formulario);
        }
    }

    /// Olvida lo leído y lo escrito: las contraseñas que se hayan tecleado
    /// no quedan en los controles.
    fn olvidar(&self) {
        self.cargado.set(false);
        self.formulario.poner(&Valores::default());
        self.contenido.show(false);
        self.habilitar();
        self.panel.layout();
    }

    /// Si se puede empezar una operación. Si no, lo dice.
    fn libre(&self, titulo: &str) -> bool {
        if self.ocupado.get() || self.leyendo.get() {
            self.anunciar(OCUPADO);
            return false;
        }
        match self.contexto.tareas.exigir_libre(operaciones::GRUPO) {
            Ok(()) => true,
            Err(ocupada) => {
                dialogos::error(&self.contexto.marco, titulo, &ocupada.to_string());
                false
            }
        }
    }

    /// Lee la configuración al entrar a la sección, si se puede sin pedir
    /// la contraseña de sudo. Si no, dice qué hace falta y espera a que se
    /// pulse «Ver configuración».
    fn cargar_al_entrar(self: &Rc<Self>) {
        if self.leyendo.get() {
            self.relectura.set(Some(false));
            return;
        }
        self.leyendo.set(true);
        self.decir(LEYENDO);
        let epoca = self.epoca.get();
        let yo = self.clone();
        self.contexto.sesion.root_sin_preguntar(move |resultado| {
            yo.leyendo.set(false);
            yo.relectura.set(None);
            if epoca != yo.epoca.get() {
                // Se preguntó en otro servidor o en otro contenedor.
                yo.decir("");
                if yo.panel.is_shown() && yo.contexto.sesion.resumen().activa {
                    yo.cargar_al_entrar();
                }
                return;
            }
            match resultado {
                Ok(true) => yo.cargar(false, None),
                Ok(false) => {
                    yo.decir(SIN_ROOT);
                    yo.anunciar(SIN_ROOT);
                }
                Err(ErrorRemoto::SinSesion) => yo.decir(""),
                Err(error) => {
                    yo.decir("");
                    yo.contexto.sesion.mostrar_error(NOMBRE, &error);
                }
            }
        });
    }

    /// Lee la configuración del servidor y la pone en el formulario. Con
    /// `conservar`, lo que el usuario ya cambió se mantiene. Al terminar
    /// bien anuncia `anuncio`, o el resumen.
    fn cargar(self: &Rc<Self>, conservar: bool, anuncio: Option<&'static str>) {
        if self.leyendo.get() {
            self.relectura.set(Some(conservar));
            return;
        }
        let previos = (conservar && self.cargado.get()).then(|| self.formulario.leer());
        self.leyendo.set(true);
        self.decir(LEYENDO);
        let epoca = self.epoca.get();
        let yo = self.clone();
        self.contexto.sesion.operar_como_root(
            |conexion| operaciones::leer(conexion),
            move |resultado| {
                yo.leyendo.set(false);
                let relectura = yo.relectura.take();
                if epoca == yo.epoca.get()
                    && let Some(conservar) = relectura
                {
                    return yo.cargar(conservar, anuncio);
                }
                if epoca != yo.epoca.get() {
                    // Se pidió a otro servidor o a otro contenedor.
                    yo.decir("");
                    if yo.panel.is_shown() && yo.contexto.sesion.resumen().activa {
                        yo.cargar_al_entrar();
                    }
                    return;
                }
                match resultado {
                    None => {
                        yo.olvidar();
                        yo.decir(SIN_ROOT);
                        yo.anunciar(SIN_ROOT);
                    }
                    Some(Err(ErrorOperacion::Validacion(motivo))) => {
                        // Falta Postfix o Dovecot.
                        yo.olvidar();
                        yo.decir(&motivo);
                        yo.anunciar(&motivo);
                    }
                    Some(Err(ErrorOperacion::Remoto(ErrorRemoto::SinSesion))) => yo.decir(""),
                    Some(Err(error)) => {
                        yo.decir("");
                        yo.contexto.sesion.mostrar_fallo(NOMBRE, &error);
                    }
                    Some(Ok(leido)) => yo.mostrar(leido, previos, anuncio),
                }
            },
        );
    }

    fn mostrar(&self, leido: Leido, previos: Option<Valores>, anuncio: Option<&'static str>) {
        let Leido { estado, valores } = leido;
        let pagina = self.formulario.pagina();
        self.formulario.entorno().poner(lectura::fuentes(&estado), lectura::notas(&estado), lectura::secretos_guardados(&estado));
        self.formulario.poner(&match previos {
            Some(previos) => valores.con(&previos),
            None => valores,
        });
        self.formulario.elegir_pagina(pagina);
        self.cargado.set(true);
        self.contenido.show(true);
        self.formulario.recolocar_todo();
        self.habilitar();
        let resumen = lectura::resumen(&estado);
        self.decir(&resumen);
        self.anunciar(anuncio.unwrap_or(&resumen));
    }

    /// Pasa a seguir una tarea del grupo en el panel.
    fn seguir(&self, tarea: Arc<Tarea>) {
        self.panel_tarea.seguir(tarea.clone(), false);
        self.anunciar(&format!("{}: en curso.", tarea.titulo()));
        self.siguiendo.replace(Some(tarea));
        // El foco no se queda en un control que se deshabilita.
        if !self.panel_tarea.enfocar_cancelar() {
            self.panel_tarea.enfocar_salida();
        }
        self.habilitar();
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
        self.habilitar();
        if !self.panel.is_shown() {
            // Se cuenta al volver a la sección.
            return;
        }
        // El final abre un diálogo: va fuera del reloj de las tareas, y
        // solo si para entonces no se desconectó.
        let yo = self.clone();
        self.contexto.sesion.en_fondo(|_| Ok(()), move |_| yo.al_terminar(&tarea));
    }

    fn al_terminar(self: &Rc<Self>, tarea: &Tarea) {
        if !self.vistas.borrow_mut().insert(tarea.id()) {
            return;
        }
        self.panel_tarea.refrescar();
        // El resultado se cuenta enseguida: el panel ya no hace falta.
        if tarea.estado() == Estado::Terminada {
            self.panel_tarea.ocultar();
        }
        let titulo = tarea.titulo();
        match tarea.estado() {
            Estado::Corriendo => {}
            Estado::Terminada => {
                dialogos::mensaje(&self.contexto.marco, titulo, &mensaje_de(tarea).unwrap_or_default());
                self.cargar(conserva(titulo), None);
            }
            Estado::Cancelada => self.anunciar("Operación cancelada."),
            Estado::Fallida if tarea.conexion_perdida() => {
                self.contexto.sesion.mostrar_error(titulo, &ErrorRemoto::ConexionPerdida);
            }
            Estado::Fallida => {
                let error = tarea.error().filter(|error| !error.is_empty()).unwrap_or_else(|| "La operación falló.".to_owned());
                dialogos::error(&self.contexto.marco, titulo, &error);
            }
        }
    }

    /// Cuenta una tarea que terminó mientras se miraba otra sección.
    fn contar_tardia(self: &Rc<Self>, tarea: &Tarea) {
        if !self.vistas.borrow_mut().insert(tarea.id()) {
            return;
        }
        let titulo = tarea.titulo();
        if tarea.estado() == Estado::Fallida && tarea.conexion_perdida() {
            return;
        }
        if let Some(texto) = mensaje_tardio(tarea.estado(), mensaje_de(tarea).as_deref(), tarea.error().as_deref()) {
            let (lineas, _) = tarea.lineas_desde(0);
            dialogos::texto_largo(&self.contexto.marco, titulo, &texto, &lineas.join("\n"));
        }
        if tarea.estado() == Estado::Terminada {
            self.panel_tarea.ocultar();
            self.cargar(conserva(titulo), None);
        }
    }

    fn lanzar(&self, titulo_dialogo: &str, lanzada: Result<Arc<Tarea>, remoto::tareas::TareaOcupada>) {
        match lanzada {
            Ok(tarea) => self.seguir(tarea),
            Err(ocupada) => dialogos::error(&self.contexto.marco, titulo_dialogo, &ocupada.to_string()),
        }
    }

    fn lanzar_aplicar(&self, trabajo: Box<Trabajo>) {
        let Some(conexion) = self.contexto.sesion.conexion() else {
            // Se aceptó, pero ya no hay conexión: que no parezca hecho.
            return self.contexto.sesion.mostrar_error(T_APLICAR, &ErrorRemoto::SinSesion);
        };
        let lanzada = self.contexto.tareas.lanzar(operaciones::GRUPO, operaciones::TITULO_APLICAR, false, move |tarea| {
            let mensaje = trabajo.ejecutar(&*conexion, &mut |linea| tarea.agregar(linea))?;
            Ok(json!({ "mensaje": mensaje }))
        });
        self.lanzar(T_APLICAR, lanzada);
    }

    fn lanzar_certificado(&self, trabajo: TrabajoCertbot) {
        let Some(conexion) = self.contexto.sesion.conexion() else {
            // Se aceptó, pero ya no hay conexión: que no parezca hecho.
            return self.contexto.sesion.mostrar_error(T_CERTIFICADO, &ErrorRemoto::SinSesion);
        };
        let lanzada = self.contexto.tareas.lanzar(operaciones::GRUPO, operaciones::TITULO_CERTIFICADO, true, move |tarea| {
            let cancelacion = tarea.cancelacion();
            let mensaje = trabajo.ejecutar(&*conexion, cancelacion.as_ref(), &mut |linea| tarea.agregar(linea))?;
            Ok(json!({ "mensaje": mensaje }))
        });
        self.lanzar(T_CERTIFICADO, lanzada);
    }

    /// Calcula los cambios, los muestra y, si se aceptan, los aplica.
    fn revisar(self: &Rc<Self>) {
        if !self.cargado.get() || !self.libre(T_APLICAR) {
            return;
        }
        let valores = Arc::new(self.formulario.leer());
        self.anunciar("Calculando los cambios…");
        self.ocupado.set(true);
        let (yo, enviados, epoca) = (self.clone(), valores.clone(), self.epoca.get());
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::revisar(conexion, &enviados),
            move |resultado| {
                yo.ocupado.set(false);
                if !vigente(epoca, yo.epoca.get()) {
                    // Se calculó para otro servidor o para otro contenedor.
                    return yo.anunciar("Operación cancelada");
                }
                let marco = &yo.contexto.marco;
                match resultado {
                    None => yo.anunciar("Operación cancelada"),
                    Some(Err(error)) => yo.contexto.sesion.mostrar_fallo(T_APLICAR, &error),
                    Some(Ok(Revision::Errores(errores))) => {
                        dialogos::mensaje(marco, "Revise la configuración", &texto_errores(&errores, valores.relays()));
                        if let Some(primero) = errores.first() {
                            yo.formulario.enfocar(&primero.clave, primero.indice);
                        }
                    }
                    Some(Ok(Revision::Vacio)) => dialogos::mensaje(marco, T_APLICAR, NADA),
                    Some(Ok(Revision::Cambios { texto, avisos, trabajo })) => {
                        let acepta = dialogos::confirmar_texto(marco, T_APLICAR, &texto_confirmacion(&avisos), &texto, "Aplicar");
                        if acepta && vigente(epoca, yo.epoca.get()) {
                            yo.lanzar_aplicar(trabajo);
                        } else {
                            yo.anunciar("Operación cancelada");
                        }
                    }
                }
            },
        );
    }

    /// Pide el certificado a Let's Encrypt con lo que dice el formulario.
    fn certificado(self: &Rc<Self>) {
        if !self.cargado.get() || !self.libre(T_CERTIFICADO) {
            return;
        }
        if !dialogos::confirmar(&self.contexto.marco, T_CERTIFICADO, CONFIRMA_CERTIFICADO, "Continuar") {
            return;
        }
        let valores = self.formulario.leer();
        self.ocupado.set(true);
        let (yo, epoca) = (self.clone(), self.epoca.get());
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::preparar_certificado(conexion, &valores),
            move |resultado| {
                yo.ocupado.set(false);
                if !vigente(epoca, yo.epoca.get()) {
                    return yo.anunciar("Operación cancelada");
                }
                match resultado {
                    None => yo.anunciar("Operación cancelada"),
                    Some(Err(error)) => yo.contexto.sesion.mostrar_fallo(T_CERTIFICADO, &error),
                    Some(Ok(Certificado::Rechazado(motivo))) => dialogos::mensaje(&yo.contexto.marco, T_CERTIFICADO, &motivo),
                    Some(Ok(Certificado::Listo(trabajo))) => yo.lanzar_certificado(trabajo),
                }
            },
        );
    }

    /// Descarta lo que no se aplicó y vuelve a leer el servidor.
    fn volver_a_leer(self: &Rc<Self>) {
        if !self.libre(T_RELEER) {
            return;
        }
        if self.cargado.get() && !dialogos::confirmar(&self.contexto.marco, T_RELEER, CONFIRMA_RELEER, T_RELEER) {
            return;
        }
        self.cargar(false, Some(LEIDA));
    }

    /// Al volver a la sección: se retoma la tarea que siga corriendo, se
    /// cuenta la que terminó sin verse y, si no hay nada leído, se lee.
    fn al_mostrar(self: &Rc<Self>) {
        if self.siguiendo.borrow().is_some() {
            return;
        }
        let tarea = self.contexto.tareas.del_grupo(operaciones::GRUPO);
        match tarea {
            Some(tarea) if tarea.estado() == Estado::Corriendo => {
                if !self.cargado.get() {
                    self.cargar_al_entrar();
                }
                self.seguir(tarea);
            }
            Some(tarea) if !self.vistas.borrow().contains(&tarea.id()) => {
                self.contar_tardia(&tarea);
                if !self.cargado.get() {
                    self.cargar_al_entrar();
                }
            }
            _ if !self.cargado.get() => self.cargar_al_entrar(),
            _ => {}
        }
    }

    /// Lleva el foco al primer campo, si hay formulario.
    fn enfocar(&self) -> bool {
        if !self.cargado.get() || self.siguiendo.borrow().is_some() {
            return false;
        }
        self.formulario.enfocar_primero();
        true
    }
}

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();

    let resumen = StaticText::builder(&panel).with_label("").build();
    caja.add(&resumen, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);

    // --- El formulario ----------------------------------------------------------
    let contenido = Panel::builder(&panel).build();
    let caja_contenido = BoxSizer::builder(Orientation::Vertical).build();
    let entorno = Entorno::nuevo(contexto.anunciador.clone());
    let formulario = Formulario::crear(&contenido, &caja_contenido, esquema::pestanas(), &entorno);
    contenido.set_sizer(caja_contenido, true);
    contenido.show(false);
    caja.add(&contenido, 1, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);

    // --- Botones ------------------------------------------------------------------
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let aplicar = Button::builder(&panel).with_label(R_APLICAR).build();
    let releer = Button::builder(&panel).with_label(R_LEER).build();
    fila.add(&aplicar, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&releer, 0, SizerFlag::Right, estilo::SEPARACION);
    caja.add_sizer(&fila, 0, SizerFlag::Bottom, estilo::SEPARACION);
    aplicar.enable(false);

    let panel_tarea = PanelTarea::nuevo(&panel, contexto, move || releer.set_focus());
    caja.add(&panel_tarea.panel(), 0, SizerFlag::Expand, 0);
    panel.set_sizer(caja, true);

    let seccion = Rc::new(Correo {
        contexto: contexto.clone(),
        panel,
        resumen,
        contenido,
        formulario,
        aplicar,
        releer,
        panel_tarea,
        cargado: Cell::new(false),
        leyendo: Cell::new(false),
        ocupado: Cell::new(false),
        siguiendo: RefCell::new(None),
        vistas: RefCell::new(HashSet::new()),
        epoca: Cell::new(0),
        relectura: Cell::new(None),
    });

    let s = seccion.clone();
    aplicar.on_click(move |_| s.revisar());
    let s = seccion.clone();
    releer.on_click(move |_| s.volver_a_leer());
    let s = seccion.clone();
    seccion.formulario.al_accion(move |clave| {
        if clave == ACCION_CERTIFICADO {
            s.certificado();
        }
    });

    let s = seccion.clone();
    contexto.al_cambiar_tareas(move || s.revisar_tarea());
    // Al desconectar, o al entrar o salir de un contenedor, la
    // configuración es la de otra máquina, y lo escrito se olvida.
    let s = seccion.clone();
    let visto = RefCell::new(maquina(&contexto.sesion.resumen()));
    contexto.sesion.al_cambiar(move || {
        let ahora = maquina(&s.contexto.sesion.resumen());
        if *visto.borrow() == ahora {
            return;
        }
        let activa = ahora.0;
        visto.replace(ahora);
        s.epoca.set(s.epoca.get() + 1);
        s.olvidar();
        s.decir("");
        if activa && s.panel.is_shown() {
            s.al_mostrar();
        }
    });

    let s = seccion.clone();
    let revisar: Rc<dyn Fn()> = Rc::new(move || s.revisar());
    let s = seccion.clone();
    let volver: Rc<dyn Fn()> = Rc::new(move || s.volver_a_leer());
    let acciones = vec![
        Accion { etiqueta: "Revisar y aplicar…", atajo: None, tecla_local: None, inicia_grupo: false, ejecutar: revisar },
        Accion { etiqueta: T_RELEER, atajo: Some("F5"), tecla_local: None, inicia_grupo: false, ejecutar: volver },
    ];

    let s = seccion.clone();
    let al_mostrar: Rc<dyn Fn()> = Rc::new(move || s.al_mostrar());
    let s = seccion.clone();
    let enfocar: Rc<dyn Fn() -> bool> = Rc::new(move || s.enfocar());

    SeccionCreada {
        panel,
        acciones,
        foco: Rc::new(releer),
        rotulos: ROTULOS.to_vec(),
        otras_teclas: &[],
        al_mostrar: Some(al_mostrar),
        puede_salir: None,
        enfocar: Some(enfocar),
        pruebas: pruebas(&seccion),
    }
}

/// Los pasos de la autoprueba, que corre sin conexión.
fn pruebas(seccion: &Rc<Correo>) -> Vec<Prueba> {
    let s = seccion.clone();
    let paso: Prueba = Box::new(move || {
        if s.cargado.get() || s.contenido.is_shown() || s.aplicar.is_enabled() {
            return Err("sin leer el servidor, la sección de correo muestra el formulario".into());
        }
        if !s.releer.is_enabled() {
            return Err("sin tarea en curso no se puede volver a leer".into());
        }
        // Sin nada leído, revisar no hace nada ni abre diálogos.
        dialogos::anotados();
        s.revisar();
        if !dialogos::anotados().is_empty() {
            return Err("sin configuración leída se pudo pedir revisar".into());
        }
        // Con lo de un servidor de ejemplo, el formulario se ve y se
        // puede aplicar; al olvidarlo, vuelve a quedar vacío.
        let estado = nucleo::correo::estado::Estado::leer(nucleo::correo::EJEMPLO, None);
        let valores = lectura::leer_valores(&estado);
        let hostname = valores.texto("hostname").to_owned();
        if s.releer.get_label() != R_LEER {
            return Err("sin nada leído, el botón no ofrece ver la configuración".into());
        }
        s.mostrar(Leido { estado, valores }, None, None);
        if s.releer.get_label() != R_RELEER {
            return Err("con la configuración leída, el botón no ofrece volver a leerla".into());
        }
        if !s.contenido.is_shown() || !s.aplicar.is_enabled() {
            return Err("con la configuración leída no se ve el formulario".into());
        }
        if !s.resumen.get_label().starts_with("Postfix ") {
            return Err(format!("el resumen dice «{}»", s.resumen.get_label()));
        }
        if hostname.is_empty() || s.formulario.leer().texto("hostname") != hostname {
            return Err("el formulario no muestra el nombre del servidor".into());
        }
        s.ocupado.set(true);
        s.revisar();
        s.ocupado.set(false);
        if !dialogos::anotados().is_empty() || s.contexto.anunciador.ultimo() != OCUPADO {
            return Err("con una comprobación en curso se pudo empezar otra".into());
        }
        s.olvidar();
        s.decir("");
        if s.contenido.is_shown() || s.aplicar.is_enabled() || !s.formulario.leer().texto("hostname").is_empty() {
            return Err("al olvidar, el formulario de correo no quedó vacío".into());
        }
        Ok(true)
    });
    vec![paso]
}
