use super::certificados::{Certificado, Puerto80};
use super::ejemplo::{BASE, estado, estado_con, salida};
use super::esquema::Fuente;
use super::estado::*;
use super::lectura::*;
use super::valores::{Relay, Valor, Valores};

fn textos(lista: &[&str]) -> Vec<String> {
    lista.iter().map(|t| t.to_string()).collect()
}

#[test]
fn el_comando_lee_todo_de_una_vez() {
    let cmd = cmd_estado();
    assert!(cmd.starts_with("exec 2>/dev/null\necho '@@postfix@@'\ncommand -v postconf\necho '@@postconf@@'\npostconf myhostname mydomain "));
    assert!(cmd.contains("    case \"$t\" in hash:/*|lmdb:/*|btree:/*|cdb:/*) f=${t#*:}; break;; esac\n"));
    assert!(cmd.contains("  [ -n \"$f\" ] && { echo \"@@mapa:$p@@\"; cat \"$f\"; echo; }\n"));
    assert!(cmd.contains("case \"$(dovecot --version)\" in 1.*|2.[0-3].*) doveconf protocols listen auth_mechanisms auth_username_format disable_plaintext_auth ssl ssl_min_protocol ssl_cert ssl_key mail_location;; *) doveconf protocols listen auth_mechanisms auth_username_format auth_allow_cleartext ssl ssl_min_protocol ssl_server mail_driver mail_path mail_inbox_path;; esac"));
    assert!(cmd.contains("ls /etc/dovecot/conf.d/ | grep '^auth-.*\\.conf\\.ext$'"));
    assert!(cmd.contains("for d in /etc/letsencrypt/live/*/; do"));
    assert!(cmd.contains("echo '@@panel_cron@@'\ncat /etc/cron.d/panel-correo\n"));
    assert!(cmd.ends_with("echo '@@cred:route53@@'\ncat /root/.aws/credentials"));
}

#[test]
fn estado_de_un_servidor_debian() {
    let e = estado();
    assert!(e.postfix && e.dovecot && e.faltan().is_empty() && e.sin_servicios().is_none());
    assert_eq!((e.tipo_tabla.as_str(), e.dir_postfix.as_str(), e.cola.as_str()), ("hash", "/etc/postfix", "/var/spool/postfix"));
    assert_eq!(e.version_postfix, (3, 8));
    assert_eq!(e.version, "2.3");
    assert!(!e.v24());
    assert_eq!(e.archivos.len(), 5);
    assert!(e.archivos[0].1.ends_with("!include_try local.conf\n"), "un solo salto al final");
    assert_eq!(e.ext_auth, ["auth-passwdfile.conf.ext", "auth-system.conf.ext"]);
    assert_eq!(e.hostname, "mail.ejemplo.com");
    assert_eq!(e.lda, "/usr/lib/dovecot/dovecot-lda");
    assert_eq!(e.certs_le.len(), 1);
    assert_eq!(e.renovaciones[0].0, "mail.ejemplo.com");
    assert!(e.certbot && e.renovacion_auto && e.hay_cron_d && e.hook && !e.vigia && e.systemd);
    assert!(e.complementos.contains(&"dns-cloudflare".to_owned()));
    assert_eq!(e.cron_panel, "");
    assert!(!e.hay_usuarios_dovecot);
}

#[test]
fn lo_que_falta_instalar() {
    let e = Estado::leer(&salida(&[("postfix", ""), ("dovecot", "")]), None);
    assert_eq!(e.faltan(), ["Postfix", "Dovecot"]);
    assert_eq!(
        e.sin_servicios().unwrap(),
        "En el servidor no está instalado Postfix ni Dovecot.\n\nInstálelo desde el Administrador de programas (paquetes postfix, dovecot-imapd y dovecot-lmtpd, o dovecot) y vuelva a esta pantalla."
    );
    let e = Estado::leer(&salida(&[("dovecot", "")]), None);
    assert!(e.sin_servicios().unwrap().contains("instalado Dovecot.\n\nInstálelo desde el Administrador de programas (paquetes dovecot-imapd y dovecot-lmtpd, o dovecot)"));
    let vacio = Estado::leer("", None);
    assert_eq!((vacio.tipo_tabla.as_str(), vacio.version, vacio.version_postfix), ("hash", "2.3", (0, 0)));
}

