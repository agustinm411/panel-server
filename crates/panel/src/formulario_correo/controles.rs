//! Un control por cada tipo de campo del esquema del correo.

use std::cell::RefCell;
use std::rc::Rc;

use nucleo::correo::esquema::{Campo, Opciones, Tipo};
use nucleo::correo::valores::{Valor, Valores};
use wxdragon::keycode::{WXK_NUMPAD_ENTER, WXK_RETURN};
use wxdragon::prelude::*;

use super::relays::CtrlRelays;
use super::{Aviso, Control, Entorno, Lugar, Piezas, con_actual, elegida, literal, marcadas_con, opciones_lista, rotulo_secreto};
use crate::{estilo, teclas};

const LADOS: SizerFlag = SizerFlag::Left.union(SizerFlag::Right);
const ALTO_MULTIPLE: i32 = 110;
const ALTO_NOTA: i32 = 90;
/// El ancho al que se parte la ayuda de un campo.
const ANCHO_AYUDA: i32 = 560;
const R_AGREGAR_VALOR: &str = "Agregar otro valor:";
const R_AGREGAR: &str = "Agregar";

impl<P: WxWidget> Lugar<'_, P> {
    fn rotulo(&self, piezas: &mut Piezas, texto: &str) -> StaticText {
        let rotulo = StaticText::builder(self.padre).with_label(&format!("{}:", literal(texto.trim_end_matches(':')))).build();
        self.caja.add(&rotulo, 0, LADOS | SizerFlag::Top, estilo::MARGEN);
        piezas.fija(&rotulo);
        rotulo
    }

    fn debajo<W: WxWidget + Copy + 'static>(&self, piezas: &mut Piezas, control: &W) {
        self.caja.add(control, 0, LADOS | SizerFlag::Expand | SizerFlag::Top, estilo::SEPARACION / 2);
        piezas.activa(control);
    }

    /// La ayuda del campo: a la vista debajo del control, y como
    /// descripción suya para el lector de pantalla.
    fn ayuda<W: WxWidget>(&self, piezas: &mut Piezas, campo: &Campo, control: &W) {
        let Some(ayuda) = &campo.ayuda else { return };
        control.set_tooltip(ayuda);
        control.set_accessibility_description(ayuda);
        let texto = StaticText::builder(self.padre).with_label(&literal(ayuda)).build();
        texto.wrap(ANCHO_AYUDA);
        self.caja.add(&texto, 0, LADOS | SizerFlag::Top, estilo::SEPARACION / 2);
        piezas.fija(&texto);
    }

    fn avisar(&self, campo: &Campo) -> impl Fn() + 'static {
        let (cambio, clave) = (self.cambio.clone(), campo.clave.clone());
        move || cambio(&clave)
    }
}

fn elegir(lista: &Choice, lugar: usize) {
    if lista.get_count() > 0 {
        lista.set_selection(lugar.min(lista.get_count() as usize - 1) as u32);
    }
}

/// Deja en `lista` esos renglones, con `actual` elegido.
fn rellenar(lista: &Choice, valores: &RefCell<Vec<String>>, opciones: &[(String, String)], actual: &str) {
    let nuevos: Vec<String> = opciones.iter().map(|(valor, _)| valor.clone()).collect();
    let textos: Vec<String> = (0..lista.get_count()).filter_map(|lugar| lista.get_string(lugar)).collect();
    if *valores.borrow() != nuevos || !textos.iter().eq(opciones.iter().map(|(_, texto)| texto)) {
        lista.clear();
        for (_, texto) in opciones {
            lista.append(texto);
        }
    }
    elegir(lista, nuevos.iter().position(|valor| valor == actual).unwrap_or(0));
    valores.replace(nuevos);
}

fn elegido(lista: &Choice, valores: &RefCell<Vec<String>>) -> String {
    lista.get_selection().and_then(|lugar| valores.borrow().get(lugar as usize).cloned()).unwrap_or_default()
}

