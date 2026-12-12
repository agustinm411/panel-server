//! Sección «Tabla»: ensaya el administrador de archivos con datos de ejemplo.
//!
//! La tabla es un `ListCtrl` en modo reporte y virtual: el control nativo de
//! cada sistema, que los lectores de pantalla leen fila por fila con sus
//! columnas, y que no se resiente con decenas de miles de entradas porque
//! solo pide el texto de las filas visibles.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;
use std::time::Instant;

use nucleo::archivos::{elementos, mensaje_supresion, plural};
use nucleo::listado::{Entrada, descripcion_tipo, es_navegable, parsear, tamano_legible};
use wxdragon::prelude::*;

use crate::ventana::{Accion, Contexto, Prueba, SeccionCreada};
use crate::{dialogos, estilo, hilo};

/// Encabezado y ancho inicial de cada columna.
const COLUMNAS: [(&str, i32); 7] = [
    ("Nombre", 240),
    ("Tipo", 130),
    ("Tamaño", 90),
    ("Permisos", 110),
    ("Propietario", 100),
    ("Grupo", 100),
    ("Modificado", 150),
];

const CANTIDADES: [(usize, &str); 2] = [(20, "20"), (50_000, "50.000")];

/// Un listado de ejemplo de `cantidad` entradas, con la misma forma que
/// devuelve el servidor (ver `nucleo::listado::FORMATO_FIND`).
pub fn generar(cantidad: usize) -> String {
    const USUARIOS: [&str; 3] = ["root", "www-data", "ana"];
    let mut crudo = String::with_capacity(cantidad * 64);
    for i in 0..cantidad {
        let usuario = USUARIOS[i % USUARIOS.len()];
        let dia = i % 28 + 1;
        let (tipo, destino, modo, permisos, tamano, nombre) = match i {
            // Un nombre con tabulador: el corte por campos no debe partirlo.
            3 => (
                "f",
                "f",
                "644",
                "-rw-r--r--",
                77,
                "informe\tfinal.txt".to_string(),
            ),
            _ if i % 7 == 0 => (
                "d",
                "d",
                "755",
                "drwxr-xr-x",
                4096,
                format!("carpeta-{i:05}"),
            ),
            _ if i % 11 == 0 => ("l", "d", "777", "lrwxrwxrwx", 12, format!("enlace-{i:05}")),
            _ if i % 13 == 0 => (
                "l",
                "N",
                "777",
                "lrwxrwxrwx",
                9,
                format!("enlace-roto-{i:05}"),
            ),
            _ => (
                "f",
                "f",
                "640",
                "-rw-r-----",
                512 + i * 1531,
                format!("archivo-{i:05}.log"),
            ),
        };
        let _ = write!(
            crudo,
            "{tipo}\t{destino}\t{modo}\t{permisos}\t{usuario}\t{usuario}\t{tamano}\t\
             2026-11-{dia:02} 09:{:02}\t{nombre}\0",
            i % 60
        );
    }
    crudo
}

/// El texto de una celda. Las carpetas no muestran tamaño.
pub fn celda(entrada: &Entrada, columna: i32) -> String {
    match columna {
        0 => entrada.nombre.clone(),
        1 => descripcion_tipo(entrada).to_string(),
        2 if es_navegable(entrada) => String::new(),
        2 => tamano_legible(&entrada.tamano),
        3 => entrada.permisos.clone(),
        4 => entrada.usuario.clone(),
        5 => entrada.grupo.clone(),
        6 => entrada.fecha.clone(),
        _ => String::new(),
    }
}

/// Las propiedades de una entrada, una por línea.
pub fn propiedades(entrada: &Entrada) -> String {
    format!(
        "Nombre: {}\nTipo: {}\nTamaño: {} ({} bytes)\nPermisos: {} ({:o})\nPropietario: {}\n\
         Grupo: {}\nModificado: {}",
        entrada.nombre,
        descripcion_tipo(entrada),
        tamano_legible(&entrada.tamano),
        entrada.tamano,
        entrada.permisos,
        entrada.modo,
        entrada.usuario,
        entrada.grupo,
        entrada.fecha
    )
}