#[test]
fn redes_del_servidor() {
    assert_eq!(estado().redes, ["127.0.0.0/8", "[::1]/128", "192.168.1.0/24", "[2001:db8:1::]/64"]);
    assert_eq!(redes("3: wg0 inet 10.8.0.1 peer 10.8.0.2/32 scope global\n4: x inet 169.254.1.1/16\n5: y inet no-es-ip/24\n6: z inet 10.1.2.3/8\n"), ["127.0.0.0/8", "[::1]/128", "10.8.0.1/32", "10.0.0.0/8"]);
}

#[test]
fn valores_generales_y_de_tls() {
    let v = leer_valores(&estado());
    assert_eq!(v.texto("hostname"), "mail.ejemplo.com");
    assert_eq!(v.texto("origen"), "$myhostname");
    assert_eq!(v.lista("destinos"), ["$myhostname", "localhost.$mydomain", "localhost"]);
    assert_eq!(v.lista("redes"), ["127.0.0.0/8", "[::1]/128"]);
    assert_eq!((v.texto("tamano_mensaje"), v.texto("tamano_buzon")), ("10485760", "0"));
    assert_eq!((v.texto("tls_entrada"), v.texto("tls_salida"), v.texto("tls_minimo")), ("may", "may", "TLSv1.2"));
    assert!(v.logico("tls_solo_auth"));
    assert_eq!(v.texto("dovecot_ssl"), "required");
    assert!(v.logico("sasl_entrada"));
    assert_eq!(v.lista("restricciones"), ["permit_mynetworks", "permit_sasl_authenticated", "reject_unauth_destination"]);
    assert_eq!(v.lista("mecanismos"), ["plain", "login"]);
    assert!(v.logico("sin_cifrar"));
    assert_eq!(v.texto("formato_usuario"), "%Lu");
    assert_eq!(v.texto("origen_usuarios"), "sistema");
    assert_eq!((v.texto("formato"), v.texto("ubicacion"), v.texto("entrega")), ("maildir", "~/Maildir", "lmtp"));
    assert!(v.logico("socket_auth") && v.logico("socket_lmtp"));
    assert_eq!((v.texto("socket_usuario"), v.texto("socket_grupo")), ("postfix", "postfix"));
    assert_eq!(v.lista("protocolos"), ["imap", "lmtp"]);
    assert_eq!(v.texto("escuchar"), "*, ::");
    assert_eq!(v.texto("relay_modo"), "directo");
    assert!(v.relays().is_empty() && v.lista("relay_criterios").is_empty());
}

#[test]
fn tls_de_entrada_antiguo_y_minimo() {
    let v = leer_valores(&estado_con(&[("smtpd_tls_security_level", ""), ("smtpd_use_tls", "yes"), ("smtp_tls_security_level", ""), ("smtpd_tls_mandatory_protocols", "!SSLv2, !SSLv3, !TLSv1, !TLSv1.1, !TLSv1.2")], &[]));
    assert_eq!((v.texto("tls_entrada"), v.texto("tls_salida"), v.texto("tls_minimo")), ("may", "none", "TLSv1.3"));
    let v = leer_valores(&estado_con(&[("smtpd_tls_security_level", ""), ("smtpd_tls_mandatory_protocols", ">=TLSv1.3")], &[]));
    assert_eq!((v.texto("tls_entrada"), v.texto("tls_minimo")), ("none", "TLSv1.3"));
}

