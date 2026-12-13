//! Una colección del esquema (lista de valores, pares, objetos): la lista
//! de sus elementos y los botones para añadir, editar, duplicar y quitar.
//! Cada elemento se edita en un diálogo con su propio formulario.

use std::cell::RefCell;
use std::rc::Rc;

use nucleo::compose::esquema::{Campo, Tipo};
use nucleo::compose::formulario::{self as logica, Crudo, etiqueta_de};
use wxdragon::keycode::WXK_DELETE;
use wxdragon::prelude::*;

use super::{Control, Entorno, Formulario, con_pestanas, duplicado, fila, nombres};
use crate::{dialogos, estilo, hilo, teclas};

pub const R_EDITAR: &str = "Editar…";
pub const R_DUPLICAR: &str = "Duplicar…";
pub const R_QUITAR: &str = "Quitar";
pub const T_REVISE: &str = "Revise los datos";

const ANCHO_COLUMNA: i32 = 150;
const ALTO_LISTA: i32 = 120;
/// El formulario de un elemento sin pestañas: ancho y alto máximo.
const ELEMENTO: (i32, i32) = (480, 460);
const PASO: i32 = 10;
const LADOS: SizerFlag = SizerFlag::Left.union(SizerFlag::Right);

pub struct Coleccion {
    campo: Campo,
    entorno: Rc<Entorno>,
    lista: ListCtrl,
    anadir: Button,
    editar: Button,
    duplicar: Option<Button>,
    quitar: Button,
    elementos: RefCell<Vec<Crudo>>,
}

impl Coleccion {
    pub fn crear(padre: &impl WxWidget, caja: &BoxSizer, campo: &Campo, entorno: &Rc<Entorno>) -> Rc<Self> {
        let elemento = logica::describir(campo).elemento;
        let marco = StaticBox::builder(padre).with_label(&etiqueta_de(campo)).build();
        let grupo = StaticBoxSizerBuilder::new_with_box(&marco, Orientation::Vertical).build();
        let lista = ListCtrl::builder(padre)
            .with_style(ListCtrlStyle::Report | ListCtrlStyle::SingleSel)
            .with_size(Size::new(-1, ALTO_LISTA))
            .build();
        for (i, titulo) in logica::titulos_columnas(campo).iter().enumerate() {
            lista.insert_column(i as i64, titulo, ListColumnFormat::Left, ANCHO_COLUMNA);
        }
        grupo.add(&lista, 0, SizerFlag::Expand | SizerFlag::All, estilo::SEPARACION);
        let botones = WrapSizer::builder(Orientation::Horizontal).with_flags(WrapSizerFlag::RemoveLeadingSpaces).build();
        let boton = |rotulo: &str| {
            let boton = Button::builder(padre).with_label(rotulo).build();
            botones.add(&boton, 0, SizerFlag::Right | SizerFlag::Bottom, estilo::SEPARACION);
            boton
        };
        let anadir = boton(&format!("Añadir {elemento}…"));
        let editar = boton(R_EDITAR);
        let duplicar = logica::duplicable(campo).then(|| boton(R_DUPLICAR));
        let quitar = boton(R_QUITAR);
        grupo.add_sizer(&botones, 0, SizerFlag::Expand | LADOS, estilo::SEPARACION);
        caja.add_sizer(&grupo, 0, LADOS | SizerFlag::Expand | SizerFlag::Top, estilo::MARGEN);

        let yo = Rc::new(Self {
            campo: campo.clone(),
            entorno: entorno.clone(),
            lista,
            anadir,
            editar,
            duplicar,
            quitar,
            elementos: RefCell::new(Vec::new()),
        });
        yo.actualizar_botones();

        let c = yo.clone();
        yo.anadir.on_click(move |_| c.al_anadir());
        let c = yo.clone();
        yo.editar.on_click(move |_| c.al_editar());
        if let Some(duplicar) = &yo.duplicar {
            let c = yo.clone();
            duplicar.on_click(move |_| c.al_duplicar());
        }
        let c = yo.clone();
        yo.quitar.on_click(move |_| c.al_quitar());
        let c = yo.clone();
        yo.lista.on_item_selected(move |_| c.actualizar_botones());
        let c = yo.clone();
        yo.lista.on_item_deselected(move |_| c.actualizar_botones());
        let c = yo.clone();
        yo.lista.on_item_activated(move |_| c.al_editar());
        let c = yo.clone();
        teclas::al_pulsar(&yo.lista, move |tecla| {
            let quita = tecla.codigo == WXK_DELETE && !tecla.control && !tecla.alt;
            if quita {
                c.al_quitar();
            }
            quita
        });
        yo
    }

