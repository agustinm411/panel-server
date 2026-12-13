//! El nivel de los privilegios sobre una base: los usuarios del motor y,
//! del elegido, una casilla por privilegio.

use std::collections::BTreeSet;
use std::rc::Rc;

use nucleo::bd::Usuario;
use nucleo::bd::privilegios as logica;
use remoto::operaciones::bd as operaciones;
use wxdragon::prelude::*;

use super::{Bd, Pedido, SIN_USUARIO, rotulo_privilegio};
use crate::{dialogos, dialogos_bd};

pub fn pregunta_descartar(etiqueta: &str) -> String {
    format!("Hay cambios en los privilegios de {etiqueta} que no se aplicaron. ¿Desea descartarlos?")
}

pub fn mensaje_usuario_creado(etiqueta: &str) -> String {
    format!("El usuario {etiqueta} se creó correctamente. Marque sus privilegios y pulse Aplicar cambios.")
}

impl Bd {
    /// Lee los usuarios del motor. `elegir`: el (nombre, equipo) del que
    /// tiene que quedar elegido.
    pub(super) fn cargar_usuarios(self: &Rc<Self>, aviso: &str, elegir: Option<(String, Option<String>)>) {
        let aviso = aviso.to_owned();
        let elegir = elegir.or_else(|| self.usuario_elegido().map(|u| (u.nombre, u.host)));
        self.con_motor(Pedido::Actualizar, |conexion, acceso| operaciones::usuarios(conexion, acceso), move |yo, usuarios| {
            yo.poner_usuarios(usuarios);
            let indice = elegir.and_then(|(nombre, host)| yo.usuarios.borrow().iter().position(|u| u.nombre == nombre && u.host == host));
            match indice {
                Some(indice) => {
                    yo.lista_usuarios.set_selection(indice as u32, true);
                    yo.leer_privilegios(indice, &aviso);
                }
                None => {
                    let texto = if yo.usuarios.borrow().is_empty() { "No hay usuarios." } else { SIN_USUARIO };
                    yo.anunciar(&nucleo::bd::bases::con_aviso(&aviso, texto));
                }
            }
        });
    }

    /// Pone los usuarios y las casillas del motor, sin ninguno elegido.
    pub(super) fn poner_usuarios(&self, usuarios: Vec<Usuario>) {
        self.lista_usuarios.clear();
        for usuario in &usuarios {
            self.lista_usuarios.append(&usuario.etiqueta);
        }
        self.usuarios.replace(usuarios);
        self.casillas.clear();
        if let Some(acceso) = self.acceso() {
            for (nombre, descripcion) in acceso.motor.privilegios() {
                self.casillas.append(&rotulo_privilegio(nombre, descripcion));
            }
            self.nota_privilegios.set_label(acceso.motor.nota_privilegios());
            self.nota_privilegios.wrap(self.p_privilegios.get_size().width.max(300));
        }
        self.usuario.set(None);
        self.originales.borrow_mut().clear();
        self.casillas.enable(false);
        self.p_privilegios.layout();
    }

    fn usuario_elegido(&self) -> Option<Usuario> {
        self.usuarios.borrow().get(self.usuario.get()?).cloned()
    }

