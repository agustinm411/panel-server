//! De lo que tiene el servidor a los valores de los campos, las opciones
//! que dependen de él y los textos que explican lo que se detectó.

use super::certificados::{self, PROVEEDORES, TipoDato};
use super::esquema::{self, ESCUCHAR, Fuente, Opciones, PUERTOS_CERTBOT};
use super::estado::{DOVECOT_CONF, Estado, TRANSPORTE_TLS, conf_d};
use super::formatos::{self, Pares, valor};
use super::valores::{Relay, Valor, Valores};

/// Los orígenes de usuarios que el panel activa y desactiva en 10-auth.conf.
pub const INCLUDES_AUTH: &[(&str, &str)] = &[
    ("sistema", "auth-system.conf.ext"),
    ("archivo", "auth-passwdfile.conf.ext"),
    ("sql", "auth-sql.conf.ext"),
    ("ldap", "auth-ldap.conf.ext"),
    ("checkpassword", "auth-checkpassword.conf.ext"),
    ("static", "auth-static.conf.ext"),
];

pub const BLOQUE_SOCKETS: &str = "sockets para Postfix";

/// El nombre con que está (o va a estar) el servicio del puerto 465.
///
/// Postfix 3.5 lo llama "submissions"; antes, "smtps". Se respeta el que ya
/// haya en master.cf.
pub fn servicio_smtps(e: &Estado) -> &'static str {
    if formatos::servicio(&e.servicios, "submissions", "inet").is_some() { "submissions" } else { "smtps" }
}

fn exige_auth(parametros: &[(String, String)]) -> bool {
    if valor(parametros, "smtpd_sasl_auth_enable") != Some("yes") {
        return false;
    }
    ["smtpd_client_restrictions", "smtpd_relay_restrictions", "smtpd_recipient_restrictions"].iter().any(|clave| {
        let lista = formatos::lista_postfix(valor(parametros, clave).unwrap_or(""));
        lista.iter().any(|r| r == "permit_sasl_authenticated") && lista.last().is_some_and(|ultima| ultima == "reject")
    })
}

fn tls_minimo(valor: &str) -> &'static str {
    if valor.contains(">=TLSv1.3") || valor.contains("!TLSv1.2") { "TLSv1.3" } else { "TLSv1.2" }
}

/// El nombre del certificado de Let's Encrypt al que apunta la ruta.
fn nombre_le(cert: &str) -> Option<&str> {
    let (nombre, _) = cert.strip_prefix("/etc/letsencrypt/live/")?.split_once('/')?;
    (!nombre.is_empty()).then_some(nombre)
}

/// Cómo se obtiene hoy el certificado que usa Postfix, y sus datos.
fn metodo_actual(e: &Estado, cert: &str) -> (&'static str, Pares) {
    let mut datos = Pares::new();
    if let Some(nombre) = nombre_le(cert)
        && let Some((_, renov)) = e.renovaciones.iter().find(|(n, _)| n == nombre)
    {
        let autenticador = valor(renov, "authenticator").unwrap_or("");
        for le in e.certs_le.iter().filter(|le| le.nombre() == nombre) {
            datos.retain(|(clave, _)| clave != "dominios_cert");
            datos.push(("dominios_cert".to_owned(), le.dominios.join(", ")));
        }
        if autenticador == "standalone" {
            let puerto = valor(renov, "http01_port").unwrap_or("80");
            if !puerto.is_empty() && puerto != "80" {
                datos.push(("puerto_certbot".to_owned(), puerto.to_owned()));
                return ("proxy", datos);
            }
            return ("standalone", datos);
        }
        if autenticador.starts_with("dns-") {
            for p in PROVEEDORES.iter().filter(|p| p.complemento == autenticador) {
                datos.push(("proveedor_dns".to_owned(), p.clave.to_owned()));
                let espera = valor(renov, &format!("{}_propagation_seconds", autenticador.replace('-', "_"))).unwrap_or("");
                if !espera.is_empty() {
                    datos.push(("propagacion_dns".to_owned(), espera.to_owned()));
                }
            }
            return ("dns", datos);
        }
    }
    if let Some(npm) = e.certs_npm.iter().find(|npm| npm.cert() == cert) {
        datos.push(("cert_npm".to_owned(), npm.cert()));
        return ("npm", datos);
    }
    if !cert.is_empty() {
        return ("propio", datos);
    }
    // Sin certificado todavía: se propone lo que el puerto 80 permite.
    let p = &e.puerto80;
    if p.npm.is_some() && !e.certs_npm.is_empty() {
        return ("npm", datos);
    }
    if p.ocupado || (e.contenedor.is_some() && !p.contenedor_publica) {
        return (if p.ocupado { "proxy" } else { "dns" }, datos);
    }
    ("standalone", datos)
}

