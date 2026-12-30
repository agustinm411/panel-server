//! Sección «Usuarios»: las dos listas y el
//! alta, la modificación y la baja de usuarios y de grupos.
//!
//! Los formularios y sus comandos son de `nucleo::formularios_cuentas`; lo
//! que se ejecuta lo decide `remoto::operaciones::usuarios`, que vuelve a
//! leer las cuentas antes de tocar nada. Aquí se elige, se llena y se
//! confirma.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use nucleo::formularios_cuentas::{Tipo, Valores};
use nucleo::usuarios::{COLUMNAS_GRUPOS, COLUMNAS_USUARIOS, Clase, Cuentas, texto_cantidad};
use remoto::operaciones::ErrorOperacion;
use remoto::operaciones::usuarios::{self as operaciones, Fin, Solicitud};
use wxdragon::keycode::WXK_DELETE;
use wxdragon::prelude::*;

use crate::hilo::Vigencia;
use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};
use crate::{dialogos, dialogos_cuentas, estilo, teclas};

#[cfg(test)]
mod tests;

pub const NOMBRE: &str = "Usuarios";

const R_ACTUALIZAR: &str = "Act&ualizar";
const R_AGREGAR_USUARIO: &str = "A&gregar usuario…";
const R_MODIFICAR_USUARIO: &str = "&Modificar usuario…";
const R_ELIMINAR_USUARIO: &str = "&Eliminar usuario";
const R_USUARIOS: &str = "Usuarios del ser&vidor:";
const R_AGREGAR_GRUPO: &str = "Agregar g&rupo…";
const R_MODIFICAR_GRUPO: &str = "Modi&ficar grupo…";
const R_ELIMINAR_GRUPO: &str = "Elim&inar grupo";
const R_GRUPOS: &str = "Grupos &del servidor:";

/// Los rótulos con tecla de acceso de la sección.
pub const ROTULOS: &[&str] = &[
    R_ACTUALIZAR,
    R_AGREGAR_USUARIO,
    R_MODIFICAR_USUARIO,
    R_ELIMINAR_USUARIO,
    R_USUARIOS,
    R_AGREGAR_GRUPO,
    R_MODIFICAR_GRUPO,
    R_ELIMINAR_GRUPO,
    R_GRUPOS,
];

const ANCHOS_USUARIOS: [i32; 5] = [180, 80, 80, 260, 180];
const ANCHOS_GRUPOS: [i32; 3] = [180, 80, 520];

const LEYENDO: &str = "Leyendo usuarios y grupos…";
const TITULO_LISTA: &str = "No se pudieron obtener los usuarios y grupos";
pub const OCUPADO: &str = "Hay una operación de usuarios en curso.";

/// Lo que se puede pedir en la sección.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boton {
    Actualizar,
    Agregar(Clase),
    Modificar(Clase),
    Eliminar(Clase),
}

pub fn titulo(boton: Boton) -> &'static str {
    match boton {
        Boton::Actualizar => "Actualizar",
        Boton::Agregar(Clase::Usuario) => "Agregar usuario",
        Boton::Modificar(Clase::Usuario) => "Modificar usuario",
        Boton::Eliminar(Clase::Usuario) => "Eliminar usuario",
        Boton::Agregar(Clase::Grupo) => "Agregar grupo",
        Boton::Modificar(Clase::Grupo) => "Modificar grupo",
        Boton::Eliminar(Clase::Grupo) => "Eliminar grupo",
    }
}

/// Lo que dice el menú: con «…» lo que abre un formulario.
fn etiqueta(boton: Boton) -> &'static str {
    match boton {
        Boton::Agregar(Clase::Usuario) => "Agregar usuario…",
        Boton::Modificar(Clase::Usuario) => "Modificar usuario…",
        Boton::Agregar(Clase::Grupo) => "Agregar grupo…",
        Boton::Modificar(Clase::Grupo) => "Modificar grupo…",
        otro => titulo(otro),
    }
}

