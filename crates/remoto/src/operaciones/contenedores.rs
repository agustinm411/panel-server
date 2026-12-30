//! Contenedores de Docker: la lista, detener, reiniciar y eliminar, entrar
//! a uno, arrancar un proyecto Compose, el asistente de Compose y las
//! actualizaciones de imagen.
//!
//! Docker se prueba primero sin sudo; si responde que el usuario no puede
//! usar su socket (no está en el grupo docker), la operación pide elevar
//! (`ErrorRemoto::NecesitaRoot`) y la interfaz la repite ya con privilegios.
//! Si la sesión ya es root, se usa sudo directamente.

use nucleo::ResultadoComando;
use nucleo::contenedores::{
    self as logica, COMANDO_DETECCION, DENTRO_DE_CONTENEDOR, Fila, Motor, Operacion, SIN_MOTORES, TIEMPO_ARRANCAR,
    TIEMPO_DETECCION, TIEMPO_LISTA, TIEMPO_OPERAR, YA_NO_EXISTE,
};
use serde::{Deserialize, Serialize};

use super::{ErrorOperacion, Remoto};
use crate::actualizacion::cmd_eliminar_imagen;
use crate::error::ErrorRemoto;

mod actualizar;
mod compose;

pub use actualizar::{Actualizado, Comprobacion, ImagenAnterior, InfoActualizacion, Peticion, Trabajo, comprobar, info_actualizacion, preparar};
pub use compose::{Asistente, Guardado, Validacion, Versiones, asistente, guardar_compose, nombres_imagen, validar_compose, versiones};

/// Docker se maneja desde el servidor, no desde dentro de un contenedor.
fn exigir_fuera(r: &dyn Remoto) -> Result<(), ErrorOperacion> {
    match r.nombre_contenedor() {
        Some(_) => Err(ErrorOperacion::EnContenedor(DENTRO_DE_CONTENEDOR.to_owned())),
        None => Ok(()),
    }
}

/// Fuera de un contenedor y con un motor que se sabe gestionar.
fn exigir(r: &dyn Remoto, motor: &Motor) -> Result<(), ErrorOperacion> {
    exigir_fuera(r)?;
    if motor.gestionable() { Ok(()) } else { Err(ErrorOperacion::Validacion(motor.no_gestionable())) }
}

/// Los gestores de contenedores instalados en el servidor.
pub fn motores(r: &dyn Remoto) -> Result<Vec<Motor>, ErrorOperacion> {
    exigir_fuera(r)?;
    let resultado = r.correr(COMANDO_DETECCION, false, None, TIEMPO_DETECCION)?;
    let encontrados = logica::leer_motores(&resultado.stdout);
    if encontrados.is_empty() { Err(ErrorOperacion::Validacion(SIN_MOTORES.to_owned())) } else { Ok(encontrados) }
}

/// Ejecuta una orden de Docker, con sudo si hace falta.
///
/// Con la sesión ya elevada va directamente con sudo. Si no, se prueba sin
/// él y, solo si `falta_permiso` dice que falló por permisos, se pide
/// elevar: la interfaz eleva y repite la operación.
fn docker(
    r: &dyn Remoto,
    comando: &str,
    tiempo: u64,
    entrada: Option<&str>,
    falta_permiso: fn(&ResultadoComando) -> bool,
) -> Result<ResultadoComando, ErrorOperacion> {
    if r.es_root() {
        return Ok(r.correr(comando, true, entrada, tiempo)?);
    }
    let resultado = r.correr(comando, false, entrada, tiempo)?;
    if !resultado.ok() && falta_permiso(&resultado) {
        return Err(ErrorRemoto::NecesitaRoot.into());
    }
    Ok(resultado)
}

fn error_motor(que: &str, resultado: &ResultadoComando) -> ErrorOperacion {
    ErrorOperacion::fallo(logica::error_motor(que, resultado))
}

fn leer_lista(r: &dyn Remoto, motor: &Motor) -> Result<Vec<Fila>, ErrorOperacion> {
    let resultado = docker(r, &logica::cmd_listar(motor), TIEMPO_LISTA, None, logica::sin_permiso)?;
    if !resultado.ok() {
        // No es un fallo de lo que se pidió: falta iniciar el servicio.
        if logica::motor_sin_respuesta(&resultado) {
            return Err(ErrorOperacion::Validacion(logica::MOTOR_SIN_RESPUESTA.to_owned()));
        }
        return Err(error_motor(&logica::error_lista(motor), &resultado));
    }
    Ok(logica::leer_lista(&resultado.stdout))
}

fn fila_de(filas: Vec<Fila>, id: &str) -> Result<Fila, ErrorOperacion> {
    filas.into_iter().find(|fila| fila.id == id).ok_or_else(|| ErrorOperacion::NoExiste(YA_NO_EXISTE.to_owned()))
}

/// Los contenedores del motor, en marcha o no.
pub fn listar(r: &dyn Remoto, motor: &Motor) -> Result<Vec<Fila>, ErrorOperacion> {
    exigir(r, motor)?;
    leer_lista(r, motor)
}