/// Las entradas de transport_maps que mandan un dominio a un relay.
pub fn entradas_relay_transporte(e: &Estado) -> Pares {
    formatos::leer_mapa(e.mapa("transport_maps"))
        .into_iter()
        .filter(|(_, valor)| {
            let (transporte, nexthop) = valor.split_once(':').unwrap_or((valor, ""));
            ["smtp", "relay", TRANSPORTE_TLS].contains(&transporte) && nexthop.starts_with('[')
        })
        .collect()
}

/// Un relay mientras se lo va armando con lo que hay en Postfix.
struct Encontrado {
    uso: &'static str,
    host: String,
    puerto: String,
    tls: bool,
    aplica: Vec<String>,
    dominios: Vec<String>,
}

/// (modo, criterios, relays) de lo que hay en Postfix.
///
/// Solo cuenta lo escrito en main.cf: los valores por defecto de estos
/// parámetros son variables ($fallback_relay), no relays.
pub fn leer_relays(e: &Estado) -> (&'static str, Vec<String>, Vec<Relay>) {
    let pc = &e.explicitos;
    let o = |clave: &str| valor(pc, clave).unwrap_or("");
    let mut relays: Vec<Encontrado> = Vec::new();

    fn relay<'a>(relays: &'a mut Vec<Encontrado>, nexthop: &str, uso: &'static str, transporte: &str) -> Option<&'a mut Encontrado> {
        let (host, puerto) = formatos::leer_nexthop(nexthop)?;
        let lugar = relays.iter().position(|r| r.host == host && r.puerto == puerto && r.uso == uso).unwrap_or_else(|| {
            relays.push(Encontrado { uso, host, puerto, tls: transporte == TRANSPORTE_TLS, aplica: Vec::new(), dominios: Vec::new() });
            relays.len() - 1
        });
        Some(&mut relays[lugar])
    }

    let transporte_defecto = o("default_transport");
    if let Some(nexthop) = transporte_defecto.strip_prefix(TRANSPORTE_TLS).and_then(|resto| resto.strip_prefix(':')) {
        relay(&mut relays, nexthop, "principal", TRANSPORTE_TLS);
    } else if !o("relayhost").is_empty() {
        relay(&mut relays, o("relayhost"), "principal", "smtp");
    }

    for (mapa, con_transporte) in [("sender_dependent_default_transport_maps", true), ("sender_dependent_relayhost_maps", false)] {
        for (remitente, destino) in formatos::leer_mapa(e.mapa(mapa)) {
            let (transporte, nexthop) = if con_transporte { destino.split_once(':').unwrap_or((&destino, "")) } else { ("smtp", destino.as_str()) };
            if let Some(r) = relay(&mut relays, nexthop, "remitente", transporte) {
                r.aplica.push(remitente);
            }
        }
    }

    for (dominio, destino) in entradas_relay_transporte(e) {
        let (transporte, nexthop) = destino.split_once(':').unwrap_or((&destino, ""));
        if let Some(r) = relay(&mut relays, nexthop, "destino", transporte) {
            r.dominios.push(dominio);
        }
    }

    if let Some(respaldo) = formatos::lista_postfix(o("smtp_fallback_relay")).first() {
        relay(&mut relays, respaldo, "respaldo", "smtp");
    }

    let politica = formatos::leer_mapa(e.mapa("smtp_tls_policy_maps"));
    let salida_sin_tls = ["", "none"].contains(&e.param("smtp_tls_security_level"));
    let lista: Vec<Relay> = relays
        .into_iter()
        .map(|encontrado| {
            let original = formatos::nexthop(&encontrado.host, &encontrado.puerto);
            let credencial = valor(&e.sasl, &original);
            let usuario = credencial.unwrap_or("").split(':').next().unwrap_or("").to_owned();
            let seguridad = if encontrado.tls {
                "tls"
            } else {
                let nivel = valor(&politica, &original).unwrap_or("").split_whitespace().next();
                match nivel {
                    Some("none") => "ninguna",
                    Some(_) => "starttls",
                    None if !salida_sin_tls => "starttls",
                    None => "ninguna",
                }
            };
            let mut relay = Relay::default();
            relay.uso = encontrado.uso.to_owned();
            relay.servidor = encontrado.host;
            relay.puerto = encontrado.puerto;
            relay.seguridad = seguridad.to_owned();
            relay.autenticar = !usuario.is_empty();
            relay.usuario = usuario;
            relay.tiene_clave = credencial.is_some();
            relay.aplica = encontrado.aplica.join(", ");
            relay.dominios = encontrado.dominios.join(", ");
            relay.original = original;
            relay
        })
        .collect();

    if lista.is_empty() {
        return ("directo", Vec::new(), lista);
    }
    if lista.len() == 1 && lista[0].uso == "principal" {
        return ("uno", Vec::new(), lista);
    }
    let mut criterios: Vec<String> = lista.iter().map(|r| r.uso.clone()).filter(|uso| uso != "principal").collect();
    criterios.sort();
    criterios.dedup();
    ("varios", criterios, lista)
}

