use super::*;

fn pares(lista: &[(&str, &str)]) -> Vec<(String, String)> {
    lista.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn secciones_separa_por_marcas() {
    let s = secciones("basura\n@@postfix@@\n/usr/sbin/postconf\n@@mapa:transport_maps@@\na b\nc d\n@@vacia@@\n");
    assert_eq!(seccion(&s, "postfix"), "/usr/sbin/postconf");
    assert_eq!(seccion(&s, "mapa:transport_maps"), "a b\nc d");
    assert_eq!(seccion(&s, "vacia"), "");
    assert_eq!(seccion(&s, "otra"), "");
    assert!(tiene_seccion(&s, "vacia") && !tiene_seccion(&s, "otra"));
}

#[test]
fn secciones_repetidas_se_juntan() {
    let s = secciones("@@a@@\n1\n@@b@@\n2\n@@a@@\n3\n");
    assert_eq!(seccion(&s, "a"), "1\n3");
    assert_eq!(s.len(), 2);
}

#[test]
fn postconf_une_las_continuaciones() {
    let v = leer_postconf("myhostname = mail.ejemplo.com\nmydestination = $myhostname,\n    localhost\n\nrelayhost =\nsin igual\n");
    assert_eq!(valor(&v, "myhostname"), Some("mail.ejemplo.com"));
    assert_eq!(valor(&v, "mydestination"), Some("$myhostname, localhost"));
    assert_eq!(valor(&v, "relayhost"), Some(""));
    assert_eq!(valor(&v, "otro"), None);
}

#[test]
fn doveconf_aplana_las_secciones() {
    let v = leer_doveconf("# 2.4\nssl = yes\nssl_server {\n  cert_file = /a.pem\n  key_file = /a.key\n}\nprotocols {\n  imap = yes\n  lmtp = yes\n}\nlisten = *, ::\n");
    assert_eq!(valor(&v, "ssl"), Some("yes"));
    assert_eq!(valor(&v, "ssl_server_cert_file"), Some("/a.pem"));
    assert_eq!(valor(&v, "protocols_lmtp"), Some("yes"));
    assert_eq!(valor(&v, "listen"), Some("*, ::"));
}

#[test]
fn servicios_con_sus_opciones() {
    let s = leer_servicios("smtp       inet  n       -       y       -       -       smtpd\nsubmission inet n - y - - smtpd\n    -o syslog_name=postfix/submission\n# comentario\ncorta inet\n");
    assert_eq!(s.len(), 2);
    assert_eq!((s[0].nombre.as_str(), s[0].tipo.as_str()), ("smtp", "inet"));
    assert_eq!(s[0].campos[4], "y");
    assert_eq!(s[1].campos.last().map(String::as_str), Some("syslog_name=postfix/submission"));
    assert!(servicio(&s, "submission", "inet").is_some() && servicio(&s, "smtps", "inet").is_none());
}

#[test]
fn parametros_de_servicio() {
    let p = leer_parametros_servicio("submission/inet/smtpd_tls_security_level = encrypt\nsubmission/inet/syslog_name = postfix/submission\nmal = x\n");
    let sub = parametros_de(&p, "submission", "inet");
    assert_eq!(valor(sub, "smtpd_tls_security_level"), Some("encrypt"));
    assert_eq!(sub.len(), 2);
    assert!(parametros_de(&p, "smtps", "inet").is_empty());
}

#[test]
fn listas_de_postfix() {
    assert_eq!(lista_postfix("a, b  c,d"), vec!["a", "b", "c", "d"]);
    assert!(lista_postfix("").is_empty());
    assert_eq!(unir_postfix(&["a".to_owned(), "b".to_owned()]), "a, b");
}

#[test]
fn tabla_hash_da_la_ruta() {
    assert_eq!(tabla_hash("hash:/etc/postfix/transport").as_deref(), Some("/etc/postfix/transport"));
    assert_eq!(tabla_hash("mysql:/x, lmdb:/etc/t").as_deref(), Some("/etc/t"));
    assert_eq!(tabla_hash("hash:relativa"), None);
    assert_eq!(tabla_hash(""), None);
}

#[test]
fn mapas_ida_y_vuelta() {
    let entradas = leer_mapa("# comentario\n\n[smtp.x.com]:587 ana:clave con espacios\nsolo\n");
    assert_eq!(entradas, pares(&[("[smtp.x.com]:587", "ana:clave con espacios"), ("solo", "")]));
    assert_eq!(escribir_mapa(&pares(&[("a", "b")]), "Uno.\n\nDos"), "# Uno.\n#\n# Dos\na b\n");
}

#[test]
fn nexthop_con_y_sin_corchetes() {
    assert_eq!(nexthop("smtp.x.com", "587"), "[smtp.x.com]:587");
    let par = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
    assert_eq!(leer_nexthop("[smtp.x.com]:465"), par("smtp.x.com", "465"));
    assert_eq!(leer_nexthop("[smtp.x.com]"), par("smtp.x.com", "25"));
    assert_eq!(leer_nexthop("smtp.x.com:2525"), par("smtp.x.com", "2525"));
    assert_eq!(leer_nexthop(" smtp.x.com "), par("smtp.x.com", "25"));
    assert_eq!(leer_nexthop("[::1]:25"), par("::1", "25"));
    assert_eq!(leer_nexthop(""), None);
    assert_eq!(leer_nexthop("a:b"), None);
    assert_eq!(leer_nexthop("$fallback_relay otro"), None);
}

#[test]
fn version_de_dovecot() {
    assert_eq!(version_dovecot("2.3.21 (47349e2482)"), Some("2.3"));
    assert_eq!(version_dovecot("2.4.1-4"), Some("2.4"));
    assert_eq!(version_dovecot("3.0"), Some("2.4"));
    assert_eq!(version_dovecot("1.2.9"), Some("2.3"));
    assert_eq!(version_dovecot("nada"), None);
}

const CONF: &str = "# Protocolos\n#protocols = imap pop3\nlisten = *\nservice auth {\n  user = root # uno\n  listen = dentro\n}\nnota = \"a # b\" # fuera\n!include conf.d/*.conf\n";

#[test]
fn valor_activo_solo_mira_el_primer_nivel() {
    assert_eq!(valor_activo(CONF, "listen").as_deref(), Some("*"));
    assert_eq!(valor_activo(CONF, "user"), None);
    assert_eq!(valor_activo(CONF, "protocols"), None);
    assert_eq!(valor_activo(CONF, "nota").as_deref(), Some("\"a # b\""));
    assert!(tiene_asignacion(CONF, "listen") && !tiene_asignacion(CONF, "user"));
}

#[test]
fn fijar_cambia_la_linea_en_su_lugar() {
    let nuevo = fijar(CONF, "listen", "127.0.0.1");
    assert!(nuevo.contains("\nlisten = 127.0.0.1\nservice auth {"));
    assert!(nuevo.contains("  listen = dentro\n"), "lo de dentro de la sección no se toca");
}

#[test]
fn fijar_agrega_tras_la_linea_comentada() {
    let nuevo = fijar(CONF, "protocols", "imap lmtp");
    assert!(nuevo.contains("#protocols = imap pop3\nprotocols = imap lmtp\nlisten = *\n"));
}

#[test]
fn fijar_agrega_al_final_si_no_esta() {
    assert_eq!(fijar("a = 1\n", "b", "2"), "a = 1\n\nb = 2\n");
    assert_eq!(fijar("", "b", "2"), "b = 2\n");
    assert_eq!(fijar("  a = 1\na=2\n", "a", "3"), "  a = 3\na = 3\n");
}

#[test]
fn comentar_las_asignaciones() {
    assert_eq!(comentar("a = 1\nx {\n  a = 2\n}\nb = 3\n", "a"), "#a = 1\nx {\n  a = 2\n}\nb = 3\n");
}

#[test]
fn asignada_despues_de_los_include() {
    assert!(!asignada_al_final("protocols = imap\n!include conf.d/*.conf\n", "protocols"));
    assert!(asignada_al_final("!include conf.d/*.conf\nprotocols = imap\n", "protocols"));
    assert!(asignada_al_final("protocols = imap\n#!include x\n", "protocols"));
    assert!(!asignada_al_final("!include x\n", "protocols"));
}

const AUTH: &str = "auth_mechanisms = plain\n!include auth-system.conf.ext\n#!include auth-passwdfile.conf.ext\n  #!include auth-sql.conf.ext\n";

#[test]
fn includes_activos_y_comentados() {
    let i = includes(AUTH);
    assert_eq!(i, vec![("auth-system.conf.ext".to_owned(), true), ("auth-passwdfile.conf.ext".to_owned(), false), ("auth-sql.conf.ext".to_owned(), false)]);
}

#[test]
fn fijar_include_activa_y_comenta() {
    let nuevo = fijar_include(AUTH, "auth-passwdfile.conf.ext", true);
    assert!(nuevo.contains("\n!include auth-passwdfile.conf.ext\n"));
    let nuevo = fijar_include(&nuevo, "auth-system.conf.ext", false);
    assert!(nuevo.contains("\n#!include auth-system.conf.ext\n"));
    assert!(fijar_include("a = 1\n", "x.ext", true).ends_with("a = 1\n!include x.ext\n"));
    assert_eq!(fijar_include("a = 1\n", "x.ext", false), "a = 1\n");
}

#[test]
fn bloque_del_panel() {
    let con = poner_bloque("a = 1\n", "sockets para Postfix", "service auth {\n}\n");
    assert_eq!(
        con,
        "a = 1\n\n# --- Panel de Administración: sockets para Postfix (no editar a mano) ---\nservice auth {\n}\n# --- Fin: sockets para Postfix ---\n"
    );
    assert_eq!(bloque(&con, "sockets para Postfix").as_deref(), Some("service auth {\n}"));
    assert_eq!(bloque("a = 1\n", "sockets para Postfix"), None);
    let otro = poner_bloque(&con, "sockets para Postfix", "x = 1");
    assert!(otro.contains("---\nx = 1\n# --- Fin") && !otro.contains("service auth"));
    assert_eq!(poner_bloque(&con, "sockets para Postfix", ""), "a = 1\n");
}

#[test]
fn diferencias_en_formato_unificado() {
    let antes = "uno\ndos\ntres\ncuatro\ncinco\nseis\nsiete\nocho\n";
    let despues = "uno\nDOS\ntres\ncuatro\ncinco\nseis\nsiete\nocho\nnueve\n";
    assert_eq!(
        diferencias("/etc/x", antes, despues),
        "--- /etc/x (actual)\n+++ /etc/x (nuevo)\n@@ -1,3 +1,3 @@\n uno\n-dos\n+DOS\n tres\n@@ -8 +8,2 @@\n ocho\n+nueve\n"
    );
}

#[test]
fn diferencias_sin_cambios_y_tramos_cercanos() {
    assert_eq!(diferencias("x", "a\nb\n", "a\nb\n"), "");
    assert_eq!(diferencias("x", "a\nb\nc\nd\n", "A\nb\nc\nD\n"), "--- x (actual)\n+++ x (nuevo)\n@@ -1,4 +1,4 @@\n-a\n+A\n b\n c\n-d\n+D\n");
    assert_eq!(diferencias("x", "", "a\n"), "--- x (actual)\n+++ x (nuevo)\n@@ -0,0 +1 @@\n+a\n");
}
