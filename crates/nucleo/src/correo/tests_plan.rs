use super::certificados::{CRON, HOOK_RENOVACION, TEXTO_HOOK, VIGIA};
use super::ejemplo::{BASE, estado, estado_con, salida};
use super::estado::{EnContenedor, Estado};
use super::formatos::valor;
use super::lectura::leer_valores;
use super::plan::*;
use super::valores::{Relay, Valor, Valores};

fn t(texto: &str) -> Valor {
    Valor::Texto(texto.to_owned())
}

fn l(lista: &[&str]) -> Valor {
    Valor::Lista(lista.iter().map(|x| x.to_string()).collect())
}

const SI: Valor = Valor::Logico(true);
const NO: Valor = Valor::Logico(false);

fn nuevos(e: &Estado, cambios: &[(&str, Valor)]) -> Valores {
    let mut v = leer_valores(e);
    for (clave, valor) in cambios {
        v.poner(clave, valor.clone());
    }
    v
}

fn plan_de(e: &Estado, cambios: &[(&str, Valor)]) -> Plan {
    planificar(e, &leer_valores(e), &nuevos(e, cambios))
}

fn pares(lista: &[(&str, &str)]) -> Vec<(String, String)> {
    lista.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn maestro(plan: &Plan) -> Vec<(&str, Vec<&str>)> {
    plan.master.iter().map(|(d, a)| (d.as_str(), a.iter().map(String::as_str).collect())).collect()
}

fn archivo<'a>(plan: &'a Plan, ruta: &str) -> &'a Archivo {
    plan.archivos.iter().find(|a| a.ruta == ruta).unwrap_or_else(|| panic!("no se escribe {ruta}: {:?}", plan.archivos.iter().map(|a| &a.ruta).collect::<Vec<_>>()))
}

fn rutas(plan: &Plan) -> Vec<&str> {
    plan.archivos.iter().map(|a| a.ruta.as_str()).collect()
}

#[test]
fn sin_cambios_no_hay_plan() {
    let e = estado();
    assert!(plan_de(&e, &[]).vacio());
    let al_reves = plan_de(&e, &[("redes", l(&["[::1]/128", "127.0.0.0/8"])), ("mecanismos", l(&["login", "plain"])), ("protocolos", l(&["lmtp", "imap"]))]);
    assert!(al_reves.vacio(), "el orden de las casillas no es un cambio");
}

#[test]
fn parametros_generales() {
    let plan = plan_de(
        &estado(),
        &[
            ("hostname", t(" mx.ejemplo.com ")),
            ("interfaces", t("loopback-only")),
            ("destinos", l(&["$myhostname", "ejemplo.com"])),
            ("redes", l(&["127.0.0.0/8", "[::1]/128", "192.168.1.0/24"])),
            ("tls_solo_auth", NO),
            ("tls_salida", t("encrypt")),
        ],
    );
    assert_eq!(
        plan.postconf,
        pares(&[
            ("myhostname", "mx.ejemplo.com"),
            ("inet_interfaces", "loopback-only"),
            ("smtp_tls_security_level", "encrypt"),
            ("mydestination", "$myhostname, ejemplo.com"),
            ("mynetworks", "127.0.0.0/8, [::1]/128, 192.168.1.0/24"),
            ("smtpd_tls_auth_only", "no"),
        ])
    );
    assert!(plan.reiniciar_postfix && plan.master.is_empty() && plan.archivos.is_empty());
    assert!(!plan_de(&estado(), &[("dominio", t("otro.com"))]).reiniciar_postfix);
}

#[test]
fn version_minima_de_tls() {
    let plan = plan_de(&estado(), &[("tls_minimo", t("TLSv1.3"))]);
    assert_eq!(plan.postconf, pares(&[("smtpd_tls_mandatory_protocols", ">=TLSv1.3"), ("smtpd_tls_protocols", ">=TLSv1.3")]));
    let ssl = archivo(&plan, "/etc/dovecot/conf.d/10-ssl.conf");
    assert!(ssl.despues.ends_with("#ssl_min_protocol = TLSv1.2\nssl_min_protocol = TLSv1.3\n"), "{}", ssl.despues);
    let viejo = estado_con(&[("mail_version", "3.4.13")], &[]);
    let plan = plan_de(&viejo, &[("tls_minimo", t("TLSv1.3"))]);
    assert_eq!(valor(&plan.postconf, "smtpd_tls_protocols"), Some("!SSLv2, !SSLv3, !TLSv1, !TLSv1.1, !TLSv1.2"));
}

const CON_SUBMISSION: &[(&str, &str)] = &[
    ("master_m", "smtp inet n - y - - smtpd\nsubmission inet n - y - - smtpd\nsmtp unix - - y - - smtp\n"),
    (
        "master_p",
        "submission/inet/syslog_name = postfix/submission\nsubmission/inet/smtpd_tls_security_level = encrypt\nsubmission/inet/smtpd_sasl_auth_enable = yes\nsubmission/inet/smtpd_client_restrictions = permit_sasl_authenticated,reject\nsubmission/inet/smtpd_relay_restrictions = permit_sasl_authenticated,reject",
    ),
];

