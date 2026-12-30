//! Administrador de archivos.
//!
//! Cuando falta permiso no se pregunta aquí: sale `FaltaPermiso` y la
//! interfaz ofrece reintentar como root. Los permisos se comprueban antes
//! de empezar (ver `nucleo::permisos`): copiar una carpeta grande y
//! enterarse al final de que un archivo no se podía leer es tiempo perdido.

use std::path::Path;

use nucleo::ResultadoComando;
use nucleo::archivos::{self as logica, elementos, plural};
use nucleo::listado::{self, Entrada, Tamano};
use nucleo::permisos::{self, Comprobacion};
use nucleo::rutas;
use nucleo::shell::citar;

use super::{ErrorOperacion, Remoto};
use crate::cancelacion::Cancelacion;
use crate::conexion::Conexion;
use crate::error::ErrorRemoto;
use crate::sftp::{ErrorSftp, PorComandos, Sftp};
use crate::transferencia::{self, PlanSubida, Progreso};

#[cfg(test)]
mod tests;

const TIEMPO: u64 = nucleo::comando::TIEMPO_COMANDO;
const SIN_ROOT: &str =
    "las transferencias usan la identidad del usuario conectado, sin privilegios de root.";

// --- Ejecución con reintento como root -------------------------------------------

/// Corre el comando; si faltó permiso y no se era root, lo dice.
fn ejecutar(r: &dyn Remoto, comando: &str, como_root: bool, error: &str) -> Result<ResultadoComando, ErrorOperacion> {
    let resultado = r.correr(comando, como_root, None, TIEMPO)?;
    if !resultado.ok() && !como_root && listado::falta_permiso(&resultado) {
        return Err(ErrorOperacion::FaltaPermiso {
            mensaje: format!("{error}.\n\n{}", resultado.mensaje()),
            pregunta: "¿Desea reintentarlo con privilegios de root?".to_owned(),
        });
    }
    Ok(resultado)
}

/// Lo que falta para hacer la operación sin root. Si el servidor no
/// responde a tiempo no hay problemas que informar: no comprobar no puede
/// impedir trabajar.
pub(crate) fn comprobar(
    r: &dyn Remoto,
    comprobaciones: &[Comprobacion],
    limite: u64,
) -> Result<permisos::Resultado, ErrorOperacion> {
    if comprobaciones.is_empty() {
        return Ok(permisos::Resultado::default());
    }
    match r.correr(&permisos::comando(comprobaciones, limite), false, None, limite + 30) {
        Ok(salida) => Ok(permisos::leer(&salida.stdout)),
        Err(error @ (ErrorRemoto::ConexionPerdida | ErrorRemoto::ContenedorPerdido(_) | ErrorRemoto::Cancelada)) => {
            Err(error.into())
        }
        Err(_) => Ok(permisos::Resultado { agotado: true, ..Default::default() }),
    }
}

/// Antes de empezar: si sin root no se va a poder, lo dice ya.
fn exigir_permisos(
    r: &dyn Remoto,
    como_root: bool,
    comprobaciones: &[Comprobacion],
    error: &str,
) -> Result<(), ErrorOperacion> {
    if como_root {
        return Ok(());
    }
    let comprobacion = comprobar(r, comprobaciones, permisos::LIMITE_CORTA)?;
    if comprobacion.ok() {
        return Ok(());
    }
    Err(ErrorOperacion::FaltaPermiso {
        mensaje: format!("{error}.\n\n{}", comprobacion.texto()),
        pregunta: "¿Desea hacerlo con privilegios de root?".to_owned(),
    })
}

fn exigir_ok(resultado: &ResultadoComando, herramienta: Option<&str>) -> Result<(), ErrorOperacion> {
    if resultado.ok() { Ok(()) } else { Err(ErrorOperacion::fallo(logica::mensaje_fallo(resultado, herramienta))) }
}

fn validar(rutas: &[String]) -> Result<(), ErrorOperacion> {
    logica::validar_rutas(rutas).map_err(ErrorOperacion::Validacion)
}

