//! Bases de datos: lo que se le pide a los motores del servidor.
//!
//! Todo va como root y con el SQL por la entrada estándar. Si el motor
//! pide la contraseña de su root, va como primera línea de esa entrada.

use std::collections::BTreeSet;
use std::fmt;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Cursor, Read, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;
use nucleo::ResultadoComando;
use nucleo::bd::filas::{self, Modo};
use nucleo::bd::tablas::{self, Cambio, ErrorPlan, Formulario, Paso};
use nucleo::bd::{Base, Columna, Dato, ErrorBd, Fila, Motor, Tabla, Usuario, bases as textos, privilegios as permisos};
use zeroize::Zeroizing;

use super::{ErrorOperacion, Remoto};
use crate::cancelacion::Cancelacion;
use crate::error::ErrorRemoto;
use crate::tareas::ErrorTarea;

/// Segundos que puede tardar una consulta.
pub const TIEMPO_SQL: u64 = 300;

/// Cada cuántas líneas de un volcado se avisa del avance al revisarlo.
const LINEAS_POR_AVISO: usize = 2000;

/// Un motor y la contraseña de su root, si la pidió.
#[derive(Clone)]
pub struct Acceso {
    pub motor: Motor,
    pub clave: Option<Zeroizing<String>>,
}

impl Acceso {
    /// Lo que va por la entrada: la contraseña, si hay, y después `resto`.
    fn entrada(&self, resto: &str) -> Zeroizing<String> {
        Zeroizing::new(match &self.clave {
            Some(clave) => format!("{}\n{resto}", clave.as_str()),
            None => resto.to_owned(),
        })
    }
}

/// Por qué no se hizo algo con un motor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorMotor {
    /// El motor pide la contraseña de su root (o la que se dio no vale).
    Clave,
    /// El motor rechazó la operación: el mensaje es el suyo.
    Bd(String),
    /// Lo que se pidió no vale.
    Validacion(String),
    /// Se canceló; el texto dice cómo quedó todo.
    Cancelada(String),
    Operacion(ErrorOperacion),
}

