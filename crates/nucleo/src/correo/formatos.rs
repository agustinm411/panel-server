//! Leer y escribir los archivos de configuración de Postfix y Dovecot.
//!
//! Aquí no hay red ni interfaz: solo texto que entra y texto que sale.
//!
//! - Postfix se escribe con `postconf`, que conoce su propio formato; aquí
//!   solo se lee lo que contesta (`postconf -n`, `-M`, `-P`) y se arman y
//!   leen sus tablas de búsqueda (`sasl_passwd`, `transport`...).
//! - Los archivos de Dovecot se editan en su lugar: se cambia la línea del
//!   parámetro y se conserva todo lo demás (los comentarios, lo que el
//!   panel no maneja). Solo se tocan asignaciones de primer nivel, fuera de
//!   toda sección `{ }`; lo que va dentro de secciones (los sockets para
//!   Postfix) vive en un bloque propio del panel, delimitado con marcas.

/// Pares clave y valor, en el orden en que aparecieron.
pub type Pares = Vec<(String, String)>;

/// El valor de `clave`, si está.
pub fn valor<'a>(pares: &'a [(String, String)], clave: &str) -> Option<&'a str> {
    pares.iter().find(|(c, _)| c == clave).map(|(_, v)| v.as_str())
}

fn poner(pares: &mut Pares, clave: &str, valor: String) {
    match pares.iter_mut().find(|(c, _)| c == clave) {
        Some(par) => par.1 = valor,
        None => pares.push((clave.to_owned(), valor)),
    }
}

// --- Salida por secciones ----------------------------------------------------
//
// Para no hacer veinte viajes al servidor, la detección corre un solo script
// que separa lo que lee con líneas "@@nombre@@".

fn marca_seccion(linea: &str) -> Option<&str> {
    let nombre = linea.trim().strip_prefix("@@")?.strip_suffix("@@")?;
    let valido = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.:/-".contains(c);
    (!nombre.is_empty() && nombre.chars().all(valido)).then_some(nombre)
}

/// (nombre, texto) de la salida de un script con marcas `@@nombre@@`.
pub fn secciones(salida: &str) -> Pares {
    let mut resultado: Vec<(String, Vec<&str>)> = Vec::new();
    let mut actual: Option<usize> = None;
    for linea in salida.lines() {
        if let Some(nombre) = marca_seccion(linea) {
            actual = Some(resultado.iter().position(|(n, _)| n == nombre).unwrap_or_else(|| {
                resultado.push((nombre.to_owned(), Vec::new()));
                resultado.len() - 1
            }));
        } else if let Some(lugar) = actual {
            resultado[lugar].1.push(linea);
        }
    }
    resultado.into_iter().map(|(nombre, lineas)| (nombre, lineas.join("\n"))).collect()
}

/// El texto de la sección, o vacío si no está.
pub fn seccion<'a>(secciones: &'a [(String, String)], nombre: &str) -> &'a str {
    valor(secciones, nombre).unwrap_or("")
}

pub fn tiene_seccion(secciones: &[(String, String)], nombre: &str) -> bool {
    valor(secciones, nombre).is_some()
}

// --- Postfix -------------------------------------------------------------------

/// Parámetro y valor de lo que imprime `postconf` o `doveconf`.
///
/// postconf parte los valores largos en varias líneas; las que siguen
/// empiezan con espacios.
pub fn leer_postconf(texto: &str) -> Pares {
    let mut valores = Pares::new();
    let mut ultima: Option<String> = None;
    for linea in texto.lines() {
        if linea.trim().is_empty() {
            continue;
        }
        if linea.starts_with(char::is_whitespace)
            && let Some(clave) = &ultima
        {
            let junto = format!("{} {}", valor(&valores, clave).unwrap_or(""), linea.trim());
            poner(&mut valores, clave, junto.trim().to_owned());
            continue;
        }
        let Some((clave, resto)) = linea.split_once('=') else { continue };
        let clave = clave.trim().to_owned();
        poner(&mut valores, &clave, resto.trim().to_owned());
        ultima = Some(clave);
    }
    valores
}

