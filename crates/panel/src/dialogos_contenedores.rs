//! El diálogo «Actualizar la imagen»: lo que se sabe del contenedor y lo
//! que se puede elegir antes de recrearlo con una imagen nueva.

use nucleo::rutas;
use remoto::operaciones::contenedores::{InfoActualizacion, Peticion};
use wxdragon::prelude::*;

use crate::selector::{self, Elegido, Modo};
use crate::ventana::Contexto;
use crate::{dialogos, estilo, hilo};

#[cfg(test)]
mod tests;

pub const R_VERSION: &str = "&Versión (etiqueta de la imagen):";
pub const R_CONSTRUIR: &str = "&Reconstruir la imagen desde un Dockerfile del servidor (en vez de descargarla)";
pub const R_DOCKERFILE: &str = "&Dockerfile con el que se construye la imagen:";
pub const R_EXAMINAR: &str = "E&xaminar…";
pub const R_CONTEXTO: &str = "Carpeta de construcción (c&ontexto):";
pub const R_FORZAR: &str = "Recrear el contenedor aun&que la imagen no haya cambiado";
pub const R_ACTUALIZAR: &str = "&Actualizar";

/// Los rótulos con tecla de acceso del diálogo.
#[cfg(test)]
pub const ROTULOS: &[&str] = &[R_VERSION, R_CONSTRUIR, R_DOCKERFILE, R_EXAMINAR, R_CONTEXTO, R_FORZAR, R_ACTUALIZAR];

const NOTA_CONTEXTO: &str = "Si se deja vacía, se usa la carpeta del Dockerfile.";
const T_DOCKERFILE: &str = "Elegir el Dockerfile";
const ANCHO: i32 = 520;
const LADOS: SizerFlag = SizerFlag::Left.union(SizerFlag::Right);

pub fn titulo(nombre: &str) -> String {
    format!("Actualizar la imagen de «{nombre}»")
}

pub fn texto_estado(info: &InfoActualizacion) -> String {
    format!("{}. {}", info.estado.texto(), info.estado.detalle())
}

pub fn nota_version(info: &InfoActualizacion) -> String {
    if info.compose {
        format!("Si cambia la versión, se edita la línea image: de {} (antes se guarda una copia .bak).", info.archivo)
    } else {
        "Deje la misma versión para traer lo último publicado con esa etiqueta.".to_owned()
    }
}

pub fn nota_parada(info: &InfoActualizacion) -> &'static str {
    if info.compose {
        "Docker Compose recreará el servicio: estará parado unos segundos. Los volúmenes se conservan."
    } else if info.en_marcha {
        "El contenedor se detiene y se crea otro igual con la imagen nueva: estará parado unos segundos. Los volúmenes se \
         conservan y, si el nuevo no arranca, se vuelve al anterior."
    } else {
        "El contenedor está detenido: se crea otro igual con la imagen nueva, también detenido."
    }
}

/// Qué partes del diálogo se ven.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Visibles {
    pub version: bool,
    pub dockerfile: bool,
    pub motivo: bool,
    /// La casilla de reconstruir.
    pub construir: bool,
}

/// Reconstruir pide el Dockerfile; la versión no cambia, la pone la
/// etiqueta. `marcada` es la casilla de reconstruir.
pub fn visibles(info: &InfoActualizacion, marcada: bool) -> Visibles {
    let construir = if info.puede_construir { marcada } else { info.construir };
    Visibles {
        version: !construir && info.cambiar_version,
        dockerfile: construir && info.puede_construir,
        motivo: !info.motivo_version.is_empty() && !(info.puede_construir && !construir),
        construir: info.puede_construir,
    }
}

/// Lo que hay en los controles del diálogo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Escrito {
    pub version: String,
    pub dockerfile: String,
    pub contexto: String,
    pub forzar: bool,
    /// La casilla de reconstruir.
    pub construir: bool,
}

/// Lo que falta para poder actualizar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Falta {
    Dockerfile,
    Version,
}

impl Falta {
    pub fn mensaje(self) -> &'static str {
        match self {
            Falta::Dockerfile => "Elija el Dockerfile con el que se construye la imagen.",
            Falta::Version => "Escriba la versión, o deje la actual.",
        }
    }
}

