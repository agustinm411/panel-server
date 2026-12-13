use super::ejemplo::{estado, estado_con};
use super::estado::Estado;
use super::lectura::leer_valores;
use super::validacion::*;
use super::valores::{Relay, Valor, Valores};

fn errores_de(e: &Estado, v: &Valores) -> Vec<(String, String, Option<usize>)> {
    validar(e, v, &|_| true).into_iter().map(|x| (x.clave, x.mensaje, x.indice)).collect()
}

/// Los errores tras cambiar unos valores de los del servidor de ejemplo.
fn con(cambios: &[(&str, Valor)]) -> Vec<(String, String, Option<usize>)> {
    let e = estado();
    let mut v = leer_valores(&e);
    for (clave, valor) in cambios {
        v.poner(clave, valor.clone());
    }
    errores_de(&e, &v)
}

fn t(texto: &str) -> Valor {
    Valor::Texto(texto.to_owned())
}

fn l(lista: &[&str]) -> Valor {
    Valor::Lista(lista.iter().map(|x| x.to_string()).collect())
}

fn unico(errores: Vec<(String, String, Option<usize>)>, clave: &str, mensaje: &str) {
    assert_eq!(errores, vec![(clave.to_owned(), mensaje.to_owned(), None)]);
}

#[test]
fn lo_que_tiene_el_servidor_es_valido() {
    assert!(con(&[]).is_empty());
}

#[test]
fn nombre_y_dominio() {
    for malo in ["", "mail", "mail..com", "-mail.com", "mail.com; id", "$(id).com", "mail .com"] {
        unico(con(&[("hostname", t(malo))]), "hostname", "Escriba el nombre completo del servidor, por ejemplo mail.ejemplo.com.");
        unico(con(&[("dominio", t(malo))]), "dominio", "Escriba el dominio, por ejemplo ejemplo.com.");
    }
}

#[test]
fn destinos_y_redes() {
    assert!(con(&[("destinos", l(&["$myhostname", "otro.ejemplo.com", "mail.$mydomain"]))]).is_empty());
    unico(con(&[("destinos", l(&["a b"]))]), "destinos", "«a b» no es un destino válido.");
    unico(con(&[("destinos", l(&["$(id)"]))]), "destinos", "«$(id)» no es un destino válido.");
    unico(con(&[("redes", l(&[]))]), "redes", "Marque al menos la red de este equipo (127.0.0.0/8).");
    unico(
        con(&[("redes", l(&["127.0.0.0/8", "192.168.1.0/33"]))]),
        "redes",
        "«192.168.1.0/33» no es una red válida. Escríbala como 192.168.1.0/24 o [2001:db8::]/64.",
    );
    assert!(con(&[("redes", l(&["10.0.0.1", "[2001:db8::]/64", "192.168.1.7/24"]))]).is_empty());
    assert_eq!(con(&[("redes", l(&["127.0.0.0/8;id"]))]).len(), 1);
}

#[test]
fn tamanos() {
    unico(con(&[("tamano_mensaje", t("mucho"))]), "tamano_mensaje", "Elija un tamaño de la lista.");
    let mensaje = "El buzón tiene que admitir al menos un mensaje del tamaño máximo: si no, Postfix no entrega nada.";
    unico(con(&[("tamano_buzon", t("1048576"))]), "tamano_buzon", mensaje);
    unico(con(&[("tamano_mensaje", t("0")), ("tamano_buzon", t("1048576"))]), "tamano_buzon", mensaje);
    assert!(con(&[("tamano_mensaje", t(" 0 ")), ("tamano_buzon", t("0"))]).is_empty());
}

#[test]
fn autenticacion_y_sockets() {
    unico(
        con(&[("restricciones", l(&["permit_mynetworks"]))]),
        "restricciones",
        "Marque «Rechazar el resto de los destinos ajenos» (o aplazarlos): sin eso Postfix se niega a recibir correo, para no quedar como relay abierto.",
    );
    assert!(con(&[("restricciones", l(&["defer_unauth_destination"]))]).is_empty());
    unico(
        con(&[("smtps", Valor::Logico(true)), ("smtps_auth", Valor::Logico(true)), ("sasl_entrada", Valor::Logico(false))]),
        "sasl_entrada",
        "Para exigir autenticación en los puertos 587 o 465 hay que autenticar a los clientes con Dovecot.",
    );
    assert!(con(&[("submission", Valor::Logico(false)), ("submission_auth", Valor::Logico(true)), ("sasl_entrada", Valor::Logico(false))]).is_empty());
    unico(con(&[("socket_auth", Valor::Logico(false))]), "socket_auth", "Postfix autentica con Dovecot a través de este socket: márquelo.");
    unico(con(&[("socket_usuario", t("nadie"))]), "socket_usuario", "Elija un usuario que exista.");
    unico(con(&[("socket_grupo", t("nadie"))]), "socket_grupo", "Elija un grupo que exista.");
    unico(con(&[("mecanismos", l(&[]))]), "mecanismos", "Marque al menos un mecanismo de autenticación.");
}