pub fn crear<P: WxWidget>(lugar: Lugar<'_, P>, campo: &Campo) -> (Box<dyn Control>, Piezas) {
    let mut piezas = Piezas::default();
    let clave = campo.clave.clone();
    let control: Box<dyn Control> = match &campo.tipo {
        Tipo::Texto { sugerencia: None } => {
            lugar.rotulo(&mut piezas, &campo.etiqueta);
            let entrada = TextCtrl::builder(lugar.padre).build();
            lugar.debajo(&mut piezas, &entrada);
            lugar.ayuda(&mut piezas, campo, &entrada);
            let avisar = lugar.avisar(campo);
            entrada.on_text_changed(move |_| avisar());
            Box::new(CtrlTexto { clave, entrada })
        }
        Tipo::Texto { sugerencia: Some(_) } | Tipo::Opcion { editable: true, .. } => {
            lugar.rotulo(&mut piezas, &campo.etiqueta);
            let entrada = ComboBox::builder(lugar.padre).build();
            lugar.debajo(&mut piezas, &entrada);
            lugar.ayuda(&mut piezas, campo, &entrada);
            let avisar = lugar.avisar(campo);
            entrada.on_text_updated(move |_| avisar());
            let avisar = lugar.avisar(campo);
            entrada.on_selection_changed(move |_| avisar());
            Box::new(CtrlEditable { campo: campo.clone(), entrada, entorno: lugar.entorno.clone() })
        }
        Tipo::Secreto => {
            let rotulo = lugar.rotulo(&mut piezas, &campo.etiqueta);
            let entrada = TextCtrl::builder(lugar.padre).with_style(TextCtrlStyle::Password).build();
            lugar.debajo(&mut piezas, &entrada);
            lugar.ayuda(&mut piezas, campo, &entrada);
            Box::new(CtrlSecreto { campo: campo.clone(), rotulo, entrada, entorno: lugar.entorno.clone() })
        }
        Tipo::Opcion { .. } | Tipo::Radio { .. } => {
            lugar.rotulo(&mut piezas, &campo.etiqueta);
            let lista = Choice::builder(lugar.padre).build();
            lugar.debajo(&mut piezas, &lista);
            lugar.ayuda(&mut piezas, campo, &lista);
            let avisar = lugar.avisar(campo);
            lista.on_selection_changed(move |_| avisar());
            Box::new(CtrlLista {
                campo: campo.clone(),
                lista,
                valores: RefCell::default(),
                permitidas: RefCell::new(None),
                entorno: lugar.entorno.clone(),
            })
        }
        Tipo::SiNo => {
            let casilla = CheckBox::builder(lugar.padre).with_label(&literal(&campo.etiqueta)).build();
            lugar.caja.add(&casilla, 0, LADOS | SizerFlag::Top, estilo::MARGEN);
            piezas.activa(&casilla);
            lugar.ayuda(&mut piezas, campo, &casilla);
            let avisar = lugar.avisar(campo);
            casilla.on_toggled(move |_| avisar());
            Box::new(CtrlSiNo { clave, casilla })
        }
        Tipo::Multiple { otros, .. } => {
            lugar.rotulo(&mut piezas, &campo.etiqueta);
            let lista = CheckListBox::builder(lugar.padre).with_size(Size::new(-1, ALTO_MULTIPLE)).build();
            lugar.debajo(&mut piezas, &lista);
            lugar.ayuda(&mut piezas, campo, &lista);
            let avisar = lugar.avisar(campo);
            lista.on_toggled(move |_| avisar());
            let control = Rc::new(CtrlMultiple {
                campo: campo.clone(),
                lista,
                valores: RefCell::default(),
                nuevo: RefCell::new(None),
                entorno: lugar.entorno.clone(),
                cambio: lugar.cambio.clone(),
            });
            if *otros {
                // Un cuadro para agregar un valor que no está en la lista
                // (una red propia, otro destino).
                let rotulo = StaticText::builder(lugar.padre).with_label(R_AGREGAR_VALOR).build();
                lugar.caja.add(&rotulo, 0, LADOS | SizerFlag::Top, estilo::SEPARACION);
                piezas.fija(&rotulo);
                let fila = BoxSizer::builder(Orientation::Horizontal).build();
                let nuevo = TextCtrl::builder(lugar.padre).build();
                let agregar = Button::builder(lugar.padre).with_label(R_AGREGAR).build();
                fila.add(&nuevo, 1, SizerFlag::Right | SizerFlag::AlignCenterVertical, estilo::SEPARACION);
                fila.add(&agregar, 0, SizerFlag::empty(), 0);
                lugar.caja.add_sizer(&fila, 0, LADOS | SizerFlag::Expand | SizerFlag::Top, estilo::SEPARACION / 2);
                piezas.activa(&nuevo);
                piezas.activa(&agregar);
                control.nuevo.replace(Some(nuevo));
                let c = control.clone();
                agregar.on_click(move |_| c.agregar());
                let c = control.clone();
                teclas::al_pulsar(&nuevo, move |tecla| {
                    let intro = tecla.codigo == WXK_RETURN || tecla.codigo == WXK_NUMPAD_ENTER;
                    if intro {
                        c.agregar();
                    }
                    intro
                });
            }
            Box::new(control)
        }
        Tipo::Nota { .. } => {
            lugar.rotulo(&mut piezas, &campo.etiqueta);
            // De solo lectura y con foco: el lector de pantalla lo
            // recorre línea por línea.
            let texto =
                TextCtrl::builder(lugar.padre).with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly).with_size(Size::new(-1, ALTO_NOTA)).build();
            lugar.caja.add(&texto, 0, LADOS | SizerFlag::Expand | SizerFlag::Top, estilo::SEPARACION / 2);
            piezas.fija(&texto);
            Box::new(CtrlNota { clave, texto, entorno: lugar.entorno.clone() })
        }
        Tipo::Accion => {
            let boton = Button::builder(lugar.padre).with_label(&literal(&campo.etiqueta)).build();
            lugar.caja.add(&boton, 0, LADOS | SizerFlag::Top, estilo::MARGEN);
            piezas.activa(&boton);
            lugar.ayuda(&mut piezas, campo, &boton);
            let (accion, clave) = (lugar.accion.clone(), clave.clone());
            boton.on_click(move |_| accion(&clave));
            Box::new(CtrlAccion(boton))
        }
        Tipo::Relays { .. } => Box::new(CtrlRelays::crear(&lugar, campo, &mut piezas)),
    };
    (control, piezas)
}

