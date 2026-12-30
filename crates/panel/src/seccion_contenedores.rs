//! Sección «Contenedores»: la lista de contenedores de Docker, también los
//! detenidos, y lo que se hace con el elegido. Los botones se habilitan
//! según su estado: solo se detiene o se entra a uno en marcha, y solo se
//! elimina uno detenido.
//!
//! Arrancar un proyecto (`docker compose up -d`) y actualizar una imagen
//! pueden tardar minutos: son tareas, y su salida se ve en vivo. Lo que se
//! ejecuta lo decide `remoto::operaciones::contenedores`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use nucleo::compose::formulario::Crudo;
use nucleo::contenedores::{self as logica, Fila, Motor, OCUPADO, Operacion};
use nucleo::rutas;
use remoto::actualizacion::Estado;
use remoto::docker_hub::Hub;
use remoto::error::ErrorRemoto;
use remoto::operaciones::ErrorOperacion;
use remoto::operaciones::contenedores as operaciones;
use remoto::tareas::{Estado as EstadoTarea, Tarea};
use serde_json::Value;
use wxdragon::keycode::WXK_DELETE;
use wxdragon::prelude::*;

use crate::asistente_compose::{self, Salida};
use crate::dialogos_contenedores::{self, Dockerfile};
use crate::formulario_compose::nombre_proyecto;
use crate::hilo::Vigencia;
use crate::panel_tarea::{self, PanelTarea};
use crate::selector::{self, Elegido, Modo};
use crate::sesion::Resumen;
use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};
use crate::{dialogos, estilo, teclas};

#[cfg(test)]
mod tests;

pub const NOMBRE: &str = "Contenedores";

const GRUPO: &str = "contenedores";

const R_MOTOR: &str = "&Motor:";
const R_ANADIR: &str = "Añad&ir contenedor…";
const R_ELIMINAR: &str = "Eliminar con&tenedor";
const R_DETENER: &str = "&Detener contenedor";
const R_REINICIAR: &str = "&Reiniciar contenedor";
const R_ARRANCAR: &str = "Arrancar &proyecto…";
const R_ENTRAR: &str = "&Entrar a este contenedor";
const R_ACTUALIZAR_IMAGEN: &str = "Actualizar ima&gen…";
const R_COMPROBAR: &str = "Compro&bar actualizaciones";
const R_ACTUALIZAR: &str = "Act&ualizar";
const R_TABLA: &str = "Contenedores del ser&vidor:";

/// Los rótulos con tecla de acceso de la sección.
pub const ROTULOS: &[&str] = &[
    R_MOTOR,
    R_ANADIR,
    R_ELIMINAR,
    R_DETENER,
    R_REINICIAR,
    R_ARRANCAR,
    R_ENTRAR,
    R_ACTUALIZAR_IMAGEN,
    R_COMPROBAR,
    R_ACTUALIZAR,
    R_TABLA,
    panel_tarea::R_SALIDA,
    panel_tarea::R_CANCELAR,
];

const COLUMNAS: [(&str, i32); 6] =
    [("Nombre", 170), ("Imagen", 200), ("Estado", 170), ("Actualización", 170), ("Puertos", 170), ("ID", 110)];

pub const SIN_ELECCION: &str = "Seleccione un contenedor de la lista";
const SIN_ROOT: &str = "Hacen falta privilegios de root para usar Docker en este servidor.";
const SIN_REINTENTO: &str = "Ya no se sabe qué se había pedido. Vuelva a pedir la operación; se hará con privilegios de root.";
const T_LISTA: &str = "No se pudo leer la lista de contenedores";
const T_ANADIR: &str = "Añadir contenedor";
const T_ARRANCAR: &str = "Arrancar proyecto";
const T_GUARDAR: &str = "Guardar archivo Compose";
const T_VALIDACION: &str = "Validación del archivo Compose";
const CONSULTANDO: &str = "Consultando las imágenes, redes y volúmenes del servidor…";
pub const NO_GUARDADO: &str = "No se guardó el archivo Compose. Lo rellenado se puede retomar con Añadir.";
pub const PREGUNTA_BORRADOR: &str = "Hay un proyecto Compose sin guardar de la vez anterior.\n\n¿Desea seguir con él? Si elige No, se empieza \
                                     uno nuevo y el anterior se descarta.";
const PREGUNTA_ARRANCAR_GUARDADO: &str = "El archivo está guardado y es válido.\n\n¿Arrancar el proyecto ahora?";
const T_ENTRAR: &str = "Entrar a este contenedor";
const T_ACTUALIZAR_IMAGEN: &str = "Actualizar imagen";
const T_COMPROBAR: &str = "Comprobar actualizaciones";

/// Lo que se puede pedir en la sección.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boton {
    Anadir,
    Operar(Operacion),
    Arrancar,
    Entrar,
    ActualizarImagen,
    Comprobar,
    Actualizar,
}

pub fn titulo(boton: Boton) -> &'static str {
    match boton {
        Boton::Operar(operacion) => operacion.titulo(),
        Boton::Anadir => T_ANADIR,
        Boton::Arrancar => T_ARRANCAR,
        Boton::Entrar => T_ENTRAR,
        Boton::ActualizarImagen => T_ACTUALIZAR_IMAGEN,
        Boton::Comprobar => T_COMPROBAR,
        Boton::Actualizar => "Actualizar",
    }
}

/// Qué botones se pueden usar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Botones {
    pub anadir: bool,
    pub eliminar: bool,
    pub detener: bool,
    pub reiniciar: bool,
    pub arrancar: bool,
    pub entrar: bool,
    pub actualizar_imagen: bool,
    pub comprobar: bool,
    pub actualizar: bool,
}

impl Botones {
    fn de(&self, boton: Boton) -> bool {
        match boton {
            Boton::Operar(Operacion::Eliminar) => self.eliminar,
            Boton::Operar(Operacion::Detener) => self.detener,
            Boton::Operar(Operacion::Reiniciar) => self.reiniciar,
            Boton::Anadir => self.anadir,
            Boton::Arrancar => self.arrancar,
            Boton::Entrar => self.entrar,
            Boton::ActualizarImagen => self.actualizar_imagen,
            Boton::Comprobar => self.comprobar,
            Boton::Actualizar => self.actualizar,
        }
    }
}

/// Los botones según el motor, si hay una operación en curso, el
/// contenedor elegido y cuántos hay en la lista.
pub fn disponibilidad(gestionable: bool, ocupado: bool, fila: Option<&Fila>, cuantos: usize) -> Botones {
    let libre = gestionable && !ocupado;
    let en_marcha = fila.filter(|_| libre).map(Fila::en_marcha);
    Botones {
        anadir: libre,
        eliminar: en_marcha == Some(false),
        detener: en_marcha == Some(true),
        reiniciar: en_marcha.is_some(),
        arrancar: libre,
        entrar: en_marcha == Some(true),
        actualizar_imagen: en_marcha.is_some(),
        comprobar: libre && cuantos > 0,
        actualizar: !ocupado,
    }
}

/// Las celdas de una fila; la de actualización, vacía hasta que se comprueba.
pub fn celdas(fila: &Fila, actualizacion: Option<Estado>) -> [String; 6] {
    [
        fila.nombre.clone(),
        fila.imagen.clone(),
        fila.estado.clone(),
        actualizacion.map(Estado::texto).unwrap_or_default().to_owned(),
        fila.puertos.clone(),
        fila.id.clone(),
    ]
}