/// Parámetro y valor de lo que imprime `doveconf`.
///
/// La 2.4 agrupa algunos parámetros en secciones: `ssl_server_cert_file`
/// sale como `ssl_server { cert_file = ... }` y los protocolos como
/// `protocols { imap = yes }`. Lo de una sección se aplana con el nombre de
/// la sección delante (ssl_server_cert_file, protocols_imap).
pub fn leer_doveconf(texto: &str) -> Pares {
    let mut valores = Pares::new();
    let mut seccion: Vec<String> = Vec::new();
    for linea in texto.lines() {
        let limpia = linea.trim();
        if limpia.is_empty() || limpia.starts_with('#') {
            continue;
        }
        if let Some(cabecera) = limpia.strip_suffix('{') {
            seccion.push(cabecera.split_whitespace().next().unwrap_or("").to_owned());
            continue;
        }
        if limpia == "}" {
            seccion.pop();
            continue;
        }
        let Some((clave, resto)) = limpia.split_once('=') else { continue };
        let mut partes = seccion.clone();
        partes.push(clave.trim().to_owned());
        poner(&mut valores, &partes.join("_"), resto.trim().to_owned());
    }
    valores
}

/// Una entrada de master.cf, como la da `postconf -M`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Servicio {
    pub nombre: String,
    pub tipo: String,
    /// Todas las columnas, y detrás las opciones `-o`.
    pub campos: Vec<String>,
}

/// Los servicios de `postconf -M`.
///
/// Cada entrada ocupa una línea lógica: las de continuación (con -o)
/// empiezan con espacios.
pub fn leer_servicios(texto: &str) -> Vec<Servicio> {
    let mut servicios: Vec<Servicio> = Vec::new();
    let mut ultima: Option<usize> = None;
    for linea in texto.lines() {
        if linea.trim().is_empty() || linea.trim_start().starts_with('#') {
            continue;
        }
        if linea.starts_with(char::is_whitespace)
            && let Some(lugar) = ultima
        {
            servicios[lugar].campos.extend(linea.split_whitespace().map(str::to_owned));
            continue;
        }
        let campos: Vec<String> = linea.split_whitespace().map(str::to_owned).collect();
        if campos.len() < 8 {
            continue;
        }
        let nuevo = Servicio { nombre: campos[0].clone(), tipo: campos[1].clone(), campos };
        match servicios.iter().position(|s| s.nombre == nuevo.nombre && s.tipo == nuevo.tipo) {
            Some(lugar) => {
                servicios[lugar] = nuevo;
                ultima = Some(lugar);
            }
            None => {
                servicios.push(nuevo);
                ultima = Some(servicios.len() - 1);
            }
        }
    }
    servicios
}

pub fn servicio<'a>(servicios: &'a [Servicio], nombre: &str, tipo: &str) -> Option<&'a Servicio> {
    servicios.iter().find(|s| s.nombre == nombre && s.tipo == tipo)
}

/// Los parámetros `-o` de cada servicio, de `postconf -P`.
pub type ParametrosServicio = Vec<((String, String), Pares)>;

pub fn leer_parametros_servicio(texto: &str) -> ParametrosServicio {
    let mut parametros = ParametrosServicio::new();
    for (clave, valor) in leer_postconf(texto) {
        let partes: Vec<&str> = clave.split('/').collect();
        if partes.len() != 3 {
            continue;
        }
        let servicio = (partes[0].to_owned(), partes[1].to_owned());
        let lugar = parametros.iter().position(|(s, _)| *s == servicio).unwrap_or_else(|| {
            parametros.push((servicio, Pares::new()));
            parametros.len() - 1
        });
        poner(&mut parametros[lugar].1, partes[2], valor);
    }
    parametros
}

pub fn parametros_de<'a>(parametros: &'a ParametrosServicio, nombre: &str, tipo: &str) -> &'a [(String, String)] {
    parametros.iter().find(|((n, t), _)| n == nombre && t == tipo).map_or(&[], |(_, pares)| pares.as_slice())
}

/// Una lista de Postfix ("a, b c") partida.
pub fn lista_postfix(valor: &str) -> Vec<String> {
    valor.split(|c: char| c.is_whitespace() || c == ',').filter(|v| !v.is_empty()).map(str::to_owned).collect()
}

pub fn unir_postfix(valores: &[String]) -> String {
    valores.join(", ")
}

