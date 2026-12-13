//! Lo que hay configurado en el servidor: el script que lo lee todo de una
//! vez y lo que se entiende de su salida.
//!
//! Todo va como root: la configuración de Dovecot puede apuntar a claves
//! privadas que solo root lee, y `sasl_passwd` tiene contraseñas.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use super::certificados::{self, CRON, Certificado, DIR_LETSENCRYPT, HOOK_RENOVACION, PROVEEDORES, Puerto80, VIGIA};
use super::formatos::{self, Pares, ParametrosServicio, Servicio, seccion, valor};
use crate::secreto;
use crate::shell::citar;

pub const TIEMPO_DETECCION: u64 = 120;
pub const TIEMPO_PASO: u64 = 120;

pub const DOVECOT_CONF: &str = "/etc/dovecot/dovecot.conf";
pub const USUARIOS_DOVECOT: &str = "/etc/dovecot/users";

pub fn conf_d(nombre: &str) -> String {
    format!("/etc/dovecot/conf.d/{nombre}")
}

/// Transporte de master.cf para los relays con TLS implícito (465): la
/// opción smtp_tls_wrappermode no se puede fijar por destino en main.cf.
pub const TRANSPORTE_TLS: &str = "panel-smtps";

const POSTCONF: &[&str] = &[
    "myhostname",
    "mydomain",
    "myorigin",
    "mydestination",
    "inet_interfaces",
    "inet_protocols",
    "mynetworks",
    "message_size_limit",
    "mailbox_size_limit",
    "smtpd_tls_security_level",
    "smtpd_use_tls",
    "smtp_tls_security_level",
    "smtpd_tls_mandatory_protocols",
    "smtpd_tls_auth_only",
    "smtpd_tls_cert_file",
    "smtpd_tls_key_file",
    "smtpd_sasl_auth_enable",
    "smtpd_sasl_type",
    "smtpd_sasl_path",
    "smtpd_relay_restrictions",
    "relayhost",
    "default_transport",
    "smtp_fallback_relay",
    "sender_dependent_default_transport_maps",
    "sender_dependent_relayhost_maps",
    "transport_maps",
    "smtp_sasl_auth_enable",
    "smtp_sasl_password_maps",
    "smtp_tls_policy_maps",
    "smtp_sender_dependent_authentication",
    "smtp_sasl_security_options",
    "smtp_sasl_tls_security_options",
    "smtpd_tls_protocols",
    "mailbox_transport",
    "mailbox_command",
    "home_mailbox",
    "queue_directory",
    "default_database_type",
    "config_directory",
    "mail_version",
];

/// La tabla con las contraseñas de los relays.
pub const MAPA_SASL: &str = "smtp_sasl_password_maps";

const MAPAS: &[&str] =
    &[MAPA_SASL, "transport_maps", "sender_dependent_default_transport_maps", "sender_dependent_relayhost_maps", "smtp_tls_policy_maps"];

const DOVECONF_23: &[&str] =
    &["protocols", "listen", "auth_mechanisms", "auth_username_format", "disable_plaintext_auth", "ssl", "ssl_min_protocol", "ssl_cert", "ssl_key", "mail_location"];
const DOVECONF_24: &[&str] = &[
    "protocols",
    "listen",
    "auth_mechanisms",
    "auth_username_format",
    "auth_allow_cleartext",
    "ssl",
    "ssl_min_protocol",
    "ssl_server",
    "mail_driver",
    "mail_path",
    "mail_inbox_path",
];

