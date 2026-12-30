//! Sección «Conexión»: a qué servidor se está conectado, con qué usuario
//! y con qué privilegios, y desde dónde pedir root o desconectarse.

use std::rc::Rc;

use wxdragon::prelude::*;

use crate::{estilo, seccion_contenedores};
use crate::sesion::{Resumen, puede_elevar, texto_destino};
use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};

pub const NOMBRE: &str = "Conexión";

const R_ESTADO: &str = "Es&tado de la conexión:";
const R_ELEVAR: &str = "Solicitar e&levación de privilegios";
const R_DESCONECTAR: &str = "&Desconectar";
const R_SALIR: &str = "Sal&ir del contenedor";

const PRIMERA_VEZ: &str = "\nEs la primera conexión con este servidor. Compruebe que la huella sea la que indica quien lo administra.";

/// Los rótulos con tecla de acceso de la sección.
pub const ROTULOS: &[&str] = &[R_ESTADO, R_ELEVAR, R_SALIR, R_DESCONECTAR];

/// Lo que dice el cuadro de estado.
pub fn texto(resumen: &Resumen) -> String {
    let descripcion = resumen.descripcion.as_deref().unwrap_or_default();
    let destino = texto_destino(
        descripcion,
        resumen.contenedor.as_deref(),
        resumen.contenedor_perdido,
        resumen.activa,
    );
    let privilegios = if resumen.root {
        "root"
    } else {
        "usuario normal"
    };
    let mut texto = format!(
        "{destino}\nUsuario remoto: {}\nPrivilegios: {privilegios}",
        resumen.usuario
    );
    if let Some(huella) = &resumen.huella {
        texto.push_str(&format!("\nHuella del servidor: {huella}"));
        if resumen.primera_vez {
            texto.push_str(PRIMERA_VEZ);
        }
    }
    texto
}

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();

    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let elevar = Button::builder(&panel).with_label(R_ELEVAR).build();
    let salir = Button::builder(&panel).with_label(R_SALIR).build();
    let desconectar = Button::builder(&panel).with_label(R_DESCONECTAR).build();
    fila.add(&elevar, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&salir, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&desconectar, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&fila, 0, SizerFlag::Bottom, estilo::SEPARACION);

    // El rótulo se crea justo antes que el cuadro: de ahí sale su nombre.
    let rotulo = StaticText::builder(&panel).with_label(R_ESTADO).build();
    let estado = TextCtrl::builder(&panel)
        .with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly)
        .with_size(Size::new(-1, 150))
        .build();
    caja.add(&rotulo, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
    caja.add(
        &estado,
        0,
        SizerFlag::Expand | SizerFlag::Bottom,
        estilo::SEPARACION,
    );

    panel.set_sizer(caja, true);

    let sesion = contexto.sesion.clone();
    let poner_al_dia: Rc<dyn Fn()> = Rc::new(move || {
        let resumen = sesion.resumen();
        let nuevo = texto(&resumen);
        // Solo se toca si cambió: reescribirlo mueve el cursor del lector.
        if estado.get_value() != nuevo {
            estado.set_value(&nuevo);
            estado.set_insertion_point(0);
        }
        elevar.enable(puede_elevar(
            resumen.activa,
            resumen.root,
            resumen.contenedor.is_some(),
        ));
        // Un botón deshabilitado no puede quedarse con el foco.
        if resumen.contenedor.is_none() && salir.has_focus() {
            estado.set_focus();
        }
        salir.enable(resumen.contenedor.is_some());
    });
    poner_al_dia();
    let f = poner_al_dia.clone();
    contexto.sesion.al_cambiar(move || f());

    let sesion = contexto.sesion.clone();
    let al_elevar: Rc<dyn Fn()> = Rc::new(move || sesion.solicitar_elevacion());
    let f = al_elevar.clone();
    elevar.on_click(move |_| f());
    let para_salir = contexto.clone();
    let al_salir: Rc<dyn Fn()> = Rc::new(move || seccion_contenedores::salir_del_contenedor(&para_salir));
    let f = al_salir.clone();
    salir.on_click(move |_| f());
    let sesion = contexto.sesion.clone();
    let al_desconectar: Rc<dyn Fn()> = Rc::new(move || sesion.desconectar());
    let f = al_desconectar.clone();
    desconectar.on_click(move |_| f());

    let pruebas: Vec<Prueba> = Vec::new();
    SeccionCreada {
        panel,
        // Las dos acciones tienen su atajo en el menú «Conexión».
        acciones: vec![
            Accion {
                etiqueta: "Solicitar elevación de privilegios",
                atajo: None,
                tecla_local: None,
                inicia_grupo: false,
                ejecutar: al_elevar,
            },
            Accion {
                etiqueta: "Salir del contenedor",
                atajo: None,
                tecla_local: None,
                inicia_grupo: false,
                ejecutar: al_salir,
            },
            Accion {
                etiqueta: "Desconectar",
                atajo: None,
                tecla_local: None,
                inicia_grupo: false,
                ejecutar: al_desconectar,
            },
        ],
        foco: Rc::new(estado),
        rotulos: ROTULOS.to_vec(),
        otras_teclas: &[],
        al_mostrar: Some(poner_al_dia),
        puede_salir: None,
        enfocar: None,
        pruebas,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resumen() -> Resumen {
        Resumen {
            descripcion: Some("ana@srv".into()),
            usuario: "ana".into(),
            activa: true,
            root: false,
            contenedor: None,
            contenedor_perdido: false,
            huella: None,
            primera_vez: false,
        }
    }

    #[test]
    fn dice_a_quien_se_esta_conectado_el_usuario_y_los_privilegios() {
        assert_eq!(
            texto(&resumen()),
            "Conectado a ana@srv.\nUsuario remoto: ana\nPrivilegios: usuario normal"
        );
        let elevada = Resumen {
            root: true,
            ..resumen()
        };
        assert_eq!(
            texto(&elevada),
            "Conectado a ana@srv.\nUsuario remoto: ana\nPrivilegios: root"
        );
    }

    #[test]
    fn muestra_la_huella_y_avisa_la_primera_vez() {
        let conocida = Resumen { huella: Some("SHA256:abc".into()), ..resumen() };
        assert!(texto(&conocida).ends_with("\nHuella del servidor: SHA256:abc"));
        let nueva = Resumen { primera_vez: true, ..conocida };
        assert!(texto(&nueva).contains("\nHuella del servidor: SHA256:abc\nEs la primera conexión con este servidor."));
    }

    #[test]
    fn dice_cuando_se_trabaja_dentro_de_un_contenedor_o_se_perdio_la_conexion() {
        let dentro = Resumen {
            contenedor: Some("web".into()),
            root: true,
            ..resumen()
        };
        assert!(texto(&dentro).starts_with(
            "Conectado a ana@srv. Las acciones se ejecutan dentro del contenedor web.\n"
        ));
        let perdida = Resumen {
            activa: false,
            ..resumen()
        };
        assert!(texto(&perdida).starts_with("Se perdió la conexión con el servidor."));
    }

    #[test]
    fn las_teclas_de_acceso_no_chocan_con_las_de_la_ventana() {
        let todos: Vec<&str> = crate::ventana::ROTULOS_PROGRAMA
            .iter()
            .chain(ROTULOS)
            .copied()
            .collect();
        assert_eq!(crate::ventana::teclas_repetidas(&todos), Vec::<char>::new());
    }
}
