//! Una salida de la detección de ejemplo (Debian, Postfix 3.8, Dovecot
//! 2.3) y cómo variarla, para las pruebas.

use super::estado::Estado;
use super::formatos::secciones;

pub const BASE: &str = "@@postfix@@
/usr/sbin/postconf
@@postconf@@
myhostname = mail.ejemplo.com
mydomain = ejemplo.com
myorigin = $myhostname
mydestination = $myhostname, localhost.$mydomain, localhost
inet_interfaces = all
inet_protocols = all
mynetworks = 127.0.0.0/8 [::1]/128
message_size_limit = 10485760
mailbox_size_limit = 0
smtpd_tls_security_level = may
smtpd_use_tls = no
smtp_tls_security_level = may
smtpd_tls_mandatory_protocols = >=TLSv1.2
smtpd_tls_auth_only = yes
smtpd_tls_cert_file = /etc/letsencrypt/live/mail.ejemplo.com/fullchain.pem
smtpd_tls_key_file = /etc/letsencrypt/live/mail.ejemplo.com/privkey.pem
smtpd_sasl_auth_enable = yes
smtpd_sasl_type = dovecot
smtpd_sasl_path = private/auth
smtpd_relay_restrictions = permit_mynetworks, permit_sasl_authenticated, reject_unauth_destination
relayhost =
default_transport = smtp
smtp_fallback_relay =
sender_dependent_default_transport_maps =
sender_dependent_relayhost_maps =
transport_maps =
smtp_sasl_auth_enable = no
smtp_sasl_password_maps =
smtp_tls_policy_maps =
smtp_sender_dependent_authentication = no
smtp_sasl_security_options = noplaintext, noanonymous
smtp_sasl_tls_security_options = $smtp_sasl_security_options
smtpd_tls_protocols = >=TLSv1
mailbox_transport = lmtp:unix:private/dovecot-lmtp
mailbox_command =
home_mailbox =
queue_directory = /var/spool/postfix
default_database_type = hash
config_directory = /etc/postfix
mail_version = 3.8.6
@@postconf_n@@
myhostname = mail.ejemplo.com
mailbox_transport = lmtp:unix:private/dovecot-lmtp
@@master_m@@
smtp       inet  n       -       y       -       -       smtpd
pickup     unix  n       -       y       60      1       pickup
smtp       unix  -       -       y       -       -       smtp
@@master_p@@
@@dovecot@@
/usr/bin/doveconf
@@dovecot_version@@
2.3.21 (47349e2482)
@@doveconf@@
protocols = imap lmtp
listen = *, ::
auth_mechanisms = plain login
auth_username_format = %Lu
disable_plaintext_auth = yes
ssl = required
ssl_min_protocol = TLSv1.2
ssl_cert = </etc/letsencrypt/live/mail.ejemplo.com/fullchain.pem
ssl_key = </etc/letsencrypt/live/mail.ejemplo.com/privkey.pem
mail_location = maildir:~/Maildir
@@doveconf_n@@
# 2.3.21
service auth {
  unix_listener /var/spool/postfix/private/auth {
    mode = 0660
  }
}
service lmtp {
  unix_listener /var/spool/postfix/private/dovecot-lmtp {
    mode = 0600
  }
}
@@dv:/etc/dovecot/dovecot.conf@@
#protocols = imap pop3 lmtp submission
#listen = *, ::
!include_try /usr/share/dovecot/protocols.d/*.protocol
!include conf.d/*.conf
!include_try local.conf

@@dv:/etc/dovecot/conf.d/10-auth.conf@@
#disable_plaintext_auth = yes
auth_mechanisms = plain login
!include auth-system.conf.ext
#!include auth-passwdfile.conf.ext

@@dv:/etc/dovecot/conf.d/10-mail.conf@@
mail_location = maildir:~/Maildir
namespace inbox {
  inbox = yes
}

@@dv:/etc/dovecot/conf.d/10-master.conf@@
service imap-login {
  inet_listener imap {
    #port = 143
  }
}

# --- Panel de Administración: sockets para Postfix (no editar a mano) ---
service auth {
  unix_listener /var/spool/postfix/private/auth {
    mode = 0660
    user = postfix
    group = postfix
  }
}
service lmtp {
  unix_listener /var/spool/postfix/private/dovecot-lmtp {
    mode = 0600
    user = postfix
    group = postfix
  }
}
# --- Fin: sockets para Postfix ---

@@dv:/etc/dovecot/conf.d/10-ssl.conf@@
ssl = required
ssl_cert = </etc/letsencrypt/live/mail.ejemplo.com/fullchain.pem
ssl_key = </etc/letsencrypt/live/mail.ejemplo.com/privkey.pem
#ssl_min_protocol = TLSv1.2

@@ext@@
auth-passwdfile.conf.ext
auth-system.conf.ext
@@usuarios_dovecot@@
@@hostname@@
mail.ejemplo.com
@@redes@@
1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever preferred_lft forever
1: lo    inet6 ::1/128 scope host noprefixroute
2: eth0    inet 192.168.1.10/24 brd 192.168.1.255 scope global eth0
2: eth0    inet6 2001:db8:1::10/64 scope global
2: eth0    inet6 fe80::5054:ff:fe12:3456/64 scope link
@@usuarios@@
root
postfix
dovecot
vmail
@@grupos@@
root
postfix
dovecot
@@lda@@
/usr/lib/dovecot/dovecot-lda
@@certificados@@
/etc/ssl/certs/ssl-cert-snakeoil.pem
@@claves@@
/etc/ssl/private/ssl-cert-snakeoil.key
@@cert:/etc/letsencrypt/live/mail.ejemplo.com/@@
notAfter=Mar  1 12:00:00 2027 GMT
DNS:mail.ejemplo.com
@@renov:mail.ejemplo.com@@
authenticator = standalone
@@certbot@@
/usr/bin/certbot
@@complementos@@
dns-cloudflare
standalone
webroot
@@renovacion_auto@@
timer
@@cron_d@@
si
@@panel_cron@@
@@panel@@
hook
@@systemd@@
si
@@cred:cloudflare@@
# Credenciales
dns_cloudflare_api_token = tok3n-guardado
@@cred:digitalocean@@
@@cred:ovh@@
@@cred:route53@@
";

/// La salida de ejemplo con unas secciones reemplazadas (o agregadas).
pub fn salida(cambios: &[(&str, &str)]) -> String {
    let mut todas = secciones(BASE);
    for (nombre, texto) in cambios {
        match todas.iter_mut().find(|(n, _)| n == nombre) {
            Some(par) => par.1 = texto.to_string(),
            None => todas.push((nombre.to_string(), texto.to_string())),
        }
    }
    todas.iter().map(|(nombre, texto)| format!("@@{nombre}@@\n{texto}\n")).collect()
}

/// La salida de ejemplo con unos parámetros de `postconf` cambiados, y
/// además unas secciones.
pub fn salida_con(parametros: &[(&str, &str)], cambios: &[(&str, &str)]) -> String {
    let todas = secciones(BASE);
    let mut lineas: Vec<String> = super::formatos::seccion(&todas, "postconf").lines().map(str::to_owned).collect();
    for (clave, valor) in parametros {
        let nueva = format!("{clave} = {valor}").trim_end().to_owned();
        match lineas.iter_mut().find(|l| l.split(" =").next() == Some(clave)) {
            Some(linea) => *linea = nueva,
            None => lineas.push(nueva),
        }
    }
    let postconf = lineas.join("\n");
    let mut todos = vec![("postconf", postconf.as_str())];
    todos.extend_from_slice(cambios);
    salida(&todos)
}

pub fn estado() -> Estado {
    Estado::leer(BASE, None)
}

pub fn estado_con(parametros: &[(&str, &str)], cambios: &[(&str, &str)]) -> Estado {
    Estado::leer(&salida_con(parametros, cambios), None)
}