impl fmt::Display for ErrorMotor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorMotor::Clave => f.write_str("El motor de base de datos pide la contraseña de su usuario root."),
            ErrorMotor::Bd(mensaje) | ErrorMotor::Validacion(mensaje) | ErrorMotor::Cancelada(mensaje) => f.write_str(mensaje),
            ErrorMotor::Operacion(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ErrorMotor {}

impl From<ErrorRemoto> for ErrorMotor {
    fn from(error: ErrorRemoto) -> Self {
        ErrorMotor::Operacion(ErrorOperacion::Remoto(error))
    }
}

impl From<ErrorBd> for ErrorMotor {
    fn from(error: ErrorBd) -> Self {
        match error {
            ErrorBd::Acceso => ErrorMotor::Clave,
            ErrorBd::Otro(mensaje) => ErrorMotor::Bd(mensaje),
        }
    }
}

impl From<ErrorMotor> for ErrorTarea {
    fn from(error: ErrorMotor) -> Self {
        match error {
            ErrorMotor::Cancelada(mensaje) => ErrorTarea::Cancelada(mensaje),
            ErrorMotor::Operacion(error) => error.into(),
            otro => ErrorTarea::Otro(otro.to_string()),
        }
    }
}

fn no_existe(mensaje: String) -> ErrorMotor {
    ErrorMotor::Operacion(ErrorOperacion::NoExiste(mensaje))
}

// --- Motores -----------------------------------------------------------------

/// Los motores instalados en el servidor.
pub fn detectar(remoto: &dyn Remoto) -> Result<Vec<Motor>, ErrorOperacion> {
    let resultado = remoto.correr(&nucleo::bd::cmd_deteccion(), false, None, textos::TIEMPO_DETECCION)?;
    Ok(Motor::detectar(&resultado.stdout))
}

/// Manda `sql` al motor, dentro de la base `bd` si se da, y devuelve las
/// filas que contestó.
pub fn consultar(remoto: &dyn Remoto, acceso: &Acceso, sql: &str, bd: Option<&str>) -> Result<Vec<Vec<Dato>>, ErrorMotor> {
    let comando = acceso.motor.preparar(sql, bd, acceso.clave.is_some());
    let entrada = acceso.entrada(&Zeroizing::new(comando.entrada));
    let resultado = remoto.correr(&comando.texto, true, Some(&entrada), TIEMPO_SQL)?;
    if !resultado.ok() {
        return Err(acceso.motor.error(resultado.estado, &resultado.stdout, &resultado.stderr).into());
    }
    Ok(acceso.motor.leer(&resultado.stdout)?)
}

/// Inicia el servicio del motor.
pub fn iniciar(remoto: &dyn Remoto, motor: &Motor) -> Result<(), ErrorMotor> {
    let resultado = remoto.correr(&motor.cmd_iniciar(), true, None, TIEMPO_SQL)?;
    if resultado.ok() {
        return Ok(());
    }
    let dicho = if resultado.stderr.trim().is_empty() { resultado.stdout.trim() } else { resultado.stderr.trim() };
    Err(ErrorMotor::Bd(if dicho.is_empty() { "No se pudo iniciar el servicio.".to_owned() } else { dicho.to_owned() }))
}

// --- Bases -------------------------------------------------------------------

pub fn bases(remoto: &dyn Remoto, acceso: &Acceso) -> Result<Vec<Base>, ErrorMotor> {
    let filas = consultar(remoto, acceso, &acceso.motor.sql_listar_bases(), None)?;
    Ok(acceso.motor.leer_bases(&filas))
}

/// Las codificaciones del motor, (valor, etiqueta), y la predeterminada.
pub type Codificaciones = (Vec<(String, String)>, &'static str);

pub fn codificaciones(remoto: &dyn Remoto, acceso: &Acceso) -> Result<Codificaciones, ErrorMotor> {
    let filas = match acceso.motor.sql_codificaciones() {
        Some(sql) => consultar(remoto, acceso, &sql, None)?,
        None => Vec::new(),
    };
    Ok(acceso.motor.leer_codificaciones(&filas))
}

fn exigir_base(remoto: &dyn Remoto, acceso: &Acceso, bd: &str) -> Result<(), ErrorMotor> {
    if bases(remoto, acceso)?.iter().any(|b| b.nombre == bd) {
        Ok(())
    } else {
        Err(no_existe(format!("La base de datos «{bd}» ya no existe.")))
    }
}

fn validar_base_nueva(remoto: &dyn Remoto, acceso: &Acceso, nombre: &str) -> Result<(), ErrorMotor> {
    let existentes = textos::nombres_bases(&bases(remoto, acceso)?);
    textos::validar_base_nueva(&acceso.motor, nombre, &existentes).map_or(Ok(()), |error| Err(ErrorMotor::Validacion(error)))
}

pub fn crear_base(remoto: &dyn Remoto, acceso: &Acceso, nombre: &str, codificacion: &str) -> Result<(), ErrorMotor> {
    // La codificación va tal cual en el SQL: solo vale un nombre simple.
    if codificacion.is_empty() || !codificacion.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(ErrorMotor::Validacion("Esa codificación no es válida.".to_owned()));
    }
    validar_base_nueva(remoto, acceso, nombre)?;
    consultar(remoto, acceso, &acceso.motor.sql_crear_base(nombre, codificacion), None)?;
    Ok(())
}

pub fn eliminar_base(remoto: &dyn Remoto, acceso: &Acceso, bd: &str) -> Result<(), ErrorMotor> {
    exigir_base(remoto, acceso, bd)?;
    consultar(remoto, acceso, &acceso.motor.sql_eliminar_base(bd), None)?;
    Ok(())
}

// --- Tablas y estructura -------------------------------------------------------

pub fn tablas(remoto: &dyn Remoto, acceso: &Acceso, bd: &str) -> Result<Vec<Tabla>, ErrorMotor> {
    let filas = consultar(remoto, acceso, &acceso.motor.sql_listar_tablas(bd), acceso.motor.en_base(bd))?;
    Ok(acceso.motor.leer_tablas(&filas))
}

/// La tabla como la ve el servidor ahora.
pub fn tabla_de(remoto: &dyn Remoto, acceso: &Acceso, bd: &str, tabla: &Tabla) -> Result<Tabla, ErrorMotor> {
    tablas(remoto, acceso, bd)?
        .into_iter()
        .find(|t| t.esquema == tabla.esquema && t.nombre == tabla.nombre)
        .ok_or_else(|| no_existe(format!("La tabla «{}» ya no existe.", tabla.nombre)))
}

pub fn crear_tabla(remoto: &dyn Remoto, acceso: &Acceso, bd: &str, nombre: &str, columnas: &[Formulario]) -> Result<(), ErrorMotor> {
    let motor = &acceso.motor;
    let vacia = Columna::vacia();
    let columnas: Vec<Columna> = columnas.iter().map(|f| tablas::armar_columna(&vacia, f)).collect();
    let existentes = tablas::nombres_tablas(&tablas(remoto, acceso, bd)?);
    if let Some((error, _)) = tablas::validar_creacion(motor, nombre, &existentes, &columnas) {
        return Err(ErrorMotor::Validacion(error));
    }
    consultar(remoto, acceso, &tablas::sql_crear_tabla(motor, bd, nombre, &columnas), Some(bd))?;
    Ok(())
}

pub fn eliminar_tabla(remoto: &dyn Remoto, acceso: &Acceso, bd: &str, tabla: &Tabla) -> Result<(), ErrorMotor> {
    let tabla = tabla_de(remoto, acceso, bd, tabla)?;
    consultar(remoto, acceso, &acceso.motor.sql_eliminar_tabla(&tabla), Some(bd))?;
    Ok(())
}

fn leer_columnas(remoto: &dyn Remoto, acceso: &Acceso, bd: &str, tabla: &Tabla) -> Result<Vec<Columna>, ErrorMotor> {
    let filas = consultar(remoto, acceso, &acceso.motor.sql_columnas(tabla), acceso.motor.en_base(bd))?;
    Ok(acceso.motor.leer_columnas(&filas))
}

/// La tabla y sus columnas, como están ahora en el servidor.
pub fn columnas(remoto: &dyn Remoto, acceso: &Acceso, bd: &str, tabla: &Tabla) -> Result<(Tabla, Vec<Columna>), ErrorMotor> {
    let tabla = tabla_de(remoto, acceso, bd, tabla)?;
    let columnas = leer_columnas(remoto, acceso, bd, &tabla)?;
    Ok((tabla, columnas))
}

/// Qué se haría para aplicar `cambio`, con lo que el servidor tiene ahora.
pub fn plan_estructura(remoto: &dyn Remoto, acceso: &Acceso, bd: &str, tabla: &Tabla, cambio: &Cambio) -> Result<Paso, ErrorMotor> {
    let (tabla, columnas) = columnas(remoto, acceso, bd, tabla)?;
    tablas::plan_estructura(&acceso.motor, &tabla, &columnas, cambio).map_err(|error| match error {
        ErrorPlan::Validacion(mensaje, _) => ErrorMotor::Validacion(mensaje),
        ErrorPlan::NoExiste(mensaje) => no_existe(mensaje),
    })
}

/// Aplica `cambio`: vuelve a leer la tabla y arma el SQL desde cero, así
/// lo que se ejecuta es lo que vale ahora y no lo que se mostró.
pub fn aplicar_estructura(remoto: &dyn Remoto, acceso: &Acceso, bd: &str, tabla: &Tabla, cambio: &Cambio) -> Result<Paso, ErrorMotor> {
    let paso = plan_estructura(remoto, acceso, bd, tabla, cambio)?;
    if let Paso::Plan(plan) = &paso {
        consultar(remoto, acceso, &plan.sql, Some(bd))?;
    }
    Ok(paso)
}

// --- Filas -------------------------------------------------------------------

/// Las filas de una tabla tal como se leyeron: lo que se edita o se borra
/// después se identifica con estos valores, no con lo que muestra la lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lectura {
    pub bd: String,
    pub tabla: Tabla,
    pub columnas: Vec<Columna>,
    pub filas: Vec<Fila>,
    /// La tabla tiene más filas que las que se trajeron.
    pub hay_mas: bool,
}

