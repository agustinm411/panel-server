//! El formulario del correo: un control por cada campo del esquema
//! (`nucleo::correo::esquema`), repartidos en pestañas.
//!
//! Los campos con condición (`si`) se muestran solo cuando se cumple: la
//! pregunta de arriba (por ejemplo, cómo se obtiene el certificado) decide
//! qué se ve debajo. Validar y decidir qué se escribe es de `nucleo` y
//! `remoto`; aquí solo se lee y se pone lo que hay en los controles.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::{Rc, Weak};

use nucleo::correo::esquema::{Campo, Opciones, SEGURIDAD_RELAY, Tipo, USOS_RELAY};
use nucleo::correo::lectura::{Fuentes, Notas};
use nucleo::correo::valores::{Relay, Valor, Valores, cumple};
use wxdragon::prelude::*;
use wxdragon::widgets::scrolled_window::ScrollBarConfig;

use crate::anuncio::Anunciador;
use crate::estilo;

mod controles;
mod relays;
#[cfg(test)]
mod tests;

pub const SIN_ESPECIFICAR: &str = "(sin especificar)";
pub const COLUMNAS_RELAY: [&str; 6] = ["Uso", "Servidor", "Puerto", "Seguridad", "Usuario", "Se aplica a"];
const SIN_DATO: &str = "—";
const PASO: i32 = 10;

// ---- Lo que no depende de la ventana ----

/// Las opciones de un campo: las fijas y las que da el servidor. Si
/// dependen de otro campo, las del valor que ese tiene en `valores`.
pub fn opciones_de(campo: &Campo, fuentes: Option<&Fuentes>, valores: &Valores) -> Opciones {
    let (fijas, fuente, segun) = match &campo.tipo {
        Tipo::Opcion { opciones, fuente, segun, .. } => (opciones.clone(), *fuente, *segun),
        Tipo::Multiple { opciones, fuente, .. } => (opciones.clone(), *fuente, None),
        Tipo::Radio { opciones } => (opciones.clone(), None, None),
        Tipo::Texto { sugerencia } => (Vec::new(), *sugerencia, None),
        _ => return Vec::new(),
    };
    let mut todas = fijas;
    if let (Some(fuente), Some(fuentes)) = (fuente, fuentes) {
        todas.extend(fuentes.lista(fuente, segun.map_or("", |clave| valores.texto(clave))));
    }
    todas
}

/// Los renglones de una lista cerrada: sin nada elegido (o sin opciones)
/// se puede dejar sin especificar, y lo ya elegido sigue aunque no esté
/// entre las opciones.
pub fn opciones_lista(opciones: &[(String, String)], actual: &str) -> Opciones {
    let mut lista = Opciones::new();
    if actual.is_empty() || opciones.is_empty() {
        lista.push((String::new(), SIN_ESPECIFICAR.to_owned()));
    }
    lista.extend(opciones.iter().cloned());
    if !actual.is_empty() && !opciones.iter().any(|(valor, _)| valor == actual) {
        lista.push((actual.to_owned(), actual.to_owned()));
    }
    lista
}

/// Las respuestas de una pregunta, limitadas a las `permitidas`. Si el
/// servidor tiene un valor que no está entre ellas, se muestra como una
/// más.
pub fn con_actual(opciones: &[(String, String)], actual: &str, permitidas: Option<&[String]>) -> Opciones {
    let mut lista: Opciones =
        opciones.iter().filter(|(valor, _)| permitidas.is_none_or(|permitidas| permitidas.contains(valor))).cloned().collect();
    if !actual.is_empty() && !lista.iter().any(|(valor, _)| valor == actual) {
        lista.push((actual.to_owned(), format!("Valor actual: {actual}")));
    }
    lista
}

/// La respuesta que queda elegida: la actual o, si ya no se permite, la
/// primera de las permitidas.
pub fn elegida(opciones: &[(String, String)], actual: &str, permitidas: Option<&[String]>) -> String {
    match permitidas {
        Some(permitidas) if !permitidas.iter().any(|valor| valor == actual) => {
            opciones.iter().map(|(valor, _)| valor).find(|valor| permitidas.contains(valor)).cloned().unwrap_or_default()
        }
        _ => actual.to_owned(),
    }
}

/// Los usos que puede tener un relay, según lo que se contestó arriba.
pub fn usos_relay(valores: &Valores) -> Vec<String> {
    let mut usos = vec!["principal".to_owned()];
    if valores.texto("relay_modo") != "uno" {
        usos.extend(valores.lista("relay_criterios").iter().cloned());
    }
    usos
}