#[test]
fn servicios_de_master_cf() {
    let plan = plan_de(&estado(), &[("submission", SI), ("submission_tls", SI), ("submission_auth", SI), ("smtps", SI)]);
    assert_eq!(
        maestro(&plan),
        vec![
            ("Activar el servicio submission", vec!["-M", "submission/inet=submission inet n - y - - smtpd"]),
            ("submission: -o syslog_name=postfix/submission", vec!["-P", "submission/inet/syslog_name=postfix/submission"]),
            ("submission: -o smtpd_tls_security_level=encrypt", vec!["-P", "submission/inet/smtpd_tls_security_level=encrypt"]),
            ("submission: -o smtpd_sasl_auth_enable=yes", vec!["-P", "submission/inet/smtpd_sasl_auth_enable=yes"]),
            (
                "submission: -o smtpd_client_restrictions=permit_sasl_authenticated,reject",
                vec!["-P", "submission/inet/smtpd_client_restrictions=permit_sasl_authenticated,reject"]
            ),
            (
                "submission: -o smtpd_relay_restrictions=permit_sasl_authenticated,reject",
                vec!["-P", "submission/inet/smtpd_relay_restrictions=permit_sasl_authenticated,reject"]
            ),
            ("Activar el servicio smtps", vec!["-M", "smtps/inet=smtps inet n - y - - smtpd"]),
            ("smtps: -o syslog_name=postfix/smtps", vec!["-P", "smtps/inet/syslog_name=postfix/smtps"]),
            ("smtps: -o smtpd_tls_wrappermode=yes", vec!["-P", "smtps/inet/smtpd_tls_wrappermode=yes"]),
        ]
    );
    let e = estado_con(&[], CON_SUBMISSION);
    assert_eq!(
        maestro(&plan_de(&e, &[("submission_tls", NO), ("submission_auth", NO)])),
        vec![
            ("submission: quitar -o smtpd_tls_security_level", vec!["-PX", "submission/inet/smtpd_tls_security_level"]),
            ("submission: quitar -o smtpd_sasl_auth_enable", vec!["-PX", "submission/inet/smtpd_sasl_auth_enable"]),
            ("submission: quitar -o smtpd_client_restrictions", vec!["-PX", "submission/inet/smtpd_client_restrictions"]),
            ("submission: quitar -o smtpd_relay_restrictions", vec!["-PX", "submission/inet/smtpd_relay_restrictions"]),
        ]
    );
    assert_eq!(
        maestro(&plan_de(&e, &[("submission", NO)])),
        vec![("Desactivar el servicio submission (se comenta en master.cf)", vec!["-M#", "submission/inet"])]
    );
}

#[test]
fn dovecot_se_cambia_donde_ya_esta() {
    let plan = plan_de(&estado(), &[("mecanismos", l(&["plain"])), ("sin_cifrar", NO), ("formato_usuario", t("%Ln"))]);
    assert_eq!(rutas(&plan), ["/etc/dovecot/conf.d/10-auth.conf"]);
    let auth = &plan.archivos[0];
    assert_eq!(
        auth.despues,
        "#disable_plaintext_auth = yes\ndisable_plaintext_auth = no\nauth_mechanisms = plain\n!include auth-system.conf.ext\n#!include auth-passwdfile.conf.ext\n\nauth_username_format = %Ln\n"
    );
    assert!(auth.antes.as_deref().unwrap().contains("auth_mechanisms = plain login"));
    assert!(!auth.secreto && !auth.nuevo());

    // Asignado en dos archivos: se cambia en los dos.
    let e = estado_con(&[], &[("dv:/etc/dovecot/dovecot.conf", "ssl = required\n!include conf.d/*.conf")]);
    let plan = plan_de(&e, &[("dovecot_ssl", t("yes"))]);
    assert_eq!(rutas(&plan), ["/etc/dovecot/dovecot.conf", "/etc/dovecot/conf.d/10-ssl.conf"]);
    assert!(plan.archivos.iter().all(|a| a.despues.contains("ssl = yes\n") && !a.despues.contains("ssl = required")));
}

#[test]
fn los_protocolos_van_al_final() {
    let e = estado_con(&[], &[("dv:/etc/dovecot/dovecot.conf", "protocols = imap lmtp\n!include conf.d/*.conf")]);
    let plan = plan_de(&e, &[("protocolos", l(&["imap", "pop3", "lmtp"]))]);
    assert_eq!(archivo(&plan, "/etc/dovecot/dovecot.conf").despues, "#protocols = imap lmtp\n!include conf.d/*.conf\nprotocols = imap pop3 lmtp\n");
    // Ya puesto al final: se cambia en su lugar.
    let e = estado_con(&[], &[("dv:/etc/dovecot/dovecot.conf", "!include conf.d/*.conf\nprotocols = imap lmtp")]);
    let plan = plan_de(&e, &[("protocolos", l(&["imap", "pop3", "lmtp"]))]);
    assert_eq!(archivo(&plan, "/etc/dovecot/dovecot.conf").despues, "!include conf.d/*.conf\nprotocols = imap pop3 lmtp\n");
    let plan = plan_de(&estado(), &[("escuchar", t("127.0.0.1, ::1"))]);
    assert!(archivo(&plan, "/etc/dovecot/dovecot.conf").despues.contains("#listen = *, ::\nlisten = 127.0.0.1, ::1\n"));
}

