//! El nivel de las filas de una tabla: se leen hasta el límite y se
//! muestran de a tramos.

use std::rc::Rc;
use std::sync::Arc;

use nucleo::bd::Fila;
use nucleo::bd::filas as logica;
use remoto::operaciones::bd::{self as operaciones, Edicion, Lectura};
use wxdragon::prelude::*;

use super::{Bd, Pedido, SIN_FILA, TRAMO, agregar, elegida, elegir, texto_agregadas, titulo_pedido};
use crate::{dialogos, dialogos_bd};

/// Ancho de cada columna de la lista de filas.
const ANCHO_COLUMNA: i32 = 150;

impl Bd {
    pub(super) fn cargar_filas(self: &Rc<Self>, aviso: &str, elegir: Option<usize>) {
        let Some((bd, tabla)) = self.lugar() else {
            return;
        };
        let aviso = aviso.to_owned();
        self.con_motor(
            Pedido::Actualizar,
            move |conexion, acceso| operaciones::leer_filas(conexion, acceso, &bd, &tabla),
            move |yo, lectura| {
                yo.tabla.replace(Some(lectura.tabla.clone()));
                yo.poner_lectura(lectura, elegir);
                yo.anunciar(&yo.resumen_filas(&aviso));
            },
        );
    }

    fn resumen_filas(&self, aviso: &str) -> String {
        match (self.acceso(), self.lectura.borrow().as_ref()) {
            (Some(acceso), Some(lectura)) => {
                logica::resumen(&acceso.motor, &lectura.columnas, lectura.filas.len(), lectura.hay_mas, aviso)
            }
            _ => String::new(),
        }
    }

    /// Rehace la lista con lo leído: sus columnas son las de la tabla.
    pub(super) fn poner_lectura(&self, lectura: Lectura, elegir_fila: Option<usize>) {
        let lista = &self.v_filas.lista;
        lista.clear_all();
        for (i, columna) in lectura.columnas.iter().enumerate() {
            lista.insert_column(i as i64, &columna.nombre, ListColumnFormat::Left, ANCHO_COLUMNA);
        }
        let binarias = self.acceso().is_some_and(|acceso| logica::hay_binarias(&acceso.motor, &lectura.columnas));
        self.nota_binarias.set_label(if binarias { logica::NOTA_BINARIAS } else { "" });
        self.nota_binarias.show(binarias);
        if binarias {
            self.nota_binarias.wrap(self.v_filas.panel.get_size().width.max(300));
        }
        // Se muestra hasta la fila que hay que dejar elegida.
        let total = lectura.filas.len();
        self.lectura.replace(Some(Arc::new(lectura)));
        self.mostradas.set(0);
        let hasta = elegir_fila.map_or(0, |fila| fila.min(total.saturating_sub(1)));
        loop {
            self.agregar_tramo();
            if self.mostradas.get() > hasta || self.mostradas.get() >= total {
                break;
            }
        }
        if let Some(fila) = elegir_fila.filter(|_| total > 0) {
            elegir(lista, fila.min(total - 1));
        }
        self.v_filas.leyenda.set_label(&self.resumen_filas(""));
        self.v_filas.panel.layout();
    }

    /// Agrega a la lista el tramo que sigue. Devuelve cuántas filas puso.
    fn agregar_tramo(&self) -> usize {
        let Some(lectura) = self.lectura.borrow().clone() else {
            return 0;
        };
        let desde = self.mostradas.get();
        let cantidad = lectura.filas.len().saturating_sub(desde).min(TRAMO);
        agregar(
            &self.v_filas.lista,
            lectura.filas[desde..desde + cantidad].iter().map(|f| f.valores.iter().map(|v| logica::texto_visible(v.as_deref())).collect()),
        );
        self.mostradas.set(desde + cantidad);
        let quedan = self.mostradas.get() < lectura.filas.len();
        if !quedan && self.mas.has_focus() {
            self.v_filas.lista.set_focus();
        }
        if self.mas.is_shown() != quedan {
            self.mas.show(quedan);
            self.v_filas.panel.layout();
        }
        cantidad
    }