/// Lo que se explica del estado de actualización del contenedor elegido.
pub fn texto_detalle(actualizacion: Option<Estado>) -> String {
    actualizacion.map(|estado| format!("{}. {}", estado.texto(), estado.detalle())).unwrap_or_default()
}

/// El renglón de arriba cuando hay un solo motor.
pub fn rotulo_motor(motores: &[Motor]) -> String {
    motores.first().map(|motor| format!("Motor: {}", motor.descripcion())).unwrap_or_default()
}

pub fn pregunta_arrancar(ruta: &str) -> String {
    format!(
        "¿Arrancar el proyecto definido en {ruta}?\n\nSi faltan imágenes se descargarán, y eso puede tardar varios minutos."
    )
}

pub fn pregunta_permiso(estado: &str) -> String {
    format!("{estado}\n\nEl servidor negó el permiso. ¿Desea reintentarlo con privilegios de root?")
}

pub fn pregunta_borrar_imagen(texto: &str) -> String {
    format!(
        "¿Eliminar la imagen anterior, {texto}?\n\nEl contenedor ya no la usa. Si la usa otro contenedor, Docker no la \
         borrará."
    )
}

/// Dónde se abre el selector de «Arrancar proyecto»: en la carpeta del
/// último archivo Compose, o en la personal.
pub fn pregunta_carpeta(proyecto: &str, dentro: &str, ruta: &str) -> String {
    format!("¿Guardarlo dentro de una carpeta nueva «{proyecto}»?\n\nSí: {dentro}\nNo: {ruta}")
}

pub fn pregunta_reemplazar(ruta: &str) -> String {
    format!("Ya existe {ruta}.\n\n¿Reemplazarlo?")
}

pub fn carpeta_inicial(ultimo: Option<&str>) -> String {
    ultimo.map(|ruta| rutas::carpeta_de(ruta).to_owned()).unwrap_or_default()
}

/// Cómo terminó la tarea que se seguía, sea un arranque o una actualización.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Final {
    pub ok: bool,
    pub estado: String,
    pub falta_permiso: bool,
    /// Solo en un arranque: el archivo Compose.
    pub ruta: Option<String>,
    /// Solo en una actualización: se recreó el contenedor.
    pub actualizado: bool,
    /// El ID y la descripción de la imagen que dejó de usarse.
    pub imagen_anterior: Option<(String, String)>,
}

impl Final {
    pub fn de(resultado: Option<Value>) -> Final {
        let resultado = resultado.unwrap_or_default();
        let texto = |valor: &Value| valor.as_str().map(str::to_owned);
        let anterior = &resultado["imagen_anterior"];
        Final {
            ok: resultado["ok"].as_bool().unwrap_or(false),
            estado: texto(&resultado["estado"]).unwrap_or_default(),
            falta_permiso: resultado["falta_permiso"].as_bool().unwrap_or(false),
            ruta: texto(&resultado["ruta"]),
            actualizado: resultado["actualizado"].as_bool().unwrap_or(false),
            imagen_anterior: texto(&anterior["id"]).zip(texto(&anterior["texto"])),
        }
    }
}

/// Lo que toca al terminar la tarea que se seguía.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paso {
    /// La tarea falló: se explica y se vuelve a leer la lista.
    Fallo,
    /// Salió bien: se vuelve a leer la lista.
    Recargar,
    /// El servidor negó el permiso: se ofrece repetirla como root.
    OfrecerRoot,
    /// No salió bien: se muestra la salida del servidor.
    MostrarSalida,
}

pub fn paso_final(terminada: bool, fin: &Final) -> Paso {
    if !terminada {
        Paso::Fallo
    } else if fin.ok {
        Paso::Recargar
    } else if fin.falta_permiso {
        Paso::OfrecerRoot
    } else {
        Paso::MostrarSalida
    }
}

/// Lo que se repite como root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reintento {
    /// El arranque de ese archivo Compose.
    Arranque(String),
    Actualizacion(operaciones::Peticion),
    /// Ya no se sabe qué se había pedido.
    Nada,
}

pub fn reintento(fin: &Final, peticion: Option<operaciones::Peticion>) -> Reintento {
    match (&fin.ruta, peticion) {
        (Some(ruta), _) => Reintento::Arranque(ruta.clone()),
        (None, Some(peticion)) => Reintento::Actualizacion(operaciones::Peticion { root: true, ..peticion }),
        (None, None) => Reintento::Nada,
    }
}

/// En qué máquina se está trabajando: si hay conexión y dentro de qué
/// contenedor. Elevar la sesión no la cambia.
/// Lo que se anuncia al leer la sección justo después de entrar a un
/// contenedor: primero la entrada, que si no quedaría pisada.
pub fn con_entrada(entrada: Option<String>, mensaje: &str) -> String {
    match entrada {
        Some(entrada) => format!("{entrada} {mensaje}"),
        None => mensaje.to_owned(),
    }
}

/// Tras fallar la lista, si todavía tiene sentido pedirle algo al servidor.
pub fn sigue_el_servidor(error: Option<&ErrorOperacion>) -> bool {
    !matches!(
        error,
        None | Some(ErrorOperacion::Remoto(
            ErrorRemoto::SinSesion | ErrorRemoto::ConexionPerdida | ErrorRemoto::ContenedorPerdido(_)
        ))
    )
}

/// Lo que se dice si una consulta termina con otra sección delante: su
/// diálogo no se abre encima de lo que se está haciendo.
const OTRA_SECCION: &str = "La consulta terminó, pero ya no está en Contenedores. Vuelva a pedirlo desde esa sección.";

fn maquina(resumen: &Resumen) -> (bool, Option<String>) {
    (resumen.activa, resumen.contenedor.clone())
}

struct Contenedores {
    contexto: Contexto,
    panel: Panel,
    /// El motor, cuando hay uno solo.
    motor_unico: StaticText,
    rotulo_motor: StaticText,
    /// Para elegir el motor, cuando hay varios.
    motor: Choice,
    botones: Vec<(Boton, Button)>,
    tabla: ListCtrl,
    /// El resumen de la lista, o por qué no hay lista.
    resumen: StaticText,
    /// Lo que se sabe de la actualización del contenedor elegido.
    detalle: StaticText,
    panel_tarea: PanelTarea,
    motores: RefCell<Vec<Motor>>,
    /// La posición del motor elegido.
    elegido: Cell<usize>,
    filas: RefCell<Vec<Fila>>,
    /// El estado de actualización de cada contenedor, por su ID.
    actualizaciones: RefCell<BTreeMap<String, Estado>>,
    /// Hay una operación en curso: no se empieza otra ni se cambia de motor.
    ocupado: Cell<bool>,
    /// Se está rehaciendo la tabla: los cambios de selección no cuentan.
    armando: Cell<bool>,
    /// La tarea de este grupo que se está siguiendo.
    siguiendo: RefCell<Option<Arc<Tarea>>>,
    /// El último archivo Compose guardado o arrancado.
    ultimo_compose: RefCell<Option<String>>,
    /// Lo rellenado en el asistente de Compose que no se llegó a guardar.
    borrador: RefCell<Option<Crudo>>,
    /// El Dockerfile con el que se reconstruyó cada contenedor, por nombre.
    dockerfiles: RefCell<BTreeMap<String, Dockerfile>>,
    /// La actualización que se está aplicando, por si hay que repetirla
    /// como root.
    peticion: RefCell<Option<operaciones::Peticion>>,
    /// La imagen que dejó de usarse tras actualizar (ID y descripción):
    /// se ofrece borrarla cuando la lista ya muestra el contenedor nuevo.
    imagen_anterior: RefCell<Option<(String, String)>>,
    /// El anuncio de haber entrado a un contenedor, hasta que la sección
    /// diga lo suyo.
    entrada: RefCell<Option<String>>,
    /// Solo vale la respuesta de la última lista pedida.
    vigencia: Vigencia,
}

