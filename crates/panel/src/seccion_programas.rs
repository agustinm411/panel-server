//! Sección «Paquetes»: la lista de paquetes con búsqueda y
//! filtro, los detalles, instalar, desinstalar y purgar, y buscar e
//! instalar actualizaciones.
//!
//! La lista completa (decenas de miles de paquetes) queda en memoria; se
//! muestran las coincidencias de a tramos. Cargar la lista y operar son
//! tareas: corren aunque se cambie de sección y su salida se ve en vivo.
//! Lo que se ejecuta lo decide `remoto::operaciones::programas`.

use crate::reloj::Reloj;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nucleo::actualizaciones::{self, Actualizaciones};
use nucleo::paquetes::Estado as EstadoPaquete;
use nucleo::programas::{self as logica, Accion as Operacion, Modo};
use remoto::conexion::Conexion;
use remoto::error::ErrorRemoto;
use remoto::operaciones::programas::{self as operaciones, Lista, Previa};
use remoto::operaciones::Remoto;
use remoto::tareas::{ErrorTarea, Estado, Tarea};
use serde_json::{Value, json};
use wxdragon::keycode::{WXK_DELETE, WXK_NUMPAD_ENTER, WXK_RETURN};
use wxdragon::prelude::*;

use crate::hilo::Vigencia;
use crate::panel_tarea::{self, PanelTarea};
use crate::sesion::Resumen;
use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};
use crate::{dialogos, estilo, teclas};

#[cfg(test)]
mod tests;

pub const NOMBRE: &str = "Paquetes";

const GRUPO: &str = "paquetes";
/// Cuántas filas se agregan a la tabla por vez.
const TRAMO: usize = 200;
/// Milisegundos entre el último cambio y el anuncio o la consulta de
/// detalles: recorrer la tabla con las flechas no lanza una consulta por
/// fila, ni escribir en la búsqueda un anuncio por letra.
const RETARDO: i32 = 400;

const R_BUSCAR: &str = "&Buscar:";
const R_MOSTRAR: &str = "&Mostrar:";
const R_INSTALAR: &str = "&Instalar";
const R_DESINSTALAR: &str = "&Desinstalar";
const R_PURGAR: &str = "&Purgar configuración";
const R_ACTUALIZAR: &str = "Act&ualizar lista";
const R_NOVEDADES: &str = "Buscar actuali&zaciones";
const R_TABLA: &str = "Paque&tes:";
const R_MAS: &str = "Mostrar más paqu&etes";
const R_DETALLE: &str = "Info&rmación del paquete:";

/// Los rótulos con tecla de acceso de la sección.
pub const ROTULOS: &[&str] = &[
    R_BUSCAR,
    R_MOSTRAR,
    R_INSTALAR,
    R_DESINSTALAR,
    R_PURGAR,
    R_ACTUALIZAR,
    R_NOVEDADES,
    R_TABLA,
    R_MAS,
    R_DETALLE,
    panel_tarea::R_SALIDA,
    panel_tarea::R_CANCELAR,
];

const COLUMNAS: [&str; 4] = ["Nombre", "Versión", "Estado", "Origen"];
const ANCHOS: [i32; 4] = [260, 170, 140, 110];

const TITULO_CARGA: &str = "Cargando la lista de paquetes";
pub const SIN_ELECCION: &str = "Seleccione un paquete de la lista";
pub const OCUPADO: &str = "Hay una operación de paquetes en curso.";
const SIN_LISTA: &str = "La lista de paquetes todavía no está cargada.";

/// Lo que se puede pedir en la sección.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boton {
    Operar(Operacion),
    Actualizar,
    BuscarActualizaciones,
}

pub fn titulo(boton: Boton) -> &'static str {
    match boton {
        Boton::Operar(operacion) => operacion.titulo(),
        Boton::Actualizar => "Actualizar lista",
        Boton::BuscarActualizaciones => actualizaciones::TITULO_BUSQUEDA,
    }
}

/// Cuántas filas más entran en la tabla.
pub fn tramo(total: usize, mostrados: usize) -> usize {
    total.saturating_sub(mostrados).min(TRAMO)
}

/// Si la operación tiene sentido con el paquete elegido; si no, por qué.
pub fn revisar(elegido: Option<(&str, EstadoPaquete)>, operacion: Operacion) -> Result<(), String> {
    let Some((nombre, estado)) = elegido else {
        return Err(SIN_ELECCION.to_owned());
    };
    if logica::posible(operacion, estado) { Ok(()) } else { Err(logica::no_aplica(operacion, nombre)) }
}

/// El renglón de arriba: el gestor y cuántos paquetes hay.
pub fn rotulo_gestor(lista: Option<&Lista>) -> String {
    lista.map_or_else(String::new, |lista| format!("Gestor: {}. {}", lista.gestor.etiqueta(), lista.resumen()))
}