    pub(super) fn mostrar_mas(&self) {
        let desde = self.mostradas.get();
        let nuevas = self.agregar_tramo();
        if nuevas == 0 {
            return;
        }
        self.v_filas.lista.set_focus();
        elegir(&self.v_filas.lista, desde);
        let total = self.lectura.borrow().as_ref().map_or(0, |l| l.filas.len());
        self.anunciar(&texto_agregadas(nuevas, self.mostradas.get(), total));
    }

    /// La fila elegida, con su posición en lo leído.
    fn exigir_fila(&self, pedido: Pedido) -> Option<(usize, Fila, Arc<Lectura>)> {
        let lectura = self.lectura.borrow().clone()?;
        let elegida = elegida(&self.v_filas.lista).and_then(|i| lectura.filas.get(i).cloned().map(|fila| (i, fila)));
        match elegida {
            Some((indice, fila)) => Some((indice, fila, lectura)),
            None => {
                self.mensaje(pedido, SIN_FILA);
                None
            }
        }
    }

    pub(super) fn agregar_fila(self: &Rc<Self>) {
        let pedido = Pedido::AgregarFila;
        let Some(lectura) = self.lectura.borrow().clone() else {
            return;
        };
        let campos = logica::campos(&lectura.columnas, None);
        let Some(entradas) = dialogos_bd::fila(&self.contexto.marco, titulo_pedido(pedido), &campos) else {
            return;
        };
        self.con_motor(
            pedido,
            move |conexion, acceso| operaciones::agregar_fila(conexion, acceso, &lectura, &entradas),
            |yo, ()| yo.cargar_filas("Fila agregada.", None),
        );
    }

    pub(super) fn editar_fila(self: &Rc<Self>) {
        let pedido = Pedido::EditarFila;
        let Some((indice, fila, lectura)) = self.exigir_fila(pedido) else {
            return;
        };
        let campos = logica::campos(&lectura.columnas, Some(&fila));
        let Some(entradas) = dialogos_bd::fila(&self.contexto.marco, titulo_pedido(pedido), &campos) else {
            return;
        };
        self.con_motor(
            pedido,
            move |conexion, acceso| operaciones::editar_fila(conexion, acceso, &lectura, &fila, &entradas),
            move |yo, edicion| match edicion {
                Edicion::SinCambios => yo.anunciar("No se cambió ningún valor."),
                Edicion::Ninguna => yo.sin_filas_afectadas(pedido),
                Edicion::Hecho => yo.cargar_filas("Fila modificada.", Some(indice)),
            },
        );
    }

    pub(super) fn eliminar_fila(self: &Rc<Self>) {
        let pedido = Pedido::EliminarFila;
        let Some((indice, fila, lectura)) = self.exigir_fila(pedido) else {
            return;
        };
        let pregunta = logica::pregunta_eliminar(&lectura.columnas, &fila);
        if !dialogos::confirmar(&self.contexto.marco, titulo_pedido(pedido), &pregunta, "Eliminar") {
            return;
        }
        self.con_motor(
            pedido,
            move |conexion, acceso| operaciones::eliminar_fila(conexion, acceso, &lectura, &fila),
            move |yo, eliminada| {
                if eliminada {
                    yo.cargar_filas("Fila eliminada.", Some(indice));
                } else {
                    yo.sin_filas_afectadas(pedido);
                }
            },
        );
    }

    /// El servidor no cambió nada: la fila ya no es la que se veía.
    fn sin_filas_afectadas(self: &Rc<Self>, pedido: Pedido) {
        self.mensaje(pedido, logica::SIN_FILAS_AFECTADAS);
        self.cargar_filas("", None);
    }
}
