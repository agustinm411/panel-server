//! El nivel de las bases: los motores, la lista de bases, y exportar e
//! importar, que son tareas.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use nucleo::bd::{Base, Motor, bases as textos};
use remoto::error::ErrorRemoto;
use remoto::operaciones::bd::{self as operaciones, Acceso};
use remoto::tareas::{Estado, Progreso, Tarea};
use serde_json::json;

use super::{Bd, GRUPO, NOMBRE, Pedido, SIN_BASE, Falta, agregar, detalle_exportar, detalle_importar, disponible, elegida, elegir, fundir, literal, rotulo_falta, titulo_pedido};
use crate::{dialogos, dialogos_bd, estilo};
use wxdragon::prelude::*;

/// La fecha de hoy, para el nombre del archivo exportado.
fn hoy() -> String {
    textos::fecha_iso(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()))
}

pub fn pregunta_iniciar(nombre: &str) -> String {
    format!(
        "El servicio de {nombre} está detenido. Para trabajar con sus bases de datos hay que iniciarlo.\n\n¿Desea iniciarlo \
         ahora?"
    )
}

pub fn texto_detenido(nombre: &str) -> String {
    format!("El servicio de {nombre} está detenido. Para trabajar con sus bases de datos hay que iniciarlo.")
}

pub fn texto_sin_root(nombre: &str) -> String {
    format!("Para ver las bases de datos de {nombre} hacen falta privilegios de root: se pedirá la contraseña de sudo.")
}

impl Bd {
    // --- Lo que falta para ver las bases -----------------------------------------

    /// Dice en la pantalla qué falta para ver las bases, con el botón que
    /// lo resuelve, y deja sin usar los que no servirían.
    pub(super) fn poner_falta(&self, falta: Falta, texto: &str) {
        self.falta.set(falta);
        let rotulo = rotulo_falta(falta);
        // Un botón que se oculta o se deshabilita no puede quedarse con el foco.
        let en_resolver = self.resolver.has_focus();
        let en_botones = self.botones_bases.iter().any(|(_, boton)| boton.has_focus());
        if let Some(rotulo) = rotulo {
            self.resolver.set_label(rotulo);
        }
        self.resolver.show(rotulo.is_some());
        self.aviso.set_label(&literal(texto));
        self.aviso.wrap(self.panel.get_size().width.max(200) - 2 * estilo::MARGEN);
        self.aviso.show(!texto.is_empty());
        if en_resolver && rotulo.is_none() {
            self.v_bases.lista.set_focus();
        } else if en_botones && rotulo.is_some() {
            self.resolver.set_focus();
        }
        self.habilitar_bases();
        // Sin bases a la vista no hay qué exportar ni importar: el panel de
        // la operación solo quitaría lugar al aviso.
        self.panel_tarea.panel().show(falta == Falta::Nada || self.siguiendo.borrow().is_some());
        self.v_bases.panel.layout();
    }

    pub(super) fn habilitar_bases(&self) {
        let hay_motor = !self.accesos.borrow().is_empty();
        for (pedido, boton) in &self.botones_bases {
            boton.enable(disponible(*pedido, hay_motor, self.falta.get()));
        }
    }

    /// El botón del aviso.
    pub(super) fn resolver_falta(self: &Rc<Self>) {
        if self.ocupado.get() {
            return self.anunciar(super::OCUPADO);
        }
        match self.falta.get() {
            Falta::Servicio => self.iniciar_servicio(),
            Falta::Root => self.cargar_bases("", None),
            Falta::Nada | Falta::Motor => {}
        }
    }

    /// Lee las bases del motor elegido si se puede sin pedir la contraseña
    /// de sudo; si no, lo dice y espera a que se pida.
    fn leer_sin_preguntar(self: &Rc<Self>) {
        let nombre = self.acceso().map(|acceso| acceso.motor.nombre).unwrap_or_default();
        self.ocupar(true);
        let yo = self.clone();
        self.contexto.sesion.root_sin_preguntar(move |resultado| {
            yo.ocupar(false);
            match resultado {
                Ok(true) => yo.cargar_bases("", None),
                Ok(false) => {
                    let texto = texto_sin_root(&nombre);
                    yo.poner_falta(Falta::Root, &texto);
                    yo.anunciar(&texto);
                }
                Err(error) => yo.contexto.sesion.mostrar_error(NOMBRE, &error),
            }
        });
    }