/// El listen de Dovecot como en las opciones: "*, ::" o "127.0.0.1, ::1".
///
/// La 2.3 separa con comas y la 2.4 con espacios.
fn escuchar(valor: &str) -> String {
    let mut partes = formatos::lista_postfix(valor);
    partes.sort();
    for (opcion, _) in ESCUCHAR {
        let mut esperadas: Vec<&str> = opcion.split(", ").collect();
        esperadas.sort_unstable();
        if esperadas == partes {
            return opcion.to_string();
        }
    }
    valor.to_owned()
}

fn origen_usuarios(e: &Estado) -> &'static str {
    let mut activos: Vec<(String, bool)> = Vec::new();
    for (_, texto) in &e.archivos {
        for (archivo, activo) in formatos::includes(texto) {
            match activos.iter_mut().find(|(a, _)| *a == archivo) {
                Some(par) => par.1 = par.1 || activo,
                None => activos.push((archivo, activo)),
            }
        }
    }
    INCLUDES_AUTH.iter().find(|(_, archivo)| activos.iter().any(|(a, activo)| a == archivo && *activo)).map_or("sistema", |(origen, _)| origen)
}

/// (formato, ubicación) de los buzones, en la sintaxis de la versión.
fn ubicacion(e: &Estado) -> (String, String) {
    if e.v24() {
        let mut ruta = e.dove("mail_path").to_owned();
        let bandeja = e.dove("mail_inbox_path");
        if !bandeja.is_empty() {
            ruta = format!("{ruta}:INBOX={bandeja}");
        }
        return (e.dove("mail_driver").to_owned(), ruta);
    }
    let (formato, ruta) = e.dove("mail_location").split_once(':').unwrap_or((e.dove("mail_location"), ""));
    (formato.to_owned(), ruta.to_owned())
}

/// El bloque de sockets del panel, donde esté.
fn bloque_sockets(e: &Estado) -> Option<String> {
    let texto = e.archivo(&conf_d("10-master.conf")).filter(|t| !t.is_empty()).or_else(|| e.archivo(DOVECOT_CONF)).unwrap_or("");
    formatos::bloque(texto, BLOQUE_SOCKETS)
}

/// El valor de `clave = valor` en alguna línea del bloque.
fn dato_del_bloque(bloque: &str, clave: &str) -> Option<String> {
    bloque.lines().find_map(|linea| {
        let valor = linea.trim_start().strip_prefix(clave)?.trim_start().strip_prefix('=')?;
        valor.split_whitespace().next().map(str::to_owned)
    })
}

