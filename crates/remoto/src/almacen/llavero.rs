//! El llavero del sistema: Keychain en macOS, Secret Service en Linux.

use super::Almacen;

/// Nombre con el que las contraseñas aparecen en el llavero.
const SERVICIO: &str = "Panel de Administración";
/// Lo que queda en el archivo de perfiles: la contraseña está en el llavero.
const MARCA: &str = "llavero";
/// Cuenta que solo se usa para saber si el llavero contesta.
const CUENTA_DE_PRUEBA: &str = "comprobación";

pub struct Llavero {
    disponible: bool,
}

impl Llavero {
    /// Comprueba una vez, con una lectura de prueba, si el llavero
    /// contesta (en Linux puede no haber Secret Service).
    pub fn nuevo() -> Llavero {
        let disponible = match keyring::Entry::new(SERVICIO, CUENTA_DE_PRUEBA) {
            Ok(entrada) => matches!(entrada.get_password(), Ok(_) | Err(keyring::Error::NoEntry)),
            Err(_) => false,
        };
        Llavero { disponible }
    }
}

impl Almacen for Llavero {
    fn disponible(&self) -> bool {
        self.disponible
    }

    fn guardar(&self, perfil: &str, clave: &str) -> Result<String, String> {
        let entrada = keyring::Entry::new(SERVICIO, perfil).map_err(|e| e.to_string())?;
        entrada.set_password(clave).map_err(|e| e.to_string())?;
        Ok(MARCA.to_owned())
    }

    fn leer(&self, perfil: &str, secreto: &str) -> Result<Option<String>, String> {
        if secreto != MARCA {
            // Un archivo traído de Windows: ese cifrado es de otra cuenta.
            return Err("el secreto no es de este sistema".to_owned());
        }
        let entrada = keyring::Entry::new(SERVICIO, perfil).map_err(|e| e.to_string())?;
        match entrada.get_password() {
            Ok(clave) => Ok(Some(clave)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn borrar(&self, perfil: &str) {
        if !self.disponible {
            return;
        }
        if let Ok(entrada) = keyring::Entry::new(SERVICIO, perfil) {
            let _ = entrada.delete_credential();
        }
    }
}
