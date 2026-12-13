//! Usuarios y grupos del servidor: las listas, y altas, cambios y bajas.
//!
//! La interfaz entrega los valores del formulario, nunca un comando: el
//! comando lo arma `nucleo::formularios_cuentas`. Antes de tocar nada se
//! vuelven a leer passwd y group: en una modificación, los valores «de
//! antes» (lo que no cambió no se manda a usermod) son los del servidor en
//! ese momento, no los que tenía el formulario al abrirse.
//!
//! Todo lo que modifica corre como root. La contraseña va por la entrada
//! de `chpasswd`, nunca en la línea de comandos.

use std::fmt;

use nucleo::ResultadoComando;
use nucleo::archivos::{cmd_nombres, mensaje_fallo};
use nucleo::formularios_cuentas::{self as formularios, Datos, Tipo, Valores};
use nucleo::usuarios::{self as logica, Clase, Cuentas};
use zeroize::Zeroizing;

use super::{ErrorOperacion, Remoto};

#[cfg(test)]
mod tests;

/// Lecturas, altas, `chpasswd` y `gpasswd`.
pub const TIEMPO: u64 = 30;
/// `usermod` puede mover la carpeta personal y `userdel -r` borrarla.
pub const TIEMPO_LARGO: u64 = 300;

/// Un formulario lleno, con sus contraseñas.
#[derive(Clone)]
pub struct Solicitud {
    pub datos: Datos,
    pub clave: Zeroizing<String>,
    pub repetida: Zeroizing<String>,
}

impl fmt::Debug for Solicitud {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Solicitud").field("datos", &self.datos).finish_non_exhaustive()
    }
}

fn leer(r: &dyn Remoto, base: &str) -> Result<String, ErrorOperacion> {
    let resultado = r.correr(&cmd_nombres(base), false, None, TIEMPO)?;
    if resultado.ok() {
        return Ok(resultado.stdout);
    }
    let error = resultado.stderr.trim();
    Err(ErrorOperacion::fallo(if error.is_empty() {
        format!("No se pudo leer {base} (código {})", resultado.estado)
    } else {
        error.to_owned()
    }))
}

pub fn listar(r: &dyn Remoto) -> Result<Cuentas, ErrorOperacion> {
    Ok(Cuentas {
        usuarios: logica::leer_usuarios(&leer(r, "passwd")?),
        grupos: logica::leer_grupos(&leer(r, "group")?),
    })
}

fn clase_de(tipo: Tipo) -> Clase {
    if tipo.de_usuario() { Clase::Usuario } else { Clase::Grupo }
}

/// Los valores actuales de la cuenta o del grupo.
fn valores_de(cuentas: &Cuentas, clase: Clase, nombre: &str) -> Result<Valores, ErrorOperacion> {
    match clase {
        Clase::Usuario => cuentas.valores_usuario(nombre),
        Clase::Grupo => cuentas.valores_grupo(nombre),
    }
    .ok_or_else(|| ErrorOperacion::NoExiste(logica::no_existe(clase, nombre)))
}

/// Con qué se abre el formulario de modificación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inicial {
    pub valores: Valores,
    /// Lo que se puede marcar: los grupos (para un usuario) o los usuarios
    /// (para un grupo).
    pub disponibles: Vec<String>,
}

pub fn inicial(r: &dyn Remoto, clase: Clase, nombre: &str) -> Result<Inicial, ErrorOperacion> {
    let cuentas = listar(r)?;
    let valores = valores_de(&cuentas, clase, nombre)?;
    let disponibles = match clase {
        Clase::Usuario => cuentas.nombres_grupos(),
        Clase::Grupo => cuentas.nombres_usuarios(),
    };
    Ok(Inicial { valores, disponibles })
}

/// Cómo terminó una alta o una modificación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fin {
    Hecho(String),
    /// La cuenta o el grupo quedó creado o modificado, pero faltó la
    /// contraseña o los miembros: el texto dice qué.
    Parcial(String),
}

fn exigir(resultado: &ResultadoComando, herramienta: &str) -> Result<(), ErrorOperacion> {
    if resultado.ok() { Ok(()) } else { Err(ErrorOperacion::fallo(mensaje_fallo(resultado, Some(herramienta)))) }
}

/// Los textos de una clase de cosa, para armar los mensajes.
struct Textos {
    /// «El usuario», «El grupo».
    el: &'static str,
    /// «Usuario», «Grupo».
    titulo: &'static str,
    /// Lo que se hace en el segundo paso, al crear y al modificar.
    asignar: &'static str,
    cambiar: &'static str,
    herramienta: &'static str,
}

const DE_USUARIO: Textos = Textos {
    el: "El usuario",
    titulo: "Usuario",
    asignar: "no se pudo asignar la contraseña",
    cambiar: "no se pudo cambiar la contraseña",
    herramienta: "chpasswd",
};

const DE_GRUPO: Textos = Textos {
    el: "El grupo",
    titulo: "Grupo",
    asignar: "no se pudieron asignar los miembros",
    cambiar: "no se pudieron cambiar los miembros",
    herramienta: "gpasswd",
};

fn mayuscula(texto: &str) -> String {
    let mut letras = texto.chars();
    letras.next().map_or_else(String::new, |primera| primera.to_uppercase().chain(letras).collect())
}