struct CtrlTexto {
    clave: String,
    entrada: TextCtrl,
}

impl Control for CtrlTexto {
    fn leer(&self) -> Option<Valor> {
        Some(Valor::Texto(self.entrada.get_value().trim().to_owned()))
    }

    fn poner(&self, valores: &Valores) {
        self.entrada.change_value(valores.texto(&self.clave));
    }

    fn enfocar(&self, _: Option<usize>) {
        self.entrada.set_focus();
    }
}

/// Un texto con sugerencias, o una opción que admite un valor propio.
struct CtrlEditable {
    campo: Campo,
    entrada: ComboBox,
    entorno: Rc<Entorno>,
}

impl CtrlEditable {
    fn sugerir(&self, valores: &Valores, actual: &str) {
        let opciones: Vec<String> = self.entorno.opciones(&self.campo, valores).into_iter().map(|(valor, _)| valor).collect();
        if self.entrada.get_strings() != opciones {
            let opciones: Vec<&str> = opciones.iter().map(String::as_str).collect();
            self.entrada.set_items(&opciones);
        }
        // Cambiar la lista borra lo escrito: se repone.
        if self.entrada.get_value() != actual {
            self.entrada.change_value(actual);
        }
    }

    fn segun(&self) -> Option<&'static str> {
        match &self.campo.tipo {
            Tipo::Opcion { segun, .. } => *segun,
            _ => None,
        }
    }
}

impl Control for CtrlEditable {
    fn leer(&self) -> Option<Valor> {
        Some(Valor::Texto(self.entrada.get_value().trim().to_owned()))
    }

    fn poner(&self, valores: &Valores) {
        self.sugerir(valores, valores.texto(&self.campo.clave));
    }