/// El archivo de una tabla `hash:/ruta` o `lmdb:/ruta`.
pub fn tabla_hash(valor: &str) -> Option<String> {
    lista_postfix(valor).into_iter().find_map(|parte| {
        let (tipo, ruta) = parte.split_once(':')?;
        (["hash", "lmdb", "btree", "cdb"].contains(&tipo) && ruta.starts_with('/')).then(|| ruta.to_owned())
    })
}

/// El tipo (`hash`, `lmdb`…) con que un parámetro nombra la tabla `ruta`.
pub fn tipo_tabla(valor: &str, ruta: &str) -> Option<String> {
    lista_postfix(valor).into_iter().find_map(|parte| {
        let (tipo, archivo) = parte.split_once(':')?;
        (archivo == ruta).then(|| tipo.to_owned())
    })
}

/// Clave y valor de cada entrada de una tabla de búsqueda de Postfix.
pub fn leer_mapa(texto: &str) -> Pares {
    let mut entradas = Pares::new();
    for linea in texto.lines() {
        let limpia = linea.trim();
        if limpia.is_empty() || limpia.starts_with('#') {
            continue;
        }
        let (clave, valor) = limpia.split_once(char::is_whitespace).unwrap_or((limpia, ""));
        entradas.push((clave.to_owned(), valor.trim().to_owned()));
    }
    entradas
}

pub fn escribir_mapa(entradas: &[(String, String)], encabezado: &str) -> String {
    let mut lineas: Vec<String> =
        encabezado.lines().map(|l| if l.is_empty() { "#".to_owned() } else { format!("# {l}") }).collect();
    lineas.extend(entradas.iter().map(|(clave, valor)| format!("{clave} {valor}")));
    lineas.join("\n") + "\n"
}

/// El destino de un relay tal como lo escribe Postfix: `[host]:puerto`.
///
/// Los corchetes evitan que Postfix busque los registros MX del nombre.
pub fn nexthop(host: &str, puerto: &str) -> String {
    format!("[{host}]:{puerto}")
}

fn solo_digitos(texto: &str) -> bool {
    !texto.is_empty() && texto.bytes().all(|b| b.is_ascii_digit())
}

/// (host, puerto) de "[host]:puerto" o "host:puerto".
pub fn leer_nexthop(texto: &str) -> Option<(String, String)> {
    let texto = texto.trim();
    if texto.is_empty() {
        return None;
    }
    if let Some(resto) = texto.strip_prefix('[')
        && let Some((host, cola)) = resto.split_once(']')
        && !host.is_empty()
    {
        if cola.is_empty() {
            return Some((host.to_owned(), "25".to_owned()));
        }
        if let Some(puerto) = cola.strip_prefix(':')
            && solo_digitos(puerto)
        {
            return Some((host.to_owned(), puerto.to_owned()));
        }
    }
    if texto.matches(':').count() == 1 {
        let (host, puerto) = texto.split_once(':')?;
        if solo_digitos(puerto) {
            return Some((host.to_owned(), puerto.to_owned()));
        }
    }
    (!texto.contains(' ') && !texto.contains(':')).then(|| (texto.to_owned(), "25".to_owned()))
}

// --- Dovecot -------------------------------------------------------------------

/// "2.3" o "2.4" según `dovecot --version`.
pub fn version_dovecot(texto: &str) -> Option<&'static str> {
    let texto = texto.trim_start();
    let (mayor, resto) = texto.split_once('.')?;
    let menor: String = resto.chars().take_while(char::is_ascii_digit).collect();
    let (mayor, menor) = (mayor.parse::<u32>().ok()?, menor.parse::<u32>().ok()?);
    Some(if (mayor, menor) >= (2, 4) { "2.4" } else { "2.3" })
}

/// La línea sin el comentario, respetando las comillas.
fn sin_comentario(linea: &str) -> &str {
    let mut comillas: Option<char> = None;
    for (i, c) in linea.char_indices() {
        match comillas {
            Some(abierta) => {
                if c == abierta {
                    comillas = None;
                }
            }
            None if c == '"' || c == '\'' => comillas = Some(c),
            None if c == '#' => return &linea[..i],
            None => {}
        }
    }
    linea
}