    /// Los nombres de los privilegios, en el orden de las casillas.
    fn nombres_privilegios(&self) -> Vec<&'static str> {
        self.acceso().map(|acceso| logica::nombres(&acceso.motor)).unwrap_or_default()
    }

    fn marcados(&self) -> BTreeSet<String> {
        self.nombres_privilegios()
            .into_iter()
            .enumerate()
            .filter(|(i, _)| self.casillas.is_checked(*i as u32))
            .map(|(_, nombre)| nombre.to_owned())
            .collect()
    }

    pub(super) fn hay_pendientes(&self) -> bool {
        self.usuario.get().is_some() && self.marcados() != *self.originales.borrow()
    }

    /// Si se pueden dejar los cambios sin aplicar: no hay, o se acepta
    /// descartarlos.
    pub(super) fn descartar_pendientes(&self) -> bool {
        if !self.hay_pendientes() {
            return true;
        }
        let etiqueta = self.usuario_elegido().map(|u| u.etiqueta).unwrap_or_default();
        dialogos::confirmar(&self.contexto.marco, "Cambios sin aplicar", &pregunta_descartar(&etiqueta), "Descartar")
    }

    /// Cambió el usuario elegido en la lista.
    pub(super) fn al_elegir_usuario(self: &Rc<Self>) {
        let nuevo = self.lista_usuarios.get_selection().map(|i| i as usize);
        if nuevo == self.usuario.get() {
            return;
        }
        if self.ocupado.get() || !self.descartar_pendientes() {
            // Se queda donde estaba.
            match self.usuario.get() {
                Some(anterior) => self.lista_usuarios.set_selection(anterior as u32, true),
                None => {
                    if let Some(nuevo) = nuevo {
                        self.lista_usuarios.set_selection(nuevo as u32, false);
                    }
                }
            }
            return;
        }
        if let Some(indice) = nuevo {
            self.leer_privilegios(indice, "");
        }
    }

    /// Lee del servidor los privilegios del usuario de esa posición.
    fn leer_privilegios(self: &Rc<Self>, indice: usize, aviso: &str) {
        let Some(usuario) = self.usuarios.borrow().get(indice).cloned() else {
            return;
        };
        let bd = self.nombre_bd();
        let aviso = aviso.to_owned();
        let etiqueta = usuario.etiqueta.clone();
        // Hasta que lleguen los suyos no hay usuario elegido: las casillas
        // son de otro. Y si no llegan, tampoco queda elegido en la lista,
        // para que volver a elegirlo lo intente de nuevo.
        self.usuario.set(None);
        self.originales.borrow_mut().clear();
        for i in 0..self.casillas.get_count() {
            self.casillas.check(i, false);
        }
        self.casillas.enable(false);
        self.al_fallar.replace(Some(Box::new(move |yo| yo.lista_usuarios.set_selection(indice as u32, false))));
        self.con_motor(
            Pedido::Actualizar,
            move |conexion, acceso| operaciones::privilegios(conexion, acceso, &bd, &usuario),
            move |yo, originales| {
                let cantidad = originales.len();
                yo.poner_privilegios(indice, originales);
                yo.anunciar(&logica::resumen(&etiqueta, cantidad, &aviso));
            },
        );
    }

    /// Marca las casillas de lo que el usuario tiene.
    pub(super) fn poner_privilegios(&self, indice: usize, originales: BTreeSet<String>) {
        self.usuario.set(Some(indice));
        if self.lista_usuarios.get_selection() != Some(indice as u32) {
            self.lista_usuarios.set_selection(indice as u32, true);
        }
        self.casillas.enable(true);
        for (i, nombre) in self.nombres_privilegios().into_iter().enumerate() {
            self.casillas.check(i as u32, originales.contains(nombre));
        }
        self.originales.replace(originales);
    }

    pub(super) fn marcar_todos(&self, marcar: bool) {
        if self.usuario.get().is_none() {
            return self.mensaje(if marcar { Pedido::MarcarTodos } else { Pedido::DesmarcarTodos }, SIN_USUARIO);
        }
        for i in 0..self.casillas.get_count() {
            self.casillas.check(i, marcar);
        }
        self.anunciar(if marcar { "Todos los privilegios marcados." } else { "Todos los privilegios desmarcados." });
    }

    pub(super) fn aplicar_privilegios(self: &Rc<Self>) {
        let pedido = Pedido::AplicarPrivilegios;
        let (Some(indice), Some(usuario)) = (self.usuario.get(), self.usuario_elegido()) else {
            return self.mensaje(pedido, SIN_USUARIO);
        };
        let bd = self.nombre_bd();
        let marcados = self.marcados();
        let (bd_plan, usuario_plan, marcados_plan) = (bd.clone(), usuario.clone(), marcados.clone());
        self.con_motor(
            pedido,
            move |conexion, acceso| operaciones::plan_privilegios(conexion, acceso, &bd_plan, &usuario_plan, &marcados_plan),
            move |yo, pregunta| {
                let Some(pregunta) = pregunta else {
                    return yo.anunciar("No hay cambios que aplicar.");
                };
                if !dialogos::confirmar(&yo.contexto.marco, "Aplicar privilegios", &pregunta, "Aplicar") {
                    return;
                }
                yo.con_motor(
                    pedido,
                    move |conexion, acceso| operaciones::aplicar_privilegios(conexion, acceso, &bd, &usuario, &marcados),
                    move |yo, _| yo.leer_privilegios(indice, "Privilegios actualizados."),
                );
            },
        );
    }

    pub(super) fn crear_usuario(self: &Rc<Self>) {
        let pedido = Pedido::CrearUsuario;
        let Some(acceso) = self.acceso() else {
            return;
        };
        if !self.descartar_pendientes() {
            return;
        }
        self.con_motor(pedido, |conexion, acceso| operaciones::usuarios(conexion, acceso), move |yo, existentes| {
            let Some(nuevo) = dialogos_bd::usuario(&yo.contexto.marco, &acceso.motor, &existentes) else {
                return;
            };
            let elegir = (nuevo.nombre.clone(), nuevo.host.clone());
            yo.con_motor(
                pedido,
                move |conexion, acceso| {
                    operaciones::crear_usuario(conexion, acceso, &nuevo.nombre, nuevo.host.as_deref(), &nuevo.clave, &nuevo.confirmacion)
                },
                move |yo, etiqueta| {
                    // Lo que estaba marcado era de otro usuario.
                    yo.usuario.set(None);
                    yo.cargar_usuarios(&mensaje_usuario_creado(&etiqueta), Some(elegir));
                },
            );
        });
    }
}
