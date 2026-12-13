//! Certificados TLS del correo: las tablas (proveedores DNS, proxies
//! conocidos, los scripts que instala el panel), quién ocupa el puerto 80,
//! qué certificados hay y cómo pedirle uno a certbot.
//!
//! Cada proveedor DNS dice qué complemento de certbot lo maneja, en qué
//! paquete viene y qué datos pide; agregar otro es agregar una fila.

use std::net::IpAddr;

use super::formatos::{self, Pares};
use crate::shell::citar;

pub const TIEMPO_PUERTO80: u64 = 60;
/// Lo que certbot puede estar sin decir nada (espera la propagación DNS).
pub const TIEMPO_CERTBOT: u64 = 900;

pub const DIR_LETSENCRYPT: &str = "/etc/letsencrypt";

// --- Proveedores DNS -------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoDato {
    Texto,
    Secreto,
    Opciones(&'static [(&'static str, &'static str)]),
}

/// Un dato que pide el proveedor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dato {
    pub dato: &'static str,
    pub etiqueta: &'static str,
    pub tipo: TipoDato,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Proveedor {
    pub clave: &'static str,
    pub nombre: &'static str,
    /// El autenticador de certbot: dns-cloudflare, dns-ovh...
    pub complemento: &'static str,
    /// El paquete de Debian y de Fedora/RHEL (se llaman igual).
    pub paquete: &'static str,
    pub campos: &'static [Dato],
    /// Route 53 no lee un archivo de credenciales propio: usa la
    /// configuración de AWS de root.
    pub aws: bool,
    /// Route 53 no admite elegir la espera de propagación: la calcula.
    pub propagacion: bool,
}

impl Proveedor {
    /// La clave del campo del formulario para ese dato.
    pub fn clave_campo(&self, dato: &str) -> String {
        format!("dns_{}_{dato}", self.clave)
    }

    pub fn archivo(&self) -> String {
        if self.aws { "/root/.aws/credentials".to_owned() } else { format!("/etc/letsencrypt/panel-correo-{}.ini", self.clave) }
    }

    /// El nombre del dato en el archivo de credenciales.
    pub fn parametro(&self, dato: &str) -> String {
        if self.aws { dato.to_owned() } else { format!("{}_{dato}", self.complemento.replace('-', "_")) }
    }
}

const fn secreto(dato: &'static str, etiqueta: &'static str) -> Dato {
    Dato { dato, etiqueta, tipo: TipoDato::Secreto }
}

const fn texto(dato: &'static str, etiqueta: &'static str) -> Dato {
    Dato { dato, etiqueta, tipo: TipoDato::Texto }
}

pub const PROVEEDORES: &[Proveedor] = &[
    Proveedor {
        clave: "cloudflare",
        nombre: "Cloudflare",
        complemento: "dns-cloudflare",
        paquete: "python3-certbot-dns-cloudflare",
        campos: &[secreto("api_token", "Token de la API (permiso Zone › DNS › Edit)")],
        aws: false,
        propagacion: true,
    },
    Proveedor {
        clave: "digitalocean",
        nombre: "DigitalOcean",
        complemento: "dns-digitalocean",
        paquete: "python3-certbot-dns-digitalocean",
        campos: &[secreto("token", "Token de acceso personal (con escritura)")],
        aws: false,
        propagacion: true,
    },
    Proveedor {
        clave: "ovh",
        nombre: "OVH",
        complemento: "dns-ovh",
        paquete: "python3-certbot-dns-ovh",
        campos: &[
            Dato {
                dato: "endpoint",
                etiqueta: "Región de la API",
                tipo: TipoDato::Opciones(&[("ovh-eu", "Europa (ovh-eu)"), ("ovh-ca", "Canadá (ovh-ca)"), ("ovh-us", "Estados Unidos (ovh-us)")]),
            },
            texto("application_key", "Application key"),
            secreto("application_secret", "Application secret"),
            secreto("consumer_key", "Consumer key"),
        ],
        aws: false,
        propagacion: true,
    },
    Proveedor {
        clave: "route53",
        nombre: "Amazon Route 53",
        complemento: "dns-route53",
        paquete: "python3-certbot-dns-route53",
        campos: &[texto("aws_access_key_id", "Access key ID"), secreto("aws_secret_access_key", "Secret access key")],
        aws: true,
        propagacion: false,
    },
];