#[test]
fn origen_de_los_usuarios() {
    let plan = plan_de(&estado(), &[("origen_usuarios", t("archivo"))]);
    let auth = archivo(&plan, "/etc/dovecot/conf.d/10-auth.conf");
    assert!(auth.despues.contains("\n#!include auth-system.conf.ext\n!include auth-passwdfile.conf.ext\n"));
    assert_eq!(
        plan.extras,
        pares(&[(
            "Crear /etc/dovecot/users vacío (root:dovecot, 640) para las cuentas de Dovecot",
            "touch /etc/dovecot/users && chown root:dovecot /etc/dovecot/users && chmod 640 /etc/dovecot/users"
        )])
    );
    let e = estado_con(&[], &[("usuarios_dovecot", "si")]);
    assert!(plan_de(&e, &[("origen_usuarios", t("archivo"))]).extras.is_empty());
    assert!(plan_de(&estado(), &[("origen_usuarios", t("sql"))]).vacio());
}

#[test]
fn buzones_y_entrega() {
    let plan = plan_de(&estado(), &[("formato", t("mdbox")), ("ubicacion", t(" ~/mdbox ")), ("entrega", t("lda"))]);
    assert!(archivo(&plan, "/etc/dovecot/conf.d/10-mail.conf").despues.starts_with("mail_location = mdbox:~/mdbox\n"));
    assert_eq!(plan.postconf, pares(&[("mailbox_command", "/usr/lib/dovecot/dovecot-lda -f \"$SENDER\" -a \"$RECIPIENT\""), ("mailbox_transport", "")]));
    assert_eq!(
        plan.avisos,
        ["Cambiar el formato de los buzones no convierte el correo que ya hay: los mensajes existentes dejan de verse hasta migrarlos (por ejemplo con dsync)."]
    );
    let plan = plan_de(&estado(), &[("entrega", t("local"))]);
    assert_eq!(plan.postconf, pares(&[("mailbox_transport", ""), ("home_mailbox", "Maildir/")]));
    assert!(plan.avisos.is_empty());
}

#[test]
fn buzones_en_dovecot_2_4() {
    let e = estado_con(&[], &[("dovecot_version", "2.4.1"), ("doveconf", "mail_driver = maildir\nmail_path = ~/Maildir\nmail_inbox_path = /var/mail/x\nauth_allow_cleartext = no\nlisten = * ::\nssl = yes\nprotocols {\n  imap = yes\n  lmtp = yes\n}"), ("dv:/etc/dovecot/conf.d/10-mail.conf", "mail_driver = maildir\nmail_path = ~/Maildir\nmail_inbox_path = /var/mail/x")]);
    let plan = plan_de(&e, &[("formato", t("mbox")), ("ubicacion", t("~/mail")), ("sin_cifrar", NO), ("escuchar", t("127.0.0.1, ::1"))]);
    assert_eq!(archivo(&plan, "/etc/dovecot/conf.d/10-mail.conf").despues, "mail_driver = mbox\nmail_path = ~/mail\n#mail_inbox_path = /var/mail/x\n");
    assert!(archivo(&plan, "/etc/dovecot/conf.d/10-auth.conf").despues.contains("auth_allow_cleartext = yes\n"));
    assert!(archivo(&plan, "/etc/dovecot/dovecot.conf").despues.contains("listen = 127.0.0.1 ::1\n"));
    let plan = plan_de(&e, &[("ubicacion", t("~/Maildir:INBOX=/var/mail/%{user}"))]);
    assert!(archivo(&plan, "/etc/dovecot/conf.d/10-mail.conf").despues.ends_with("mail_inbox_path = /var/mail/%{user}\n"));
}

#[test]
fn sockets_para_postfix() {
    let plan = plan_de(&estado(), &[("socket_lmtp", NO), ("socket_usuario", t("vmail"))]);
    let maestro = archivo(&plan, "/etc/dovecot/conf.d/10-master.conf");
    assert!(maestro.despues.ends_with(
        "}\n\n# --- Panel de Administración: sockets para Postfix (no editar a mano) ---\nservice auth {\n  unix_listener /var/spool/postfix/private/auth {\n    mode = 0660\n    user = vmail\n    group = postfix\n  }\n}\n# --- Fin: sockets para Postfix ---\n"
    ));
    assert!(plan.avisos.is_empty());
    let plan = plan_de(&estado(), &[("socket_lmtp", NO), ("socket_auth", NO)]);
    assert!(archivo(&plan, "/etc/dovecot/conf.d/10-master.conf").despues.ends_with("  }\n}\n"), "el bloque se quita con su línea en blanco");

    // Un socket puesto a mano, fuera del bloque del panel, no se toca.
    let e = estado_con(&[], &[("dv:/etc/dovecot/conf.d/10-master.conf", "service auth {\n  unix_listener /var/spool/postfix/private/auth {\n  }\n}")]);
    let plan = plan_de(&e, &[("socket_auth", NO)]);
    assert_eq!(
        plan.avisos,
        ["El socket /var/spool/postfix/private/auth está configurado a mano en los archivos de Dovecot, fuera del bloque del panel: quítelo usted si ya no lo quiere."]
    );
}