pub fn leer_filas(remoto: &dyn Remoto, acceso: &Acceso, bd: &str, tabla: &Tabla) -> Result<Lectura, ErrorMotor> {
    let (tabla, columnas) = columnas(remoto, acceso, bd, tabla)?;
    let filas = consultar(remoto, acceso, &acceso.motor.sql_leer_filas(&tabla, &columnas), Some(bd))?;
    let (filas, hay_mas) = acceso.motor.leer_filas(&filas);
    Ok(Lectura { bd: bd.to_owned(), tabla, columnas, filas, hay_mas })
}

fn exigir_entradas(lectura: &Lectura, entradas: &[(Modo, String)]) -> Result<(), ErrorMotor> {
    if entradas.len() == lectura.columnas.len() {
        Ok(())
    } else {
        Err(ErrorMotor::Validacion("Las columnas de la tabla cambiaron. Vuelva a cargar la lista.".to_owned()))
    }
}

/// `entradas`: por columna y en orden, (modo, texto escrito).
pub fn agregar_fila(remoto: &dyn Remoto, acceso: &Acceso, lectura: &Lectura, entradas: &[(Modo, String)]) -> Result<(), ErrorMotor> {
    exigir_entradas(lectura, entradas)?;
    let valores = filas::valores(&lectura.columnas, entradas, None);
    consultar(remoto, acceso, &acceso.motor.sql_insertar(&lectura.tabla, &lectura.columnas, &valores), Some(&lectura.bd))?;
    Ok(())
}