/// Lo que se anuncia al cargar la lista: el renglón de arriba y qué dice
/// la columna de origen, que cambia con el gestor.
pub fn texto_gestor(lista: Option<&Lista>) -> String {
    let Some(lista) = lista else {
        return String::new();
    };
    let origen = if lista.gestor.etiqueta_origen() == "Arquitectura" { "la arquitectura" } else { "el repositorio" };
    format!("{} La columna «Origen» es {origen}.", rotulo_gestor(Some(lista)))
}

/// En qué máquina se está trabajando, a los efectos de la lista: si hay
/// conexión y dentro de qué contenedor. Elevar la sesión no la cambia.
pub fn maquina(resumen: &Resumen) -> (bool, Option<String>) {
    (resumen.activa, resumen.contenedor.clone())
}

pub fn texto_agregados(nuevas: usize, leyenda: &str) -> String {
    if nuevas == 1 { format!("Se agregó 1 paquete. {leyenda}") } else { format!("Se agregaron {nuevas} paquetes. {leyenda}") }
}

struct Programas {
    contexto: Contexto,
    panel: Panel,
    gestor: StaticText,
    busqueda: TextCtrl,
    modo: Choice,
    leyenda: StaticText,
    tabla: ListCtrl,
    mas: Button,
    detalle: TextCtrl,
    rotulo_detalle: StaticText,
    panel_tarea: PanelTarea,
    /// La lista completa, tal como se leyó.
    lista: RefCell<Option<Arc<Lista>>>,
    /// Por dónde entrega la lista la tarea que la carga.
    recibida: Arc<Mutex<Option<Lista>>>,
    /// Por dónde entrega lo suyo la tarea que busca actualizaciones.
    encontradas: Arc<Mutex<Option<Actualizaciones>>>,
    /// Posiciones en la lista de lo que pasa el filtro.
    visibles: RefCell<Vec<usize>>,
    /// Cuántas de las visibles están en la tabla.
    mostrados: Cell<usize>,
    /// El paquete que estaba elegido cuando se olvidó la lista, para
    /// volver a elegirlo cuando se la lea de nuevo.
    recordado: RefCell<Option<String>>,
    /// Hay una comprobación previa en curso: no se empieza otra operación.
    ocupado: Cell<bool>,
    /// Se está rehaciendo la tabla: los cambios de selección no cuentan.
    armando: Cell<bool>,
    /// La tarea de este grupo que se está siguiendo.
    siguiendo: RefCell<Option<Arc<Tarea>>>,
    /// Cambia con la sesión: una lista pedida a otro servidor (o a otro
    /// contenedor) no sirve.
    epoca: Cell<u64>,
    /// La época en que se pidió la lista que se está cargando.
    epoca_carga: Cell<u64>,
    /// La época en que se pidió buscar actualizaciones.
    epoca_busqueda: Cell<u64>,
    /// Solo vale la respuesta del último detalle pedido.
    vigencia: Vigencia,
    espera_detalle: Reloj<Panel>,
    espera_anuncio: Reloj<Panel>,
}

impl Programas {
    fn anunciar(&self, texto: &str) {
        self.contexto.anunciador.anunciar(texto);
    }

    fn modo(&self) -> Modo {
        self.modo.get_selection().and_then(|i| Modo::TODOS.get(i as usize).copied()).unwrap_or(Modo::Todos)
    }

    /// El nombre y el estado del paquete elegido en la tabla.
    fn elegido(&self) -> Option<(String, EstadoPaquete)> {
        let fila = usize::try_from(self.tabla.get_first_selected_item()).ok()?;
        let lista = self.lista.borrow().clone()?;
        let paquete = lista.paquetes.get(*self.visibles.borrow().get(fila)?)?;
        Some((paquete.nombre.clone(), paquete.estado))
    }

    fn texto_leyenda(&self) -> String {
        if self.lista.borrow().is_none() {
            return String::new();
        }
        logica::leyenda(self.visibles.borrow().len(), self.mostrados.get())
    }

    /// Agrega a la tabla el tramo que sigue. Devuelve cuántas filas puso.
    fn agregar_tramo(&self) -> usize {
        let Some(lista) = self.lista.borrow().clone() else {
            self.ajustar_mas(false);
            return 0;
        };
        let visibles = self.visibles.borrow();
        let desde = self.mostrados.get();
        let cantidad = tramo(visibles.len(), desde);
        for (fila, posicion) in visibles.iter().enumerate().skip(desde).take(cantidad) {
            let celdas = lista.paquetes[*posicion].celdas();
            self.tabla.insert_item(fila as i64, &celdas[0], None);
            for (columna, celda) in celdas.iter().enumerate().skip(1) {
                self.tabla.set_item_text_by_column(fila as i64, columna as i32, celda);
            }
        }
        self.mostrados.set(desde + cantidad);
        let quedan = self.mostrados.get() < visibles.len();
        drop(visibles);
        self.ajustar_mas(quedan);
        cantidad
    }

    /// Muestra u oculta «Mostrar más» según queden filas, y pone la leyenda.
    fn ajustar_mas(&self, quedan: bool) {
        if !quedan && self.mas.has_focus() {
            self.tabla.set_focus();
        }
        if self.mas.is_shown() != quedan {
            self.mas.show(quedan);
            self.panel.layout();
        }
        self.leyenda.set_label(&self.texto_leyenda());
    }