fn relay(uso: &str, servidor: &str, puerto: &str, seguridad: &str) -> Relay {
    let mut r = Relay::default();
    r.uso = uso.to_owned();
    r.servidor = servidor.to_owned();
    r.puerto = puerto.to_owned();
    r.seguridad = seguridad.to_owned();
    r
}

fn con_clave(mut r: Relay, usuario: &str, clave: &str) -> Relay {
    r.autenticar = true;
    r.usuario = usuario.to_owned();
    r.clave = clave.to_owned();
    r
}

const ENCABEZADO: &str = "# Generado por el Panel de Administración (relays de salida).\n# Después de editarlo a mano: postmap ";

#[test]
fn un_relay_con_contrasena() {
    let e = estado();
    let r = con_clave(relay("principal", " smtp.x.com ", "587", "starttls"), "ana", "s3cr3ta");
    let plan = plan_de(&e, &[("relay_modo", t("uno")), ("relays", Valor::Relays(vec![r]))]);
    assert_eq!(
        plan.postconf,
        pares(&[
            ("relayhost", "[smtp.x.com]:587"),
            ("smtp_tls_policy_maps", "hash:/etc/postfix/tls_policy"),
            ("smtp_sasl_password_maps", "hash:/etc/postfix/sasl_passwd"),
            ("smtp_sasl_auth_enable", "yes"),
            ("smtp_sasl_security_options", "noanonymous"),
            ("smtp_sasl_tls_security_options", "noanonymous"),
        ])
    );
    assert_eq!(rutas(&plan), ["/etc/postfix/tls_policy", "/etc/postfix/sasl_passwd"]);
    let politica = &plan.archivos[0];
    assert_eq!(politica.despues, format!("{ENCABEZADO}/etc/postfix/tls_policy\n[smtp.x.com]:587 encrypt\n"));
    assert_eq!((politica.modo, politica.secreto, politica.nuevo()), (Some("644"), false, true));
    let sasl = &plan.archivos[1];
    assert_eq!(sasl.despues, format!("{ENCABEZADO}/etc/postfix/sasl_passwd\n[smtp.x.com]:587 ana:s3cr3ta\n"));
    assert_eq!((sasl.modo, sasl.secreto), (Some("600"), true));
    assert_eq!(plan.postmap.iter().map(String::as_str).collect::<Vec<_>>(), ["/etc/postfix/sasl_passwd", "/etc/postfix/tls_policy"]);

    let (partes, _) = vista_previa(&e, &plan);
    let vista = texto_vista(&partes);
    assert!(!vista.contains("s3cr3ta"), "{vista}");
    assert!(vista.contains("=== /etc/postfix/sasl_passwd ===\nSe reescribe con 1 entrada(s). No se muestra porque tiene contraseñas.\n(se regenera la tabla con postmap)"));
    assert!(!format!("{plan:?}").contains("s3cr3ta"));
}

type Cambios = &'static [(&'static str, &'static str)];

const CON_RELAY: (Cambios, Cambios) = (
    &[("relayhost", "[smtp.x.com]:587"), ("smtp_sasl_password_maps", "hash:/etc/postfix/sasl_passwd"), ("smtp_sasl_auth_enable", "yes"), ("smtp_tls_policy_maps", "hash:/etc/postfix/tls_policy"), ("transport_maps", "hash:/etc/postfix/transport")],
    &[
        ("postconf_n", "relayhost = [smtp.x.com]:587"),
        ("mapa:smtp_sasl_password_maps", "# mío\n[otro.com]:25 x:y\n[smtp.x.com]:587 ana:s3cr3ta"),
        ("mapa:smtp_tls_policy_maps", "[smtp.x.com]:587 encrypt\nejemplo.org may"),
        ("mapa:transport_maps", "local.lan local:"),
    ],
);

#[test]
fn se_conserva_lo_ajeno_y_la_contrasena_anterior() {
    let e = estado_con(CON_RELAY.0, CON_RELAY.1);
    assert!(plan_de(&e, &[]).vacio());
    let mut r = leer_valores(&e).relays()[0].clone();
    r.puerto = "2525".to_owned();
    let plan = plan_de(&e, &[("relays", Valor::Relays(vec![r]))]);
    assert_eq!(plan.postconf, pares(&[("relayhost", "[smtp.x.com]:2525"), ("smtp_sasl_security_options", "noanonymous"), ("smtp_sasl_tls_security_options", "noanonymous")]));
    assert_eq!(archivo(&plan, "/etc/postfix/sasl_passwd").despues, format!("{ENCABEZADO}/etc/postfix/sasl_passwd\n[otro.com]:25 x:y\n[smtp.x.com]:2525 ana:s3cr3ta\n"));
    assert_eq!(archivo(&plan, "/etc/postfix/tls_policy").despues, format!("{ENCABEZADO}/etc/postfix/tls_policy\nejemplo.org may\n[smtp.x.com]:2525 encrypt\n"));
    assert!(!rutas(&plan).contains(&"/etc/postfix/transport"), "la tabla de transportes no cambia");
    assert!(!archivo(&plan, "/etc/postfix/sasl_passwd").nuevo());
}