#[test]
fn servicios_de_envio() {
    let v = leer_valores(&estado());
    assert!(!v.logico("submission") && !v.logico("smtps"));
    let e = estado_con(
        &[],
        &[
            ("master_m", "smtp inet n - y - - smtpd\nsubmission inet n - y - - smtpd\n    -o syslog_name=postfix/submission\nsubmissions inet n - y - - smtpd\n"),
            ("master_p", "submission/inet/smtpd_tls_security_level = encrypt\nsubmission/inet/smtpd_sasl_auth_enable = yes\nsubmission/inet/smtpd_client_restrictions = permit_sasl_authenticated,reject\nsubmissions/inet/smtpd_sasl_auth_enable = yes\nsubmissions/inet/smtpd_relay_restrictions = permit_sasl_authenticated\n"),
        ],
    );
    assert_eq!(servicio_smtps(&e), "submissions");
    let v = leer_valores(&e);
    assert!(v.logico("submission") && v.logico("submission_tls") && v.logico("submission_auth"));
    assert!(v.logico("smtps") && !v.logico("smtps_auth"), "sin reject al final no se exige");
    assert_eq!(servicio_smtps(&estado()), "smtps");
}

#[test]
fn metodo_del_certificado() {
    let v = leer_valores(&estado());
    assert_eq!((v.texto("metodo_cert"), v.texto("dominios_cert")), ("standalone", "mail.ejemplo.com"));
    assert_eq!((v.texto("puerto_certbot"), v.texto("proveedor_dns"), v.texto("propagacion_dns")), ("8080", "cloudflare", "30"));
    assert_eq!(v.texto("cert_propio"), "/etc/letsencrypt/live/mail.ejemplo.com/fullchain.pem");
    assert_eq!(v.texto("clave_propia"), "/etc/letsencrypt/live/mail.ejemplo.com/privkey.pem");
    assert_eq!(v.texto("email_cert"), "");

    let v = leer_valores(&estado_con(&[], &[("renov:mail.ejemplo.com", "authenticator = standalone\nhttp01_port = 8888")]));
    assert_eq!((v.texto("metodo_cert"), v.texto("puerto_certbot")), ("proxy", "8888"));

    let v = leer_valores(&estado_con(&[], &[("renov:mail.ejemplo.com", "authenticator = dns-ovh\ndns_ovh_propagation_seconds = 120\ndns_ovh_credentials = /x")]));
    assert_eq!((v.texto("metodo_cert"), v.texto("proveedor_dns"), v.texto("propagacion_dns")), ("dns", "ovh", "120"));

    let v = leer_valores(&estado_con(&[("smtpd_tls_cert_file", "/etc/ssl/certs/mio.pem")], &[]));
    assert_eq!((v.texto("metodo_cert"), v.texto("dominios_cert")), ("propio", "mail.ejemplo.com"));
}

#[test]
fn certificado_de_npm_y_propuesta_sin_certificado() {
    let npm = Certificado { carpeta: "/srv/npm/live/npm-1".to_owned(), dominios: vec!["mail.ejemplo.com".to_owned()], vence: String::new() };
    let mut e = estado_con(&[("smtpd_tls_cert_file", "/srv/npm/live/npm-1/fullchain.pem")], &[]);
    e.certs_npm = vec![npm.clone()];
    let v = leer_valores(&e);
    assert_eq!((v.texto("metodo_cert"), v.texto("cert_npm")), ("npm", "/srv/npm/live/npm-1/fullchain.pem"));

    let sin = &[("smtpd_tls_cert_file", "")];
    assert_eq!(leer_valores(&estado_con(sin, &[])).texto("metodo_cert"), "standalone");
    let mut e = estado_con(sin, &[]);
    e.puerto80 = Puerto80 { ocupado: true, ..Puerto80::default() };
    assert_eq!(leer_valores(&e).texto("metodo_cert"), "proxy");
    e.puerto80.npm = Some("proxy".to_owned());
    e.certs_npm = vec![npm];
    let v = leer_valores(&e);
    assert_eq!((v.texto("metodo_cert"), v.texto("cert_npm")), ("npm", "/srv/npm/live/npm-1/fullchain.pem"));
    let mut e = Estado::leer(&super::ejemplo::salida_con(sin, &[]), Some(EnContenedor { id: "abc".into(), nombre: "correo".into(), docker: "docker".into(), sudo: false }));
    assert_eq!(leer_valores(&e).texto("metodo_cert"), "dns", "el contenedor no recibe el puerto 80");
    e.puerto80.contenedor_publica = true;
    assert_eq!(leer_valores(&e).texto("metodo_cert"), "standalone");
}

