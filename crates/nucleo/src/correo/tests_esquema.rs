use super::esquema::*;
use super::valores::*;

fn campo(clave: &str) -> &'static Campo {
    pestanas().iter().flat_map(|(_, campos)| campos).find(|c| c.clave == clave).unwrap_or_else(|| panic!("falta {clave}"))
}

#[test]
fn las_ocho_pestanas_en_orden() {
    let titulos: Vec<&str> = pestanas().iter().map(|(titulo, _)| *titulo).collect();
    assert_eq!(
        titulos,
        ["General", "Servicios y puertos", "Certificados", "TLS", "Relay de salida", "Autenticación", "Buzones y entrega", "Protocolos de Dovecot"]
    );
    let cuantos: Vec<usize> = pestanas().iter().map(|(_, campos)| campos.len()).collect();
    assert_eq!(cuantos, [9, 5, 22, 6, 3, 6, 7, 2]);
}

#[test]
fn ninguna_clave_se_repite() {
    let mut claves: Vec<&str> = pestanas().iter().flat_map(|(_, campos)| campos).map(|c| c.clave.as_str()).collect();
    let total = claves.len();
    claves.sort_unstable();
    claves.dedup();
    assert_eq!(claves.len(), total);
}

#[test]
fn los_datos_de_cada_proveedor_van_tras_el_proveedor() {
    let certificados = &pestanas()[2].1;
    let lugar = certificados.iter().position(|c| c.clave == "proveedor_dns").unwrap();
    let siguientes: Vec<&str> = certificados[lugar + 1..lugar + 9].iter().map(|c| c.clave.as_str()).collect();
    assert_eq!(
        siguientes,
        [
            "dns_cloudflare_api_token",
            "dns_digitalocean_token",
            "dns_ovh_endpoint",
            "dns_ovh_application_key",
            "dns_ovh_application_secret",
            "dns_ovh_consumer_key",
            "dns_route53_aws_access_key_id",
            "dns_route53_aws_secret_access_key"
        ]
    );
    assert_eq!(certificados[lugar + 9].clave, "propagacion_dns");
    let token = campo("dns_cloudflare_api_token");
    assert_eq!(token.tipo, Tipo::Secreto);
    assert_eq!(token.ayuda.as_deref(), Some("Si ya hay uno guardado, déjelo vacío para conservarlo."));
    assert_eq!(token.si, vec![("metodo_cert", vec![Condicion::Texto("dns")]), ("proveedor_dns", vec![Condicion::Texto("cloudflare")])]);
    assert!(matches!(&campo("dns_ovh_endpoint").tipo, Tipo::Opcion { opciones, editable: false, .. } if opciones[0].0 == "ovh-eu"));
    assert!(matches!(campo("dns_ovh_application_key").tipo, Tipo::Texto { sugerencia: None }));
}

#[test]
fn campos_con_sus_tipos_y_textos() {
    let hostname = campo("hostname");
    assert_eq!(hostname.etiqueta, "Nombre del servidor (myhostname)");
    assert_eq!(hostname.tipo, Tipo::Texto { sugerencia: Some(Fuente::Hostname) });
    assert!(matches!(&campo("tamano_mensaje").tipo, Tipo::Opcion { opciones, .. } if opciones[0] == ("10485760".to_owned(), "10 MB".to_owned()) && opciones[4].1 == "Sin límite"));
    assert!(matches!(&campo("redes").tipo, Tipo::Multiple { fuente: Some(Fuente::Redes), otros: true, .. }));
    assert!(matches!(&campo("ubicacion").tipo, Tipo::Opcion { fuente: Some(Fuente::Ubicaciones), segun: Some("formato"), editable: true, .. }));
    assert!(matches!(&campo("renovacion").tipo, Tipo::Nota { segun: Some("metodo_cert") }));
    assert_eq!(campo("obtener_cert").tipo, Tipo::Accion);
    assert_eq!(campo("submission_tls").si, vec![("submission", vec![Condicion::Logico(true)])]);
    assert!(matches!(&campo("metodo_cert").tipo, Tipo::Radio { opciones } if opciones.len() == 5 && opciones[3].0 == "npm"));
    let Tipo::Relays { campos } = &campo("relays").tipo else { panic!() };
    let claves: Vec<&str> = campos.iter().map(|c| c.clave.as_str()).collect();
    assert_eq!(claves, ["uso", "servidor", "puerto", "seguridad", "autenticar", "usuario", "clave", "aplica", "dominios"]);
    assert_eq!(campos_relay()[6].tipo, Tipo::Secreto);
}

#[test]
fn tablas_segun_la_version_de_dovecot() {
    assert_eq!(formatos_usuario("2.3")[0], ("%Lu", "Completo, en minúsculas (ana@ejemplo.com)"));
    assert_eq!(formatos_usuario("2.4")[1].0, "%{user | username | lower}");
    assert_eq!(ubicaciones("2.3", "maildir"), ["~/Maildir", "/var/vmail/%d/%n/Maildir"]);
    assert_eq!(ubicaciones("2.4", "mbox"), ["~/mail:INBOX=/var/mail/%{user}"]);
    assert!(ubicaciones("2.4", "otro").is_empty());
}

#[test]
fn valores_por_clave_con_su_tipo() {
    let mut v = Valores::default();
    v.poner("hostname", Valor::Texto("mail.x.com".to_owned()));
    v.poner("submission", Valor::Logico(true));
    v.poner("redes", Valor::Lista(vec!["127.0.0.0/8".to_owned()]));
    v.poner("hostname", Valor::Texto("otro.x.com".to_owned()));
    assert_eq!(v.texto("hostname"), "otro.x.com");
    assert!(v.logico("submission") && !v.logico("smtps"));
    assert_eq!(v.lista("redes"), ["127.0.0.0/8"]);
    assert_eq!(v.texto("falta"), "");
    assert!(v.lista("falta").is_empty() && v.relays().is_empty());
    assert_eq!(v.claves(), ["hostname", "submission", "redes"]);
}

#[test]
fn condiciones_para_mostrar_un_campo() {
    let mut v = Valores::default();
    v.poner("metodo_cert", Valor::Texto("dns".to_owned()));
    v.poner("submission", Valor::Logico(false));
    v.poner("relay_criterios", Valor::Lista(vec!["remitente".to_owned(), "respaldo".to_owned()]));
    assert!(cumple(&[], &v));
    assert!(cumple(&[("metodo_cert", vec![Condicion::Texto("proxy"), Condicion::Texto("dns")])], &v));
    assert!(!cumple(&[("metodo_cert", vec![Condicion::Texto("npm")])], &v));
    assert!(!cumple(&[("submission", vec![Condicion::Logico(true)])], &v));
    assert!(cumple(&[("relay_criterios", vec![Condicion::Texto("respaldo")])], &v));
    assert!(!cumple(&[("metodo_cert", vec![Condicion::Texto("dns")]), ("proveedor_dns", vec![Condicion::Texto("ovh")])], &v));
}

#[test]
fn el_relay_no_muestra_su_clave() {
    let mut relay = Relay::default();
    relay.servidor = "smtp.x.com".to_owned();
    relay.clave = "s3cr3ta".to_owned();
    let texto = format!("{relay:?}");
    assert!(texto.contains("smtp.x.com") && !texto.contains("s3cr3ta"));
}