#[test]
fn volver_a_salir_directo() {
    let e = estado_con(CON_RELAY.0, &[CON_RELAY.1[0], ("mapa:smtp_sasl_password_maps", "[smtp.x.com]:587 ana:s3cr3ta"), ("mapa:smtp_tls_policy_maps", "[smtp.x.com]:587 encrypt")]);
    let plan = plan_de(&e, &[("relay_modo", t("directo"))]);
    assert_eq!(plan.postconf, pares(&[("relayhost", ""), ("transport_maps", ""), ("smtp_tls_policy_maps", ""), ("smtp_sasl_password_maps", ""), ("smtp_sasl_auth_enable", "no")]));
    assert_eq!(archivo(&plan, "/etc/postfix/sasl_passwd").despues, format!("{ENCABEZADO}/etc/postfix/sasl_passwd\n"));
    assert_eq!(plan.postmap.len(), 2);
}

#[test]
fn varios_relays_con_tls_implicito() {
    let e = estado();
    let mut por_remitente = con_clave(relay("remitente", "smtp.y.com", "587", "starttls"), "ventas", "otra");
    por_remitente.aplica = "ana@ejemplo.com, @ventas.ejemplo.com".to_owned();
    let mut por_destino = relay("destino", "smtp.z.com", "25", "ninguna");
    por_destino.dominios = "gmail.com".to_owned();
    let lista = vec![relay("principal", "smtp.x.com", "465", "tls"), por_remitente, por_destino, relay("respaldo", "respaldo.x.com", "587", "starttls")];
    let plan = plan_de(&e, &[("relay_modo", t("varios")), ("relay_criterios", l(&["remitente", "destino", "respaldo"])), ("relays", Valor::Relays(lista))]);
    assert_eq!(
        plan.postconf,
        pares(&[
            ("default_transport", "panel-smtps:[smtp.x.com]:465"),
            ("smtp_fallback_relay", "[respaldo.x.com]:587"),
            ("sender_dependent_default_transport_maps", "hash:/etc/postfix/sender_relay"),
            ("transport_maps", "hash:/etc/postfix/transport"),
            ("smtp_tls_policy_maps", "hash:/etc/postfix/tls_policy"),
            ("smtp_sasl_password_maps", "hash:/etc/postfix/sasl_passwd"),
            ("smtp_sasl_auth_enable", "yes"),
            ("smtp_sasl_security_options", "noanonymous"),
            ("smtp_sasl_tls_security_options", "noanonymous"),
            ("smtp_sender_dependent_authentication", "yes"),
        ])
    );
    assert_eq!(
        archivo(&plan, "/etc/postfix/sender_relay").despues,
        format!("{ENCABEZADO}/etc/postfix/sender_relay\nana@ejemplo.com smtp:[smtp.y.com]:587\n@ventas.ejemplo.com smtp:[smtp.y.com]:587\n")
    );
    assert_eq!(archivo(&plan, "/etc/postfix/transport").despues, format!("{ENCABEZADO}/etc/postfix/transport\ngmail.com smtp:[smtp.z.com]:25\n"));
    assert_eq!(
        archivo(&plan, "/etc/postfix/tls_policy").despues,
        format!("{ENCABEZADO}/etc/postfix/tls_policy\n[smtp.x.com]:465 encrypt\n[smtp.y.com]:587 encrypt\n[smtp.z.com]:25 none\n[respaldo.x.com]:587 encrypt\n")
    );
    assert_eq!(
        archivo(&plan, "/etc/postfix/sasl_passwd").despues,
        format!("{ENCABEZADO}/etc/postfix/sasl_passwd\n[smtp.y.com]:587 ventas:otra\nana@ejemplo.com ventas:otra\n@ventas.ejemplo.com ventas:otra\n")
    );
    assert_eq!(
        maestro(&plan),
        vec![
            ("Crear el transporte panel-smtps para los relays con TLS implícito", vec!["-M", "panel-smtps/unix=panel-smtps unix - - y - - smtp"]),
            ("panel-smtps: -o smtp_tls_wrappermode=yes", vec!["-P", "panel-smtps/unix/smtp_tls_wrappermode=yes"]),
            ("panel-smtps: -o smtp_tls_security_level=encrypt", vec!["-P", "panel-smtps/unix/smtp_tls_security_level=encrypt"]),
        ]
    );
}

