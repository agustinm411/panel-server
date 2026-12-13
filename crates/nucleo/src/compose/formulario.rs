//! Del formulario al archivo Compose: convertir y validar cada campo.
//!
//! Los campos están descritos en `esquema`; este módulo sabe, para cada
//! tipo, cómo se convierte lo que el usuario dejó en los controles en el
//! valor del YAML, y qué errores impiden guardarlo.
//!
//! Lo que «dejó el usuario» en un campo, antes de convertir, es su valor
//! **crudo**. Para cada tipo:
//!
//! - Texto, Entero, Decimal, Opcion, Tri: `Crudo::Texto` (Tri: «», «si» o «no»)
//! - Duracion, Tamano: mapa con `numero` y `unidad`
//! - SiNo: `Crudo::Logico`
//! - Multiple: `Crudo::Marcadas`
//! - PruebaSalud: mapa con `tipo` y `comando`
//! - Imagen: mapa con `nombre` y `version`
//! - Grupo: mapa con el crudo de sus campos
//! - Pestanas: no tiene clave; sus campos van en el mismo mapa que los de
//!   alrededor
//! - colecciones: `Crudo::Elementos`, cada uno el crudo del formulario del
//!   elemento (ver `describir`)

use std::collections::BTreeMap;

use super::Valor;
use super::esquema::{self, Campo, Tipo};
use crate::contenedores::partir_imagen;

pub const SIN_ESPECIFICAR: &str = "(sin especificar)";
pub const POR_DEFECTO: &str = "(por defecto)";

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Crudo {
    #[default]
    Vacio,
    Texto(String),
    Logico(bool),
    Marcadas(Vec<String>),
    Mapa(BTreeMap<String, Crudo>),
    Elementos(Vec<Crudo>),
}

static VACIO: Crudo = Crudo::Vacio;

impl Crudo {
    /// Lo que hay en una clave; `Vacio` si no es un mapa o no la tiene.
    pub fn obtener(&self, clave: &str) -> &Crudo {
        match self {
            Crudo::Mapa(pares) => pares.get(clave).unwrap_or(&VACIO),
            _ => &VACIO,
        }
    }

    /// El texto escrito, sin espacios alrededor.
    pub fn texto(&self) -> &str {
        match self {
            Crudo::Texto(texto) => texto.trim(),
            _ => "",
        }
    }

    pub fn marcado(&self) -> bool {
        matches!(self, Crudo::Logico(true))
    }

    pub fn marcadas(&self) -> &[String] {
        match self {
            Crudo::Marcadas(lista) => lista,
            _ => &[],
        }
    }

    pub fn elementos(&self) -> &[Crudo] {
        match self {
            Crudo::Elementos(lista) => lista,
            _ => &[],
        }
    }

    /// Pone un valor en una clave, convirtiendo esto en mapa si no lo era.
    pub fn poner(&mut self, clave: &str, valor: Crudo) {
        if !matches!(self, Crudo::Mapa(_)) {
            *self = Crudo::Mapa(BTreeMap::new());
        }
        if let Crudo::Mapa(pares) = self {
            pares.insert(clave.to_string(), valor);
        }
    }
}

/// La etiqueta con la clave del YAML, para quien ya conoce Compose.
pub fn etiqueta_de(campo: &Campo) -> String {
    if !campo.clave.is_empty() && !campo.clave.starts_with('_') {
        format!("{} ({})", campo.etiqueta, campo.clave)
    } else {
        campo.etiqueta.to_string()
    }
}

pub fn texto_celda(valor: Option<&Valor>) -> String {
    match valor {
        None => String::new(),
        Some(Valor::Logico(true)) => "Sí".into(),
        Some(Valor::Logico(false)) => "No".into(),
        Some(Valor::Lista(elementos)) => elementos.iter().map(|e| texto_celda(Some(e))).collect::<Vec<_>>().join(", "),
        Some(Valor::Mapa(pares)) => pares.iter().map(|(clave, _)| clave.as_str()).collect::<Vec<_>>().join(", "),
        Some(Valor::Texto(texto)) => texto.clone(),
        Some(Valor::Entero(numero)) => numero.to_string(),
        Some(Valor::Decimal(numero)) => format!("{numero:?}"),
    }
}

