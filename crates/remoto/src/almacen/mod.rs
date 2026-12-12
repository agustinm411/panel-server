//! Dónde se guardan las contraseñas de los perfiles: en Windows, cifradas
//! con DPAPI dentro del propio archivo (como el programa original); en
//! macOS y Linux, en el llavero del sistema. Nunca en claro.

#[cfg(not(windows))]
mod llavero;
#[cfg(windows)]
mod windows;

/// Un lugar seguro para la contraseña de un perfil.
pub trait Almacen: Send + Sync {
    /// Si este sistema puede guardar y recuperar contraseñas.
    fn disponible(&self) -> bool;
    /// Guarda la contraseña y devuelve lo que va en el campo `secreto`
    /// del archivo de perfiles.
    fn guardar(&self, perfil: &str, clave: &str) -> Result<String, String>;
    /// Recupera la contraseña a partir del campo `secreto`. `Ok(None)` si
    /// el almacén ya no la tiene.
    fn leer(&self, perfil: &str, secreto: &str) -> Result<Option<String>, String>;
    /// Olvida la contraseña de ese perfil, si la guardaba aparte.
    fn borrar(&self, perfil: &str);
}

/// El almacén de este sistema.
pub fn almacen_del_sistema() -> Box<dyn Almacen> {
    #[cfg(windows)]
    {
        Box::new(windows::Dpapi)
    }
    #[cfg(not(windows))]
    {
        Box::new(llavero::Llavero::nuevo())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_almacen_del_sistema_contesta_sin_colgarse() {
        let inicio = std::time::Instant::now();
        let almacen = almacen_del_sistema();
        // Haya o no haya llavero, lo dice enseguida y no rompe.
        let _ = almacen.disponible();
        almacen.borrar("nadie@ninguna-parte");
        assert!(inicio.elapsed() < std::time::Duration::from_secs(20));
    }
}
