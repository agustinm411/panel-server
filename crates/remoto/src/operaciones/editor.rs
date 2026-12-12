//! El editor de texto: abrir un archivo del servidor y guardarlo.
//!
//! Al guardar se compara la firma (fecha y tamaño) que tenía el archivo al
//! abrirlo con la actual: si cambió, sale `Conflicto` y la interfaz
//! pregunta antes de pisarlo.

use nucleo::edicion::{self, Firma};
use nucleo::{permisos, rutas};

use super::archivos::{comprobar, error_sftp};
use super::{ErrorOperacion, Remoto};
use crate::sftp::{ErrorSftp, Sftp};

#[cfg(test)]
mod tests;

const TIEMPO: u64 = nucleo::comando::TIEMPO_COMANDO;

/// Un archivo abierto en el editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Abierto {
    pub ruta: String,
    pub nombre: String,
    /// Con saltos `\n`.
    pub texto: String,
    /// Cómo estaba el archivo del servidor cuando se abrió.
    pub firma: Option<Firma>,
    pub crlf: bool,
    pub bom: bool,
}

/// Lo que se manda a guardar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guardar {
    pub ruta: String,
    pub texto: String,
    pub firma: Option<Firma>,
    pub crlf: bool,
    pub bom: bool,
    /// Guardar aunque el archivo haya cambiado en el servidor.
    pub forzar: bool,
    pub como_root: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guardado {
    pub mensaje: String,
    /// Cómo quedó el archivo del servidor.
    pub firma: Option<Firma>,
}

/// Recibe lo que se lee para el editor y corta la lectura en cuanto pasa
/// del máximo editable.
struct Tope {
    datos: Vec<u8>,
    excedido: bool,
}

