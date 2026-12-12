//! Administrador de programas: lo que se le pide al servidor.
//!
//! Los comandos de cada gestor y la lectura de sus salidas son de
//! `nucleo::paquetes`; los textos, de `nucleo::programas`.

use nucleo::paquetes::{self, Gestor, Paquete};
use nucleo::programas::{self as logica, Accion, Simulacion};

use super::{ErrorOperacion, Remoto};
use crate::error::ErrorRemoto;

#[cfg(test)]
mod tests;

pub const TIEMPO_DETECCION: u64 = 30;
pub const TIEMPO_LISTA: u64 = 300;
pub const TIEMPO_DETALLE: u64 = 60;
pub const TIEMPO_OPERACION: u64 = 1800;

/// Todos los paquetes del servidor, instalados y del repositorio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lista {
    pub gestor: Gestor,
    /// Ordenados por nombre, uno por paquete.
    pub paquetes: Vec<Paquete>,
    /// Por qué no se pudo leer el repositorio, si pasó.
    pub aviso: String,
}

impl Lista {
    pub fn buscar(&self, nombre: &str) -> Option<&Paquete> {
        self.paquetes.iter().find(|p| p.nombre == nombre)
    }

    pub fn resumen(&self) -> String {
        logica::resumen_listado(&self.paquetes, &self.aviso)
    }
}

/// Prueba las alternativas en orden y devuelve la primera que sirva.
fn primera_salida(r: &dyn Remoto, comandos: &[String]) -> Result<String, ErrorOperacion> {
    let mut ultimo = None;
    for comando in comandos {
        let resultado = r.correr(comando, false, None, TIEMPO_LISTA)?;
        if resultado.ok() && !resultado.stdout.trim().is_empty() {
            return Ok(resultado.stdout);
        }
        ultimo = Some(resultado);
    }
    let Some(ultimo) = ultimo else {
        return Ok(String::new());
    };
    let mensaje = ultimo.mensaje();
    Err(ErrorOperacion::fallo(if mensaje.is_empty() {
        format!("el comando devolvió el código {}", ultimo.estado)
    } else {
        mensaje
    }))
}

/// Si con este error no tiene sentido seguir: no hay con quién hablar. Un
/// comando que no respondió a tiempo no es eso.
fn corta(error: &ErrorRemoto) -> bool {
    !matches!(error, ErrorRemoto::Otro(_))
}

/// Lee la lista entera. `decir` recibe lo que se va haciendo.
pub fn cargar(r: &dyn Remoto, decir: &mut dyn FnMut(&str)) -> Result<Lista, ErrorOperacion> {
    decir("Identificando el gestor de paquetes del servidor...");
    let deteccion = r.correr(paquetes::CMD_DETECCION, false, None, TIEMPO_DETECCION)?;
    let Some(gestor) = paquetes::detectar(&deteccion.stdout) else {
        return Err(ErrorOperacion::fallo(logica::SIN_GESTOR));
    };
    decir(&format!("Gestor: {}. Leyendo la lista de paquetes instalados y del repositorio...", gestor.etiqueta()));
    let instalados = gestor.leer_instalados(&primera_salida(r, &gestor.cmds_instalados())?);

    // Si el repositorio no se puede leer (sin red, sin caché o sin permiso)
    // todavía queda media pantalla útil: lo instalado se sigue pudiendo
    // desinstalar. Se avisa y se sigue.
    let (disponibles, aviso) = match primera_salida(r, &gestor.cmds_disponibles()) {
        Ok(salida) => (gestor.leer_disponibles(&salida), String::new()),
        Err(ErrorOperacion::Remoto(error)) if corta(&error) => return Err(error.into()),
        Err(error) => (Vec::new(), format!("  No se pudo leer el repositorio: {error}")),
    };

    let lista = Lista { gestor, paquetes: paquetes::combinar(instalados, disponibles), aviso };
    decir(&lista.resumen());
    Ok(lista)
}

