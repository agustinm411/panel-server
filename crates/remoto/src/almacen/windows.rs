//! DPAPI, la protección de datos de Windows. La clave la deriva el sistema
//! de la cuenta con la que se inició sesión: el archivo no sirve para otro
//! usuario ni copiado a otra máquina. Es el mismo cifrado que usaba el
//! programa original, así que sus perfiles guardados siguen sirviendo.

use std::ptr;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use zeroize::Zeroizing;

use super::Almacen;

/// Etiqueta que Windows guarda junto al dato; sirve para reconocerlo, no
/// para protegerlo.
const DESCRIPCION: &str = "Credenciales de cliente-ssh";

pub struct Dpapi;

fn entrada(datos: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: datos.len() as u32,
        pbData: datos.as_ptr() as *mut u8,
    }
}

/// Copia lo que devolvió DPAPI y libera su memoria.
fn tomar(salida: CRYPT_INTEGER_BLOB) -> Zeroizing<Vec<u8>> {
    if salida.pbData.is_null() {
        return Zeroizing::new(Vec::new());
    }
    // SAFETY: DPAPI devolvió `cbData` bytes en `pbData`, reservados con
    // LocalAlloc; se copian y se liberan una sola vez.
    unsafe {
        let datos = std::slice::from_raw_parts(salida.pbData, salida.cbData as usize).to_vec();
        std::ptr::write_bytes(salida.pbData, 0, salida.cbData as usize);
        LocalFree(salida.pbData.cast());
        Zeroizing::new(datos)
    }
}

/// Cifra una contraseña. Devuelve el dato protegido.
fn proteger(texto: &str) -> Result<Vec<u8>, String> {
    let descripcion: Vec<u16> = DESCRIPCION
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let dentro = entrada(texto.as_bytes());
    let mut salida = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    // SAFETY: los punteros valen durante la llamada; sin interfaz, porque
    // aquí no hay nadie esperando un diálogo de confirmación.
    let hecho = unsafe {
        CryptProtectData(
            &dentro,
            descripcion.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut salida,
        )
    };
    if hecho == 0 {
        return Err("Windows no pudo cifrar la contraseña".to_owned());
    }
    Ok(tomar(salida).to_vec())
}

/// Descifra un dato protegido. Falla si viene de otra cuenta o está roto.
fn desproteger(datos: &[u8]) -> Result<String, String> {
    let dentro = entrada(datos);
    let mut salida = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    // SAFETY: como en `proteger`.
    let hecho = unsafe {
        CryptUnprotectData(
            &dentro,
            ptr::null_mut(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut salida,
        )
    };
    if hecho == 0 {
        return Err("Windows no pudo descifrar la contraseña guardada".to_owned());
    }
    let claro = tomar(salida);
    String::from_utf8(claro.to_vec()).map_err(|_| "La contraseña guardada no es texto".to_owned())
}

impl Almacen for Dpapi {
    fn disponible(&self) -> bool {
        true
    }

    fn guardar(&self, _perfil: &str, clave: &str) -> Result<String, String> {
        Ok(STANDARD.encode(proteger(clave)?))
    }

    fn leer(&self, _perfil: &str, secreto: &str) -> Result<Option<String>, String> {
        let datos = STANDARD.decode(secreto.trim()).map_err(|e| e.to_string())?;
        desproteger(&datos).map(Some)
    }

    fn borrar(&self, _perfil: &str) {
        // La contraseña vive en el archivo: al quitar el perfil, se va.
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn dpapi_ida_y_vuelta() {
        let secreto = Dpapi.guardar("ana@srv", "s3creta-ñ").unwrap();
        assert!(!secreto.contains("s3creta"));
        assert_eq!(
            Dpapi.leer("ana@srv", &secreto),
            Ok(Some("s3creta-ñ".to_owned()))
        );
    }

    #[test]
    fn dpapi_rechaza_un_blob_alterado() {
        let secreto = Dpapi.guardar("ana@srv", "s3creta").unwrap();
        let mut datos = STANDARD.decode(&secreto).unwrap();
        let ultimo = datos.len() - 1;
        datos[ultimo] ^= 0xFF;
        assert!(Dpapi.leer("ana@srv", &STANDARD.encode(datos)).is_err());
        assert!(Dpapi.leer("ana@srv", "esto no es base64 !!").is_err());
    }
}