#[test]
fn se_quita_el_transporte_de_tls_implicito() {
    let e = estado_con(
        &[("default_transport", "panel-smtps:[smtp.x.com]:465")],
        &[("postconf_n", "default_transport = panel-smtps:[smtp.x.com]:465"), ("master_m", "smtp inet n - y - - smtpd\nsmtp unix - - y - - smtp\npanel-smtps unix - - y - - smtp\n")],
    );
    let mut r = leer_valores(&e).relays()[0].clone();
    assert_eq!(r.seguridad, "tls");
    r.seguridad = "starttls".to_owned();
    r.puerto = "587".to_owned();
    let plan = plan_de(&e, &[("relays", Valor::Relays(vec![r]))]);
    assert_eq!(valor(&plan.postconf, "relayhost"), Some("[smtp.x.com]:587"));
    assert_eq!(valor(&plan.postconf, "default_transport"), Some("smtp"));
    assert_eq!(maestro(&plan), vec![("Quitar el transporte panel-smtps", vec!["-MX", "panel-smtps/unix"])]);
}

#[test]
fn certificado_propio() {
    let plan = plan_de(&estado(), &[("metodo_cert", t("propio")), ("cert_propio", t("/etc/ssl/mio.pem")), ("clave_propia", t("/etc/ssl/mio.key"))]);
    assert_eq!(plan.postconf, pares(&[("smtpd_tls_cert_file", "/etc/ssl/mio.pem"), ("smtpd_tls_key_file", "/etc/ssl/mio.key")]));
    let ssl = archivo(&plan, "/etc/dovecot/conf.d/10-ssl.conf");
    assert!(ssl.despues.contains("ssl_cert = </etc/ssl/mio.pem\nssl_key = </etc/ssl/mio.key\n"));
    assert!(plan.borrar.is_empty());
    let e = estado_con(&[], &[("panel_cron", "17 3,15 * * * root certbot renew -q # panel-correo")]);
    assert_eq!(plan_de(&e, &[("metodo_cert", t("propio"))]).borrar, [CRON]);

    let e = estado_con(&[], &[("dovecot_version", "2.4.0"), ("doveconf", "ssl = required\nssl_server {\n  cert_file = /viejo.pem\n  key_file = /viejo.key\n}"), ("dv:/etc/dovecot/conf.d/10-ssl.conf", "ssl_server_cert_file = /viejo.pem\nssl_server_key_file = /viejo.key")]);
    let plan = plan_de(&e, &[]);
    assert_eq!(
        archivo(&plan, "/etc/dovecot/conf.d/10-ssl.conf").despues,
        "ssl_server_cert_file = /etc/letsencrypt/live/mail.ejemplo.com/fullchain.pem\nssl_server_key_file = /etc/letsencrypt/live/mail.ejemplo.com/privkey.pem\n"
    );
}

#[test]
fn renovacion_con_certbot() {
    let e = estado_con(&[], &[("panel", ""), ("renovacion_auto", "")]);
    let plan = plan_de(&e, &[]);
    assert_eq!(rutas(&plan), [HOOK_RENOVACION, CRON]);
    let hook = &plan.archivos[0];
    assert_eq!((hook.despues.as_str(), hook.modo, hook.nuevo()), (TEXTO_HOOK, Some("755"), true));
    assert_eq!(
        plan.archivos[1].despues,
        "# Instalado por el Panel de Administración (correo).\nSHELL=/bin/sh\nPATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\n17 3,15 * * * root certbot renew -q # panel-correo\n"
    );
    assert_eq!(plan.archivos[1].modo, Some("644"));
    let e = estado_con(&[], &[("renovacion_auto", ""), ("cron_d", "")]);
    let plan = plan_de(&e, &[]);
    assert!(plan.archivos.is_empty());
    assert_eq!(plan.avisos, ["El servidor no tiene cron (/etc/cron.d): instale el paquete cron para que la renovación funcione."]);
}

#[test]
fn certificado_de_npm() {
    let mut e = estado();
    e.certs_npm = vec![super::certificados::Certificado { carpeta: "/srv/npm/live/npm-1".to_owned(), dominios: Vec::new(), vence: String::new() }];
    let plan = plan_de(&e, &[("metodo_cert", t("npm")), ("cert_npm", t("/srv/npm/live/npm-1/fullchain.pem"))]);
    assert_eq!(plan.postconf, pares(&[("smtpd_tls_cert_file", "/srv/npm/live/npm-1/fullchain.pem"), ("smtpd_tls_key_file", "/srv/npm/live/npm-1/privkey.pem")]));
    let vigia = archivo(&plan, VIGIA);
    assert!(vigia.despues.contains("cert='/srv/npm/live/npm-1/fullchain.pem'") && vigia.modo == Some("755"));
    assert!(archivo(&plan, CRON).despues.ends_with("*/30 * * * * root /usr/local/sbin/panel-correo-certificado # panel-correo\n"));
}

