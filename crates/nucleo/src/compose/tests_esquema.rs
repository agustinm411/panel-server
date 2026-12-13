use super::*;

fn paginas(campo: &Campo) -> &[(&'static str, Vec<Campo>)] {
    match &campo.tipo {
        Tipo::Pestanas(paginas) => paginas,
        _ => panic!("no son pestañas"),
    }
}

fn titulos(campo: &Campo) -> Vec<&'static str> {
    paginas(campo).iter().map(|(titulo, _)| *titulo).collect()
}

fn servicio_del_proyecto() -> &'static Campo {
    match &paginas(proyecto())[1].1[0].tipo {
        Tipo::MapaObjetos { campos, .. } => &campos[0],
        _ => panic!("los servicios son objetos con nombre"),
    }
}

/// Todas las claves, entrando en grupos, pestañas y colecciones.
fn contar(campos: &[Campo]) -> usize {
    campos
        .iter()
        .map(|campo| {
            1 + match &campo.tipo {
                Tipo::Grupo(campos) | Tipo::ListaObjetos { campos, .. } => contar(campos),
                Tipo::MapaObjetos { campos, .. } => 1 + contar(campos),
                Tipo::Pestanas(paginas) => paginas.iter().map(|(_, campos)| contar(campos)).sum(),
                _ => 0,
            }
        })
        .sum()
}

#[test]
fn el_proyecto_tiene_sus_seis_pestanas() {
    assert_eq!(titulos(proyecto()), ["Proyecto", "Servicios", "Redes", "Volúmenes", "Configs", "Secretos"]);
    let nombre = &paginas(proyecto())[0].1[0];
    assert_eq!((nombre.clave, nombre.etiqueta, nombre.requerido), ("name", "Nombre del proyecto", true));
}

#[test]
fn el_servicio_tiene_sus_diez_pestanas() {
    assert_eq!(
        titulos(servicio_del_proyecto()),
        ["Imagen y build", "Ejecución", "Variables", "Redes", "Almacenamiento", "Dependencias", "Seguridad", "Recursos", "Logging", "Otros"]
    );
}

#[test]
fn estan_todos_los_campos_del_original() {
    // Contados sobre compose_esquema.py: cada Campo, más el del nombre de
    // cada MapaObjetos.
    assert_eq!(contar(std::slice::from_ref(servicio_del_proyecto())), 220);
    assert_eq!(contar(std::slice::from_ref(proyecto())), 265);
}

#[test]
fn las_columnas_de_los_recursos_dependen_de_si_tienen_driver() {
    let columnas = |pagina: usize| match &paginas(proyecto())[pagina].1[0].tipo {
        Tipo::MapaObjetos { columnas, .. } => columnas.clone(),
        _ => panic!(),
    };
    assert_eq!(columnas(2), ["driver", "external"]);
    assert_eq!(columnas(4), ["file", "external"]);
    assert_eq!(columnas(5), ["file", "external"]);
}

#[test]
fn el_secreto_lleva_la_variable_despues_del_archivo() {
    let claves: Vec<_> = secreto().iter().map(|campo| campo.clave).collect();
    assert_eq!(claves, ["file", "environment", "external", "name", "labels"]);
}

#[test]
fn valida_los_nombres() {
    assert_eq!(nombre_proyecto("mi-tienda_2"), None);
    assert_eq!(
        nombre_proyecto("Tienda").unwrap(),
        "Solo minúsculas, dígitos, guiones y guiones bajos, empezando por una letra o un dígito."
    );
    assert!(nombre_proyecto("").is_some() && nombre_proyecto("-a").is_some());
    assert_eq!(nombre_servicio("Web.1-a_b"), None);
    assert_eq!(
        nombre_servicio(".web").unwrap(),
        "Solo letras, dígitos, puntos, guiones y guiones bajos, empezando por una letra o un dígito."
    );
    assert_eq!(nombre_variable("_A.b-1"), None);
    assert_eq!(
        nombre_variable("1A").unwrap(),
        "Debe empezar por una letra o guion bajo y contener solo letras, dígitos, puntos, guiones y guiones bajos."
    );
}

#[test]
fn valida_las_direcciones() {
    assert_eq!(mac("02:42:ac:11:00:02"), None);
    assert_eq!(mac("02-42-AC-11-00-02"), None);
    assert_eq!(mac("02:42:ac:11:00").unwrap(), "No es una dirección MAC válida (p. ej. 02:42:ac:11:00:02).");
    assert!(mac("02:42:ac:11:00:0g").is_some());
    assert_eq!(ruta_absoluta("/datos"), None);
    assert_eq!(ruta_absoluta("datos").unwrap(), "Debe ser una ruta absoluta (empezar por /).");
    assert_eq!(ip("10.0.0.1"), None);
    assert_eq!(ip("fd00::1"), None);
    assert_eq!(ip("10.0.0").unwrap(), "No es una dirección IP válida.");
    assert_eq!(ipv4("fd00::1").unwrap(), "No es una dirección IPv4 válida.");
    assert_eq!(ipv6("10.0.0.1").unwrap(), "No es una dirección IPv6 válida.");
    assert_eq!(cidr("172.28.0.0/16"), None);
    assert_eq!(cidr("fd00::/64"), None);
    assert_eq!(cidr("172.28.0.0").unwrap(), "Falta el prefijo de la subred (p. ej. /16).");
    assert_eq!(cidr("172.28.0.0/33").unwrap(), "No es una subred válida (p. ej. 172.28.0.0/16).");
    assert!(cidr("red/16").is_some() && cidr("10.0.0.0/").is_some());
}

#[test]
fn valida_los_puertos() {
    assert_eq!(puerto("8080"), None);
    assert_eq!(puerto("0").unwrap(), "El puerto debe ser un número entre 1 y 65535.");
    assert!(puerto("65536").is_some() && puerto("").is_some() && puerto("+80").is_some());
    assert_eq!(puerto_o_rango("8000-8010"), None);
    assert_eq!(puerto_o_rango("8010-8000").unwrap(), "El rango de puertos está al revés.");
    assert_eq!(puerto_o_rango("1-2-3").unwrap(), "Escriba un puerto (8080) o un rango (8000-8010).");
    assert_eq!(puerto_o_rango("80-x").unwrap(), "El puerto debe ser un número entre 1 y 65535.");
    assert_eq!(expose("3000-3005/udp"), None);
    assert_eq!(expose("3000/icmp").unwrap(), "El protocolo debe ser tcp, udp o sctp.");
}