pub fn sin_eleccion(clase: Clase) -> &'static str {
    match clase {
        Clase::Usuario => "Seleccione un usuario de la lista",
        Clase::Grupo => "Seleccione un grupo de la lista",
    }
}

fn titulo_no_eliminado(clase: Clase) -> &'static str {
    match clase {
        Clase::Usuario => "No se pudo eliminar el usuario",
        Clase::Grupo => "No se pudo eliminar el grupo",
    }
}

/// Tras este error conviene volver a abrir el formulario con lo escrito:
/// es algo que se puede corregir ahí.
pub fn reabrir(error: &ErrorOperacion) -> bool {
    matches!(error, ErrorOperacion::Validacion(_) | ErrorOperacion::Fallo { .. })
}

/// Tras este error la lista puede haber cambiado: se llegó a pedir algo
/// al servidor.
pub fn releer(error: &ErrorOperacion) -> bool {
    matches!(error, ErrorOperacion::Fallo { .. } | ErrorOperacion::NoExiste(_) | ErrorOperacion::Remoto(_))
}

pub fn tipo_de(clase: Clase, modifica: bool) -> Tipo {
    match (clase, modifica) {
        (Clase::Usuario, false) => Tipo::UsuarioNuevo,
        (Clase::Usuario, true) => Tipo::UsuarioModificar,
        (Clase::Grupo, false) => Tipo::GrupoNuevo,
        (Clase::Grupo, true) => Tipo::GrupoModificar,
    }
}

/// La cuenta con la que se entró, si las cuentas que se ven son las del
/// servidor y no las de un contenedor.
pub fn conectado(usuario: &str, contenedor: Option<&str>) -> Option<String> {
    (contenedor.is_none() && !usuario.is_empty()).then(|| usuario.to_owned())
}

/// Un formulario abierto: con qué se abrió, para poder reabrirlo.
#[derive(Clone)]
struct Abierto {
    tipo: Tipo,
    inicial: Valores,
    disponibles: Vec<String>,
}

struct Usuarios {
    contexto: Contexto,
    panel: Panel,
    usuarios: ListCtrl,
    grupos: ListCtrl,
    cuentas: RefCell<Cuentas>,
    /// Hay una operación en curso: no se empieza otra.
    ocupado: Cell<bool>,
    /// Solo vale la respuesta del último pedido de las listas.
    vigencia: Vigencia,
    /// El contenedor (o ninguno) del que se pidió lo que se muestra.
    pedido_en: RefCell<Option<String>>,
}

/// Rehace una tabla. La fila elegida sigue elegida si sigue estando.
fn poner_tabla(lista: &ListCtrl, elegido: Option<String>, filas: &[Vec<String>]) {
    lista.delete_all_items();
    for (i, celdas) in filas.iter().enumerate() {
        lista.insert_item(i as i64, &celdas[0], None);
        for (columna, celda) in celdas.iter().enumerate().skip(1) {
            lista.set_item_text_by_column(i as i64, columna as i32, celda);
        }
    }
    if let Some(posicion) = elegido.and_then(|nombre| filas.iter().position(|celdas| celdas[0] == nombre)) {
        let estado = ListItemState::Selected | ListItemState::Focused;
        lista.set_item_state(posicion as i64, estado, estado);
        lista.ensure_visible(posicion as i64);
    }
}

impl Usuarios {
    fn anunciar(&self, texto: &str) {
        self.contexto.anunciador.anunciar(texto);
    }

    fn tabla(&self, clase: Clase) -> &ListCtrl {
        match clase {
            Clase::Usuario => &self.usuarios,
            Clase::Grupo => &self.grupos,
        }
    }

    /// El nombre de la fila elegida en la tabla de esa clase.
    fn elegido(&self, clase: Clase) -> Option<String> {
        let indice = usize::try_from(self.tabla(clase).get_first_selected_item()).ok()?;
        let cuentas = self.cuentas.borrow();
        match clase {
            Clase::Usuario => cuentas.usuarios.get(indice).map(|u| u.nombre.clone()),
            Clase::Grupo => cuentas.grupos.get(indice).map(|g| g.nombre.clone()),
        }
    }

