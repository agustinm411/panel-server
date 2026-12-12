//! El texto que se edita y cómo saber si alguien cambió el archivo.
//!
//! Antes de pisar el archivo del servidor se compara su firma (fecha y
//! tamaño) con la que tenía al abrirlo: si no coincide, alguien lo cambió
//! mientras se editaba y hay que preguntar antes de guardar.

use crate::shell::citar;

/// Lo más grande que se abre en el editor.
pub const MAXIMO_EDITABLE: u64 = 2 * 1024 * 1024;

pub const GRANDE: &str = "El archivo es demasiado grande para editarlo aquí. Descárguelo.";
const BINARIO: &str = "El archivo no es de texto. Descárguelo para abrirlo con otro programa.";
const CODIFICACION: &str = "El archivo no está en UTF-8, y editarlo aquí podría dañar sus caracteres. Descárguelo \
                            para abrirlo con otro programa.";
const BOM: &[u8] = b"\xef\xbb\xbf";

/// Fecha y tamaño de un archivo del servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Firma {
    pub fecha: u64,
    pub tamano: u64,
}

/// El contenido de un archivo, como se muestra en el editor, y lo que hay
/// que restituir al guardar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texto {
    /// Con saltos `\n`.
    pub texto: String,
    /// El archivo usaba `\r\n`.
    pub crlf: bool,
    /// El archivo empezaba con la marca de orden de bytes.
    pub bom: bool,
}

/// El texto de un archivo, o por qué no se puede editar aquí.
pub fn leer(datos: &[u8]) -> Result<Texto, String> {
    let bom = datos.starts_with(BOM);
    let datos = if bom { &datos[BOM.len()..] } else { datos };
    if datos.contains(&0) {
        return Err(BINARIO.to_owned());
    }
    let texto = std::str::from_utf8(datos).map_err(|_| CODIFICACION.to_owned())?;
    Ok(Texto { crlf: texto.contains("\r\n"), texto: texto.replace("\r\n", "\n"), bom })
}

/// Los bytes que se suben: lo escrito, con los saltos y la marca que tenía
/// el archivo.
pub fn armar(texto: &str, crlf: bool, bom: bool) -> Vec<u8> {
    let mut texto = texto.replace("\r\n", "\n");
    if crlf {
        texto = texto.replace('\n', "\r\n");
    }
    let mut datos = if bom { BOM.to_vec() } else { Vec::new() };
    datos.extend_from_slice(texto.as_bytes());
    datos
}

/// Qué le pasó al archivo del servidor desde que se abrió, o `None` si
/// sigue como estaba.
pub fn conflicto(abierta: Option<Firma>, actual: Option<Firma>) -> Option<&'static str> {
    if actual == abierta {
        None
    } else if actual.is_none() {
        Some("fue eliminado")
    } else {
        Some("fue modificado")
    }
}

pub fn pregunta_conflicto(ruta: &str, suceso: &str) -> String {
    format!(
        "'{ruta}' {suceso} en el servidor después de que usted lo abrió.\n\n¿Desea guardar igual su versión? Si \
         elige Sí, se perderán los cambios hechos en el servidor."
    )
}

pub fn pregunta_root(ruta: &str) -> String {
    format!(
        "No tiene permiso para escribir '{ruta}'.\n\n¿Desea guardarlo con privilegios de root? Los siguientes \
         guardados de este archivo se harán igual, sin preguntar."
    )
}

/// `mktemp` crea el temporal con permisos 600: el contenido no queda a la
/// vista de otros usuarios del servidor mientras dura la copia.
pub const CMD_TEMPORAL: &str = "mktemp /tmp/cliente-ssh.XXXXXXXXXX";

/// `cat >` escribe sobre el archivo existente, así que conserva su dueño y
/// sus permisos; `cp` o `mv` lo dejarían a nombre de root.
pub fn cmd_volcar(temporal: &str, remoto: &str) -> String {
    format!("cat {} > {}", citar(temporal), citar(remoto))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_texto_comun() {
        assert_eq!(leer(b"hola\nmundo\n"), Ok(Texto { texto: "hola\nmundo\n".into(), crlf: false, bom: false }));
    }

    #[test]
    fn bom_y_crlf_se_recuerdan_y_no_se_muestran() {
        let leido = leer(b"\xef\xbb\xbfuno\r\ndos\r\n").unwrap();
        assert_eq!(leido, Texto { texto: "uno\ndos\n".into(), crlf: true, bom: true });
        assert_eq!(armar(&leido.texto, leido.crlf, leido.bom), b"\xef\xbb\xbfuno\r\ndos\r\n");
    }

    #[test]
    fn armar_no_duplica_el_retorno() {
        assert_eq!(armar("a\r\nb\n", true, false), b"a\r\nb\r\n");
        assert_eq!(armar("a\r\nb\n", false, false), b"a\nb\n");
        assert_eq!(armar("ñ", false, false), "ñ".as_bytes());
    }

    #[test]
    fn lo_que_no_es_texto_se_rechaza() {
        assert_eq!(
            leer(b"a\0b"),
            Err("El archivo no es de texto. Descárguelo para abrirlo con otro programa.".to_owned())
        );
        assert_eq!(
            leer(b"caf\xe9"),
            Err("El archivo no está en UTF-8, y editarlo aquí podría dañar sus caracteres. Descárguelo para abrirlo \
                 con otro programa."
                .to_owned())
        );
    }

    #[test]
    fn conflictos() {
        let a = Some(Firma { fecha: 10, tamano: 5 });
        assert_eq!(conflicto(a, a), None);
        assert_eq!(conflicto(a, None), Some("fue eliminado"));
        assert_eq!(conflicto(a, Some(Firma { fecha: 11, tamano: 5 })), Some("fue modificado"));
        assert_eq!(conflicto(None, a), Some("fue modificado"));
        assert_eq!(conflicto(None, None), None);
    }

    #[test]
    fn preguntas_y_comandos() {
        assert_eq!(
            pregunta_conflicto("/etc/x", "fue modificado"),
            "'/etc/x' fue modificado en el servidor después de que usted lo abrió.\n\n¿Desea guardar igual su \
             versión? Si elige Sí, se perderán los cambios hechos en el servidor."
        );
        assert_eq!(
            pregunta_root("/etc/x"),
            "No tiene permiso para escribir '/etc/x'.\n\n¿Desea guardarlo con privilegios de root? Los siguientes \
             guardados de este archivo se harán igual, sin preguntar."
        );
        assert_eq!(CMD_TEMPORAL, "mktemp /tmp/cliente-ssh.XXXXXXXXXX");
        assert_eq!(cmd_volcar("/tmp/t 1", "/etc/x"), "cat '/tmp/t 1' > /etc/x");
        assert_eq!(MAXIMO_EDITABLE, 2 * 1024 * 1024);
    }
}