    /// Dice cuántos paquetes se encontraron, si hay lista.
    fn anunciar_leyenda(&self) {
        let leyenda = self.texto_leyenda();
        if !leyenda.is_empty() {
            self.anunciar(&leyenda);
        }
    }

    /// Rehace la tabla con lo que pasa el filtro. El paquete elegido sigue
    /// elegido si quedó entre lo que se muestra.
    fn filtrar(self: &Rc<Self>) {
        let elegido = self.elegido().map(|(nombre, _)| nombre).or_else(|| self.recordado.borrow().clone());
        self.armando.set(true);
        self.tabla.delete_all_items();
        self.mostrados.set(0);
        let lista = self.lista.borrow().clone();
        let visibles: Vec<usize> = match &lista {
            Some(lista) => logica::posiciones(&lista.paquetes, &self.busqueda.get_value(), self.modo()),
            None => Vec::new(),
        };
        if lista.is_some() {
            self.recordado.replace(None);
        }
        self.visibles.replace(visibles);
        self.agregar_tramo();
        self.gestor.set_label(&rotulo_gestor(lista.as_deref()));

        let fila = elegido.and_then(|nombre| {
            let lista = lista.as_ref()?;
            let visibles = self.visibles.borrow();
            visibles.iter().take(self.mostrados.get()).position(|i| lista.paquetes[*i].nombre == nombre)
        });
        if let Some(fila) = fila {
            let estado = ListItemState::Selected | ListItemState::Focused;
            self.tabla.set_item_state(fila as i64, estado, estado);
            self.tabla.ensure_visible(fila as i64);
        }
        self.armando.set(false);
        // El paquete sigue elegido, pero su estado pudo cambiar (se acaba
        // de instalar, por ejemplo): los detalles se vuelven a pedir.
        self.al_elegir();
    }

    /// Cambió la búsqueda o el modo.
    fn al_buscar(self: &Rc<Self>) {
        self.filtrar();
        self.espera_anuncio.start(RETARDO, true);
    }

    fn mostrar_mas(&self) {
        let desde = self.mostrados.get();
        let nuevas = self.agregar_tramo();
        if nuevas > 0 {
            let estado = ListItemState::Selected | ListItemState::Focused;
            self.tabla.set_focus();
            self.tabla.set_item_state(desde as i64, estado, estado);
            self.tabla.ensure_visible(desde as i64);
        }
        if self.lista.borrow().is_some() {
            self.anunciar(&texto_agregados(nuevas, &self.texto_leyenda()));
        }
    }

    /// Cambió la fila elegida: los detalles se piden cuando la selección
    /// se queda quieta.
    fn al_elegir(&self) {
        self.vigencia.renovar();
        self.espera_detalle.stop();
        if self.elegido().is_some() {
            self.detalle.set_value("Cargando…");
            self.espera_detalle.start(RETARDO, true);
        } else {
            self.detalle.set_value("");
        }
    }

    /// Mientras corre una operación los detalles le dejan el lugar a su
    /// salida.
    fn mostrar_detalle(&self, si: bool) {
        // Un control oculto no puede quedarse con el foco.
        if !si && self.detalle.has_focus() {
            self.tabla.set_focus();
        }
        self.rotulo_detalle.show(si);
        self.detalle.show(si);
        self.panel.layout();
    }

    fn pedir_detalle(self: &Rc<Self>) {
        let (Some((nombre, _)), Some(lista)) = (self.elegido(), self.lista.borrow().clone()) else {
            return;
        };
        let ficha = self.vigencia.renovar();
        let gestor = lista.gestor;
        let yo = self.clone();
        self.contexto.sesion.operar(
            move |conexion| operaciones::detalle(conexion, gestor, &nombre),
            move |resultado| {
                if ficha.vigente() {
                    // El error va al mismo cuadro: no interrumpe el recorrido.
                    yo.detalle.set_value(&resultado.unwrap_or_else(|error| error.to_string()));
                    yo.detalle.set_insertion_point(0);
                }
            },
        );
    }

    /// Olvida la lista: es de otro servidor, o ya no dice la verdad.
    fn olvidar(self: &Rc<Self>) {
        let elegido = self.elegido().map(|(nombre, _)| nombre);
        self.lista.replace(None);
        self.filtrar();
        self.recordado.replace(elegido);
    }