/// Cómo terminó el cambio de una fila.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edicion {
    /// No se cambió ningún valor: no se pidió nada.
    SinCambios,
    /// El servidor no cambió ninguna fila: ya no está, o es otra.
    Ninguna,
    Hecho,
}

pub fn editar_fila(remoto: &dyn Remoto, acceso: &Acceso, lectura: &Lectura, fila: &Fila, entradas: &[(Modo, String)]) -> Result<Edicion, ErrorMotor> {
    exigir_entradas(lectura, entradas)?;
    let cambios = filas::valores(&lectura.columnas, entradas, Some(fila));
    if cambios.is_empty() {
        return Ok(Edicion::SinCambios);
    }
    let sql = acceso.motor.sql_actualizar(&lectura.tabla, &lectura.columnas, fila, &cambios);
    let afectadas = acceso.motor.contar(&consultar(remoto, acceso, &sql, Some(&lectura.bd))?);
    Ok(if afectadas == 0 { Edicion::Ninguna } else { Edicion::Hecho })
}

/// `false` si el servidor no borró ninguna fila.
pub fn eliminar_fila(remoto: &dyn Remoto, acceso: &Acceso, lectura: &Lectura, fila: &Fila) -> Result<bool, ErrorMotor> {
    let sql = acceso.motor.sql_eliminar_fila(&lectura.tabla, &lectura.columnas, fila);
    Ok(acceso.motor.contar(&consultar(remoto, acceso, &sql, Some(&lectura.bd))?) != 0)
}

// --- Usuarios y privilegios ------------------------------------------------------

pub fn usuarios(remoto: &dyn Remoto, acceso: &Acceso) -> Result<Vec<Usuario>, ErrorMotor> {
    let filas = consultar(remoto, acceso, &acceso.motor.sql_listar_usuarios(), None)?;
    Ok(acceso.motor.leer_usuarios(&filas))
}

/// El usuario, si sigue en el motor, y lo que tiene concedido sobre `bd`.
fn concedidos(remoto: &dyn Remoto, acceso: &Acceso, bd: &str, usuario: &Usuario) -> Result<(Usuario, nucleo::bd::Privilegios), ErrorMotor> {
    let usuario = usuarios(remoto, acceso)?
        .into_iter()
        .find(|u| u.nombre == usuario.nombre && u.host == usuario.host)
        .ok_or_else(|| no_existe("Ese usuario ya no existe.".to_owned()))?;
    let filas = consultar(remoto, acceso, &acceso.motor.sql_leer_privilegios(bd, &usuario), acceso.motor.en_base(bd))?;
    let actuales = acceso.motor.leer_privilegios(&filas);
    Ok((usuario, actuales))
}

/// Los privilegios de la lista que `usuario` tiene sobre `bd`.
pub fn privilegios(remoto: &dyn Remoto, acceso: &Acceso, bd: &str, usuario: &Usuario) -> Result<BTreeSet<String>, ErrorMotor> {
    let (_, actuales) = concedidos(remoto, acceso, bd, usuario)?;
    Ok(permisos::originales(&acceso.motor, &actuales))
}

