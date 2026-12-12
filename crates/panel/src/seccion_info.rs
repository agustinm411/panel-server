//! Sección «Información del sistema»: qué máquina es, cuánto lleva
//! encendida y cómo están el procesador, la memoria y el disco.

use std::cell::RefCell;
use std::rc::Rc;

use nucleo::servidor::Bloque;
use remoto::operaciones::servidor::info;
use wxdragon::prelude::*;

use crate::dialogos;
use crate::estilo;
use crate::hilo::Vigencia;
use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};

pub const NOMBRE: &str = "Información del sistema";

const R_INFORMACION: &str = "&Información del sistema:";
const R_ACTUALIZAR: &str = "Act&ualizar";

/// Los rótulos con tecla de acceso de la sección.
pub const ROTULOS: &[&str] = &[R_INFORMACION, R_ACTUALIZAR];

const OBTENIENDO: &str = "Obteniendo la información del sistema…";
const ACTUALIZADA: &str = "Información del sistema actualizada.";
const TITULO_ERROR: &str = "No se pudo obtener la información del sistema";

/// Lo que dice el cuadro: el aviso del contenedor, si hay, y los datos.
pub fn texto_mostrado(aviso: Option<&str>, bloques: &[Bloque]) -> String {
    let datos = nucleo::servidor::texto(bloques);
    match aviso {
        Some(aviso) => format!("{aviso}\n\n{datos}"),
        None => datos,
    }
}

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();

    // El rótulo se crea justo antes que el cuadro: de ahí sale su nombre.
    let rotulo = StaticText::builder(&panel).with_label(R_INFORMACION).build();
    let cuadro = TextCtrl::builder(&panel).with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly).build();
    let actualizar = Button::builder(&panel).with_label(R_ACTUALIZAR).build();
    caja.add(&rotulo, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
    caja.add(&cuadro, 1, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
    caja.add(&actualizar, 0, SizerFlag::empty(), 0);
    panel.set_sizer(caja, true);

    let vigencia = Vigencia::default();
    // El contenedor (o ninguno) del que se pidió lo que se muestra.
    let pedido_en: Rc<RefCell<Option<String>>> = Rc::default();

    let sesion = contexto.sesion.clone();
    let anunciador = contexto.anunciador.clone();
    let en = pedido_en.clone();
    let pedir: Rc<dyn Fn()> = Rc::new(move || {
        let ficha = vigencia.renovar();
        anunciador.anunciar(OBTENIENDO);
        // Un botón deshabilitado no puede quedarse con el foco.
        if actualizar.has_focus() {
            cuadro.set_focus();
        }
        actualizar.enable(false);
        en.replace(sesion.resumen().contenedor);
        let anunciador = anunciador.clone();
        let sesion_vuelta = sesion.clone();
        sesion.operar(
            |conexion| info(conexion),
            move |resultado| {
                // Solo vale la respuesta del último pedido.
                if !ficha.vigente() {
                    return;
                }
                actualizar.enable(true);
                match resultado {
                    Ok(informe) => {
                        let nuevo = texto_mostrado(informe.aviso.as_deref(), &informe.bloques);
                        // Solo se toca si cambió: reescribirlo mueve el cursor del lector.
                        if cuadro.get_value() != nuevo {
                            cuadro.set_value(&nuevo);
                            cuadro.set_insertion_point(0);
                        }
                        anunciador.anunciar(ACTUALIZADA);
                    }
                    Err(error) => {
                        // Lo que había ya no se sabe si vale.
                        cuadro.set_value("");
                        sesion_vuelta.mostrar_fallo(TITULO_ERROR, &error);
                    }
                }
            },
        );
    });

    // Al entrar o salir de un contenedor lo mostrado es de otra máquina.
    let sesion = contexto.sesion.clone();
    let f = pedir.clone();
    contexto.sesion.al_cambiar(move || {
        let resumen = sesion.resumen();
        if resumen.activa && resumen.contenedor != *pedido_en.borrow() && panel.is_shown() {
            f();
        }
    });

    let f = pedir.clone();
    actualizar.on_click(move |_| f());

    let f = pedir.clone();
    let sin_conexion: Prueba = Box::new(move || {
        cuadro.set_value("datos viejos");
        dialogos::anotados();
        f();
        let anotados = dialogos::anotados();
        let esperado = vec![(TITULO_ERROR.to_owned(), "No hay una sesión SSH activa".to_owned())];
        if anotados != esperado {
            return Err(format!("sin conexión, «Actualizar» no dijo el error esperado: {anotados:?}"));
        }
        if !actualizar.is_enabled() {
            return Err("después del error, «Actualizar» quedó deshabilitado".into());
        }
        if !cuadro.get_value().is_empty() {
            return Err("después del error quedaron datos viejos en el cuadro".into());
        }
        Ok(true)
    });

    SeccionCreada {
        panel,
        acciones: vec![Accion { etiqueta: "Actualizar", atajo: Some("F5"), tecla_local: None, ejecutar: pedir.clone() }],
        foco: Rc::new(cuadro),
        rotulos: ROTULOS.to_vec(),
        al_mostrar: Some(pedir),
        puede_salir: None,
        enfocar: None,
        pruebas: vec![sin_conexion],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bloques() -> Vec<Bloque> {
        nucleo::servidor::secciones(&nucleo::servidor::interpretar("==SISTEMA==\nhostname=web1\n"))
    }

    #[test]
    fn muestra_los_datos_tal_como_los_da_el_nucleo() {
        assert_eq!(texto_mostrado(None, &bloques()), nucleo::servidor::texto(&bloques()));
    }

    #[test]
    fn el_aviso_del_contenedor_va_primero_y_separado() {
        let texto = texto_mostrado(Some("Está dentro del contenedor web."), &bloques());
        assert_eq!(texto, format!("Está dentro del contenedor web.\n\n{}", nucleo::servidor::texto(&bloques())));
    }

    #[test]
    fn las_teclas_de_acceso_no_chocan_con_las_de_la_ventana() {
        let todos: Vec<&str> = crate::ventana::ROTULOS_PROGRAMA.iter().chain(ROTULOS).copied().collect();
        assert_eq!(crate::ventana::teclas_repetidas(&todos), Vec::<char>::new());
    }
}