fn etiqueta(opciones: &[(&str, &str)], valor: &str) -> String {
    opciones.iter().find(|(clave, _)| *clave == valor).map_or(valor, |(_, texto)| texto).to_owned()
}

/// Las celdas de un relay en la tabla.
pub fn fila_relay(relay: &Relay, modo: &str) -> Vec<String> {
    // Con un solo relay no hay nada que elegir: sale todo por él.
    let uso = if modo == "uno" { "principal" } else { relay.uso.as_str() };
    let aplica = match relay.uso.as_str() {
        "remitente" => relay.aplica.as_str(),
        "destino" => relay.dominios.as_str(),
        _ => "",
    };
    let o_raya = |texto: &str| if texto.is_empty() { SIN_DATO.to_owned() } else { texto.to_owned() };
    vec![
        etiqueta(USOS_RELAY, uso),
        relay.servidor.clone(),
        relay.puerto.clone(),
        etiqueta(SEGURIDAD_RELAY, &relay.seguridad),
        if relay.autenticar { o_raya(&relay.usuario) } else { SIN_DATO.to_owned() },
        o_raya(aplica),
    ]
}

/// El relay que se propone al añadir uno: con el último de los usos.
pub fn relay_nuevo(usos: &[String]) -> Relay {
    let mut relay = Relay::default();
    relay.uso = usos.last().cloned().unwrap_or_else(|| "principal".to_owned());
    relay.puerto = "587".to_owned();
    relay.seguridad = "starttls".to_owned();
    relay.autenticar = true;
    relay
}

/// Lo que le falta a un relay para aceptarlo: (campo, mensaje).
pub fn problema_relay(relay: &Relay, tenia_clave: bool) -> Option<(&'static str, &'static str)> {
    if relay.servidor.trim().is_empty() {
        Some(("servidor", "Escriba el nombre o la IP del relay."))
    } else if relay.autenticar && relay.usuario.trim().is_empty() {
        Some(("usuario", "Escriba el usuario."))
    } else if relay.autenticar && relay.clave.is_empty() && !tenia_clave {
        Some(("clave", "Escriba la contraseña."))
    } else if relay.uso == "remitente" && relay.aplica.trim().is_empty() {
        Some(("aplica", "Indique los remitentes."))
    } else if relay.uso == "destino" && relay.dominios.trim().is_empty() {
        Some(("dominios", "Indique los dominios."))
    } else {
        None
    }
}

/// Los valores de un relay para su formulario. La contraseña no se
/// muestra: si no se escribe otra, sigue la que tenía.
pub fn valores_de_relay(relay: &Relay) -> Valores {
    let mut v = Valores::default();
    v.poner_texto("uso", relay.uso.as_str());
    v.poner_texto("servidor", relay.servidor.as_str());
    v.poner_texto("puerto", relay.puerto.as_str());
    v.poner_texto("seguridad", relay.seguridad.as_str());
    v.poner("autenticar", Valor::Logico(relay.autenticar));
    v.poner_texto("usuario", relay.usuario.as_str());
    v.poner_texto("clave", "");
    v.poner_texto("aplica", relay.aplica.as_str());
    v.poner_texto("dominios", relay.dominios.as_str());
    v
}

/// El relay con lo que se rellenó en su formulario.
pub fn relay_de(valores: &Valores, anterior: &Relay) -> Relay {
    let mut relay = anterior.clone();
    relay.uso = valores.texto("uso").to_owned();
    relay.servidor = valores.texto("servidor").trim().to_owned();
    relay.puerto = valores.texto("puerto").trim().to_owned();
    relay.seguridad = valores.texto("seguridad").to_owned();
    relay.autenticar = valores.logico("autenticar");
    relay.usuario = valores.texto("usuario").trim().to_owned();
    if !valores.texto("clave").is_empty() {
        relay.clave = valores.texto("clave").to_owned();
    }
    relay.aplica = valores.texto("aplica").trim().to_owned();
    relay.dominios = valores.texto("dominios").trim().to_owned();
    relay
}

/// El rótulo de una contraseña o un token: el valor guardado nunca
/// llega, solo se dice si lo hay.
pub fn rotulo_secreto(etiqueta: &str, guardado: bool) -> String {
    if guardado { format!("{etiqueta} (guardada)") } else { etiqueta.to_owned() }
}

/// Lo marcado más el valor que se agrega a mano, y lo que se anuncia.
pub fn marcadas_con(marcadas: &[String], nuevo: &str) -> Option<(Vec<String>, String)> {
    let nuevo = nuevo.trim();
    if nuevo.is_empty() {
        return None;
    }
    let mut todas = marcadas.to_vec();
    if !todas.iter().any(|valor| valor == nuevo) {
        todas.push(nuevo.to_owned());
    }
    Some((todas, format!("«{nuevo}» agregado y marcado.")))
}