impl Contenedores {
    fn anunciar(&self, texto: &str) {
        self.contexto.anunciador.anunciar(texto);
    }

    fn motor_actual(&self) -> Option<Motor> {
        self.motores.borrow().get(self.elegido.get()).cloned()
    }

    fn elegida(&self) -> Option<Fila> {
        let fila = usize::try_from(self.tabla.get_first_selected_item()).ok()?;
        self.filas.borrow().get(fila).cloned()
    }

    fn poner_resumen(&self, texto: &str) {
        // Solo se toca si cambió: reescribirlo hace que el lector lo repita.
        if self.resumen.get_label() != texto {
            self.resumen.set_label(texto);
        }
    }

    /// Habilita los botones según el contenedor elegido.
    fn actualizar_disponibilidad(&self) {
        let fila = self.elegida();
        let gestionable = self.motor_actual().is_some_and(|motor| motor.gestionable());
        let botones = disponibilidad(gestionable, self.ocupado.get(), fila.as_ref(), self.filas.borrow().len());
        for (boton, control) in &self.botones {
            let si = botones.de(*boton);
            // Un botón deshabilitado no puede quedarse con el foco.
            if !si && control.has_focus() {
                self.tabla.set_focus();
            }
            control.enable(si);
        }
        let actualizacion = fila.and_then(|fila| self.actualizaciones.borrow().get(&fila.id).copied());
        let detalle = texto_detalle(actualizacion);
        if self.detalle.get_label() != detalle {
            self.detalle.set_label(&detalle);
        }
    }

    fn ocupar(&self, si: bool) {
        self.ocupado.set(si);
        self.actualizar_disponibilidad();
    }

    /// Rehace la tabla. El contenedor elegido sigue elegido si sigue en la
    /// lista.
    fn dibujar(&self) {
        let elegido = self.elegida().map(|fila| fila.id);
        self.armando.set(true);
        self.tabla.delete_all_items();
        let filas = self.filas.borrow();
        let actualizaciones = self.actualizaciones.borrow();
        for (i, fila) in filas.iter().enumerate() {
            let celdas = celdas(fila, actualizaciones.get(&fila.id).copied());
            self.tabla.insert_item(i as i64, &celdas[0], None);
            for (columna, celda) in celdas.iter().enumerate().skip(1) {
                self.tabla.set_item_text_by_column(i as i64, columna as i32, celda);
            }
        }
        if let Some(lugar) = elegido.and_then(|id| filas.iter().position(|fila| fila.id == id)) {
            let estado = ListItemState::Selected | ListItemState::Focused;
            self.tabla.set_item_state(lugar as i64, estado, estado);
            self.tabla.ensure_visible(lugar as i64);
        }
        drop((filas, actualizaciones));
        self.armando.set(false);
        self.actualizar_disponibilidad();
    }

    /// Muestra el motor: un renglón si hay uno, una lista si hay varios.
    fn dibujar_motores(&self) {
        let motores = self.motores.borrow();
        let varios = motores.len() > 1;
        self.motor.clear();
        for motor in motores.iter() {
            self.motor.append(motor.descripcion());
        }
        if varios {
            self.motor.set_selection(self.elegido.get() as u32);
        }
        self.motor_unico.set_label(&if varios { String::new() } else { rotulo_motor(&motores) });
        self.motor_unico.show(!varios);
        self.rotulo_motor.show(varios);
        self.motor.show(varios);
        self.panel.layout();
    }

    /// Olvida lo que se sabía: es de otro servidor, o se entró a un
    /// contenedor.
    fn olvidar(&self) {
        self.vigencia.renovar();
        self.motores.borrow_mut().clear();
        self.elegido.set(0);
        self.filas.borrow_mut().clear();
        self.actualizaciones.borrow_mut().clear();
        self.ultimo_compose.replace(None);
        self.borrador.replace(None);
        self.dockerfiles.borrow_mut().clear();
        self.peticion.replace(None);
        self.imagen_anterior.replace(None);
        self.entrada.replace(None);
        self.ocupado.set(false);
        self.dibujar_motores();
        self.dibujar();
        self.poner_resumen("");
    }

    /// Al entrar a la sección: los motores, la tarea que siga corriendo y
    /// la lista.
    fn al_mostrar(self: &Rc<Self>) {
        if self.siguiendo.borrow().is_some() || self.contexto.sesion.conexion().is_none() {
            return;
        }
        if !self.motores.borrow().is_empty() {
            return self.retomar();
        }
        let ficha = self.vigencia.renovar();
        let yo = self.clone();
        self.contexto.sesion.operar(
            |conexion| operaciones::motores(conexion),
            move |resultado| {
                if !ficha.vigente() {
                    return;
                }
                match resultado {
                    Ok(motores) => {
                        yo.motores.replace(motores);
                        yo.elegido.set(0);
                        yo.dibujar_motores();
                        yo.retomar();
                    }
                    // Sin motores o dentro de un contenedor: se dice en la
                    // sección, que queda sin nada que hacer.
                    Err(ErrorOperacion::Validacion(mensaje) | ErrorOperacion::EnContenedor(mensaje)) => {
                        yo.poner_resumen(&mensaje);
                        yo.anunciar(&con_entrada(yo.entrada.take(), &mensaje));
                    }
                    Err(error) => {
                        yo.entrada.take();
                        yo.contexto.sesion.mostrar_fallo(NOMBRE, &error)
                    }
                }
            },
        );
    }

    /// Sigue la tarea del grupo que esté corriendo o, si no hay, lee la lista.
    fn retomar(self: &Rc<Self>) {
        match self.contexto.tareas.del_grupo(GRUPO) {
            Some(tarea) if tarea.estado() == EstadoTarea::Corriendo => self.seguir(tarea),
            _ => self.cargar(String::new()),
        }
    }

