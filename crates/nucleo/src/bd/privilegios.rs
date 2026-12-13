//! Usuarios del motor y sus privilegios sobre una base: decisiones y textos.

use std::collections::BTreeSet;

use super::motor::{Motor, Privilegios, Usuario};

pub const AYUDA_HOST: &str =
    "localhost: solo desde el propio servidor. %: desde cualquier equipo. También puede escribir una dirección IP o un nombre.";

pub const HOSTS_SUGERIDOS: [&str; 3] = ["localhost", "%", "127.0.0.1"];

/// El campo del formulario de un usuario nuevo que no vale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CampoUsuario {
    Nombre,
    Host,
    Clave,
    Confirmacion,
}

pub fn nombres(motor: &Motor) -> Vec<&'static str> {
    motor.privilegios().iter().map(|(p, _)| *p).collect()
}

/// Los privilegios de la lista que el usuario tiene ahora.
pub fn originales(motor: &Motor, actuales: &Privilegios) -> BTreeSet<String> {
    let conocidos = nombres(motor);
    actuales.iter().map(|(p, _)| p.clone()).filter(|p| conocidos.contains(&p.as_str())).collect()
}

/// (agregar, quitar) para pasar de lo que tiene a lo marcado.
pub fn cambios(marcados: &BTreeSet<String>, originales: &BTreeSet<String>) -> (BTreeSet<String>, BTreeSet<String>) {
    (marcados.difference(originales).cloned().collect(), originales.difference(marcados).cloned().collect())
}

pub fn pregunta_aplicar(motor: &Motor, etiqueta: &str, bd: &str, agregar: &BTreeSet<String>, quitar: &BTreeSet<String>) -> String {
    let en_orden = |conjunto: &BTreeSet<String>| nombres(motor).into_iter().filter(|p| conjunto.contains(*p)).collect::<Vec<_>>().join(", ");
    let mut partes = Vec::new();
    if !agregar.is_empty() {
        partes.push(format!("Se otorgarán: {}.", en_orden(agregar)));
    }
    if !quitar.is_empty() {
        partes.push(format!("Se quitarán: {}.", en_orden(quitar)));
    }
    format!("Privilegios de {etiqueta} sobre «{bd}»:\n\n{}\n\n¿Continuar?", partes.join("\n"))
}

pub fn resumen(etiqueta: &str, cantidad: usize, aviso: &str) -> String {
    let texto = match cantidad {
        0 => format!("{etiqueta} no tiene privilegios sobre esta base."),
        1 => format!("{etiqueta} tiene 1 privilegio."),
        _ => format!("{etiqueta} tiene {cantidad} privilegios."),
    };
    if aviso.is_empty() { texto } else { format!("{aviso} {texto}") }
}

pub fn etiqueta_usuario(nombre: &str, host: Option<&str>) -> String {
    match host.filter(|h| !h.is_empty()) {
        Some(host) => format!("{nombre}@{host}"),
        None => nombre.to_owned(),
    }
}

/// (error, campo) si el usuario no se puede crear. `host` es `None` en los
/// motores que no lo usan.
pub fn validar_usuario_nuevo(
    motor: &Motor,
    nombre: &str,
    host: Option<&str>,
    clave: &str,
    confirmacion: &str,
    existentes: &[Usuario],
) -> Option<(String, CampoUsuario)> {
    if let Some(error) = motor.validar_usuario(nombre) {
        return Some((error, CampoUsuario::Nombre));
    }
    if let Some(error) = host.and_then(|h| motor.validar_host(h)) {
        return Some((error, CampoUsuario::Host));
    }
    if existentes.iter().any(|u| u.nombre == nombre && u.host.as_deref() == host) {
        return Some(("Ese usuario ya existe.".to_owned(), CampoUsuario::Nombre));
    }
    if clave.is_empty() {
        return Some(("Escriba una contraseña.".to_owned(), CampoUsuario::Clave));
    }
    if clave != confirmacion {
        return Some(("Las contraseñas no coinciden.".to_owned(), CampoUsuario::Confirmacion));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bd::motor::tests::{mysql, pg};

    fn conjunto(nombres: &[&str]) -> BTreeSet<String> {
        nombres.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn que_se_otorga_y_que_se_quita() {
        let m = mysql();
        let actuales = vec![("SELECT".to_string(), vec![]), ("USAGE".to_string(), vec![]), ("INSERT".to_string(), vec![])];
        let tiene = originales(&m, &actuales);
        assert_eq!(tiene, conjunto(&["SELECT", "INSERT"]));
        let (agregar, quitar) = cambios(&conjunto(&["SELECT", "UPDATE", "DELETE"]), &tiene);
        assert_eq!(agregar, conjunto(&["UPDATE", "DELETE"]));
        assert_eq!(quitar, conjunto(&["INSERT"]));
        assert_eq!(
            pregunta_aplicar(&m, "ana@%", "tienda", &agregar, &quitar),
            "Privilegios de ana@% sobre «tienda»:\n\nSe otorgarán: UPDATE, DELETE.\nSe quitarán: INSERT.\n\n¿Continuar?"
        );
        assert_eq!(
            pregunta_aplicar(&m, "ana@%", "tienda", &agregar, &conjunto(&[])),
            "Privilegios de ana@% sobre «tienda»:\n\nSe otorgarán: UPDATE, DELETE.\n\n¿Continuar?"
        );
        assert_eq!(nombres(&pg())[..3], ["CONNECT", "CREATE", "TEMPORARY"]);
    }

    #[test]
    fn textos() {
        assert_eq!(resumen("ana@%", 0, ""), "ana@% no tiene privilegios sobre esta base.");
        assert_eq!(resumen("ana@%", 1, ""), "ana@% tiene 1 privilegio.");
        assert_eq!(resumen("ana@%", 3, "Privilegios actualizados."), "Privilegios actualizados. ana@% tiene 3 privilegios.");
        assert_eq!(etiqueta_usuario("ana", Some("%")), "ana@%");
        assert_eq!(etiqueta_usuario("ana", None), "ana");
    }

    #[test]
    fn usuario_nuevo() {
        let m = mysql();
        let existentes = [Usuario { nombre: "ana".into(), host: Some("%".into()), etiqueta: "ana@%".into() }];
        let validar = |nombre: &str, host: &str, clave: &str, confirmacion: &str| validar_usuario_nuevo(&m, nombre, Some(host), clave, confirmacion, &existentes);
        assert_eq!(validar("", "%", "x", "x").unwrap(), ("El usuario necesita un nombre.".to_string(), CampoUsuario::Nombre));
        assert_eq!(validar("ana", "", "x", "x").unwrap(), ("Indique desde qué equipo se conecta el usuario.".to_string(), CampoUsuario::Host));
        assert_eq!(validar("ana", "%", "x", "x").unwrap(), ("Ese usuario ya existe.".to_string(), CampoUsuario::Nombre));
        assert_eq!(validar("ana", "localhost", "", "").unwrap(), ("Escriba una contraseña.".to_string(), CampoUsuario::Clave));
        assert_eq!(validar("ana", "localhost", "x", "y").unwrap(), ("Las contraseñas no coinciden.".to_string(), CampoUsuario::Confirmacion));
        assert_eq!(validar("ana", "localhost", "x", "x"), None);
        let p = pg();
        let roles = [Usuario { nombre: "ana".into(), host: None, etiqueta: "ana".into() }];
        assert_eq!(validar_usuario_nuevo(&p, "ana", None, "x", "x", &roles).unwrap().0, "Ese usuario ya existe.");
        assert_eq!(validar_usuario_nuevo(&p, "eva", None, "x", "x", &roles), None);
    }
}