pub fn proveedor(clave: &str) -> Option<&'static Proveedor> {
    PROVEEDORES.iter().find(|p| p.clave == clave)
}

// --- Quién ocupa el puerto 80 ---------------------------------------------

/// (fragmento de la imagen o del proceso, nombre para mostrar, es NPM)
const PROXIES: &[(&str, &str, bool)] = &[
    ("nginx-proxy-manager", "Nginx Proxy Manager", true),
    ("traefik", "Traefik", false),
    ("caddy", "Caddy", false),
    ("haproxy", "HAProxy", false),
    ("nginx", "nginx", false),
    ("httpd", "Apache", false),
    ("apache", "Apache", false),
    ("lighttpd", "lighttpd", false),
];

/// (nombre, es NPM) del proxy que aparece en el texto.
pub fn reconocer_proxy(texto: &str) -> Option<(&'static str, bool)> {
    let texto = texto.to_lowercase();
    PROXIES.iter().find(|(fragmento, _, _)| texto.contains(fragmento)).map(|(_, nombre, npm)| (*nombre, *npm))
}

// --- Archivos que instala el panel ----------------------------------------

pub const HOOK_RENOVACION: &str = "/etc/letsencrypt/renewal-hooks/deploy/panel-correo.sh";
pub const VIGIA: &str = "/usr/local/sbin/panel-correo-certificado";
pub const HUELLA: &str = "/var/lib/panel-correo/huella";
pub const CRON: &str = "/etc/cron.d/panel-correo";
pub const MARCA_CRON: &str = "# panel-correo";

pub const TEXTO_HOOK: &str = "#!/bin/sh
# Instalado por el Panel de Administración: después de renovar un
# certificado, Postfix y Dovecot vuelven a leerlo.
postfix reload >/dev/null 2>&1
doveadm reload >/dev/null 2>&1
exit 0
";