/// Lo que se pide con lo escrito. Solo cuenta lo que se ve.
pub fn eleccion(info: &InfoActualizacion, id: &str, escrito: &Escrito) -> Result<Peticion, Falta> {
    let visibles = visibles(info, escrito.construir);
    let si = |visible: bool, texto: &str| if visible { texto.trim().to_owned() } else { String::new() };
    let peticion = Peticion {
        id: id.to_owned(),
        version: si(visibles.version, &escrito.version),
        dockerfile: si(visibles.dockerfile, &escrito.dockerfile),
        contexto: si(visibles.dockerfile, &escrito.contexto),
        forzar: escrito.forzar,
        construir: info.puede_construir.then_some(escrito.construir),
        root: false,
    };
    if visibles.dockerfile && peticion.dockerfile.is_empty() {
        return Err(Falta::Dockerfile);
    }
    if visibles.version && peticion.version.is_empty() {
        return Err(Falta::Version);
    }
    Ok(peticion)
}

/// El Dockerfile con el que se reconstruyó un contenedor. Cada uno
/// recuerda el suyo: el de otro construiría otra imagen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Dockerfile {
    pub dockerfile: String,
    pub contexto: String,
}

impl Dockerfile {
    pub fn de(peticion: &Peticion) -> Option<Dockerfile> {
        (!peticion.dockerfile.is_empty())
            .then(|| Dockerfile { dockerfile: peticion.dockerfile.clone(), contexto: peticion.contexto.clone() })
    }
}

fn nota(dialogo: &Dialog, caja: &BoxSizer, texto: &str) -> StaticText {
    let nota = StaticText::builder(dialogo).with_label(texto).build();
    nota.wrap(ANCHO);
    caja.add(&nota, 0, LADOS | SizerFlag::Top, estilo::MARGEN);
    nota
}

fn rotulo(dialogo: &Dialog, caja: &BoxSizer, texto: &str) -> StaticText {
    let rotulo = StaticText::builder(dialogo).with_label(texto).build();
    caja.add(&rotulo, 0, LADOS | SizerFlag::Top, estilo::MARGEN);
    rotulo
}