    /// Como `olvidar`, cuando la lista era de otra máquina: tampoco vale
    /// lo que estaba elegido.
    fn descartar(self: &Rc<Self>) {
        self.lista.replace(None);
        self.recordado.replace(None);
        self.filtrar();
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

    /// Pasa a seguir una tarea del grupo en el panel.
    fn seguir(&self, tarea: Arc<Tarea>) {
        self.mostrar_detalle(false);
        self.panel_tarea.seguir(tarea.clone(), false);
        self.anunciar(&format!(
            "{}: en curso. La salida del servidor se ve en el panel de la operación.",
            tarea.titulo()
        ));
        self.siguiendo.replace(Some(tarea));
    }

    /// Lee la lista entera del servidor, como tarea.
    fn cargar(self: &Rc<Self>) {
        if !self.libre(titulo(Boton::Actualizar)) {
            return;
        }
        let Some(conexion) = self.contexto.sesion.conexion() else {
            return;
        };
        let recibida = self.recibida.clone();
        self.epoca_carga.set(self.epoca.get());
        let lanzada = self.contexto.tareas.lanzar(GRUPO, TITULO_CARGA, false, move |tarea| {
            let lista = operaciones::cargar(&*conexion, &mut |linea| tarea.agregar(linea))?;
            let resumen = lista.resumen();
            *recibida.lock().unwrap_or_else(|e| e.into_inner()) = Some(lista);
            Ok(json!({ "resumen": resumen }))
        });
        match lanzada {
            Ok(tarea) => self.seguir(tarea),
            Err(ocupada) => dialogos::error(&self.contexto.marco, titulo(Boton::Actualizar), &ocupada.to_string()),
        }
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
        // El final puede abrir un diálogo: va fuera del reloj de las
        // tareas, y solo si para entonces no se desconectó.
        let yo = self.clone();
        self.contexto.sesion.en_fondo(|_| Ok(()), move |_| yo.al_terminar(&tarea));
    }

    fn al_terminar(self: &Rc<Self>, tarea: &Tarea) {
        self.mostrar_detalle(true);
        self.panel_tarea.refrescar();
        // El resultado se cuenta enseguida: el panel ya no hace falta.
        if tarea.estado() == Estado::Terminada {
            self.panel_tarea.ocultar();
        }
        let titulo = tarea.titulo();
        let es_carga = titulo == TITULO_CARGA;
        // Cargar y buscar actualizaciones solo leen.
        let solo_lee = es_carga || titulo == actualizaciones::TITULO_BUSQUEDA;
        if tarea.estado() != Estado::Terminada {
            self.anunciar(&format!("{titulo}: falló."));
            if !solo_lee {
                // Pudo quedar a medias: lo que se mostraba ya no vale.
                self.olvidar();
            }
            if tarea.conexion_perdida() {
                self.contexto.sesion.mostrar_error(titulo, &ErrorRemoto::ConexionPerdida);
            } else {
                dialogos::error(&self.contexto.marco, titulo, &tarea.error().unwrap_or_default());
                if !solo_lee {
                    self.cargar();
                }
            }
            return;
        }
        if es_carga {
            let lista = self.recibida.lock().unwrap_or_else(|e| e.into_inner()).take();
            if self.epoca_carga.get() != self.epoca.get() {
                // Se pidió a otro servidor o a otro contenedor.
                return self.cargar();
            }
            self.lista.replace(lista.map(Arc::new));
            self.filtrar();
            self.anunciar(&format!("{} {}", texto_gestor(self.lista.borrow().as_deref()), self.texto_leyenda()));
            return;
        }
        if titulo == actualizaciones::TITULO_BUSQUEDA {
            return self.mostrar_actualizaciones();
        }
        // Una instalación, desinstalación o actualización: se cuenta cómo fue, con la
        // salida completa, y la lista se vuelve a leer porque cambió
        // (aunque haya fallado: puede haber quedado a medias).
        let resultado = tarea.resultado().unwrap_or_default();
        let texto = |clave: &str| resultado[clave].as_str().unwrap_or_default().to_owned();
        self.anunciar(&texto("estado"));
        dialogos::texto_largo(&self.contexto.marco, titulo, &texto("encabezado"), self.panel_tarea.salida().trim());
        self.olvidar();
        self.cargar();
    }

    /// Lanza una tarea del grupo como root. Antes eleva la sesión si hace
    /// falta.
    fn lanzar_como_root(
        self: &Rc<Self>,
        titulo: &'static str,
        titulo_tarea: String,
        trabajo: impl FnOnce(&Conexion, &Tarea) -> Result<Value, ErrorTarea> + Send + 'static,
    ) {
        self.ocupado.set(true);
        let yo = self.clone();
        self.contexto.sesion.operar_como_root(
            |conexion| Ok(Remoto::exigir_root(conexion)?),
            move |resultado| {
                yo.ocupado.set(false);
                match resultado {
                    None => return yo.anunciar("Operación cancelada"),
                    Some(Err(error)) => return yo.contexto.sesion.mostrar_fallo(titulo, &error),
                    Some(Ok(())) => {}
                }
                let Some(conexion) = yo.contexto.sesion.conexion() else {
                    return;
                };
                let lanzada =
                    yo.contexto.tareas.lanzar(GRUPO, &titulo_tarea, false, move |tarea| trabajo(&conexion, tarea));
                match lanzada {
                    Ok(tarea) => yo.seguir(tarea),
                    Err(ocupada) => dialogos::error(&yo.contexto.marco, titulo, &ocupada.to_string()),
                }
            },
        );
    }

    /// Lanza la instalación, desinstalación o purga ya confirmada.
    fn lanzar(self: &Rc<Self>, operacion: Operacion, nombre: String) {
        let Some(lista) = self.lista.borrow().clone() else {
            return dialogos::mensaje(&self.contexto.marco, operacion.titulo(), SIN_LISTA);
        };
        let titulo_tarea = logica::titulo_operacion(operacion, &nombre);
        self.lanzar_como_root(operacion.titulo(), titulo_tarea, move |conexion, tarea| {
            let fin = operaciones::operar(conexion, &lista, operacion, &nombre, &mut |linea| tarea.agregar(linea))?;
            Ok(json!({ "ok": fin.ok, "estado": fin.estado, "encabezado": fin.encabezado }))
        });
    }

    /// Busca actualizaciones de los paquetes y del kernel, sin instalarlas.
    fn buscar_actualizaciones(self: &Rc<Self>) {
        let titulo = actualizaciones::TITULO_BUSQUEDA;
        if !self.libre(titulo) {
            return;
        }
        let Some(gestor) = self.lista.borrow().as_ref().map(|lista| lista.gestor) else {
            return dialogos::mensaje(&self.contexto.marco, titulo, SIN_LISTA);
        };
        self.epoca_busqueda.set(self.epoca.get());
        let encontradas = self.encontradas.clone();
        self.lanzar_como_root(titulo, titulo.to_owned(), move |conexion, tarea| {
            let halladas = operaciones::buscar_actualizaciones(conexion, gestor, &mut |linea| tarea.agregar(linea))?;
            let resumen = halladas.resumen();
            *encontradas.lock().unwrap_or_else(|e| e.into_inner()) = Some(halladas);
            Ok(json!({ "resumen": resumen }))
        });
    }

    /// Si hay actualizaciones pregunta si se instalan; si no, lo dice.
    fn mostrar_actualizaciones(self: &Rc<Self>) {
        let halladas = self.encontradas.lock().unwrap_or_else(|e| e.into_inner()).take();
        // Lo de otro servidor o de otro contenedor no sirve en este.
        let Some(halladas) = halladas.filter(|_| self.epoca_busqueda.get() == self.epoca.get()) else {
            return;
        };
        let (marco, titulo) = (&self.contexto.marco, actualizaciones::TITULO_BUSQUEDA);
        let resumen = halladas.resumen();
        self.anunciar(&resumen);
        if halladas.impedimento.is_some() {
            return dialogos::texto_largo(marco, titulo, &resumen, &halladas.texto());
        }
        if !halladas.hay() {
            return dialogos::mensaje(marco, titulo, &halladas.sin_novedades());
        }
        if !dialogos::si_no_texto(marco, titulo, &halladas.pregunta(), &halladas.detalle()) {
            return self.anunciar("Operación cancelada");
        }
        // Mientras se decidía pudo empezar otra operación.
        if !self.libre(titulo) {
            return;
        }
        self.lanzar_como_root(titulo, actualizaciones::TITULO_TAREA.to_owned(), move |conexion, tarea| {
            let fin = operaciones::actualizar(conexion, &halladas, &mut |linea| tarea.agregar(linea))?;
            Ok(json!({ "ok": fin.ok, "estado": fin.estado, "encabezado": fin.encabezado }))
        });
    }

    fn operar(self: &Rc<Self>, operacion: Operacion) {
        let titulo = operacion.titulo();
        if !self.libre(titulo) {
            return;
        }
        let Some(lista) = self.lista.borrow().clone() else {
            return dialogos::mensaje(&self.contexto.marco, titulo, SIN_LISTA);
        };
        let elegido = self.elegido();
        if let Err(motivo) = revisar(elegido.as_ref().map(|(nombre, estado)| (nombre.as_str(), *estado)), operacion) {
            return dialogos::mensaje(&self.contexto.marco, titulo, &motivo);
        }
        let Some((nombre, _)) = elegido else {
            return;
        };
        if operacion == Operacion::Instalar {
            if dialogos::confirmar(&self.contexto.marco, titulo, &logica::confirma_instalar(&nombre), titulo) {
                self.lanzar(operacion, nombre);
            }
            return;
        }
        if operacion.purga() && !lista.gestor.soporta_purga() {
            return dialogos::mensaje(&self.contexto.marco, titulo, lista.gestor.aviso_purga());
        }

        // La simulación dice qué se lleva por delante la operación antes
        // de ejecutarla: quitar un paquete puede arrastrar lo que dependa
        // de él.
        self.ocupado.set(true);
        self.anunciar(&format!("Comprobando qué implica la operación sobre «{nombre}»…"));
        let (yo, para_simular) = (self.clone(), nombre.clone());
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::simular(conexion, &lista, &para_simular, operacion.purga()),
            move |resultado| {
                yo.ocupado.set(false);
                let marco = &yo.contexto.marco;
                let acepta = match resultado {
                    None => false,
                    Some(Err(error)) => return yo.contexto.sesion.mostrar_fallo(titulo, &error),
                    Some(Ok(Previa::Bloqueada { estado, encabezado, texto })) => {
                        yo.anunciar(&estado);
                        return dialogos::texto_largo(marco, titulo, &encabezado, &texto);
                    }
                    Some(Ok(Previa::Confirmar { mensaje, afectados: None })) => {
                        dialogos::confirmar(marco, titulo, &mensaje, titulo)
                    }
                    Some(Ok(Previa::Confirmar { mensaje, afectados: Some(afectados) })) => {
                        dialogos::confirmar_texto(marco, titulo, &mensaje, &afectados.join("\n"), titulo)
                    }
                };
                if acepta {
                    yo.lanzar(operacion, nombre);
                } else {
                    yo.anunciar("Operación cancelada");
                }
            },
        );
    }