    fn elemento(&self) -> &'static str {
        logica::describir(&self.campo).elemento
    }

    fn elegido(&self) -> Option<usize> {
        let lugar = usize::try_from(self.lista.get_first_selected_item()).ok()?;
        (lugar < self.elementos.borrow().len()).then_some(lugar)
    }

    fn actualizar_botones(&self) {
        let hay = self.elegido().is_some();
        for boton in [Some(&self.editar), self.duplicar.as_ref(), Some(&self.quitar)].into_iter().flatten() {
            // Un botón deshabilitado no puede quedarse con el foco.
            if !hay && boton.has_focus() {
                self.anadir.set_focus();
            }
            boton.enable(hay);
        }
    }

    /// Rehace la lista y deja elegido ese elemento.
    fn dibujar(&self, elegir: Option<usize>) {
        self.lista.delete_all_items();
        for (i, crudo) in self.elementos.borrow().iter().enumerate() {
            let celdas = fila(&self.campo, crudo);
            self.lista.insert_item(i as i64, celdas.first().map_or("", String::as_str), None);
            for (columna, celda) in celdas.iter().enumerate().skip(1) {
                self.lista.set_item_text_by_column(i as i64, columna as i32, celda);
            }
        }
        if let Some(lugar) = elegir.filter(|lugar| *lugar < self.elementos.borrow().len()) {
            let estado = ListItemState::Selected | ListItemState::Focused;
            self.lista.set_item_state(lugar as i64, estado, estado);
            self.lista.ensure_visible(lugar as i64);
            self.lista.set_focus();
        }
        self.actualizar_botones();
    }

    /// Abre el formulario del elemento. `propio` es su lugar en la lista,
    /// si ya está en ella.
    fn editar(&self, titulo: &str, crudo: Option<&Crudo>, propio: Option<usize>) -> Option<Crudo> {
        let otros: Vec<Crudo> =
            self.elementos.borrow().iter().enumerate().filter(|(i, _)| Some(*i) != propio).map(|(_, crudo)| crudo.clone()).collect();
        let otros = nombres(&self.campo, &otros);
        if self.campo.clave != "services" {
            return dialogo_elemento(&self.lista, titulo, &self.campo, crudo, &self.entorno, &otros);
        }
        // El servicio que se edita no puede depender de sí mismo.
        let nombre = crudo.map(|crudo| crudo.obtener("_nombre").texto().to_string());
        let anterior = self.entorno.editar_servicio(nombre);
        let resultado = dialogo_elemento(&self.lista, titulo, &self.campo, crudo, &self.entorno, &otros);
        self.entorno.editar_servicio(anterior);
        resultado
    }

    fn al_anadir(&self) {
        let Some(crudo) = self.editar(&format!("Añadir {}", self.elemento()), None, None) else {
            return;
        };
        self.elementos.borrow_mut().push(crudo);
        self.dibujar(Some(self.elementos.borrow().len() - 1));
    }

    fn al_editar(&self) {
        let Some(lugar) = self.elegido() else {
            return;
        };
        let actual = self.elementos.borrow()[lugar].clone();
        if let Some(crudo) = self.editar(&format!("Editar {}", self.elemento()), Some(&actual), Some(lugar)) {
            self.elementos.borrow_mut()[lugar] = crudo;
            self.dibujar(Some(lugar));
        }
    }

    fn al_duplicar(&self) {
        let Some(lugar) = self.elegido() else {
            return;
        };
        let copia = duplicado(&self.elementos.borrow()[lugar], &nombres(&self.campo, &self.elementos.borrow()));
        if let Some(crudo) = self.editar(&format!("Duplicar {}", self.elemento()), Some(&copia), None) {
            self.elementos.borrow_mut().insert(lugar + 1, crudo);
            self.dibujar(Some(lugar + 1));
        }
    }

    fn al_quitar(&self) {
        let Some(lugar) = self.elegido() else {
            return;
        };
        let elemento = self.elemento();
        let nombre = nombres(&self.campo, std::slice::from_ref(&self.elementos.borrow()[lugar])).pop().unwrap_or_default();
        if matches!(self.campo.tipo, Tipo::MapaObjetos { .. })
            && !nombre.is_empty()
            && !dialogos::confirmar(&self.lista, &format!("Quitar {elemento}"), &format!("¿Quitar el {elemento} «{nombre}»?"), R_QUITAR)
        {
            return;
        }
        self.elementos.borrow_mut().remove(lugar);
        let quedan = self.elementos.borrow().len();
        self.dibujar(quedan.checked_sub(1).map(|ultimo| lugar.min(ultimo)));
        if quedan == 0 {
            self.anadir.set_focus();
        }
        self.entorno.anunciador.anunciar(&format!("{elemento} quitado."));
    }
}