const R_RUTA: &str = "&Ruta:";
const R_IR: &str = "&Ir";
const R_CANTIDAD: &str = "Ca&ntidad de entradas:";
const R_CONTENIDO: &str = "Con&tenido de la carpeta:";
const R_ACTUALIZAR: &str = "Act&ualizar";
const R_ELIMINAR: &str = "&Eliminar";
const R_RENOMBRAR: &str = "Reno&mbrar…";
const R_PROPIEDADES: &str = "&Propiedades";

/// Todos los rótulos con tecla de acceso de la sección.
pub const ROTULOS: &[&str] = &[
    R_RUTA,
    R_IR,
    R_CANTIDAD,
    R_CONTENIDO,
    R_ACTUALIZAR,
    R_ELIMINAR,
    R_RENOMBRAR,
    R_PROPIEDADES,
];

struct Tabla {
    contexto: Contexto,
    lista: ListCtrl,
    cantidad: Choice,
    entradas: Rc<RefCell<Vec<Entrada>>>,
    /// Solo vale la respuesta del último pedido de listado.
    vigencia: hilo::Vigencia,
}

impl Tabla {
    /// Trae el listado en segundo plano, como hará el administrador de
    /// archivos con el servidor, y lo muestra al volver.
    fn cargar(self: &Rc<Self>, anunciar: bool) {
        let elegida = self.cantidad.get_selection().unwrap_or(0) as usize;
        let (cantidad, _) = CANTIDADES[elegida.min(CANTIDADES.len() - 1)];
        let este = self.clone();
        let ficha = self.vigencia.renovar();
        hilo::en_fondo(
            move || parsear(&generar(cantidad)),
            move |entradas| {
                if !ficha.vigente() {
                    return;
                }
                let total = entradas.len();
                *este.entradas.borrow_mut() = entradas;
                este.refrescar();
                if anunciar {
                    este.contexto
                        .anunciador
                        .anunciar(&format!("{total} elemento{}", plural(total)));
                }
            },
        );
    }

    fn refrescar(&self) {
        let total = self.entradas.borrow().len() as i64;
        self.lista.set_item_count(total);
        if total > 0 {
            self.lista.refresh_items(0, total - 1);
        }
    }

    fn elegidas(&self) -> Vec<usize> {
        let mut indices = Vec::new();
        let mut item = -1;
        loop {
            item = self.lista.get_next_item(
                item as i64,
                ListNextItemFlag::All,
                ListItemState::Selected,
            );
            if item < 0 {
                return indices;
            }
            indices.push(item as usize);
        }
    }

    /// Las filas elegidas, o un aviso si no hay ninguna.
    fn exigir_seleccion(&self, titulo: &str) -> Option<Vec<usize>> {
        let elegidas = self.elegidas();
        if elegidas.is_empty() {
            dialogos::mensaje(
                &self.contexto.marco,
                titulo,
                "Seleccione al menos un elemento.",
            );
            self.lista.set_focus();
            return None;
        }
        Some(elegidas)
    }

    fn eliminar(&self) {
        let Some(elegidas) = self.exigir_seleccion("Eliminar") else {
            return;
        };
        let pregunta = {
            let entradas = self.entradas.borrow();
            let referencias: Vec<&Entrada> = elegidas.iter().map(|&i| &entradas[i]).collect();
            mensaje_supresion(&referencias)
        };
        if dialogos::confirmar(&self.contexto.marco, "Eliminar", &pregunta, "Eliminar") {
            // Se quita la selección antes de achicar la lista: si no, las
            // filas que ocupan esos lugares quedarían elegidas.
            for &indice in &elegidas {
                self.lista.set_item_state(
                    indice as i64,
                    ListItemState::None,
                    ListItemState::Selected,
                );
            }
            {
                let mut entradas = self.entradas.borrow_mut();
                for &indice in elegidas.iter().rev() {
                    entradas.remove(indice);
                }
            }
            self.refrescar();
            self.contexto
                .anunciador
                .anunciar(&elementos(elegidas.len(), "eliminado"));
        }
        self.lista.set_focus();
    }