type Conjunto = BTreeSet<String>;

/// (usuario, lo que tiene, agregar, quitar) para dejarle `marcados`.
fn cambios_privilegios(
    remoto: &dyn Remoto,
    acceso: &Acceso,
    bd: &str,
    usuario: &Usuario,
    marcados: &Conjunto,
) -> Result<(Usuario, nucleo::bd::Privilegios, Conjunto, Conjunto), ErrorMotor> {
    let (usuario, actuales) = concedidos(remoto, acceso, bd, usuario)?;
    let validos = permisos::nombres(&acceso.motor);
    let marcados: Conjunto = marcados.iter().filter(|p| validos.contains(&p.as_str())).cloned().collect();
    let (agregar, quitar) = permisos::cambios(&marcados, &permisos::originales(&acceso.motor, &actuales));
    Ok((usuario, actuales, agregar, quitar))
}

/// La pregunta antes de dejarle a `usuario` los privilegios `marcados`, o
/// `None` si ya son los que tiene.
pub fn plan_privilegios(remoto: &dyn Remoto, acceso: &Acceso, bd: &str, usuario: &Usuario, marcados: &Conjunto) -> Result<Option<String>, ErrorMotor> {
    let (usuario, _, agregar, quitar) = cambios_privilegios(remoto, acceso, bd, usuario, marcados)?;
    if agregar.is_empty() && quitar.is_empty() {
        return Ok(None);
    }
    Ok(Some(permisos::pregunta_aplicar(&acceso.motor, &usuario.etiqueta, bd, &agregar, &quitar)))
}

/// Deja a `usuario` con los privilegios `marcados`. `false` si no había
/// nada que cambiar.
pub fn aplicar_privilegios(remoto: &dyn Remoto, acceso: &Acceso, bd: &str, usuario: &Usuario, marcados: &Conjunto) -> Result<bool, ErrorMotor> {
    let motor = &acceso.motor;
    let (usuario, actuales, agregar, quitar) = cambios_privilegios(remoto, acceso, bd, usuario, marcados)?;
    if agregar.is_empty() && quitar.is_empty() {
        return Ok(false);
    }
    let esquemas: Vec<String> = match motor.sql_esquemas() {
        Some(sql) => consultar(remoto, acceso, &sql, motor.en_base(bd))?.iter().filter_map(|f| f.first().and_then(Dato::texto)).collect(),
        None => Vec::new(),
    };
    if let Some(sql) = motor.sql_aplicar_privilegios(bd, &usuario, &actuales, &agregar, &quitar, &esquemas) {
        consultar(remoto, acceso, &sql, motor.en_base(bd))?;
    }
    Ok(true)
}

/// Crea un usuario del motor y devuelve cómo se lo nombra.
pub fn crear_usuario(
    remoto: &dyn Remoto,
    acceso: &Acceso,
    nombre: &str,
    host: Option<&str>,
    clave: &Zeroizing<String>,
    confirmacion: &Zeroizing<String>,
) -> Result<String, ErrorMotor> {
    let motor = &acceso.motor;
    let nombre = nombre.trim();
    let host = if motor.usa_host() { Some(host.unwrap_or_default().trim()) } else { None };
    let existentes = usuarios(remoto, acceso)?;
    if let Some((error, _)) = permisos::validar_usuario_nuevo(motor, nombre, host, clave, confirmacion, &existentes) {
        return Err(ErrorMotor::Validacion(error));
    }
    let sql = Zeroizing::new(motor.sql_crear_usuario(nombre, host, clave));
    consultar(remoto, acceso, &sql, None)?;
    Ok(permisos::etiqueta_usuario(nombre, host))
}

// --- Exportar ------------------------------------------------------------------

/// Cuenta lo que se escribe y avisa.
struct Contador<'a, W: Write> {
    destino: W,
    escritos: u64,
    al_avanzar: &'a mut dyn FnMut(u64),
}

impl<W: Write> Write for Contador<'_, W> {
    fn write(&mut self, datos: &[u8]) -> io::Result<usize> {
        let cantidad = self.destino.write(datos)?;
        self.escritos += cantidad as u64;
        (self.al_avanzar)(self.escritos);
        Ok(cantidad)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.destino.flush()
    }
}