/// El script que lee todo lo que la sección necesita, de una vez.
pub fn cmd_estado() -> String {
    let s = |nombre: &str| format!("echo '@@{nombre}@@'");
    let mut lineas: Vec<String> = vec![
        "exec 2>/dev/null".to_owned(),
        s("postfix"),
        "command -v postconf".to_owned(),
        s("postconf"),
        format!("postconf {}", POSTCONF.join(" ")),
        s("postconf_n"),
        "postconf -n".to_owned(),
        s("master_m"),
        "postconf -M".to_owned(),
        s("master_p"),
        "postconf -P".to_owned(),
        // De cada parámetro se lee la primera tabla de archivo (hash:,
        // lmdb:, btree:, cdb:), la misma que el panel escribe: una tabla
        // de otro tipo (regexp:, mysql:) no se toca ni se lee.
        "set -f".to_owned(),
        format!("for p in {}; do", MAPAS.join(" ")),
        "  f=; for t in $(postconf -h \"$p\" | tr ',' ' '); do".to_owned(),
        "    case \"$t\" in hash:/*|lmdb:/*|btree:/*|cdb:/*) f=${t#*:}; break;; esac".to_owned(),
        "  done".to_owned(),
        "  [ -n \"$f\" ] && { echo \"@@mapa:$p@@\"; cat \"$f\"; echo; }".to_owned(),
        "done".to_owned(),
        "set +f".to_owned(),
        s("dovecot"),
        "command -v doveconf".to_owned(),
        s("dovecot_version"),
        "dovecot --version".to_owned(),
        s("doveconf"),
        format!("case \"$(dovecot --version)\" in 1.*|2.[0-3].*) doveconf {};; *) doveconf {};; esac", DOVECONF_23.join(" "), DOVECONF_24.join(" ")),
        s("doveconf_n"),
        "doveconf -n".to_owned(),
        "for f in /etc/dovecot/dovecot.conf /etc/dovecot/conf.d/*.conf /etc/dovecot/local.conf; do".to_owned(),
        "  [ -f \"$f\" ] && { echo \"@@dv:$f@@\"; cat \"$f\"; echo; }".to_owned(),
        "done".to_owned(),
        s("ext"),
        "ls /etc/dovecot/conf.d/ | grep '^auth-.*\\.conf\\.ext$'".to_owned(),
        s("usuarios_dovecot"),
        format!("[ -f {USUARIOS_DOVECOT} ] && echo si"),
        s("hostname"),
        "hostname -f || hostname".to_owned(),
        s("redes"),
        "ip -o addr show".to_owned(),
        s("usuarios"),
        "getent passwd | cut -d: -f1".to_owned(),
        s("grupos"),
        "getent group | cut -d: -f1".to_owned(),
        s("lda"),
        "for f in /usr/lib/dovecot/dovecot-lda /usr/libexec/dovecot/dovecot-lda /usr/lib/dovecot/deliver; do [ -x \"$f\" ] && echo \"$f\"; done".to_owned(),
        s("certificados"),
        "find /etc/ssl/certs /etc/pki/tls/certs /etc/dovecot -maxdepth 2 -type f \\( -name '*.pem' -o -name '*.crt' \\) ! -name 'ca-*' ! -name 'ca-bundle*'"
            .to_owned(),
        s("claves"),
        "find /etc/ssl/private /etc/pki/tls/private /etc/dovecot/private -maxdepth 1 -type f".to_owned(),
        certificados::cmd_listar_certificados(DIR_LETSENCRYPT),
        "for f in /etc/letsencrypt/renewal/*.conf; do".to_owned(),
        "  [ -f \"$f\" ] || continue".to_owned(),
        "  echo \"@@renov:$(basename \"$f\" .conf)@@\"".to_owned(),
        "  grep -E '^(authenticator|http01_port|dns_[a-z0-9_]+_(credentials|propagation_seconds)) *=' \"$f\"".to_owned(),
        "done".to_owned(),
        s("certbot"),
        "command -v certbot".to_owned(),
        s("complementos"),
        "command -v certbot >/dev/null && certbot plugins | sed -n 's/^\\* //p'".to_owned(),
        s("renovacion_auto"),
        "{ systemctl is-enabled certbot.timer; systemctl is-enabled snap.certbot.renew.timer; } | grep -q enabled && echo timer".to_owned(),
        "[ -f /etc/cron.d/certbot ] && echo cron".to_owned(),
        s("cron_d"),
        "[ -d /etc/cron.d ] && echo si".to_owned(),
        s("panel_cron"),
        format!("cat {CRON}"),
        s("panel"),
        format!("[ -f {HOOK_RENOVACION} ] && echo hook"),
        format!("[ -f {VIGIA} ] && echo vigia"),
        s("systemd"),
        "[ -d /run/systemd/system ] && echo si".to_owned(),
    ];
    for proveedor in PROVEEDORES {
        lineas.push(s(&format!("cred:{}", proveedor.clave)));
        lineas.push(format!("cat {}", citar(&proveedor.archivo())));
    }
    lineas.join("\n")
}