    /// Al volver a la sección: se retoma la tarea que siga corriendo y, la
    /// primera vez, se buscan los motores.
    pub(super) fn al_mostrar(self: &Rc<Self>) {
        if self.contexto.sesion.conexion().is_none() {
            return;
        }
        if self.siguiendo.borrow().is_none()
            && let Some(tarea) = self.contexto.tareas.del_grupo(GRUPO)
            && tarea.estado() == Estado::Corriendo
        {
            self.seguir(tarea);
        }
        if !self.detectado.get() && !self.ocupado.get() {
            self.detectar();
        } else if self.falta.get() == Falta::Root && !self.ocupado.get() {
            // Entre tanto se pudo elevar la sesión.
            self.leer_sin_preguntar();
        }
    }

    fn detectar(self: &Rc<Self>) {
        self.detectado.set(true);
        self.ocupar(true);
        self.anunciar("Buscando los motores de base de datos del servidor…");
        let yo = self.clone();
        self.contexto.sesion.operar(
            |conexion| operaciones::detectar(conexion),
            move |resultado| {
                yo.ocupar(false);
                match resultado {
                    Ok(motores) => {
                        let ninguno = motores.is_empty();
                        yo.poner_motores(motores);
                        if ninguno {
                            yo.poner_falta(Falta::Motor, textos::SIN_MOTORES);
                            yo.anunciar(textos::SIN_MOTORES);
                        } else {
                            yo.elegir_motor();
                        }
                    }
                    Err(error) => {
                        yo.detectado.set(false);
                        yo.contexto.sesion.mostrar_fallo(NOMBRE, &error);
                    }
                }
            },
        );
    }

    /// Vuelve a buscar los motores sin olvidar lo que se sabía de los que
    /// siguen: la contraseña dada y cuál estaba elegido. Después lee las
    /// bases.
    pub(super) fn volver_a_detectar(self: &Rc<Self>) {
        if self.accesos.borrow().is_empty() {
            return self.detectar();
        }
        self.ocupar(true);
        let yo = self.clone();
        self.contexto.sesion.operar(
            |conexion| operaciones::detectar(conexion),
            move |resultado| {
                yo.ocupar(false);
                let motores = match resultado {
                    Ok(motores) => motores,
                    Err(error) => return yo.contexto.sesion.mostrar_fallo(NOMBRE, &error),
                };
                let elegido = yo.motor.get_selection().map(|indice| indice as usize);
                let (accesos, elegido) = fundir(&yo.accesos.borrow(), motores, elegido);
                if elegido.is_none() {
                    yo.poner_motores(Vec::new());
                    yo.poner_bases(Vec::new(), None, false);
                    yo.poner_falta(Falta::Motor, textos::SIN_MOTORES);
                    return dialogos::mensaje(&yo.contexto.marco, NOMBRE, textos::SIN_MOTORES);
                }
                yo.accesos.replace(accesos);
                yo.rehacer_motores(elegido);
                // Esto lo pidió la persona: aquí sí se puede preguntar.
                if yo.acceso().is_some_and(|acceso| acceso.motor.activo) {
                    yo.cargar_bases("", None);
                } else {
                    yo.elegir_motor();
                }
            },
        );
    }

    /// Pone los motores en su lista y deja elegido el primero.
    pub(super) fn poner_motores(&self, motores: Vec<Motor>) {
        self.motor.clear();
        for motor in &motores {
            self.motor.append(&motor.etiqueta());
        }
        if !motores.is_empty() {
            self.motor.set_selection(0);
        }
        self.motor_actual.set((!motores.is_empty()).then_some(0));
        self.v_bases.leyenda.set_label(if motores.is_empty() { "No hay ningún motor de base de datos." } else { "" });
        self.accesos.replace(motores.into_iter().map(|motor| Acceso { motor, clave: None }).collect());
        self.habilitar_bases();
    }

    /// Se eligió un motor: se leen sus bases o, si está detenido, se
    /// ofrece iniciarlo en la misma pantalla.
    pub(super) fn elegir_motor(self: &Rc<Self>) {
        self.poner_bases(Vec::new(), None, false);
        self.motor_actual.set(self.motor.get_selection());
        let Some(acceso) = self.acceso() else {
            return;
        };
        if acceso.motor.activo {
            self.poner_falta(Falta::Nada, "");
            return self.leer_sin_preguntar();
        }
        let texto = texto_detenido(&acceso.motor.nombre);
        self.poner_falta(Falta::Servicio, &texto);
        self.anunciar(&texto);
    }