    fn poner(&self, cuentas: Cuentas) {
        let (usuario, grupo) = (self.elegido(Clase::Usuario), self.elegido(Clase::Grupo));
        let filas: Vec<Vec<String>> = cuentas.usuarios.iter().map(|u| u.celdas().to_vec()).collect();
        poner_tabla(&self.usuarios, usuario, &filas);
        let filas: Vec<Vec<String>> = cuentas.grupos.iter().map(|g| g.celdas().to_vec()).collect();
        poner_tabla(&self.grupos, grupo, &filas);
        self.cuentas.replace(cuentas);
    }

    /// Lee las listas y las muestra. Al terminar anuncia `dicho`, o cuántos
    /// usuarios y grupos hay.
    fn cargar(self: &Rc<Self>, dicho: Option<String>) {
        let ficha = self.vigencia.renovar();
        if dicho.is_none() {
            self.anunciar(LEYENDO);
        }
        self.pedido_en.replace(self.contexto.sesion.resumen().contenedor);
        let yo = self.clone();
        self.contexto.sesion.operar(
            |conexion| operaciones::listar(conexion),
            move |resultado| {
                if !ficha.vigente() {
                    return;
                }
                match resultado {
                    Ok(cuentas) => {
                        let cantidad = texto_cantidad(cuentas.usuarios.len(), cuentas.grupos.len());
                        yo.poner(cuentas);
                        yo.anunciar(&dicho.unwrap_or(cantidad));
                    }
                    Err(error) => {
                        if let Some(dicho) = dicho {
                            yo.anunciar(&dicho);
                        }
                        yo.contexto.sesion.mostrar_fallo(TITULO_LISTA, &error);
                    }
                }
            },
        );
    }

    /// Muestra un error de una operación; si lo que se iba a tocar ya no
    /// está, vuelve a leer las listas.
    fn fallo(self: &Rc<Self>, titulo: &str, error: &ErrorOperacion) {
        self.contexto.sesion.mostrar_fallo(titulo, error);
        if releer(error) {
            self.cargar(None);
        }
    }

    fn agregar(self: &Rc<Self>, clase: Clase) {
        let disponibles = match clase {
            Clase::Usuario => self.cuentas.borrow().nombres_grupos(),
            Clase::Grupo => self.cuentas.borrow().nombres_usuarios(),
        };
        self.abrir(Abierto { tipo: tipo_de(clase, false), inicial: Valores::new(), disponibles }, None);
    }

    fn modificar(self: &Rc<Self>, clase: Clase) {
        let titulo = titulo(Boton::Modificar(clase));
        let Some(nombre) = self.elegido(clase) else {
            return dialogos::mensaje(&self.contexto.marco, titulo, sin_eleccion(clase));
        };
        self.ocupado.set(true);
        self.anunciar(&format!("{titulo}: leyendo…"));
        let yo = self.clone();
        self.contexto.sesion.operar(
            move |conexion| operaciones::inicial(conexion, clase, &nombre),
            move |resultado| {
                yo.ocupado.set(false);
                match resultado {
                    Ok(inicial) => yo.abrir(
                        Abierto {
                            tipo: tipo_de(clase, true),
                            inicial: inicial.valores,
                            disponibles: inicial.disponibles,
                        },
                        None,
                    ),
                    Err(error) => yo.fallo(titulo, &error),
                }
            },
        );
    }

    /// Muestra el formulario y, si se acepta, lo aplica. `previo` es lo que
    /// se había llenado, cuando se vuelve a abrir.
    fn abrir(self: &Rc<Self>, abierto: Abierto, previo: Option<&Solicitud>) {
        let solicitud = dialogos_cuentas::pedir(
            &self.contexto.marco,
            &self.contexto.anunciador,
            abierto.tipo,
            &abierto.inicial,
            &abierto.disponibles,
            previo,
        );
        if let Some(solicitud) = solicitud {
            self.aplicar(abierto, solicitud);
        }
    }