impl Control for Rc<Coleccion> {
    fn leer(&self) -> Crudo {
        Crudo::Elementos(self.elementos.borrow().clone())
    }

    fn poner(&self, crudo: &Crudo) {
        self.elementos.replace(crudo.elementos().to_vec());
        self.dibujar(None);
    }

    fn enfocar(&self, _: &[&str], parte: Option<&str>) {
        if parte == Some("anadir") || self.elementos.borrow().is_empty() { self.anadir.set_focus() } else { self.lista.set_focus() }
    }
}

/// El diálogo con el formulario de un elemento. Devuelve lo rellenado, ya
/// comprobado, o nada si se canceló.
fn dialogo_elemento(
    padre: &dyn WxWidget,
    titulo: &str,
    coleccion: &Campo,
    crudo: Option<&Crudo>,
    entorno: &Rc<Entorno>,
    otros: &[String],
) -> Option<Crudo> {
    let campos = logica::describir(coleccion).campos;
    let dialogo = Dialog::builder(padre, titulo).with_style(DialogStyle::DefaultDialogStyle | DialogStyle::ResizeBorder).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let formulario = if con_pestanas(&campos) {
        Formulario::crear(&dialogo, &caja, &campos, entorno)
    } else {
        // Puede no caber en la pantalla: se desplaza.
        let marco = ScrolledWindow::builder(&dialogo).build();
        marco.set_scroll_rate(PASO, PASO);
        let contenido = Panel::builder(&marco).build();
        let forma = BoxSizer::builder(Orientation::Vertical).build();
        let formulario = Formulario::crear(&contenido, &forma, &campos, entorno);
        forma.add_spacer(estilo::MARGEN);
        contenido.set_sizer_and_fit(forma, true);
        let ocupa = contenido.get_best_size();
        let exterior = BoxSizer::builder(Orientation::Vertical).build();
        exterior.add(&contenido, 1, SizerFlag::Expand, 0);
        marco.set_sizer(exterior, true);
        marco.set_min_size(Size::new(ELEMENTO.0, ocupa.height.clamp(80, ELEMENTO.1)));
        caja.add(&marco, 1, SizerFlag::Expand, 0);
        formulario
    };
    if let Some(crudo) = crudo {
        formulario.poner(crudo);
    }

    let fila_botones = BoxSizer::builder(Orientation::Horizontal).build();
    let aceptar = Button::builder(&dialogo).with_label("Aceptar").build();
    let cancelar = Button::builder(&dialogo).with_id(ID_CANCEL).with_label("Cancelar").build();
    fila_botones.add(&aceptar, 0, SizerFlag::Right, estilo::SEPARACION);
    fila_botones.add(&cancelar, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&fila_botones, 0, SizerFlag::All | SizerFlag::AlignRight, estilo::MARGEN);
    dialogo.set_escape_id(ID_CANCEL);
    aceptar.set_default();

    let resultado: Rc<RefCell<Option<Crudo>>> = Rc::default();
    let (r, f, coleccion_, otros_) = (resultado.clone(), formulario.clone(), coleccion.clone(), otros.to_vec());
    aceptar.on_click(move |_| {
        let crudo = f.leer();
        match logica::validar_elemento(&coleccion_, &crudo, &otros_) {
            Ok(_) => {
                r.replace(Some(crudo));
                dialogo.end_modal(ID_OK);
            }
            Err(error) => {
                dialogos::error(&dialogo, T_REVISE, &error.mensaje);
                f.enfocar(&error.ruta, error.parte);
            }
        }
    });

    dialogo.set_sizer_and_fit(caja, true);
    dialogo.centre();
    formulario.enfocar(&[], None);
    {
        // Las versiones de una imagen llegan con el diálogo abierto.
        let _reanudar = hilo::Reanudar::nueva();
        let _reloj = crate::reloj::atender_en(&dialogo);
        let _encima = dialogos::Encima::nueva(&dialogo);
        dialogo.show_modal();
    }
    dialogo.destroy();
    resultado.take()
}