    /// Inicia el servicio del motor elegido y lee sus bases.
    pub(super) fn iniciar_servicio(self: &Rc<Self>) {
        let Some(acceso) = self.acceso() else {
            return;
        };
        let nombre = acceso.motor.nombre;
        self.anunciar(&format!("Iniciando el servicio de {nombre}…"));
        let indice = self.motor.get_selection().unwrap_or_default();
        self.con_motor(
            Pedido::IniciarServicio,
            |conexion, acceso| operaciones::iniciar(conexion, &acceso.motor),
            move |yo, ()| {
                let esta = yo.accesos.borrow_mut().get_mut(indice as usize).map(|acceso| acceso.motor.activo = true).is_some();
                // La lista dice si el motor está en ejecución: se la rehace.
                if esta {
                    yo.rehacer_motores(Some(indice as usize));
                }
                // Si después no se pueden leer, queda cómo reintentarlo.
                yo.poner_falta(Falta::Root, &format!("El servicio de {nombre} está en marcha."));
                yo.cargar_bases("Servicio iniciado.", None);
            },
        );
    }

    /// El motor elegido, si está en marcha; si no, vuelve a ofrecer
    /// iniciarlo.
    fn motor_en_marcha(self: &Rc<Self>, pedido: Pedido) -> Option<Acceso> {
        let Some(acceso) = self.acceso() else {
            self.mensaje(pedido, textos::SIN_MOTORES);
            return None;
        };
        if !acceso.motor.activo {
            // Se pidió algo que necesita el servicio: aquí sí se pregunta.
            let nombre = &acceso.motor.nombre;
            if dialogos::confirmar(&self.contexto.marco, "Servicio detenido", &pregunta_iniciar(nombre), "Iniciar") {
                self.iniciar_servicio();
            } else {
                self.anunciar(&format!("El servicio de {nombre} está detenido."));
            }
            return None;
        }
        Some(acceso)
    }

    pub(super) fn cargar_bases(self: &Rc<Self>, aviso: &str, elegir: Option<String>) {
        if self.motor_en_marcha(Pedido::Actualizar).is_none() {
            return;
        }
        let aviso = aviso.to_owned();
        let elegir = elegir.or_else(|| self.base_elegida());
        self.con_motor(Pedido::Actualizar, |conexion, acceso| operaciones::bases(conexion, acceso), move |yo, bases| {
            yo.poner_falta(Falta::Nada, "");
            yo.poner_bases(bases, elegir.as_deref(), true);
            yo.anunciar(&textos::resumen_bases(&yo.bases.borrow(), &aviso));
        });
    }

    /// Pone las bases en la lista. `leido` dice si son lo que contestó el
    /// motor: si no, la leyenda no afirma nada.
    pub(super) fn poner_bases(&self, bases: Vec<Base>, elegir_nombre: Option<&str>, leido: bool) {
        let lista = &self.v_bases.lista;
        lista.delete_all_items();
        agregar(lista, bases.iter().map(|b| vec![b.nombre.clone(), b.codificacion.clone(), b.intercalacion.clone()]));
        if let Some(indice) = elegir_nombre.and_then(|nombre| bases.iter().position(|b| b.nombre == nombre)) {
            elegir(lista, indice);
        }
        self.v_bases.leyenda.set_label(&if leido { textos::resumen_bases(&bases, "") } else { String::new() });
        self.bases.replace(bases);
    }

    fn base_elegida(&self) -> Option<String> {
        self.bases.borrow().get(elegida(&self.v_bases.lista)?).map(|b| b.nombre.clone())
    }

    /// La base elegida; si no hay, pide elegir una.
    fn exigir_base(&self, pedido: Pedido) -> Option<String> {
        let base = self.base_elegida();
        if base.is_none() {
            self.mensaje(pedido, SIN_BASE);
        }
        base
    }

    pub(super) fn crear_base(self: &Rc<Self>) {
        let pedido = Pedido::CrearBase;
        let Some(acceso) = self.motor_en_marcha(pedido) else {
            return;
        };
        self.anunciar("Consultando las codificaciones disponibles…");
        self.con_motor(
            pedido,
            |conexion, acceso| Ok((operaciones::codificaciones(conexion, acceso)?, operaciones::bases(conexion, acceso)?)),
            move |yo, ((codificaciones, predeterminada), bases)| {
                let existentes = textos::nombres_bases(&bases);
                let Some((nombre, codificacion)) =
                    dialogos_bd::crear_base(&yo.contexto.marco, &acceso.motor, &codificaciones, predeterminada, &existentes)
                else {
                    return;
                };
                let creada = nombre.clone();
                yo.con_motor(
                    pedido,
                    move |conexion, acceso| operaciones::crear_base(conexion, acceso, &nombre, &codificacion),
                    move |yo, ()| {
                        let aviso = format!("La base de datos «{creada}» se creó correctamente.");
                        yo.cargar_bases(&aviso, Some(creada));
                    },
                );
            },
        );
    }