/// El fallo de una transferencia, para mostrar.
pub(crate) fn error_sftp(error: ErrorSftp, titulo: &str) -> ErrorOperacion {
    match error {
        ErrorSftp::ConexionPerdida => ErrorRemoto::ConexionPerdida.into(),
        ErrorSftp::Cancelada => ErrorRemoto::Cancelada.into(),
        ErrorSftp::SinPermiso(_) => ErrorOperacion::fallo(format!(
            "{titulo}: no tiene permiso. Las transferencias usan la identidad del usuario conectado, sin privilegios \
             de root."
        )),
        ErrorSftp::NoExiste(detalle) | ErrorSftp::Otro(detalle) => ErrorOperacion::fallo(format!("{titulo}: {detalle}")),
    }
}

/// El SFTP de la conexión (dentro de un contenedor, el hecho con
/// comandos), para las transferencias. `titulo` encabeza el error.
pub fn abrir_sftp<'a>(conexion: &'a Conexion, titulo: &str) -> Result<Box<dyn Sftp + 'a>, ErrorOperacion> {
    conexion.abrir_sftp().map_err(|error| error_sftp(error, titulo))
}

// --- Listado ---------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listado {
    /// La ruta real de la carpeta.
    pub ruta: String,
    pub entradas: Vec<Entrada>,
    /// Lo que el servidor avisó aunque haya listado (algo que no pudo leer).
    pub aviso: String,
    pub como_root: bool,
}

/// El motivo más común por el que no se abre una carpeta, dicho en claro:
/// lo que responde el servidor depende de su idioma y de su shell.
fn por_que_no_abre(r: &dyn Remoto, ruta: &str, como_root: bool) -> Option<String> {
    let citada = citar(ruta);
    let comando = format!("if [ -d {citada} ]; then echo carpeta; elif [ -e {citada} ]; then echo otro; else echo nada; fi");
    let resultado = r.correr(&comando, como_root, None, TIEMPO).ok()?;
    match resultado.stdout.trim() {
        "otro" => Some(format!("«{ruta}» no es una carpeta.")),
        "nada" => Some(format!("No existe la carpeta «{ruta}».")),
        _ => None,
    }
}

pub fn listar(r: &dyn Remoto, ruta: &str, como_root: bool) -> Result<Listado, ErrorOperacion> {
    let como_root = como_root || r.es_root();
    let ruta = if ruta.is_empty() { "." } else { ruta };
    let resultado = ejecutar(r, &listado::comando_listar(ruta), como_root, "No se pudo abrir la carpeta")?;
    let Some((destino, registros)) = listado::separar_ruta(&resultado.stdout) else {
        let mensaje = match resultado.mensaje() {
            mensaje if mensaje.is_empty() => format!("No se pudo abrir '{ruta}' (código {})", resultado.estado),
            mensaje => por_que_no_abre(r, ruta, como_root).unwrap_or(mensaje),
        };
        return Err(ErrorOperacion::fallo(mensaje));
    };
    Ok(Listado {
        ruta: if destino.is_empty() { "/".to_owned() } else { destino.to_owned() },
        entradas: listado::parsear(registros),
        aviso: if resultado.ok() { String::new() } else { resultado.stderr.trim().to_owned() },
        como_root,
    })
}

/// Lo que ocupa una carpeta. Se pide aparte, después de listar, porque
/// recorrer el árbol puede tardar. Que falte permiso no se pregunta: el
/// total sale marcado como parcial.
pub fn tamano(r: &dyn Remoto, ruta: &str, como_root: bool) -> Result<Tamano, ErrorOperacion> {
    validar(&[ruta.to_owned()])?;
    let resultado =
        r.correr(&listado::comando_tamano(ruta), como_root, None, u64::from(listado::LIMITE_TAMANO) + 15)?;
    Ok(listado::leer_tamano(&resultado))
}

/// Cuentas y grupos del servidor, para sugerir en «Cambiar propietario».
/// Vacíos si no se pudieron leer.
pub fn nombres(r: &dyn Remoto) -> (Vec<String>, Vec<String>) {
    let leer = |base: &str| match r.correr(&logica::cmd_nombres(base), false, None, TIEMPO) {
        Ok(resultado) if resultado.ok() => logica::leer_nombres(&resultado.stdout),
        _ => Vec::new(),
    };
    (leer("passwd"), leer("group"))
}

// --- Operaciones con comandos ----------------------------------------------------