#[test]
fn entrega_y_buzones() {
    let errores = con(&[("protocolos", l(&["imap"])), ("socket_lmtp", Valor::Logico(false))]);
    assert_eq!(
        errores,
        vec![
            ("protocolos".to_owned(), "Para entregar por LMTP, Dovecot tiene que tener activado el protocolo LMTP.".to_owned(), None),
            ("socket_lmtp".to_owned(), "Para entregar por LMTP hace falta el socket LMTP para Postfix.".to_owned(), None),
        ]
    );
    let e = estado_con(&[], &[("lda", "")]);
    let mut v = leer_valores(&e);
    v.poner("entrega", t("lda"));
    unico(errores_de(&e, &v), "entrega", "No se encontró el agente de entrega de Dovecot (dovecot-lda) en el servidor.");
    unico(con(&[("ubicacion", t("  "))]), "ubicacion", "Indique dónde están los buzones.");
    unico(
        con(&[("origen_usuarios", t("sql"))]),
        "origen_usuarios",
        "No existe /etc/dovecot/conf.d/auth-sql.conf.ext; esta versión de Dovecot no lo trae.",
    );
    unico(con(&[("protocolos", l(&[])), ("entrega", t("local"))]), "protocolos", "Marque al menos un protocolo.");
}

#[test]
fn saltos_de_linea_en_cualquier_campo() {
    unico(con(&[("ubicacion", t("~/Maildir\nssl = no"))]), "ubicacion", "Este campo no puede tener saltos de línea.");
    assert_eq!(con(&[("mecanismos", l(&["plain\nx = 1"]))])[0].1, "Este campo no puede tener saltos de línea.");
}

#[test]
fn certificado_con_certbot() {
    unico(con(&[("dominios_cert", t(""))]), "dominios_cert", "Indique al menos un dominio para el certificado.");
    unico(con(&[("dominios_cert", t("*.mail.ejemplo.com"))]), "dominios_cert", "«*.mail.ejemplo.com» es un comodín: solo se puede obtener con el desafío DNS.");
    unico(con(&[("email_cert", t("ana"))]), "email_cert", "Escriba una dirección de correo válida, o déjela vacía.");
    unico(con(&[("metodo_cert", t("proxy")), ("puerto_certbot", t("80"))]), "puerto_certbot", "Elija un puerto entre 1024 y 65535.");
    unico(con(&[("metodo_cert", t("proxy")), ("puerto_certbot", t("8080; id"))]), "puerto_certbot", "Elija un puerto entre 1024 y 65535.");
    unico(
        con(&[("metodo_cert", t("dns")), ("dominios_cert", t("*.otro.com, otro.com"))]),
        "obtener_cert",
        "Todavía no hay un certificado para otro.com: pulse «Obtener certificado ahora» antes de aplicar.",
    );
    // Sin TLS en ninguna parte no hace falta tener ya el certificado.
    let sin_tls = [("dominios_cert", t("otro.com")), ("tls_entrada", t("none")), ("dovecot_ssl", t("no"))];
    assert!(con(&sin_tls).is_empty());
}