#[test]
fn en_un_contenedor_el_cron_va_en_el_servidor() {
    let dentro = |salida: &str| Estado::leer(salida, Some(EnContenedor { id: "abc".into(), nombre: "mi correo".into(), docker: "/usr/bin/docker".into(), sudo: true }));
    let e = dentro(BASE);
    assert!(plan_de(&e, &[]).vacio(), "ya está el hook y nada cambió");
    let e = dentro(&salida(&[("panel", ""), ("renovacion_auto", "")]));
    let plan = plan_de(&e, &[]);
    assert_eq!(rutas(&plan), [HOOK_RENOVACION], "el cron no va dentro del contenedor");
    assert_eq!(plan.cron_servidor, Some(vec![(TareaCron::Renovar, "/usr/bin/docker exec 'mi correo' certbot renew -q".to_owned())]));
    let plan = plan_de(&dentro(BASE), &[("metodo_cert", t("propio"))]);
    assert_eq!(plan.cron_servidor, Some(Vec::new()));
    let (partes, _) = vista_previa(&e, &plan);
    assert_eq!(partes.last().unwrap(), &Parte { archivo: "Cron del servidor (fuera del contenedor)".to_owned(), texto: "Se quitan las tareas del panel.".to_owned() });
}

#[test]
fn vista_previa_de_los_cambios() {
    let e = estado_con(&[], &[("panel_cron", "x # panel-correo")]);
    let plan = plan_de(
        &e,
        &[("hostname", t("mx.ejemplo.com")), ("interfaces", t("loopback-only")), ("entrega", t("local")), ("submission", SI), ("mecanismos", l(&["plain"])), ("origen_usuarios", t("archivo")), ("metodo_cert", t("propio"))],
    );
    let (partes, avisos) = vista_previa(&e, &plan);
    let archivos: Vec<&str> = partes.iter().map(|p| p.archivo.as_str()).collect();
    assert_eq!(archivos, ["/etc/postfix/main.cf", "/etc/postfix/master.cf", "/etc/dovecot/conf.d/10-auth.conf", "/etc/cron.d/panel-correo", "Otros pasos"]);
    assert_eq!(
        partes[0].texto,
        "myhostname = mx.ejemplo.com\n    antes: mail.ejemplo.com\ninet_interfaces = loopback-only\n    antes: all\nmailbox_transport = (vacío)\n    antes: lmtp:unix:private/dovecot-lmtp\nhome_mailbox = Maildir/\n    antes: (vacío)"
    );
    assert!(partes[1].texto.starts_with("Activar el servicio submission\nsubmission: -o syslog_name=postfix/submission"));
    assert_eq!(
        partes[2].texto,
        "--- /etc/dovecot/conf.d/10-auth.conf (actual)\n+++ /etc/dovecot/conf.d/10-auth.conf (nuevo)\n@@ -1,4 +1,4 @@\n #disable_plaintext_auth = yes\n-auth_mechanisms = plain login\n-!include auth-system.conf.ext\n-#!include auth-passwdfile.conf.ext\n+auth_mechanisms = plain\n+#!include auth-system.conf.ext\n+!include auth-passwdfile.conf.ext\n"
    );
    assert_eq!(partes[3].texto, "Se borra.");
    assert_eq!(partes[4].texto, "Crear /etc/dovecot/users vacío (root:dovecot, 640) para las cuentas de Dovecot");
    assert_eq!(avisos, ["Postfix se reinicia (no solo se recarga): cambian las interfaces o los protocolos de red."]);
    assert_eq!(texto_vista(&partes[3..]), "=== /etc/cron.d/panel-correo ===\nSe borra.\n\n=== Otros pasos ===\nCrear /etc/dovecot/users vacío (root:dovecot, 640) para las cuentas de Dovecot");

    let sin_hook = estado_con(&[], &[("panel", "")]);
    let (partes, _) = vista_previa(&sin_hook, &plan_de(&sin_hook, &[]));
    assert_eq!(partes[0].texto, format!("Archivo nuevo:\n\n{TEXTO_HOOK}"));
}

#[test]
fn crear_un_archivo_sin_que_nadie_lo_lea() {
    assert_eq!(
        cmd_crear_archivo("/etc/letsencrypt/mi carpeta/x.ini", "600"),
        "umask 077 && mkdir -p '/etc/letsencrypt/mi carpeta' && cat > '/etc/letsencrypt/mi carpeta/x.ini' && chmod 600 '/etc/letsencrypt/mi carpeta/x.ini'"
    );
}

fn certbot_de(e: &Estado, cambios: &[(&str, Valor)]) -> Result<Certbot, String> {
    preparar_certificado(e, &nuevos(e, cambios))
}

#[test]
fn obtener_el_certificado_por_http() {
    let certbot = certbot_de(&estado(), &[("email_cert", t(" ana@ejemplo.com "))]).unwrap();
    assert!(certbot.orden.starts_with("certbot certonly --non-interactive") && certbot.orden.contains("-m ana@ejemplo.com --standalone"));
    assert!(certbot.archivos.is_empty(), "el hook ya está");
    let sin_hook = estado_con(&[], &[("panel", "")]);
    let certbot = certbot_de(&sin_hook, &[("metodo_cert", t("proxy")), ("puerto_certbot", t(" 8888 "))]).unwrap();
    assert!(certbot.orden.contains("--http-01-port 8888 -d mail.ejemplo.com"));
    assert_eq!(certbot.archivos.len(), 1);
    assert_eq!((certbot.archivos[0].ruta.as_str(), certbot.archivos[0].modo), (HOOK_RENOVACION, "755"));
}