    pub(super) fn abrir_base(self: &Rc<Self>) {
        if self.motor_en_marcha(Pedido::AbrirBase).is_none() {
            return;
        }
        let Some(bd) = self.exigir_base(Pedido::AbrirBase) else {
            return;
        };
        self.bd.replace(Some(bd));
        self.tabla.replace(None);
        self.ir(super::Nivel::Tablas);
    }

    pub(super) fn eliminar_base(self: &Rc<Self>) {
        let pedido = Pedido::EliminarBase;
        if self.motor_en_marcha(pedido).is_none() {
            return;
        }
        let Some(bd) = self.exigir_base(pedido) else {
            return;
        };
        if !dialogos::confirmar(&self.contexto.marco, titulo_pedido(pedido), &textos::pregunta_eliminar(&bd), "Eliminar") {
            return;
        }
        let nombre = bd.clone();
        self.con_motor(
            pedido,
            move |conexion, acceso| operaciones::eliminar_base(conexion, acceso, &bd),
            move |yo, ()| yo.cargar_bases(&format!("La base de datos «{nombre}» se eliminó."), None),
        );
    }

    // --- Exportar e importar -----------------------------------------------------

    /// Si se puede empezar una tarea de la sección. Si no, lo dice.
    fn libre(&self, pedido: Pedido) -> bool {
        match self.contexto.tareas.exigir_libre(GRUPO) {
            Ok(()) => true,
            Err(ocupada) => {
                dialogos::error(&self.contexto.marco, titulo_pedido(pedido), &ocupada.to_string());
                false
            }
        }
    }

    fn seguir(&self, tarea: Arc<Tarea>) {
        self.panel_tarea.seguir(tarea.clone(), false);
        self.anunciar(&format!("{}: en curso. El avance se ve en el panel de la operación.", tarea.titulo()));
        self.siguiendo.replace(Some(tarea));
        self.panel_tarea.panel().show(true);
        self.v_bases.panel.layout();
    }

    pub(super) fn exportar(self: &Rc<Self>) {
        let pedido = Pedido::Exportar;
        let titulo = titulo_pedido(pedido);
        if self.motor_en_marcha(pedido).is_none() || !self.libre(pedido) {
            return;
        }
        let Some(bd) = self.exigir_base(pedido) else {
            return;
        };
        let Some((comprimir, solo_estructura)) = dialogos_bd::exportar(&self.contexto.marco, &bd) else {
            return;
        };
        let propuesto = textos::nombre_exportacion(&bd, comprimir, &hoy());
        let Some(destino) = dialogos_bd::guardar_como(&self.contexto.marco, titulo, &propuesto) else {
            return;
        };
        // Leer las bases deja resuelto, antes de lanzar la tarea, si hay
        // que elevar o pedir la contraseña del motor.
        self.con_motor(pedido, |conexion, acceso| operaciones::bases(conexion, acceso), move |yo, _| {
            let (Some(conexion), Some(acceso)) = (yo.contexto.sesion.conexion(), yo.acceso()) else {
                return;
            };
            let titulo_tarea = format!("Exportar «{bd}»");
            let lanzada = yo.contexto.tareas.lanzar(GRUPO, &titulo_tarea, true, move |tarea| {
                let mut ultimo = String::new();
                let mut avisar = |bytes: u64| {
                    let detalle = detalle_exportar(bytes);
                    if detalle != ultimo {
                        tarea.fijar_progreso(Progreso { porcentaje: None, detalle: detalle.clone() });
                        ultimo = detalle;
                    }
                };
                let cancelacion = tarea.cancelacion();
                let tamano = operaciones::exportar(
                    &*conexion,
                    &acceso,
                    &bd,
                    solo_estructura,
                    comprimir,
                    &destino,
                    cancelacion.as_ref(),
                    &mut avisar,
                )?;
                tarea.fijar_progreso(Progreso { porcentaje: Some(100.0), detalle: textos::texto_tamano(tamano) });
                Ok(json!({ "mensaje": textos::mensaje_exportada(&bd, &destino.to_string_lossy(), tamano) }))
            });
            match lanzada {
                Ok(tarea) => yo.seguir(tarea),
                Err(ocupada) => dialogos::error(&yo.contexto.marco, titulo, &ocupada.to_string()),
            }
        });
    }