    fn aplicar(self: &Rc<Self>, abierto: Abierto, solicitud: Solicitud) {
        let titulo = abierto.tipo.formulario().titulo;
        self.ocupado.set(true);
        self.anunciar(&format!("{titulo}…"));
        let solicitud = Arc::new(solicitud);
        let enviada = solicitud.clone();
        let yo = self.clone();
        self.contexto.sesion.operar_como_root(
            move |conexion| operaciones::aplicar(conexion, &enviada),
            move |resultado| {
                yo.ocupado.set(false);
                match resultado {
                    // No se quiso o no se pudo elevar: el formulario sigue ahí.
                    None => yo.abrir(abierto, Some(&solicitud)),
                    Some(Ok(Fin::Hecho(mensaje))) => yo.cargar(Some(mensaje)),
                    Some(Ok(Fin::Parcial(mensaje))) => {
                        yo.cargar(Some(mensaje.clone()));
                        dialogos::error(&yo.contexto.marco, titulo, &mensaje);
                    }
                    Some(Err(error)) => {
                        yo.fallo(titulo, &error);
                        if reabrir(&error) {
                            yo.abrir(abierto, Some(&solicitud));
                        }
                    }
                }
            },
        );
    }

    fn eliminar(self: &Rc<Self>, clase: Clase) {
        let titulo = titulo(Boton::Eliminar(clase));
        let Some(nombre) = self.elegido(clase) else {
            return dialogos::mensaje(&self.contexto.marco, titulo, sin_eleccion(clase));
        };
        let resumen = self.contexto.sesion.resumen();
        let conectado = conectado(&resumen.usuario, resumen.contenedor.as_deref());
        self.ocupado.set(true);
        self.anunciar(&format!("{titulo}: leyendo…"));
        let yo = self.clone();
        let para_aviso = nombre.clone();
        self.contexto.sesion.operar(
            move |conexion| operaciones::aviso_eliminar(conexion, clase, &para_aviso, conectado.as_deref()),
            move |resultado| {
                yo.ocupado.set(false);
                let aviso = match resultado {
                    Ok(aviso) => aviso,
                    Err(error) => return yo.fallo(titulo_no_eliminado(clase), &error),
                };
                let marco = &yo.contexto.marco;
                let borrar_home = match clase {
                    Clase::Usuario => {
                        dialogos_cuentas::pedir_eliminar_usuario(marco, &aviso.mensaje, &aviso.home.unwrap_or_default())
                    }
                    Clase::Grupo => dialogos::confirmar(marco, titulo, &aviso.mensaje, "Eliminar").then_some(false),
                };
                let Some(borrar_home) = borrar_home else {
                    return;
                };
                yo.ocupado.set(true);
                yo.anunciar(&format!("{titulo}…"));
                let otro = yo.clone();
                yo.contexto.sesion.operar_como_root(
                    move |conexion| operaciones::eliminar(conexion, clase, &nombre, borrar_home),
                    move |resultado| {
                        otro.ocupado.set(false);
                        match resultado {
                            None => {}
                            Some(Ok(mensaje)) => otro.cargar(Some(mensaje)),
                            Some(Err(error)) => otro.fallo(titulo_no_eliminado(clase), &error),
                        }
                    },
                );
            },
        );
    }

    /// Lo pedido con un botón, una tecla o el menú «Acciones».
    fn pedir(self: &Rc<Self>, boton: Boton) {
        if self.ocupado.get() {
            return self.anunciar(OCUPADO);
        }
        match boton {
            Boton::Actualizar => self.cargar(None),
            Boton::Agregar(clase) => self.agregar(clase),
            Boton::Modificar(clase) => self.modificar(clase),
            Boton::Eliminar(clase) => self.eliminar(clase),
        }
    }
}

