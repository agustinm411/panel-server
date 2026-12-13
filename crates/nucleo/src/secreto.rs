//! Borrado de secretos que pasan por la memoria (contraseñas, tokens).

/// Pone a cero el contenido de `texto` y lo deja vacío.
pub fn borrar(texto: &mut String) {
    let mut bytes = std::mem::take(texto).into_bytes();
    bytes.fill(0);
    // Que el compilador no dé el borrado por inútil.
    std::hint::black_box(&bytes);
}

#[cfg(test)]
mod tests {
    #[test]
    fn borrar_deja_el_texto_vacio() {
        let mut clave = "secreta".to_owned();
        super::borrar(&mut clave);
        assert!(clave.is_empty());
    }
}
