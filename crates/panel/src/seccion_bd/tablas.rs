//! Los niveles de las tablas de una base y de la estructura de una tabla.

use std::rc::Rc;

use nucleo::bd::tablas::{self as logica, Cambio, Formulario, Paso};
use nucleo::bd::{Columna, Pred, Tabla};
use remoto::operaciones::bd as operaciones;

use super::{Bd, Nivel, Pedido, SIN_COLUMNA, SIN_TABLA, agregar, elegida, elegir, posicion_tabla, titulo_pedido};
use crate::{dialogos, dialogos_bd};

pub fn pregunta_eliminar_tabla(etiqueta: &str) -> String {
    format!(
        "¿Está seguro de que desea eliminar la tabla «{etiqueta}»?\n\nSe borrarán todas sus filas. Esta acción no se puede \
         deshacer."
    )
}

/// El formulario de una columna nueva.
pub fn columna_nueva() -> Formulario {
    Formulario { nombre: String::new(), tipo: String::new(), nulo: true, clave: false, auto: false, modo: Pred::Ninguno, valor: String::new() }
}

impl Bd {
    // --- Tablas ----------------------------------------------------------------

    /// `elegir`: el nombre de la tabla que tiene que quedar elegida; si no
    /// se da, la que lo estaba.
    pub(super) fn cargar_tablas(self: &Rc<Self>, aviso: &str, elegir: Option<String>) {
        let bd = self.nombre_bd();
        let aviso = aviso.to_owned();
        let elegir = match elegir {
            Some(nombre) => Some((None, nombre)),
            None => self.tabla_elegida().map(|t| (Some(t.esquema), t.nombre)),
        };
        self.con_motor(Pedido::Actualizar, move |conexion, acceso| operaciones::tablas(conexion, acceso, &bd), move |yo, tablas| {
            let elegir = elegir.as_ref().map(|(esquema, nombre)| (esquema.as_deref(), nombre.as_str()));
            yo.poner_tablas(tablas, elegir);
            yo.anunciar(&logica::resumen_tablas(&yo.tablas.borrow(), &aviso));
        });
    }

    /// `elegir`: el esquema, si se sabe, y el nombre de la que queda elegida.
    pub(super) fn poner_tablas(&self, tablas: Vec<Tabla>, elegir: Option<(Option<&str>, &str)>) {
        let lista = &self.v_tablas.lista;
        lista.delete_all_items();
        let etiqueta = |tabla: &Tabla| self.acceso().map_or_else(|| tabla.nombre.clone(), |a| a.motor.etiqueta_tabla(tabla));
        agregar(lista, tablas.iter().map(|t| vec![etiqueta(t), t.filas.to_string()]));
        if let Some(indice) = elegir.and_then(|(esquema, nombre)| posicion_tabla(&tablas, esquema, nombre)) {
            super::elegir(lista, indice);
        }
        self.v_tablas.leyenda.set_label(&logica::resumen_tablas(&tablas, ""));
        self.tablas.replace(tablas);
    }

    fn tabla_elegida(&self) -> Option<Tabla> {
        self.tablas.borrow().get(elegida(&self.v_tablas.lista)?).cloned()
    }

    fn exigir_tabla(&self, pedido: Pedido) -> Option<Tabla> {
        let tabla = self.tabla_elegida();
        if tabla.is_none() {
            self.mensaje(pedido, SIN_TABLA);
        }
        tabla
    }

    pub(super) fn abrir_tabla(self: &Rc<Self>, pedido: Pedido, nivel: Nivel) {
        let Some(tabla) = self.exigir_tabla(pedido) else {
            return;
        };
        self.tabla.replace(Some(tabla));
        self.ir(nivel);
    }

    pub(super) fn crear_tabla(self: &Rc<Self>) {
        let pedido = Pedido::CrearTabla;
        let Some(acceso) = self.acceso() else {
            return;
        };
        let bd = self.nombre_bd();
        let para_leer = bd.clone();
        self.con_motor(pedido, move |conexion, acceso| operaciones::tablas(conexion, acceso, &para_leer), move |yo, tablas| {
            let existentes = logica::nombres_tablas(&tablas);
            let Some((nombre, columnas)) = dialogos_bd::crear_tabla(&yo.contexto.marco, &acceso.motor, &bd, &existentes) else {
                return;
            };
            let creada = nombre.clone();
            yo.con_motor(
                pedido,
                move |conexion, acceso| operaciones::crear_tabla(conexion, acceso, &bd, &nombre, &columnas),
                move |yo, ()| {
                    let aviso = format!("La tabla «{creada}» se creó correctamente.");
                    yo.cargar_tablas(&aviso, Some(creada));
                },
            );
        });
    }

    pub(super) fn eliminar_tabla(self: &Rc<Self>) {
        let pedido = Pedido::EliminarTabla;
        let (Some(tabla), Some(acceso)) = (self.exigir_tabla(pedido), self.acceso()) else {
            return;
        };
        let etiqueta = acceso.motor.etiqueta_tabla(&tabla);
        if !dialogos::confirmar(&self.contexto.marco, titulo_pedido(pedido), &pregunta_eliminar_tabla(&etiqueta), "Eliminar") {
            return;
        }
        let bd = self.nombre_bd();
        self.con_motor(
            pedido,
            move |conexion, acceso| operaciones::eliminar_tabla(conexion, acceso, &bd, &tabla),
            move |yo, ()| yo.cargar_tablas(&format!("La tabla «{etiqueta}» se eliminó."), None),
        );
    }

    // --- Estructura ------------------------------------------------------------

    /// La base y la tabla en las que se está.
    pub(super) fn lugar(&self) -> Option<(String, Tabla)> {
        Some((self.bd.borrow().clone()?, self.tabla.borrow().clone()?))
    }

