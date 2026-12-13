//! Compresión y descompresión en el servidor: detectar las herramientas,
//! reconocer un archivo, comprobar antes de empezar y ejecutar siguiendo
//! el avance.
//!
//! Qué comando corresponde y cómo se lee el avance lo sabe
//! `nucleo::compresion`. La contraseña de un archivo cifrado nunca va en
//! el comando: se le entrega a la herramienta por su entrada.

use std::time::Instant;

use nucleo::compresion::avance::{Seguidor, leer_total};
use nucleo::compresion::entorno::{self, Entorno};
use nucleo::compresion::formatos;
use nucleo::compresion::operacion::{self as logica, Datos, Desenlace};
use nucleo::{permisos, rutas};
use zeroize::Zeroizing;

use super::archivos::comprobar;
use super::{ErrorOperacion, Remoto};
use crate::cancelacion::Cancelacion;
use crate::error::ErrorRemoto;

#[cfg(test)]
mod tests;

/// La detección es un puñado de `command -v`, pero en un servidor cargado
/// la primera orden de la sesión puede tardar.
const TIEMPO_DETECCION: u64 = 60;

/// Lo que se espera sin recibir una sola línea antes de dar la operación
/// por colgada. No es la duración máxima: mientras el comando informe
/// avance puede tardar lo que haga falta.
const TIEMPO_SIN_SALIDA: u64 = 4 * 3600;

/// Medir cuánto hay que comprimir es recorrer el árbol entero con `du`.
const TIEMPO_MEDICION: u64 = 900;

const TIEMPO_CORTO: u64 = 30;

/// Motores, vCPU y memoria del servidor.
pub fn detectar(r: &dyn Remoto) -> Result<Entorno, ErrorOperacion> {
    let resultado = r.correr(&entorno::cmd_deteccion(), false, None, TIEMPO_DETECCION)?;
    Ok(entorno::detectar(&resultado.stdout))
}

/// El formato de un archivo comprimido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconocido {
    /// Su posición entre los formatos que el servidor puede abrir.
    pub formato: Option<usize>,
    /// Lo que hay que decirle al usuario; vacío si no hay nada que decir.
    pub mensaje: String,
}

/// Reconoce el formato por el nombre o, si no alcanza, por el contenido.
pub fn reconocer(r: &dyn Remoto, entorno: &Entorno, archivo: &str) -> Result<Reconocido, ErrorOperacion> {
    let disponibles = formatos::formatos_descomprimir(entorno);
    let posicion = |formato| disponibles.iter().position(|f| Some(*f) == formato);
    if let Some(indice) = posicion(formatos::reconocer(archivo, Some(entorno))) {
        return Ok(Reconocido { formato: Some(indice), mensaje: String::new() });
    }
    let salida = r.correr(&formatos::comando_identificar(archivo), false, None, TIEMPO_DETECCION)?;
    Ok(match posicion(formatos::reconocer_por_tipo(&salida.stdout, entorno)) {
        Some(indice) => Reconocido {
            formato: Some(indice),
            mensaje: format!(
                "Formato reconocido por el contenido del archivo: {}",
                disponibles[indice].etiqueta(entorno)
            ),
        },
        None => Reconocido {
            formato: None,
            mensaje: format!(
                "No se pudo reconocer el formato de '{}'.\n\nElíjalo a mano en la lista de formatos.",
                rutas::nombre(archivo)
            ),
        },
    })
}

/// Las preguntas que hay que hacer antes de ejecutar.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Previa {
    /// Falta permiso: la pregunta para ejecutar como root.
    pub permiso: Option<String>,
    /// Había demasiado para revisar todos los permisos.
    pub permiso_incompleto: bool,
    /// La compresión no cabe en la memoria del servidor.
    pub memoria: Option<String>,
    /// Ya hay algo en el destino.
    pub existe: Option<String>,
}

fn validar(datos: &Datos, clave: &str, repetida: Option<&str>) -> Result<(), ErrorOperacion> {
    if datos.elementos.iter().all(|e| e.trim().is_empty()) {
        return Err(ErrorOperacion::Validacion("Elija primero sobre qué hay que trabajar".to_owned()));
    }
    if datos.destino.trim().is_empty() {
        return Err(ErrorOperacion::Validacion("Indique el destino".to_owned()));
    }
    logica::validar(datos, clave, repetida).map_or(Ok(()), |error| Err(ErrorOperacion::Validacion(error)))
}