    /// Si depende de otro campo y ese cambió, las opciones son otras: si
    /// el valor ya no está entre ellas, se propone la primera.
    fn actualizar(&self, origen: Option<&str>, valores: &Valores) {
        let actual = self.entrada.get_value().trim().to_owned();
        if origen.is_none() || self.segun() != origen {
            if origen.is_none() {
                self.sugerir(valores, &actual);
            }
            return;
        }
        let opciones = self.entorno.opciones(&self.campo, valores);
        let propuesto = if opciones.is_empty() || opciones.iter().any(|(valor, _)| *valor == actual) { actual } else { opciones[0].0.clone() };
        self.sugerir(valores, &propuesto);
    }

    fn enfocar(&self, _: Option<usize>) {
        self.entrada.set_focus();
    }
}

/// Una contraseña o un token: nunca llega el valor guardado, solo si lo
/// hay.
struct CtrlSecreto {
    campo: Campo,
    rotulo: StaticText,
    entrada: TextCtrl,
    entorno: Rc<Entorno>,
}

impl Control for CtrlSecreto {
    fn leer(&self) -> Option<Valor> {
        Some(Valor::Texto(self.entrada.get_value()))
    }

    fn poner(&self, valores: &Valores) {
        self.entrada.change_value(valores.texto(&self.campo.clave));
    }

    fn actualizar(&self, origen: Option<&str>, _: &Valores) {
        if origen.is_some() {
            return;
        }
        let rotulo = format!("{}:", literal(&rotulo_secreto(&self.campo.etiqueta, self.entorno.guardado(&self.campo.clave))));
        if self.rotulo.get_label() != rotulo {
            self.rotulo.set_label(&rotulo);
        }
    }

    fn enfocar(&self, _: Option<usize>) {
        self.entrada.set_focus();
    }
}

/// Una lista cerrada, o una pregunta con sus respuestas.
struct CtrlLista {
    campo: Campo,
    lista: Choice,
    /// El valor de cada renglón.
    valores: RefCell<Vec<String>>,
    /// Las respuestas a las que se limita la pregunta.
    permitidas: RefCell<Option<Vec<String>>>,
    entorno: Rc<Entorno>,
}

impl CtrlLista {
    fn pregunta(&self) -> bool {
        matches!(self.campo.tipo, Tipo::Radio { .. })
    }

    fn renglones(&self, valores: &Valores, actual: &str) -> Opciones {
        let opciones = self.entorno.opciones(&self.campo, valores);
        if self.pregunta() { con_actual(&opciones, actual, self.permitidas.borrow().as_deref()) } else { opciones_lista(&opciones, actual) }
    }

    fn rellenar(&self, valores: &Valores, actual: &str) {
        let actual = if self.pregunta() {
            elegida(&self.entorno.opciones(&self.campo, valores), actual, self.permitidas.borrow().as_deref())
        } else {
            actual.to_owned()
        };
        rellenar(&self.lista, &self.valores, &self.renglones(valores, &actual), &actual);
    }
}

impl Control for CtrlLista {
    fn leer(&self) -> Option<Valor> {
        Some(Valor::Texto(elegido(&self.lista, &self.valores)))
    }

    fn poner(&self, valores: &Valores) {
        self.rellenar(valores, valores.texto(&self.campo.clave));
    }

    fn actualizar(&self, origen: Option<&str>, valores: &Valores) {
        let segun = match &self.campo.tipo {
            Tipo::Opcion { segun, .. } => *segun,
            _ => None,
        };
        if origen.is_none() {
            self.rellenar(valores, &elegido(&self.lista, &self.valores));
        } else if segun.is_some() && segun == origen {
            let actual = elegido(&self.lista, &self.valores);
            let opciones = self.entorno.opciones(&self.campo, valores);
            let propuesto = if opciones.is_empty() || opciones.iter().any(|(valor, _)| *valor == actual) { actual } else { opciones[0].0.clone() };
            self.rellenar(valores, &propuesto);
        }
    }