/// Un texto que va en un rótulo: sin teclas de acceso por accidente.
fn literal(texto: &str) -> String {
    texto.replace('&', "&&")
}

// ---- El formulario ----

/// Lo que comparten los controles: lo que dio el servidor la última vez
/// que se lo leyó.
pub struct Entorno {
    pub anunciador: Anunciador,
    fuentes: RefCell<Option<Fuentes>>,
    notas: RefCell<Option<Notas>>,
    /// Las claves de los secretos que el servidor ya tiene guardados.
    secretos: RefCell<Vec<String>>,
}

impl Entorno {
    pub fn nuevo(anunciador: Anunciador) -> Rc<Self> {
        Rc::new(Self { anunciador, fuentes: RefCell::new(None), notas: RefCell::new(None), secretos: RefCell::new(Vec::new()) })
    }

    /// Lo que se acaba de leer del servidor.
    pub fn poner(&self, fuentes: Fuentes, notas: Notas, secretos: Vec<String>) {
        self.fuentes.replace(Some(fuentes));
        self.notas.replace(Some(notas));
        self.secretos.replace(secretos);
    }

    fn guardados(&self, secretos: Vec<String>) {
        self.secretos.replace(secretos);
    }

    fn opciones(&self, campo: &Campo, valores: &Valores) -> Opciones {
        opciones_de(campo, self.fuentes.borrow().as_ref(), valores)
    }

    fn nota(&self, clave: &str, valores: &Valores) -> String {
        self.notas.borrow().as_ref().map(|notas| notas.texto(clave, valores)).unwrap_or_default()
    }

    fn guardado(&self, clave: &str) -> bool {
        self.secretos.borrow().iter().any(|guardada| guardada == clave)
    }
}

/// Las partes de un control en la ventana: para mostrarlo, ocultarlo o
/// deshabilitarlo entero, con su rótulo y su ayuda.
#[derive(Default)]
pub struct Piezas {
    mostrar: Vec<Box<dyn Fn(bool)>>,
    habilitar: Vec<Box<dyn Fn(bool)>>,
}

impl Piezas {
    /// Una parte que solo se muestra u oculta (un rótulo).
    fn fija<W: WxWidget + Copy + 'static>(&mut self, parte: &W) {
        let parte = *parte;
        self.mostrar.push(Box::new(move |visible| {
            parte.show(visible);
        }));
    }

    /// Una parte que además se deshabilita durante una tarea.
    fn activa<W: WxWidget + Copy + 'static>(&mut self, parte: &W) {
        self.fija(parte);
        let parte = *parte;
        self.habilitar.push(Box::new(move |activo| {
            parte.enable(activo);
        }));
    }
}

/// Un control del formulario.
pub trait Control {
    /// Lo que tiene; `None` si no lleva valor (una nota, un botón).
    fn leer(&self) -> Option<Valor> {
        None
    }
    /// Pone el valor de su campo, que está en `valores`.
    fn poner(&self, _valores: &Valores) {}
    /// Recalcula lo que depende de otros campos. `origen` es el campo
    /// que cambió, si se sabe.
    fn actualizar(&self, _origen: Option<&str>, _valores: &Valores) {}
    /// No tiene nada que mostrar ahora.
    fn vacia(&self) -> bool {
        false
    }
    /// Lleva el foco al control (en la tabla de relays, a ese relay).
    fn enfocar(&self, indice: Option<usize>);
    /// Limita las respuestas de una pregunta.
    fn limitar(&self, _permitidas: &[String]) {}
    /// Después de volver a habilitar el formulario.
    fn habilitado(&self) {}
}

/// Avisa de que el usuario cambió el campo de esa clave.
type Aviso = Rc<dyn Fn(&str)>;

/// Lo que un control necesita para crearse.
pub struct Lugar<'a, P: WxWidget> {
    padre: &'a P,
    caja: &'a BoxSizer,
    entorno: &'a Rc<Entorno>,
    /// El usuario cambió algo en el campo.
    cambio: Aviso,
    /// Se pulsó el botón del campo.
    accion: Aviso,
}

struct Entrada {
    campo: Campo,
    pagina: usize,
    control: Box<dyn Control>,
    piezas: Piezas,
    visible: Cell<bool>,
}

struct Pagina {
    marco: ScrolledWindow,
    contenido: Panel,
}