pub fn aplicar(r: &dyn Remoto, solicitud: &Solicitud) -> Result<Fin, ErrorOperacion> {
    r.exigir_root()?;
    let cuentas = listar(r)?;
    let tipo = solicitud.datos.tipo;
    let (clase, modifica) = (clase_de(tipo), tipo.modifica());
    let formulario = tipo.formulario();
    let textos = if tipo.de_usuario() { DE_USUARIO } else { DE_GRUPO };

    let mut datos = solicitud.datos.clone();
    let escrito = formularios::limpiar(formulario, &datos.valores);
    let nombre = escrito[formulario.clave_nombre].clone();
    let inicial = if modifica { valores_de(&cuentas, clase, &nombre)? } else { Valores::new() };
    // El nombre de lo que se modifica no se edita: es el del servidor.
    datos.valores.insert(formulario.clave_nombre.to_owned(), nombre.clone());

    let (comando, error) = formularios::armar(&datos, &inicial, &solicitud.clave, &solicitud.repetida);
    if let Some(error) = error {
        return Err(ErrorOperacion::Validacion(error));
    }

    // Primer paso: el comando del formulario, si tiene algo que hacer.
    let primero = !modifica || !formularios::sin_parametros(&datos, &inicial);
    if primero {
        let tiempo = if tipo == Tipo::UsuarioModificar { TIEMPO_LARGO } else { TIEMPO };
        if let Err(error) = exigir(&r.correr(&comando, true, None, tiempo)?, formulario.comando) {
            // Un alta puede fallar después de haber escrito la cuenta (al
            // crear la carpeta personal, por ejemplo): repetirla no sirve.
            let quedo = !modifica && valores_de(&cuentas, clase, &nombre).is_err() && {
                let ahora = listar(r)?;
                valores_de(&ahora, clase, &nombre).is_ok()
            };
            if !quedo {
                return Err(error);
            }
            let sin_clave = if solicitud.clave.is_empty() { "" } else { " No se asignó la contraseña." };
            return Ok(Fin::Parcial(format!(
                "{} '{nombre}' quedó creado, pero {} informó un error: {error}.{sin_clave}",
                textos.el, formulario.comando
            )));
        }
    }

    // Segundo paso: la contraseña o los miembros, al nombre con el que quedó.
    let final_ = formularios::nombre_final(&datos.valores, formulario.clave_nombre);
    let segundo = if tipo.de_usuario() {
        if solicitud.clave.is_empty() {
            None
        } else {
            let entrada = Zeroizing::new(logica::entrada_clave(&final_, &solicitud.clave));
            Some(r.correr("chpasswd", true, Some(&entrada), TIEMPO))
        }
    } else {
        let mut miembros = datos.miembros.clone();
        miembros.sort();
        let mut antes = formularios::separar(inicial.get("members").map_or("", String::as_str));
        antes.sort();
        let cambian = if modifica { miembros != antes } else { !miembros.is_empty() };
        if cambian { Some(r.correr(&logica::comando_miembros(&final_, &miembros), true, None, TIEMPO)) } else { None }
    };

    // Si el segundo paso falla o ni siquiera responde, lo del primero ya
    // está hecho y hay que decirlo.
    let motivo = match segundo {
        Some(Err(error)) if primero => Some(error.to_string()),
        Some(Err(error)) => return Err(error.into()),
        Some(Ok(resultado)) if !resultado.ok() => Some(mensaje_fallo(&resultado, Some(textos.herramienta))),
        _ => None,
    };
    if let Some(motivo) = motivo {
        let (hecho, falta) = if modifica { ("modificó", textos.cambiar) } else { ("creó", textos.asignar) };
        return if primero {
            Ok(Fin::Parcial(format!("{} '{nombre}' se {hecho}, pero {falta}: {motivo}", textos.el)))
        } else {
            Err(ErrorOperacion::fallo(format!("{}: {motivo}", mayuscula(falta))))
        };
    }
    let hecho = if modifica { "modificado" } else { "creado" };
    Ok(Fin::Hecho(format!("{} '{nombre}' {hecho} correctamente", textos.titulo)))
}

/// La pregunta antes de eliminar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aviso {
    pub mensaje: String,
    /// La carpeta personal, si es un usuario.
    pub home: Option<String>,
}

/// `conectado` es la cuenta con la que se entró al servidor, si las
/// cuentas que se están viendo son las suyas.
pub fn aviso_eliminar(
    r: &dyn Remoto,
    clase: Clase,
    nombre: &str,
    conectado: Option<&str>,
) -> Result<Aviso, ErrorOperacion> {
    let cuentas = listar(r)?;
    let mensaje = match clase {
        Clase::Usuario => cuentas.aviso_eliminar_usuario(nombre, conectado),
        Clase::Grupo => cuentas.aviso_eliminar_grupo(nombre),
    }
    .ok_or_else(|| ErrorOperacion::NoExiste(logica::no_existe(clase, nombre)))?;
    Ok(Aviso { mensaje, home: cuentas.usuario(nombre).filter(|_| clase == Clase::Usuario).map(|u| u.home.clone()) })
}

/// `borrar_home` solo cuenta para un usuario.
pub fn eliminar(r: &dyn Remoto, clase: Clase, nombre: &str, borrar_home: bool) -> Result<String, ErrorOperacion> {
    r.exigir_root()?;
    let cuentas = listar(r)?;
    valores_de(&cuentas, clase, nombre)?;
    match clase {
        Clase::Usuario => {
            let comando = logica::comando_eliminar_usuario(nombre, borrar_home);
            exigir(&r.correr(&comando, true, None, TIEMPO_LARGO)?, "userdel")?;
            Ok(format!("Usuario '{nombre}' eliminado correctamente"))
        }
        Clase::Grupo => {
            exigir(&r.correr(&logica::comando_eliminar_grupo(nombre), true, None, TIEMPO)?, "groupdel")?;
            Ok(format!("Grupo '{nombre}' eliminado correctamente"))
        }
    }
}
