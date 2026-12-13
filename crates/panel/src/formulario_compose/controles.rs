//! Un control por cada tipo de campo del esquema de Compose.

use std::cell::RefCell;
use std::rc::Rc;

use nucleo::compose::esquema::{Campo, Fuente, TIPOS_PRUEBA, Tipo};
use nucleo::compose::formulario::{Crudo, POR_DEFECTO, SIN_ESPECIFICAR, etiqueta_de};
use remoto::docker_hub::Hub;
use remoto::operaciones::contenedores as operaciones;
use wxdragon::prelude::*;

use super::coleccion::Coleccion;
use super::{Control, Entorno, Formulario, imagen_para_versiones, opciones_lista, sin_repetir, version_propuesta};
use crate::reloj::Reloj;
use crate::{estilo, hilo, teclas};

const R_COMANDO: &str = "Comando de la prueba:";
const R_VERSION: &str = "Versión (etiqueta):";

const BUSCANDO: &str = "Buscando versiones…";
/// Lo que se espera a que se deje de escribir la imagen antes de pedir
/// sus versiones, en milisegundos.
const RETARDO_VERSIONES: i32 = 500;
const LADOS: SizerFlag = SizerFlag::Left.union(SizerFlag::Right);
/// El tamaño de las pestañas de un formulario.
const PESTANAS: (i32, i32) = (620, 360);
const PASO: i32 = 10;
const ALTO_MULTIPLE: i32 = 110;

fn rotulo(padre: &impl WxWidget, caja: &BoxSizer, texto: &str) {
    let rotulo = StaticText::builder(padre).with_label(&format!("{texto}:")).build();
    caja.add(&rotulo, 0, LADOS | SizerFlag::Top, estilo::MARGEN);
}

fn debajo(caja: &BoxSizer, control: &impl WxWidget) {
    caja.add_spacer(estilo::SEPARACION / 4);
    caja.add(control, 0, LADOS | SizerFlag::Expand, estilo::MARGEN);
}

fn texto(valor: impl Into<String>) -> Crudo {
    Crudo::Texto(valor.into())
}

fn elegir(lista: &Choice, lugar: usize) {
    if lista.get_count() > 0 {
        lista.set_selection(lugar.min(lista.get_count() as usize - 1) as u32);
    }
}