fn leer_ruta<'a>(datos: &'a Valor, ruta: &str) -> Option<&'a Valor> {
    ruta.split('.').try_fold(datos, |datos, parte| datos.obtener(parte))
}

/// El campo que corresponde a «a.b», mirando dentro de grupos y pestañas.
pub fn buscar_campo<'a>(campos: &'a [Campo], ruta: &str) -> Option<&'a Campo> {
    let (primera, resto) = ruta.split_once('.').unwrap_or((ruta, ""));
    for campo in campos {
        match &campo.tipo {
            Tipo::Pestanas(paginas) => {
                if let Some(encontrado) = paginas.iter().find_map(|(_, internos)| buscar_campo(internos, ruta)) {
                    return Some(encontrado);
                }
            }
            _ if campo.clave == primera => {
                if resto.is_empty() {
                    return Some(campo);
                }
                if let Tipo::Grupo(internos) = &campo.tipo {
                    return buscar_campo(internos, resto);
                }
            }
            _ => {}
        }
    }
    None
}

// ---- Colecciones: el formulario de cada elemento ----

/// El formulario con el que se edita un elemento de una colección.
#[derive(Debug, Clone)]
pub struct Descripcion {
    pub campos: Vec<Campo>,
    /// Las claves que se ven en la lista (admiten «a.b»).
    pub columnas: Vec<&'static str>,
    /// Cómo se llama un elemento: «puerto», «volumen»...
    pub elemento: &'static str,
}

/// Una lista de textos o un mapa se editan con un formulario de uno o dos
/// campos que no están en el esquema: se crean aquí.
pub fn describir(campo: &Campo) -> Descripcion {
    match &campo.tipo {
        Tipo::ListaTexto { sugerencias, fuente } => {
            let mut valor = if !sugerencias.is_empty() || fuente.is_some() {
                let mut valor = esquema::opcion("valor", "Valor", sugerencias).editable();
                if let Some(fuente) = fuente {
                    valor = valor.fuente(*fuente);
                }
                valor
            } else {
                esquema::texto("valor", "Valor")
            }
            .req();
            valor.validar = campo.validar;
            Descripcion { campos: vec![valor], columnas: vec!["valor"], elemento: "valor" }
        }
        Tipo::Mapa { claves, etiqueta_clave, etiqueta_valor, validar_clave, validar_valor } => {
            let mut clave = if claves.is_empty() {
                esquema::texto("clave", etiqueta_clave)
            } else {
                esquema::opcion("clave", etiqueta_clave, claves).editable()
            }
            .req();
            clave.validar = *validar_clave;
            let mut valor = esquema::texto("valor", etiqueta_valor);
            valor.validar = *validar_valor;
            Descripcion { campos: vec![clave, valor], columnas: vec!["clave", "valor"], elemento: "entrada" }
        }
        Tipo::MapaObjetos { campo_nombre, campos, columnas, elemento } => {
            let mut todos = vec![(**campo_nombre).clone()];
            todos.extend(campos.iter().cloned());
            let mut todas = vec!["_nombre"];
            todas.extend(columnas);
            Descripcion { campos: todos, columnas: todas, elemento }
        }
        Tipo::ListaObjetos { campos, columnas, elemento, .. } => {
            Descripcion { campos: campos.clone(), columnas: columnas.clone(), elemento }
        }
        _ => Descripcion { campos: Vec::new(), columnas: Vec::new(), elemento: "" },
    }
}

/// Los títulos de las columnas de la lista de una colección.
pub fn titulos_columnas(coleccion: &Campo) -> Vec<String> {
    let descripcion = describir(coleccion);
    descripcion
        .columnas
        .iter()
        .map(|ruta| buscar_campo(&descripcion.campos, ruta).map_or(*ruta, |campo| campo.etiqueta).to_string())
        .collect()
}

/// Se puede duplicar un elemento (los objetos, no los valores sueltos).
pub fn duplicable(coleccion: &Campo) -> bool {
    matches!(coleccion.tipo, Tipo::ListaObjetos { .. } | Tipo::MapaObjetos { .. })
}