    pub(super) fn importar(self: &Rc<Self>) {
        let pedido = Pedido::Importar;
        let Some(acceso) = self.motor_en_marcha(pedido) else {
            return;
        };
        if !self.libre(pedido) {
            return;
        }
        // Con las bases a la vista se valida el nombre en el diálogo; el
        // servidor lo vuelve a comprobar antes de crear nada.
        self.con_motor(pedido, |conexion, acceso| operaciones::bases(conexion, acceso), move |yo, bases| {
            let existentes = textos::nombres_bases(&bases);
            let Some((origen, nombre)) = dialogos_bd::importar(&yo.contexto.marco, &acceso.motor, &existentes) else {
                return;
            };
            yo.lanzar_importar(origen, nombre);
        });
    }

    fn lanzar_importar(self: &Rc<Self>, origen: PathBuf, nombre: String) {
        let (Some(conexion), Some(acceso)) = (self.contexto.sesion.conexion(), self.acceso()) else {
            return;
        };
        let titulo_tarea = format!("Importar en «{nombre}»");
        let lanzada = self.contexto.tareas.lanzar(GRUPO, &titulo_tarea, true, move |tarea| {
            let mut ultimo = String::new();
            let mut avisar = |etapa, porcentaje: u8| {
                let detalle = detalle_importar(etapa, porcentaje);
                if detalle != ultimo {
                    tarea.fijar_progreso(Progreso { porcentaje: Some(f64::from(porcentaje)), detalle: detalle.clone() });
                    ultimo = detalle;
                }
            };
            let cancelacion = tarea.cancelacion();
            operaciones::importar(&*conexion, &acceso, &origen, &nombre, cancelacion.as_ref(), &mut avisar)?;
            tarea.fijar_progreso(Progreso { porcentaje: Some(100.0), detalle: "100 %".to_owned() });
            Ok(json!({ "mensaje": textos::mensaje_importada(&nombre), "importada": nombre }))
        });
        match lanzada {
            Ok(tarea) => self.seguir(tarea),
            Err(ocupada) => dialogos::error(&self.contexto.marco, titulo_pedido(Pedido::Importar), &ocupada.to_string()),
        }
    }

    /// Se llama con cada novedad de las tareas: nota el final de la que se
    /// sigue.
    pub(super) fn revisar_tarea(self: &Rc<Self>) {
        let termino = self.siguiendo.borrow().as_ref().is_some_and(|tarea| tarea.estado() != Estado::Corriendo);
        if !termino {
            return;
        }
        let Some(tarea) = self.siguiendo.take() else {
            return;
        };
        // El final abre un diálogo: va fuera del reloj de las tareas, y
        // solo si para entonces no se desconectó.
        let yo = self.clone();
        self.contexto.sesion.en_fondo(|_| Ok(()), move |_| yo.al_terminar(&tarea));
    }

    fn al_terminar(self: &Rc<Self>, tarea: &Tarea) {
        self.panel_tarea.refrescar();
        let marco = &self.contexto.marco;
        let titulo = tarea.titulo();
        // Con otro pedido en curso no se lanza una lectura encima.
        let en_bases = self.nivel.get() == super::Nivel::Bases && !self.ocupado.get();
        match tarea.estado() {
            Estado::Terminada => {
                let resultado = tarea.resultado().unwrap_or_default();
                let mensaje = resultado["mensaje"].as_str().unwrap_or_default().to_owned();
                self.anunciar(&mensaje);
                dialogos::mensaje(marco, titulo, &mensaje);
                // Una importación creó una base: se la muestra elegida.
                if let Some(importada) = resultado["importada"].as_str()
                    && en_bases
                {
                    self.cargar_bases("", Some(importada.to_owned()));
                }
            }
            Estado::Cancelada => {
                // Quien canceló ya sabe que canceló; falta decirle cómo
                // quedó todo.
                self.anunciar(&tarea.error().unwrap_or_default());
                if en_bases {
                    self.cargar_bases("", None);
                }
            }
            _ => {
                if tarea.conexion_perdida() {
                    return self.contexto.sesion.mostrar_error(titulo, &ErrorRemoto::ConexionPerdida);
                }
                dialogos::error(marco, titulo, &tarea.error().unwrap_or_default());
                if en_bases {
                    self.cargar_bases("", None);
                }
            }
        }
    }
}