    /// Lee la lista. Al terminar se anuncia `aviso` o, si está vacío,
    /// cuántos contenedores hay.
    fn cargar(self: &Rc<Self>, aviso: String) {
        let Some(motor) = self.motor_actual() else {
            return self.al_mostrar();
        };
        let ficha = self.vigencia.renovar();
        if !motor.gestionable() {
            self.filas.borrow_mut().clear();
            self.dibujar();
            self.poner_resumen(&motor.no_gestionable());
            return self.anunciar(&motor.no_gestionable());
        }
        let yo = self.clone();
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::listar(conexion, &motor),
            move |resultado| {
                if !ficha.vigente() {
                    return;
                }
                let anterior = yo.imagen_anterior.take();
                let filas = match resultado {
                    Some(Ok(filas)) => filas,
                    otro => {
                        yo.filas.borrow_mut().clear();
                        yo.dibujar();
                        // Lo que se hizo antes de recargar se dice igual.
                        if !aviso.is_empty() {
                            yo.anunciar(&aviso);
                        }
                        let sigue = sigue_el_servidor(otro.as_ref().and_then(|leido| leido.as_ref().err()));
                        match otro {
                            // Dentro de un contenedor o con el servicio de
                            // Docker detenido: se dice en la sección.
                            Some(Err(ErrorOperacion::EnContenedor(mensaje) | ErrorOperacion::Validacion(mensaje))) => {
                                yo.poner_resumen(&mensaje);
                                yo.anunciar(&mensaje);
                            }
                            Some(Err(error)) => yo.contexto.sesion.mostrar_fallo(T_LISTA, &error),
                            _ => {
                                yo.poner_resumen(SIN_ROOT);
                                yo.anunciar(SIN_ROOT);
                            }
                        }
                        // La imagen anterior quedó sin uso aunque la lista
                        // no se haya podido leer.
                        if let Some((id, texto)) = anterior.filter(|_| sigue) {
                            yo.ofrecer_borrar_imagen(id, &texto);
                        }
                        return;
                    }
                };
                let resumen = logica::resumen(filas.len());
                yo.filas.replace(filas);
                yo.dibujar();
                yo.poner_resumen(&resumen);
                yo.anunciar(if aviso.is_empty() { &resumen } else { &aviso });
                if let Some((id, texto)) = anterior {
                    yo.ofrecer_borrar_imagen(id, &texto);
                }
            },
        );
    }

    /// Si se puede empezar una operación. Si no, lo dice.
    fn libre(&self, titulo: &str) -> bool {
        if self.ocupado.get() {
            self.anunciar(OCUPADO);
            return false;
        }
        match self.contexto.tareas.exigir_libre(GRUPO) {
            Ok(()) => true,
            Err(ocupada) => {
                dialogos::error(&self.contexto.marco, titulo, &ocupada.to_string());
                false
            }
        }
    }

    /// El motor y el contenedor elegido, si se puede operar sobre él.
    fn preparar(&self, titulo: &str) -> Option<(Motor, Fila)> {
        if !self.libre(titulo) {
            return None;
        }
        let motor = self.motor_actual().filter(Motor::gestionable)?;
        let Some(fila) = self.elegida() else {
            dialogos::mensaje(&self.contexto.marco, titulo, SIN_ELECCION);
            return None;
        };
        Some((motor, fila))
    }

    // ---- Detener, reiniciar, eliminar ----

    fn operar(self: &Rc<Self>, operacion: Operacion) {
        let titulo = operacion.titulo();
        let Some((motor, fila)) = self.preparar(titulo) else {
            return;
        };
        let marco = &self.contexto.marco;
        if !operacion.permitida(&fila) {
            return dialogos::mensaje(marco, titulo, &operacion.no_permitida(&fila));
        }
        if !dialogos::confirmar(marco, titulo, &operacion.pregunta(&fila), titulo) {
            return;
        }
        self.anunciar(&operacion.en_curso(&fila.nombre));
        self.ocupar(true);
        let yo = self.clone();
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::operar(conexion, &motor, operacion, &fila.id),
            move |resultado| {
                yo.ocupar(false);
                // La lista se recarga también si falla: el estado pudo
                // cambiar igual.
                let mensaje = match resultado {
                    Some(Ok(mensaje)) => mensaje,
                    Some(Err(error)) => {
                        yo.contexto.sesion.mostrar_fallo(titulo, &error);
                        String::new()
                    }
                    None => String::new(),
                };
                yo.cargar(mensaje);
            },
        );
    }

    // ---- Entrar a un contenedor ----

    fn entrar(self: &Rc<Self>) {
        let Some((motor, fila)) = self.preparar(T_ENTRAR) else {
            return;
        };
        let marco = &self.contexto.marco;
        if !fila.en_marcha() {
            return dialogos::mensaje(marco, T_ENTRAR, &logica::mensaje_detenido(&fila.nombre));
        }
        // Tampoco se cambia de destino con una operación en curso: seguiría
        // corriendo en el lugar anterior.
        if self.contexto.tareas.hay_en_curso() || self.contexto.sesion.hay_en_vuelo() {
            return dialogos::error(marco, T_ENTRAR, OCUPADO);
        }
        self.anunciar(&format!("Comprobando el contenedor «{}»…", fila.nombre));
        self.ocupar(true);
        let (yo, para_entrar, nombre) = (self.clone(), motor.clone(), fila.nombre.clone());
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::entrar(conexion, &para_entrar, &fila.id),
            move |resultado| {
                yo.ocupar(false);
                let marco = &yo.contexto.marco;
                match resultado {
                    None => {}
                    Some(Ok((fila, usuario))) => {
                        // Mientras se comprobaba pudo empezar otra cosa,
                        // que seguiría corriendo en el lugar anterior.
                        if yo.contexto.tareas.hay_en_curso() || yo.contexto.sesion.hay_en_vuelo() {
                            return dialogos::error(marco, T_ENTRAR, OCUPADO);
                        }
                        // La sesión avisa a todas las secciones, y a esta:
                        // lo que sabían del servidor ya no vale.
                        if let Some(mensaje) = yo.contexto.sesion.entrar_contenedor(&fila, &motor, &usuario) {
                            yo.anunciar(&mensaje);
                            // Esta sección vuelve a leerse y dirá lo suyo:
                            // la entrada va delante.
                            if yo.panel.is_shown() {
                                yo.entrada.replace(Some(mensaje));
                            }
                        }
                    }
                    Some(Err(ErrorOperacion::Validacion(mensaje))) if mensaje == logica::mensaje_sin_shell(&nombre) => {
                        yo.anunciar(&format!("No se puede entrar a «{nombre}»."));
                        dialogos::mensaje(marco, T_ENTRAR, &mensaje);
                    }
                    Some(Err(error)) => yo.contexto.sesion.mostrar_fallo(T_ENTRAR, &error),
                }
            },
        );
    }

    // ---- Añadir: el asistente de Compose ----

    fn anadir(self: &Rc<Self>) {
        if !self.libre(T_ANADIR) {
            return;
        }
        let Some(motor) = self.motor_actual().filter(Motor::gestionable) else {
            return;
        };
        let mut borrador = self.borrador.borrow().clone();
        if borrador.is_some() && !dialogos::si_no(&self.contexto.marco, asistente_compose::TITULO, PREGUNTA_BORRADOR) {
            borrador = None;
        }
        self.anunciar(CONSULTANDO);
        self.ocupar(true);
        let (yo, para_consultar) = (self.clone(), motor.clone());
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::asistente(conexion, Hub::global(), &para_consultar),
            move |resultado| {
                yo.ocupar(false);
                let datos = match resultado {
                    None => return,
                    Some(Err(error)) => return yo.contexto.sesion.mostrar_fallo(T_ANADIR, &error),
                    Some(Ok(datos)) => datos,
                };
                if !yo.panel.is_shown() {
                    return yo.anunciar(OTRA_SECCION);
                }
                if !datos.aviso.is_empty() {
                    yo.anunciar(&datos.aviso);
                }
                let contexto = &yo.contexto;
                match asistente_compose::abrir(&contexto.marco, &contexto.anunciador, datos, borrador.as_ref()) {
                    Salida::Cancelado(crudo) => {
                        yo.borrador.replace(Some(crudo));
                        yo.anunciar(NO_GUARDADO);
                    }
                    Salida::Guardar { crudo, yaml } => {
                        let proyecto = nombre_proyecto(&crudo);
                        // Hasta que el archivo esté escrito, se puede retomar.
                        yo.borrador.replace(Some(crudo));
                        yo.guardar_proyecto(motor, &proyecto, yaml);
                    }
                }
            },
        );
    }

    /// Pregunta dónde guardar el archivo y lo escribe.
    fn guardar_proyecto(self: &Rc<Self>, motor: Motor, proyecto: &str, yaml: String) {
        let marco = &self.contexto.marco;
        let titulo = "Guardar el archivo Compose en el servidor";
        let Some(Elegido::Ruta(mut ruta)) = selector::abrir(marco, &self.contexto, Modo::Guardar, titulo, "", "compose.yaml") else {
            return self.anunciar(NO_GUARDADO);
        };
        // El selector no crea carpetas; se ofrece una para el proyecto.
        if let Some(dentro) = logica::ruta_en_carpeta_propia(&ruta, proyecto)
            && dialogos::si_no(marco, "Carpeta del proyecto", &pregunta_carpeta(proyecto, &dentro, &ruta))
        {
            ruta = dentro;
        }
        self.escribir_compose(motor, ruta, yaml, false);
    }

    fn escribir_compose(self: &Rc<Self>, motor: Motor, ruta: String, yaml: String, sobrescribir: bool) {
        self.anunciar(&format!("Guardando {ruta}…"));
        self.ocupar(true);
        let (yo, para_escribir, destino, texto) = (self.clone(), motor.clone(), ruta.clone(), yaml.clone());
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::guardar_compose(conexion, &para_escribir, &destino, &texto, sobrescribir),
            move |resultado| {
                yo.ocupar(false);
                match resultado {
                    None => {}
                    Some(Err(error)) => yo.contexto.sesion.mostrar_fallo(T_GUARDAR, &error),
                    Some(Ok(operaciones::Guardado::YaExiste)) => {
                        if dialogos::confirmar(&yo.contexto.marco, T_GUARDAR, &pregunta_reemplazar(&ruta), "Reemplazar") {
                            yo.escribir_compose(motor, ruta, yaml, true);
                        } else {
                            yo.anunciar(NO_GUARDADO);
                        }
                    }
                    Some(Ok(operaciones::Guardado::Hecho(ruta))) => {
                        yo.borrador.replace(None);
                        yo.ultimo_compose.replace(Some(ruta.clone()));
                        yo.validar_compose(motor, ruta);
                    }
                }
            },
        );
    }

    /// Le pregunta a Compose si entiende el archivo y ofrece arrancarlo.
    fn validar_compose(self: &Rc<Self>, motor: Motor, ruta: String) {
        self.anunciar("Validando el archivo con Docker Compose…");
        self.ocupar(true);
        let (yo, para_validar) = (self.clone(), ruta.clone());
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::validar_compose(conexion, &motor, &para_validar),
            move |resultado| {
                yo.ocupar(false);
                let marco = &yo.contexto.marco;
                match resultado {
                    None => {}
                    Some(Err(error)) => yo.contexto.sesion.mostrar_fallo(T_GUARDAR, &error),
                    Some(Ok(validacion)) => {
                        yo.anunciar(&validacion.mensaje);
                        if validacion.valido {
                            if dialogos::confirmar(marco, T_ARRANCAR, PREGUNTA_ARRANCAR_GUARDADO, "Arrancar") {
                                yo.arrancar(ruta, false);
                            }
                        } else if !validacion.sin_compose {
                            dialogos::mensaje(marco, T_VALIDACION, &validacion.mensaje);
                        }
                    }
                }
            },
        );
    }

    // ---- Arrancar un proyecto ----

    fn elegir_y_arrancar(self: &Rc<Self>) {
        if !self.libre(T_ARRANCAR) {
            return;
        }
        let marco = &self.contexto.marco;
        let carpeta = carpeta_inicial(self.ultimo_compose.borrow().as_deref());
        let titulo = "Elegir el archivo Compose del proyecto";
        let Some(Elegido::Ruta(ruta)) = selector::abrir(marco, &self.contexto, Modo::Elegir, titulo, &carpeta, "") else {
            return;
        };
        if dialogos::confirmar(marco, T_ARRANCAR, &pregunta_arrancar(&ruta), "Arrancar") {
            self.arrancar(ruta, false);
        }
    }

    /// Lanza `docker compose up -d` como tarea. Si va con sudo se decide
    /// antes: desde el hilo de la tarea no se puede pedir la contraseña.
    fn arrancar(self: &Rc<Self>, ruta: String, root: bool) {
        let Some(motor) = self.motor_actual().filter(|_| self.libre(T_ARRANCAR)) else {
            return;
        };
        self.ocupar(true);
        let (yo, para_validar) = (self.clone(), ruta.clone());
        self.contexto.sesion.operar_como_root(
            move |conexion| {
                let ruta = operaciones::validar_ruta_arranque(&para_validar)?;
                Ok((ruta, operaciones::exigir_permiso(conexion, root)?))
            },
            move |resultado| {
                yo.ocupar(false);
                let (ruta, como_root) = match resultado {
                    None => return yo.anunciar("Operación cancelada"),
                    Some(Err(error)) => return yo.contexto.sesion.mostrar_fallo(T_ARRANCAR, &error),
                    Some(Ok(listo)) => listo,
                };
                let Some(conexion) = yo.contexto.sesion.conexion() else {
                    return;
                };
                yo.ultimo_compose.replace(Some(ruta.clone()));
                yo.peticion.replace(None);
                let titulo = operaciones::titulo_arranque(&ruta);
                let lanzada = yo.contexto.tareas.lanzar(GRUPO, &titulo, false, move |tarea| {
                    let fin = operaciones::arrancar(&*conexion, &motor, &ruta, como_root, &mut |linea| tarea.agregar(linea))?;
                    Ok(serde_json::to_value(fin).unwrap_or_default())
                });
                match lanzada {
                    Ok(tarea) => yo.seguir(tarea),
                    Err(ocupada) => dialogos::error(&yo.contexto.marco, T_ARRANCAR, &ocupada.to_string()),
                }
            },
        );
    }

    /// Pasa a seguir una tarea del grupo en el panel.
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
        let termino = self.siguiendo.borrow().as_ref().is_some_and(|tarea| tarea.estado() != EstadoTarea::Corriendo);
        if !termino {
            return;
        }
        let Some(tarea) = self.siguiendo.take() else {
            return;
        };
        // El final puede abrir un diálogo: va fuera del reloj de las
        // tareas, y solo si para entonces no se desconectó.
        let yo = self.clone();
        self.contexto.sesion.en_fondo(|_| Ok(()), move |_| yo.al_terminar(&tarea));
    }

    fn al_terminar(self: &Rc<Self>, tarea: &Tarea) {
        self.panel_tarea.refrescar();
        self.ocupar(false);
        let titulo = tarea.titulo();
        let marco = &self.contexto.marco;
        let peticion = self.peticion.take();
        let fin = Final::de(tarea.resultado());
        if let Some(peticion) = peticion.as_ref().filter(|_| fin.actualizado) {
            // Lo que se sabía de su imagen ya no vale.
            self.actualizaciones.borrow_mut().remove(&peticion.id);
        }
        match paso_final(tarea.estado() == EstadoTarea::Terminada, &fin) {
            Paso::Fallo => {
                self.anunciar(&format!("{titulo}: falló."));
                if tarea.conexion_perdida() {
                    return self.contexto.sesion.mostrar_error(titulo, &ErrorRemoto::ConexionPerdida);
                }
                dialogos::error(marco, titulo, &tarea.error().unwrap_or_default());
            }
            Paso::Recargar => {
                self.imagen_anterior.replace(fin.imagen_anterior);
                return self.cargar(fin.estado);
            }
            Paso::OfrecerRoot => {
                self.anunciar(&fin.estado);
                // El usuario no puede leer el archivo o usar Docker: se ofrece sudo.
                if dialogos::confirmar(marco, "Permiso denegado", &pregunta_permiso(&fin.estado), "Usar root") {
                    match (reintento(&fin, peticion), self.motor_actual()) {
                        (Reintento::Arranque(ruta), _) => return self.arrancar(ruta, true),
                        (Reintento::Actualizacion(peticion), Some(motor)) => return self.lanzar_actualizacion(motor, peticion),
                        _ => dialogos::mensaje(marco, titulo, SIN_REINTENTO),
                    }
                }
            }
            Paso::MostrarSalida => {
                self.anunciar(&fin.estado);
                dialogos::texto_largo(marco, titulo, &fin.estado, self.panel_tarea.salida().trim());
            }
        }
        // Puede haber arrancado una parte de los servicios.
        self.cargar(String::new());
    }

    /// Tras actualizar, la imagen anterior queda sin uso: se ofrece borrarla.
    fn ofrecer_borrar_imagen(self: &Rc<Self>, id: String, texto: &str) {
        let Some(motor) = self.motor_actual() else {
            return;
        };
        if !dialogos::confirmar(&self.contexto.marco, "Imagen anterior", &pregunta_borrar_imagen(texto), "Eliminar") {
            return;
        }
        let yo = self.clone();
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::eliminar_imagen(conexion, &motor, &id),
            move |resultado| match resultado {
                Some(Ok(mensaje)) => yo.anunciar(&mensaje),
                Some(Err(error)) => yo.contexto.sesion.mostrar_fallo("Eliminar la imagen anterior", &error),
                None => {}
            },
        );
    }

    // ---- Actualizar la imagen de un contenedor ----

    fn actualizar_imagen(self: &Rc<Self>) {
        let Some((motor, fila)) = self.preparar(T_ACTUALIZAR_IMAGEN) else {
            return;
        };
        self.anunciar(&format!("Consultando el contenedor «{}» y su imagen…", fila.nombre));
        self.ocupar(true);
        let (yo, para_consultar, id) = (self.clone(), motor.clone(), fila.id.clone());
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::info_actualizacion(conexion, Hub::global(), &para_consultar, &id),
            move |resultado| {
                yo.ocupar(false);
                let info = match resultado {
                    None => return,
                    Some(Err(error)) => return yo.contexto.sesion.mostrar_fallo(T_ACTUALIZAR_IMAGEN, &error),
                    Some(Ok(info)) => info,
                };
                yo.actualizaciones.borrow_mut().insert(fila.id.clone(), info.estado);
                yo.dibujar();
                if !yo.panel.is_shown() {
                    return yo.anunciar(OTRA_SECCION);
                }
                let recordado = yo.dockerfiles.borrow().get(&info.nombre).cloned().unwrap_or_default();
                let Some(peticion) = dialogos_contenedores::pedir_actualizacion(&yo.contexto, &info, &fila.id, &recordado) else {
                    return yo.anunciar(&format!("No se actualizó «{}».", fila.nombre));
                };
                if let Some(dockerfile) = Dockerfile::de(&peticion) {
                    yo.dockerfiles.borrow_mut().insert(info.nombre.clone(), dockerfile);
                }
                yo.lanzar_actualizacion(motor, peticion);
            },
        );
    }

    /// Prepara la actualización y la lanza como tarea. Lo que haga falta
    /// preguntar (la contraseña de sudo) se pregunta antes: desde el hilo
    /// de la tarea no se puede.
    fn lanzar_actualizacion(self: &Rc<Self>, motor: Motor, peticion: operaciones::Peticion) {
        if !self.libre(T_ACTUALIZAR_IMAGEN) {
            return;
        }
        self.ocupar(true);
        let (yo, para_preparar, pedida) = (self.clone(), motor.clone(), peticion.clone());
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::preparar(conexion, Hub::global(), &para_preparar, pedida.clone()),
            move |resultado| {
                yo.ocupar(false);
                let trabajo = match resultado {
                    None => return yo.anunciar("Operación cancelada"),
                    Some(Err(error)) => return yo.contexto.sesion.mostrar_fallo(T_ACTUALIZAR_IMAGEN, &error),
                    Some(Ok(trabajo)) => trabajo,
                };
                let Some(conexion) = yo.contexto.sesion.conexion() else {
                    return;
                };
                yo.peticion.replace(Some(peticion));
                let lanzada = yo.contexto.tareas.lanzar(GRUPO, &trabajo.titulo(), false, move |tarea| {
                    let fin = trabajo.correr(&*conexion, &mut |linea| tarea.agregar(linea))?;
                    Ok(serde_json::to_value(fin).unwrap_or_default())
                });
                match lanzada {
                    Ok(tarea) => yo.seguir(tarea),
                    Err(ocupada) => dialogos::error(&yo.contexto.marco, T_ACTUALIZAR_IMAGEN, &ocupada.to_string()),
                }
            },
        );
    }

    // ---- Comprobar actualizaciones ----

    fn comprobar(self: &Rc<Self>) {
        let Some(motor) = self.motor_actual().filter(|_| self.libre(T_COMPROBAR)) else {
            return;
        };
        self.anunciar("Comprobando si hay versiones nuevas de las imágenes…");
        self.ocupar(true);
        let yo = self.clone();
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::comprobar(conexion, Hub::global(), &motor),
            move |resultado| {
                yo.ocupado.set(false);
                match resultado {
                    Some(Ok(comprobacion)) => {
                        yo.actualizaciones.replace(comprobacion.estados);
                        yo.dibujar();
                        yo.anunciar(&comprobacion.resumen);
                    }
                    Some(Err(error)) => {
                        yo.actualizar_disponibilidad();
                        yo.contexto.sesion.mostrar_fallo(T_COMPROBAR, &error);
                    }
                    None => yo.actualizar_disponibilidad(),
                }
            },
        );
    }

    /// Se eligió otro motor en la lista.
    fn al_cambiar_motor(self: &Rc<Self>) {
        let Some(nuevo) = self.motor.get_selection().map(|i| i as usize) else {
            return;
        };
        if nuevo == self.elegido.get() {
            return;
        }
        if self.ocupado.get() {
            // No se cambia de motor con una operación del anterior en marcha.
            self.motor.set_selection(self.elegido.get() as u32);
            return self.anunciar(OCUPADO);
        }
        self.elegido.set(nuevo);
        self.filas.borrow_mut().clear();
        self.actualizaciones.borrow_mut().clear();
        self.dibujar();
        self.cargar(String::new());
    }

    fn pedir(self: &Rc<Self>, boton: Boton) {
        match boton {
            Boton::Operar(operacion) => self.operar(operacion),
            Boton::Anadir => self.anadir(),
            Boton::Arrancar => self.elegir_y_arrancar(),
            Boton::Entrar => self.entrar(),
            Boton::ActualizarImagen => self.actualizar_imagen(),
            Boton::Comprobar => self.comprobar(),
            Boton::Actualizar => {
                if self.libre(titulo(boton)) {
                    self.cargar(String::new());
                }
            }
        }
    }
}

