//! Lo que impide aplicar la configuración elegida.

use std::net::IpAddr;

use super::certificados::{self, etiqueta_dns};
use super::esquema::USOS_RELAY;
use super::estado::Estado;
use super::formatos::{self, valor};
use super::lectura::INCLUDES_AUTH;
use super::valores::{Relay, Valor, Valores};

/// Algo que hay que corregir en un campo; `indice` dice en qué relay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorCampo {
    pub clave: String,
    pub mensaje: String,
    pub indice: Option<usize>,
}

/// Un nombre de equipo: partes de letras, dígitos y guiones separadas por
/// puntos.
pub fn nombre_valido(texto: &str) -> bool {
    !texto.is_empty() && texto.split('.').all(etiqueta_dns)
}

/// Un nombre con una variable de Postfix: `$mydomain`, `mail.$mydomain`.
pub fn variable_valida(texto: &str) -> bool {
    let de_nombre = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-';
    let Some((antes, despues)) = texto.split_once('$') else { return false };
    let variable = despues.chars().take_while(|c| c.is_ascii_alphabetic() || *c == '_').count();
    antes.chars().all(de_nombre) && variable > 0 && despues[variable..].chars().all(de_nombre)
}

/// Una dirección completa o un dominio con @ delante.
pub fn direccion_valida(texto: &str) -> bool {
    let Some((local, dominio)) = texto.split_once('@') else { return false };
    let Some((nombre, final_)) = dominio.rsplit_once('.') else { return false };
    !local.contains(|c: char| c.is_whitespace() || c == ',')
        && !nombre.is_empty()
        && nombre.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        && (2..=63).contains(&final_.len())
        && final_.chars().all(|c| c.is_ascii_alphabetic())
}

/// Una red como las escribe Postfix: 192.168.1.0/24 o [2001:db8::]/64.
pub fn red_valida(texto: &str) -> bool {
    let limpio = texto.replace(['[', ']'], "");
    let (ip, prefijo) = match limpio.split_once('/') {
        Some((ip, prefijo)) => (ip, Some(prefijo)),
        None => (limpio.as_str(), None),
    };
    let Ok(ip) = ip.parse::<IpAddr>() else { return false };
    let maximo = if ip.is_ipv4() { 32 } else { 128 };
    prefijo.is_none_or(|p| solo_digitos(p) && p.parse::<u32>().is_ok_and(|p| p <= maximo))
}

fn solo_digitos(texto: &str) -> bool {
    !texto.is_empty() && texto.bytes().all(|b| b.is_ascii_digit())
}

fn lista(texto: &str) -> Vec<String> {
    formatos::lista_postfix(texto)
}

fn con_saltos(texto: &str) -> bool {
    texto.contains(['\n', '\r'])
}

/// Si algún servicio va a usar TLS, y por tanto hace falta un certificado.
pub fn usa_tls(v: &Valores) -> bool {
    v.texto("tls_entrada") != "none" || v.texto("dovecot_ssl") != "no" || (v.logico("submission") && v.logico("submission_tls")) || v.logico("smtps")
}

const CERTBOT: [&str; 3] = ["standalone", "proxy", "dns"];

/// (certificado, clave) que van a usar Postfix y Dovecot.
pub fn rutas_certificado(v: &Valores) -> (String, String) {
    match v.texto("metodo_cert") {
        metodo if CERTBOT.contains(&metodo) => certificados::rutas_certbot(v.texto("dominios_cert")),
        "npm" => {
            let cert = v.texto("cert_npm");
            let carpeta = cert.rsplit_once('/').map_or("", |(carpeta, _)| carpeta);
            (cert.to_owned(), if carpeta.is_empty() { "privkey.pem".to_owned() } else { format!("{carpeta}/privkey.pem") })
        }
        _ => (v.texto("cert_propio").trim().to_owned(), v.texto("clave_propia").trim().to_owned()),
    }
}

pub fn puerto_certbot_valido(puerto: &str) -> bool {
    solo_digitos(puerto) && puerto.parse::<u32>().is_ok_and(|p| (1024..=65535).contains(&p))
}

struct Errores(Vec<ErrorCampo>);