pub struct Formulario {
    cuaderno: Option<Notebook>,
    paginas: Vec<Pagina>,
    entradas: Vec<Entrada>,
    entorno: Rc<Entorno>,
    /// Campos que no se muestran aunque su condición se cumpla.
    ocultos: RefCell<BTreeSet<String>>,
    /// Mientras se ponen valores, los controles no avisan de cambios.
    poniendo: Cell<bool>,
    al_accion: RefCell<Option<Rc<dyn Fn(&str)>>>,
}

impl Formulario {
    /// Crea los controles dentro de `padre` y los agrega a `caja`. Con
    /// más de una página van en pestañas.
    pub fn crear<P: WxWidget>(padre: &P, caja: &BoxSizer, paginas: &[(&str, Vec<Campo>)], entorno: &Rc<Entorno>) -> Rc<Self> {
        let enlace: Rc<RefCell<Weak<Formulario>>> = Rc::default();
        let e = enlace.clone();
        let cambio: Aviso = Rc::new(move |clave| {
            if let Some(formulario) = e.borrow().upgrade() {
                formulario.al_cambiar(clave);
            }
        });
        let e = enlace.clone();
        let accion: Aviso = Rc::new(move |clave| {
            let atender = e.borrow().upgrade().and_then(|formulario| formulario.al_accion.borrow().clone());
            if let Some(atender) = atender {
                atender(clave);
            }
        });

        let cuaderno = (paginas.len() > 1).then(|| Notebook::builder(padre).build());
        let mut hechas = Vec::new();
        let mut entradas = Vec::new();
        for (i, (titulo, campos)) in paginas.iter().enumerate() {
            // La página puede no caber entera: se desplaza.
            let marco = match &cuaderno {
                Some(cuaderno) => ScrolledWindow::builder(cuaderno).build(),
                None => ScrolledWindow::builder(padre).build(),
            };
            marco.set_scroll_rate(PASO, PASO);
            let contenido = Panel::builder(&marco).build();
            let columna = BoxSizer::builder(Orientation::Vertical).build();
            for campo in campos {
                let lugar = Lugar { padre: &contenido, caja: &columna, entorno, cambio: cambio.clone(), accion: accion.clone() };
                let (control, piezas) = controles::crear(lugar, campo);
                entradas.push(Entrada { campo: campo.clone(), pagina: i, control, piezas, visible: Cell::new(true) });
            }
            columna.add_spacer(estilo::MARGEN);
            contenido.set_sizer(columna, true);
            let exterior = BoxSizer::builder(Orientation::Vertical).build();
            exterior.add(&contenido, 0, SizerFlag::Expand, 0);
            marco.set_sizer(exterior, true);
            match &cuaderno {
                Some(cuaderno) => {
                    cuaderno.add_page(&marco, titulo, i == 0, None);
                }
                None => {
                    caja.add(&marco, 1, SizerFlag::Expand, 0);
                }
            }
            hechas.push(Pagina { marco, contenido });
        }
        if let Some(cuaderno) = &cuaderno {
            caja.add(cuaderno, 1, SizerFlag::Expand | SizerFlag::All, estilo::MARGEN);
        }

        let formulario = Rc::new(Self {
            cuaderno,
            paginas: hechas,
            entradas,
            entorno: entorno.clone(),
            ocultos: RefCell::default(),
            poniendo: Cell::new(false),
            al_accion: RefCell::new(None),
        });
        enlace.replace(Rc::downgrade(&formulario));
        formulario.actualizar(None);
        formulario
    }

    pub fn entorno(&self) -> &Rc<Entorno> {
        &self.entorno
    }

    /// Lo que hay en todos los campos, se vean o no.
    pub fn leer(&self) -> Valores {
        let mut valores = Valores::default();
        for entrada in &self.entradas {
            if let Some(valor) = entrada.control.leer() {
                valores.poner(&entrada.campo.clave, valor);
            }
        }
        valores
    }

    pub fn poner(&self, valores: &Valores) {
        self.poniendo.set(true);
        for entrada in &self.entradas {
            entrada.control.poner(valores);
        }
        self.poniendo.set(false);
        self.actualizar(None);
    }

    fn al_cambiar(&self, clave: &str) {
        if !self.poniendo.get() {
            self.actualizar(Some(clave));
        }
    }

