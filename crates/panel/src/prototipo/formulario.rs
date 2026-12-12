//! Sección «Formulario»: ensaya los controles de los formularios.
//!
//! Cada control va precedido por su rótulo, con una tecla de acceso, creado
//! justo antes que él: así el lector de pantalla lo anuncia con su etiqueta
//! y su tipo en los tres sistemas.

use std::rc::Rc;

use wxdragon::prelude::*;

use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};
use crate::{dialogos, estilo};

/// Lo que hay en el formulario en un momento dado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Valores {
    pub nombre: String,
    pub clave: String,
    pub shell: String,
    pub grupo: String,
    pub crear_carpeta: bool,
    pub tipo: String,
    pub dias: i32,
    pub comentario: String,
    pub pestana_a: String,
    pub pestana_b: String,
}

/// El primer error que impide aceptar el formulario.
pub fn validar(valores: &Valores) -> Result<(), &'static str> {
    if valores.nombre.trim().is_empty() {
        return Err("Falta el nombre");
    }
    Ok(())
}

/// Los valores como texto, uno por línea. La contraseña nunca se muestra.
pub fn resumen(valores: &Valores) -> String {
    let o_vacio = |texto: &str| {
        if texto.is_empty() {
            "(vacío)".to_string()
        } else {
            texto.to_string()
        }
    };
    format!(
        "Nombre: {}\nContraseña: {} caracteres\nShell: {}\nGrupo principal: {}\n\
         Crear carpeta personal: {}\nTipo de cuenta: {}\nDías de validez: {}\n\
         Comentario: {}\nGeneral: {}\nAvanzado: {}",
        valores.nombre,
        valores.clave.chars().count(),
        valores.shell,
        o_vacio(&valores.grupo),
        if valores.crear_carpeta { "sí" } else { "no" },
        valores.tipo,
        valores.dias,
        o_vacio(&valores.comentario),
        o_vacio(&valores.pestana_a),
        o_vacio(&valores.pestana_b)
    )
}

const TIPOS: [&str; 3] = ["Usuario normal", "Cuenta de sistema", "Solo correo"];

const R_NOMBRE: &str = "&Nombre:";
const R_CLAVE: &str = "Con&traseña:";
const R_SHELL: &str = "S&hell:";
const R_GRUPO: &str = "&Grupo principal:";
const R_DIAS: &str = "&Días de validez:";
const R_COMENTARIO: &str = "Co&mentario:";
const R_CARPETA: &str = "Crear carpeta &personal";
const R_DESCRIPCION: &str = "D&escripción:";
const R_EXTRA: &str = "Opciones e&xtra:";
const R_VALIDAR: &str = "&Validar";
const R_ELEVAR: &str = "Solicitar e&levación de privilegios…";

/// Todos los rótulos con tecla de acceso de la sección.
pub const ROTULOS: &[&str] = &[
    R_NOMBRE,
    R_CLAVE,
    R_SHELL,
    R_GRUPO,
    R_DIAS,
    R_COMENTARIO,
    R_CARPETA,
    R_DESCRIPCION,
    R_EXTRA,
    R_VALIDAR,
    R_ELEVAR,
];