const BOTONES_USUARIOS: [(Boton, &str); 4] = [
    (Boton::Actualizar, R_ACTUALIZAR),
    (Boton::Agregar(Clase::Usuario), R_AGREGAR_USUARIO),
    (Boton::Modificar(Clase::Usuario), R_MODIFICAR_USUARIO),
    (Boton::Eliminar(Clase::Usuario), R_ELIMINAR_USUARIO),
];

const BOTONES_GRUPOS: [(Boton, &str); 3] = [
    (Boton::Agregar(Clase::Grupo), R_AGREGAR_GRUPO),
    (Boton::Modificar(Clase::Grupo), R_MODIFICAR_GRUPO),
    (Boton::Eliminar(Clase::Grupo), R_ELIMINAR_GRUPO),
];

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let mut botones = Vec::new();

    // Cada bloque: sus botones, el rótulo y la tabla. El rótulo se crea
    // justo antes que la tabla: de ahí sale su nombre.
    let mut bloque = |lista_botones: &[(Boton, &'static str)], rotulo: &str, columnas: &[&str], anchos: &[i32]| {
        let fila = estilo::fila_de_botones();
        for (boton, rotulo) in lista_botones {
            let control = Button::builder(&panel).with_label(rotulo).build();
            fila.add(&control, 0, SizerFlag::Right | SizerFlag::Bottom, estilo::SEPARACION);
            botones.push((*boton, control));
        }
        caja.add_sizer(&fila, 0, SizerFlag::Expand, 0);
        let rotulo = StaticText::builder(&panel).with_label(rotulo).build();
        let lista = ListCtrl::builder(&panel).with_style(ListCtrlStyle::Report | ListCtrlStyle::SingleSel).build();
        for (i, (titulo, ancho)) in columnas.iter().zip(anchos).enumerate() {
            lista.insert_column(i as i64, titulo, ListColumnFormat::Left, *ancho);
        }
        caja.add(&rotulo, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
        caja.add(&lista, 1, SizerFlag::Expand | SizerFlag::Bottom, estilo::MARGEN);
        lista
    };
    let usuarios = bloque(&BOTONES_USUARIOS, R_USUARIOS, &COLUMNAS_USUARIOS, &ANCHOS_USUARIOS);
    let grupos = bloque(&BOTONES_GRUPOS, R_GRUPOS, &COLUMNAS_GRUPOS, &ANCHOS_GRUPOS);
    panel.set_sizer(caja, true);

    let seccion = Rc::new(Usuarios {
        contexto: contexto.clone(),
        panel,
        usuarios,
        grupos,
        cuentas: RefCell::default(),
        ocupado: Cell::new(false),
        vigencia: Vigencia::default(),
        pedido_en: RefCell::default(),
    });

    for (boton, control) in botones {
        let s = seccion.clone();
        control.on_click(move |_| s.pedir(boton));
    }
    // En las tablas, Intro (o doble clic) modifica y Supr elimina.
    for clase in [Clase::Usuario, Clase::Grupo] {
        let tabla = seccion.tabla(clase);
        let s = seccion.clone();
        tabla.on_item_activated(move |_| s.pedir(Boton::Modificar(clase)));
        let s = seccion.clone();
        teclas::al_pulsar(tabla, move |tecla| {
            let es_supr = tecla.codigo == WXK_DELETE && !tecla.control && !tecla.alt;
            if es_supr {
                s.pedir(Boton::Eliminar(clase));
            }
            es_supr
        });
    }
    // Al entrar o salir de un contenedor las cuentas son las de otra máquina.
    let s = seccion.clone();
    contexto.sesion.al_cambiar(move || {
        let resumen = s.contexto.sesion.resumen();
        if resumen.activa && resumen.contenedor != *s.pedido_en.borrow() && s.panel.is_shown() {
            s.cargar(None);
        }
    });

    let accion = |boton: Boton, atajo: Option<&'static str>| {
        let s = seccion.clone();
        // Las atiende la tabla de esa clase.
        let tecla_local = match boton {
            Boton::Modificar(_) => Some("Intro"),
            Boton::Eliminar(_) => Some("Supr"),
            _ => None,
        };
        Accion { etiqueta: etiqueta(boton), atajo, tecla_local, inicia_grupo: boton == Boton::Agregar(Clase::Grupo), ejecutar: Rc::new(move || s.pedir(boton)) }
    };
    let acciones = BOTONES_USUARIOS
        .iter()
        .chain(&BOTONES_GRUPOS)
        .map(|(boton, _)| accion(*boton, (*boton == Boton::Actualizar).then_some("F5")))
        .collect();

    let s = seccion.clone();
    let al_mostrar: Rc<dyn Fn()> = Rc::new(move || s.cargar(None));

    SeccionCreada {
        panel,
        acciones,
        foco: Rc::new(usuarios),
        rotulos: ROTULOS.to_vec(),
        otras_teclas: &[],
        al_mostrar: Some(al_mostrar),
        puede_salir: None,
        enfocar: None,
        pruebas: pruebas(&seccion),
    }
}