pub fn crear(padre: &impl WxWidget, caja: &BoxSizer, campo: &Campo, entorno: &Rc<Entorno>) -> Box<dyn Control> {
    let etiqueta = etiqueta_de(campo);
    match &campo.tipo {
        Tipo::Texto | Tipo::Entero { .. } | Tipo::Decimal { .. } => {
            rotulo(padre, caja, &etiqueta);
            let entrada = TextCtrl::builder(padre).build();
            debajo(caja, &entrada);
            Box::new(CtrlTexto(entrada))
        }
        Tipo::Duracion | Tipo::Tamano => {
            let (unidades, por_defecto) = campo.tipo.unidades().unwrap_or((&[], ""));
            rotulo(padre, caja, &etiqueta);
            let numero = TextCtrl::builder(padre).build();
            debajo(caja, &numero);
            rotulo(padre, caja, &format!("{} (unidad)", campo.etiqueta));
            let unidad = Choice::builder(padre).build();
            for nombre in unidades {
                unidad.append(nombre);
            }
            elegir(&unidad, unidades.iter().position(|nombre| *nombre == por_defecto).unwrap_or(0));
            debajo(caja, &unidad);
            Box::new(CtrlUnidad { numero, unidad, unidades })
        }
        Tipo::Opcion { opciones, fuente, editable: true, .. } => {
            rotulo(padre, caja, &etiqueta);
            let entrada = ComboBox::builder(padre).build();
            debajo(caja, &entrada);
            let control = Rc::new(CtrlEditable { entrada, opciones: opciones.clone(), fuente: *fuente, entorno: entorno.clone() });
            control.sugerir();
            // Las opciones que salen del proyecto (servicios, redes…)
            // cambian mientras se lo arma: se recalculan al entrar.
            let c = control.clone();
            teclas::al_enfocar(&control.entrada, move || c.sugerir());
            Box::new(control)
        }
        Tipo::Opcion { opciones, fuente, .. } => {
            rotulo(padre, caja, &etiqueta);
            let lista = Choice::builder(padre).build();
            debajo(caja, &lista);
            let control = Rc::new(CtrlLista {
                lista,
                valores: RefCell::new(Vec::new()),
                opciones: opciones.clone(),
                fuente: *fuente,
                requerido: campo.requerido,
                entorno: entorno.clone(),
            });
            control.rellenar("");
            let c = control.clone();
            teclas::al_enfocar(&control.lista, move || c.rellenar(&c.valor()));
            Box::new(control)
        }
        Tipo::SiNo => {
            let casilla = CheckBox::builder(padre).with_label(&etiqueta).build();
            caja.add(&casilla, 0, LADOS | SizerFlag::Top, estilo::MARGEN);
            Box::new(CtrlSiNo(casilla))
        }
        Tipo::Tri => {
            rotulo(padre, caja, &etiqueta);
            let lista = Choice::builder(padre).build();
            for opcion in [POR_DEFECTO, "Sí", "No"] {
                lista.append(opcion);
            }
            elegir(&lista, 0);
            debajo(caja, &lista);
            Box::new(CtrlTri(lista))
        }
        Tipo::Multiple { opciones, fuente } => {
            rotulo(padre, caja, &etiqueta);
            let lista = CheckListBox::builder(padre).with_size(Size::new(-1, ALTO_MULTIPLE)).build();
            debajo(caja, &lista);
            let control = Rc::new(CtrlMultiple { lista, opciones: opciones.clone(), fuente: *fuente, entorno: entorno.clone() });
            control.rellenar(&[]);
            if fuente.is_some() {
                // Las secciones del proyecto pueden haber cambiado.
                let c = control.clone();
                teclas::al_enfocar(&control.lista, move || c.rellenar(&c.marcadas()));
            }
            Box::new(control)
        }
        Tipo::PruebaSalud => {
            rotulo(padre, caja, &etiqueta);
            let tipo = Choice::builder(padre).build();
            tipo.append(SIN_ESPECIFICAR);
            for nombre in TIPOS_PRUEBA {
                tipo.append(nombre);
            }
            elegir(&tipo, 0);
            debajo(caja, &tipo);
            rotulo(padre, caja, R_COMANDO.trim_end_matches(':'));
            let comando = TextCtrl::builder(padre).build();
            debajo(caja, &comando);
            Box::new(CtrlPrueba { tipo, comando })
        }
        Tipo::Imagen => Box::new(CtrlImagen::crear(padre, caja, &etiqueta, entorno)),
        Tipo::Grupo(campos) => {
            let marco = StaticBox::builder(padre).with_label(&etiqueta).build();
            let grupo = StaticBoxSizerBuilder::new_with_box(&marco, Orientation::Vertical).build();
            let interior = BoxSizer::builder(Orientation::Vertical).build();
            let formulario = Formulario::crear(padre, &interior, campos, entorno);
            grupo.add_sizer(&interior, 0, SizerFlag::Expand | SizerFlag::Bottom, estilo::SEPARACION);
            caja.add_sizer(&grupo, 0, LADOS | SizerFlag::Expand | SizerFlag::Top, estilo::MARGEN);
            Box::new(CtrlGrupo(formulario))
        }
        Tipo::Pestanas(paginas) => {
            let cuaderno = Notebook::builder(padre).with_size(Size::new(PESTANAS.0, PESTANAS.1)).build();
            let mut formularios = Vec::new();
            for (i, (titulo, campos)) in paginas.iter().enumerate() {
                let pagina = ScrolledWindow::builder(&cuaderno).build();
                pagina.set_scroll_rate(PASO, PASO);
                let interior = BoxSizer::builder(Orientation::Vertical).build();
                formularios.push(Formulario::crear(&pagina, &interior, campos, entorno));
                interior.add_spacer(estilo::MARGEN);
                pagina.set_sizer(interior, true);
                cuaderno.add_page(&pagina, titulo, i == 0, None);
            }
            caja.add(&cuaderno, 1, SizerFlag::Expand | SizerFlag::All, estilo::MARGEN);
            Box::new(CtrlPestanas { cuaderno, formularios })
        }
        Tipo::ListaTexto { .. } | Tipo::Mapa { .. } | Tipo::ListaObjetos { .. } | Tipo::MapaObjetos { .. } => {
            Box::new(Coleccion::crear(padre, caja, campo, entorno))
        }
    }
}

struct CtrlTexto(TextCtrl);

impl Control for CtrlTexto {
    fn leer(&self) -> Crudo {
        texto(self.0.get_value())
    }

    fn poner(&self, crudo: &Crudo) {
        self.0.set_value(crudo.texto());
    }