#[test]
fn los_secretos_no_llegan_a_los_valores() {
    let e = estado_con(&[("smtp_sasl_password_maps", "hash:/etc/postfix/sasl_passwd")], &[("mapa:smtp_sasl_password_maps", "[smtp.x.com]:587 ana:s3cr3ta")]);
    let v = leer_valores(&e);
    assert_eq!(v.texto("dns_cloudflare_api_token"), "");
    assert_eq!(v.texto("dns_ovh_endpoint"), "ovh-eu");
    assert_eq!(v.texto("dns_ovh_application_key"), "");
    assert_eq!(secretos_guardados(&e), ["dns_cloudflare_api_token"]);
    let todo = format!("{v:?} {e:?}");
    assert!(!todo.contains("s3cr3ta") && !todo.contains("tok3n-guardado"), "{todo}");
}

fn relay(v: &Valores, lugar: usize) -> &Relay {
    &v.relays()[lugar]
}

#[test]
fn un_relay_para_todo() {
    let e = estado_con(
        &[("relayhost", "[smtp.x.com]:587"), ("smtp_sasl_password_maps", "hash:/etc/postfix/sasl_passwd")],
        &[("postconf_n", "relayhost = [smtp.x.com]:587"), ("mapa:smtp_sasl_password_maps", "[smtp.x.com]:587 ana@x.com:s3:cr3ta")],
    );
    let v = leer_valores(&e);
    assert_eq!(v.texto("relay_modo"), "uno");
    let r = relay(&v, 0);
    assert_eq!((r.uso.as_str(), r.servidor.as_str(), r.puerto.as_str(), r.seguridad.as_str()), ("principal", "smtp.x.com", "587", "starttls"));
    assert!(r.autenticar && r.tiene_clave);
    assert_eq!((r.usuario.as_str(), r.clave.as_str(), r.original.as_str()), ("ana@x.com", "", "[smtp.x.com]:587"));
}

#[test]
fn relay_sin_tls_y_por_defecto_no_cuenta() {
    // Sin TLS de salida y sin política, el relay va sin cifrar.
    let e = estado_con(&[("smtp_tls_security_level", "")], &[("postconf_n", "relayhost = smtp.x.com")]);
    let v = leer_valores(&e);
    let r = relay(&v, 0);
    assert_eq!((r.puerto.as_str(), r.seguridad.as_str(), r.autenticar, r.tiene_clave), ("25", "ninguna", false, false));
    // Con política «none» para él, aunque la salida use TLS.
    let e = estado_con(&[], &[("postconf_n", "relayhost = [smtp.x.com]:25"), ("mapa:smtp_tls_policy_maps", "[smtp.x.com]:25 none")]);
    assert_eq!(relay(&leer_valores(&e), 0).seguridad, "ninguna");
    // El valor por defecto de smtp_fallback_relay es una variable, no un relay.
    let e = estado_con(&[("smtp_fallback_relay", "$fallback_relay")], &[]);
    assert_eq!(leer_valores(&e).texto("relay_modo"), "directo");
}