/// El script que recarga Postfix y Dovecot cuando cambia el certificado.
///
/// Sirve para el certificado de Nginx Proxy Manager: lo renueva NPM, no
/// nuestro certbot, así que nadie avisa. El script compara la huella con la
/// anterior y, si cambió, recarga.
pub fn texto_vigia(certificado: &str) -> String {
    // La ruta viene del servidor (un volumen de Docker): va entre comillas
    // simples, con las suyas escapadas.
    let certificado = certificado.replace('\'', "'\"'\"'");
    format!(
        "#!/bin/sh
# Instalado por el Panel de Administración: recarga Postfix y Dovecot
# cuando cambia el certificado (lo renueva Nginx Proxy Manager).
cert='{certificado}'
estado='{HUELLA}'
nueva=$(sha256sum \"$cert\" 2>/dev/null | cut -d' ' -f1)
[ -n \"$nueva\" ] || exit 0
[ \"$nueva\" = \"$(cat \"$estado\" 2>/dev/null)\" ] && exit 0
mkdir -p \"$(dirname \"$estado\")\"
echo \"$nueva\" > \"$estado\"
postfix reload >/dev/null 2>&1
doveadm reload >/dev/null 2>&1
exit 0
"
    )
}

// --- El puerto 80 ------------------------------------------------------------

/// Lo que se sabe del puerto 80 del servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Puerto80 {
    pub ocupado: bool,
    /// Texto para mostrar: "el contenedor «proxy» (Nginx Proxy Manager)".
    pub quien: String,
    /// Nombre del proxy reconocido.
    pub proxy: Option<&'static str>,
    /// Nombre del contenedor de NPM, si lo hay.
    pub npm: Option<String>,
    /// Direcciones del servidor.
    pub ips: Vec<String>,
    pub sin_docker: bool,
    /// Si el contenedor en el que se trabaja recibe el puerto 80.
    pub contenedor_publica: bool,
}

impl Default for Puerto80 {
    fn default() -> Self {
        Puerto80 { ocupado: false, quien: String::new(), proxy: None, npm: None, ips: Vec::new(), sin_docker: true, contenedor_publica: false }
    }
}

/// El script que mira el puerto 80 y los contenedores del servidor.
pub fn cmd_puerto80(docker: &str, contenedor_id: Option<&str>) -> String {
    let d = citar(docker);
    let mut partes = vec![
        "exec 2>/dev/null".to_owned(),
        "echo '@@escucha@@'".to_owned(),
        "ss -Hltnp 'sport = :80' || ss -Hltn 'sport = :80' || netstat -ltnp | awk '$4 ~ /:80$/'".to_owned(),
        "echo '@@ips@@'".to_owned(),
        "hostname -I || hostname -i".to_owned(),
        "echo '@@docker@@'".to_owned(),
        format!("{d} ps --format '{{{{.Names}}}}\t{{{{.Image}}}}\t{{{{.Ports}}}}'"),
    ];
    if let Some(id) = contenedor_id {
        let c = citar(id);
        partes.push("echo '@@publica@@'".to_owned());
        partes.push(format!("{d} port {c} 80/tcp"));
        partes.push(format!("{d} inspect -f '{{{{.HostConfig.NetworkMode}}}}' {c}"));
    }
    partes.join("\n")
}

/// El programa que escucha, de `users:(("nombre",...` de `ss`.
fn proceso_de(escucha: &str) -> Option<&str> {
    let resto = &escucha[escucha.find("users:((\"")? + "users:((\"".len()..];
    let nombre = &resto[..resto.find('"')?];
    (!nombre.is_empty()).then_some(nombre)
}

pub fn leer_puerto80(salida: &str) -> Puerto80 {
    let s = formatos::secciones(salida);
    let mut p = Puerto80::default();
    let escucha = formatos::seccion(&s, "escucha").trim();
    p.ocupado = !escucha.is_empty();
    p.ips = formatos::seccion(&s, "ips").split_whitespace().filter(|ip| !ip.starts_with("127.") && *ip != "::1").map(str::to_owned).collect();

    let contenedores: Vec<Vec<&str>> =
        formatos::seccion(&s, "docker").lines().filter(|l| l.matches('\t').count() >= 2).map(|l| l.splitn(3, '\t').collect()).collect();
    p.sin_docker = contenedores.is_empty();
    for contenedor in &contenedores {
        let (nombre, imagen, puertos) = (contenedor[0], contenedor[1], contenedor[2]);
        let reconocido = reconocer_proxy(imagen);
        if reconocido.is_some_and(|(_, npm)| npm) {
            p.npm = Some(nombre.to_owned());
        }
        if puertos.contains(":80->") {
            p.ocupado = true;
            p.proxy = reconocido.map(|(proxy, _)| proxy);
            p.quien = match reconocido {
                Some((proxy, _)) => format!("el contenedor «{nombre}» ({proxy})"),
                None => format!("el contenedor «{nombre}» (imagen {imagen})"),
            };
        }
    }
    if p.ocupado && p.quien.is_empty() {
        match proceso_de(escucha) {
            Some(proceso) => {
                let reconocido = reconocer_proxy(proceso);
                p.proxy = reconocido.map(|(proxy, _)| proxy);
                p.quien = format!("el programa {proceso}{}", reconocido.map(|(proxy, _)| format!(" ({proxy})")).unwrap_or_default());
            }
            None => p.quien = "otro programa".to_owned(),
        }
    }

    // `docker port` da "0.0.0.0:80" si publica el 80 del servidor; la red
    // "host" comparte los puertos del servidor directamente.
    p.contenedor_publica = formatos::seccion(&s, "publica").lines().map(str::trim).any(|l| l.ends_with(":80") || l == "host");
    p
}

/// Lo que se le dice al usuario sobre el puerto 80.
pub fn texto_puerto80(p: &Puerto80, en_contenedor: bool) -> String {
    if !p.ocupado {
        let mut texto = "El puerto 80 del servidor está libre: certbot puede usarlo.".to_owned();
        if en_contenedor && !p.contenedor_publica {
            texto += " Pero el contenedor no recibe el puerto 80 del servidor: para usarlo directamente habría que publicarlo (-p 80:80).";
        }
        return texto;
    }
    let mut texto = format!("El puerto 80 lo ocupa {}.", p.quien);
    texto += if p.npm.is_some() {
        " Certbot no puede usarlo directamente: elija el proxy inverso, el desafío DNS o el certificado que ya renueva Nginx Proxy Manager."
    } else {
        " Certbot no puede usarlo directamente: elija el proxy inverso o el desafío DNS."
    };
    texto
}

/// Los pasos para que el proxy le pase los desafíos a certbot.
///
/// `{dominios_cert}` y `{puerto_certbot}` los completa el formulario con lo
/// que haya en esos campos.
pub fn instrucciones_proxy(p: &Puerto80, contenedor: Option<&str>) -> String {
    // A dónde tiene que reenviar el proxy los desafíos.
    let destino = match contenedor {
        Some(nombre) => nombre,
        None => p.ips.first().map_or("la IP de este servidor", String::as_str),
    };
    let extra = contenedor
        .map(|nombre| {
            format!(
                "\n\nEl correo corre en el contenedor «{nombre}». El proxy lo alcanza por su nombre si los dos comparten una red de Docker; si no, \
                 use la IP del servidor y publique el puerto de certbot en el contenedor."
            )
        })
        .unwrap_or_default();
    if p.npm.is_some() {
        return format!(
            "En Nginx Proxy Manager:\n\
             1. Hosts › Proxy Hosts › Add Proxy Host.\n\
             2. Domain Names: {{dominios_cert}}.\n\
             3. Scheme: http. Forward Hostname / IP: {destino}. Forward Port: {{puerto_certbot}}.\n\
             4. En la pestaña SSL deje «None»: sin certificado.\n\
             5. Guarde y pulse «Obtener certificado ahora».\n\n\
             Si ese nombre ya tiene en NPM un certificado de Let's Encrypt, NPM atiende él mismo los desafíos y el reenvío no llega a certbot: en \
             ese caso elija «El certificado que ya renueva Nginx Proxy Manager».{extra}"
        );
    }
    let nombre = p.proxy.unwrap_or("el proxy inverso");
    format!(
        "En {nombre}, reenvíe las peticiones a http://{{dominios_cert}}/.well-known/acme-challenge/ hacia http://{destino}:{{puerto_certbot}}. Con \
         nginx, por ejemplo:\n\n\
         location ^~ /.well-known/acme-challenge/ {{\n    proxy_pass http://{destino}:{{puerto_certbot}};\n}}\n\n\
         Después pulse «Obtener certificado ahora».{extra}"
    )
}

// --- Certificados de Nginx Proxy Manager ---------------------------------

/// Los volúmenes de un contenedor: destino y origen, uno por línea.
pub fn cmd_montajes(docker: &str, contenedor: &str) -> String {
    format!("{} inspect -f '{{{{range .Mounts}}}}{{{{.Destination}}}}\t{{{{.Source}}}}{{{{\"\\n\"}}}}{{{{end}}}}' {}", citar(docker), citar(contenedor))
}

/// (destino, origen) de `cmd_montajes`.
pub fn leer_montajes(salida: &str) -> Pares {
    salida.lines().filter_map(|l| l.split_once('\t')).map(|(dentro, fuera)| (dentro.to_owned(), fuera.to_owned())).collect()
}

/// La carpeta del servidor montada en `destino` del contenedor.
pub fn origen_de(montajes: &[(String, String)], destino: &str) -> Option<String> {
    montajes.iter().find(|(dentro, _)| dentro.trim_end_matches('/') == destino).map(|(_, fuera)| fuera.clone())
}

/// Dónde se ve `ruta_servidor` desde el contenedor, si se ve.
pub fn ruta_dentro(montajes: &[(String, String)], ruta_servidor: &str) -> Option<String> {
    let mut ordenados: Vec<&(String, String)> = montajes.iter().collect();
    ordenados.sort_by_key(|(_, fuera)| std::cmp::Reverse(fuera.len()));
    ordenados.into_iter().find_map(|(dentro, fuera)| {
        let fuera = fuera.trim_end_matches('/');
        let resto = ruta_servidor.strip_prefix(fuera)?;
        (resto.is_empty() || resto.starts_with('/')).then(|| format!("{}{resto}", dentro.trim_end_matches('/')))
    })
}

/// Los certificados de una carpeta live/ de Let's Encrypt, con sus datos.
pub fn cmd_listar_certificados(carpeta: &str) -> String {
    format!(
        "exec 2>/dev/null\n\
         for d in {}/live/*/; do\n  \
         f=\"$d\"fullchain.pem\n  \
         [ -f \"$f\" ] || continue\n  \
         echo \"@@cert:$d@@\"\n  \
         openssl x509 -in \"$f\" -noout -enddate\n  \
         openssl x509 -in \"$f\" -noout -text | grep -o 'DNS:[^,]*'\n\
         done",
        citar(carpeta.trim_end_matches('/'))
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificado {
    pub carpeta: String,
    pub dominios: Vec<String>,
    pub vence: String,
}

impl Certificado {
    pub fn nombre(&self) -> &str {
        self.carpeta.rsplit('/').next().unwrap_or("")
    }

    pub fn cert(&self) -> String {
        format!("{}/fullchain.pem", self.carpeta)
    }

    pub fn clave(&self) -> String {
        format!("{}/privkey.pem", self.carpeta)
    }

    pub fn etiqueta(&self) -> String {
        let dominios = if self.dominios.is_empty() { "sin nombre".to_owned() } else { self.dominios.join(", ") };
        let vence = if self.vence.is_empty() { String::new() } else { format!(" (vence {})", self.vence) };
        format!("{}: {dominios}{vence}", self.nombre())
    }
}

/// Los certificados de la salida de `cmd_listar_certificados`.
pub fn leer_certificados(salida: &str) -> Vec<Certificado> {
    formatos::secciones(salida)
        .iter()
        .filter_map(|(nombre, texto)| {
            let carpeta = nombre.strip_prefix("cert:")?;
            let dominios = texto.lines().filter_map(|l| l.trim().strip_prefix("DNS:")).map(str::to_owned).collect();
            let vence = texto.lines().filter_map(|l| l.strip_prefix("notAfter=")).next_back().map(|v| v.trim().to_owned()).unwrap_or_default();
            Some(Certificado { carpeta: carpeta.trim_end_matches('/').to_owned(), dominios, vence })
        })
        .collect()
}

// --- Validación ------------------------------------------------------------

/// Una parte de un nombre de dominio: letras, dígitos y guiones, sin guion
/// en las puntas, de 1 a 63 caracteres.
pub(crate) fn etiqueta_dns(texto: &str) -> bool {
    let bytes = texto.as_bytes();
    (1..=63).contains(&bytes.len())
        && bytes.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        && bytes[0] != b'-'
        && bytes[bytes.len() - 1] != b'-'
}

/// Un nombre de dominio completo, con comodín delante o sin él.
fn nombre_dns(texto: &str) -> bool {
    let texto = texto.strip_prefix("*.").unwrap_or(texto);
    let partes: Vec<&str> = texto.split('.').collect();
    let Some((ultima, resto)) = partes.split_last() else { return false };
    !resto.is_empty() && resto.iter().all(|parte| etiqueta_dns(parte)) && (2..=63).contains(&ultima.len()) && ultima.bytes().all(|b| b.is_ascii_alphabetic())
}

pub fn correo_valido(texto: &str) -> bool {
    let Some((local, dominio)) = texto.split_once('@') else { return false };
    let limpio = |parte: &str| !parte.is_empty() && !parte.contains('@') && !parte.contains(char::is_whitespace);
    // Un punto con algo delante y algo detrás.
    limpio(local) && limpio(dominio) && dominio.char_indices().any(|(i, c)| c == '.' && i > 0 && i + 1 < dominio.len())
}

pub fn dominios_de(texto: &str) -> Vec<String> {
    texto.split(|c: char| c.is_whitespace() || c == ',').filter(|d| !d.is_empty()).map(str::to_lowercase).collect()
}

/// El error de la lista de dominios del certificado, si lo hay.
pub fn validar_dominios(texto: &str, con_comodin: bool) -> Option<String> {
    let dominios = dominios_de(texto);
    if dominios.is_empty() {
        return Some("Indique al menos un dominio para el certificado.".to_owned());
    }
    for dominio in dominios {
        if !nombre_dns(&dominio) {
            return Some(format!("«{dominio}» no es un nombre de dominio válido."));
        }
        if dominio.starts_with("*.") && !con_comodin {
            return Some(format!("«{dominio}» es un comodín: solo se puede obtener con el desafío DNS."));
        }
    }
    None
}

pub fn validar_ip(texto: &str) -> bool {
    texto.parse::<IpAddr>().is_ok()
}

/// El nombre con que certbot guarda el certificado: el primer dominio.
pub fn nombre_certificado(dominios: &str) -> String {
    dominios_de(dominios).first().map(|primero| primero.strip_prefix("*.").unwrap_or(primero).to_owned()).unwrap_or_default()
}

/// (certificado, clave) del certificado que obtiene certbot.
pub fn rutas_certbot(dominios: &str) -> (String, String) {
    let carpeta = format!("{DIR_LETSENCRYPT}/live/{}", nombre_certificado(dominios));
    (format!("{carpeta}/fullchain.pem"), format!("{carpeta}/privkey.pem"))
}

// --- certbot ---------------------------------------------------------------

/// La orden de certbot para obtener (o renovar ya) el certificado.
pub fn cmd_certbot(metodo: &str, dominios: &str, email: &str, puerto: &str, proveedor: Option<&Proveedor>, propagacion: Option<&str>) -> String {
    let mut partes: Vec<String> =
        ["certbot", "certonly", "--non-interactive", "--agree-tos", "--keep-until-expiring", "--expand", "--cert-name"].map(str::to_owned).to_vec();
    partes.push(nombre_certificado(dominios));
    if email.is_empty() {
        partes.push("--register-unsafely-without-email".to_owned());
    } else {
        partes.extend(["-m".to_owned(), email.to_owned()]);
    }
    match (metodo, proveedor) {
        ("standalone", _) => partes.extend(["--standalone", "--preferred-challenges", "http"].map(str::to_owned)),
        ("proxy", _) => {
            partes.extend(["--standalone", "--preferred-challenges", "http", "--http-01-port"].map(str::to_owned));
            partes.push(puerto.to_owned());
        }
        ("dns", Some(proveedor)) => {
            partes.extend(["--authenticator".to_owned(), proveedor.complemento.to_owned()]);
            if !proveedor.aws {
                partes.extend([format!("--{}-credentials", proveedor.complemento), proveedor.archivo()]);
            }
            if let Some(espera) = propagacion.filter(|espera| proveedor.propagacion && !espera.is_empty()) {
                partes.extend([format!("--{}-propagation-seconds", proveedor.complemento), espera.to_owned()]);
            }
        }
        _ => {}
    }
    for dominio in dominios_de(dominios) {
        partes.extend(["-d".to_owned(), dominio]);
    }
    partes.iter().map(|parte| citar(parte)).collect::<Vec<_>>().join(" ")
}

fn dato<'a>(datos: &'a [(String, String)], nombre: &str) -> &'a str {
    formatos::valor(datos, nombre).unwrap_or("")
}

/// El archivo de credenciales del proveedor, con los datos dados.
pub fn texto_credenciales(proveedor: &Proveedor, datos: &[(String, String)]) -> String {
    let mut lineas = vec![if proveedor.aws {
        "[default]".to_owned()
    } else {
        format!("# Credenciales de certbot para el desafío DNS ({}). Instalado por el Panel de Administración.", proveedor.nombre)
    }];
    lineas.extend(proveedor.campos.iter().map(|campo| format!("{} = {}", proveedor.parametro(campo.dato), dato(datos, campo.dato))));
    lineas.join("\n") + "\n"
}

/// Los datos del archivo de credenciales del proveedor.
pub fn leer_credenciales(proveedor: &Proveedor, texto: &str) -> Pares {
    let mut valores = Pares::new();
    for linea in texto.lines() {
        let limpia = linea.trim_start();
        if limpia.starts_with('#') || limpia.starts_with('[') {
            continue;
        }
        let Some((clave, valor)) = linea.split_once('=') else { continue };
        for campo in proveedor.campos {
            if clave.trim() == proveedor.parametro(campo.dato) {
                valores.retain(|(dato, _)| dato != campo.dato);
                valores.push((campo.dato.to_owned(), valor.trim().to_owned()));
            }
        }
    }
    valores
}

// --- Tarea periódica ------------------------------------------------------

/// Una línea de cron del panel; `con_usuario` para /etc/cron.d.
pub fn linea_cron(orden: &str, con_usuario: bool) -> String {
    format!("*/30 * * * * {}{orden} {MARCA_CRON}", if con_usuario { "root " } else { "" })
}

pub fn linea_cron_renovar(orden: &str, con_usuario: bool) -> String {
    format!("17 3,15 * * * {}{orden} {MARCA_CRON}", if con_usuario { "root " } else { "" })
}

/// El archivo /etc/cron.d del panel.
pub fn cron_d(lineas: &[String]) -> String {
    let mut texto =
        "# Instalado por el Panel de Administración (correo).\nSHELL=/bin/sh\nPATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\n".to_owned();
    for linea in lineas {
        texto += linea;
        texto.push('\n');
    }
    texto
}

/// El crontab del usuario con las líneas del panel reemplazadas.
pub fn crontab_con(actual: &str, lineas: &[String], marca: &str) -> String {
    let mut todas: Vec<&str> = actual.lines().filter(|l| !l.trim_end().ends_with(marca)).collect();
    todas.extend(lineas.iter().map(String::as_str));
    format!("{}\n", todas.join("\n").trim_matches('\n'))
}

#[cfg(test)]
mod tests;