/// El texto con un único salto de línea al final (o vacío).
pub fn normal(texto: &str) -> String {
    let texto = texto.trim_end_matches('\n');
    if texto.is_empty() { String::new() } else { format!("{texto}\n") }
}

/// El contenedor dentro del cual corre el correo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnContenedor {
    pub id: String,
    pub nombre: String,
    /// El binario de Docker en el servidor.
    pub docker: String,
    /// Si Docker necesita sudo en el servidor.
    pub sudo: bool,
}

/// Lo que hay configurado en el servidor, leído de `cmd_estado`.
#[derive(Clone, PartialEq, Eq)]
pub struct Estado {
    pub contenedor: Option<EnContenedor>,
    pub postfix: bool,
    pub dovecot: bool,

    /// Los parámetros de Postfix, con sus valores por defecto.
    pub pc: Pares,
    /// Solo lo escrito en main.cf.
    pub explicitos: Pares,
    pub servicios: Vec<Servicio>,
    pub params_servicio: ParametrosServicio,
    /// El texto de cada tabla de búsqueda, por su parámetro.
    pub mapas: Pares,
    pub tipo_tabla: String,
    pub dir_postfix: String,
    pub cola: String,
    pub version_postfix: (u32, u32),
    /// Destino y "usuario:contraseña". Nunca sale de aquí hacia la interfaz.
    pub sasl: Pares,

    /// "2.3" o "2.4".
    pub version: &'static str,
    pub dc: Pares,
    pub dc_n: String,
    /// El texto de cada archivo de Dovecot, por su ruta.
    pub archivos: Pares,
    pub ext_auth: Vec<String>,
    pub hay_usuarios_dovecot: bool,

    pub hostname: String,
    pub redes: Vec<String>,
    pub usuarios: Vec<String>,
    pub grupos: Vec<String>,
    pub lda: String,
    pub certificados: Vec<String>,
    pub claves: Vec<String>,
    pub certs_le: Vec<Certificado>,
    /// Lo que dice el archivo de renovación de cada certificado.
    pub renovaciones: Vec<(String, Pares)>,
    pub certbot: bool,
    pub complementos: Vec<String>,
    pub renovacion_auto: bool,
    pub hay_cron_d: bool,
    pub cron_panel: String,
    pub hook: bool,
    pub vigia: bool,
    pub systemd: bool,
    /// El archivo de credenciales de cada proveedor DNS, por su clave.
    pub credenciales: Pares,

    // Lo que se mira en el servidor aunque se trabaje en un contenedor; lo
    // completa quien crea el estado.
    pub puerto80: Puerto80,
    pub certs_npm: Vec<Certificado>,
    pub aviso_npm: String,
}

impl std::fmt::Debug for Estado {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Estado")
            .field("contenedor", &self.contenedor)
            .field("postfix", &self.postfix)
            .field("dovecot", &self.dovecot)
            .field("pc", &self.pc)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl Drop for Estado {
    fn drop(&mut self) {
        for (_, credencial) in &mut self.sasl {
            secreto::borrar(credencial);
        }
        for (parametro, texto) in &mut self.mapas {
            if parametro == MAPA_SASL {
                secreto::borrar(texto);
            }
        }
        for (_, texto) in &mut self.credenciales {
            secreto::borrar(texto);
        }
    }
}

fn palabras(texto: &str) -> Vec<String> {
    texto.split_whitespace().map(str::to_owned).collect()
}

fn hay(texto: &str) -> bool {
    !texto.trim().is_empty()
}

impl Estado {
    pub fn leer(salida: &str, contenedor: Option<EnContenedor>) -> Estado {
        let mut s = formatos::secciones(salida);
        let estado = Self::de_secciones(&s, salida, contenedor);
        // Las secciones llevan las tablas con contraseñas y las
        // credenciales del proveedor DNS: no quedan en memoria.
        for (_, texto) in &mut s {
            crate::secreto::borrar(texto);
        }
        estado
    }

