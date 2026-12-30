//! Usuarios y grupos del servidor: lectura de passwd y group, lo que se
//! precarga en los formularios, los avisos antes de eliminar y los comandos
//! de baja. Los de alta y modificación los arma `formularios_cuentas`.

use std::collections::HashSet;

use crate::formularios_cuentas::Valores;
use crate::shell::citar;

#[cfg(test)]
pub(crate) mod tests;

pub const COLUMNAS_USUARIOS: [&str; 5] = ["Usuario", "UID", "GID", "Directorio", "Shell"];
pub const COLUMNAS_GRUPOS: [&str; 3] = ["Grupo", "GID", "Miembros"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clase {
    Usuario,
    Grupo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usuario {
    pub nombre: String,
    pub uid: String,
    pub gid: String,
    pub comentario: String,
    pub home: String,
    pub shell: String,
}

impl Usuario {
    /// Lo que va en cada columna de [`COLUMNAS_USUARIOS`].
    pub fn celdas(&self) -> [String; 5] {
        [&self.nombre, &self.uid, &self.gid, &self.home, &self.shell].map(String::clone)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grupo {
    pub nombre: String,
    pub gid: String,
    pub miembros: Vec<String>,
}

impl Grupo {
    /// Lo que va en cada columna de [`COLUMNAS_GRUPOS`].
    pub fn celdas(&self) -> [String; 3] {
        [self.nombre.clone(), self.gid.clone(), self.miembros.join(", ")]
    }
}

/// Un nombre que puede ser de una cuenta: las entradas `+` y `-` de NIS y
/// las líneas sin nombre no lo son.
fn nombre_de_cuenta(nombre: &str) -> bool {
    !nombre.is_empty() && !nombre.starts_with(['+', '-'])
}

/// Un registro por cuenta, con los campos de passwd. Si un nombre viene
/// dos veces (archivos y directorio), vale el primero, que es el que usa
/// el sistema.
pub fn leer_usuarios(texto: &str) -> Vec<Usuario> {
    let mut vistos = HashSet::new();
    texto
        .lines()
        .filter_map(|linea| {
            let campos: Vec<&str> = linea.split(':').collect();
            let [nombre, _, uid, gid, comentario, home, shell, ..] = campos[..] else {
                return None;
            };
            (nombre_de_cuenta(nombre) && vistos.insert(nombre.to_owned())).then(|| Usuario {
                nombre: nombre.to_owned(),
                uid: uid.to_owned(),
                gid: gid.to_owned(),
                comentario: comentario.to_owned(),
                home: home.to_owned(),
                shell: shell.to_owned(),
            })
        })
        .collect()
}

/// Un registro por grupo, con los miembros ya separados.
pub fn leer_grupos(texto: &str) -> Vec<Grupo> {
    let mut vistos = HashSet::new();
    texto
        .lines()
        .filter_map(|linea| {
            let campos: Vec<&str> = linea.split(':').collect();
            let [nombre, _, gid, miembros, ..] = campos[..] else {
                return None;
            };
            (nombre_de_cuenta(nombre) && vistos.insert(nombre.to_owned())).then(|| Grupo {
                nombre: nombre.to_owned(),
                gid: gid.to_owned(),
                miembros: miembros.split(',').filter(|m| !m.is_empty()).map(str::to_owned).collect(),
            })
        })
        .collect()
}

fn valores(pares: &[(&str, &str)]) -> Valores {
    pares.iter().map(|(clave, valor)| ((*clave).to_owned(), (*valor).to_owned())).collect()
}

/// Los usuarios y grupos leídos del servidor.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cuentas {
    pub usuarios: Vec<Usuario>,
    pub grupos: Vec<Grupo>,
}

impl Cuentas {
    pub fn usuario(&self, nombre: &str) -> Option<&Usuario> {
        self.usuarios.iter().find(|u| u.nombre == nombre)
    }

    pub fn grupo(&self, nombre: &str) -> Option<&Grupo> {
        self.grupos.iter().find(|g| g.nombre == nombre)
    }

    pub fn nombres_usuarios(&self) -> Vec<String> {
        self.usuarios.iter().map(|u| u.nombre.clone()).collect()
    }

    pub fn nombres_grupos(&self) -> Vec<String> {
        self.grupos.iter().map(|g| g.nombre.clone()).collect()
    }

    /// Nombre del grupo con ese GID; si no aparece, el GID tal cual.
    pub fn nombre_grupo(&self, gid: &str) -> String {
        self.grupos.iter().find(|g| g.gid == gid).map_or(gid, |g| g.nombre.as_str()).to_owned()
    }

    /// Grupos en los que el usuario figura como miembro.
    pub fn secundarios(&self, usuario: &str) -> Vec<String> {
        self.grupos.iter().filter(|g| g.miembros.iter().any(|m| m == usuario)).map(|g| g.nombre.clone()).collect()
    }

    /// Usuarios que tienen ese grupo como primario.
    pub fn primario_de(&self, gid: &str) -> Vec<String> {
        self.usuarios.iter().filter(|u| u.gid == gid).map(|u| u.nombre.clone()).collect()
    }

    /// Estado actual del usuario, para precargar el formulario.
    pub fn valores_usuario(&self, nombre: &str) -> Option<Valores> {
        let usuario = self.usuario(nombre)?;
        Some(valores(&[
            ("username", nombre),
            ("newname", ""),
            ("uid", &usuario.uid),
            ("group", &self.nombre_grupo(&usuario.gid)),
            ("groups", &self.secundarios(nombre).join(",")),
            ("home", &usuario.home),
            ("shell", &usuario.shell),
            ("comment", &usuario.comentario),
            ("expire", ""),
        ]))
    }

    /// Estado actual del grupo, para precargar el formulario.
    pub fn valores_grupo(&self, nombre: &str) -> Option<Valores> {
        let grupo = self.grupo(nombre)?;
        Some(valores(&[
            ("groupname", nombre),
            ("newname", ""),
            ("gid", &grupo.gid),
            ("members", &grupo.miembros.join(",")),
        ]))
    }

    /// La pregunta de confirmación, con los avisos que correspondan.
    /// `conectado` es la cuenta con la que se entró al servidor.
    pub fn aviso_eliminar_usuario(&self, nombre: &str, conectado: Option<&str>) -> Option<String> {
        let usuario = self.usuario(nombre)?;
        let mut mensaje = format!("¿Eliminar el usuario '{nombre}'?\n\nEsta acción no se puede deshacer.");
        if usuario.uid == "0" {
            mensaje.push_str("\n\nATENCIÓN: es una cuenta con UID 0 (root).");
        } else if conectado == Some(nombre) {
            mensaje.push_str("\n\nATENCIÓN: es la cuenta con la que está conectado.");
        }
        Some(mensaje)
    }

    pub fn aviso_eliminar_grupo(&self, nombre: &str) -> Option<String> {
        let grupo = self.grupo(nombre)?;
        let mut mensaje = format!("¿Eliminar el grupo '{nombre}'?\n\nEsta acción no se puede deshacer.");
        if !grupo.miembros.is_empty() {
            mensaje.push_str(&format!("\n\nEl grupo tiene estos miembros: {}", grupo.miembros.join(", ")));
        }
        // groupdel se niega a borrar el grupo primario de una cuenta: mejor
        // avisarlo antes que después con su mensaje de error.
        let primario_de = self.primario_de(&grupo.gid);
        if !primario_de.is_empty() {
            mensaje.push_str(&format!(
                "\n\nATENCIÓN: es el grupo primario de: {}.\nNo se podrá eliminar mientras esas cuentas existan.",
                primario_de.join(", ")
            ));
        }
        Some(mensaje)
    }
}

pub fn no_existe(clase: Clase, nombre: &str) -> String {
    match clase {
        Clase::Usuario => format!("El usuario '{nombre}' ya no existe"),
        Clase::Grupo => format!("El grupo '{nombre}' ya no existe"),
    }
}

pub fn comando_eliminar_usuario(nombre: &str, borrar_home: bool) -> String {
    format!("userdel {}-- {}", if borrar_home { "-r " } else { "" }, citar(nombre))
}

pub fn comando_eliminar_grupo(nombre: &str) -> String {
    format!("groupdel -- {}", citar(nombre))
}

/// Fija la lista de miembros del grupo: reemplaza, no agrega.
pub fn comando_miembros(grupo: &str, miembros: &[String]) -> String {
    format!("gpasswd -M {} {}", citar(&miembros.join(",")), citar(grupo))
}

/// Lo que lee `chpasswd` por su entrada: la contraseña nunca va en la
/// línea de comandos.
pub fn entrada_clave(nombre: &str, clave: &str) -> String {
    format!("{nombre}:{clave}\n")
}

pub fn texto_cantidad(usuarios: usize, grupos: usize) -> String {
    format!("{usuarios} usuarios y {grupos} grupos.")
}