#[test]
fn certificado_de_npm_y_propio() {
    unico(con(&[("metodo_cert", t("npm"))]), "cert_npm", "Elija un certificado.");
    let mut e = estado();
    e.aviso_npm = "Nginx Proxy Manager todavía no tiene certificados de Let's Encrypt.".to_owned();
    let mut v = leer_valores(&e);
    v.poner("metodo_cert", t("npm"));
    unico(errores_de(&e, &v), "cert_npm", "Nginx Proxy Manager todavía no tiene certificados de Let's Encrypt.");

    let propio = |cert: &str, clave: &str| vec![("metodo_cert", t("propio")), ("cert_propio", t(cert)), ("clave_propia", t(clave))];
    assert!(con(&propio("/etc/ssl/a.pem", "/etc/ssl/a.key")).is_empty());
    unico(con(&propio("", "/etc/ssl/a.key")), "cert_propio", "Indique el certificado y la clave: TLS está activado.");
    unico(con(&propio("/etc/ssl/a.pem", " ")), "clave_propia", "Indique el certificado y la clave: TLS está activado.");
    unico(con(&propio("a.pem", "/etc/ssl/a.key")), "cert_propio", "Escriba la ruta completa, empezando por /.");
    let e = estado();
    let mut v = leer_valores(&e);
    for (clave, valor) in propio("/etc/ssl/a.pem", "/etc/ssl/no esta.key") {
        v.poner(clave, valor);
    }
    let errores = validar(&e, &v, &|ruta| ruta == "/etc/ssl/a.pem");
    assert_eq!(errores.len(), 1);
    assert_eq!((errores[0].clave.as_str(), errores[0].mensaje.as_str()), ("clave_propia", "No existe el archivo /etc/ssl/no esta.key."));
    assert_eq!(rutas_certificado(&v), ("/etc/ssl/a.pem".to_owned(), "/etc/ssl/no esta.key".to_owned()));
}

fn relay(uso: &str, servidor: &str) -> Relay {
    let mut r = Relay::default();
    r.uso = uso.to_owned();
    r.servidor = servidor.to_owned();
    r.puerto = "587".to_owned();
    r.seguridad = "starttls".to_owned();
    r
}

fn relays(modo: &str, criterios: &[&str], lista: Vec<Relay>) -> Vec<(String, Option<usize>)> {
    con(&[("relay_modo", t(modo)), ("relay_criterios", l(criterios)), ("relays", Valor::Relays(lista))]).into_iter().map(|(_, m, i)| (m, i)).collect()
}

fn uno(errores: Vec<(String, Option<usize>)>, mensaje: &str, indice: Option<usize>) {
    assert_eq!(errores, vec![(mensaje.to_owned(), indice)]);
}

#[test]
fn relays_en_conjunto() {
    assert!(relays("directo", &[], vec![relay("x", "")]).is_empty());
    uno(relays("uno", &[], vec![]), "Agregue el relay.", None);
    assert!(relays("uno", &[], vec![relay("remitente", "smtp.x.com")]).is_empty(), "con un relay, el uso es principal");
    let dos = relays("uno", &[], vec![relay("principal", "smtp.x.com"), relay("principal", "smtp.y.com")]);
    assert_eq!(dos[0].0, "Con un solo relay la tabla tiene que tener uno: quite los demás o elija «Por varios relays».");
    assert_eq!(dos[1].0, "Solo puede haber un relay principal.");
    let respaldos = relays("varios", &["respaldo"], vec![relay("respaldo", "a.x.com"), relay("respaldo", "b.x.com")]);
    assert_eq!(respaldos[0].0, "Solo puede haber un relay de respaldo.");
    assert_eq!(respaldos[1].0, "El relay de respaldo necesita un relay principal.");
    uno(
        relays("varios", &["remitente"], vec![relay("principal", "smtp.x.com")]),
        "Eligió elegir el relay «el de ciertos remitentes», pero ningún relay es de ese tipo.",
        None,
    );
}

#[test]
fn cada_relay() {
    uno(relays("uno", &[], vec![relay("principal", "smtp x;id")]), "Escriba el nombre o la IP del relay.", Some(0));
    assert!(relays("uno", &[], vec![relay("principal", "2001:db8::1")]).is_empty());
    let mut r = relay("principal", "smtp.x.com");
    r.puerto = "58x".to_owned();
    uno(relays("uno", &[], vec![r]), "El puerto de smtp.x.com no es válido.", Some(0));
    uno(
        relays("varios", &[], vec![relay("principal", "smtp.x.com"), {
            let mut r = relay("destino", "smtp.y.com");
            r.dominios = "gmail.com".to_owned();
            r
        }]),
        "El relay smtp.y.com es para un uso que no eligió en «¿Cómo se elige el relay?».",
        Some(1),
    );
    let mut r = relay("respaldo", "smtp.y.com");
    r.seguridad = "tls".to_owned();
    uno(
        relays("varios", &["respaldo"], vec![relay("principal", "smtp.x.com"), r]),
        "El relay de respaldo no puede usar TLS implícito: Postfix no permite elegir su transporte. Use STARTTLS (puerto 587).",
        Some(1),
    );
    let mut r = relay("principal", "smtp.x.com");
    r.autenticar = true;
    let errores = relays("uno", &[], vec![r.clone()]);
    assert_eq!(errores, vec![("Escriba el usuario de smtp.x.com.".to_owned(), Some(0)), ("Escriba la contraseña de smtp.x.com.".to_owned(), Some(0))]);
    r.usuario = "ana\nx".to_owned();
    r.clave = "s3cr3ta".to_owned();
    uno(relays("uno", &[], vec![r]), "El usuario y la contraseña de smtp.x.com no pueden tener saltos de línea.", Some(0));
}