/// El valor de todos los campos, con lo que tiene el servidor.
pub fn leer_valores(e: &Estado) -> Valores {
    let mut v = Valores::default();
    let o = |clave: &str, defecto: &str| valor(&e.pc, clave).unwrap_or(defecto).to_owned();
    let texto = |v: &mut Valores, clave: &str, valor: String| v.poner(clave, Valor::Texto(valor));
    let logico = |v: &mut Valores, clave: &str, valor: bool| v.poner(clave, Valor::Logico(valor));
    let lista = |v: &mut Valores, clave: &str, valor: Vec<String>| v.poner(clave, Valor::Lista(valor));

    texto(&mut v, "hostname", o("myhostname", ""));
    texto(&mut v, "dominio", o("mydomain", ""));
    texto(&mut v, "origen", o("myorigin", "$myhostname"));
    lista(&mut v, "destinos", formatos::lista_postfix(e.param("mydestination")));
    texto(&mut v, "interfaces", o("inet_interfaces", "all"));
    texto(&mut v, "protocolos_ip", o("inet_protocols", "all"));
    lista(&mut v, "redes", formatos::lista_postfix(e.param("mynetworks")));
    texto(&mut v, "tamano_mensaje", o("message_size_limit", ""));
    texto(&mut v, "tamano_buzon", o("mailbox_size_limit", ""));

    let sub = formatos::parametros_de(&e.params_servicio, "submission", "inet");
    logico(&mut v, "submission", formatos::servicio(&e.servicios, "submission", "inet").is_some());
    logico(&mut v, "submission_tls", valor(sub, "smtpd_tls_security_level") == Some("encrypt"));
    logico(&mut v, "submission_auth", exige_auth(sub));
    let nombre = servicio_smtps(e);
    logico(&mut v, "smtps", formatos::servicio(&e.servicios, nombre, "inet").is_some());
    logico(&mut v, "smtps_auth", exige_auth(formatos::parametros_de(&e.params_servicio, nombre, "inet")));

    let cert = e.param("smtpd_tls_cert_file");
    let (metodo, datos) = metodo_actual(e, cert);
    let dato = |clave: &str| valor(&datos, clave).filter(|d| !d.is_empty());
    texto(&mut v, "metodo_cert", metodo.to_owned());
    texto(&mut v, "dominios_cert", dato("dominios_cert").unwrap_or(e.param("myhostname")).to_owned());
    texto(&mut v, "email_cert", String::new());
    texto(&mut v, "puerto_certbot", valor(&datos, "puerto_certbot").unwrap_or(PUERTOS_CERTBOT[0]).to_owned());
    texto(&mut v, "proveedor_dns", valor(&datos, "proveedor_dns").unwrap_or(PROVEEDORES[0].clave).to_owned());
    texto(&mut v, "propagacion_dns", valor(&datos, "propagacion_dns").unwrap_or("30").to_owned());
    for proveedor in PROVEEDORES {
        let guardados = certificados::leer_credenciales(proveedor, e.credencial(proveedor.clave));
        for campo in proveedor.campos {
            let guardado = valor(&guardados, campo.dato);
            let inicial = match campo.tipo {
                TipoDato::Secreto => "",
                TipoDato::Opciones(opciones) => guardado.unwrap_or(opciones[0].0),
                TipoDato::Texto => guardado.unwrap_or(""),
            };
            texto(&mut v, &proveedor.clave_campo(campo.dato), inicial.to_owned());
        }
    }
    let primero_npm = e.certs_npm.first().map(|c| c.cert()).unwrap_or_default();
    texto(&mut v, "cert_npm", dato("cert_npm").map(str::to_owned).unwrap_or(primero_npm));
    texto(&mut v, "cert_propio", cert.to_owned());
    texto(&mut v, "clave_propia", o("smtpd_tls_key_file", ""));

    let mut nivel = e.param("smtpd_tls_security_level");
    if nivel.is_empty() {
        nivel = if e.param("smtpd_use_tls") == "yes" { "may" } else { "none" };
    }
    texto(&mut v, "tls_entrada", nivel.to_owned());
    let salida = e.param("smtp_tls_security_level");
    texto(&mut v, "tls_salida", if salida.is_empty() { "none" } else { salida }.to_owned());
    texto(&mut v, "tls_minimo", tls_minimo(e.param("smtpd_tls_mandatory_protocols")).to_owned());
    logico(&mut v, "tls_solo_auth", e.param("smtpd_tls_auth_only") == "yes");
    texto(&mut v, "dovecot_ssl", valor(&e.dc, "ssl").unwrap_or("yes").to_owned());

    let (modo, criterios, relays) = leer_relays(e);
    texto(&mut v, "relay_modo", modo.to_owned());
    lista(&mut v, "relay_criterios", criterios);
    v.poner("relays", Valor::Relays(relays));

    logico(&mut v, "sasl_entrada", e.param("smtpd_sasl_auth_enable") == "yes" && e.param("smtpd_sasl_type") == "dovecot");
    lista(&mut v, "restricciones", formatos::lista_postfix(e.param("smtpd_relay_restrictions")));
    let mecanismos = e.dove("auth_mechanisms");
    lista(&mut v, "mecanismos", (if mecanismos.is_empty() { "plain" } else { mecanismos }).split_whitespace().map(str::to_owned).collect());
    let sin_cifrar = if e.v24() {
        valor(&e.dc, "auth_allow_cleartext").unwrap_or("no") == "no"
    } else {
        valor(&e.dc, "disable_plaintext_auth").unwrap_or("yes") == "yes"
    };
    logico(&mut v, "sin_cifrar", sin_cifrar);
    texto(&mut v, "formato_usuario", e.dove("auth_username_format").to_owned());
    texto(&mut v, "origen_usuarios", origen_usuarios(e).to_owned());

    let (formato, lugar) = ubicacion(e);
    texto(&mut v, "formato", formato);
    texto(&mut v, "ubicacion", lugar);
    let (transporte, orden) = (e.param("mailbox_transport"), e.param("mailbox_command"));
    let entrega = if transporte.contains("dovecot-lmtp") {
        "lmtp"
    } else if orden.contains("dovecot-lda") || orden.contains("deliver") {
        "lda"
    } else {
        "local"
    };
    texto(&mut v, "entrega", entrega.to_owned());
    logico(&mut v, "socket_auth", e.dc_n.contains("private/auth"));
    logico(&mut v, "socket_lmtp", e.dc_n.contains("private/dovecot-lmtp"));
    let propio = bloque_sockets(e).unwrap_or_default();
    texto(&mut v, "socket_usuario", dato_del_bloque(&propio, "user").unwrap_or_else(|| "postfix".to_owned()));
    texto(&mut v, "socket_grupo", dato_del_bloque(&propio, "group").unwrap_or_else(|| "postfix".to_owned()));

    let protocolos: Vec<String> = match valor(&e.dc, "protocols") {
        Some(protocolos) => protocolos.split_whitespace().filter(|p| !p.starts_with('$')).map(str::to_owned).collect(),
        // 2.4: protocols { imap = yes ... }
        None => e.dc.iter().filter(|(_, activo)| activo == "yes").filter_map(|(clave, _)| clave.strip_prefix("protocols_")).map(str::to_owned).collect(),
    };
    lista(&mut v, "protocolos", protocolos);
    texto(&mut v, "escuchar", escuchar(valor(&e.dc, "listen").unwrap_or("*, ::")));
    v
}