/// Muestra el diálogo. Devuelve lo elegido, o nada si se canceló.
pub fn pedir_actualizacion(contexto: &Contexto, info: &InfoActualizacion, id: &str, recordado: &Dockerfile) -> Option<Peticion> {
    let titulo = titulo(&info.nombre);
    let dialogo = Dialog::builder(&contexto.marco, &titulo).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let entrada = LADOS | SizerFlag::Expand | SizerFlag::Top;
    nota(&dialogo, &caja, &info.descripcion);
    nota(&dialogo, &caja, &texto_estado(info));

    // Los controles se crean en el orden en que se recorren.
    let r_version = rotulo(&dialogo, &caja, R_VERSION);
    let versiones: Vec<&str> = info.versiones.iter().map(String::as_str).collect();
    let version = ComboBox::builder(&dialogo).with_value(&info.etiqueta).with_string_choices(&versiones).build();
    caja.add(&version, 0, entrada, estilo::SEPARACION / 2);
    let n_version = nota(&dialogo, &caja, &nota_version(info));
    let motivo = nota(&dialogo, &caja, &info.motivo_version);

    let construir = CheckBox::builder(&dialogo).with_label(R_CONSTRUIR).build();
    construir.set_value(info.construir);
    caja.add(&construir, 0, LADOS | SizerFlag::Top, estilo::MARGEN);

    let r_dockerfile = rotulo(&dialogo, &caja, R_DOCKERFILE);
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let dockerfile = TextCtrl::builder(&dialogo).with_value(&recordado.dockerfile).build();
    let examinar = Button::builder(&dialogo).with_label(R_EXAMINAR).build();
    fila.add(&dockerfile, 1, SizerFlag::AlignCenterVertical | SizerFlag::Right, estilo::SEPARACION);
    fila.add(&examinar, 0, SizerFlag::AlignCenterVertical, 0);
    caja.add_sizer(&fila, 0, entrada, estilo::SEPARACION / 2);
    let r_contexto = rotulo(&dialogo, &caja, R_CONTEXTO);
    let carpeta = TextCtrl::builder(&dialogo).with_value(&recordado.contexto).build();
    caja.add(&carpeta, 0, entrada, estilo::SEPARACION / 2);
    let n_contexto = nota(&dialogo, &caja, NOTA_CONTEXTO);

    let forzar = CheckBox::builder(&dialogo).with_label(R_FORZAR).build();
    caja.add(&forzar, 0, LADOS | SizerFlag::Top, estilo::MARGEN);
    nota(&dialogo, &caja, nota_parada(info));
    if !info.avisos.is_empty() {
        let lista: Vec<String> = info.avisos.iter().map(|aviso| format!("• {aviso}")).collect();
        nota(&dialogo, &caja, &format!("Avisos:\n{}", lista.join("\n")));
    }

    let botones = BoxSizer::builder(Orientation::Horizontal).build();
    let actualizar = Button::builder(&dialogo).with_label(R_ACTUALIZAR).build();
    let cancelar = Button::builder(&dialogo).with_id(ID_CANCEL).with_label("Cancelar").build();
    botones.add(&actualizar, 0, SizerFlag::Right, estilo::SEPARACION);
    botones.add(&cancelar, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&botones, 0, SizerFlag::All | SizerFlag::AlignRight, estilo::MARGEN);
    dialogo.set_escape_id(ID_CANCEL);
    actualizar.set_default();
    dialogo.set_sizer(caja, true);

    // Lo que se ve depende de la casilla de reconstruir.
    let info_ = info.clone();
    let reflejar = move || {
        let visibles = visibles(&info_, construir.is_checked());
        r_version.show(visibles.version);
        version.show(visibles.version);
        n_version.show(visibles.version);
        motivo.show(visibles.motivo);
        construir.show(visibles.construir);
        r_dockerfile.show(visibles.dockerfile);
        dockerfile.show(visibles.dockerfile);
        examinar.show(visibles.dockerfile);
        r_contexto.show(visibles.dockerfile);
        carpeta.show(visibles.dockerfile);
        n_contexto.show(visibles.dockerfile);
        dialogo.layout();
        dialogo.fit();
    };
    reflejar();
    let r = reflejar.clone();
    construir.on_toggled(move |_| r());

    let contexto_ = contexto.clone();
    examinar.on_click(move |_| {
        let actual = dockerfile.get_value();
        let actual = actual.trim();
        let carpeta = if actual.is_empty() { "" } else { rutas::carpeta_de(actual) };
        if let Some(Elegido::Ruta(ruta)) = selector::abrir(&dialogo, &contexto_, Modo::Elegir, T_DOCKERFILE, carpeta, "") {
            dockerfile.set_value(&ruta);
        }
        dockerfile.set_focus();
    });

    let elegido: std::rc::Rc<std::cell::RefCell<Option<Peticion>>> = Default::default();
    let (e, info_, id_) = (elegido.clone(), info.clone(), id.to_owned());
    actualizar.on_click(move |_| {
        let escrito = Escrito {
            version: version.get_value(),
            dockerfile: dockerfile.get_value(),
            contexto: carpeta.get_value(),
            forzar: forzar.is_checked(),
            construir: construir.is_checked(),
        };
        match eleccion(&info_, &id_, &escrito) {
            Ok(peticion) => {
                e.replace(Some(peticion));
                dialogo.end_modal(ID_OK);
            }
            Err(falta) => {
                dialogos::error(&dialogo, &titulo, falta.mensaje());
                match falta {
                    Falta::Dockerfile => dockerfile.set_focus(),
                    Falta::Version => version.set_focus(),
                }
            }
        }
    });

    // El foco, en lo primero que se puede cambiar.
    let visibles = visibles(info, info.construir);
    if visibles.dockerfile {
        dockerfile.set_focus();
    } else if visibles.version {
        version.set_focus();
    } else if visibles.construir {
        construir.set_focus();
    } else {
        forzar.set_focus();
    }
    dialogo.centre();
    {
        let _encima = dialogos::Encima::nueva(&dialogo);
        let _pausa = hilo::Pausa::nueva();
        dialogo.show_modal();
    }
    dialogo.destroy();
    elegido.take()
}