#[test]
fn varios_relays() {
    let e = estado_con(
        &[],
        &[
            (
                "postconf_n",
                "default_transport = panel-smtps:[smtp.x.com]:465\nsmtp_fallback_relay = [respaldo.x.com]:587\nsender_dependent_default_transport_maps = hash:/etc/postfix/sender_relay\ntransport_maps = hash:/etc/postfix/transport",
            ),
            ("mapa:sender_dependent_default_transport_maps", "ana@ejemplo.com smtp:[smtp.y.com]:587\n@ventas.ejemplo.com smtp:[smtp.y.com]:587"),
            ("mapa:transport_maps", "gmail.com panel-smtps:[smtp.z.com]:465\nlocal.lan local:\nlista.lan smtp:interno.lan"),
            ("mapa:sender_dependent_relayhost_maps", "viejo@ejemplo.com [smtp.w.com]:2525"),
        ],
    );
    let v = leer_valores(&e);
    assert_eq!(v.texto("relay_modo"), "varios");
    assert_eq!(v.lista("relay_criterios"), ["destino", "remitente", "respaldo"]);
    let resumen: Vec<(&str, &str, &str, &str, &str)> =
        v.relays().iter().map(|r| (r.uso.as_str(), r.servidor.as_str(), r.seguridad.as_str(), r.aplica.as_str(), r.dominios.as_str())).collect();
    assert_eq!(
        resumen,
        [
            ("principal", "smtp.x.com", "tls", "", ""),
            ("remitente", "smtp.y.com", "starttls", "ana@ejemplo.com, @ventas.ejemplo.com", ""),
            ("remitente", "smtp.w.com", "starttls", "viejo@ejemplo.com", ""),
            ("destino", "smtp.z.com", "tls", "", "gmail.com"),
            ("respaldo", "respaldo.x.com", "starttls", "", ""),
        ]
    );
}

#[test]
fn dovecot_2_4() {
    let e = estado_con(
        &[],
        &[
            ("dovecot_version", "2.4.1-4"),
            (
                "doveconf",
                "protocols {\n  imap = yes\n  pop3 = no\n  lmtp = yes\n}\nlisten = 127.0.0.1 ::1\nauth_mechanisms = plain\nauth_username_format = %{user | lower}\nauth_allow_cleartext = yes\nssl = yes\nssl_server {\n  cert_file = /a.pem\n}\nmail_driver = mbox\nmail_path = ~/mail\nmail_inbox_path = /var/mail/%{user}",
            ),
        ],
    );
    assert!(e.v24());
    let v = leer_valores(&e);
    assert_eq!(v.lista("protocolos"), ["imap", "lmtp"]);
    assert_eq!(v.texto("escuchar"), "127.0.0.1, ::1");
    assert!(!v.logico("sin_cifrar"));
    assert_eq!((v.texto("formato"), v.texto("ubicacion")), ("mbox", "~/mail:INBOX=/var/mail/%{user}"));
    let f = fuentes(&e);
    assert_eq!(f.lista(Fuente::FormatosUsuario, "")[0].0, "%{user | lower}");
    assert_eq!(f.lista(Fuente::Ubicaciones, "mbox"), [("~/mail:INBOX=/var/mail/%{user}".to_owned(), "~/mail:INBOX=/var/mail/%{user}".to_owned())]);
}

#[test]
fn origen_de_usuarios_y_entrega() {
    let e = estado_con(&[("mailbox_transport", ""), ("mailbox_command", "/usr/lib/dovecot/dovecot-lda -f \"$SENDER\"")], &[("dv:/etc/dovecot/conf.d/10-auth.conf", "#!include auth-system.conf.ext\n!include auth-passwdfile.conf.ext"), ("doveconf_n", "")]);
    let v = leer_valores(&e);
    assert_eq!((v.texto("origen_usuarios"), v.texto("entrega")), ("archivo", "lda"));
    assert!(!v.logico("socket_auth") && !v.logico("socket_lmtp"));
    let e = estado_con(&[("mailbox_transport", "")], &[("doveconf", "listen = [::]")]);
    let v = leer_valores(&e);
    assert_eq!((v.texto("entrega"), v.texto("escuchar"), v.texto("dovecot_ssl")), ("local", "[::]", "yes"));
    assert_eq!(v.lista("mecanismos"), ["plain"]);
    assert!(v.lista("protocolos").is_empty());
}

