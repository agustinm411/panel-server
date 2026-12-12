use super::*;
use crate::compresion::entorno::{Entorno, KIB};

fn etiquetas(p: &Parametro) -> Vec<&str> {
    p.opciones.iter().map(|(e, _)| e.as_str()).collect()
}

#[test]
fn niveles_con_notas() {
    let p = nivel(1, 9, 6, &[]);
    assert_eq!((p.clave, p.etiqueta.as_str(), p.tipo), ("nivel", "Nivel de compresión:", Tipo::Eleccion));
    let e = etiquetas(&p);
    assert_eq!(e.len(), 9);
    assert_eq!((e[0], e[4], e[5], e[8]), ("1 - la más rápida", "5", "6 - predeterminado", "9 - la más alta"));
    assert_eq!(indice_opcion(&p), 5);
    assert_eq!(p.opciones[8].1, Valor::Entero(9));
    let p = nivel(0, 9, 6, &[(0, "sin comprimir, solo empaqueta")]);
    assert_eq!(etiquetas(&p)[0], "0 - sin comprimir, solo empaqueta");
    // La nota y «predeterminado» se juntan.
    let p = nivel(1, 9, 9, &[(9, "bloques de 900 kB, la más alta")]);
    assert_eq!(etiquetas(&p)[8], "9 - bloques de 900 kB, la más alta, predeterminado");
}

#[test]
fn hilos_y_diccionario() {
    let entorno = Entorno { cpus: 8, ..Default::default() };
    let p = hilos(&entorno);
    assert_eq!((p.clave, p.tipo, p.minimo, p.maximo), ("hilos", Tipo::Entero, 1, 8));
    assert_eq!(p.predeterminado, Valor::Entero(8));
    assert_eq!(p.ayuda, "El servidor tiene 8 vCPU disponibles.");
    let p = diccionario(64 * KIB, 256 * KIB);
    assert_eq!(etiquetas(&p), ["El del nivel de compresión elegido", "64 KiB", "128 KiB", "256 KiB"]);
    assert_eq!(p.predeterminado, Valor::Nada);
    assert_eq!(indice_opcion(&p), 0);
    assert_eq!(p.opciones[1].1, Valor::Entero(64 * KIB));
    assert_eq!(volumen().tipo, Tipo::Texto);
    assert_eq!(solido().predeterminado, Valor::Si(true));
}

#[test]
fn valores_desde_los_controles() {
    let entorno = Entorno { cpus: 8, ..Default::default() };
    let lista = vec![nivel(1, 9, 6, &[]), hilos(&entorno), solido(), volumen(), diccionario(64 * KIB, 256 * KIB)];
    let mut crudos = BTreeMap::new();
    crudos.insert("nivel", Crudo::Indice(Some(8)));
    crudos.insert("hilos", Crudo::Numero("99".into()));
    crudos.insert("solido", Crudo::Marcada(false));
    crudos.insert("volumen", Crudo::Texto("  100m ".into()));
    crudos.insert("diccionario", Crudo::Indice(Some(40)));
    let v = valores_desde(&lista, &crudos, Some(true));
    assert_eq!(v.entero("nivel"), Some(9));
    assert_eq!(v.entero("hilos"), Some(8));
    assert!(!v.si("solido", true));
    assert_eq!(v.texto("volumen"), "100m");
    assert_eq!(v.entero("diccionario"), None);
    assert_eq!(v.entero_o("diccionario", 7), 7);
    assert!(v.si("cifrar", false));

    crudos.insert("hilos", Crudo::Numero("x".into()));
    crudos.insert("nivel", Crudo::Indice(None));
    let v = valores_desde(&lista, &crudos, None);
    assert_eq!(v.entero("hilos"), Some(8));
    assert_eq!(v.entero("nivel"), None);
    assert!(!v.si("cifrar", false));
    // Lo que no vino queda en lo que da el respaldo.
    let v = valores_desde(&lista, &BTreeMap::new(), None);
    assert_eq!(v.texto("volumen"), "");
    assert!(!v.si("solido", true));
}