    fn enfocar(&self, _: &[&str], _: Option<&str>) {
        self.0.set_focus();
    }
}

struct CtrlUnidad {
    numero: TextCtrl,
    unidad: Choice,
    unidades: &'static [&'static str],
}

impl Control for CtrlUnidad {
    fn leer(&self) -> Crudo {
        let unidad = self.unidad.get_selection().and_then(|lugar| self.unidades.get(lugar as usize)).copied().unwrap_or_default();
        let mut crudo = Crudo::default();
        crudo.poner("numero", texto(self.numero.get_value()));
        crudo.poner("unidad", texto(unidad));
        crudo
    }

    fn poner(&self, crudo: &Crudo) {
        self.numero.set_value(crudo.obtener("numero").texto());
        if let Some(lugar) = self.unidades.iter().position(|unidad| *unidad == crudo.obtener("unidad").texto()) {
            elegir(&self.unidad, lugar);
        }
    }

    fn enfocar(&self, _: &[&str], _: Option<&str>) {
        self.numero.set_focus();
    }
}

/// Una lista en la que también se puede escribir.
struct CtrlEditable {
    entrada: ComboBox,
    opciones: Vec<&'static str>,
    fuente: Option<Fuente>,
    entorno: Rc<Entorno>,
}

impl CtrlEditable {
    fn sugerir(&self) {
        let opciones = self.entorno.opciones(&self.opciones, self.fuente);
        if self.entrada.get_strings() == opciones {
            return;
        }
        // Cambiar la lista borra lo escrito: se repone.
        let escrito = self.entrada.get_value();
        let opciones: Vec<&str> = opciones.iter().map(String::as_str).collect();
        self.entrada.set_items(&opciones);
        self.entrada.change_value(&escrito);
    }
}

impl Control for Rc<CtrlEditable> {
    fn leer(&self) -> Crudo {
        texto(self.entrada.get_value())
    }

    fn poner(&self, crudo: &Crudo) {
        self.entrada.change_value(crudo.texto());
    }

    fn enfocar(&self, _: &[&str], _: Option<&str>) {
        self.entrada.set_focus();
    }
}

/// Una lista cerrada.
struct CtrlLista {
    lista: Choice,
    /// El valor de cada renglón.
    valores: RefCell<Vec<String>>,
    opciones: Vec<&'static str>,
    fuente: Option<Fuente>,
    requerido: bool,
    entorno: Rc<Entorno>,
}

impl CtrlLista {
    fn valor(&self) -> String {
        let lugar = self.lista.get_selection().map(|lugar| lugar as usize);
        lugar.and_then(|lugar| self.valores.borrow().get(lugar).cloned()).unwrap_or_default()
    }

    /// Rehace la lista con las opciones de ahora y deja elegido `actual`.
    fn rellenar(&self, actual: &str) {
        let opciones = opciones_lista(&self.entorno.opciones(&self.opciones, self.fuente), actual, self.requerido);
        let valores: Vec<String> = opciones.iter().map(|(valor, _)| valor.clone()).collect();
        if *self.valores.borrow() != valores || self.lista.get_count() as usize != valores.len() {
            self.lista.clear();
            for (_, texto) in &opciones {
                self.lista.append(texto);
            }
        }
        elegir(&self.lista, valores.iter().position(|valor| valor == actual).unwrap_or(0));
        self.valores.replace(valores);
    }
}

impl Control for Rc<CtrlLista> {
    fn leer(&self) -> Crudo {
        texto(self.valor())
    }

    fn poner(&self, crudo: &Crudo) {
        self.rellenar(crudo.texto());
    }

    fn enfocar(&self, _: &[&str], _: Option<&str>) {
        self.lista.set_focus();
    }
}

struct CtrlSiNo(CheckBox);

impl Control for CtrlSiNo {
    fn leer(&self) -> Crudo {
        Crudo::Logico(self.0.is_checked())
    }

    fn poner(&self, crudo: &Crudo) {
        self.0.set_value(crudo.marcado());
    }

    fn enfocar(&self, _: &[&str], _: Option<&str>) {
        self.0.set_focus();
    }
}

const TRI: [&str; 3] = ["", "si", "no"];

struct CtrlTri(Choice);

impl Control for CtrlTri {
    fn leer(&self) -> Crudo {
        texto(self.0.get_selection().and_then(|lugar| TRI.get(lugar as usize)).copied().unwrap_or_default())
    }

    fn poner(&self, crudo: &Crudo) {
        elegir(&self.0, TRI.iter().position(|valor| *valor == crudo.texto()).unwrap_or(0));
    }

