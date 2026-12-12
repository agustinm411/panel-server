//! Los diálogos de usuarios y grupos: el formulario de alta y modificación,
//! y la pregunta antes de eliminar un usuario.
//!
//! El formulario se arma con la tabla de `nucleo::formularios_cuentas`, y
//! con ella se rehace, en cada cambio, el comando que se va a ejecutar. Lo
//! que devuelve son los valores: el comando definitivo lo arma el servidor
//! de operaciones, después de volver a leer las cuentas.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use nucleo::formularios_cuentas::{self as formularios, Bandera, Datos, Formulario, Tipo, Valores};
use remoto::operaciones::usuarios::Solicitud;
use wxdragon::keycode::{WXK_NUMPAD_ENTER, WXK_RETURN, WXK_SPACE};
use wxdragon::prelude::*;
use zeroize::Zeroizing;

use crate::anuncio::Anunciador;
use crate::{dialogos, estilo, hilo, teclas};

#[cfg(test)]
mod tests;

const R_CLAVE: &str = "C&ontraseña:";
const R_CLAVE_NUEVA: &str = "C&ontraseña nueva:";
const R_REPETIR: &str = "&Repetir contraseña:";
const R_PRIMARIO: &str = "Grupo &primario:";
const R_FILTRO_SECUNDARIOS: &str = "&Filtrar grupos secundarios:";
const R_SECUNDARIOS: &str = "&Grupos secundarios:";
const R_FILTRO_MIEMBROS: &str = "&Filtrar miembros:";
const R_MIEMBROS: &str = "&Miembros:";
const R_COMANDO: &str = "Comando que se e&jecutará:";
const R_ACEPTAR: &str = "&Aceptar";

/// Lo que se elige como grupo primario, en un alta, para no elegir.
const SIN_PRIMARIO: &str = "El que elija el sistema";

/// Ancho de cada columna del formulario y alto de la lista con casillas.
const ANCHO_COLUMNA: i32 = 330;
const ALTO_LISTA: i32 = 130;

/// El rótulo, con su tecla de acceso, de un campo del formulario.
pub fn rotulo_campo(tipo: Tipo, clave: &str) -> &'static str {
    match (clave, tipo) {
        ("username", Tipo::UsuarioModificar) => "&Usuario:",
        ("username", _) => "&Nombre de usuario:",
        ("groupname", Tipo::GrupoModificar) => "&Grupo:",
        ("groupname", _) => "&Nombre del grupo:",
        ("newname", _) => "&Nuevo nombre:",
        ("uid", _) => "U&ID:",
        ("gid", _) => "G&ID:",
        ("home", _) => "&Directorio personal:",
        ("shell", _) => "&Shell:",
        ("comment", _) => "Co&mentario:",
        ("expire", _) => "&Expiración (AAAA-MM-DD):",
        _ => "",
    }
}

/// Las casillas dicen también qué opción del comando son.
pub fn rotulo_bandera(bandera: &Bandera) -> String {
    format!("{} ({})", bandera.etiqueta, bandera.bandera)
}

/// Lo que queda a la vista de una lista con casillas al filtrarla: lo que
/// coincide, sin distinguir mayúsculas, y lo marcado.
pub fn visibles(opciones: &[String], marcadas: &BTreeSet<String>, filtro: &str) -> Vec<String> {
    let filtro = filtro.trim().to_lowercase();
    opciones
        .iter()
        .filter(|opcion| filtro.is_empty() || marcadas.contains(*opcion) || opcion.to_lowercase().contains(&filtro))
        .cloned()
        .collect()
}

/// Las opciones de la lista: las disponibles y, al final, lo que venía
/// marcado y no está entre ellas.
pub fn con_marcadas(disponibles: &[String], marcadas: &[String]) -> Vec<String> {
    let mut opciones = disponibles.to_vec();
    for marcada in marcadas {
        if !opciones.contains(marcada) {
            opciones.push(marcada.clone());
        }
    }
    opciones
}

/// Todos los rótulos con tecla de acceso del formulario.
#[cfg(test)]
pub fn rotulos(tipo: Tipo) -> Vec<&'static str> {
    let mut rotulos: Vec<&str> = tipo.formulario().campos.iter().map(|c| rotulo_campo(tipo, c.clave)).collect();
    if tipo.de_usuario() {
        rotulos.extend([
            if tipo.modifica() { R_CLAVE_NUEVA } else { R_CLAVE },
            R_REPETIR,
            R_PRIMARIO,
            R_FILTRO_SECUNDARIOS,
            R_SECUNDARIOS,
        ]);
    } else {
        rotulos.extend([R_FILTRO_MIEMBROS, R_MIEMBROS]);
    }
    rotulos.extend([R_COMANDO, R_ACEPTAR]);
    rotulos
}