/// El archivo de la exportación, comprimido o no.
enum Salida {
    Plano(File),
    Gzip(GzEncoder<File>),
}

impl Salida {
    /// Escribe lo que falte, con el final del gzip, y dice si se pudo.
    fn terminar(self) -> io::Result<()> {
        match self {
            Salida::Plano(mut archivo) => archivo.flush(),
            Salida::Gzip(compresor) => compresor.finish()?.flush(),
        }
    }
}

impl Write for Salida {
    fn write(&mut self, datos: &[u8]) -> io::Result<usize> {
        match self {
            Salida::Plano(archivo) => archivo.write(datos),
            Salida::Gzip(compresor) => compresor.write(datos),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Salida::Plano(archivo) => archivo.flush(),
            Salida::Gzip(compresor) => compresor.flush(),
        }
    }
}

/// Donde se escribe mientras dura la exportación: así un archivo que ya
/// estaba en `destino` no se pierde si falla.
fn parcial(destino: &Path) -> PathBuf {
    let mut nombre = destino.file_name().unwrap_or_default().to_owned();
    nombre.push(".parcial");
    destino.with_file_name(nombre)
}

fn fallo_local(que: &str, error: &io::Error) -> ErrorMotor {
    ErrorMotor::Operacion(ErrorOperacion::fallo(format!("{que}: {error}")))
}

/// Vuelca `bd` en `destino`, comprimido con gzip si `comprimir`, y devuelve
/// el tamaño del archivo. `al_avanzar` recibe los bytes de SQL recibidos.
#[allow(clippy::too_many_arguments)]
pub fn exportar(
    remoto: &dyn Remoto,
    acceso: &Acceso,
    bd: &str,
    solo_estructura: bool,
    comprimir: bool,
    destino: &Path,
    cancelacion: Option<&Cancelacion>,
    al_avanzar: &mut dyn FnMut(u64),
) -> Result<u64, ErrorMotor> {
    exigir_base(remoto, acceso, bd)?;
    let temporal = parcial(destino);
    let resultado = volcar(remoto, acceso, bd, solo_estructura, comprimir, &temporal, cancelacion, al_avanzar)
        .and_then(|()| std::fs::rename(&temporal, destino).map_err(|e| fallo_local("No se pudo guardar el archivo", &e)))
        .and_then(|()| std::fs::metadata(destino).map(|m| m.len()).map_err(|e| fallo_local("No se pudo guardar el archivo", &e)));
    if resultado.is_err() {
        let _ = std::fs::remove_file(&temporal);
    }
    resultado
}

#[allow(clippy::too_many_arguments)]
fn volcar(
    remoto: &dyn Remoto,
    acceso: &Acceso,
    bd: &str,
    solo_estructura: bool,
    comprimir: bool,
    temporal: &Path,
    cancelacion: Option<&Cancelacion>,
    al_avanzar: &mut dyn FnMut(u64),
) -> Result<(), ErrorMotor> {
    const NO_SE_GUARDO: &str = "No se pudo guardar el archivo";
    let comando = acceso.motor.cmd_exportar(bd, solo_estructura, acceso.clave.is_some());
    let archivo = File::create(temporal).map_err(|e| fallo_local(NO_SE_GUARDO, &e))?;
    let salida = if comprimir { Salida::Gzip(GzEncoder::new(archivo, Compression::new(6))) } else { Salida::Plano(archivo) };
    let mut contador = Contador { destino: salida, escritos: 0, al_avanzar };
    let clave = acceso.clave.as_ref().map(|_| acceso.entrada(""));
    let mut entrada = clave.as_ref().map(|c| Cursor::new(c.as_bytes()));
    let resultado = remoto.correr_binario(
        &comando.texto,
        true,
        entrada.as_mut().map(|e| e as &mut dyn Read),
        Some(&mut contador),
        cancelacion,
        &mut |_| {},
    )?;
    if !resultado.ok() {
        return Err(acceso.motor.error(resultado.estado, &resultado.stdout, &resultado.stderr).into());
    }
    // Al soltarlo, el compresor escribe su final sin decir si pudo: se
    // termina a mano, que sí lo dice.
    contador.destino.terminar().map_err(|e| fallo_local(NO_SE_GUARDO, &e))
}