/// Agrega a la rejilla un rótulo y el control que nombra.
///
/// El rótulo se crea primero: los tres sistemas toman el nombre accesible de
/// un control del texto que se creó justo antes que él, y la tecla de acceso
/// del rótulo lleva al control que le sigue.
fn fila<C: WxWidget>(
    rejilla: &FlexGridSizer,
    padre: &Panel,
    rotulo: &str,
    crear: impl FnOnce() -> C,
) -> C {
    let etiqueta = StaticText::builder(padre).with_label(rotulo).build();
    let control = crear();
    rejilla.add(&etiqueta, 0, SizerFlag::AlignCenterVertical, 0);
    rejilla.add(&control, 1, SizerFlag::Expand, 0);
    control
}

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let rejilla = FlexGridSizer::builder(0, 2)
        .with_vgap(estilo::SEPARACION)
        .with_hgap(estilo::SEPARACION)
        .build();
    rejilla.add_growable_col(1, 1);

    // El orden de creación es el orden de tabulación.
    let nombre = fila(&rejilla, &panel, R_NOMBRE, || {
        TextCtrl::builder(&panel).build()
    });
    let clave = fila(&rejilla, &panel, R_CLAVE, || {
        TextCtrl::builder(&panel)
            .with_style(TextCtrlStyle::Password)
            .build()
    });
    let shell = fila(&rejilla, &panel, R_SHELL, || {
        Choice::builder(&panel).build()
    });
    for opcion in ["/bin/bash", "/bin/sh", "/usr/sbin/nologin"] {
        shell.append(opcion);
    }
    shell.set_selection(0);
    let grupo = fila(&rejilla, &panel, R_GRUPO, || {
        ComboBox::builder(&panel)
            .with_string_choices(&["users", "www-data", "sudo"])
            .build()
    });
    let dias = fila(&rejilla, &panel, R_DIAS, || {
        SpinCtrl::builder(&panel)
            .with_range(0, 3650)
            .with_initial_value(30)
            .build()
    });
    let comentario = fila(&rejilla, &panel, R_COMENTARIO, || {
        TextCtrl::builder(&panel)
            .with_style(TextCtrlStyle::MultiLine)
            .with_size(Size::new(-1, 70))
            .build()
    });
    caja.add_sizer(
        &rejilla,
        0,
        SizerFlag::Expand | SizerFlag::Bottom,
        estilo::SEPARACION,
    );

    let crear_carpeta = CheckBox::builder(&panel)
        .with_label(R_CARPETA)
        .with_value(true)
        .build();
    caja.add(&crear_carpeta, 0, SizerFlag::Bottom, estilo::SEPARACION);

    // Un grupo con título: el lector de pantalla dice a qué pertenece cada
    // opción.
    let grupo_tipo =
        StaticBoxSizerBuilder::new_with_label(Orientation::Horizontal, &panel, "Tipo de cuenta")
            .build();
    // Las opciones son hijas del recuadro, como pide wxWidgets.
    let caja_tipo = grupo_tipo
        .get_static_box()
        .expect("el grupo tiene su recuadro");
    let mut tipos = Vec::new();
    for (i, texto) in TIPOS.iter().enumerate() {
        let mut constructor = RadioButton::builder(&caja_tipo).with_label(texto);
        if i == 0 {
            constructor = constructor.with_style(RadioButtonStyle::GroupStart);
        }
        let opcion = constructor.build();
        grupo_tipo.add(&opcion, 0, SizerFlag::All, estilo::SEPARACION / 2);
        tipos.push(opcion);
    }
    tipos[0].set_value(true);
    caja.add_sizer(
        &grupo_tipo,
        0,
        SizerFlag::Expand | SizerFlag::Bottom,
        estilo::SEPARACION,
    );

    // Pestañas, como las de la configuración del correo.
    let pestanas = Notebook::builder(&panel).build();
    // No tiene rótulo a la vista: el nombre se le da al lector directamente.
    pestanas.set_accessibility_label("Opciones");
    let mut campos_pestana = Vec::new();
    for (titulo, rotulo) in [("General", R_DESCRIPCION), ("Avanzado", R_EXTRA)] {
        let pagina = Panel::builder(&pestanas).build();
        let caja_pagina = BoxSizer::builder(Orientation::Horizontal).build();
        let etiqueta = StaticText::builder(&pagina).with_label(rotulo).build();
        let campo = TextCtrl::builder(&pagina).build();
        caja_pagina.add(
            &etiqueta,
            0,
            SizerFlag::AlignCenterVertical | SizerFlag::All,
            estilo::SEPARACION,
        );
        caja_pagina.add(
            &campo,
            1,
            SizerFlag::AlignCenterVertical | SizerFlag::All,
            estilo::SEPARACION,
        );
        pagina.set_sizer(caja_pagina, true);
        pestanas.add_page(&pagina, titulo, campos_pestana.is_empty(), None);
        campos_pestana.push(campo);
    }
    caja.add(
        &pestanas,
        0,
        SizerFlag::Expand | SizerFlag::Bottom,
        estilo::SEPARACION,
    );

    let fila_botones = BoxSizer::builder(Orientation::Horizontal).build();
    let validar_boton = Button::builder(&panel).with_label(R_VALIDAR).build();
    let elevar_boton = Button::builder(&panel).with_label(R_ELEVAR).build();
    fila_botones.add(&validar_boton, 0, SizerFlag::Right, estilo::SEPARACION);
    fila_botones.add(&elevar_boton, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&fila_botones, 0, SizerFlag::empty(), 0);
    panel.set_sizer(caja, true);

    let leer = {
        let campos_pestana = campos_pestana.clone();
        move || Valores {
            nombre: nombre.get_value(),
            clave: clave.get_value(),
            shell: shell.get_string_selection().unwrap_or_default(),
            grupo: grupo.get_value(),
            crear_carpeta: crear_carpeta.is_checked(),
            tipo: tipos
                .iter()
                .position(|opcion| opcion.get_value())
                .map(|i| TIPOS[i].to_string())
                .unwrap_or_default(),
            dias: dias.value(),
            comentario: comentario.get_value(),
            pestana_a: campos_pestana[0].get_value(),
            pestana_b: campos_pestana[1].get_value(),
        }
    };

    let ctx = contexto.clone();
    let al_validar: Rc<dyn Fn()> = Rc::new(move || {
        let valores = leer();
        match validar(&valores) {
            Err(motivo) => {
                // El foco va al campo culpable y el motivo se dice sin
                // abrir un diálogo.
                nombre.set_focus();
                ctx.anunciador.anunciar_urgente(motivo);
            }
            Ok(()) => dialogos::mensaje(&ctx.marco, "Formulario", &resumen(&valores)),
        }
    });
    let f = al_validar.clone();
    validar_boton.on_click(move |_| f());

    // El pedido de contraseña que usará la elevación con sudo.
    let ctx = contexto.clone();
    let al_elevar: Rc<dyn Fn()> = Rc::new(move || {
        match dialogos::pedir_clave(
            &ctx.marco,
            "Elevación de privilegios",
            "Contraseña de sudo:",
        ) {
            Some(clave) if !clave.is_empty() => ctx
                .anunciador
                .anunciar("Privilegios de administrador obtenidos"),
            Some(_) => ctx.anunciador.anunciar_urgente("La contraseña está vacía"),
            None => {}
        }
        elevar_boton.set_focus();
    });
    let f = al_elevar.clone();
    elevar_boton.on_click(move |_| f());

    // Autoprueba: cada control tiene su rótulo justo antes, que es de
    // donde los tres sistemas sacan el nombre que dice el lector.
    let rotulados: Vec<(&str, Option<Window>)> = vec![
        (R_NOMBRE, nombre.get_prev_sibling()),
        (R_CLAVE, clave.get_prev_sibling()),
        (R_SHELL, shell.get_prev_sibling()),
        (R_GRUPO, grupo.get_prev_sibling()),
        (R_DIAS, dias.get_prev_sibling()),
        (R_COMENTARIO, comentario.get_prev_sibling()),
        (R_DESCRIPCION, campos_pestana[0].get_prev_sibling()),
        (R_EXTRA, campos_pestana[1].get_prev_sibling()),
    ];

    // Sin nombre el foco vuelve al campo y se avisa.
    let f = al_validar.clone();
    let anunciador = contexto.anunciador.clone();
    let prueba: Prueba = Box::new(move || {
        for (rotulo, anterior) in &rotulados {
            let hallado = anterior
                .as_ref()
                .and_then(|v| v.get_label())
                .unwrap_or_default();
            if hallado != *rotulo {
                return Err(format!(
                    "el control de «{rotulo}» tiene delante «{hallado}»"
                ));
            }
        }
        nombre.set_value("");
        f();
        let estado = anunciador.ultimo();
        if estado != "Falta el nombre" {
            return Err(format!("validar sin nombre anunció «{estado}»"));
        }
        nombre.set_value("ana");
        dialogos::anotados();
        f();
        match dialogos::anotados().as_slice() {
            [(titulo, texto)] if titulo == "Formulario" && texto.starts_with("Nombre: ana\n") => {
                Ok(true)
            }
            otros => Err(format!(
                "validar con nombre no mostró el resumen: {otros:?}"
            )),
        }
    });

    SeccionCreada {
        panel,
        acciones: vec![
            Accion {
                etiqueta: R_VALIDAR,
                atajo: Some("Ctrl+Enter"),
                tecla_local: None,
                ejecutar: al_validar,
            },
            Accion {
                etiqueta: R_ELEVAR,
                atajo: Some("Ctrl+L"),
                tecla_local: None,
                ejecutar: al_elevar,
            },
        ],
        foco: Rc::new(nombre),
        rotulos: ROTULOS.to_vec(),
        al_mostrar: None,
        pruebas: vec![prueba],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valores() -> Valores {
        Valores {
            nombre: "ana".into(),
            clave: "secreta".into(),
            shell: "/bin/bash".into(),
            grupo: "www-data".into(),
            crear_carpeta: true,
            tipo: "Usuario normal".into(),
            dias: 30,
            comentario: "línea 1\nlínea 2".into(),
            pestana_a: "uno".into(),
            pestana_b: "".into(),
        }
    }

    #[test]
    fn sin_nombre_no_valida() {
        let mut v = valores();
        v.nombre = "   ".into();
        assert_eq!(validar(&v), Err("Falta el nombre"));
    }

    #[test]
    fn con_nombre_valida() {
        assert_eq!(validar(&valores()), Ok(()));
    }

    #[test]
    fn el_resumen_no_muestra_la_clave() {
        let texto = resumen(&valores());
        assert!(!texto.contains("secreta"));
        assert_eq!(
            texto,
            "Nombre: ana\nContraseña: 7 caracteres\nShell: /bin/bash\nGrupo principal: www-data\n\
             Crear carpeta personal: sí\nTipo de cuenta: Usuario normal\nDías de validez: 30\n\
             Comentario: línea 1\nlínea 2\nGeneral: uno\nAvanzado: (vacío)"
        );
    }
}