    /// Recalcula lo que depende de otros campos: qué se ve, las opciones
    /// que cambian según otro campo y los textos.
    pub fn actualizar(&self, origen: Option<&str>) {
        let anterior = self.poniendo.replace(true);
        let mut valores = self.leer();
        for entrada in &self.entradas {
            entrada.control.actualizar(origen, &valores);
        }
        if origen.is_some() {
            // Un campo pudo cambiar de valor al cambiar sus opciones.
            valores = self.leer();
        }
        self.poniendo.set(anterior);

        let mut cambiadas = BTreeSet::new();
        for entrada in &self.entradas {
            let visible = cumple(&entrada.campo.si, &valores) && !entrada.control.vacia() && !self.ocultos.borrow().contains(&entrada.campo.clave);
            if visible != entrada.visible.get() {
                entrada.visible.set(visible);
                for mostrar in &entrada.piezas.mostrar {
                    mostrar(visible);
                }
                cambiadas.insert(entrada.pagina);
            }
        }
        for pagina in cambiadas {
            self.recolocar(pagina);
        }
    }

    /// Dice a la página cuánto ocupa ahora su contenido: de eso sale
    /// cuánto hay para desplazar.
    fn recolocar(&self, pagina: usize) {
        let Some(pagina) = self.paginas.get(pagina) else { return };
        pagina.contenido.layout();
        let ocupa = pagina.contenido.get_best_size();
        let pasos = |puntos: i32| (puntos + PASO - 1) / PASO;
        let (x, y) = pagina.marco.get_view_start();
        pagina.marco.set_scrollbars(ScrollBarConfig {
            pixels_per_unit_x: PASO,
            pixels_per_unit_y: PASO,
            no_units_x: pasos(ocupa.width),
            no_units_y: pasos(ocupa.height),
            x_pos: x,
            y_pos: y,
            no_refresh: false,
        });
        pagina.marco.layout();
    }

    /// Recoloca todas las páginas: después de mostrar la ventana.
    pub fn recolocar_todo(&self) {
        for pagina in 0..self.paginas.len() {
            self.recolocar(pagina);
        }
    }

    fn entrada(&self, clave: &str) -> Option<&Entrada> {
        self.entradas.iter().find(|entrada| entrada.campo.clave == clave)
    }

    /// Lleva el foco al campo: cambia de pestaña si hace falta. Si el
    /// campo no se ve, el foco queda en las pestañas.
    pub fn enfocar(&self, clave: &str, indice: Option<usize>) {
        let Some(entrada) = self.entrada(clave) else { return };
        self.elegir_pagina(entrada.pagina);
        if entrada.visible.get() {
            entrada.control.enfocar(indice);
        } else if let Some(cuaderno) = &self.cuaderno {
            cuaderno.set_focus();
        }
    }

    /// Lleva el foco al primer campo que se ve de la página elegida.
    pub fn enfocar_primero(&self) {
        let pagina = self.pagina();
        if let Some(entrada) = self.entradas.iter().find(|entrada| entrada.pagina == pagina && entrada.visible.get() && entrada.control.leer().is_some()) {
            entrada.control.enfocar(None);
        }
    }

    /// Deja de mostrar un campo, se cumpla o no su condición.
    pub fn ocultar(&self, clave: &str) {
        self.ocultos.borrow_mut().insert(clave.to_owned());
        self.actualizar(None);
    }

    /// Limita las respuestas de la pregunta de esa clave.
    pub fn limitar(&self, clave: &str, permitidas: &[String]) {
        if let Some(entrada) = self.entrada(clave) {
            entrada.control.limitar(permitidas);
        }
        self.actualizar(Some(clave));
    }

    /// Dice qué secretos tiene guardados el servidor.
    pub fn guardados(&self, secretos: Vec<String>) {
        self.entorno.guardados(secretos);
    }

    pub fn cuaderno(&self) -> Option<Notebook> {
        self.cuaderno
    }

    pub fn pagina(&self) -> usize {
        self.cuaderno.map_or(0, |cuaderno| usize::try_from(cuaderno.selection()).unwrap_or(0))
    }

    pub fn elegir_pagina(&self, pagina: usize) {
        if let Some(cuaderno) = &self.cuaderno
            && pagina < self.paginas.len()
            && self.pagina() != pagina
        {
            cuaderno.set_selection(pagina);
        }
    }

    /// Mientras corre una tarea no se puede cambiar nada.
    pub fn habilitar(&self, activo: bool) {
        for entrada in &self.entradas {
            for habilitar in &entrada.piezas.habilitar {
                habilitar(activo);
            }
            if activo {
                entrada.control.habilitado();
            }
        }
    }

    /// Qué hacer cuando se pulsa el botón de un campo de acción.
    pub fn al_accion(&self, atender: impl Fn(&str) + 'static) {
        self.al_accion.replace(Some(Rc::new(atender)));
    }
}