/// Unas cuentas de ejemplo, para la autoprueba.
fn cuentas_de_ejemplo() -> Cuentas {
    Cuentas {
        usuarios: nucleo::usuarios::leer_usuarios(
            "root:x:0:0:root:/root:/bin/bash\nana:x:1500:100:Ana:/home/ana:/bin/bash\n",
        ),
        grupos: nucleo::usuarios::leer_grupos("root:x:0:\nusers:x:100:\nsudo:x:27:ana\n"),
    }
}

/// Los pasos de la autoprueba, que corre sin conexión.
fn pruebas(seccion: &Rc<Usuarios>) -> Vec<Prueba> {
    let s = seccion.clone();
    let tablas: Prueba = Box::new(move || {
        if s.usuarios.get_item_count() != 0 || s.grupos.get_item_count() != 0 {
            return Err("sin conexión las tablas de usuarios y grupos no quedaron vacías".into());
        }
        let cuentas = cuentas_de_ejemplo();
        s.poner(cuentas.clone());
        for (i, usuario) in cuentas.usuarios.iter().enumerate() {
            for (columna, celda) in usuario.celdas().iter().enumerate() {
                let puesto = s.usuarios.get_item_text(i as i64, columna as i32);
                if puesto != *celda {
                    return Err(format!("la celda {columna} de {} dice «{puesto}» y no «{celda}»", usuario.nombre));
                }
            }
        }
        if s.grupos.get_item_text(2, 2) != "ana" {
            return Err("la tabla de grupos no muestra los miembros".into());
        }
        // Sin fila elegida, modificar y eliminar piden elegir una.
        dialogos::anotados();
        s.pedir(Boton::Modificar(Clase::Usuario));
        s.pedir(Boton::Eliminar(Clase::Grupo));
        let esperado = vec![
            ("Modificar usuario".to_owned(), sin_eleccion(Clase::Usuario).to_owned()),
            ("Eliminar grupo".to_owned(), sin_eleccion(Clase::Grupo).to_owned()),
        ];
        let anotados = dialogos::anotados();
        if anotados != esperado {
            return Err(format!("sin elegir fila no se pidió elegir una: {anotados:?}"));
        }
        // «Agregar» abre el formulario; mientras hay una operación, se dice.
        s.pedir(Boton::Agregar(Clase::Usuario));
        if dialogos::anotados() != vec![("Agregar usuario".to_owned(), String::new())] {
            return Err("«Agregar usuario» no abrió su formulario".into());
        }
        s.ocupado.set(true);
        s.pedir(Boton::Agregar(Clase::Grupo));
        s.ocupado.set(false);
        if !dialogos::anotados().is_empty() || s.contexto.anunciador.ultimo() != OCUPADO {
            return Err("con una operación en curso se pudo empezar otra".into());
        }
        s.poner(Cuentas::default());
        Ok(true)
    });
    vec![tablas]
}