/// La opción que no puede ir junto con `bandera`.
pub fn incompatible(formulario: &'static Formulario, bandera: &str) -> Option<&'static Bandera> {
    let conflicto = formulario.banderas.iter().find(|b| b.bandera == bandera)?.conflicto?;
    formulario.banderas.iter().find(|b| b.bandera == conflicto)
}

pub fn texto_desmarcada(etiqueta: &str) -> String {
    format!("Se desmarcó «{etiqueta}», que es incompatible con esta opción")
}

/// Lo que se dice al marcar o desmarcar un renglón con el teclado.
pub fn texto_marca(opcion: &str, marcada: bool) -> String {
    format!("{opcion}, {}", if marcada { "marcado" } else { "sin marcar" })
}

pub fn rotulo_borrar_home(home: &str) -> String {
    format!("&Eliminar también la carpeta personal ({})", home.replace('&', "&&"))
}

fn valor<'a>(valores: &'a Valores, clave: &str) -> &'a str {
    valores.get(clave).map_or("", String::as_str)
}

struct Cuadro {
    dialogo: Dialog,
    anunciador: Anunciador,
    tipo: Tipo,
    inicial: Valores,
    campos: Vec<(&'static str, TextCtrl)>,
    claves: Option<(TextCtrl, TextCtrl)>,
    /// La lista del grupo primario y lo que vale cada renglón.
    primario: Option<(Choice, Vec<String>)>,
    filtro: TextCtrl,
    lista: CheckListBox,
    /// Todo lo que se puede marcar, y lo marcado, se vea o no.
    opciones: Vec<String>,
    marcadas: RefCell<BTreeSet<String>>,
    banderas: Vec<(&'static str, CheckBox)>,
    comando: TextCtrl,
    error: StaticText,
    aceptada: RefCell<Option<Solicitud>>,
}

impl Cuadro {
    fn marcadas(&self) -> Vec<String> {
        self.marcadas.borrow().iter().cloned().collect()
    }

    fn banderas_marcadas(&self) -> Vec<String> {
        self.banderas.iter().filter(|(_, casilla)| casilla.get_value()).map(|(b, _)| (*b).to_owned()).collect()
    }

    /// Lo que hay en el formulario, sin las contraseñas.
    fn datos(&self) -> Datos {
        let primario = self.primario.as_ref().and_then(|(lista, valores)| {
            valores.get(lista.get_selection()? as usize).cloned()
        });
        let de_usuario = self.tipo.de_usuario();
        Datos {
            tipo: self.tipo,
            valores: self.campos.iter().map(|(clave, campo)| ((*clave).to_owned(), campo.get_value())).collect(),
            banderas: self.banderas_marcadas(),
            primario: primario.unwrap_or_default(),
            secundarios: if de_usuario { self.marcadas() } else { Vec::new() },
            miembros: if de_usuario { Vec::new() } else { self.marcadas() },
        }
    }

    /// Rehace la lista con casillas según el filtro.
    fn poner_lista(&self) {
        let marcadas = self.marcadas.borrow();
        self.lista.clear();
        for (i, opcion) in visibles(&self.opciones, &marcadas, &self.filtro.get_value()).iter().enumerate() {
            self.lista.append(opcion);
            self.lista.check(i as u32, marcadas.contains(opcion));
        }
    }

    /// Anota lo que se marcó o desmarcó en el renglón `indice`.
    fn al_marcar(&self, indice: u32) {
        let Some(opcion) = self.lista.get_string(indice as usize) else {
            return;
        };
        if self.lista.is_checked(indice) {
            self.marcadas.borrow_mut().insert(opcion);
        } else {
            self.marcadas.borrow_mut().remove(&opcion);
        }
        self.refrescar();
    }

    /// Marca o desmarca el renglón elegido de la lista, y lo dice.
    fn alternar(&self) {
        let Some(indice) = self.lista.get_selection() else {
            return;
        };
        let marcar = !self.lista.is_checked(indice);
        self.lista.check(indice, marcar);
        self.al_marcar(indice);
        if let Some(opcion) = self.lista.get_string(indice as usize) {
            self.anunciador.anunciar(&texto_marca(&opcion, marcar));
        }
    }

    /// Al marcar una opción se desmarca la incompatible, y se dice. Las dos
    /// quedan siempre al alcance del teclado.
    fn al_marcar_bandera(&self, bandera: &str) {
        let marcada = self.banderas.iter().any(|(b, casilla)| *b == bandera && casilla.get_value());
        let Some(otra) = incompatible(self.tipo.formulario(), bandera).filter(|_| marcada) else {
            return;
        };
        if let Some((_, casilla)) = self.banderas.iter().find(|(b, casilla)| *b == otra.bandera && casilla.get_value()) {
            casilla.set_value(false);
            self.anunciador.anunciar(&texto_desmarcada(otra.etiqueta));
        }
    }

    /// Rehace el comando que se ejecutaría. Las contraseñas no intervienen.
    fn refrescar(&self) {
        let (comando, _) = formularios::armar(&self.datos(), &self.inicial, "", "");
        if self.comando.get_value() != comando {
            self.comando.change_value(&comando);
        }
        // El error que se había dicho ya no describe lo que hay escrito.
        if !self.error.get_label().is_empty() {
            self.error.set_label("");
        }
    }

    fn decir_error(&self, texto: &str) {
        self.error.set_label(&texto.replace('&', "&&"));
        self.error.wrap(2 * ANCHO_COLUMNA);
        self.dialogo.layout();
        self.dialogo.fit();
        self.anunciador.anunciar(texto);
    }

    fn aceptar(&self) {
        let datos = self.datos();
        let (clave, repetida) = match &self.claves {
            Some((clave, repetida)) => (Zeroizing::new(clave.get_value()), Zeroizing::new(repetida.get_value())),
            None => Default::default(),
        };
        match formularios::armar(&datos, &self.inicial, &clave, &repetida).1 {
            Some(error) => self.decir_error(&error),
            None => {
                self.aceptada.replace(Some(Solicitud { datos, clave, repetida }));
                self.dialogo.end_modal(ID_OK);
            }
        }
    }
}

/// Agrega a `caja` un rótulo y, debajo, su control: el rótulo se crea justo
/// antes, y de ahí sale el nombre que dice el lector de pantalla.
fn con_rotulo<C: WxWidget>(dialogo: &Dialog, caja: &BoxSizer, rotulo: &str, crear: impl FnOnce() -> C) -> C {
    let rotulo = StaticText::builder(dialogo).with_label(rotulo).build();
    let control = crear();
    caja.add(&rotulo, 0, SizerFlag::Top, estilo::SEPARACION);
    caja.add(&control, 0, SizerFlag::Expand | SizerFlag::Top, estilo::SEPARACION / 4);
    control
}

/// Muestra el formulario de alta o modificación. `inicial` son los valores
/// actuales de lo que se modifica (vacío en un alta), `disponibles` lo que
/// se puede marcar (grupos para un usuario, usuarios para un grupo) y
/// `previo` lo que se había llenado, cuando el formulario se vuelve a abrir
/// porque el servidor no lo aceptó. `None` si se canceló.
pub fn pedir(
    padre: &dyn WxWidget,
    anunciador: &Anunciador,
    tipo: Tipo,
    inicial: &Valores,
    disponibles: &[String],
    previo: Option<&Solicitud>,
) -> Option<Solicitud> {
    let formulario = tipo.formulario();
    dialogos::automatico(formulario.titulo, valor(inicial, formulario.clave_nombre)).map_or(Some(()), |_| None)?;

    let dialogo = Dialog::builder(padre, formulario.titulo).build();
    let izquierda = BoxSizer::builder(Orientation::Vertical).build();
    let derecha = BoxSizer::builder(Orientation::Vertical).build();
    let escrito = |clave: &str| previo.map_or(valor(inicial, clave), |p| valor(&p.datos.valores, clave)).to_owned();

    // --- Columna izquierda: los campos y las contraseñas -----------------------
    let campos: Vec<(&'static str, TextCtrl)> = formulario
        .campos
        .iter()
        .map(|campo| {
            let fijo = formulario.solo_lectura.contains(&campo.clave);
            let estilo_campo = if fijo { TextCtrlStyle::ReadOnly } else { TextCtrlStyle::Default };
            let cuadro = con_rotulo(&dialogo, &izquierda, rotulo_campo(tipo, campo.clave), || {
                TextCtrl::builder(&dialogo).with_value(&escrito(campo.clave)).with_style(estilo_campo).build()
            });
            (campo.clave, cuadro)
        })
        .collect();
    let claves = tipo.de_usuario().then(|| {
        let campo_clave = |rotulo: &str, valor: &str| {
            con_rotulo(&dialogo, &izquierda, rotulo, || {
                TextCtrl::builder(&dialogo).with_value(valor).with_style(TextCtrlStyle::Password).build()
            })
        };
        let clave = campo_clave(
            if tipo.modifica() { R_CLAVE_NUEVA } else { R_CLAVE },
            previo.map_or("", |p| p.clave.as_str()),
        );
        (clave, campo_clave(R_REPETIR, previo.map_or("", |p| p.repetida.as_str())))
    });

    // --- Columna derecha: grupos o miembros, y las casillas ----------------------
    let primario = tipo.de_usuario().then(|| {
        let elegido = previo.map_or(valor(inicial, "group"), |p| p.datos.primario.as_str()).to_owned();
        // En una cuenta que ya existe no se puede quitar el grupo primario;
        // al crearla, no elegir ninguno es «el que elija el sistema».
        let mut valores = if tipo.modifica() { Vec::new() } else { vec![String::new()] };
        valores.extend(con_marcadas(disponibles, std::slice::from_ref(&elegido)).into_iter().filter(|v| !v.is_empty()));
        let lista = con_rotulo(&dialogo, &derecha, R_PRIMARIO, || Choice::builder(&dialogo).build());
        for valor in &valores {
            lista.append(if valor.is_empty() { SIN_PRIMARIO } else { valor });
        }
        if let Some(posicion) = valores.iter().position(|v| *v == elegido) {
            lista.set_selection(posicion as u32);
        }
        (lista, valores)
    });
    let (r_filtro, r_lista, clave_marcadas) = if tipo.de_usuario() {
        (R_FILTRO_SECUNDARIOS, R_SECUNDARIOS, "groups")
    } else {
        (R_FILTRO_MIEMBROS, R_MIEMBROS, "members")
    };
    let marcadas = match previo {
        Some(previo) if tipo.de_usuario() => previo.datos.secundarios.clone(),
        Some(previo) => previo.datos.miembros.clone(),
        None => formularios::separar(valor(inicial, clave_marcadas)),
    };
    let filtro = con_rotulo(&dialogo, &derecha, r_filtro, || {
        TextCtrl::builder(&dialogo).with_style(TextCtrlStyle::ProcessEnter).build()
    });
    let lista = con_rotulo(&dialogo, &derecha, r_lista, || {
        CheckListBox::builder(&dialogo).with_size(Size::new(ANCHO_COLUMNA, ALTO_LISTA)).build()
    });
    let marcadas_antes = previo.map(|p| p.datos.banderas.clone());
    let banderas: Vec<(&'static str, CheckBox)> = formulario
        .banderas
        .iter()
        .map(|bandera| {
            let casilla = CheckBox::builder(&dialogo).with_label(&rotulo_bandera(bandera)).build();
            let marcada = match &marcadas_antes {
                Some(antes) => antes.iter().any(|b| b == bandera.bandera),
                None => formulario.banderas_iniciales.contains(&bandera.bandera),
            };
            casilla.set_value(marcada);
            derecha.add(&casilla, 0, SizerFlag::Top, estilo::SEPARACION);
            (bandera.bandera, casilla)
        })
        .collect();

    // --- Debajo: el comando, el error y los botones ------------------------------
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let columnas = BoxSizer::builder(Orientation::Horizontal).build();
    if let Some((_, primero)) = campos.first() {
        primero.set_min_size(Size::new(ANCHO_COLUMNA, -1));
    }
    columnas.add_sizer(&izquierda, 1, SizerFlag::Expand | SizerFlag::Right, estilo::MARGEN);
    columnas.add_sizer(&derecha, 1, SizerFlag::Expand, 0);
    let lados = SizerFlag::Left | SizerFlag::Right;
    caja.add_sizer(&columnas, 1, SizerFlag::Expand | lados, estilo::MARGEN);
    let abajo = BoxSizer::builder(Orientation::Vertical).build();
    let comando = con_rotulo(&dialogo, &abajo, R_COMANDO, || {
        TextCtrl::builder(&dialogo).with_style(TextCtrlStyle::ReadOnly).build()
    });
    let error = StaticText::builder(&dialogo).with_label("").build();
    abajo.add(&error, 0, SizerFlag::Expand | SizerFlag::Top, estilo::SEPARACION);
    caja.add_sizer(&abajo, 0, SizerFlag::Expand | lados | SizerFlag::Top, estilo::MARGEN);
    let fila_botones = BoxSizer::builder(Orientation::Horizontal).build();
    // Sin el identificador de «Aceptar» del sistema: el diálogo solo se
    // cierra cuando lo escrito vale.
    let aceptar = Button::builder(&dialogo).with_label(R_ACEPTAR).build();
    let cancelar = Button::builder(&dialogo).with_id(ID_CANCEL).with_label("Cancelar").build();
    fila_botones.add(&aceptar, 0, SizerFlag::Right, estilo::SEPARACION);
    fila_botones.add(&cancelar, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&fila_botones, 0, SizerFlag::All | SizerFlag::AlignRight, estilo::MARGEN);
    dialogo.set_escape_id(ID_CANCEL);
    aceptar.set_default();

    let cuadro = Rc::new(Cuadro {
        dialogo,
        anunciador: anunciador.clone(),
        tipo,
        inicial: inicial.clone(),
        campos,
        claves,
        primario,
        filtro,
        lista,
        opciones: con_marcadas(disponibles, &marcadas),
        marcadas: RefCell::new(marcadas.into_iter().collect()),
        banderas,
        comando,
        error,
        aceptada: RefCell::default(),
    });
    cuadro.poner_lista();
    cuadro.refrescar();

    for (_, campo) in &cuadro.campos {
        let c = cuadro.clone();
        campo.on_text_changed(move |_| c.refrescar());
    }
    if let Some((lista, _)) = &cuadro.primario {
        let c = cuadro.clone();
        lista.on_selection_changed(move |_| c.refrescar());
    }
    let c = cuadro.clone();
    filtro.on_text_changed(move |_| c.poner_lista());
    // Intro en el filtro no acepta el formulario entero.
    teclas::al_pulsar(&filtro, |tecla| tecla.codigo == WXK_RETURN || tecla.codigo == WXK_NUMPAD_ENTER);
    // La barra espaciadora marca y desmarca. Se atiende aquí porque no en
    // todos los sistemas lo hace la lista por su cuenta.
    let c = cuadro.clone();
    teclas::al_pulsar(&lista, move |tecla| {
        let es_espacio = tecla.codigo == WXK_SPACE && !tecla.control && !tecla.alt;
        if es_espacio {
            c.alternar();
        }
        es_espacio
    });
    let c = cuadro.clone();
    lista.on_toggled(move |evento| {
        if let Some(indice) = evento.get_selection() {
            c.al_marcar(indice);
        }
    });
    for (bandera, casilla) in &cuadro.banderas {
        let (c, bandera) = (cuadro.clone(), *bandera);
        casilla.on_toggled(move |_| {
            c.al_marcar_bandera(bandera);
            c.refrescar();
        });
    }
    let c = cuadro.clone();
    aceptar.on_click(move |_| c.aceptar());

    dialogo.set_sizer_and_fit(caja, true);
    dialogo.centre();
    if let Some((_, primero)) = cuadro.campos.iter().find(|(clave, _)| !formulario.solo_lectura.contains(clave)) {
        primero.set_focus();
    }
    {
        let _pausa = hilo::Pausa::nueva();
        dialogo.show_modal();
    }
    let aceptada = cuadro.aceptada.take();
    dialogo.destroy();
    aceptada
}

/// Pregunta si eliminar un usuario. Devuelve si además hay que borrar su
/// carpeta personal; `None` si se canceló.
pub fn pedir_eliminar_usuario(padre: &dyn WxWidget, mensaje: &str, home: &str) -> Option<bool> {
    const TITULO: &str = "Eliminar usuario";
    dialogos::automatico(TITULO, mensaje).map_or(Some(()), |_| None)?;

    let dialogo = Dialog::builder(padre, TITULO).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();
    let lados = SizerFlag::Left | SizerFlag::Right | SizerFlag::Top;
    let texto = StaticText::builder(&dialogo).with_label(&mensaje.replace('&', "&&")).build();
    texto.wrap(460);
    caja.add(&texto, 0, lados, estilo::MARGEN);
    let borrar = CheckBox::builder(&dialogo).with_label(&rotulo_borrar_home(home)).build();
    caja.add(&borrar, 0, lados, estilo::MARGEN);
    let fila = BoxSizer::builder(Orientation::Horizontal).build();
    let eliminar = Button::builder(&dialogo).with_id(ID_OK).with_label("Eliminar").build();
    let cancelar = Button::builder(&dialogo).with_id(ID_CANCEL).with_label("Cancelar").build();
    fila.add(&eliminar, 0, SizerFlag::Right, estilo::SEPARACION);
    fila.add(&cancelar, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&fila, 0, SizerFlag::All | SizerFlag::AlignRight, estilo::MARGEN);
    dialogo.set_escape_id(ID_CANCEL);
    dialogo.set_affirmative_id(ID_OK);
    // Un Enter de más no elimina nada.
    cancelar.set_default();
    cancelar.set_focus();
    dialogo.set_sizer_and_fit(caja, true);
    dialogo.centre();

    let respuesta = {
        let _pausa = hilo::Pausa::nueva();
        (dialogo.show_modal() == ID_OK).then(|| borrar.get_value())
    };
    dialogo.destroy();
    respuesta
}