fn dispositivo_a_yaml(elemento: &Valor) -> Valor {
    let parte = |clave: &str| elemento.obtener(clave).and_then(Valor::como_texto).filter(|texto| !texto.is_empty());
    let origen = parte("source").unwrap_or_default();
    let mut texto = format!("{origen}:{}", parte("target").unwrap_or(origen));
    if let Some(permisos) = parte("permissions") {
        texto += &format!(":{permisos}");
    }
    Valor::Texto(texto)
}

/// La colección en la forma del YAML, a partir de los elementos ya
/// convertidos (cada uno como lo devuelve `convertir_formulario`).
pub fn coleccion_a_yaml(campo: &Campo, elementos: Vec<Valor>) -> Option<Valor> {
    if elementos.is_empty() {
        return None;
    }
    let de = |elemento: &Valor, clave: &str| elemento.obtener(clave).cloned();
    let nombre = |elemento: &Valor, clave: &str| de(elemento, clave).map(|valor| texto_celda(Some(&valor))).unwrap_or_default();
    Some(match &campo.tipo {
        Tipo::ListaTexto { .. } => Valor::Lista(elementos.iter().filter_map(|e| de(e, "valor")).collect()),
        Tipo::Mapa { .. } => Valor::Mapa(
            elementos.iter().map(|e| (nombre(e, "clave"), de(e, "valor").unwrap_or_else(|| Valor::texto("")))).collect(),
        ),
        Tipo::MapaObjetos { .. } => Valor::Mapa(
            elementos
                .iter()
                .map(|e| {
                    let resto = e.mapa().iter().filter(|(clave, _)| clave != "_nombre").cloned().collect();
                    (nombre(e, "_nombre"), Valor::Mapa(resto))
                })
                .collect(),
        ),
        Tipo::ListaObjetos { como_dispositivo: true, .. } => Valor::Lista(elementos.iter().map(dispositivo_a_yaml).collect()),
        _ => Valor::Lista(elementos),
    })
}

/// El nombre que identifica al elemento convertido, si lo tiene.
pub fn nombre_elemento(coleccion: &Campo, elemento: &Valor) -> Option<String> {
    let clave = match coleccion.tipo {
        Tipo::MapaObjetos { .. } => "_nombre",
        Tipo::Mapa { .. } => "clave",
        _ => return None,
    };
    elemento.obtener(clave).map(|valor| texto_celda(Some(valor)))
}

// ---- Conversión: del crudo al valor del YAML ----

fn todos_ascii(texto: &str, vale: fn(&u8) -> bool) -> bool {
    !texto.is_empty() && texto.bytes().all(|byte| vale(&byte))
}

fn es_octal(texto: &str) -> bool {
    matches!(texto.len(), 3 | 4) && texto.bytes().all(|byte| (b'0'..=b'7').contains(&byte))
}

/// El valor del YAML de un campo, o nada si no se rellenó.
///
/// Un número que no se puede leer se devuelve como texto, para que la
/// vista previa lo muestre; quien avisa del error es `validar_campo`.
pub fn convertir_campo(campo: &Campo, crudo: &Crudo) -> Option<Valor> {
    let texto = crudo.texto();
    let con_texto = || (!texto.is_empty()).then(|| Valor::texto(texto));
    match &campo.tipo {
        Tipo::Pestanas(paginas) => {
            let pares = paginas.iter().flat_map(|(_, internos)| convertir_pares(internos, crudo)).collect();
            Some(Valor::Mapa(pares))
        }
        Tipo::Grupo(campos) => Some(convertir_formulario(campos, crudo)).filter(Valor::cierto),
        tipo if tipo.es_coleccion() => {
            let subcampos = describir(campo).campos;
            let elementos = crudo.elementos().iter().map(|elemento| convertir_formulario(&subcampos, elemento)).collect();
            coleccion_a_yaml(campo, elementos)
        }
        Tipo::Multiple { .. } => {
            let marcadas: Vec<Valor> = crudo.marcadas().iter().map(|opcion| Valor::texto(opcion)).collect();
            (!marcadas.is_empty()).then_some(Valor::Lista(marcadas))
        }
        Tipo::PruebaSalud => convertir_prueba(crudo),
        Tipo::Imagen => convertir_imagen(crudo),
        Tipo::SiNo => crudo.marcado().then_some(Valor::Logico(true)),
        Tipo::Tri => match texto {
            "si" => Some(Valor::Logico(true)),
            "no" => Some(Valor::Logico(false)),
            _ => None,
        },
        Tipo::Duracion | Tipo::Tamano => {
            let numero = crudo.obtener("numero").texto();
            let (_, por_defecto) = campo.tipo.unidades()?;
            let unidad = match crudo.obtener("unidad").texto() {
                "" => por_defecto,
                unidad => unidad,
            };
            (!numero.is_empty()).then(|| Valor::Texto(format!("{numero}{unidad}")))
        }
        Tipo::Opcion { entero, octal, .. } => {
            if *octal && es_octal(texto) {
                return i64::from_str_radix(texto, 8).ok().map(Valor::Entero);
            }
            if *entero && todos_ascii(texto, u8::is_ascii_digit) {
                return texto.parse().ok().map(Valor::Entero).or_else(con_texto);
            }
            con_texto()
        }
        Tipo::Entero { .. } => texto.parse().ok().map(Valor::Entero).or_else(con_texto),
        Tipo::Decimal { .. } => texto.parse().ok().map(Valor::Decimal).or_else(con_texto),
        _ => con_texto(),
    }
}