    fn de_secciones(s: &[(String, String)], salida: &str, contenedor: Option<EnContenedor>) -> Estado {
        let pc = formatos::leer_postconf(seccion(s, "postconf"));
        let o = |clave: &str, defecto: &str| valor(&pc, clave).filter(|v| !v.is_empty()).unwrap_or(defecto).to_owned();
        let mapas: Pares =
            MAPAS.iter().filter_map(|p| valor(s, &format!("mapa:{p}")).map(|texto| (p.to_string(), normal(texto)))).collect();
        let numeros: Vec<u32> = valor(&pc, "mail_version")
            .unwrap_or("")
            .split(|c: char| !c.is_ascii_digit())
            .filter(|n| !n.is_empty())
            .take(2)
            .filter_map(|n| n.parse().ok())
            .collect();
        let panel = palabras(seccion(s, "panel"));
        Estado {
            contenedor,
            postfix: hay(seccion(s, "postfix")),
            dovecot: hay(seccion(s, "dovecot")),
            explicitos: formatos::leer_postconf(seccion(s, "postconf_n")),
            servicios: formatos::leer_servicios(seccion(s, "master_m")),
            params_servicio: formatos::leer_parametros_servicio(seccion(s, "master_p")),
            tipo_tabla: o("default_database_type", "hash"),
            dir_postfix: o("config_directory", "/etc/postfix"),
            cola: o("queue_directory", "/var/spool/postfix"),
            version_postfix: (numeros.first().copied().unwrap_or(0), numeros.get(1).copied().unwrap_or(0)),
            sasl: formatos::leer_mapa(valor(&mapas, MAPA_SASL).unwrap_or("")),
            mapas,
            pc,
            version: formatos::version_dovecot(seccion(s, "dovecot_version")).unwrap_or("2.3"),
            dc: formatos::leer_doveconf(seccion(s, "doveconf")),
            dc_n: seccion(s, "doveconf_n").to_owned(),
            archivos: s.iter().filter_map(|(nombre, texto)| nombre.strip_prefix("dv:").map(|ruta| (ruta.to_owned(), normal(texto)))).collect(),
            ext_auth: palabras(seccion(s, "ext")),
            hay_usuarios_dovecot: hay(seccion(s, "usuarios_dovecot")),
            hostname: seccion(s, "hostname").trim().lines().next().unwrap_or("").to_owned(),
            redes: redes(seccion(s, "redes")),
            usuarios: palabras(seccion(s, "usuarios")),
            grupos: palabras(seccion(s, "grupos")),
            lda: seccion(s, "lda").split_whitespace().next().unwrap_or("").to_owned(),
            certificados: palabras(seccion(s, "certificados")),
            claves: palabras(seccion(s, "claves")),
            certs_le: certificados::leer_certificados(salida),
            renovaciones: s
                .iter()
                .filter_map(|(nombre, texto)| nombre.strip_prefix("renov:").map(|n| (n.to_owned(), formatos::leer_postconf(texto))))
                .collect(),
            certbot: hay(seccion(s, "certbot")),
            complementos: palabras(seccion(s, "complementos")),
            renovacion_auto: hay(seccion(s, "renovacion_auto")),
            hay_cron_d: hay(seccion(s, "cron_d")),
            cron_panel: normal(seccion(s, "panel_cron")),
            hook: panel.iter().any(|p| p == "hook"),
            vigia: panel.iter().any(|p| p == "vigia"),
            systemd: hay(seccion(s, "systemd")),
            credenciales: PROVEEDORES.iter().map(|p| (p.clave.to_owned(), seccion(s, &format!("cred:{}", p.clave)).to_owned())).collect(),
            puerto80: Puerto80::default(),
            certs_npm: Vec::new(),
            aviso_npm: String::new(),
        }
    }