    fn enfocar(&self, _: &[&str], _: Option<&str>) {
        self.0.set_focus();
    }
}

struct CtrlMultiple {
    lista: CheckListBox,
    opciones: Vec<&'static str>,
    fuente: Option<Fuente>,
    entorno: Rc<Entorno>,
}

impl CtrlMultiple {
    fn renglones(&self) -> Vec<String> {
        (0..self.lista.get_count() as usize).filter_map(|lugar| self.lista.get_string(lugar)).collect()
    }

    fn marcadas(&self) -> Vec<String> {
        let marcada = |lugar: &usize| self.lista.is_checked(*lugar as u32);
        (0..self.lista.get_count() as usize).filter(marcada).filter_map(|lugar| self.lista.get_string(lugar)).collect()
    }

    /// Rehace la lista con las opciones de ahora; lo marcado sigue aunque
    /// ya no esté entre ellas.
    fn rellenar(&self, marcadas: &[String]) {
        let opciones = sin_repetir(&[&self.entorno.opciones(&self.opciones, self.fuente), marcadas]);
        if self.renglones() != opciones {
            self.lista.clear();
            for opcion in &opciones {
                self.lista.append(opcion);
            }
        }
        for (lugar, opcion) in opciones.iter().enumerate() {
            self.lista.check(lugar as u32, marcadas.contains(opcion));
        }
    }
}

impl Control for Rc<CtrlMultiple> {
    fn leer(&self) -> Crudo {
        Crudo::Marcadas(self.marcadas())
    }

    fn poner(&self, crudo: &Crudo) {
        self.rellenar(crudo.marcadas());
    }

    fn enfocar(&self, _: &[&str], _: Option<&str>) {
        self.lista.set_focus();
    }
}

struct CtrlPrueba {
    tipo: Choice,
    comando: TextCtrl,
}

impl Control for CtrlPrueba {
    fn leer(&self) -> Crudo {
        // El primer renglón es «(sin especificar)».
        let lugar = self.tipo.get_selection().unwrap_or(0) as usize;
        let tipo = lugar.checked_sub(1).and_then(|lugar| TIPOS_PRUEBA.get(lugar)).copied().unwrap_or_default();
        let mut crudo = Crudo::default();
        crudo.poner("tipo", texto(tipo));
        crudo.poner("comando", texto(self.comando.get_value()));
        crudo
    }

    fn poner(&self, crudo: &Crudo) {
        let tipo = crudo.obtener("tipo").texto();
        elegir(&self.tipo, TIPOS_PRUEBA.iter().position(|nombre| *nombre == tipo).map_or(0, |lugar| lugar + 1));
        self.comando.set_value(crudo.obtener("comando").texto());
    }

    fn enfocar(&self, _: &[&str], parte: Option<&str>) {
        if parte == Some("comando") { self.comando.set_focus() } else { self.tipo.set_focus() }
    }
}

/// La imagen y su versión. Las versiones se piden a Docker Hub cuando se
/// deja de escribir el nombre.
struct Imagen {
    nombre: ComboBox,
    version: ComboBox,
    aviso: StaticText,
    /// La imagen de la que se pidieron las versiones por última vez.
    pedida: RefCell<Option<String>>,
    /// Falso cuando el diálogo ya se cerró.
    vivo: Rc<std::cell::Cell<bool>>,
    entorno: Rc<Entorno>,
}

struct CtrlImagen(Rc<Imagen>);

impl CtrlImagen {
    fn crear(padre: &impl WxWidget, caja: &BoxSizer, etiqueta: &str, entorno: &Rc<Entorno>) -> Self {
        rotulo(padre, caja, etiqueta);
        let nombres: Vec<&str> = entorno.asistente.nombres_imagen.iter().map(String::as_str).collect();
        let nombre = ComboBox::builder(padre).with_string_choices(&nombres).build();
        debajo(caja, &nombre);
        rotulo(padre, caja, R_VERSION.trim_end_matches(':'));
        let version = ComboBox::builder(padre).build();
        debajo(caja, &version);
        let aviso = StaticText::builder(padre).with_label("").build();
        caja.add(&aviso, 0, LADOS | SizerFlag::Expand | SizerFlag::Top, estilo::SEPARACION / 2);
        let reloj = Rc::new(Reloj::nuevo(&nombre));
        let imagen =
            Rc::new(Imagen { nombre, version, aviso, pedida: RefCell::new(None), vivo: reloj.vivo(), entorno: entorno.clone() });

        let i = imagen.clone();
        reloj.on_tick(move |_| i.cargar_versiones());
        // Al escribir se espera a que se pare, así no se pide una lista a
        // Docker Hub por cada letra.
        imagen.nombre.on_text_updated(move |_| reloj.start(RETARDO_VERSIONES, true));
        let (i, n) = (imagen.clone(), imagen.nombre);
        n.on_selection_changed(move |_| i.cargar_versiones());
        Self(imagen)
    }
}