    fn pedir(self: &Rc<Self>, boton: Boton) {
        match boton {
            Boton::Operar(operacion) => self.operar(operacion),
            Boton::Actualizar => self.cargar(),
            Boton::BuscarActualizaciones => self.buscar_actualizaciones(),
        }
    }

    /// Al volver a la sección: se retoma la tarea que siga corriendo y, si
    /// no hay lista, se la lee.
    fn al_mostrar(self: &Rc<Self>) {
        if self.siguiendo.borrow().is_some() {
            return;
        }
        match self.contexto.tareas.del_grupo(GRUPO) {
            Some(tarea) if tarea.estado() == Estado::Corriendo => self.seguir(tarea),
            _ if self.lista.borrow().is_none() && !self.ocupado.get() => self.cargar(),
            _ => {}
        }
    }
}

const BOTONES: [(Boton, &str); 5] = [
    (Boton::Operar(Operacion::Instalar), R_INSTALAR),
    (Boton::Operar(Operacion::Desinstalar), R_DESINSTALAR),
    (Boton::Operar(Operacion::Purgar), R_PURGAR),
    (Boton::Actualizar, R_ACTUALIZAR),
    (Boton::BuscarActualizaciones, R_NOVEDADES),
];

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();

    let gestor = StaticText::builder(&panel).with_label("").build();
    caja.add(&gestor, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);

    // --- Búsqueda -------------------------------------------------------------
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let centrado = SizerFlag::AlignCenterVertical | SizerFlag::Right;
    let rotulo = StaticText::builder(&panel).with_label(R_BUSCAR).build();
    let busqueda = TextCtrl::builder(&panel).with_style(TextCtrlStyle::ProcessEnter).build();
    fila.add(&rotulo, 0, centrado, estilo::SEPARACION / 2);
    fila.add(&busqueda, 1, centrado, estilo::SEPARACION);
    let rotulo = StaticText::builder(&panel).with_label(R_MOSTRAR).build();
    let modo = Choice::builder(&panel).build();
    for opcion in Modo::TODOS {
        modo.append(opcion.texto());
    }
    modo.set_selection(0);
    fila.add(&rotulo, 0, centrado, estilo::SEPARACION / 2);
    fila.add(&modo, 0, SizerFlag::AlignCenterVertical, 0);
    caja.add_sizer(&fila, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);

    // --- Botones ----------------------------------------------------------------
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let botones = BOTONES.map(|(boton, rotulo)| {
        let control = Button::builder(&panel).with_label(rotulo).build();
        fila.add(&control, 0, SizerFlag::Right, estilo::SEPARACION);
        (boton, control)
    });
    caja.add_sizer(&fila, 0, SizerFlag::Bottom, estilo::SEPARACION);

    // --- La tabla -----------------------------------------------------------------
    // El rótulo se crea justo antes que la tabla: de ahí sale su nombre.
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let rotulo = StaticText::builder(&panel).with_label(R_TABLA).build();
    let tabla = ListCtrl::builder(&panel).with_style(ListCtrlStyle::Report | ListCtrlStyle::SingleSel).build();
    let leyenda = StaticText::builder(&panel).with_label("").build();
    fila.add(&rotulo, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&leyenda, 1, SizerFlag::empty(), 0);
    for (i, (columna, ancho)) in COLUMNAS.iter().zip(ANCHOS).enumerate() {
        tabla.insert_column(i as i64, columna, ListColumnFormat::Left, ancho);
    }
    caja.add_sizer(&fila, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
    caja.add(&tabla, 3, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION / 2);
    let mas = Button::builder(&panel).with_label(R_MAS).build();
    mas.show(false);
    caja.add(&mas, 0, SizerFlag::Bottom, estilo::SEPARACION);

    // --- Detalles -------------------------------------------------------------------
    let rotulo_detalle = StaticText::builder(&panel).with_label(R_DETALLE).build();
    let detalle = TextCtrl::builder(&panel).with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly).build();
    detalle.set_min_size(Size::new(-1, estilo::ALTO_LISTA));
    caja.add(&rotulo_detalle, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
    caja.add(&detalle, 2, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);

    // --- La operación en curso ---------------------------------------------------------
    tabla.set_min_size(Size::new(-1, estilo::ALTO_LISTA));
    let panel_tarea = PanelTarea::nuevo(&panel, contexto, move || tabla.set_focus());
    caja.add(&panel_tarea.panel(), 2, SizerFlag::Expand, 0);
    panel.set_sizer(caja, true);

    let seccion = Rc::new(Programas {
        contexto: contexto.clone(),
        panel,
        gestor,
        busqueda,
        modo,
        leyenda,
        tabla,
        mas,
        detalle,
        rotulo_detalle,
        panel_tarea,
        lista: RefCell::default(),
        recibida: Arc::default(),
        encontradas: Arc::default(),
        visibles: RefCell::default(),
        mostrados: Cell::new(0),
        recordado: RefCell::default(),
        ocupado: Cell::new(false),
        armando: Cell::new(false),
        siguiendo: RefCell::default(),
        epoca: Cell::new(0),
        epoca_carga: Cell::new(0),
        epoca_busqueda: Cell::new(0),
        vigencia: Vigencia::default(),
        // Del panel y no de la ventana: se van con la sección.
        espera_detalle: Reloj::nuevo(&panel),
        espera_anuncio: Reloj::nuevo(&panel),
    });

    for (boton, control) in botones {
        let s = seccion.clone();
        control.on_click(move |_| s.pedir(boton));
    }
    let s = seccion.clone();
    mas.on_click(move |_| s.mostrar_mas());
    // El filtro es en memoria: se aplica mientras se escribe.
    let s = seccion.clone();
    busqueda.on_text_changed(move |_| s.al_buscar());
    let s = seccion.clone();
    modo.on_selection_changed(move |_| s.al_buscar());
    // Intro en la búsqueda dice enseguida cuántos hay.
    let s = seccion.clone();
    teclas::al_pulsar(&busqueda, move |tecla| {
        let es_intro = tecla.codigo == WXK_RETURN || tecla.codigo == WXK_NUMPAD_ENTER;
        if es_intro {
            s.espera_anuncio.stop();
            s.anunciar_leyenda();
        }
        es_intro
    });
    let s = seccion.clone();
    seccion.espera_anuncio.on_tick(move |_| s.anunciar_leyenda());
    let s = seccion.clone();
    seccion.espera_detalle.on_tick(move |_| s.pedir_detalle());

    let s = seccion.clone();
    tabla.on_item_selected(move |_| {
        if !s.armando.get() {
            s.al_elegir();
        }
    });
    let s = seccion.clone();
    tabla.on_item_deselected(move |_| {
        if !s.armando.get() {
            s.al_elegir();
        }
    });
    // En la tabla, Supr desinstala.
    let s = seccion.clone();
    teclas::al_pulsar(&tabla, move |tecla| {
        let es_supr = tecla.codigo == WXK_DELETE && !tecla.control && !tecla.alt;
        if es_supr {
            s.pedir(Boton::Operar(Operacion::Desinstalar));
        }
        es_supr
    });

    let s = seccion.clone();
    contexto.al_cambiar_tareas(move || s.revisar_tarea());
    // Al desconectar, o al entrar o salir de un contenedor, los paquetes
    // son los de otra máquina.
    let s = seccion.clone();
    // La sección se crea ya conectada: se parte de la máquina actual.
    let visto = RefCell::new(maquina(&contexto.sesion.resumen()));
    contexto.sesion.al_cambiar(move || {
        let ahora = maquina(&s.contexto.sesion.resumen());
        if *visto.borrow() == ahora {
            return;
        }
        let activa = ahora.0;
        visto.replace(ahora);
        s.epoca.set(s.epoca.get() + 1);
        s.descartar();
        if activa && s.panel.is_shown() && s.contexto.tareas.exigir_libre(GRUPO).is_ok() {
            s.cargar();
        }
    });

    let accion = |boton: Boton, atajo: Option<&'static str>| {
        let s = seccion.clone();
        Accion { etiqueta: titulo(boton), atajo, tecla_local: (boton == Boton::Operar(Operacion::Desinstalar)).then_some("Supr"), inicia_grupo: boton == Boton::Operar(Operacion::Instalar), ejecutar: Rc::new(move || s.pedir(boton)) }
    };
    let acciones = vec![
        accion(Boton::Actualizar, Some("F5")),
        accion(Boton::BuscarActualizaciones, None),
        accion(Boton::Operar(Operacion::Instalar), None),
        accion(Boton::Operar(Operacion::Desinstalar), None),
        accion(Boton::Operar(Operacion::Purgar), None),
    ];

    let s = seccion.clone();
    let al_mostrar: Rc<dyn Fn()> = Rc::new(move || s.al_mostrar());

    SeccionCreada {
        panel,
        acciones,
        foco: Rc::new(busqueda),
        rotulos: ROTULOS.to_vec(),
        otras_teclas: &[],
        al_mostrar: Some(al_mostrar),
        puede_salir: None,
        enfocar: None,
        pruebas: pruebas(&seccion),
    }
}