/// Las claves de los secretos que ya tienen un valor guardado.
pub fn secretos_guardados(e: &Estado) -> Vec<String> {
    let mut guardados = Vec::new();
    for proveedor in PROVEEDORES {
        let datos = certificados::leer_credenciales(proveedor, e.credencial(proveedor.clave));
        for campo in proveedor.campos {
            if campo.tipo == TipoDato::Secreto && valor(&datos, campo.dato).is_some_and(|d| !d.is_empty()) {
                guardados.push(proveedor.clave_campo(campo.dato));
            }
        }
    }
    guardados
}

// --- Fuentes y notas -------------------------------------------------------------

/// Las opciones que dependen del servidor, para los combos y casillas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fuentes {
    hostname: Vec<String>,
    redes: Vec<String>,
    usuarios: Vec<String>,
    grupos: Vec<String>,
    certificados: Vec<String>,
    claves: Vec<String>,
    certs_npm: Opciones,
    version: &'static str,
}

fn iguales<'a>(valores: impl IntoIterator<Item = &'a String>) -> Opciones {
    valores.into_iter().map(|valor| (valor.clone(), valor.clone())).collect()
}

fn estaticas(opciones: &[(&str, &str)]) -> Opciones {
    opciones.iter().map(|(valor, texto)| (valor.to_string(), texto.to_string())).collect()
}