pub fn pegar(
    r: &dyn Remoto,
    origenes: &[String],
    destino: &str,
    cortar: bool,
    como_root: bool,
) -> Result<String, ErrorOperacion> {
    let como_root = como_root || r.es_root();
    let mut todas = origenes.to_vec();
    todas.push(destino.to_owned());
    validar(&todas)?;
    let error = logica::error_pegar(cortar);
    exigir_permisos(r, como_root, &permisos::para_pegar(origenes, destino, cortar), error)?;
    let resultado = ejecutar(r, &logica::cmd_pegar(origenes, destino, cortar), como_root, error)?;
    exigir_ok(&resultado, None)?;
    Ok(logica::aviso_pegado(origenes.len(), cortar, destino))
}

/// Cambia el nombre de `origen` sin moverlo de carpeta. Si el nombre está
/// ocupado no toca nada.
pub fn renombrar(r: &dyn Remoto, origen: &str, nuevo: &str, como_root: bool) -> Result<String, ErrorOperacion> {
    const ERROR: &str = "No se pudo renombrar";
    let como_root = como_root || r.es_root();
    validar(&[origen.to_owned()])?;
    logica::validar_nombre(nuevo).map_err(ErrorOperacion::Validacion)?;
    exigir_permisos(r, como_root, &permisos::para_renombrar(origen), ERROR)?;
    let destino = rutas::unir(&rutas::padre(origen), nuevo);
    let resultado = ejecutar(r, &logica::cmd_renombrar(origen, &destino), como_root, ERROR)?;
    exigir_ok(&resultado, Some("mv"))?;
    if resultado.stdout.trim() == logica::YA_EXISTE {
        return Err(ErrorOperacion::Validacion(logica::texto_ocupado(nuevo)));
    }
    Ok(format!("Se renombró '{}' a '{nuevo}'", rutas::nombre(origen)))
}

pub fn eliminar(r: &dyn Remoto, rutas: &[String], como_root: bool) -> Result<String, ErrorOperacion> {
    let como_root = como_root || r.es_root();
    validar(rutas)?;
    exigir_permisos(r, como_root, &permisos::para_eliminar(rutas), "No se pueden eliminar los elementos")?;
    let resultado = ejecutar(r, &logica::cmd_eliminar(rutas), como_root, "No se pudieron eliminar los elementos")?;
    exigir_ok(&resultado, Some("rm"))?;
    Ok(elementos(rutas.len(), "eliminado"))
}

pub fn cambiar_permisos(
    r: &dyn Remoto,
    rutas: &[String],
    modo: &str,
    recursivo: bool,
    como_root: bool,
) -> Result<String, ErrorOperacion> {
    let como_root = como_root || r.es_root();
    validar(rutas)?;
    if !logica::modo_valido(modo) {
        return Err(ErrorOperacion::Validacion("El modo debe ser un número octal de 3 o 4 cifras".to_owned()));
    }
    exigir_permisos(r, como_root, &permisos::para_cambiar_modo(rutas, recursivo), "No se pueden cambiar los permisos")?;
    let comando = logica::cmd_permisos(modo, recursivo, rutas);
    let resultado = ejecutar(r, &comando, como_root, "No se pudieron cambiar los permisos")?;
    exigir_ok(&resultado, None)?;
    Ok(format!("Permisos cambiados a {modo}"))
}

/// chown siempre necesita root, así que no tiene sentido intentarlo como
/// el usuario conectado para que falle y haya que reintentar.
pub fn cambiar_propietario(
    r: &dyn Remoto,
    rutas: &[String],
    usuario: &str,
    grupo: &str,
    recursivo: bool,
) -> Result<String, ErrorOperacion> {
    validar(rutas)?;
    let Some(especificacion) = logica::especificacion_propietario(usuario, grupo) else {
        return Err(ErrorOperacion::Validacion("Indique un propietario, un grupo, o ambos".to_owned()));
    };
    let resultado = r.correr(&logica::cmd_propietario(&especificacion, recursivo, rutas), true, None, TIEMPO)?;
    exigir_ok(&resultado, None)?;
    Ok("Propietario cambiado".to_owned())
}

// --- Subida ----------------------------------------------------------------------