/// La profundidad de secciones `{ }` al empezar cada línea.
fn profundidades(lineas: &[&str]) -> Vec<usize> {
    let mut profundidad = 0usize;
    lineas
        .iter()
        .map(|linea| {
            let antes = profundidad;
            let util = sin_comentario(linea);
            profundidad = (profundidad + util.matches('{').count()).saturating_sub(util.matches('}').count());
            antes
        })
        .collect()
}

/// Lo que sigue al `=` si la línea asigna `clave`.
fn asignacion<'a>(linea: &'a str, clave: &str) -> Option<&'a str> {
    linea.trim_start().strip_prefix(clave)?.trim_start().strip_prefix('=')
}

fn comentada(linea: &str, clave: &str) -> bool {
    let limpia = linea.trim_start();
    limpia.starts_with('#') && asignacion(limpia.trim_start_matches('#'), clave).is_some()
}

/// El valor de la última asignación de primer nivel.
pub fn valor_activo(texto: &str, clave: &str) -> Option<String> {
    let lineas: Vec<&str> = texto.lines().collect();
    let mut valor = None;
    for (linea, profundidad) in lineas.iter().zip(profundidades(&lineas)) {
        if profundidad == 0 && asignacion(linea, clave).is_some() {
            valor = sin_comentario(linea).split_once('=').map(|(_, v)| v.trim().to_owned());
        }
    }
    valor
}

/// Si la última asignación de `clave` está después de todo `!include`.
///
/// Así se sabe si un valor puesto al final sigue ahí y se puede cambiar en
/// su lugar.
pub fn asignada_al_final(texto: &str, clave: &str) -> bool {
    let lineas: Vec<&str> = texto.lines().collect();
    let (mut ultima, mut ultimo_include) = (None, None);
    for (i, (linea, profundidad)) in lineas.iter().zip(profundidades(&lineas)).enumerate() {
        if profundidad > 0 {
            continue;
        }
        if asignacion(linea, clave).is_some() {
            ultima = Some(i);
        } else if leer_include(linea).is_some_and(|include| include.activo) {
            ultimo_include = Some(i);
        }
    }
    ultima.is_some() && ultima > ultimo_include
}

pub fn tiene_asignacion(texto: &str, clave: &str) -> bool {
    valor_activo(texto, clave).is_some()
}

fn unir(lineas: &[String]) -> String {
    lineas.join("\n") + "\n"
}

/// El texto con `clave = valor` en el primer nivel.
///
/// Si la clave ya está asignada, se cambia esa línea (todas, si hay
/// varias). Si no, se agrega justo después de la línea comentada que la
/// documenta, como haría quien edita a mano; y si tampoco hay, al final.
pub fn fijar(texto: &str, clave: &str, valor: &str) -> String {
    let originales: Vec<&str> = texto.lines().collect();
    let niveles = profundidades(&originales);
    let mut lineas: Vec<String> = originales.iter().map(|l| l.to_string()).collect();
    let nueva = format!("{clave} = {valor}");
    let mut cambiadas = false;
    for (i, linea) in originales.iter().enumerate() {
        if niveles[i] == 0 && asignacion(linea, clave).is_some() {
            let sangria = &linea[..linea.len() - linea.trim_start().len()];
            lineas[i] = format!("{sangria}{nueva}");
            cambiadas = true;
        }
    }
    if !cambiadas {
        let posicion = originales.iter().enumerate().filter(|(i, linea)| niveles[*i] == 0 && comentada(linea, clave)).map(|(i, _)| i + 1).next_back();
        match posicion {
            Some(posicion) => lineas.insert(posicion, nueva),
            None => {
                if lineas.last().is_some_and(|ultima| !ultima.trim().is_empty()) {
                    lineas.push(String::new());
                }
                lineas.push(nueva);
            }
        }
    }
    unir(&lineas)
}

/// El texto con las asignaciones de primer nivel de `clave` comentadas.
pub fn comentar(texto: &str, clave: &str) -> String {
    let originales: Vec<&str> = texto.lines().collect();
    let niveles = profundidades(&originales);
    let lineas: Vec<String> = originales
        .iter()
        .enumerate()
        .map(|(i, linea)| if niveles[i] == 0 && asignacion(linea, clave).is_some() { format!("#{linea}") } else { linea.to_string() })
        .collect();
    unir(&lineas)
}

