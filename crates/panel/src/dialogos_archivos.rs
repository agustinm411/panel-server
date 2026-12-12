//! Los diálogos del administrador de archivos: cambiar permisos y cambiar
//! propietario.

use nucleo::archivos::texto_modo;
use wxdragon::prelude::*;

use crate::{dialogos, estilo, hilo};

#[cfg(test)]
mod tests;

pub const TITULO_PERMISOS: &str = "Cambiar permisos";
pub const TITULO_PROPIETARIO: &str = "Cambiar propietario";

/// Cada casilla del diálogo de permisos, con su bit. El rótulo nombra al
/// grupo: el lector de pantalla dice cada casilla por separado.
pub const BITS: [(u32, &str); 12] = [
    (0o400, "Propietario: &lectura"),
    (0o200, "Propietario: &escritura"),
    (0o100, "Propietario: e&jecución"),
    (0o040, "Grupo: lect&ura"),
    (0o020, "Grupo: escri&tura"),
    (0o010, "Grupo: ejecuc&ión"),
    (0o004, "Otros: lectu&ra"),
    (0o002, "Otros: e&scritura"),
    (0o001, "Otros: ejecució&n"),
    (0o4000, "SetUI&D (ejecutar como el propietario)"),
    (0o2000, "Set&GID (ejecutar como el grupo)"),
    (0o1000, "&Bit pegajoso (solo el dueño borra)"),
];

pub const R_RECURSIVO: &str = "&Aplicar también al contenido de las carpetas";
pub const R_MODO: &str = "&Modo resultante:";
pub const R_PROPIETARIO: &str = "&Propietario:";
pub const R_GRUPO: &str = "&Grupo:";

/// Qué casillas van marcadas para ese modo.
pub fn marcadas_de(modo: u32) -> [bool; 12] {
    BITS.map(|(bit, _)| modo & bit != 0)
}

/// El modo que forman las casillas marcadas.
pub fn modo_de(marcadas: &[bool; 12]) -> u32 {
    BITS.iter().zip(marcadas).filter(|(_, si)| **si).map(|((bit, _), _)| bit).sum()
}

/// El modo como lo recibe `chmod`.
pub fn octal(modo: u32) -> String {
    format!("{:04o}", modo & 0o7777)
}

/// Lo que encabeza el diálogo de permisos.
pub fn texto_permisos(descripcion: &str, modo: u32) -> String {
    format!("{descripcion}\nModo actual: {}", texto_modo(modo))
}