/// Los datos de un paquete, un campo por línea.
pub fn detalle(r: &dyn Remoto, gestor: Gestor, nombre: &str) -> Result<String, ErrorOperacion> {
    if !paquetes::nombre_valido(nombre) {
        return Err(ErrorOperacion::Validacion("El nombre del paquete no es válido.".to_owned()));
    }
    let resultado = r.correr(&gestor.cmd_detalle(nombre), false, None, TIEMPO_DETALLE)?;
    Ok(logica::texto_detalle(gestor, &resultado))
}

/// Que la acción tenga sentido con lo que dice la lista. Nada de lo que
/// llega de la interfaz va a un comando sin pasar por aquí.
fn comprobar(lista: &Lista, accion: Accion, nombre: &str) -> Result<(), ErrorOperacion> {
    let Some(paquete) = lista.buscar(nombre) else {
        return Err(ErrorOperacion::Validacion(format!(
            "No se encontró el paquete «{nombre}» en la lista. Actualícela."
        )));
    };
    if accion.purga() && !lista.gestor.soporta_purga() {
        return Err(ErrorOperacion::Validacion(lista.gestor.aviso_purga().to_owned()));
    }
    if !logica::posible(accion, paquete.estado) {
        return Err(ErrorOperacion::Validacion(logica::no_aplica(accion, nombre)));
    }
    Ok(())
}

/// Lo que hay que mostrar antes de desinstalar o purgar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Previa {
    /// La pregunta y, si el gestor sabe simular, lo que se llevaría.
    Confirmar { mensaje: String, afectados: Option<Vec<String>> },
    /// No se puede seguir: qué pasó y lo que respondió el gestor.
    Bloqueada { estado: String, encabezado: String, texto: String },
}

/// Qué se llevaría por delante desinstalar o purgar, antes de hacerlo.
pub fn simular(r: &dyn Remoto, lista: &Lista, nombre: &str, purgar: bool) -> Result<Previa, ErrorOperacion> {
    let accion = if purgar { Accion::Purgar } else { Accion::Desinstalar };
    comprobar(lista, accion, nombre)?;
    r.exigir_root()?;

    let Some(comando) = lista.gestor.cmd_simular(nombre, purgar) else {
        return Ok(Previa::Confirmar { mensaje: logica::mensaje_confirmacion(nombre, purgar, None), afectados: None });
    };
    let resultado = r.correr(&comando, true, None, TIEMPO_LISTA)?;
    Ok(match logica::interpretar_simulacion(lista.gestor, nombre, &resultado) {
        Simulacion::Seguir(afectados) => Previa::Confirmar {
            mensaje: logica::mensaje_confirmacion(nombre, purgar, Some(&afectados)),
            afectados: Some(afectados),
        },
        Simulacion::Bloqueada { estado, encabezado } => {
            Previa::Bloqueada { estado, encabezado, texto: logica::texto_resultado(&resultado) }
        }
    })
}

/// Cómo terminó una instalación, desinstalación o purga.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fin {
    pub ok: bool,
    pub estado: String,
    pub encabezado: String,
}

/// Instala, desinstala o purga, entregando la salida mientras llega.
pub fn operar(
    r: &dyn Remoto,
    lista: &Lista,
    accion: Accion,
    nombre: &str,
    al_llegar: &mut dyn FnMut(&str),
) -> Result<Fin, ErrorOperacion> {
    comprobar(lista, accion, nombre)?;
    r.exigir_root()?;
    let comando = match accion {
        Accion::Instalar => lista.gestor.cmd_instalar(nombre),
        Accion::Desinstalar | Accion::Purgar => lista.gestor.cmd_desinstalar(nombre, accion.purga()),
    };
    al_llegar(&logica::descripcion_operacion(accion, nombre));
    let resultado = r.correr_en_vivo(&comando, true, TIEMPO_OPERACION, al_llegar)?;
    Ok(Fin {
        ok: resultado.ok(),
        estado: logica::estado_operacion(&logica::titulo_operacion(accion, nombre), resultado.ok()),
        encabezado: logica::encabezado_operacion(&resultado),
    })
}