fn convertir_pares(campos: &[Campo], crudo: &Crudo) -> Vec<(String, Valor)> {
    let mut pares = Vec::new();
    for campo in campos {
        if campo.clave.is_empty() {
            if let Some(Valor::Mapa(internos)) = convertir_campo(campo, crudo) {
                pares.extend(internos);
            }
        } else if let Some(valor) = convertir_campo(campo, crudo.obtener(campo.clave)) {
            pares.push((campo.clave.to_string(), valor));
        }
    }
    pares
}

/// Lo mismo que el formulario: un mapa con lo que se rellenó.
pub fn convertir_formulario(campos: &[Campo], crudo: &Crudo) -> Valor {
    Valor::Mapa(convertir_pares(campos, crudo))
}

/// Al comando le falta cerrar una comilla, o termina en barra invertida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinCerrar;

/// Parte un comando en palabras como lo hace el shell: comillas simples y
/// dobles y barra invertida. Falla si queda una comilla sin cerrar.
pub fn partir_comando(texto: &str) -> Result<Vec<String>, SinCerrar> {
    let mut palabras = Vec::new();
    let mut actual: Option<String> = None;
    let mut letras = texto.chars();
    while let Some(letra) = letras.next() {
        match letra {
            ' ' | '\t' | '\r' | '\n' => palabras.extend(actual.take()),
            '\'' => {
                let palabra = actual.get_or_insert_default();
                loop {
                    match letras.next() {
                        Some('\'') => break,
                        Some(otra) => palabra.push(otra),
                        None => return Err(SinCerrar),
                    }
                }
            }
            '"' => {
                let palabra = actual.get_or_insert_default();
                loop {
                    match letras.next() {
                        Some('"') => break,
                        // Dentro de comillas dobles la barra solo escapa
                        // la comilla y a sí misma.
                        Some('\\') => match letras.next() {
                            Some(escapada @ ('"' | '\\')) => palabra.push(escapada),
                            Some(otra) => palabra.extend(['\\', otra]),
                            None => return Err(SinCerrar),
                        },
                        Some(otra) => palabra.push(otra),
                        None => return Err(SinCerrar),
                    }
                }
            }
            '\\' => actual.get_or_insert_default().push(letras.next().ok_or(SinCerrar)?),
            otra => actual.get_or_insert_default().push(otra),
        }
    }
    palabras.extend(actual);
    Ok(palabras)
}

fn convertir_prueba(crudo: &Crudo) -> Option<Valor> {
    let comando = crudo.obtener("comando").texto();
    let palabras = match crudo.obtener("tipo").texto() {
        "" | SIN_ESPECIFICAR => return None,
        "NONE" => vec!["NONE".to_string()],
        "CMD-SHELL" => vec!["CMD-SHELL".to_string(), comando.to_string()],
        _ => {
            let mut palabras = vec!["CMD".to_string()];
            palabras.extend(partir_comando(comando).unwrap_or_else(|_| vec![comando.to_string()]));
            palabras
        }
    };
    Some(Valor::Lista(palabras.into_iter().map(Valor::Texto).collect()))
}