impl Fuentes {
    /// Las opciones de la fuente. `segun` es el valor del campo del que
    /// dependen, si dependen de alguno (el formato, para las ubicaciones).
    pub fn lista(&self, fuente: Fuente, segun: &str) -> Opciones {
        match fuente {
            Fuente::Hostname => iguales(&self.hostname),
            Fuente::Redes => iguales(&self.redes),
            Fuente::Usuarios => iguales(&self.usuarios),
            Fuente::Grupos => iguales(&self.grupos),
            Fuente::Certificados => iguales(&self.certificados),
            Fuente::Claves => iguales(&self.claves),
            Fuente::CertsNpm => self.certs_npm.clone(),
            Fuente::ProveedoresDns => PROVEEDORES.iter().map(|p| (p.clave.to_owned(), p.nombre.to_owned())).collect(),
            Fuente::FormatosUsuario => estaticas(esquema::formatos_usuario(self.version)),
            Fuente::Ubicaciones => esquema::ubicaciones(self.version, segun).iter().map(|u| (u.to_string(), u.to_string())).collect(),
        }
    }
}

fn ordenados(mut valores: Vec<String>) -> Vec<String> {
    valores.sort();
    valores.dedup();
    valores
}

pub fn fuentes(e: &Estado) -> Fuentes {
    Fuentes {
        hostname: if e.hostname.is_empty() { Vec::new() } else { vec![e.hostname.clone()] },
        redes: e.redes.clone(),
        usuarios: e.usuarios.clone(),
        grupos: e.grupos.clone(),
        certificados: ordenados(e.certs_le.iter().map(|le| le.cert()).chain(e.certificados.iter().cloned()).collect()),
        claves: ordenados(e.certs_le.iter().map(|le| le.clave()).chain(e.claves.iter().cloned()).collect()),
        certs_npm: e.certs_npm.iter().map(|c| (c.cert(), c.etiqueta())).collect(),
        version: e.version,
    }
}

/// Los textos que explican lo que se detectó.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notas {
    deteccion_80: String,
    instrucciones_proxy: String,
    /// Por proveedor DNS.
    estado_complemento: Pares,
    /// Por método del certificado.
    renovacion: Pares,
    certificado_en_uso: String,
}

/// El texto con los `{campo}` reemplazados por lo que tenga cada campo.
fn completar(texto: &str, valores: &Valores) -> String {
    let mut salida = String::new();
    let mut resto = texto;
    while let Some(abre) = resto.find('{') {
        salida += &resto[..abre];
        let cola = &resto[abre + 1..];
        let clave = cola.find('}').map(|cierra| &cola[..cierra]).filter(|clave| {
            !clave.is_empty() && clave.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        });
        let reemplazo = clave.and_then(|clave| {
            let valor = match valores.obtener(clave)? {
                Valor::Texto(texto) => texto.clone(),
                Valor::Lista(lista) => lista.join(", "),
                Valor::Logico(logico) => logico.to_string(),
                Valor::Relays(_) => return None,
            };
            Some((clave, if valor.is_empty() { format!("({clave})") } else { valor }))
        });
        match reemplazo {
            Some((clave, valor)) => {
                salida += &valor;
                resto = &cola[clave.len() + 1..];
            }
            None => {
                salida.push('{');
                resto = cola;
            }
        }
    }
    salida + resto
}

impl Notas {
    /// El texto de la nota, con lo que haya en los campos que nombra.
    pub fn texto(&self, clave: &str, valores: &Valores) -> String {
        let texto = match clave {
            "deteccion_80" => &self.deteccion_80,
            "instrucciones_proxy" => &self.instrucciones_proxy,
            "estado_complemento" => valor(&self.estado_complemento, valores.texto("proveedor_dns")).unwrap_or(""),
            "renovacion" => valor(&self.renovacion, valores.texto("metodo_cert")).unwrap_or(""),
            "certificado_en_uso" => &self.certificado_en_uso,
            _ => "",
        };
        completar(texto, valores)
    }
}