/// El propietario y el grupo escritos, sin espacios de más. Hace falta al
/// menos uno.
pub fn validar_propietario(usuario: &str, grupo: &str) -> Result<(String, String), &'static str> {
    match (usuario.trim(), grupo.trim()) {
        ("", "") => Err("Indique un propietario, un grupo, o ambos"),
        (usuario, grupo) => Ok((usuario.to_owned(), grupo.to_owned())),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatosPermisos {
    /// En octal, de cuatro cifras.
    pub modo: String,
    pub recursivo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatosPropietario {
    pub usuario: String,
    pub grupo: String,
    pub recursivo: bool,
}

const BORDES: SizerFlag = SizerFlag::Left.union(SizerFlag::Right).union(SizerFlag::Top);

fn encabezado(dialogo: &Dialog, caja: &BoxSizer, texto: &str) {
    let rotulo = StaticText::builder(dialogo).with_label(texto).build();
    caja.add(&rotulo, 0, BORDES, estilo::MARGEN);
}

/// Los botones del diálogo: el que acepta, por omisión, y Cancelar, que
/// también es Escape.
fn botones(dialogo: &Dialog, caja: &BoxSizer) {
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let si = Button::builder(dialogo).with_id(ID_OK).with_label("Aceptar").build();
    let no = Button::builder(dialogo).with_id(ID_CANCEL).with_label("Cancelar").build();
    fila.add(&si, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&no, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&fila, 0, SizerFlag::All | SizerFlag::AlignRight, estilo::MARGEN);
    dialogo.set_escape_id(ID_CANCEL);
    dialogo.set_affirmative_id(ID_OK);
    si.set_default();
}

fn casilla_recursiva(dialogo: &Dialog, caja: &BoxSizer, hay_carpetas: bool) -> CheckBox {
    let recursivo = CheckBox::builder(dialogo).with_label(R_RECURSIVO).build();
    recursivo.enable(hay_carpetas);
    caja.add(&recursivo, 0, BORDES, estilo::MARGEN);
    recursivo
}

/// Pide los permisos nuevos. `modo` es el del primer elemento elegido.
pub fn pedir_permisos(padre: &dyn WxWidget, descripcion: &str, modo: u32, hay_carpetas: bool) -> Option<DatosPermisos> {
    let texto = texto_permisos(descripcion, modo);
    dialogos::automatico(TITULO_PERMISOS, &texto).map_or(Some(()), |_| None)?;

    let dialogo = Dialog::builder(padre, TITULO_PERMISOS).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    encabezado(&dialogo, &caja, descripcion);

    // Tres columnas: lectura, escritura y ejecución de cada grupo; debajo,
    // los especiales.
    let grilla = FlexGridSizer::builder(0, 3).with_vgap(estilo::SEPARACION).with_hgap(estilo::MARGEN).build();
    let casillas = BITS.map(|(_, rotulo)| CheckBox::builder(&dialogo).with_label(rotulo).build());
    for (casilla, marcada) in casillas.iter().zip(marcadas_de(modo)) {
        casilla.set_value(marcada);
        grilla.add(casilla, 0, SizerFlag::empty(), 0);
    }
    caja.add_sizer(&grilla, 0, BORDES, estilo::MARGEN);
    let recursivo = casilla_recursiva(&dialogo, &caja, hay_carpetas);

    // En un cuadro de solo lectura, para poder llegar a él y leerlo.
    let rotulo_modo = StaticText::builder(&dialogo).with_label(R_MODO).build();
    let cuadro_modo =
        TextCtrl::builder(&dialogo).with_value(&texto_modo(modo & 0o7777)).with_style(TextCtrlStyle::ReadOnly).build();
    caja.add(&rotulo_modo, 0, BORDES, estilo::MARGEN);
    caja.add(&cuadro_modo, 0, SizerFlag::Left | SizerFlag::Right | SizerFlag::Expand, estilo::MARGEN);
    botones(&dialogo, &caja);

    let marcado = move || modo_de(&casillas.map(|casilla| casilla.get_value()));
    for casilla in &casillas {
        casilla.on_toggled(move |_| cuadro_modo.set_value(&texto_modo(marcado())));
    }
    casillas[0].set_focus();

    dialogo.set_sizer_and_fit(caja, true);
    dialogo.centre();
    let aceptado = {
        let _pausa = hilo::Pausa::nueva();
        dialogo.show_modal() == ID_OK
    };
    let datos =
        aceptado.then(|| DatosPermisos { modo: octal(marcado()), recursivo: hay_carpetas && recursivo.get_value() });
    dialogo.destroy();
    datos
}

/// Pide el propietario y el grupo nuevos. `usuarios` y `grupos` son los
/// del servidor, para elegir de la lista; también se puede escribir otro
/// nombre o un número.
pub fn pedir_propietario(
    padre: &dyn WxWidget,
    descripcion: &str,
    actual: (&str, &str),
    usuarios: &[String],
    grupos: &[String],
    hay_carpetas: bool,
) -> Option<DatosPropietario> {
    dialogos::automatico(TITULO_PROPIETARIO, descripcion).map_or(Some(()), |_| None)?;

    let dialogo = Dialog::builder(padre, TITULO_PROPIETARIO).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    encabezado(&dialogo, &caja, descripcion);
    // Cada rótulo se crea justo antes que su cuadro: de ahí sale su nombre.
    let campo = |rotulo: &str, valor: &str, sugerencias: &[String]| {
        let rotulo = StaticText::builder(&dialogo).with_label(rotulo).build();
        let cuadro = ComboBox::builder(&dialogo).with_value(valor).with_choices(sugerencias.to_vec()).build();
        caja.add(&rotulo, 0, BORDES, estilo::MARGEN);
        caja.add(&cuadro, 0, SizerFlag::Left | SizerFlag::Right | SizerFlag::Expand, estilo::MARGEN);
        cuadro
    };
    let usuario = campo(R_PROPIETARIO, actual.0, usuarios);
    let grupo = campo(R_GRUPO, actual.1, grupos);
    let recursivo = casilla_recursiva(&dialogo, &caja, hay_carpetas);
    botones(&dialogo, &caja);
    usuario.set_focus();

    dialogo.set_sizer_and_fit(caja, true);
    dialogo.centre();
    let _pausa = hilo::Pausa::nueva();
    let datos = loop {
        if dialogo.show_modal() != ID_OK {
            break None;
        }
        match validar_propietario(&usuario.get_value(), &grupo.get_value()) {
            Ok((usuario, grupo)) => {
                break Some(DatosPropietario { usuario, grupo, recursivo: hay_carpetas && recursivo.get_value() });
            }
            Err(motivo) => {
                MessageDialog::builder(&dialogo, motivo, TITULO_PROPIETARIO)
                    .with_style(MessageDialogStyle::OK | MessageDialogStyle::IconError)
                    .build()
                    .show_modal();
                usuario.set_focus();
            }
        }
    };
    dialogo.destroy();
    datos
}