/// (imagen, versión escrita en el nombre, versión elegida aparte).
pub fn partes_imagen(crudo: &Crudo) -> (String, String, String) {
    let (nombre, en_nombre) = partir_imagen(crudo.obtener("nombre").texto());
    (nombre, en_nombre, crudo.obtener("version").texto().to_string())
}

fn convertir_imagen(crudo: &Crudo) -> Option<Valor> {
    let (nombre, en_nombre, version) = partes_imagen(crudo);
    if nombre.is_empty() {
        return None;
    }
    let version = if version.is_empty() { en_nombre } else { version };
    Some(Valor::Texto(if version.is_empty() { nombre } else { format!("{nombre}:{version}") }))
}

// ---- Validación ----

/// El primer error de un formulario.
#[derive(Debug, Clone, PartialEq)]
pub struct ErrorCampo {
    /// Ya lleva la etiqueta del campo.
    pub mensaje: String,
    /// Las claves de los campos desde el formulario hasta el que falló
    /// (entrando en grupos y pestañas, que van con la clave vacía), para
    /// poder llevar el foco hasta él.
    pub ruta: Vec<&'static str>,
    /// Qué control del campo tiene el error cuando son varios: «version»
    /// en una imagen, «comando» en una prueba de salud, «anadir» en una
    /// colección.
    pub parte: Option<&'static str>,
}

fn etiqueta_valida(version: &str) -> bool {
    let bytes = version.as_bytes();
    (1..=128).contains(&bytes.len())
        && (bytes[0].is_ascii_alphanumeric() || bytes[0] == b'_')
        && bytes.iter().all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(byte))
}

fn numero_con_decimales(texto: &str) -> bool {
    let (entera, decimales) = texto.split_once('.').map_or((texto, None), |(e, d)| (e, Some(d)));
    todos_ascii(entera, u8::is_ascii_digit) && decimales.is_none_or(|d| todos_ascii(d, u8::is_ascii_digit))
}

fn limite(numero: f64) -> String {
    if numero.fract() == 0.0 { format!("{numero:.0}") } else { numero.to_string() }
}

/// El primer error del campo: el mensaje, sin la etiqueta, y la parte del
/// campo que lo tiene (ver `ErrorCampo::parte`). Los grupos y las pestañas
/// se validan con `validar_formulario`.
pub fn validar_campo(campo: &Campo, crudo: &Crudo) -> Option<(String, Option<&'static str>)> {
    let obligatorio = || campo.requerido.then(|| ("es obligatorio.".to_string(), None));
    let fuera_de_limites = |numero: f64, minimo: Option<f64>, maximo: Option<f64>| {
        if let Some(minimo) = minimo.filter(|minimo| numero < *minimo) {
            return Some((format!("no puede ser menor que {}.", limite(minimo)), None));
        }
        maximo.filter(|maximo| numero > *maximo).map(|maximo| (format!("no puede ser mayor que {}.", limite(maximo)), None))
    };
    let texto = crudo.texto();
    match &campo.tipo {
        // Cada elemento se validó al aceptarlo en su propio formulario.
        tipo if tipo.es_coleccion() => (campo.requerido && crudo.elementos().is_empty())
            .then(|| (format!("añada al menos un {}.", describir(campo).elemento), Some("anadir"))),
        Tipo::Multiple { .. } => {
            (campo.requerido && crudo.marcadas().is_empty()).then(|| ("marque al menos una opción.".to_string(), None))
        }
        Tipo::PruebaSalud => {
            let tipo = crudo.obtener("tipo").texto();
            let comando = crudo.obtener("comando").texto();
            if matches!(tipo, "CMD" | "CMD-SHELL") && comando.is_empty() {
                return Some(("escriba el comando de la prueba.".to_string(), Some("comando")));
            }
            (tipo == "CMD" && partir_comando(comando).is_err())
                .then(|| ("el comando tiene comillas sin cerrar.".to_string(), Some("comando")))
        }
        Tipo::Imagen => {
            let (nombre, en_nombre, version) = partes_imagen(crudo);
            if nombre.is_empty() {
                return obligatorio();
            }
            if !en_nombre.is_empty() && !version.is_empty() && en_nombre != version {
                return Some((
                    format!("la imagen ya lleva la versión «{en_nombre}» y además se eligió «{version}»; deje solo una."),
                    Some("version"),
                ));
            }
            let version = if version.is_empty() { en_nombre } else { version };
            if nombre.chars().any(char::is_whitespace) || (nombre != nombre.to_lowercase() && !nombre.contains('@')) {
                return Some(("el nombre de la imagen va en minúsculas y sin espacios.".to_string(), None));
            }
            (!version.is_empty() && !etiqueta_valida(&version)).then(|| {
                ("la versión solo admite letras, dígitos, puntos, guiones y guiones bajos.".to_string(), Some("version"))
            })
        }
        Tipo::SiNo | Tipo::Tri | Tipo::Grupo(_) | Tipo::Pestanas(_) => None,
        Tipo::Duracion | Tipo::Tamano => {
            let numero = crudo.obtener("numero").texto();
            if numero.is_empty() {
                return obligatorio();
            }
            (!numero_con_decimales(numero)).then(|| ("escriba solo el número; la unidad se elige al lado.".to_string(), None))
        }
        _ if texto.is_empty() => obligatorio(),
        Tipo::Entero { minimo, maximo } => match texto.parse::<i64>() {
            Err(_) => Some(("debe ser un número entero.".to_string(), None)),
            Ok(numero) => fuera_de_limites(numero as f64, minimo.map(|n| n as f64), maximo.map(|n| n as f64)),
        },
        Tipo::Decimal { minimo } => match texto.parse::<f64>() {
            Err(_) => Some(("debe ser un número (use punto decimal).".to_string(), None)),
            Ok(numero) => fuera_de_limites(numero, Some(*minimo), None),
        },
        Tipo::Opcion { octal: true, .. } if !es_octal(texto) => {
            Some(("los permisos se escriben en octal, p. ej. 0440.".to_string(), None))
        }
        _ => campo.validar.and_then(|validar| validar(texto)).map(|mensaje| (mensaje, None)),
    }
}