impl Errores {
    fn error(&mut self, clave: &str, mensaje: impl Into<String>) {
        self.0.push(ErrorCampo { clave: clave.to_owned(), mensaje: mensaje.into(), indice: None });
    }

    fn relay(&mut self, mensaje: impl Into<String>, indice: usize) {
        self.0.push(ErrorCampo { clave: "relays".to_owned(), mensaje: mensaje.into(), indice: Some(indice) });
    }
}

/// Lo que impide aplicar. `existe` dice si root puede leer un archivo del
/// servidor.
pub fn validar(e: &Estado, v: &Valores, existe: &dyn Fn(&str) -> bool) -> Vec<ErrorCampo> {
    let mut errores = Errores(Vec::new());

    // Los valores se escriben en archivos de líneas: un salto de línea
    // metería ahí otra cosa.
    for clave in v.claves() {
        let malo = match v.obtener(clave) {
            Some(Valor::Texto(texto)) => con_saltos(texto),
            Some(Valor::Lista(valores)) => valores.iter().any(|valor| con_saltos(valor)),
            _ => false,
        };
        if malo {
            errores.error(clave, "Este campo no puede tener saltos de línea.");
        }
    }

    let hostname = v.texto("hostname").trim();
    if !hostname.contains('.') || !nombre_valido(hostname) {
        errores.error("hostname", "Escriba el nombre completo del servidor, por ejemplo mail.ejemplo.com.");
    }
    let dominio = v.texto("dominio").trim();
    if !dominio.contains('.') || !nombre_valido(dominio) {
        errores.error("dominio", "Escriba el dominio, por ejemplo ejemplo.com.");
    }
    for destino in v.lista("destinos") {
        if !(nombre_valido(destino) || variable_valida(destino)) {
            errores.error("destinos", format!("«{destino}» no es un destino válido."));
        }
    }
    if v.lista("redes").is_empty() {
        errores.error("redes", "Marque al menos la red de este equipo (127.0.0.0/8).");
    }
    for red in v.lista("redes") {
        if !red_valida(red) {
            errores.error("redes", format!("«{red}» no es una red válida. Escríbala como 192.168.1.0/24 o [2001:db8::]/64."));
        }
    }
    let (mensaje, buzon) = (v.texto("tamano_mensaje").trim(), v.texto("tamano_buzon").trim());
    for (clave, valor) in [("tamano_mensaje", mensaje), ("tamano_buzon", buzon)] {
        if !solo_digitos(valor) {
            errores.error(clave, "Elija un tamaño de la lista.");
        }
    }
    let numero = |texto: &str| if solo_digitos(texto) { texto.parse::<u128>().unwrap_or(u128::MAX) } else { 0 };
    let (mensaje, buzon) = (numero(mensaje), numero(buzon));
    if buzon != 0 && (mensaje == 0 || mensaje > buzon) {
        errores.error("tamano_buzon", "El buzón tiene que admitir al menos un mensaje del tamaño máximo: si no, Postfix no entrega nada.");
    }

    let marcada = |clave: &str, valor: &str| v.lista(clave).iter().any(|x| x == valor);
    if !(marcada("restricciones", "reject_unauth_destination") || marcada("restricciones", "defer_unauth_destination")) {
        errores.error(
            "restricciones",
            "Marque «Rechazar el resto de los destinos ajenos» (o aplazarlos): sin eso Postfix se niega a recibir correo, para no quedar como relay \
             abierto.",
        );
    }
    if ((v.logico("submission") && v.logico("submission_auth")) || (v.logico("smtps") && v.logico("smtps_auth"))) && !v.logico("sasl_entrada") {
        errores.error("sasl_entrada", "Para exigir autenticación en los puertos 587 o 465 hay que autenticar a los clientes con Dovecot.");
    }
    if v.logico("sasl_entrada") && !v.logico("socket_auth") {
        errores.error("socket_auth", "Postfix autentica con Dovecot a través de este socket: márquelo.");
    }
    if v.logico("socket_auth") || v.logico("socket_lmtp") {
        if !e.usuarios.iter().any(|u| u == v.texto("socket_usuario")) {
            errores.error("socket_usuario", "Elija un usuario que exista.");
        }
        if !e.grupos.iter().any(|g| g == v.texto("socket_grupo")) {
            errores.error("socket_grupo", "Elija un grupo que exista.");
        }
    }
    if v.lista("mecanismos").is_empty() {
        errores.error("mecanismos", "Marque al menos un mecanismo de autenticación.");
    }
    if v.texto("entrega") == "lmtp" {
        if !marcada("protocolos", "lmtp") {
            errores.error("protocolos", "Para entregar por LMTP, Dovecot tiene que tener activado el protocolo LMTP.");
        }
        if !v.logico("socket_lmtp") {
            errores.error("socket_lmtp", "Para entregar por LMTP hace falta el socket LMTP para Postfix.");
        }
    }
    if v.texto("entrega") == "lda" && e.lda.is_empty() {
        errores.error("entrega", "No se encontró el agente de entrega de Dovecot (dovecot-lda) en el servidor.");
    }
    if !v.texto("formato").is_empty() && v.texto("ubicacion").trim().is_empty() {
        errores.error("ubicacion", "Indique dónde están los buzones.");
    }
    if let Some((_, archivo)) = INCLUDES_AUTH.iter().find(|(origen, _)| *origen == v.texto("origen_usuarios"))
        && !e.ext_auth.iter().any(|ext| ext == archivo)
    {
        errores.error("origen_usuarios", format!("No existe /etc/dovecot/conf.d/{archivo}; esta versión de Dovecot no lo trae."));
    }
    if v.lista("protocolos").is_empty() {
        errores.error("protocolos", "Marque al menos un protocolo.");
    }

    validar_certificado(e, v, &mut errores, existe);
    validar_relays(e, v, &mut errores);
    errores.0
}