#[test]
fn la_clave_guardada_vale() {
    let e = estado_con(&[("relayhost", "[smtp.x.com]:587")], &[("postconf_n", "relayhost = [smtp.x.com]:587"), ("mapa:smtp_sasl_password_maps", "[smtp.x.com]:587 ana:s3cr3ta")]);
    let mut v = leer_valores(&e);
    assert!(errores_de(&e, &v).is_empty());
    // Aunque se le cambie el puerto, sigue valiendo la de su destino original.
    let mut r = v.relays()[0].clone();
    r.puerto = "465".to_owned();
    v.poner("relays", Valor::Relays(vec![r]));
    assert!(errores_de(&e, &v).is_empty());
}

#[test]
fn remitentes_y_dominios_de_los_relays() {
    let criterios = &["remitente", "destino"];
    let principal = || relay("principal", "smtp.x.com");
    let por = |uso: &str, aplica: &str, dominios: &str| {
        let mut r = relay(uso, "smtp.y.com");
        r.aplica = aplica.to_owned();
        r.dominios = dominios.to_owned();
        r
    };
    let caso = |a: Relay, b: Relay| relays("varios", criterios, vec![principal(), a, b]);
    assert!(caso(por("remitente", "ana@ejemplo.com, @ventas.ejemplo.com", ""), por("destino", "", "gmail.com .outlook.com")).is_empty());
    uno(caso(por("remitente", "", ""), por("destino", "", "gmail.com")), "Indique qué remitentes salen por smtp.y.com.", Some(1));
    uno(caso(por("remitente", "ana", ""), por("destino", "", "gmail.com")), "«ana» no es una dirección ni un @dominio.", Some(1));
    uno(caso(por("remitente", "@x.com", ""), por("destino", "", "")), "Indique a qué dominios va smtp.y.com.", Some(2));
    uno(caso(por("remitente", "@x.com", ""), por("destino", "", "gmail com;id")), "«com;id» no es un dominio.", Some(2));
    let repetido = relays("varios", criterios, vec![principal(), por("remitente", "@x.com", ""), por("remitente", "@x.com", ""), por("destino", "", "a.com, a.com")]);
    assert_eq!(repetido, vec![("«@x.com» está en dos relays.".to_owned(), Some(2)), ("«a.com» está en dos relays.".to_owned(), Some(3))]);
}

#[test]
fn texto_de_los_errores() {
    let errores = vec![
        ErrorCampo { clave: "hostname".to_owned(), mensaje: "Uno.".to_owned(), indice: None },
        ErrorCampo { clave: "relays".to_owned(), mensaje: "Dos.".to_owned(), indice: Some(0) },
        ErrorCampo { clave: "relays".to_owned(), mensaje: "Tres.".to_owned(), indice: Some(1) },
    ];
    let lista = vec![relay("principal", "smtp.x.com"), relay("respaldo", "")];
    assert_eq!(texto_errores(&errores, &lista), "Hay que corregir lo siguiente:\n\n• Uno.\n• Relay smtp.x.com: Dos.\n• Relay 2: Tres.");
}

#[test]
fn patrones() {
    assert!(nombre_valido("a.b-c.com") && nombre_valido("localhost") && !nombre_valido("a_b.com") && !nombre_valido(""));
    assert!(variable_valida("$mydomain") && variable_valida("mail.$mydomain") && variable_valida("$my_host.lan"));
    assert!(!variable_valida("mydomain") && !variable_valida("$") && !variable_valida("$a$b") && !variable_valida("$a b"));
    assert!(direccion_valida("ana@ejemplo.com") && direccion_valida("@ejemplo.com") && direccion_valida("a'b@x.io"));
    assert!(!direccion_valida("ana@ejemplo") && !direccion_valida("a,b@x.com") && !direccion_valida("a@b@x.com") && !direccion_valida("ana@x.c0m"));
    assert!(red_valida("[::1]/128") && red_valida("10.0.0.0/8") && !red_valida("10.0.0.0/x") && !red_valida("red"));
}