    pub(super) fn cargar_columnas(self: &Rc<Self>, aviso: &str, elegir: Option<String>) {
        let Some((bd, tabla)) = self.lugar() else {
            return;
        };
        let aviso = aviso.to_owned();
        let elegir = elegir.or_else(|| self.columna_elegida().map(|c| c.nombre));
        self.con_motor(
            Pedido::Actualizar,
            move |conexion, acceso| operaciones::columnas(conexion, acceso, &bd, &tabla),
            move |yo, (tabla, columnas)| {
                yo.tabla.replace(Some(tabla));
                yo.poner_ruta();
                yo.poner_columnas(columnas, elegir.as_deref());
                yo.anunciar(&logica::resumen_columnas(&yo.columnas.borrow(), &aviso));
            },
        );
    }

    pub(super) fn poner_columnas(&self, columnas: Vec<Columna>, elegir_nombre: Option<&str>) {
        let lista = &self.v_columnas.lista;
        lista.delete_all_items();
        agregar(lista, columnas.iter().map(|c| logica::fila_columna(c).to_vec()));
        if let Some(indice) = elegir_nombre.and_then(|nombre| columnas.iter().position(|c| c.nombre == nombre)) {
            elegir(lista, indice);
        }
        self.v_columnas.leyenda.set_label(&logica::resumen_columnas(&columnas, ""));
        self.columnas.replace(columnas);
    }

    fn columna_elegida(&self) -> Option<Columna> {
        self.columnas.borrow().get(elegida(&self.v_columnas.lista)?).cloned()
    }

    fn exigir_columna(&self, pedido: Pedido) -> Option<Columna> {
        let columna = self.columna_elegida();
        if columna.is_none() {
            self.mensaje(pedido, SIN_COLUMNA);
        }
        columna
    }

    pub(super) fn agregar_columna(self: &Rc<Self>) {
        let pedido = Pedido::AgregarColumna;
        let Some(acceso) = self.acceso() else {
            return;
        };
        let existentes = logica::nombres_columnas(&self.columnas.borrow());
        let titulo = titulo_pedido(pedido);
        if let Some(formulario) = dialogos_bd::columna(&self.contexto.marco, &acceso.motor, titulo, &columna_nueva(), None, &existentes) {
            self.cambiar_estructura(pedido, Cambio::Agregar(formulario));
        }
    }

    pub(super) fn modificar_columna(self: &Rc<Self>) {
        let pedido = Pedido::ModificarColumna;
        let (Some(columna), Some(acceso)) = (self.exigir_columna(pedido), self.acceso()) else {
            return;
        };
        let otras: Vec<String> =
            self.columnas.borrow().iter().map(|c| c.nombre.clone()).filter(|nombre| *nombre != columna.nombre).collect();
        let inicial = Formulario::de(&columna);
        let titulo = titulo_pedido(pedido);
        if let Some(nueva) = dialogos_bd::columna(&self.contexto.marco, &acceso.motor, titulo, &inicial, Some(&columna), &otras) {
            self.cambiar_estructura(pedido, Cambio::Modificar { original: columna.nombre, nueva });
        }
    }

    pub(super) fn eliminar_columna(self: &Rc<Self>) {
        let pedido = Pedido::EliminarColumna;
        if let Some(columna) = self.exigir_columna(pedido) {
            self.cambiar_estructura(pedido, Cambio::Eliminar(columna.nombre));
        }
    }

    pub(super) fn renombrar_tabla(self: &Rc<Self>) {
        let pedido = Pedido::RenombrarTabla;
        let Some((_, tabla)) = self.lugar() else {
            return;
        };
        let texto = format!("Nuevo nombre para la tabla «{}»:", self.etiqueta_tabla());
        if let Some(nuevo) = dialogos::pedir_texto(&self.contexto.marco, titulo_pedido(pedido), &texto, &tabla.nombre) {
            self.cambiar_estructura(pedido, Cambio::Renombrar(nuevo.trim().to_owned()));
        }
    }

    /// Un cambio de estructura, en dos pasos: el servidor dice qué SQL
    /// haría falta, se lo muestra y, si se acepta, lo vuelve a armar y lo
    /// ejecuta.
    fn cambiar_estructura(self: &Rc<Self>, pedido: Pedido, cambio: Cambio) {
        let Some((bd, tabla)) = self.lugar() else {
            return;
        };
        let (bd_plan, tabla_plan, cambio_plan) = (bd.clone(), tabla.clone(), cambio.clone());
        self.con_motor(
            pedido,
            move |conexion, acceso| operaciones::plan_estructura(conexion, acceso, &bd_plan, &tabla_plan, &cambio_plan),
            move |yo, paso| {
                let plan = match paso {
                    Paso::SinCambios(mensaje) => return yo.anunciar(mensaje),
                    Paso::Plan(plan) => plan,
                };
                if !dialogos::confirmar_texto(&yo.contexto.marco, plan.titulo, &plan.encabezado, &plan.sql, "Ejecutar") {
                    return;
                }
                yo.con_motor(
                    pedido,
                    move |conexion, acceso| operaciones::aplicar_estructura(conexion, acceso, &bd, &tabla, &cambio),
                    |yo, paso| match paso {
                        // Entre la pregunta y la respuesta alguien dejó la
                        // tabla como se pedía.
                        Paso::SinCambios(mensaje) => yo.cargar_columnas(mensaje, None),
                        Paso::Plan(plan) => {
                            if let Some(renombrada) = plan.renombrada {
                                yo.tabla.replace(Some(renombrada));
                            }
                            yo.cargar_columnas(plan.aviso, plan.seleccionar);
                        }
                    },
                );
            },
        );
    }
}
