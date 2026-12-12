//! Salidas con varias partes: un solo comando le pide todo al servidor y
//! escribe una línea `==MARCA==` antes de cada parte, para no hacer una
//! ida y vuelta por dato.

use std::collections::HashMap;

/// La salida separada por marcador: `{"CPUINFO": "...", ...}`. Cada parte
/// queda como llegó, sin recortar; lo anterior al primer marcador se
/// descarta.
pub fn partes(salida: &str) -> HashMap<String, String> {
    let mut resultado: HashMap<String, Vec<&str>> = HashMap::new();
    let mut actual: Option<String> = None;
    for linea in salida.lines() {
        let (antes, marca) = marcador(linea);
        if let Some(antes) = antes
            && let Some(clave) = &actual
        {
            resultado.entry(clave.clone()).or_default().push(antes);
        }
        if let Some(clave) = marca {
            resultado.insert(clave.to_owned(), Vec::new());
            actual = Some(clave.to_owned());
        }
    }
    resultado.into_iter().map(|(clave, lineas)| (clave, lineas.join("\n"))).collect()
}

/// `(lo que no es marcador, la marca)`. Una línea entera `==X==` es un
/// marcador, con cualquier nombre. Si el archivo anterior no termina en
/// salto de línea, el marcador llega pegado al final de su última línea:
/// ahí solo cuenta si el nombre es de mayúsculas, para no confundirlo con
/// un texto que termina en signos iguales.
fn marcador(linea: &str) -> (Option<&str>, Option<&str>) {
    if linea.len() > 4 && linea.starts_with("==") && linea.ends_with("==") {
        return (None, Some(&linea[2..linea.len() - 2]));
    }
    if let Some(cuerpo) = linea.strip_suffix("==")
        && let Some(inicio) = cuerpo.rfind("==")
    {
        let nombre = &cuerpo[inicio + 2..];
        if !nombre.is_empty() && nombre.bytes().all(|b| b.is_ascii_uppercase() || b == b'_') {
            return (Some(&linea[..inicio]), Some(nombre));
        }
    }
    (Some(linea), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separa_por_marcador_sin_recortar() {
        let p = partes("==UNO==\na\n\n  b\n==DOS==\n==TRES==\nc");
        assert_eq!(p["UNO"], "a\n\n  b");
        assert_eq!(p["DOS"], "");
        assert_eq!(p["TRES"], "c");
        assert_eq!(p.len(), 3);
    }

    #[test]
    fn lo_anterior_al_primer_marcador_se_descarta() {
        let p = partes("ruido\n==A==\nx");
        assert_eq!(p.len(), 1);
        assert_eq!(p["A"], "x");
    }

    #[test]
    fn cuatro_signos_solos_no_son_un_marcador() {
        let p = partes("==A==\n====\n==B");
        assert_eq!(p["A"], "====\n==B");
    }

    #[test]
    fn un_marcador_repetido_empieza_de_nuevo() {
        assert_eq!(partes("==A==\nviejo\n==A==\nnuevo")["A"], "nuevo");
    }

    #[test]
    fn un_marcador_pegado_al_final_de_una_linea_tambien_cuenta() {
        let p = partes("==FSTAB==\n# x\nUUID=1 / ext4 defaults 0 2==HERRAMIENTAS==\ngrowpart");
        assert_eq!(p["FSTAB"], "# x\nUUID=1 / ext4 defaults 0 2");
        assert_eq!(p["HERRAMIENTAS"], "growpart");
    }

    #[test]
    fn un_texto_que_termina_en_signos_iguales_no_es_un_marcador() {
        let p = partes("==A==\nclave==\nx ==b==\ny == Z==");
        assert_eq!(p["A"], "clave==\nx ==b==\ny == Z==");
        assert_eq!(p.len(), 1);
    }
}