// --- Importar ------------------------------------------------------------------

/// En qué anda una importación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Etapa {
    Revisando,
    Creando,
    Importando,
}

/// Lee el archivo contando lo leído.
struct Crudo {
    archivo: File,
    leidos: u64,
}

impl Read for Crudo {
    fn read(&mut self, destino: &mut [u8]) -> io::Result<usize> {
        let cantidad = self.archivo.read(destino)?;
        self.leidos += cantidad as u64;
        Ok(cantidad)
    }
}

/// El archivo que se importa, leído como SQL plano aunque venga comprimido.
/// El avance se mide sobre el archivo tal como está en disco: es el único
/// total que se conoce de antemano.
struct Volcado<'a> {
    texto: BufReader<Lector>,
    total: u64,
    cancelacion: Option<&'a Cancelacion>,
}

enum Lector {
    Plano(Crudo),
    Gzip(Box<MultiGzDecoder<Crudo>>),
}

impl Read for Lector {
    fn read(&mut self, destino: &mut [u8]) -> io::Result<usize> {
        match self {
            Lector::Plano(crudo) => crudo.read(destino),
            Lector::Gzip(gzip) => gzip.read(destino),
        }
    }
}

const CANCELADA: &str = "cancelada";

impl<'a> Volcado<'a> {
    fn abrir(ruta: &Path, cancelacion: Option<&'a Cancelacion>) -> io::Result<Self> {
        let mut archivo = File::open(ruta)?;
        let total = archivo.metadata()?.len();
        let mut inicio = [0u8; 2];
        let comprimido = archivo.read(&mut inicio)? == 2 && inicio == textos::GZIP_MAGICO;
        let archivo = File::open(ruta)?;
        let crudo = Crudo { archivo, leidos: 0 };
        let lector = if comprimido { Lector::Gzip(Box::new(MultiGzDecoder::new(crudo))) } else { Lector::Plano(crudo) };
        Ok(Volcado { texto: BufReader::with_capacity(64 * 1024, lector), total, cancelacion })
    }

    fn porcentaje(&self) -> u8 {
        let leidos = match self.texto.get_ref() {
            Lector::Plano(crudo) => crudo.leidos,
            Lector::Gzip(gzip) => gzip.get_ref().leidos,
        };
        leidos.saturating_mul(100).checked_div(self.total).map_or(100, |p| p.min(100) as u8)
    }

    fn cancelada(&self) -> bool {
        self.cancelacion.is_some_and(Cancelacion::cancelada)
    }
}

/// El volcado mientras se manda al motor: avisa del avance y se corta si
/// se cancela.
struct Envio<'a, 'b> {
    volcado: Volcado<'a>,
    al_avanzar: &'b mut dyn FnMut(Etapa, u8),
}

impl Read for Envio<'_, '_> {
    fn read(&mut self, destino: &mut [u8]) -> io::Result<usize> {
        if self.volcado.cancelada() {
            return Err(io::Error::other(CANCELADA));
        }
        let cantidad = self.volcado.texto.read(destino)?;
        (self.al_avanzar)(Etapa::Importando, self.volcado.porcentaje());
        Ok(cantidad)
    }
}

fn no_se_leyo(error: &io::Error) -> ErrorMotor {
    ErrorMotor::Bd(format!("No se pudo leer el archivo: {error}"))
}