impl std::io::Write for Tope {
    fn write(&mut self, parte: &[u8]) -> std::io::Result<usize> {
        if (self.datos.len() + parte.len()) as u64 > edicion::MAXIMO_EDITABLE {
            self.excedido = true;
            return Err(std::io::Error::other(edicion::GRANDE));
        }
        self.datos.extend_from_slice(parte);
        Ok(parte.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn validar(ruta: &str) -> Result<(), ErrorOperacion> {
    nucleo::archivos::validar_rutas(&[ruta.to_owned()]).map_err(ErrorOperacion::Validacion)
}

/// Fecha y tamaño del archivo en el servidor; `None` si ya no existe.
fn firma_remota(sftp: &dyn Sftp, ruta: &str) -> Result<Option<Firma>, ErrorSftp> {
    match sftp.stat(ruta) {
        Ok(datos) => Ok(Some(Firma { fecha: datos.fecha, tamano: datos.tamano })),
        Err(error @ (ErrorSftp::ConexionPerdida | ErrorSftp::Cancelada)) => Err(error),
        Err(_) => Ok(None),
    }
}

/// El texto de un archivo, para editarlo. Lo que no se puede editar aquí
/// (una carpeta, algo demasiado grande, binario o en otra codificación)
/// sale como `Validacion`.
pub fn abrir(_r: &dyn Remoto, sftp: &dyn Sftp, ruta: &str) -> Result<Abierto, ErrorOperacion> {
    const TITULO: &str = "Abrir archivo";
    validar(ruta)?;
    let atributos = sftp.stat(ruta).map_err(|e| error_sftp(e, TITULO))?;
    if atributos.es_carpeta() {
        return Err(ErrorOperacion::Validacion(format!("'{ruta}' es una carpeta")));
    }
    if !atributos.es_archivo() {
        return Err(ErrorOperacion::Validacion(format!("'{ruta}' no es un archivo común: no se puede editar.")));
    }
    if atributos.tamano > edicion::MAXIMO_EDITABLE {
        return Err(ErrorOperacion::Validacion(edicion::GRANDE.to_owned()));
    }
    // El tamaño declarado no alcanza: hay archivos (los de /proc) que
    // dicen medir 0 y no terminan.
    let mut tope = Tope { datos: Vec::new(), excedido: false };
    let bajada = sftp.bajar(ruta, &mut tope, None, &mut |_| {});
    if tope.excedido {
        return Err(ErrorOperacion::Validacion(edicion::GRANDE.to_owned()));
    }
    bajada.map_err(|e| error_sftp(e, TITULO))?;
    let datos = tope.datos;
    let firma = firma_remota(sftp, ruta).map_err(|e| error_sftp(e, TITULO))?;
    // El tamaño pudo cambiar entre el stat y la lectura.
    if datos.len() as u64 > edicion::MAXIMO_EDITABLE {
        return Err(ErrorOperacion::Validacion(edicion::GRANDE.to_owned()));
    }
    let leido = edicion::leer(&datos).map_err(ErrorOperacion::Validacion)?;
    Ok(Abierto {
        ruta: ruta.to_owned(),
        nombre: rutas::nombre(ruta).to_owned(),
        texto: leido.texto,
        firma,
        crlf: leido.crlf,
        bom: leido.bom,
    })
}

fn falta_permiso(ruta: &str) -> ErrorOperacion {
    ErrorOperacion::FaltaPermiso { mensaje: edicion::pregunta_root(ruta), pregunta: String::new() }
}

/// Sube a un temporal propio y lo vuelca como root sobre el destino. SFTP
/// no puede elevarse, pero un comando sí.
fn subir_como_root(r: &dyn Remoto, sftp: &dyn Sftp, ruta: &str, contenido: &[u8]) -> Result<(), ErrorOperacion> {
    let fallo = |detalle: String| ErrorOperacion::fallo(format!("Guardar: {detalle}"));
    let creado = r.correr(edicion::CMD_TEMPORAL, false, None, TIEMPO)?;
    let temporal = creado.stdout.trim().to_owned();
    if !creado.ok() || temporal.is_empty() {
        return Err(fallo(match creado.mensaje() {
            mensaje if mensaje.is_empty() || creado.ok() => "no se pudo crear un temporal".to_owned(),
            mensaje => mensaje,
        }));
    }
    let volcar = || -> Result<(), ErrorOperacion> {
        sftp.subir(&mut &contenido[..], &temporal, None, &mut |_| {}).map_err(|e| error_sftp(e, "Guardar"))?;
        let volcado = r.correr(&edicion::cmd_volcar(&temporal, ruta), true, None, TIEMPO)?;
        if volcado.ok() {
            return Ok(());
        }
        Err(fallo(match volcado.mensaje() {
            mensaje if mensaje.is_empty() => format!("código {}", volcado.estado),
            mensaje => mensaje,
        }))
    };
    let resultado = volcar();
    let _ = sftp.quitar(&temporal);
    resultado
}

pub fn guardar(r: &dyn Remoto, sftp: &dyn Sftp, pedido: &Guardar) -> Result<Guardado, ErrorOperacion> {
    const TITULO: &str = "Guardar";
    let ruta = pedido.ruta.as_str();
    validar(ruta)?;
    if pedido.como_root {
        // Se comprueba antes de tocar nada: la interfaz eleva y reintenta.
        r.exigir_root()?;
    } else if !comprobar(r, &permisos::para_guardar(ruta), permisos::LIMITE_CORTA)?.ok() {
        return Err(falta_permiso(ruta));
    }
    let contenido = edicion::armar(&pedido.texto, pedido.crlf, pedido.bom);
    if !pedido.forzar {
        let actual = firma_remota(sftp, ruta).map_err(|e| error_sftp(e, TITULO))?;
        if let Some(suceso) = edicion::conflicto(pedido.firma, actual) {
            return Err(ErrorOperacion::Conflicto(edicion::pregunta_conflicto(ruta, suceso)));
        }
    }
    if pedido.como_root {
        subir_como_root(r, sftp, ruta, &contenido)?;
    } else {
        match sftp.subir(&mut &contenido[..], ruta, None, &mut |_| {}) {
            Ok(()) => {}
            Err(ErrorSftp::SinPermiso(_)) => return Err(falta_permiso(ruta)),
            Err(error) => return Err(error_sftp(error, TITULO)),
        }
    }
    let firma = firma_remota(sftp, ruta).map_err(|e| error_sftp(e, TITULO))?;
    Ok(Guardado { mensaje: format!("Se guardó '{}' en el servidor.", rutas::nombre(ruta)), firma })
}