/// Lo que se comprueba antes de ejecutar. Los permisos se miran aquí y no
/// al final: una compresión puede tardar horas, y enterarse entonces de
/// que un archivo no se podía leer es haberlas perdido. `root` es que ya
/// se decidió ejecutar como root. La contraseña la valida la interfaz, que
/// es quien la tiene.
pub fn preparar(r: &dyn Remoto, entorno: &Entorno, datos: &Datos, root: bool) -> Result<Previa, ErrorOperacion> {
    // La contraseña se da por puesta: aquí no llega.
    validar(datos, if datos.cifrar { "-" } else { "" }, None)?;
    let mut previa = Previa { memoria: logica::aviso_memoria(entorno, datos), ..Default::default() };
    if datos.comprimiendo {
        // Con la identidad con que se va a escribir: en una carpeta que
        // el usuario no puede mirar, todo le parecería libre.
        let destino = logica::destino_real(datos);
        let salida = r.correr(&formatos::comando_existe(&destino), root, None, TIEMPO_CORTO)?;
        if salida.stdout.contains("existe") {
            previa.existe = Some(format!("Ya hay algo en '{destino}'.\n\n¿Desea reemplazarlo?"));
        }
    }
    if !root {
        let necesarios = if datos.comprimiendo {
            permisos::para_comprimir(&datos.elementos, &datos.destino)
        } else {
            permisos::para_descomprimir(&datos.elementos[0], &datos.destino)
        };
        let comprobacion = comprobar(r, &necesarios, permisos::LIMITE_LARGA)?;
        previa.permiso_incompleto = comprobacion.agotado;
        if !comprobacion.ok() {
            previa.permiso =
                Some(format!("{}\n\n¿Desea ejecutarla con privilegios de root?", comprobacion.texto()));
        }
    }
    Ok(previa)
}

/// Cómo terminó la operación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fin {
    pub desenlace: Desenlace,
    /// Lo que se dice si salió bien.
    pub exito: String,
    /// Qué salió mal, en palabras de la herramienta.
    pub problemas: String,
    pub codigo: Option<i32>,
}

/// Si con este error no tiene sentido seguir. Un comando que no respondió
/// a tiempo no es eso.
fn corta(error: &ErrorRemoto) -> bool {
    !matches!(error, ErrorRemoto::Otro(_))
}

/// Comprime o extrae. Primero va con la identidad del usuario conectado;
/// `root` solo si se pidió, y la elevación tiene que estar hecha antes.
/// `al_avanzar` recibe el porcentaje, si se sabe, y el avance en palabras.
pub fn ejecutar(
    r: &dyn Remoto,
    entorno: &Entorno,
    datos: &Datos,
    clave: Option<&str>,
    root: bool,
    cancelacion: Option<&Cancelacion>,
    al_avanzar: &mut dyn FnMut(Option<u8>, &str),
) -> Result<Fin, ErrorOperacion> {
    let clave = clave.unwrap_or("");
    validar(datos, clave, None)?;
    let comando = logica::comando(entorno, datos);
    if comando.is_empty() {
        return Err(ErrorOperacion::Validacion("Ese formato no está disponible en el servidor.".to_owned()));
    }
    if root {
        r.exigir_root()?;
    }

    // Antes de empezar hay que saber contra qué se compara el avance:
    // cuántos bytes o cuántos archivos son en total.
    let medicion = logica::medicion(entorno, datos);
    let mut total = 0;
    if let Some(medicion) = medicion.as_ref().filter(|m| !m.comando_total.is_empty()) {
        al_avanzar(None, "Calculando el tamaño de lo que hay que procesar…");
        match r.correr_seguido(&medicion.comando_total, root, None, TIEMPO_MEDICION, cancelacion, &mut |_| {}) {
            Ok(cuenta) if cuenta.ok() => total = leer_total(&cuenta.stdout),
            Ok(_) => {}
            Err(error) if corta(&error) => return Err(error.into()),
            // Sin total no hay porcentaje, pero la operación se hace igual.
            Err(_) => {}
        }
    }

    let entrada = logica::entrada_clave(datos, clave).map(Zeroizing::new);
    let comienzo = Instant::now();
    let mut seguidor = Seguidor::nuevo(medicion, total);
    let resultado = r.correr_seguido(
        &comando,
        root,
        entrada.as_ref().map(|e| e.as_str()),
        TIEMPO_SIN_SALIDA,
        cancelacion,
        &mut |linea| {
            if let Some((porcentaje, detalle)) = seguidor.recibir(linea, comienzo.elapsed().as_secs_f64()) {
                al_avanzar(porcentaje, &detalle);
            }
        },
    )?;

    // Los avisos que juntó el seguidor valen más que las últimas líneas de
    // la salida: con `tar -v` esas son siempre nombres de archivo, y el
    // error quedó miles de líneas atrás.
    let problemas = match seguidor.problemas() {
        vacio if vacio.is_empty() => resultado.mensaje(),
        problemas => problemas,
    };
    let desenlace = logica::desenlace(resultado.ok(), Some(resultado.estado), datos.formato, root, &problemas);
    if matches!(desenlace, Desenlace::Exito | Desenlace::ConAvisos) {
        al_avanzar(Some(100), "100 %");
    }
    Ok(Fin { desenlace, exito: logica::mensaje_exito(datos), problemas, codigo: Some(resultado.estado) })
}