/// Revisa el volcado entero antes de mandar nada: una vez que el cliente
/// lee un cambio de base, lo que sigue ya se escribe en la otra.
fn revisar(motor: &Motor, origen: &Path, cancelacion: Option<&Cancelacion>, al_avanzar: &mut dyn FnMut(Etapa, u8)) -> Result<(), ErrorMotor> {
    let mut volcado = Volcado::abrir(origen, cancelacion).map_err(|e| no_se_leyo(&e))?;
    let mut linea = Vec::new();
    let mut numero = 0usize;
    let mut revisor = motor.revisor();
    let mut hay_algo = false;
    loop {
        if numero.is_multiple_of(LINEAS_POR_AVISO) {
            if volcado.cancelada() {
                return Err(ErrorMotor::Cancelada(textos::importacion_cancelada(None)));
            }
            al_avanzar(Etapa::Revisando, volcado.porcentaje());
        }
        linea.clear();
        if volcado.texto.read_until(b'\n', &mut linea).map_err(|e| no_se_leyo(&e))? == 0 {
            // Un comprimido sin nada dentro crearía una base vacía.
            return if hay_algo { Ok(()) } else { Err(ErrorMotor::Validacion(textos::ARCHIVO_VACIO.to_owned())) };
        }
        numero += 1;
        hay_algo = hay_algo || !linea.trim_ascii().is_empty();
        if revisor.cambia(&linea) {
            return Err(ErrorMotor::Bd(textos::cambia_de_base(numero, &textos::sentencia_citada(&linea))));
        }
    }
}

/// Crea la base `nombre` y carga en ella el volcado `origen`. Si la carga
/// falla o se cancela, la base creada se elimina: todo queda como antes.
pub fn importar(
    remoto: &dyn Remoto,
    acceso: &Acceso,
    origen: &Path,
    nombre: &str,
    cancelacion: Option<&Cancelacion>,
    al_avanzar: &mut dyn FnMut(Etapa, u8),
) -> Result<(), ErrorMotor> {
    let motor = &acceso.motor;
    let tamano = std::fs::metadata(origen).map_err(|e| no_se_leyo(&e))?.len();
    if tamano == 0 {
        return Err(ErrorMotor::Validacion(textos::ARCHIVO_VACIO.to_owned()));
    }
    validar_base_nueva(remoto, acceso, nombre)?;
    al_avanzar(Etapa::Revisando, 0);
    revisar(motor, origen, cancelacion, al_avanzar)?;

    al_avanzar(Etapa::Creando, 0);
    let (_, predeterminada) = motor.leer_codificaciones(&[]);
    consultar(remoto, acceso, &motor.sql_crear_base(nombre, predeterminada), None)?;

    let cargado = cargar(remoto, acceso, origen, nombre, cancelacion, al_avanzar);
    let error = match cargado {
        Ok(()) => {
            al_avanzar(Etapa::Importando, 100);
            return Ok(());
        }
        // Sin conexión no hay cómo eliminar nada.
        Err(error @ ErrorMotor::Operacion(ErrorOperacion::Remoto(ErrorRemoto::ConexionPerdida | ErrorRemoto::SinSesion))) => return Err(error),
        Err(error) => error,
    };
    let eliminada = consultar(remoto, acceso, &motor.sql_eliminar_base(nombre), None).is_ok();
    let cancelada = cancelacion.is_some_and(Cancelacion::cancelada)
        || matches!(error, ErrorMotor::Operacion(ErrorOperacion::Remoto(ErrorRemoto::Cancelada)));
    Err(if cancelada {
        ErrorMotor::Cancelada(textos::importacion_cancelada(Some((nombre, eliminada))))
    } else {
        ErrorMotor::Bd(textos::mensaje_fallo_importar(&error.to_string(), nombre, eliminada))
    })
}

fn cargar(
    remoto: &dyn Remoto,
    acceso: &Acceso,
    origen: &Path,
    nombre: &str,
    cancelacion: Option<&Cancelacion>,
    al_avanzar: &mut dyn FnMut(Etapa, u8),
) -> Result<(), ErrorMotor> {
    let comando = acceso.motor.cmd_importar(nombre, acceso.clave.is_some());
    let volcado = Volcado::abrir(origen, cancelacion).map_err(|e| no_se_leyo(&e))?;
    al_avanzar(Etapa::Importando, 0);
    let previo = acceso.entrada("");
    let mut entrada = Cursor::new(previo.as_bytes()).chain(Envio { volcado, al_avanzar });
    let resultado: ResultadoComando = remoto.correr_binario(&comando.texto, true, Some(&mut entrada), None, cancelacion, &mut |_| {})?;
    if resultado.ok() {
        return Ok(());
    }
    let dicho = resultado.stderr.trim();
    Err(ErrorMotor::Bd(if dicho.is_empty() { format!("El cliente terminó con el código {}.", resultado.estado) } else { dicho.to_owned() }))
}

#[cfg(test)]
mod tests;