#[test]
fn fuentes_del_servidor() {
    let f = fuentes(&estado());
    let solo = |lista: &[&str]| lista.iter().map(|v| (v.to_string(), v.to_string())).collect::<Vec<_>>();
    assert_eq!(f.lista(Fuente::Hostname, ""), solo(&["mail.ejemplo.com"]));
    assert_eq!(f.lista(Fuente::Redes, ""), solo(&["127.0.0.0/8", "[::1]/128", "192.168.1.0/24", "[2001:db8:1::]/64"]));
    assert_eq!(f.lista(Fuente::Certificados, ""), solo(&["/etc/letsencrypt/live/mail.ejemplo.com/fullchain.pem", "/etc/ssl/certs/ssl-cert-snakeoil.pem"]));
    assert_eq!(f.lista(Fuente::Claves, ""), solo(&["/etc/letsencrypt/live/mail.ejemplo.com/privkey.pem", "/etc/ssl/private/ssl-cert-snakeoil.key"]));
    assert_eq!(f.lista(Fuente::ProveedoresDns, "")[3], ("route53".to_owned(), "Amazon Route 53".to_owned()));
    assert_eq!(f.lista(Fuente::Usuarios, "").len(), 4);
    assert!(f.lista(Fuente::CertsNpm, "").is_empty());
    assert_eq!(f.lista(Fuente::Ubicaciones, "maildir").len(), 2);
}

#[test]
fn notas_con_lo_detectado() {
    let e = estado();
    let n = notas(&e);
    let mut v = leer_valores(&e);
    assert_eq!(n.texto("deteccion_80", &v), "El puerto 80 del servidor está libre: certbot puede usarlo.");
    assert_eq!(
        n.texto("renovacion", &v),
        "certbot ya se renueva solo (temporizador o cron del paquete); el panel agrega un script que recarga Postfix y Dovecot después de cada renovación."
    );
    assert_eq!(n.texto("estado_complemento", &v), "El complemento dns-cloudflare está instalado.");
    v.poner_texto("proveedor_dns", "ovh");
    assert_eq!(n.texto("estado_complemento", &v), "Falta el complemento dns-ovh. Instálelo desde el Administrador de programas (paquete python3-certbot-dns-ovh).");
    assert_eq!(
        n.texto("certificado_en_uso", &v),
        "Postfix y Dovecot usan el certificado /etc/letsencrypt/live/mail.ejemplo.com/fullchain.pem. Se elige en la pestaña Certificados."
    );
    v.poner_texto("metodo_cert", "propio");
    assert_eq!(n.texto("renovacion", &v), "Un certificado propio no se renueva desde el panel: cuando lo reemplace, recargue Postfix y Dovecot.");
    v.poner_texto("metodo_cert", "npm");
    assert_eq!(
        n.texto("renovacion", &v),
        "No se encontró Nginx Proxy Manager en el servidor. Nginx Proxy Manager renueva el certificado por su cuenta. Para que Postfix y Dovecot lean el nuevo, una tarea periódica compara cada 30 minutos la huella del certificado y los recarga cuando cambia."
    );
    v.poner_texto("puerto_certbot", "8402");
    v.poner_texto("dominios_cert", "");
    let proxy = n.texto("instrucciones_proxy", &v);
    assert!(proxy.contains("http://(dominios_cert)/.well-known/acme-challenge/ hacia http://la IP de este servidor:8402. Con nginx, por ejemplo:\n\nlocation ^~ /.well-known/acme-challenge/ {\n"), "{proxy}");
    assert_eq!(n.texto("otra", &v), "");
}