    fn limitar(&self, permitidas: &[String]) {
        self.permitidas.replace(Some(permitidas.to_vec()));
        // Solo se limitan las preguntas, que no dependen del servidor.
        self.rellenar(&Valores::default(), &elegido(&self.lista, &self.valores));
    }

    fn enfocar(&self, _: Option<usize>) {
        self.lista.set_focus();
    }
}

struct CtrlSiNo {
    clave: String,
    casilla: CheckBox,
}

impl Control for CtrlSiNo {
    fn leer(&self) -> Option<Valor> {
        Some(Valor::Logico(self.casilla.is_checked()))
    }

    fn poner(&self, valores: &Valores) {
        self.casilla.set_value(valores.logico(&self.clave));
    }

    fn enfocar(&self, _: Option<usize>) {
        self.casilla.set_focus();
    }
}

/// Lista de casillas.
struct CtrlMultiple {
    campo: Campo,
    lista: CheckListBox,
    /// El valor de cada renglón.
    valores: RefCell<Vec<String>>,
    /// El cuadro para agregar un valor, si el campo lo admite.
    nuevo: RefCell<Option<TextCtrl>>,
    entorno: Rc<Entorno>,
    cambio: Aviso,
}

impl CtrlMultiple {
    fn marcadas(&self) -> Vec<String> {
        let valores = self.valores.borrow();
        valores.iter().enumerate().filter(|(lugar, _)| self.lista.is_checked(*lugar as u32)).map(|(_, valor)| valor.clone()).collect()
    }

    /// Rehace la lista con las opciones de ahora; lo marcado sigue aunque
    /// no esté entre ellas.
    fn rellenar(&self, valores: &Valores, marcadas: &[String]) {
        let mut opciones = self.entorno.opciones(&self.campo, valores);
        for marcada in marcadas {
            if !opciones.iter().any(|(valor, _)| valor == marcada) {
                opciones.push((marcada.clone(), marcada.clone()));
            }
        }
        let nuevos: Vec<String> = opciones.iter().map(|(valor, _)| valor.clone()).collect();
        if *self.valores.borrow() != nuevos || self.lista.get_count() as usize != nuevos.len() {
            self.lista.clear();
            for (_, texto) in &opciones {
                self.lista.append(texto);
            }
        }
        for (lugar, valor) in nuevos.iter().enumerate() {
            self.lista.check(lugar as u32, marcadas.contains(valor));
        }
        self.valores.replace(nuevos);
    }

    fn agregar(&self) {
        let Some(nuevo) = *self.nuevo.borrow() else { return };
        nuevo.set_focus();
        let Some((marcadas, anuncio)) = marcadas_con(&self.marcadas(), &nuevo.get_value()) else { return };
        self.rellenar(&Valores::default(), &marcadas);
        nuevo.change_value("");
        self.entorno.anunciador.anunciar(&anuncio);
        (self.cambio)(&self.campo.clave);
    }
}

impl Control for Rc<CtrlMultiple> {
    fn leer(&self) -> Option<Valor> {
        Some(Valor::Lista(self.marcadas()))
    }

    fn poner(&self, valores: &Valores) {
        self.rellenar(valores, valores.lista(&self.campo.clave));
    }

    fn enfocar(&self, _: Option<usize>) {
        self.lista.set_focus();
    }
}

/// Un texto de lo que se detectó en el servidor. Puede nombrar campos,
/// que se completan con lo que tengan en cada momento.
struct CtrlNota {
    clave: String,
    texto: TextCtrl,
    entorno: Rc<Entorno>,
}

impl Control for CtrlNota {
    fn actualizar(&self, _: Option<&str>, valores: &Valores) {
        let texto = self.entorno.nota(&self.clave, valores);
        if self.texto.get_value() != texto {
            self.texto.change_value(&texto);
        }
    }

    fn vacia(&self) -> bool {
        self.texto.get_value().is_empty()
    }

    fn enfocar(&self, _: Option<usize>) {
        self.texto.set_focus();
    }
}

struct CtrlAccion(Button);

impl Control for CtrlAccion {
    fn enfocar(&self, _: Option<usize>) {
        self.0.set_focus();
    }
}