#[test]
fn lo_que_impide_pedir_el_certificado() {
    let error = |e: &Estado, cambios: &[(&str, Valor)]| certbot_de(e, cambios).unwrap_err();
    let e = estado();
    assert_eq!(error(&e, &[("metodo_cert", t("propio"))]), "Este método no obtiene certificados con certbot.");
    assert_eq!(error(&estado_con(&[], &[("certbot", "")]), &[]), "certbot no está instalado. Instálelo desde el Administrador de programas (paquete certbot).");
    assert_eq!(error(&e, &[("dominios_cert", t("mail"))]), "«mail» no es un nombre de dominio válido.");
    assert_eq!(error(&e, &[("email_cert", t("ana"))]), "La dirección para los avisos no es válida.");
    assert_eq!(error(&e, &[("metodo_cert", t("proxy")), ("puerto_certbot", t("80"))]), "Elija un puerto entre 1024 y 65535 para certbot.");
    let dns = |proveedor: &str| vec![("metodo_cert", t("dns")), ("proveedor_dns", t(proveedor))];
    assert_eq!(error(&e, &dns("otro")), "Elija el proveedor de DNS.");
    assert_eq!(error(&e, &dns("ovh")), "Falta el complemento dns-ovh de certbot. Instálelo desde el Administrador de programas (paquete python3-certbot-dns-ovh).");
    let con_ovh = estado_con(&[], &[("complementos", "dns-ovh")]);
    assert_eq!(error(&con_ovh, &dns("ovh")), "Falta «Application key» de OVH.");
}

#[test]
fn credenciales_del_proveedor_dns() {
    // Sin escribir el token se usa el guardado, y el archivo no se rehace.
    let e = estado();
    let certbot = certbot_de(&e, &[("metodo_cert", t("dns")), ("dominios_cert", t("*.ejemplo.com"))]).unwrap();
    assert!(certbot.orden.contains("--authenticator dns-cloudflare --dns-cloudflare-credentials /etc/letsencrypt/panel-correo-cloudflare.ini --dns-cloudflare-propagation-seconds 30"));
    assert!(certbot.archivos.is_empty());
    // Con uno nuevo, se escribe con permisos 600 y no sale en la orden.
    let certbot = certbot_de(&e, &[("metodo_cert", t("dns")), ("dns_cloudflare_api_token", t(" nuev0 "))]).unwrap();
    assert_eq!(certbot.archivos.len(), 1);
    let archivo = &certbot.archivos[0];
    assert_eq!((archivo.ruta.as_str(), archivo.modo), ("/etc/letsencrypt/panel-correo-cloudflare.ini", "600"));
    assert!(archivo.texto.ends_with("dns_cloudflare_api_token = nuev0\n"));
    assert!(!certbot.orden.contains("nuev0") && !format!("{certbot:?}").contains("nuev0"));
}

#[test]
fn las_credenciales_de_aws_ajenas_no_se_reemplazan() {
    let e = estado_con(&[], &[("complementos", "dns-route53"), ("cred:route53", "[default]\naws_access_key_id = AKIAVIEJA\naws_secret_access_key = vieja")]);
    let aws = |clave: &str| vec![("metodo_cert", t("dns")), ("proveedor_dns", t("route53")), ("dns_route53_aws_access_key_id", t(clave))];
    assert_eq!(
        certbot_de(&e, &aws("AKIANUEVA")).unwrap_err(),
        "Ya existe /root/.aws/credentials con otras credenciales de AWS: el panel no lo reemplaza. Edítelo a mano o deje vacíos los datos para usar los que tiene."
    );
    let certbot = certbot_de(&e, &aws("")).unwrap();
    assert!(certbot.archivos.is_empty() && certbot.orden.ends_with("--authenticator dns-route53 -d mail.ejemplo.com"));
    let vacio = estado_con(&[], &[("complementos", "dns-route53")]);
    let mut datos = aws("AKIANUEVA");
    datos.push(("dns_route53_aws_secret_access_key", t("s3cr3ta")));
    let certbot = certbot_de(&vacio, &datos).unwrap();
    assert_eq!(certbot.archivos[0].texto, "[default]\naws_access_key_id = AKIANUEVA\naws_secret_access_key = s3cr3ta\n");
}

#[test]
fn una_credencial_dns_con_salto_de_linea_no_se_escribe() {
    let e = estado();
    let error = certbot_de(&e, &[("metodo_cert", t("dns")), ("dns_cloudflare_api_token", t("uno\ndns_otro = dos"))]).unwrap_err();
    assert_eq!(error, "«Token de la API (permiso Zone › DNS › Edit)» de Cloudflare no puede tener saltos de línea.");
}