struct Include<'a> {
    sangria: &'a str,
    activo: bool,
    orden: &'a str,
    archivo: &'a str,
}

fn leer_include(linea: &str) -> Option<Include<'_>> {
    let resto = linea.trim_start();
    let sangria = &linea[..linea.len() - resto.len()];
    let sin_marcas = resto.trim_start_matches('#');
    let activo = sin_marcas.len() == resto.len();
    let sin_marcas = sin_marcas.trim_start();
    let orden = ["!include_try", "!include"].into_iter().find(|orden| sin_marcas.starts_with(orden))?;
    let cola = &sin_marcas[orden.len()..];
    if !cola.starts_with(char::is_whitespace) {
        return None;
    }
    let archivo = cola.trim();
    (!archivo.is_empty() && !archivo.contains(char::is_whitespace)).then_some(Include { sangria, activo, orden, archivo })
}

/// Cada `!include` de primer nivel, y si está activo.
pub fn includes(texto: &str) -> Vec<(String, bool)> {
    let lineas: Vec<&str> = texto.lines().collect();
    let mut resultado: Vec<(String, bool)> = Vec::new();
    for (linea, profundidad) in lineas.iter().zip(profundidades(&lineas)) {
        let Some(include) = leer_include(linea).filter(|_| profundidad == 0) else { continue };
        match resultado.iter_mut().find(|(archivo, _)| archivo == include.archivo) {
            Some(par) => par.1 = par.1 || include.activo,
            None => resultado.push((include.archivo.to_owned(), include.activo)),
        }
    }
    resultado
}

/// El texto con `!include archivo` activo o comentado.
pub fn fijar_include(texto: &str, archivo: &str, activo: bool) -> String {
    let originales: Vec<&str> = texto.lines().collect();
    let niveles = profundidades(&originales);
    let mut lineas: Vec<String> = originales.iter().map(|l| l.to_string()).collect();
    let mut encontrado = false;
    for (i, linea) in originales.iter().enumerate() {
        let Some(include) = leer_include(linea).filter(|include| niveles[i] == 0 && include.archivo == archivo) else { continue };
        encontrado = true;
        lineas[i] = format!("{}{}{} {archivo}", include.sangria, if activo { "" } else { "#" }, include.orden);
    }
    if !encontrado && activo {
        lineas.push(format!("!include {archivo}"));
    }
    unir(&lineas)
}

fn inicio_bloque(nombre: &str) -> String {
    format!("# --- Panel de Administración: {nombre} (no editar a mano) ---")
}

fn fin_bloque(nombre: &str) -> String {
    format!("# --- Fin: {nombre} ---")
}

/// El contenido del bloque del panel con ese nombre, si está.
pub fn bloque(texto: &str, nombre: &str) -> Option<String> {
    let (inicio, fin) = (inicio_bloque(nombre), fin_bloque(nombre));
    let lineas: Vec<&str> = texto.lines().collect();
    let desde = lineas.iter().position(|l| *l == inicio)? + 1;
    let hasta = lineas[desde..].iter().position(|l| *l == fin).map_or(lineas.len(), |lugar| desde + lugar);
    Some(lineas[desde..hasta].join("\n"))
}

/// El texto con el bloque reemplazado; sin contenido, se quita.
pub fn poner_bloque(texto: &str, nombre: &str, contenido: &str) -> String {
    let (inicio, fin) = (inicio_bloque(nombre), fin_bloque(nombre));
    let mut lineas: Vec<String> = texto.lines().map(str::to_owned).collect();
    if let Some(desde) = lineas.iter().position(|l| *l == inicio) {
        let hasta = lineas[desde..].iter().position(|l| *l == fin).map_or(lineas.len(), |lugar| desde + lugar + 1);
        lineas.drain(desde..hasta);
        // Sin la línea en blanco que lo separaba del resto.
        if desde > 0 && lineas[desde - 1].trim().is_empty() {
            lineas.remove(desde - 1);
        }
    }
    if !contenido.is_empty() {
        if lineas.last().is_some_and(|ultima| !ultima.trim().is_empty()) {
            lineas.push(String::new());
        }
        lineas.push(inicio);
        lineas.extend(contenido.trim_end_matches('\n').lines().map(str::to_owned));
        lineas.push(fin);
    }
    unir(&lineas)
}