/// Una lista de ejemplo, para la autoprueba: más larga que un tramo.
fn lista_de_ejemplo() -> Lista {
    use nucleo::paquetes::{Gestor, Paquete};
    let paquetes = (0..450)
        .map(|i| Paquete {
            nombre: format!("paquete-{i:03}"),
            version: "1.0".to_owned(),
            estado: if i % 2 == 0 { EstadoPaquete::Instalado } else { EstadoPaquete::Disponible },
            origen: "amd64".to_owned(),
        })
        .collect();
    Lista { gestor: Gestor::Apt, paquetes, aviso: String::new() }
}

/// Los pasos de la autoprueba, que corre sin conexión.
fn pruebas(seccion: &Rc<Programas>) -> Vec<Prueba> {
    let s = seccion.clone();
    let tabla: Prueba = Box::new(move || {
        if s.tabla.get_item_count() != 0 || s.mas.is_shown() || !s.gestor.get_label().is_empty() {
            return Err("sin lista, la sección de programas no quedó vacía".into());
        }
        // Sin lista, operar lo dice.
        dialogos::anotados();
        s.pedir(Boton::Operar(Operacion::Instalar));
        if dialogos::anotados() != vec![("Instalar".to_owned(), SIN_LISTA.to_owned())] {
            return Err("sin lista se pudo pedir una instalación".into());
        }
        s.pedir(Boton::BuscarActualizaciones);
        if dialogos::anotados() != vec![("Buscar actualizaciones".to_owned(), SIN_LISTA.to_owned())] {
            return Err("sin lista se pudieron buscar actualizaciones".into());
        }

        // Sin novedades solo se informa; con novedades se pregunta.
        dialogos::automatizar(false);
        for (cambios, dicho) in [
            (Vec::new(), "No hay actualizaciones disponibles."),
            (
                vec![actualizaciones::Cambio { nombre: "hello".into(), actual: "1".into(), nueva: "2".into() }],
                "Paquetes (1):\n  hello: de 1 a 2",
            ),
        ] {
            let halladas = Actualizaciones {
                gestor: nucleo::paquetes::Gestor::Apt,
                cambios,
                quitados: Vec::new(),
                kernel: None,
                avisos: Vec::new(),
                impedimento: None,
            };
            s.epoca_busqueda.set(s.epoca.get());
            *s.encontradas.lock().unwrap_or_else(|e| e.into_inner()) = Some(halladas);
            s.mostrar_actualizaciones();
            if dialogos::anotados() != vec![("Buscar actualizaciones".to_owned(), dicho.to_owned())] {
                return Err("el resultado de buscar actualizaciones no es el esperado".into());
            }
        }

        s.lista.replace(Some(Arc::new(lista_de_ejemplo())));
        s.filtrar();
        if s.tabla.get_item_count() != 200 || !s.mas.is_shown() {
            return Err("la tabla de paquetes no muestra el primer tramo".into());
        }
        if s.leyenda.get_label() != "450 paquetes encontrados. Se muestran los primeros 200." {
            return Err(format!("la leyenda dice «{}»", s.leyenda.get_label()));
        }
        if s.tabla.get_item_text(1, 2) != "Disponible" {
            return Err("la tabla de paquetes no muestra el estado".into());
        }
        s.mostrar_mas();
        s.mostrar_mas();
        if s.tabla.get_item_count() != 450 || s.mas.is_shown() {
            return Err("«Mostrar más» no completó la tabla".into());
        }
        // Sin fila elegida se pide elegir una.
        s.tabla.set_item_state(400, ListItemState::empty(), ListItemState::Selected);
        s.pedir(Boton::Operar(Operacion::Desinstalar));
        if dialogos::anotados() != vec![("Desinstalar".to_owned(), SIN_ELECCION.to_owned())] {
            return Err("sin elegir un paquete no se pidió elegir uno".into());
        }
        // El filtro deja lo que coincide; lo que no se puede, se dice.
        s.busqueda.set_value("paquete-00");
        s.filtrar();
        if s.tabla.get_item_count() != 10 || s.leyenda.get_label() != "10 paquetes encontrados" {
            return Err("el filtro no dejó los diez paquetes que coinciden".into());
        }
        let estado = ListItemState::Selected | ListItemState::Focused;
        s.tabla.set_item_state(0, estado, estado);
        s.pedir(Boton::Operar(Operacion::Instalar));
        if dialogos::anotados() != vec![("Instalar".to_owned(), "«paquete-000» ya está instalado.".to_owned())] {
            return Err("se pudo pedir instalar un paquete instalado".into());
        }
        s.ocupado.set(true);
        s.pedir(Boton::Operar(Operacion::Purgar));
        s.ocupado.set(false);
        if !dialogos::anotados().is_empty() || s.contexto.anunciador.ultimo() != OCUPADO {
            return Err("con una operación en curso se pudo empezar otra".into());
        }
        s.espera_detalle.stop();
        s.espera_anuncio.stop();
        s.busqueda.set_value("");
        s.descartar();
        s.espera_detalle.stop();
        s.espera_anuncio.stop();
        Ok(true)
    });
    vec![tabla]
}