/// El primer error de un formulario, o nada si está bien.
pub fn validar_formulario(campos: &[Campo], crudo: &Crudo) -> Option<ErrorCampo> {
    let dentro_de = |clave: &'static str, error: ErrorCampo| {
        let mut ruta = vec![clave];
        ruta.extend(error.ruta);
        ErrorCampo { ruta, ..error }
    };
    for campo in campos {
        let error = match &campo.tipo {
            Tipo::Pestanas(paginas) => paginas.iter().find_map(|(_, internos)| validar_formulario(internos, crudo)),
            Tipo::Grupo(internos) => validar_formulario(internos, crudo.obtener(campo.clave)),
            _ => {
                if let Some((mensaje, parte)) = validar_campo(campo, crudo.obtener(campo.clave)) {
                    return Some(ErrorCampo { mensaje: format!("{}: {mensaje}", campo.etiqueta), ruta: vec![campo.clave], parte });
                }
                None
            }
        };
        if let Some(error) = error {
            return Some(dentro_de(campo.clave, error));
        }
    }
    None
}

/// Valida el formulario de un elemento antes de guardarlo en la lista y lo
/// devuelve convertido. Un elemento con nombre no puede repetir el de otro
/// de la misma lista.
pub fn validar_elemento(coleccion: &Campo, crudo: &Crudo, otros_nombres: &[String]) -> Result<Valor, ErrorCampo> {
    let descripcion = describir(coleccion);
    if let Some(error) = validar_formulario(&descripcion.campos, crudo) {
        return Err(error);
    }
    let convertido = convertir_formulario(&descripcion.campos, crudo);
    if let Some(nombre) = nombre_elemento(coleccion, &convertido)
        && otros_nombres.contains(&nombre)
    {
        return Err(ErrorCampo {
            mensaje: format!("Ya hay un {} llamado «{nombre}».", descripcion.elemento),
            ruta: descripcion.campos.first().map(|campo| campo.clave).into_iter().collect(),
            parte: None,
        });
    }
    Ok(convertido)
}

/// Los textos de la fila de un elemento en la lista de su colección.
pub fn celdas(coleccion: &Campo, convertido: &Valor) -> Vec<String> {
    describir(coleccion).columnas.iter().map(|ruta| texto_celda(leer_ruta(convertido, ruta))).collect()
}

#[cfg(test)]
#[path = "tests_formulario.rs"]
mod tests;