    /// El valor del parámetro de Postfix; vacío si no está.
    pub fn param(&self, clave: &str) -> &str {
        valor(&self.pc, clave).unwrap_or("")
    }

    /// El valor del parámetro de Dovecot; vacío si no está.
    pub fn dove(&self, clave: &str) -> &str {
        valor(&self.dc, clave).unwrap_or("")
    }

    /// El texto del archivo de Dovecot, si se leyó.
    pub fn archivo(&self, ruta: &str) -> Option<&str> {
        valor(&self.archivos, ruta)
    }

    pub fn mapa(&self, parametro: &str) -> &str {
        valor(&self.mapas, parametro).unwrap_or("")
    }

    /// El archivo de credenciales del proveedor DNS.
    pub fn credencial(&self, proveedor: &str) -> &str {
        valor(&self.credenciales, proveedor).unwrap_or("")
    }

    pub fn faltan(&self) -> Vec<&'static str> {
        [("Postfix", self.postfix), ("Dovecot", self.dovecot)].into_iter().filter(|(_, hay)| !hay).map(|(nombre, _)| nombre).collect()
    }

    /// El mensaje para cuando falta Postfix o Dovecot.
    pub fn sin_servicios(&self) -> Option<String> {
        let faltan = self.faltan();
        if faltan.is_empty() {
            return None;
        }
        let mut paquetes = Vec::new();
        if !self.postfix {
            paquetes.push("postfix");
        }
        if !self.dovecot {
            paquetes.push("dovecot-imapd y dovecot-lmtpd, o dovecot");
        }
        Some(format!(
            "En el servidor no está instalado {}.\n\nInstálelo desde el Administrador de programas (paquetes {}) y vuelva a esta pantalla.",
            faltan.join(" ni "),
            paquetes.join(", ")
        ))
    }

    pub fn v24(&self) -> bool {
        self.version == "2.4"
    }
}

/// La red de una dirección con prefijo, en formato Postfix; `None` si no
/// se entiende o es de bucle local o de enlace local.
fn red_de(direccion: &str) -> Option<String> {
    let (ip, prefijo) = match direccion.split_once('/') {
        Some((ip, prefijo)) => (ip, Some(prefijo.parse::<u32>().ok()?)),
        None => (direccion, None),
    };
    match ip.parse::<IpAddr>().ok()? {
        IpAddr::V4(ip) => {
            let prefijo = prefijo.unwrap_or(32);
            if prefijo > 32 {
                return None;
            }
            let mascara = if prefijo == 0 { 0 } else { u32::MAX << (32 - prefijo) };
            let red = Ipv4Addr::from(u32::from(ip) & mascara);
            (!red.is_loopback() && !red.is_link_local()).then(|| format!("{red}/{prefijo}"))
        }
        IpAddr::V6(ip) => {
            let prefijo = prefijo.unwrap_or(128);
            if prefijo > 128 {
                return None;
            }
            let mascara = if prefijo == 0 { 0 } else { u128::MAX << (128 - prefijo) };
            let red = Ipv6Addr::from(u128::from(ip) & mascara);
            let enlace_local = red.segments()[0] & 0xffc0 == 0xfe80;
            (!red.is_loopback() && !enlace_local).then(|| format!("[{red}]/{prefijo}"))
        }
    }
}

/// Las redes a las que está conectado el servidor, en formato Postfix, de
/// lo que imprime `ip -o addr show`.
pub fn redes(texto: &str) -> Vec<String> {
    let mut redes = vec!["127.0.0.0/8".to_owned(), "[::1]/128".to_owned()];
    for linea in texto.lines() {
        let partes: Vec<&str> = linea.split_whitespace().collect();
        for familia in ["inet", "inet6"] {
            let Some(direccion) = partes.iter().position(|p| *p == familia).and_then(|lugar| partes.get(lugar + 1)) else { continue };
            if let Some(red) = red_de(direccion)
                && !redes.contains(&red)
            {
                redes.push(red);
            }
        }
    }
    redes
}