/// Detiene, reinicia o elimina un contenedor; devuelve lo que se anuncia.
pub fn operar(r: &dyn Remoto, motor: &Motor, operacion: Operacion, id: &str) -> Result<String, ErrorOperacion> {
    exigir(r, motor)?;
    let fila = fila_de(leer_lista(r, motor)?, id)?;
    if !operacion.permitida(&fila) {
        return Err(ErrorOperacion::Validacion(operacion.no_permitida(&fila)));
    }
    let resultado = docker(r, &operacion.comando(motor, id), TIEMPO_OPERAR, None, logica::sin_permiso)?;
    if !resultado.ok() {
        return Err(error_motor(&operacion.fallo(&fila.nombre), &resultado));
    }
    Ok(operacion.hecho(&fila.nombre))
}

/// Comprueba que se puede trabajar dentro del contenedor: devuelve su fila
/// y el usuario con el que se entra. Entrar lo hace la conexión.
pub fn entrar(r: &dyn Remoto, motor: &Motor, id: &str) -> Result<(Fila, String), ErrorOperacion> {
    exigir(r, motor)?;
    let fila = fila_de(leer_lista(r, motor)?, id)?;
    if !fila.en_marcha() {
        return Err(ErrorOperacion::Validacion(logica::mensaje_detenido(&fila.nombre)));
    }
    let resultado = docker(r, &logica::cmd_probar_shell(motor, id), TIEMPO_LISTA, None, logica::sin_permiso)?;
    if !resultado.ok() {
        if logica::sin_shell(&resultado) {
            return Err(ErrorOperacion::Validacion(logica::mensaje_sin_shell(&fila.nombre)));
        }
        return Err(error_motor(&format!("No se pudo entrar al contenedor «{}»", fila.nombre), &resultado));
    }
    Ok((fila, resultado.stdout.trim().to_owned()))
}

// ---- Arrancar un proyecto ----

/// Cómo terminó una operación larga que se sigue como tarea.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arranque {
    pub ok: bool,
    pub estado: String,
    /// Falló por permisos sin ser root: se puede repetir como root.
    pub falta_permiso: bool,
    pub ruta: String,
}

pub fn validar_ruta_arranque(ruta: &str) -> Result<String, ErrorOperacion> {
    match ruta.trim() {
        "" => Err(ErrorOperacion::Validacion("Elija el archivo Compose del proyecto".to_owned())),
        ruta => Ok(ruta.to_owned()),
    }
}

pub fn titulo_arranque(ruta: &str) -> String {
    format!("Arrancar el proyecto de {ruta}")
}

/// Si la operación larga va con sudo. Se decide antes de lanzar la tarea:
/// desde su hilo no se le puede pedir la contraseña a nadie.
pub fn exigir_permiso(r: &dyn Remoto, root: bool) -> Result<bool, ErrorOperacion> {
    exigir_fuera(r)?;
    let como_root = root || r.es_root();
    if como_root {
        r.exigir_root()?;
    }
    Ok(como_root)
}

/// `docker compose up -d`: descargar imágenes lleva minutos, así que es el
/// trabajo de una tarea.
pub fn arrancar(
    r: &dyn Remoto,
    motor: &Motor,
    ruta: &str,
    como_root: bool,
    al_llegar: &mut dyn FnMut(&str),
) -> Result<Arranque, ErrorOperacion> {
    exigir(r, motor)?;
    al_llegar(&format!(
        "Arrancando el proyecto de {ruta}... Si hay que descargar imágenes puede tardar varios minutos."
    ));
    let resultado = r.correr_en_vivo(&logica::cmd_arrancar(motor, ruta), como_root, TIEMPO_ARRANCAR, al_llegar)?;
    // La salida de error llega mezclada con la normal.
    let falta_permiso = !resultado.ok() && !como_root && niega_permiso(&resultado);
    let estado = if resultado.ok() {
        format!("Proyecto de {ruta} arrancado.")
    } else {
        format!("No se pudo arrancar el proyecto de {ruta}.")
    };
    Ok(Arranque { ok: resultado.ok(), estado, falta_permiso, ruta: ruta.to_owned() })
}

fn niega_permiso(resultado: &ResultadoComando) -> bool {
    format!("{}{}", resultado.stdout, resultado.stderr).to_lowercase().contains("permission denied")
}

/// Borra la imagen que dejó una actualización.
pub fn eliminar_imagen(r: &dyn Remoto, motor: &Motor, id: &str) -> Result<String, ErrorOperacion> {
    exigir(r, motor)?;
    let resultado = docker(r, &cmd_eliminar_imagen(motor, id), TIEMPO_OPERAR, None, logica::sin_permiso)?;
    if !resultado.ok() {
        return Err(error_motor("No se pudo eliminar la imagen anterior", &resultado));
    }
    Ok("Imagen anterior eliminada.".to_owned())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_reales;