/// Los botones, en el orden del original.
const BOTONES: [(Boton, &str); 9] = [
    (Boton::Anadir, R_ANADIR),
    (Boton::Operar(Operacion::Eliminar), R_ELIMINAR),
    (Boton::Operar(Operacion::Detener), R_DETENER),
    (Boton::Operar(Operacion::Reiniciar), R_REINICIAR),
    (Boton::Arrancar, R_ARRANCAR),
    (Boton::Entrar, R_ENTRAR),
    (Boton::ActualizarImagen, R_ACTUALIZAR_IMAGEN),
    (Boton::Comprobar, R_COMPROBAR),
    (Boton::Actualizar, R_ACTUALIZAR),
];

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();

    // --- El motor ---------------------------------------------------------------
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let centrado = SizerFlag::AlignCenterVertical | SizerFlag::Right;
    let motor_unico = StaticText::builder(&panel).with_label("").build();
    let rotulo_motor = StaticText::builder(&panel).with_label(R_MOTOR).build();
    let motor = Choice::builder(&panel).build();
    rotulo_motor.show(false);
    motor.show(false);
    fila.add(&motor_unico, 0, centrado, estilo::SEPARACION);
    fila.add(&rotulo_motor, 0, centrado, estilo::SEPARACION / 2);
    fila.add(&motor, 0, SizerFlag::AlignCenterVertical, 0);
    caja.add_sizer(&fila, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);

    // --- Botones ----------------------------------------------------------------
    let fila = WrapSizer::builder(Orientation::Horizontal).with_flags(WrapSizerFlag::RemoveLeadingSpaces).build();
    let botones: Vec<(Boton, Button)> = BOTONES
        .iter()
        .map(|(boton, rotulo)| {
            let control = Button::builder(&panel).with_label(rotulo).build();
            fila.add(&control, 0, SizerFlag::Right | SizerFlag::Bottom, estilo::SEPARACION / 2);
            (*boton, control)
        })
        .collect();
    // Dentro de un contenedor aquí no se puede hacer otra cosa que salir:
    // el botón aparece entonces. Sin tecla de acceso: no queda letra libre;
    // el atajo es el del menú Conexión.
    let salir = Button::builder(&panel).with_label("Salir del contenedor").build();
    fila.add(&salir, 0, SizerFlag::Right | SizerFlag::Bottom, estilo::SEPARACION / 2);
    salir.show(contexto.sesion.resumen().contenedor.is_some());
    let para_salir = contexto.clone();
    salir.on_click(move |_| salir_del_contenedor(&para_salir));
    caja.add_sizer(&fila, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);

    // --- La tabla -----------------------------------------------------------------
    // El rótulo se crea justo antes que la tabla: de ahí sale su nombre.
    let rotulo = StaticText::builder(&panel).with_label(R_TABLA).build();
    let tabla = ListCtrl::builder(&panel).with_style(ListCtrlStyle::Report | ListCtrlStyle::SingleSel).build();
    for (i, (columna, ancho)) in COLUMNAS.iter().enumerate() {
        tabla.insert_column(i as i64, columna, ListColumnFormat::Left, *ancho);
    }
    let resumen = StaticText::builder(&panel).with_label("").build();
    let detalle = StaticText::builder(&panel).with_label("").build();
    let (sesion, donde) = (contexto.sesion.clone(), panel);
    contexto.sesion.al_cambiar(move || {
        let dentro = sesion.resumen().contenedor.is_some();
        if salir.is_shown() != dentro {
            // Un botón que se esconde no puede quedarse con el foco.
            if !dentro && salir.has_focus() {
                tabla.set_focus();
            }
            salir.show(dentro);
            donde.layout();
        }
    });
    caja.add(&rotulo, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
    caja.add(&tabla, 3, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
    caja.add(&resumen, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
    caja.add(&detalle, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);

    // --- La operación en curso ---------------------------------------------------------
    tabla.set_min_size(Size::new(-1, estilo::ALTO_LISTA));
    let panel_tarea = PanelTarea::nuevo(&panel, contexto, move || tabla.set_focus());
    caja.add(&panel_tarea.panel(), 2, SizerFlag::Expand, 0);
    panel.set_sizer(caja, true);

    let seccion = Rc::new(Contenedores {
        contexto: contexto.clone(),
        panel,
        motor_unico,
        rotulo_motor,
        motor,
        botones,
        tabla,
        resumen,
        detalle,
        panel_tarea,
        motores: RefCell::default(),
        elegido: Cell::new(0),
        filas: RefCell::default(),
        actualizaciones: RefCell::default(),
        ocupado: Cell::new(false),
        armando: Cell::new(false),
        siguiendo: RefCell::default(),
        ultimo_compose: RefCell::default(),
        borrador: RefCell::default(),
        dockerfiles: RefCell::default(),
        peticion: RefCell::default(),
        imagen_anterior: RefCell::default(),
        entrada: RefCell::default(),
        vigencia: Vigencia::default(),
    });
    seccion.actualizar_disponibilidad();

    for (boton, control) in &seccion.botones {
        let (s, boton) = (seccion.clone(), *boton);
        control.on_click(move |_| s.pedir(boton));
    }
    let s = seccion.clone();
    motor.on_selection_changed(move |_| s.al_cambiar_motor());
    let s = seccion.clone();
    tabla.on_item_selected(move |_| {
        if !s.armando.get() {
            s.actualizar_disponibilidad();
        }
    });
    let s = seccion.clone();
    tabla.on_item_deselected(move |_| {
        if !s.armando.get() {
            s.actualizar_disponibilidad();
        }
    });
    // En la tabla, Supr elimina.
    let s = seccion.clone();
    teclas::al_pulsar(&tabla, move |tecla| {
        let es_supr = tecla.codigo == WXK_DELETE && !tecla.control && !tecla.alt;
        if es_supr {
            s.pedir(Boton::Operar(Operacion::Eliminar));
        }
        es_supr
    });

    let s = seccion.clone();
    contexto.al_cambiar_tareas(move || s.revisar_tarea());
    // Al desconectar, o al entrar o salir de un contenedor, lo que se sabía
    // es de otra máquina.
    let s = seccion.clone();
    let visto = RefCell::new(maquina(&contexto.sesion.resumen()));
    contexto.sesion.al_cambiar(move || {
        let ahora = maquina(&s.contexto.sesion.resumen());
        if *visto.borrow() == ahora {
            return;
        }
        let activa = ahora.0;
        visto.replace(ahora);
        s.olvidar();
        if activa && s.panel.is_shown() {
            s.al_mostrar();
        }
    });

    let accion = |boton: Boton, atajo: Option<&'static str>, tecla_local: Option<&'static str>| {
        let s = seccion.clone();
        Accion { etiqueta: titulo(boton), atajo, tecla_local, inicia_grupo: matches!(boton, Boton::Anadir | Boton::Arrancar | Boton::ActualizarImagen), ejecutar: Rc::new(move || s.pedir(boton)) }
    };
    let acciones = vec![
        accion(Boton::Actualizar, Some("F5"), None),
        accion(Boton::Anadir, None, None),
        accion(Boton::Operar(Operacion::Eliminar), None, Some("Supr")),
        accion(Boton::Operar(Operacion::Detener), None, None),
        accion(Boton::Operar(Operacion::Reiniciar), None, None),
        accion(Boton::Arrancar, None, None),
        accion(Boton::Entrar, None, None),
        accion(Boton::ActualizarImagen, None, None),
        accion(Boton::Comprobar, None, None),
    ];

    let s = seccion.clone();
    let al_mostrar: Rc<dyn Fn()> = Rc::new(move || s.al_mostrar());

    SeccionCreada {
        panel,
        acciones,
        foco: Rc::new(tabla),
        rotulos: ROTULOS.to_vec(),
        otras_teclas: &[],
        al_mostrar: Some(al_mostrar),
        puede_salir: None,
        enfocar: None,
        pruebas: pruebas(&seccion),
    }
}

/// Los pasos de la autoprueba, que corre sin conexión.
fn pruebas(seccion: &Rc<Contenedores>) -> Vec<Prueba> {
    let s = seccion.clone();
    let lista: Prueba = Box::new(move || {
        let habilitado = |boton: Boton| s.botones.iter().any(|(b, control)| *b == boton && control.is_enabled());
        if s.tabla.get_item_count() != 0 || habilitado(Boton::Arrancar) || !habilitado(Boton::Actualizar) {
            return Err("sin motores, la sección de contenedores no quedó vacía".into());
        }
        let docker = |clave: &str, etiqueta: &str| Motor {
            clave: clave.into(),
            etiqueta: etiqueta.into(),
            binario: format!("/usr/bin/{clave}"),
            version: format!("{etiqueta} 5"),
        };
        let fila = |nombre: &str, estado: &str, id: &str| Fila {
            nombre: nombre.into(),
            imagen: "nginx:1.27".into(),
            estado: estado.into(),
            puertos: String::new(),
            id: id.into(),
        };
        s.motores.replace(vec![docker("docker", "Docker")]);
        s.dibujar_motores();
        if s.motor_unico.get_label() != "Motor: Docker 5" || s.motor.is_shown() {
            return Err("con un solo motor no se mostró su renglón".into());
        }
        s.filas.replace(vec![fila("web", "Up 2 hours", "abc"), fila("viejo", "Exited (0) 3 days ago", "def")]);
        s.actualizaciones.borrow_mut().insert("abc".into(), Estado::Disponible);
        s.dibujar();
        if s.tabla.get_item_count() != 2 || s.tabla.get_item_text(0, 3) != "Hay actualización" {
            return Err("la tabla de contenedores no muestra las filas".into());
        }
        if habilitado(Boton::Entrar) || !habilitado(Boton::Arrancar) || !habilitado(Boton::Comprobar) {
            return Err("sin contenedor elegido los botones no quedaron como deben".into());
        }
        // Sin fila elegida se pide elegir una.
        dialogos::anotados();
        s.pedir(Boton::Operar(Operacion::Detener));
        if dialogos::anotados() != vec![("Detener contenedor".to_owned(), SIN_ELECCION.to_owned())] {
            return Err("sin elegir un contenedor no se pidió elegir uno".into());
        }
        let estado = ListItemState::Selected | ListItemState::Focused;
        s.tabla.set_item_state(0, estado, estado);
        s.actualizar_disponibilidad();
        if !habilitado(Boton::Entrar) || !habilitado(Boton::Operar(Operacion::Detener)) || habilitado(Boton::Operar(Operacion::Eliminar)) {
            return Err("con un contenedor en marcha elegido los botones no quedaron como deben".into());
        }
        if !s.detalle.get_label().starts_with("Hay actualización. ") {
            return Err("no se explica el estado de actualización del contenedor elegido".into());
        }
        // Lo que no se puede con el elegido, se dice (por el menú o Supr).
        s.pedir(Boton::Operar(Operacion::Eliminar));
        let esperado = "No se puede eliminar el contenedor «web» en su estado actual (Up 2 hours).";
        if dialogos::anotados() != vec![("Eliminar contenedor".to_owned(), esperado.to_owned())] {
            return Err("se pudo pedir eliminar un contenedor en marcha".into());
        }
        // Al rehacer la tabla, el elegido sigue elegido.
        s.dibujar();
        if s.elegida().map(|fila| fila.id) != Some("abc".to_owned()) {
            return Err("al rehacer la tabla se perdió el contenedor elegido".into());
        }
        // Con una operación en curso no se empieza otra ni se cambia de motor.
        s.motores.borrow_mut().push(docker("podman", "Podman"));
        s.dibujar_motores();
        if !s.motor.is_shown() || s.motor_unico.is_shown() {
            return Err("con dos motores no se ofrece elegir".into());
        }
        s.ocupar(true);
        if habilitado(Boton::Entrar) || habilitado(Boton::Arrancar) || habilitado(Boton::Actualizar) {
            return Err("con una operación en curso quedaron botones habilitados".into());
        }
        s.motor.set_selection(1);
        s.al_cambiar_motor();
        s.pedir(Boton::Comprobar);
        if s.motor.get_selection() != Some(0) || s.elegido.get() != 0 || s.contexto.anunciador.ultimo() != OCUPADO {
            return Err("con una operación en curso se pudo cambiar de motor".into());
        }
        if !dialogos::anotados().is_empty() {
            return Err("con una operación en curso se abrió un diálogo".into());
        }
        s.olvidar();
        if s.tabla.get_item_count() != 0 || s.ocupado.get() || !s.motor_unico.get_label().is_empty() {
            return Err("al olvidar, la sección de contenedores no quedó vacía".into());
        }
        Ok(true)
    });
    // El asistente de Compose: retoma un borrador y muestra cómo queda.
    let s = seccion.clone();
    let asistente: Prueba = Box::new(move || {
        let texto = |valor: &str| Crudo::Texto(valor.to_owned());
        let mut construccion = Crudo::default();
        construccion.poner("context", texto("./app"));
        let mut servicio = Crudo::default();
        servicio.poner("_nombre", texto("web"));
        servicio.poner("build", construccion);
        servicio.poner("restart", texto("always"));
        let mut borrador = Crudo::default();
        borrador.poner("name", texto("tienda"));
        borrador.poner("services", Crudo::Elementos(vec![servicio.clone()]));

        let contexto = &s.contexto;
        let armado = asistente_compose::armar(&contexto.marco, &contexto.anunciador, Default::default(), Some(&borrador));
        let comprobar = || {
            let leido = armado.formulario.leer();
            if nombre_proyecto(&leido) != "tienda" || leido.obtener("services").elementos() != [servicio.clone()] {
                return Err("el asistente de Compose no retomó el borrador".to_owned());
            }
            armado.cuaderno.set_selection(armado.pagina_vista);
            let esperado = "name: \"tienda\"\nservices:\n  web:\n    build:\n      context: \"./app\"\n    restart: \"always\"\n";
            let vista = armado.vista.get_value();
            if vista != esperado {
                return Err(format!("la vista previa del asistente de Compose no es la esperada: {vista:?}"));
            }
            Ok(true)
        };
        let resultado = comprobar();
        armado.dialogo.destroy();
        resultado
    });
    vec![lista, asistente]
}

/// Para la sección de conexión: sale del contenedor si no hay nada en curso.
pub fn salir_del_contenedor(contexto: &Contexto) {
    const TITULO: &str = "Salir del contenedor";
    if contexto.sesion.resumen().contenedor.is_none() {
        return contexto.anunciador.anunciar("No estaba dentro de ningún contenedor.");
    }
    if contexto.tareas.hay_en_curso() || contexto.sesion.hay_en_vuelo() {
        return dialogos::error(&contexto.marco, TITULO, OCUPADO);
    }
    if let Some(mensaje) = contexto.sesion.salir_contenedor() {
        contexto.anunciador.anunciar(&mensaje);
    }
}