// --- Vista previa ----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Paso {
    Igual,
    Quita,
    Pone,
}

/// Los pasos que llevan de `antes` a `despues`, línea a línea.
fn pasos(antes: &[&str], despues: &[&str]) -> Vec<Paso> {
    let comienzo = antes.iter().zip(despues).take_while(|(a, b)| a == b).count();
    let (a, b) = (&antes[comienzo..], &despues[comienzo..]);
    let cola = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[..a.len() - cola], &b[..b.len() - cola]);
    // largo[i][j]: líneas comunes entre a[i..] y b[j..].
    let ancho = b.len() + 1;
    let mut largo = vec![0u32; (a.len() + 1) * ancho];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            largo[i * ancho + j] =
                if a[i] == b[j] { largo[(i + 1) * ancho + j + 1] + 1 } else { largo[(i + 1) * ancho + j].max(largo[i * ancho + j + 1]) };
        }
    }
    let mut resultado = vec![Paso::Igual; comienzo];
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            resultado.push(Paso::Igual);
            i += 1;
            j += 1;
        } else if i < a.len() && (j == b.len() || largo[(i + 1) * ancho + j] >= largo[i * ancho + j + 1]) {
            resultado.push(Paso::Quita);
            i += 1;
        } else {
            resultado.push(Paso::Pone);
            j += 1;
        }
    }
    resultado.extend(std::iter::repeat_n(Paso::Igual, cola));
    resultado
}

fn rango(desde: usize, largo: usize) -> String {
    match largo {
        1 => format!("{}", desde + 1),
        0 => format!("{desde},0"),
        _ => format!("{},{largo}", desde + 1),
    }
}

/// Líneas de contexto alrededor de cada cambio.
const CONTEXTO: usize = 1;

/// Las líneas que cambian, en formato diff unificado.
pub fn diferencias(nombre: &str, antes: &str, despues: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (antes.lines().collect(), despues.lines().collect());
    let pasos = pasos(&a, &b);
    let cambios: Vec<usize> = pasos.iter().enumerate().filter(|(_, p)| **p != Paso::Igual).map(|(i, _)| i).collect();
    let Some(&primero) = cambios.first() else { return String::new() };
    // Tramos de cambios a los que separa poco contexto.
    let mut tramos: Vec<(usize, usize)> = vec![(primero, primero)];
    for &cambio in &cambios[1..] {
        let ultimo = tramos.last_mut().expect("hay al menos un tramo");
        if cambio - ultimo.1 - 1 <= 2 * CONTEXTO { ultimo.1 = cambio } else { tramos.push((cambio, cambio)) }
    }
    let mut salida = format!("--- {nombre} (actual)\n+++ {nombre} (nuevo)\n");
    for (primero, ultimo) in tramos {
        let (desde, hasta) = (primero.saturating_sub(CONTEXTO), (ultimo + CONTEXTO + 1).min(pasos.len()));
        // Por qué línea de cada lado va el paso `desde`.
        let en_a = pasos[..desde].iter().filter(|p| **p != Paso::Pone).count();
        let en_b = pasos[..desde].iter().filter(|p| **p != Paso::Quita).count();
        let largo_a = pasos[desde..hasta].iter().filter(|p| **p != Paso::Pone).count();
        let largo_b = pasos[desde..hasta].iter().filter(|p| **p != Paso::Quita).count();
        salida += &format!("@@ -{} +{} @@\n", rango(en_a, largo_a), rango(en_b, largo_b));
        let (mut i, mut j) = (en_a, en_b);
        for paso in &pasos[desde..hasta] {
            match paso {
                Paso::Igual => {
                    salida += &format!(" {}\n", a[i]);
                    i += 1;
                    j += 1;
                }
                Paso::Quita => {
                    salida += &format!("-{}\n", a[i]);
                    i += 1;
                }
                Paso::Pone => {
                    salida += &format!("+{}\n", b[j]);
                    j += 1;
                }
            }
        }
    }
    salida
}

#[cfg(test)]
mod tests;
