use nucleo::correo::esquema::{Campo, campos_relay, pestanas};
use nucleo::correo::estado::Estado;
use nucleo::correo::lectura::{fuentes, leer_valores};
use nucleo::correo::valores::{Relay, Valor, Valores};

use super::*;

fn estado() -> Estado {
    Estado::leer(include_str!("../../../nucleo/src/correo/ejemplo.txt"), None)
}

fn campo(clave: &str) -> &'static Campo {
    pestanas().iter().flat_map(|(_, campos)| campos).find(|c| c.clave == clave).unwrap_or_else(|| panic!("no hay campo {clave}"))
}

fn pares(lista: &[(&str, &str)]) -> Vec<(String, String)> {
    lista.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn con(valores: &Valores, clave: &str, valor: Valor) -> Valores {
    let mut v = valores.clone();
    v.poner(clave, valor);
    v
}

fn t(texto: &str) -> Valor {
    Valor::Texto(texto.to_owned())
}

#[test]
fn las_opciones_salen_del_esquema_y_del_servidor() {
    let e = estado();
    let (f, v) = (fuentes(&e), leer_valores(&e));
    assert_eq!(opciones_de(campo("socket_usuario"), Some(&f), &v), pares(&[("root", "root"), ("postfix", "postfix"), ("dovecot", "dovecot"), ("vmail", "vmail")]));
    assert_eq!(opciones_de(campo("tls_entrada"), Some(&f), &v)[0], ("none".to_owned(), "Sin TLS".to_owned()));
    // Sin haber leído el servidor solo están las fijas.
    assert!(opciones_de(campo("socket_usuario"), None, &v).is_empty());
    // Las ubicaciones dependen del formato elegido.
    assert_eq!(opciones_de(campo("ubicacion"), Some(&f), &v), pares(&[("~/Maildir", "~/Maildir"), ("/var/vmail/%d/%n/Maildir", "/var/vmail/%d/%n/Maildir")]));
    let mdbox = con(&v, "formato", t("mdbox"));
    assert_eq!(opciones_de(campo("ubicacion"), Some(&f), &mdbox)[0].0, "~/mdbox");
}

#[test]
fn una_lista_cerrada_conserva_el_valor_que_no_conoce() {
    let opciones = pares(&[("a", "Uno"), ("b", "Dos")]);
    assert_eq!(opciones_lista(&opciones, "b"), opciones);
    assert_eq!(opciones_lista(&opciones, "z"), pares(&[("a", "Uno"), ("b", "Dos"), ("z", "z")]));
    assert_eq!(opciones_lista(&opciones, ""), pares(&[("", "(sin especificar)"), ("a", "Uno"), ("b", "Dos")]));
    assert_eq!(opciones_lista(&[], "x"), pares(&[("", "(sin especificar)"), ("x", "x")]));
}

#[test]
fn una_pregunta_muestra_el_valor_actual_aunque_no_sea_una_respuesta() {
    let opciones = pares(&[("a", "Uno"), ("b", "Dos")]);
    assert_eq!(con_actual(&opciones, "a", None), opciones);
    assert_eq!(con_actual(&opciones, "raro", None), pares(&[("a", "Uno"), ("b", "Dos"), ("raro", "Valor actual: raro")]));
    assert_eq!(con_actual(&opciones, "", None), opciones);
    // Limitadas a las permitidas (los usos de un relay).
    let permitidas = ["b".to_owned()];
    assert_eq!(con_actual(&opciones, "b", Some(&permitidas)), pares(&[("b", "Dos")]));
    assert_eq!(elegida(&opciones, "a", Some(&permitidas)), "b", "si lo elegido ya no se permite, la primera");
    assert_eq!(elegida(&opciones, "b", Some(&permitidas)), "b");
    assert_eq!(elegida(&opciones, "raro", None), "raro");
}

#[test]
fn los_usos_de_un_relay_segun_lo_elegido() {
    let v = leer_valores(&estado());
    let uno = con(&v, "relay_modo", t("uno"));
    assert_eq!(usos_relay(&uno), ["principal"]);
    let varios = con(&con(&v, "relay_modo", t("varios")), "relay_criterios", Valor::Lista(vec!["destino".to_owned(), "respaldo".to_owned()]));
    assert_eq!(usos_relay(&varios), ["principal", "destino", "respaldo"]);
    let nuevo = relay_nuevo(&usos_relay(&varios));
    assert_eq!((nuevo.uso.as_str(), nuevo.puerto.as_str(), nuevo.seguridad.as_str(), nuevo.autenticar), ("respaldo", "587", "starttls", true));
    assert_eq!(relay_nuevo(&[]).uso, "principal");
}

fn relay(uso: &str) -> Relay {
    let mut r = Relay::default();
    r.uso = uso.to_owned();
    r.servidor = "smtp.x.com".to_owned();
    r.puerto = "465".to_owned();
    r.seguridad = "tls".to_owned();
    r
}

#[test]
fn la_fila_de_un_relay() {
    let mut r = relay("remitente");
    r.aplica = "ana@ejemplo.com".to_owned();
    r.dominios = "no-cuenta.com".to_owned();
    assert_eq!(fila_relay(&r, "varios"), ["El de ciertos remitentes", "smtp.x.com", "465", "TLS implícito", "—", "ana@ejemplo.com"]);
    // Con un solo relay todo sale por él.
    assert_eq!(fila_relay(&r, "uno"), ["Todo el correo saliente", "smtp.x.com", "465", "TLS implícito", "—", "ana@ejemplo.com"]);
    let mut r = relay("destino");
    r.autenticar = true;
    r.usuario = "ana".to_owned();
    r.dominios = "gmail.com".to_owned();
    assert_eq!(fila_relay(&r, "varios")[4..], ["ana", "gmail.com"]);
    assert_eq!(fila_relay(&relay("respaldo"), "varios")[5], "—");
    assert_eq!(COLUMNAS_RELAY.len(), fila_relay(&r, "varios").len());
}

#[test]
fn lo_que_le_falta_a_un_relay() {
    let mut r = relay("principal");
    assert_eq!(problema_relay(&r, false), None);
    r.servidor.clear();
    assert_eq!(problema_relay(&r, false), Some(("servidor", "Escriba el nombre o la IP del relay.")));
    let mut r = relay("principal");
    r.autenticar = true;
    assert_eq!(problema_relay(&r, false), Some(("usuario", "Escriba el usuario.")));
    r.usuario = "ana".to_owned();
    assert_eq!(problema_relay(&r, false), Some(("clave", "Escriba la contraseña.")));
    assert_eq!(problema_relay(&r, true), None, "la contraseña guardada vale");
    r.clave = "x".to_owned();
    assert_eq!(problema_relay(&r, false), None);
    assert_eq!(problema_relay(&relay("remitente"), false), Some(("aplica", "Indique los remitentes.")));
    assert_eq!(problema_relay(&relay("destino"), false), Some(("dominios", "Indique los dominios.")));
}

#[test]
fn un_relay_va_y_vuelve_del_formulario() {
    let mut original = relay("destino");
    original.autenticar = true;
    original.usuario = "ana".to_owned();
    original.clave = "s3cr3ta".to_owned();
    original.dominios = "gmail.com".to_owned();
    original.original = "[smtp.x.com]:465".to_owned();
    original.tiene_clave = true;

    let v = valores_de_relay(&original);
    assert_eq!(v.claves().len(), campos_relay().len());
    assert_eq!((v.texto("servidor"), v.logico("autenticar"), v.texto("dominios")), ("smtp.x.com", true, "gmail.com"));
    assert_eq!(v.texto("clave"), "", "la contraseña no se muestra");

    // Sin escribir otra contraseña, sigue la que tenía.
    let mut cambiado = con(&v, "servidor", t("  smtp.y.com "));
    cambiado.poner("puerto", t("587"));
    let r = relay_de(&cambiado, &original);
    assert_eq!((r.servidor.as_str(), r.puerto.as_str(), r.clave.as_str()), ("smtp.y.com", "587", "s3cr3ta"));
    assert_eq!((r.original.as_str(), r.tiene_clave), ("[smtp.x.com]:465", true));
    let r = relay_de(&con(&v, "clave", t("nueva ")), &original);
    assert_eq!(r.clave, "nueva ", "la contraseña va tal cual se escribió");
}

#[test]
fn el_rotulo_dice_si_hay_un_secreto_guardado() {
    assert_eq!(rotulo_secreto("Contraseña", false), "Contraseña");
    assert_eq!(rotulo_secreto("Contraseña", true), "Contraseña (guardada)");
}

#[test]
fn una_nota_nombra_lo_elegido() {
    assert_eq!(marcadas_con(&["a".to_owned()], " b "), Some((vec!["a".to_owned(), "b".to_owned()], "«b» agregado y marcado.".to_owned())));
    assert_eq!(marcadas_con(&["a".to_owned()], "a").unwrap().0, ["a"]);
    assert_eq!(marcadas_con(&[], "  "), None);
}