#[test]
fn notas_sin_certbot_y_en_contenedor() {
    let e = estado_con(&[("smtpd_tls_cert_file", "")], &[("certbot", ""), ("complementos", ""), ("renovacion_auto", "")]);
    let n = notas(&e);
    let v = leer_valores(&e);
    assert_eq!(
        n.texto("renovacion", &v),
        "certbot no está instalado: instálelo desde el Administrador de programas (paquete certbot) antes de obtener el certificado. El panel agrega una tarea de cron que ejecuta «certbot renew» dos veces por día, y un script que recarga Postfix y Dovecot después de cada renovación."
    );
    assert_eq!(n.texto("estado_complemento", &v), "Certbot no está instalado. Instálelo desde el Administrador de programas (paquete certbot) junto con python3-certbot-dns-cloudflare.");
    assert_eq!(n.texto("certificado_en_uso", &v), "Todavía no hay un certificado configurado: elíjalo en la pestaña Certificados.");

    let mut e = Estado::leer(BASE, Some(EnContenedor { id: "abc".into(), nombre: "correo".into(), docker: "docker".into(), sudo: true }));
    e.aviso_npm = "Aviso de NPM.".to_owned();
    let n = notas(&e);
    let mut v = leer_valores(&e);
    assert!(n.texto("renovacion", &v).starts_with("Como el correo corre en un contenedor, el panel agrega al cron del servidor una tarea"));
    v.poner_texto("metodo_cert", "npm");
    assert!(n.texto("renovacion", &v).starts_with("Aviso de NPM. Nginx Proxy Manager renueva"));
    assert!(n.texto("renovacion", &v).ends_with("cuando cambia, disparada desde el cron del servidor con docker exec."));
    assert_eq!(resumen(&e), "Postfix 3.8.6, Dovecot 2.3. Dentro del contenedor correo. Los cambios no se guardan hasta pulsar «Revisar y aplicar…».");
    assert_eq!(resumen(&estado()), "Postfix 3.8.6, Dovecot 2.3. Los cambios no se guardan hasta pulsar «Revisar y aplicar…».");
}

#[test]
fn notas_con_listas() {
    let e = estado();
    let mut v = leer_valores(&e);
    v.poner("dominios_cert", Valor::Lista(textos(&["a.com", "b.com"])));
    assert!(notas(&e).texto("instrucciones_proxy", &v).contains("http://a.com, b.com/.well-known"));
}

/// El trozo de la detección que lee las tablas, corrido de verdad con un
/// `postconf` de mentira.
#[cfg(unix)]
#[test]
fn de_cada_parametro_se_lee_la_primera_tabla_de_archivo() {
    let carpeta = std::env::temp_dir().join(format!("panel-mapas-{}", std::process::id()));
    std::fs::create_dir_all(&carpeta).unwrap();
    let ruta = |nombre: &str| carpeta.join(nombre).display().to_string();
    std::fs::write(ruta("regexp"), "/x/ secreto-ajeno\n").unwrap();
    std::fs::write(ruta("mysql.cf"), "password = secreto-ajeno\n").unwrap();
    std::fs::write(ruta("transporte"), "gmail.com smtp:[a]:25\n").unwrap();
    let cmd = cmd_estado();
    let desde = cmd.find("set -f\n").unwrap();
    let hasta = cmd.find("set +f\n").unwrap();
    let guion = format!(
        "postconf() {{ case \"$2\" in transport_maps) echo 'regexp:{}, hash:{}';; smtp_sasl_password_maps) echo 'mysql:{}';; esac; }}\n{}",
        ruta("regexp"),
        ruta("transporte"),
        ruta("mysql.cf"),
        &cmd[desde..hasta]
    );
    let salida = std::process::Command::new("sh").args(["-c", &guion]).output().unwrap();
    let texto = String::from_utf8_lossy(&salida.stdout).into_owned();
    std::fs::remove_dir_all(&carpeta).unwrap();
    assert_eq!(texto, "@@mapa:transport_maps@@\ngmail.com smtp:[a]:25\n\n", "{}", String::from_utf8_lossy(&salida.stderr));
}
