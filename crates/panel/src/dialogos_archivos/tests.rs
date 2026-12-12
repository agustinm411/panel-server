use super::*;

#[test]
fn las_casillas_salen_del_modo_y_vuelven_a_el() {
    for modo in [0o644, 0o755, 0o4755, 0o1777, 0o2770, 0, 0o7777] {
        assert_eq!(modo_de(&marcadas_de(modo)), modo, "{modo:o}");
    }
}

#[test]
fn cada_casilla_es_un_bit_en_el_orden_del_dialogo() {
    let marcadas = marcadas_de(0o640);
    let rotulos: Vec<&str> = BITS.iter().zip(marcadas).filter(|(_, si)| *si).map(|((_, rotulo), _)| *rotulo).collect();
    assert_eq!(rotulos, ["Propietario: &lectura", "Propietario: &escritura", "Grupo: lect&ura"]);
    assert_eq!(BITS.len(), 12);
}

#[test]
fn los_bits_del_tipo_de_archivo_no_cuentan() {
    assert_eq!(modo_de(&marcadas_de(0o100644)), 0o644);
}

#[test]
fn el_modo_va_en_octal_de_cuatro_cifras() {
    assert_eq!(octal(0o644), "0644");
    assert_eq!(octal(0o4755), "4755");
    assert!(nucleo::archivos::modo_valido(&octal(0)));
}

#[test]
fn el_texto_del_dialogo_de_permisos() {
    assert_eq!(texto_permisos("Elemento: notas.txt", 0o644), "Elemento: notas.txt\nModo actual: 0644  (rw-r--r--)");
}

#[test]
fn sin_propietario_ni_grupo_no_vale() {
    assert_eq!(validar_propietario("", "  "), Err("Indique un propietario, un grupo, o ambos"));
    assert_eq!(validar_propietario(" ana ", ""), Ok(("ana".to_owned(), String::new())));
    assert_eq!(validar_propietario("", "web"), Ok((String::new(), "web".to_owned())));
}

#[test]
fn ningun_rotulo_repite_tecla() {
    let de_permisos: Vec<&str> =
        BITS.iter().map(|(_, rotulo)| *rotulo).chain([R_RECURSIVO, R_MODO]).collect();
    assert_eq!(crate::ventana::teclas_repetidas(&de_permisos), Vec::<char>::new());
    assert_eq!(crate::ventana::teclas_repetidas(&[R_PROPIETARIO, R_GRUPO, R_RECURSIVO]), Vec::<char>::new());
}