fn validar_certificado(e: &Estado, v: &Valores, errores: &mut Errores, existe: &dyn Fn(&str) -> bool) {
    let metodo = v.texto("metodo_cert");
    let certbot = CERTBOT.contains(&metodo);
    if certbot {
        if let Some(problema) = certificados::validar_dominios(v.texto("dominios_cert"), metodo == "dns") {
            errores.error("dominios_cert", problema);
        }
        let email = v.texto("email_cert").trim();
        if !email.is_empty() && !certificados::correo_valido(email) {
            errores.error("email_cert", "Escriba una dirección de correo válida, o déjela vacía.");
        }
        if metodo == "proxy" && !puerto_certbot_valido(v.texto("puerto_certbot").trim()) {
            errores.error("puerto_certbot", "Elija un puerto entre 1024 y 65535.");
        }
    }
    if !usa_tls(v) {
        return;
    }
    let (cert, clave) = rutas_certificado(v);
    if certbot {
        let nombre = certificados::nombre_certificado(v.texto("dominios_cert"));
        if !nombre.is_empty() && !e.certs_le.iter().any(|le| le.nombre() == nombre) {
            errores.error("obtener_cert", format!("Todavía no hay un certificado para {nombre}: pulse «Obtener certificado ahora» antes de aplicar."));
        }
    } else if metodo == "npm" {
        if cert.is_empty() {
            errores.error("cert_npm", if e.aviso_npm.is_empty() { "Elija un certificado." } else { e.aviso_npm.as_str() });
        }
    } else if cert.is_empty() || clave.is_empty() {
        errores.error(if cert.is_empty() { "cert_propio" } else { "clave_propia" }, "Indique el certificado y la clave: TLS está activado.");
    } else {
        for (campo, ruta) in [("cert_propio", &cert), ("clave_propia", &clave)] {
            if !ruta.starts_with('/') {
                errores.error(campo, "Escriba la ruta completa, empezando por /.");
            } else if !existe(ruta) {
                errores.error(campo, format!("No existe el archivo {ruta}."));
            }
        }
    }
}

