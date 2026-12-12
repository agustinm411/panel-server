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
        if linea.len() > 4 && linea.starts_with("==") && linea.ends_with("==") {
            let clave = linea[2..linea.len() - 2].to_owned();
            resultado.insert(clave.clone(), Vec::new());
            actual = Some(clave);
        } else if let Some(clave) = &actual {
            resultado.entry(clave.clone()).or_default().push(linea);
        }
    }
    resultado.into_iter().map(|(clave, lineas)| (clave, lineas.join("\n"))).collect()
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
}