pub fn notas(e: &Estado) -> Notas {
    let p = &e.puerto80;
    let contenedor = e.contenedor.as_ref();
    let npm_texto = if !e.aviso_npm.is_empty() {
        e.aviso_npm.clone()
    } else if !e.certs_npm.is_empty() {
        format!("Nginx Proxy Manager tiene {} certificado(s).", e.certs_npm.len())
    } else {
        "No se encontró Nginx Proxy Manager en el servidor.".to_owned()
    };
    let estado_complemento = PROVEEDORES
        .iter()
        .map(|proveedor| {
            let texto = if !e.certbot {
                format!("Certbot no está instalado. Instálelo desde el Administrador de programas (paquete certbot) junto con {}.", proveedor.paquete)
            } else if e.complementos.iter().any(|c| c == proveedor.complemento) {
                format!("El complemento {} está instalado.", proveedor.complemento)
            } else {
                format!("Falta el complemento {}. Instálelo desde el Administrador de programas (paquete {}).", proveedor.complemento, proveedor.paquete)
            };
            (proveedor.clave.to_owned(), texto)
        })
        .collect();

    let certbot = if e.certbot {
        ""
    } else {
        "certbot no está instalado: instálelo desde el Administrador de programas (paquete certbot) antes de obtener el certificado. "
    };
    let automatica = if contenedor.is_some() {
        "Como el correo corre en un contenedor, el panel agrega al cron del servidor una tarea que ejecuta «certbot renew» dentro de él dos veces por \
         día, y un script que recarga Postfix y Dovecot después de cada renovación."
    } else if e.renovacion_auto {
        "certbot ya se renueva solo (temporizador o cron del paquete); el panel agrega un script que recarga Postfix y Dovecot después de cada \
         renovación."
    } else {
        "El panel agrega una tarea de cron que ejecuta «certbot renew» dos veces por día, y un script que recarga Postfix y Dovecot después de cada \
         renovación."
    };
    let vigia = format!(
        "Nginx Proxy Manager renueva el certificado por su cuenta. Para que Postfix y Dovecot lean el nuevo, una tarea periódica compara cada 30 \
         minutos la huella del certificado y los recarga cuando cambia{}",
        if contenedor.is_some() { ", disparada desde el cron del servidor con docker exec." } else { "." }
    );
    let con_certbot = format!("{certbot}{automatica}");
    let renovacion = vec![
        ("standalone".to_owned(), con_certbot.clone()),
        ("proxy".to_owned(), con_certbot.clone()),
        ("dns".to_owned(), con_certbot),
        ("npm".to_owned(), format!("{npm_texto} {vigia}")),
        ("propio".to_owned(), "Un certificado propio no se renueva desde el panel: cuando lo reemplace, recargue Postfix y Dovecot.".to_owned()),
    ];
    let cert = e.param("smtpd_tls_cert_file");
    let certificado_en_uso = if cert.is_empty() {
        "Todavía no hay un certificado configurado: elíjalo en la pestaña Certificados.".to_owned()
    } else {
        format!("Postfix y Dovecot usan el certificado {cert}. Se elige en la pestaña Certificados.")
    };
    let nombre = contenedor.map(|c| c.nombre.as_str());
    Notas {
        deteccion_80: certificados::texto_puerto80(p, contenedor.is_some()),
        instrucciones_proxy: certificados::instrucciones_proxy(p, nombre),
        estado_complemento,
        renovacion,
        certificado_en_uso,
    }
}

/// Lo que se dice arriba de la sección.
pub fn resumen(e: &Estado) -> String {
    let donde = e.contenedor.as_ref().map(|c| format!(" Dentro del contenedor {}.", c.nombre)).unwrap_or_default();
    format!("Postfix {}, Dovecot {}.{donde} Los cambios no se guardan hasta pulsar «Revisar y aplicar…».", e.param("mail_version"), e.version)
}