/// Antes de mandar los archivos: que el destino exista y sea una carpeta
/// (la subida crea lo que va dentro, no el destino), y que se pueda
/// escribir. `nombres` son los del primer nivel, que son los que pueden
/// pisar algo que ya existe.
pub fn comprobar_subida(r: &dyn Remoto, destino: &str, nombres: &[String]) -> Result<(), ErrorOperacion> {
    validar(&[destino.to_owned()])?;
    let resultado = r.correr(&logica::cmd_es_carpeta(destino), false, None, TIEMPO)?;
    match resultado.stdout.trim() {
        "carpeta" => {}
        "otro" => return Err(ErrorOperacion::fallo(format!("Subir al servidor: {destino} no es una carpeta."))),
        _ => {
            return Err(ErrorOperacion::fallo(format!(
                "Subir al servidor: la carpeta {destino} ya no existe o no se puede acceder a ella. Actualice el \
                 listado."
            )));
        }
    }
    let comprobacion = comprobar(r, &permisos::para_subir(destino, nombres), permisos::LIMITE_CORTA)?;
    if !comprobacion.ok() {
        return Err(ErrorOperacion::fallo(format!("Subir al servidor: {SIN_ROOT}\n\n{}", comprobacion.texto())));
    }
    Ok(())
}

/// Sube lo del plan. Devuelve lo que se omitió.
pub fn subir(
    _r: &dyn Remoto,
    sftp: &dyn Sftp,
    plan: &PlanSubida,
    destino: &str,
    cancelacion: Option<&Cancelacion>,
    informar: &mut dyn FnMut(u64, u64, &str),
) -> Result<Vec<String>, ErrorOperacion> {
    transferencia::subir(sftp, plan, destino, cancelacion, &mut Progreso::nuevo(plan.total, informar))
        .map_err(|e| error_sftp(e, "Subir al servidor"))
}

pub fn exito_archivos(cantidad: usize, destino: &str) -> String {
    format!("{} a {destino}", elementos(cantidad, "subido"))
}

pub fn exito_carpeta(carpeta: &str, cantidad: usize, destino: &str) -> String {
    format!("Carpeta '{carpeta}' subida a {destino} ({cantidad} archivo{})", plural(cantidad))
}

pub fn exito_descarga(cantidad: usize, carpeta: &str) -> String {
    format!("{} a {carpeta}", elementos(cantidad, "descargado"))
}

// --- Descarga --------------------------------------------------------------------

const PREGUNTA_DESCARGA: &str = "¿Desea descargarlo con privilegios de root?";

/// Antes de bajar: si algo no se puede leer, la descarga por SFTP fallaría
/// recién al llegar a eso. `true` si hay que leer como root (y la sesión
/// ya está elevada); si no lo está, `FaltaPermiso`.
pub fn comprobar_descarga(r: &dyn Remoto, rutas: &[String]) -> Result<bool, ErrorOperacion> {
    validar(rutas)?;
    let comprobacion = comprobar(r, &permisos::para_descargar(rutas), permisos::LIMITE_LARGA)?;
    if comprobacion.ok() {
        return Ok(false);
    }
    if r.es_root() {
        return Ok(true);
    }
    Err(ErrorOperacion::FaltaPermiso {
        mensaje: format!("Descargar del servidor.\n\n{}", comprobacion.texto()),
        pregunta: PREGUNTA_DESCARGA.to_owned(),
    })
}

/// Baja las rutas dentro de una carpeta de este equipo. Va por SFTP, que
/// es más rápido; como root se lee con comandos, porque SFTP no puede
/// elevarse. Devuelve lo que se omitió.
pub fn descargar(
    r: &dyn Remoto,
    sftp: &dyn Sftp,
    rutas: &[String],
    carpeta: &Path,
    como_root: bool,
    cancelacion: Option<&Cancelacion>,
    informar: &mut dyn FnMut(u64, u64, &str),
) -> Result<Vec<String>, ErrorOperacion> {
    const TITULO: &str = "Descargar del servidor";
    validar(rutas)?;
    if !como_root {
        let resultado = transferencia::descargar(sftp, rutas, carpeta, cancelacion, &mut Progreso::nuevo(0, informar));
        match resultado {
            Err(ErrorSftp::SinPermiso(_)) if r.es_root() => {}
            Err(ErrorSftp::SinPermiso(_)) => {
                return Err(ErrorOperacion::FaltaPermiso {
                    mensaje: format!("{TITULO}: no tiene permiso para leer lo seleccionado."),
                    pregunta: PREGUNTA_DESCARGA.to_owned(),
                });
            }
            otro => return otro.map_err(|e| error_sftp(e, TITULO)),
        }
    }
    r.exigir_root()?;
    let como_root = PorComandos::nuevo(r, true);
    transferencia::descargar(&como_root, rutas, carpeta, cancelacion, &mut Progreso::nuevo(0, informar))
        .map_err(|e| error_sftp(e, TITULO))
}