    fn renombrar(&self) {
        let Some(elegidas) = self.exigir_seleccion("Renombrar") else {
            return;
        };
        let indice = elegidas[0];
        let actual = self.entradas.borrow()[indice].nombre.clone();
        let nuevo =
            dialogos::pedir_texto(&self.contexto.marco, "Renombrar", "Nombre nuevo:", &actual);
        if let Some(nuevo) = nuevo
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty() && *n != actual)
        {
            self.entradas.borrow_mut()[indice].nombre = nuevo.clone();
            self.lista.refresh_item(indice as i64);
            self.contexto
                .anunciador
                .anunciar(&format!("Renombrado a {nuevo}"));
        }
        self.lista.set_focus();
    }

    fn mostrar_propiedades(&self) {
        let Some(elegidas) = self.exigir_seleccion("Propiedades") else {
            return;
        };
        let texto = {
            let entradas = self.entradas.borrow();
            elegidas
                .iter()
                .map(|&i| propiedades(&entradas[i]))
                .collect::<Vec<_>>()
                .join("\n\n")
        };
        dialogos::texto_largo(
            &self.contexto.marco,
            "Propiedades",
            "Propiedades de lo seleccionado",
            &texto,
        );
        self.lista.set_focus();
    }
}

pub fn crear(padre: &Panel, contexto: &Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let caja = BoxSizer::builder(Orientation::Vertical).build();

    // --- Ruta y cantidad --------------------------------------------------
    let fila_ruta = BoxSizer::builder(Orientation::Horizontal).build();
    let rotulo_ruta = StaticText::builder(&panel).with_label(R_RUTA).build();
    let ruta = TextCtrl::builder(&panel)
        .with_value("/var/www")
        .with_style(TextCtrlStyle::ProcessEnter)
        .build();
    let ir = Button::builder(&panel).with_label(R_IR).build();
    fila_ruta.add(
        &rotulo_ruta,
        0,
        SizerFlag::AlignCenterVertical | SizerFlag::Right,
        estilo::SEPARACION,
    );
    fila_ruta.add(
        &ruta,
        1,
        SizerFlag::AlignCenterVertical | SizerFlag::Right,
        estilo::SEPARACION,
    );
    fila_ruta.add(&ir, 0, SizerFlag::AlignCenterVertical, 0);
    caja.add_sizer(
        &fila_ruta,
        0,
        SizerFlag::Expand | SizerFlag::Bottom,
        estilo::SEPARACION,
    );

    let fila_cantidad = BoxSizer::builder(Orientation::Horizontal).build();
    let rotulo_cantidad = StaticText::builder(&panel).with_label(R_CANTIDAD).build();
    let cantidad = Choice::builder(&panel).build();
    for (_, texto) in CANTIDADES {
        cantidad.append(texto);
    }
    cantidad.set_selection(0);
    fila_cantidad.add(
        &rotulo_cantidad,
        0,
        SizerFlag::AlignCenterVertical | SizerFlag::Right,
        estilo::SEPARACION,
    );
    fila_cantidad.add(&cantidad, 0, SizerFlag::AlignCenterVertical, 0);
    caja.add_sizer(&fila_cantidad, 0, SizerFlag::Bottom, estilo::SEPARACION);

    // --- La tabla ---------------------------------------------------------
    let rotulo_lista = StaticText::builder(&panel).with_label(R_CONTENIDO).build();
    caja.add(&rotulo_lista, 0, SizerFlag::Bottom, estilo::SEPARACION / 2);
    let lista = ListCtrl::builder(&panel)
        .with_style(ListCtrlStyle::Report | ListCtrlStyle::Virtual)
        .build();
    for (i, (titulo, ancho)) in COLUMNAS.iter().enumerate() {
        lista.insert_column(i as i64, titulo, ListColumnFormat::Left, *ancho);
    }
    caja.add(
        &lista,
        1,
        SizerFlag::Expand | SizerFlag::Bottom,
        estilo::SEPARACION,
    );

    let entradas: Rc<RefCell<Vec<Entrada>>> = Rc::new(RefCell::new(Vec::new()));
    let visibles = entradas.clone();
    lista.set_virtual_text_callback(move |fila, columna| {
        // El nombre puede traer tabuladores o saltos de línea; en una celda
        // se muestran como espacios.
        visibles
            .borrow()
            .get(fila as usize)
            .map(|e| celda(e, columna).replace(['\t', '\n', '\r'], " "))
            .unwrap_or_default()
    });

    // --- Botones ----------------------------------------------------------
    let fila_botones = BoxSizer::builder(Orientation::Horizontal).build();
    let actualizar = Button::builder(&panel).with_label(R_ACTUALIZAR).build();
    let eliminar = Button::builder(&panel).with_label(R_ELIMINAR).build();
    let renombrar = Button::builder(&panel).with_label(R_RENOMBRAR).build();
    let ver = Button::builder(&panel).with_label(R_PROPIEDADES).build();
    fila_botones.add(&actualizar, 0, SizerFlag::Right, estilo::SEPARACION);
    fila_botones.add(&eliminar, 0, SizerFlag::Right, estilo::SEPARACION);
    fila_botones.add(&renombrar, 0, SizerFlag::Right, estilo::SEPARACION);
    fila_botones.add(&ver, 0, SizerFlag::empty(), 0);
    caja.add_sizer(&fila_botones, 0, SizerFlag::empty(), 0);
    panel.set_sizer(caja, true);

    let tabla = Rc::new(Tabla {
        contexto: contexto.clone(),
        lista,
        cantidad,
        entradas,
        vigencia: hilo::Vigencia::default(),
    });

    let t = tabla.clone();
    let al_actualizar: Rc<dyn Fn()> = Rc::new(move || t.cargar(true));
    let t = tabla.clone();
    let al_eliminar: Rc<dyn Fn()> = Rc::new(move || t.eliminar());
    let t = tabla.clone();
    let al_renombrar: Rc<dyn Fn()> = Rc::new(move || t.renombrar());
    let t = tabla.clone();
    let al_ver: Rc<dyn Fn()> = Rc::new(move || t.mostrar_propiedades());

    let f = al_actualizar.clone();
    actualizar.on_click(move |_| f());
    let f = al_actualizar.clone();
    ir.on_click(move |_| f());
    let f = al_actualizar.clone();
    ruta.on_enter_pressed(move |_| f());
    let f = al_actualizar.clone();
    cantidad.on_selection_changed(move |_| f());
    let f = al_eliminar.clone();
    eliminar.on_click(move |_| f());
    let f = al_renombrar.clone();
    renombrar.on_click(move |_| f());
    let f = al_ver.clone();
    ver.on_click(move |_| f());
    let f = al_ver.clone();
    lista.on_item_activated(move |_| f());
    let f = al_eliminar.clone();
    lista.on_key_down(move |evento| {
        if evento.get_key_code() == Some(wxdragon::keycode::WXK_DELETE) {
            f();
        }
    });

    // La primera vez que se muestra, se carga y se anuncia cuánto hay.
    let t = tabla.clone();
    let cargada = std::cell::Cell::new(false);
    let al_mostrar: Rc<dyn Fn()> = Rc::new(move || {
        if !cargada.replace(true) {
            t.cargar(true);
        }
    });

    let t = tabla.clone();
    let mut inicio: Option<Instant> = None;
    let prueba_carga: Prueba = Box::new(move || {
        // Review Focus 2: 50.000 entradas no congelan la tabla.
        let Some(comienzo) = inicio else {
            inicio = Some(Instant::now());
            t.cantidad.set_selection(1);
            t.cargar(true);
            return Ok(false);
        };
        if t.lista.get_item_count() != 50_000 {
            if comienzo.elapsed().as_secs_f64() > 2.0 {
                return Err(format!(
                    "a los 2 s la tabla tiene {} filas y no 50.000",
                    t.lista.get_item_count()
                ));
            }
            return Ok(false);
        }
        t.lista.ensure_visible(49_999);
        if t.contexto.anunciador.ultimo() != "50000 elementos" {
            return Err(format!("se anunció «{}»", t.contexto.anunciador.ultimo()));
        }
        t.cantidad.set_selection(0);
        t.cargar(false);
        Ok(true)
    });

    // Dos pedidos seguidos: vale el último, aunque el primero tarde más y
    // su respuesta llegue después.
    let t = tabla.clone();
    let mut pedido: Option<Instant> = None;
    let prueba_orden: Prueba = Box::new(move || {
        let Some(comienzo) = pedido else {
            pedido = Some(Instant::now());
            t.cantidad.set_selection(1);
            t.cargar(false);
            t.cantidad.set_selection(0);
            t.cargar(false);
            return Ok(false);
        };
        if comienzo.elapsed().as_secs_f64() < 1.0 {
            return Ok(false);
        }
        match t.lista.get_item_count() {
            20 => Ok(true),
            otra => Err(format!(
                "tras pedir 50.000 y luego 20 entradas, la tabla tiene {otra}"
            )),
        }
    });

    let foco = tabla.lista;
    SeccionCreada {
        panel,
        acciones: vec![
            Accion {
                etiqueta: R_ACTUALIZAR,
                atajo: Some("F5"),
                tecla_local: None,
                ejecutar: al_actualizar,
            },
            Accion {
                etiqueta: R_ELIMINAR,
                atajo: None,
                tecla_local: Some("Supr"),
                ejecutar: al_eliminar,
            },
            Accion {
                etiqueta: R_RENOMBRAR,
                atajo: Some("F2"),
                tecla_local: None,
                ejecutar: al_renombrar,
            },
            Accion {
                etiqueta: R_PROPIEDADES,
                atajo: Some("Alt+Enter"),
                tecla_local: None,
                ejecutar: al_ver,
            },
        ],
        foco: Rc::new(foco),
        rotulos: ROTULOS.to_vec(),
        al_mostrar: Some(al_mostrar),
        pruebas: vec![prueba_carga, prueba_orden],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nucleo::listado::parsear;
    use std::time::Instant;

    #[test]
    fn genera_la_cantidad_pedida() {
        assert_eq!(parsear(&generar(20)).len(), 20);
        assert!(parsear(&generar(0)).is_empty());
    }

    #[test]
    fn cincuenta_mil_entradas_en_menos_de_un_segundo() {
        let inicio = Instant::now();
        let entradas = parsear(&generar(50_000));
        assert_eq!(entradas.len(), 50_000);
        assert!(
            inicio.elapsed().as_secs_f64() < 1.0,
            "tardó {:?}",
            inicio.elapsed()
        );
    }

    #[test]
    fn hay_un_nombre_con_tabulador() {
        assert!(
            parsear(&generar(20))
                .iter()
                .any(|e| e.nombre.contains('\t'))
        );
    }

    #[test]
    fn hay_carpetas_enlaces_y_archivos() {
        let entradas = parsear(&generar(20));
        for tipo in ["d", "l", "f"] {
            assert!(
                entradas.iter().any(|e| e.tipo == tipo),
                "falta el tipo {tipo}"
            );
        }
    }

    #[test]
    fn celdas_de_una_fila() {
        let entradas = parsear("d\td\t755\tdrwxr-xr-x\troot\twww\t4096\t2026-01-02 03:04\thtml\0");
        let e = &entradas[0];
        let fila: Vec<String> = (0..COLUMNAS.len() as i32).map(|c| celda(e, c)).collect();
        assert_eq!(
            fila,
            [
                "html",
                "Carpeta",
                "",
                "drwxr-xr-x",
                "root",
                "www",
                "2026-01-02 03:04"
            ]
        );
        let archivo = parsear("f\tf\t644\t-rw-r--r--\tana\tana\t1536\t2026-01-02 03:04\ta.txt\0");
        assert_eq!(celda(&archivo[0], 2), "1.5 KB");
        assert_eq!(celda(&archivo[0], 99), "");
    }

    #[test]
    fn propiedades_de_una_entrada() {
        let entradas = parsear("f\tf\t640\t-rw-r-----\tana\tweb\t1536\t2026-01-02 03:04\ta.txt\0");
        assert_eq!(
            propiedades(&entradas[0]),
            "Nombre: a.txt\nTipo: Archivo\nTamaño: 1.5 KB (1536 bytes)\nPermisos: -rw-r----- (640)\n\
             Propietario: ana\nGrupo: web\nModificado: 2026-01-02 03:04"
        );
    }
}