fn validar_relays(e: &Estado, v: &Valores, errores: &mut Errores) {
    let modo = v.texto("relay_modo");
    if modo == "directo" {
        return;
    }
    let relays = v.relays();
    if relays.is_empty() {
        errores.error("relays", "Agregue el relay.");
        return;
    }
    if modo == "uno" && relays.len() > 1 {
        errores.error("relays", "Con un solo relay la tabla tiene que tener uno: quite los demás o elija «Por varios relays».");
    }
    let criterios = v.lista("relay_criterios");
    let usos: Vec<&str> = relays.iter().map(|r| if modo == "varios" { r.uso.as_str() } else { "principal" }).collect();
    let cuantos = |uso: &str| usos.iter().filter(|u| **u == uso).count();
    for uso in ["principal", "respaldo"] {
        if cuantos(uso) > 1 {
            errores.error("relays", format!("Solo puede haber un relay {}", if uso == "principal" { "principal." } else { "de respaldo." }));
        }
    }
    if cuantos("respaldo") > 0 && cuantos("principal") == 0 {
        errores.error("relays", "El relay de respaldo necesita un relay principal.");
    }
    if modo == "varios" {
        for criterio in criterios {
            if cuantos(criterio) == 0 {
                let texto = USOS_RELAY.iter().find(|(uso, _)| uso == criterio).map_or(criterio.as_str(), |(_, texto)| texto).to_lowercase();
                errores.error("relays", format!("Eligió elegir el relay «{texto}», pero ningún relay es de ese tipo."));
            }
        }
    }
    let mut vistos: Vec<String> = Vec::new();
    for (i, (r, uso)) in relays.iter().zip(&usos).enumerate() {
        let host = r.servidor.trim();
        if !(nombre_valido(host) || certificados::validar_ip(host)) {
            errores.relay("Escriba el nombre o la IP del relay.", i);
            continue;
        }
        if !solo_digitos(&r.puerto) {
            errores.relay(format!("El puerto de {host} no es válido."), i);
        }
        if *uso != "principal" && !criterios.iter().any(|c| c == uso) {
            errores.relay(format!("El relay {host} es para un uso que no eligió en «¿Cómo se elige el relay?»."), i);
        }
        if *uso == "respaldo" && r.seguridad == "tls" {
            errores.relay("El relay de respaldo no puede usar TLS implícito: Postfix no permite elegir su transporte. Use STARTTLS (puerto 587).", i);
        }
        if r.autenticar {
            if r.usuario.trim().is_empty() {
                errores.relay(format!("Escriba el usuario de {host}."), i);
            }
            let guardada = |destino: &str| valor(&e.sasl, destino).is_some();
            if r.clave.is_empty() && !guardada(&formatos::nexthop(host, &r.puerto)) && !guardada(&r.original) {
                errores.relay(format!("Escriba la contraseña de {host}."), i);
            }
            if con_saltos(&r.usuario) || con_saltos(&r.clave) {
                errores.relay(format!("El usuario y la contraseña de {host} no pueden tener saltos de línea."), i);
            }
        }
        if *uso == "remitente" {
            let remitentes = lista(&r.aplica);
            if remitentes.is_empty() {
                errores.relay(format!("Indique qué remitentes salen por {host}."), i);
            }
            for remitente in remitentes {
                if !direccion_valida(&remitente) {
                    errores.relay(format!("«{remitente}» no es una dirección ni un @dominio."), i);
                }
                if vistos.contains(&remitente) {
                    errores.relay(format!("«{remitente}» está en dos relays."), i);
                }
                vistos.push(remitente);
            }
        }
        if *uso == "destino" {
            let dominios = lista(&r.dominios);
            if dominios.is_empty() {
                errores.relay(format!("Indique a qué dominios va {host}."), i);
            }
            for dominio in dominios {
                if !nombre_valido(dominio.trim_start_matches('.')) {
                    errores.relay(format!("«{dominio}» no es un dominio."), i);
                }
                if vistos.contains(&dominio) {
                    errores.relay(format!("«{dominio}» está en dos relays."), i);
                }
                vistos.push(dominio);
            }
        }
    }
}

/// Los errores como texto para mostrar, uno por línea.
pub fn texto_errores(errores: &[ErrorCampo], relays: &[Relay]) -> String {
    let lineas: Vec<String> = errores
        .iter()
        .map(|error| {
            let relay = error.indice.map(|i| match relays.get(i).map(|r| r.servidor.as_str()).filter(|s| !s.is_empty()) {
                Some(servidor) => format!("Relay {servidor}: "),
                None => format!("Relay {}: ", i + 1),
            });
            format!("• {}{}", relay.unwrap_or_default(), error.mensaje)
        })
        .collect();
    format!("Hay que corregir lo siguiente:\n\n{}", lineas.join("\n"))
}