impl Imagen {
    fn avisar(&self, texto: &str) {
        if self.aviso.get_label() != texto {
            self.aviso.set_label(texto);
        }
        if !texto.is_empty() {
            self.entorno.anunciador.anunciar(texto);
        }
    }

    fn cargar_versiones(self: &Rc<Self>) {
        let Some(nombre) = imagen_para_versiones(&self.nombre.get_value()) else {
            return;
        };
        if self.pedida.borrow().as_deref() == Some(nombre.as_str()) {
            return;
        }
        self.pedida.replace(Some(nombre.clone()));
        self.avisar(BUSCANDO);
        let (imagenes, oficiales) = (self.entorno.asistente.servidor.imagenes.clone(), self.entorno.asistente.oficiales.clone());
        let (yo, pedida) = (self.clone(), nombre.clone());
        hilo::en_fondo(
            move || operaciones::versiones(Hub::global(), &imagenes, &oficiales, &nombre),
            move |datos| {
                // Mientras llegaba la respuesta pudo cerrarse el diálogo o
                // elegirse otra imagen.
                if !yo.vivo.get() || yo.pedida.borrow().as_deref() != Some(pedida.as_str()) {
                    return;
                }
                let escrita = yo.version.get_value();
                let versiones: Vec<&str> = datos.versiones.iter().map(String::as_str).collect();
                yo.version.set_items(&versiones);
                let version = if escrita.is_empty() { version_propuesta(&datos.versiones).unwrap_or_default() } else { &escrita };
                yo.version.change_value(version);
                yo.avisar(&datos.aviso);
            },
        );
    }
}

impl Control for CtrlImagen {
    fn leer(&self) -> Crudo {
        let mut crudo = Crudo::default();
        crudo.poner("nombre", texto(self.0.nombre.get_value()));
        crudo.poner("version", texto(self.0.version.get_value()));
        crudo
    }

    fn poner(&self, crudo: &Crudo) {
        self.0.nombre.change_value(crudo.obtener("nombre").texto());
        self.0.version.change_value(crudo.obtener("version").texto());
        self.0.cargar_versiones();
    }

    fn enfocar(&self, _: &[&str], parte: Option<&str>) {
        if parte == Some("version") { self.0.version.set_focus() } else { self.0.nombre.set_focus() }
    }
}

struct CtrlGrupo(Rc<Formulario>);

impl Control for CtrlGrupo {
    fn leer(&self) -> Crudo {
        self.0.leer()
    }

    fn poner(&self, crudo: &Crudo) {
        self.0.poner(crudo);
    }

    fn enfocar(&self, ruta: &[&str], parte: Option<&str>) {
        self.0.enfocar(ruta, parte);
    }
}

/// Campos del mismo objeto repartidos en pestañas.
struct CtrlPestanas {
    cuaderno: Notebook,
    formularios: Vec<Rc<Formulario>>,
}

impl Control for CtrlPestanas {
    fn leer(&self) -> Crudo {
        let mut crudo = Crudo::Mapa(Default::default());
        for formulario in &self.formularios {
            if let Crudo::Mapa(pares) = formulario.leer() {
                for (clave, valor) in pares {
                    crudo.poner(&clave, valor);
                }
            }
        }
        crudo
    }

    fn poner(&self, crudo: &Crudo) {
        for formulario in &self.formularios {
            formulario.poner(crudo);
        }
    }

    fn enfocar(&self, ruta: &[&str], parte: Option<&str>) {
        let lugar = ruta.first().and_then(|clave| self.formularios.iter().position(|formulario| formulario.tiene(clave))).unwrap_or(0);
        if self.cuaderno.selection() != lugar as i32 {
            self.cuaderno.set_selection(lugar);
        }
        if let Some(formulario) = self.formularios.get(lugar) {
            formulario.enfocar(ruta, parte);
        }
    }

    fn cuaderno(&self) -> Option<Notebook> {
        Some(self.cuaderno)
    }
}
