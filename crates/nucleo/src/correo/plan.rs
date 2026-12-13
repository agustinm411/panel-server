//! El plan de cambios del correo: todo lo que hay que cambiar, calculado
//! antes de tocar nada.
//!
//! Sirve para la vista previa y para aplicar: los dos salen del mismo
//! cálculo, así que lo que se ve es lo que se hace.

use std::collections::BTreeSet;
use std::fmt;

use super::certificados::{self, CRON, HOOK_RENOVACION, TEXTO_HOOK, VIGIA};
use super::esquema::RESTRICCIONES_RELAY;
use super::estado::{DOVECOT_CONF, Estado, TRANSPORTE_TLS, USUARIOS_DOVECOT, conf_d, normal};
use super::formatos::{self, Pares, valor};
use super::lectura::{BLOQUE_SOCKETS, INCLUDES_AUTH, entradas_relay_transporte, servicio_smtps};
use super::validacion::{puerto_certbot_valido, rutas_certificado};
use super::valores::{Relay, Valor, Valores};
use crate::secreto;
use crate::shell::citar;

/// Un archivo que el plan escribe.
#[derive(Clone, PartialEq, Eq)]
pub struct Archivo {
    pub ruta: String,
    /// Lo que tiene ahora; `None` o vacío si no existe.
    pub antes: Option<String>,
    pub despues: String,
    /// Los permisos, si el plan los fija.
    pub modo: Option<&'static str>,
    /// Tiene contraseñas: no se muestra ni se informa su contenido.
    pub secreto: bool,
}

impl Archivo {
    /// Si el archivo no existía (o estaba vacío).
    pub fn nuevo(&self) -> bool {
        self.antes.as_deref().unwrap_or("").is_empty()
    }
}

impl fmt::Debug for Archivo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut d = f.debug_struct("Archivo");
        d.field("ruta", &self.ruta).field("modo", &self.modo).field("secreto", &self.secreto);
        if !self.secreto {
            d.field("antes", &self.antes).field("despues", &self.despues);
        }
        d.finish_non_exhaustive()
    }
}

impl Drop for Archivo {
    fn drop(&mut self) {
        if self.secreto {
            secreto::borrar(&mut self.despues);
            if let Some(antes) = &mut self.antes {
                secreto::borrar(antes);
            }
        }
    }
}

/// Qué hace una tarea periódica del servidor (fuera del contenedor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TareaCron {
    Renovar,
    Vigia,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    /// Parámetro de main.cf y su valor nuevo.
    pub postconf: Pares,
    /// (descripción, argumentos de postconf) para master.cf.
    pub master: Vec<(String, Vec<String>)>,
    pub archivos: Vec<Archivo>,
    /// Archivos que sobran.
    pub borrar: Vec<String>,
    /// Tablas que hay que regenerar con postmap.
    pub postmap: BTreeSet<String>,
    /// El tipo de cada tabla de `postmap` (ruta, tipo): el que ya tenía, o
    /// el del servidor.
    pub tipos: Pares,
    /// (descripción, comando como root).
    pub extras: Vec<(String, String)>,
    /// Comandos que deshacen los `extras`, por si hay que restaurar.
    pub deshacer: Vec<String>,
    pub avisos: Vec<String>,
    pub reiniciar_postfix: bool,
    /// `None`: no se toca el cron del servidor. Lista: las tareas que tiene
    /// que tener (vacía para quitarlas). Solo dentro de un contenedor.
    pub cron_servidor: Option<Vec<(TareaCron, String)>>,
}

impl Plan {
    pub fn vacio(&self) -> bool {
        self.postconf.is_empty()
            && self.master.is_empty()
            && self.archivos.is_empty()
            && self.borrar.is_empty()
            && self.extras.is_empty()
            && self.cron_servidor.is_none()
    }
}

/// Dónde va cada parámetro de Dovecot si no está en ningún archivo.
fn archivo_dovecot(clave: &str) -> String {
    match clave {
        "auth_mechanisms" | "auth_username_format" | "disable_plaintext_auth" | "auth_allow_cleartext" => conf_d("10-auth.conf"),
        "ssl" | "ssl_min_protocol" | "ssl_cert" | "ssl_key" | "ssl_server_cert_file" | "ssl_server_key_file" => conf_d("10-ssl.conf"),
        "mail_location" | "mail_driver" | "mail_path" | "mail_inbox_path" => conf_d("10-mail.conf"),
        _ => DOVECOT_CONF.to_owned(),
    }
}

/// El plan mientras se arma.
struct Armado<'a> {
    e: &'a Estado,
    plan: Plan,
}

impl Armado<'_> {
    // --- Postfix ---------------------------------------------------------

    fn fijar(&mut self, parametro: &str, nuevo: &str) {
        if self.e.param(parametro) == nuevo {
            return;
        }
        match self.plan.postconf.iter_mut().find(|(clave, _)| clave == parametro) {
            Some(par) => par.1 = nuevo.to_owned(),
            None => self.plan.postconf.push((parametro.to_owned(), nuevo.to_owned())),
        }
    }

    fn maestro(&mut self, descripcion: String, argumentos: &[&str]) {
        self.plan.master.push((descripcion, argumentos.iter().map(|a| a.to_string()).collect()));
    }

    /// El valor de un parámetro de tablas, con `ruta` incluida.
    fn tabla(&self, parametro: &str, ruta: &str) -> String {
        let actual = self.e.param(parametro);
        if formatos::tabla_hash(actual).as_deref() == Some(ruta) { actual.to_owned() } else { format!("{}:{ruta}", self.e.tipo_tabla) }
    }

    // --- Archivos --------------------------------------------------------

    fn texto(&self, ruta: &str) -> String {
        match self.plan.archivos.iter().find(|a| a.ruta == ruta) {
            Some(archivo) => archivo.despues.clone(),
            None => self.e.archivo(ruta).unwrap_or("").to_owned(),
        }
    }

    fn escribir(&mut self, ruta: &str, texto: String) {
        self.escribir_con(ruta, texto, None, false, None);
    }

    fn escribir_con(&mut self, ruta: &str, texto: String, modo: Option<&'static str>, secreto: bool, antes: Option<&str>) {
        if let Some(archivo) = self.plan.archivos.iter_mut().find(|a| a.ruta == ruta) {
            archivo.despues = texto;
            return;
        }
        let antes = antes.or(self.e.archivo(ruta));
        if antes.is_some_and(|antes| normal(antes) == normal(&texto)) {
            return;
        }
        self.plan.archivos.push(Archivo { ruta: ruta.to_owned(), antes: antes.map(str::to_owned), despues: texto, modo, secreto });
    }

    fn rutas_dovecot(&self) -> Vec<String> {
        self.e.archivos.iter().map(|(ruta, _)| ruta.clone()).collect()
    }

    /// Fija un parámetro de Dovecot donde ya esté, o en su archivo.
    ///
    /// Si está asignado en varios archivos, se cambia en todos: si no, el
    /// que Dovecot lea último pisaría el cambio.
    fn dovecot(&mut self, clave: &str, nuevo: &str) {
        let actual = formatos::leer_postconf(&format!("x = {}", self.e.dove(clave)));
        if valor(&actual, "x").unwrap_or("") == nuevo {
            return;
        }
        let mut donde: Vec<String> = self.rutas_dovecot().into_iter().filter(|ruta| formatos::tiene_asignacion(&self.texto(ruta), clave)).collect();
        if donde.is_empty() {
            let preferido = archivo_dovecot(clave);
            donde.push(if self.e.archivo(&preferido).is_some() { preferido } else { DOVECOT_CONF.to_owned() });
        }
        for ruta in donde {
            let texto = formatos::fijar(&self.texto(&ruta), clave, nuevo);
            self.escribir(&ruta, texto);
        }
    }

    /// Fija un parámetro al final de dovecot.conf, después de todos los
    /// !include: es para los que los paquetes vuelven a fijar en sus
    /// propios archivos (protocols).
    fn dovecot_al_final(&mut self, clave: &str, nuevo: &str) {
        // Si ya se había puesto al final, se cambia en su lugar; las
        // asignaciones anteriores a los !include se comentan.
        let ya_al_final = formatos::asignada_al_final(&self.texto(DOVECOT_CONF), clave);
        for ruta in self.rutas_dovecot() {
            let texto = self.texto(&ruta);
            if formatos::tiene_asignacion(&texto, clave) && !(ruta == DOVECOT_CONF && ya_al_final) {
                self.escribir(&ruta, formatos::comentar(&texto, clave));
            }
        }
        let texto = self.texto(DOVECOT_CONF);
        if ya_al_final {
            self.escribir(DOVECOT_CONF, formatos::fijar(&texto, clave, nuevo));
        } else {
            self.escribir(DOVECOT_CONF, format!("{}\n{clave} = {nuevo}\n", texto.trim_end_matches('\n')));
        }
    }

    fn quitar_dovecot(&mut self, clave: &str) {
        for ruta in self.rutas_dovecot() {
            let texto = self.texto(&ruta);
            if formatos::tiene_asignacion(&texto, clave) {
                self.escribir(&ruta, formatos::comentar(&texto, clave));
            }
        }
    }
}

/// Listas en las que el orden no cambia nada: el formulario muestra las
/// casillas en su propio orden, y eso no puede contar como un cambio.
const SIN_ORDEN: [&str; 5] = ["destinos", "redes", "mecanismos", "protocolos", "relay_criterios"];

fn comparable(clave: &str, valor: Option<&Valor>) -> Option<Valor> {
    match valor {
        Some(Valor::Lista(lista)) if SIN_ORDEN.contains(&clave) => {
            let unicos: BTreeSet<&String> = lista.iter().collect();
            Some(Valor::Lista(unicos.into_iter().cloned().collect()))
        }
        otro => otro.cloned(),
    }
}

fn si_no(valor: bool) -> &'static str {
    if valor { "yes" } else { "no" }
}

/// El plan que lleva el servidor de `actuales` a `nuevos`.
pub fn planificar(e: &Estado, actuales: &Valores, nuevos: &Valores) -> Plan {
    let mut a = Armado { e, plan: Plan::default() };
    let cambio = |claves: &[&str]| claves.iter().any(|c| comparable(c, actuales.obtener(c)) != comparable(c, nuevos.obtener(c)));
    let v = nuevos;

    // General
    const SIMPLES: [(&str, &str); 9] = [
        ("hostname", "myhostname"),
        ("dominio", "mydomain"),
        ("origen", "myorigin"),
        ("interfaces", "inet_interfaces"),
        ("protocolos_ip", "inet_protocols"),
        ("tamano_mensaje", "message_size_limit"),
        ("tamano_buzon", "mailbox_size_limit"),
        ("tls_entrada", "smtpd_tls_security_level"),
        ("tls_salida", "smtp_tls_security_level"),
    ];
    for (clave, parametro) in SIMPLES {
        if cambio(&[clave]) {
            a.fijar(parametro, v.texto(clave).trim());
        }
    }
    if cambio(&["interfaces", "protocolos_ip"]) {
        // Postfix no cambia de interfaces con un reload: hay que reiniciarlo.
        a.plan.reiniciar_postfix = true;
    }
    if cambio(&["destinos"]) {
        a.fijar("mydestination", &formatos::unir_postfix(v.lista("destinos")));
    }
    if cambio(&["redes"]) {
        a.fijar("mynetworks", &formatos::unir_postfix(v.lista("redes")));
    }
    if cambio(&["tls_solo_auth"]) {
        a.fijar("smtpd_tls_auth_only", si_no(v.logico("tls_solo_auth")));
    }
    if cambio(&["tls_minimo"]) {
        tls_minimo_plan(&mut a, v.texto("tls_minimo"));
    }

    servicios_plan(&mut a, actuales, v);
    certificado_plan(&mut a, actuales, v);
    relays_plan(&mut a, actuales, v);

    // Autenticación
    if cambio(&["sasl_entrada"]) {
        if v.logico("sasl_entrada") {
            a.fijar("smtpd_sasl_auth_enable", "yes");
            a.fijar("smtpd_sasl_type", "dovecot");
            a.fijar("smtpd_sasl_path", "private/auth");
        } else {
            a.fijar("smtpd_sasl_auth_enable", "no");
        }
    }
    if cambio(&["restricciones"]) {
        let elegidas = v.lista("restricciones");
        let conocidas: Vec<String> =
            RESTRICCIONES_RELAY.iter().map(|(clave, _)| clave.to_string()).filter(|clave| elegidas.contains(clave)).collect();
        let otras = elegidas.iter().filter(|r| !RESTRICCIONES_RELAY.iter().any(|(clave, _)| clave == r)).cloned();
        // Las propias del usuario van antes del rechazo final.
        let (finales, primeras): (Vec<String>, Vec<String>) = conocidas.into_iter().partition(|r| r.ends_with("_unauth_destination"));
        let todas: Vec<String> = primeras.into_iter().chain(otras).chain(finales).collect();
        a.fijar("smtpd_relay_restrictions", &formatos::unir_postfix(&todas));
    }
    if cambio(&["mecanismos"]) {
        a.dovecot("auth_mechanisms", &v.lista("mecanismos").join(" "));
    }
    if cambio(&["sin_cifrar"]) {
        if e.v24() {
            a.dovecot("auth_allow_cleartext", si_no(!v.logico("sin_cifrar")));
        } else {
            a.dovecot("disable_plaintext_auth", si_no(v.logico("sin_cifrar")));
        }
    }
    if cambio(&["formato_usuario"]) && !v.texto("formato_usuario").is_empty() {
        a.dovecot("auth_username_format", v.texto("formato_usuario"));
    }
    if cambio(&["origen_usuarios"]) {
        origen_plan(&mut a, v.texto("origen_usuarios"));
    }

    // Buzones y entrega
    if cambio(&["formato", "ubicacion"]) && !v.texto("formato").is_empty() {
        buzones_plan(&mut a, v.texto("formato"), v.texto("ubicacion").trim());
        if !actuales.texto("formato").is_empty() && cambio(&["formato"]) {
            a.plan.avisos.push(
                "Cambiar el formato de los buzones no convierte el correo que ya hay: los mensajes existentes dejan de verse hasta migrarlos (por ejemplo con dsync)."
                    .to_owned(),
            );
        }
    }
    if cambio(&["entrega", "formato", "ubicacion"]) {
        entrega_plan(&mut a, v);
    }
    if cambio(&["socket_auth", "socket_lmtp", "socket_usuario", "socket_grupo"]) {
        sockets_plan(&mut a, actuales, v);
    }

    // Protocolos
    if cambio(&["protocolos"]) {
        a.dovecot_al_final("protocols", &v.lista("protocolos").join(" "));
    }
    if cambio(&["escuchar"]) {
        let escuchar = if e.v24() { v.texto("escuchar").replace(',', "") } else { v.texto("escuchar").to_owned() };
        a.dovecot("listen", &escuchar);
    }
    if cambio(&["dovecot_ssl"]) {
        a.dovecot("ssl", v.texto("dovecot_ssl"));
    }
    a.plan
}

fn tls_minimo_plan(a: &mut Armado, minimo: &str) {
    let protocolos = if a.e.version_postfix >= (3, 6) {
        format!(">={minimo}")
    } else {
        format!("!SSLv2, !SSLv3, !TLSv1, !TLSv1.1{}", if minimo == "TLSv1.3" { ", !TLSv1.2" } else { "" })
    };
    a.fijar("smtpd_tls_mandatory_protocols", &protocolos);
    a.fijar("smtpd_tls_protocols", &protocolos);
    a.dovecot("ssl_min_protocol", minimo);
}

/// La línea de master.cf de un servicio nuevo.
///
/// Las columnas de privado, sin privilegios y chroot se copian del
/// servicio base (smtp): cada distribución usa las suyas (Debian, chroot
/// "y").
fn entrada_servicio(e: &Estado, nombre: &str, tipo: &str, orden: &str) -> String {
    let columnas = match formatos::servicio(&e.servicios, "smtp", tipo) {
        Some(base) if base.campos.len() >= 5 => [base.campos[2].as_str(), base.campos[3].as_str(), base.campos[4].as_str()],
        _ => ["n", "-", "n"],
    };
    format!("{nombre} {tipo} {} {} {} - - {orden}", columnas[0], columnas[1], columnas[2])
}

const AUTH_SERVICIO: [(&str, &str); 3] = [
    ("smtpd_sasl_auth_enable", "yes"),
    ("smtpd_client_restrictions", "permit_sasl_authenticated,reject"),
    ("smtpd_relay_restrictions", "permit_sasl_authenticated,reject"),
];

fn servicio_plan(a: &mut Armado, nombre: &str, activo: bool, estaba: bool, parametros: &[(&str, Option<String>)]) {
    let clave = format!("{nombre}/inet");
    if !activo {
        if estaba {
            a.maestro(format!("Desactivar el servicio {nombre} (se comenta en master.cf)"), &["-M#", &clave]);
        }
        return;
    }
    if !estaba {
        let entrada = entrada_servicio(a.e, nombre, "inet", "smtpd");
        a.maestro(format!("Activar el servicio {nombre}"), &["-M", &format!("{clave}={entrada}")]);
    }
    let e = a.e;
    let actuales = formatos::parametros_de(&e.params_servicio, nombre, "inet");
    for (parametro, nuevo) in parametros {
        match nuevo {
            None => {
                if valor(actuales, parametro).is_some() {
                    a.maestro(format!("{nombre}: quitar -o {parametro}"), &["-PX", &format!("{clave}/{parametro}")]);
                }
            }
            Some(nuevo) => {
                if valor(actuales, parametro) != Some(nuevo.as_str()) || !estaba {
                    a.maestro(format!("{nombre}: -o {parametro}={nuevo}"), &["-P", &format!("{clave}/{parametro}={nuevo}")]);
                }
            }
        }
    }
}

fn parametros_servicio(nombre: &str, propio: (&'static str, Option<String>), con_auth: bool) -> Vec<(&'static str, Option<String>)> {
    let mut parametros = vec![("syslog_name", Some(format!("postfix/{nombre}"))), propio];
    parametros.extend(AUTH_SERVICIO.iter().map(|(p, valor)| (*p, con_auth.then(|| valor.to_string()))));
    parametros
}

fn servicios_plan(a: &mut Armado, actuales: &Valores, v: &Valores) {
    let cambio = |claves: &[&str]| claves.iter().any(|c| actuales.obtener(c) != v.obtener(c));
    if cambio(&["submission", "submission_tls", "submission_auth"]) {
        let tls = ("smtpd_tls_security_level", v.logico("submission_tls").then(|| "encrypt".to_owned()));
        let parametros = parametros_servicio("submission", tls, v.logico("submission_auth"));
        servicio_plan(a, "submission", v.logico("submission"), actuales.logico("submission"), &parametros);
    }
    if cambio(&["smtps", "smtps_auth"]) {
        let nombre = servicio_smtps(a.e);
        let parametros = parametros_servicio(nombre, ("smtpd_tls_wrappermode", Some("yes".to_owned())), v.logico("smtps_auth"));
        servicio_plan(a, nombre, v.logico("smtps"), actuales.logico("smtps"), &parametros);
    }
}

fn certificado_plan(a: &mut Armado, actuales: &Valores, v: &Valores) {
    let e = a.e;
    let metodo = v.texto("metodo_cert");
    let (cert, clave) = rutas_certificado(v);
    let cambio_metodo = actuales.texto("metodo_cert") != metodo;
    let actual_cert = e.param("smtpd_tls_cert_file");
    if !cert.is_empty() {
        if cert != actual_cert || clave != e.param("smtpd_tls_key_file") {
            a.fijar("smtpd_tls_cert_file", &cert);
            a.fijar("smtpd_tls_key_file", &clave);
        }
        if e.v24() {
            a.dovecot("ssl_server_cert_file", &cert);
            a.dovecot("ssl_server_key_file", &clave);
        } else {
            a.dovecot("ssl_cert", &format!("<{cert}"));
            a.dovecot("ssl_key", &format!("<{clave}"));
        }
    }

    // La renovación: qué tiene que quedar instalado para este método.
    let certbot = ["standalone", "proxy", "dns"].contains(&metodo);
    if certbot && !e.hook {
        a.escribir_con(HOOK_RENOVACION, TEXTO_HOOK.to_owned(), Some("755"), false, Some(""));
    }
    if metodo == "npm" && !cert.is_empty() && (!e.vigia || cert != actual_cert) {
        // El script lleva la ruta del certificado: se rehace si cambia.
        a.escribir_con(VIGIA, certificados::texto_vigia(&cert), Some("755"), false, Some(""));
    }

    if let Some(contenedor) = &e.contenedor {
        // Dentro de un contenedor no hay cron: la tarea va en el servidor.
        let orden = format!("{} exec {}", citar(&contenedor.docker), citar(&contenedor.nombre));
        let mut tareas = Vec::new();
        if certbot {
            tareas.push((TareaCron::Renovar, format!("{orden} certbot renew -q")));
        } else if metodo == "npm" {
            tareas.push((TareaCron::Vigia, format!("{orden} {VIGIA}")));
        }
        if cambio_metodo || cert != actual_cert || (!tareas.is_empty() && !(e.hook || e.vigia)) {
            a.plan.cron_servidor = Some(tareas);
        }
        return;
    }

    let mut lineas = Vec::new();
    if certbot && !e.renovacion_auto {
        lineas.push(certificados::linea_cron_renovar("certbot renew -q", true));
    } else if metodo == "npm" {
        lineas.push(certificados::linea_cron(VIGIA, true));
    }
    let deseado = if lineas.is_empty() { String::new() } else { certificados::cron_d(&lineas) };
    if !deseado.is_empty() && !e.hay_cron_d {
        a.plan.avisos.push("El servidor no tiene cron (/etc/cron.d): instale el paquete cron para que la renovación funcione.".to_owned());
    } else if !deseado.is_empty() && normal(&deseado) != normal(&e.cron_panel) {
        a.escribir_con(CRON, deseado, Some("644"), false, Some(&e.cron_panel));
    } else if deseado.is_empty() && !e.cron_panel.is_empty() {
        a.plan.borrar.push(CRON.to_owned());
    }
}

fn origen_plan(a: &mut Armado, origen: &str) {
    if !["sistema", "archivo"].contains(&origen) {
        return;
    }
    let mut ruta = conf_d("10-auth.conf");
    if a.e.archivo(&ruta).is_none() {
        ruta = DOVECOT_CONF.to_owned();
    }
    let mut texto = a.texto(&ruta);
    for (nombre, archivo) in INCLUDES_AUTH {
        let activo = formatos::includes(&texto).iter().any(|(incluido, activo)| incluido == archivo && *activo);
        if *nombre == origen || activo {
            texto = formatos::fijar_include(&texto, archivo, *nombre == origen);
        }
    }
    a.escribir(&ruta, texto);
    if origen == "archivo" && !a.e.hay_usuarios_dovecot {
        a.plan.extras.push((
            format!("Crear {USUARIOS_DOVECOT} vacío (root:dovecot, 640) para las cuentas de Dovecot"),
            format!("touch {USUARIOS_DOVECOT} && chown root:dovecot {USUARIOS_DOVECOT} && chmod 640 {USUARIOS_DOVECOT}"),
        ));
        // Solo si sigue vacío: no se borra uno que ya tenga cuentas.
        a.plan.deshacer.push(format!("[ -s {USUARIOS_DOVECOT} ] || rm -f {USUARIOS_DOVECOT}"));
    }
}

fn buzones_plan(a: &mut Armado, formato: &str, ubicacion: &str) {
    if !a.e.v24() {
        a.dovecot("mail_location", &format!("{formato}:{ubicacion}"));
        return;
    }
    let (ruta, bandeja) = ubicacion.split_once(":INBOX=").unwrap_or((ubicacion, ""));
    a.dovecot("mail_driver", formato);
    a.dovecot("mail_path", ruta);
    if !bandeja.is_empty() {
        a.dovecot("mail_inbox_path", bandeja);
    } else if !a.e.dove("mail_inbox_path").is_empty() {
        a.quitar_dovecot("mail_inbox_path");
    }
}

fn entrega_plan(a: &mut Armado, v: &Valores) {
    match v.texto("entrega") {
        "lmtp" => {
            a.fijar("mailbox_transport", "lmtp:unix:private/dovecot-lmtp");
            a.fijar("mailbox_command", "");
        }
        "lda" => {
            let orden = format!("{} -f \"$SENDER\" -a \"$RECIPIENT\"", a.e.lda);
            a.fijar("mailbox_command", &orden);
            a.fijar("mailbox_transport", "");
        }
        _ => {
            a.fijar("mailbox_transport", "");
            a.fijar("mailbox_command", "");
            // El agente local de Postfix tiene que escribir donde Dovecot lee.
            let maildir = v.texto("formato") == "maildir" && v.texto("ubicacion").starts_with("~/Maildir");
            a.fijar("home_mailbox", if maildir { "Maildir/" } else { "" });
        }
    }
}

fn sockets_plan(a: &mut Armado, actuales: &Valores, v: &Valores) {
    let mut ruta = conf_d("10-master.conf");
    if a.e.archivo(&ruta).is_none() {
        ruta = DOVECOT_CONF.to_owned();
    }
    let texto = a.texto(&ruta);
    let propio = formatos::bloque(&texto, BLOQUE_SOCKETS).unwrap_or_default();
    let privado = format!("{}/private", a.e.cola.trim_end_matches('/'));
    let mut partes = Vec::new();
    for (servicio, socket, modo) in [("auth", "auth", "0660"), ("lmtp", "dovecot-lmtp", "0600")] {
        let campo = format!("socket_{servicio}");
        if v.logico(&campo) {
            partes.push(format!(
                "service {servicio} {{\n  unix_listener {privado}/{socket} {{\n    mode = {modo}\n    user = {}\n    group = {}\n  }}\n}}",
                v.texto("socket_usuario"),
                v.texto("socket_grupo")
            ));
        } else if actuales.logico(&campo) && !propio.contains(&format!("private/{socket}")) {
            a.plan.avisos.push(format!(
                "El socket {privado}/{socket} está configurado a mano en los archivos de Dovecot, fuera del bloque del panel: quítelo usted si ya no lo quiere."
            ));
        }
    }
    a.escribir(&ruta, formatos::poner_bloque(&texto, BLOQUE_SOCKETS, &partes.join("\n")));
}

/// Un relay sin lo que no cuenta para saber si cambió.
#[derive(PartialEq, Eq)]
struct RelayNormal {
    uso: String,
    servidor: String,
    puerto: String,
    seguridad: String,
    autenticar: bool,
    usuario: String,
    aplica: Vec<String>,
    dominios: Vec<String>,
}

fn normalizar_relays(v: &Valores) -> Vec<RelayNormal> {
    let modo = v.texto("relay_modo");
    if modo == "directo" {
        return Vec::new();
    }
    v.relays()
        .iter()
        .map(|r| RelayNormal {
            uso: if modo == "varios" { r.uso.clone() } else { "principal".to_owned() },
            servidor: r.servidor.trim().to_owned(),
            puerto: r.puerto.trim().to_owned(),
            seguridad: r.seguridad.clone(),
            autenticar: r.autenticar,
            usuario: if r.autenticar { r.usuario.trim().to_owned() } else { String::new() },
            aplica: if r.uso == "remitente" { formatos::lista_postfix(&r.aplica) } else { Vec::new() },
            dominios: if r.uso == "destino" { formatos::lista_postfix(&r.dominios) } else { Vec::new() },
        })
        .collect()
}

fn relays_plan(a: &mut Armado, actuales: &Valores, v: &Valores) {
    let e = a.e;
    let viejos = normalizar_relays(actuales);
    let nuevos = normalizar_relays(v);
    let originales: &[Relay] = if v.texto("relay_modo") == "directo" { &[] } else { v.relays() };
    if viejos == nuevos && originales.iter().all(|r| r.clave.is_empty()) {
        return;
    }

    let archivo = |parametro: &str, nombre: &str| formatos::tabla_hash(e.param(parametro)).unwrap_or_else(|| format!("{}/{nombre}", e.dir_postfix));
    let sasl = archivo("smtp_sasl_password_maps", "sasl_passwd");
    let transporte = archivo("transport_maps", "transport");
    let remitentes = archivo("sender_dependent_default_transport_maps", "sender_relay");
    let politica = archivo("smtp_tls_policy_maps", "tls_policy");

    // Lo que en cada tabla es de los relays anteriores se reemplaza; lo
    // demás (entradas propias del usuario) se conserva.
    let nexthops_viejos: Vec<String> = viejos.iter().map(|r| formatos::nexthop(&r.servidor, &r.puerto)).collect();
    let remitentes_viejos: Vec<&String> = viejos.iter().flat_map(|r| &r.aplica).collect();
    let dominios_viejos: Vec<String> = entradas_relay_transporte(e).into_iter().map(|(dominio, _)| dominio).collect();
    let ajenas = |parametro: &str, propia: &dyn Fn(&String) -> bool| -> Pares {
        formatos::leer_mapa(e.mapa(parametro)).into_iter().filter(|(clave, _)| !propia(clave)).collect()
    };
    let mut entradas_sasl = ajenas("smtp_sasl_password_maps", &|k| nexthops_viejos.contains(k) || remitentes_viejos.contains(&k));
    let mut entradas_politica = ajenas("smtp_tls_policy_maps", &|k| nexthops_viejos.contains(k));
    let mut entradas_transporte = ajenas("transport_maps", &|k| dominios_viejos.contains(k));
    let mut entradas_remitentes = Pares::new();

    // (con TLS implícito, nexthop, destino) del relay principal.
    let mut principal: Option<(bool, String, String)> = None;
    let mut respaldo: Option<String> = None;
    let (mut con_tls, mut con_auth, mut auth_remitente) = (false, false, false);
    for (r, original) in nuevos.iter().zip(originales) {
        let nexthop = formatos::nexthop(&r.servidor, &r.puerto);
        let implicito = r.seguridad == "tls";
        let destino = if implicito { format!("{TRANSPORTE_TLS}:{nexthop}") } else { format!("smtp:{nexthop}") };
        con_tls |= implicito;
        entradas_politica.push((nexthop.clone(), if r.seguridad == "ninguna" { "none" } else { "encrypt" }.to_owned()));
        if r.autenticar {
            con_auth = true;
            let anterior = valor(&e.sasl, &original.original).or(valor(&e.sasl, &nexthop)).unwrap_or("");
            let clave = if original.clave.is_empty() { anterior.split_once(':').map_or(anterior, |(_, clave)| clave) } else { &original.clave };
            let credencial = format!("{}:{clave}", r.usuario);
            entradas_sasl.push((nexthop.clone(), credencial.clone()));
            if r.uso == "remitente" {
                auth_remitente = true;
                entradas_sasl.extend(r.aplica.iter().map(|remitente| (remitente.clone(), credencial.clone())));
            }
        }
        match r.uso.as_str() {
            "principal" => principal = Some((implicito, nexthop, destino)),
            "respaldo" => respaldo = Some(nexthop),
            "remitente" => entradas_remitentes.extend(r.aplica.iter().map(|remitente| (remitente.clone(), destino.clone()))),
            "destino" => entradas_transporte.extend(r.dominios.iter().map(|dominio| (dominio.clone(), destino.clone()))),
            _ => {}
        }
    }

    // Relay principal: relayhost; con TLS implícito, el transporte propio.
    match &principal {
        Some((true, _, destino)) => {
            a.fijar("relayhost", "");
            a.fijar("default_transport", destino);
        }
        _ => {
            a.fijar("relayhost", principal.as_ref().map_or("", |(_, nexthop, _)| nexthop));
            if valor(&e.explicitos, "default_transport").unwrap_or("smtp").starts_with(&format!("{TRANSPORTE_TLS}:")) {
                a.fijar("default_transport", "smtp");
            }
        }
    }
    if respaldo.is_some() || valor(&e.explicitos, "smtp_fallback_relay").is_some_and(|actual| !actual.is_empty()) {
        a.fijar("smtp_fallback_relay", respaldo.as_deref().unwrap_or(""));
    }

    tabla_plan(a, "sender_dependent_default_transport_maps", &remitentes, &entradas_remitentes, false);
    tabla_plan(a, "transport_maps", &transporte, &entradas_transporte, false);
    tabla_plan(a, "smtp_tls_policy_maps", &politica, &entradas_politica, false);
    tabla_plan(a, "smtp_sasl_password_maps", &sasl, &entradas_sasl, true);
    for (_, credencial) in &mut entradas_sasl {
        secreto::borrar(credencial);
    }
    if !e.param("sender_dependent_relayhost_maps").is_empty() && viejos.iter().any(|r| !r.aplica.is_empty()) {
        // Sus entradas pasaron a la tabla de transportes por remitente.
        a.fijar("sender_dependent_relayhost_maps", "");
    }

    if con_auth {
        a.fijar("smtp_sasl_auth_enable", "yes");
        a.fijar("smtp_sasl_security_options", "noanonymous");
        a.fijar("smtp_sasl_tls_security_options", "noanonymous");
    } else if e.param("smtp_sasl_auth_enable") == "yes" {
        a.fijar("smtp_sasl_auth_enable", "no");
    }
    a.fijar("smtp_sender_dependent_authentication", si_no(auth_remitente));

    let existe = formatos::servicio(&e.servicios, TRANSPORTE_TLS, "unix").is_some();
    let clave = format!("{TRANSPORTE_TLS}/unix");
    if con_tls && !existe {
        let entrada = entrada_servicio(e, TRANSPORTE_TLS, "unix", "smtp");
        a.maestro(format!("Crear el transporte {TRANSPORTE_TLS} para los relays con TLS implícito"), &["-M", &format!("{clave}={entrada}")]);
        for opcion in ["smtp_tls_wrappermode=yes", "smtp_tls_security_level=encrypt"] {
            a.maestro(format!("{TRANSPORTE_TLS}: -o {opcion}"), &["-P", &format!("{clave}/{opcion}")]);
        }
    } else if !con_tls && existe {
        a.maestro(format!("Quitar el transporte {TRANSPORTE_TLS}"), &["-MX", &clave]);
    }
}

/// Una tabla de los relays: su archivo, y el parámetro que la nombra.
///
/// Si las entradas son las que ya tiene, el archivo no se toca: puede
/// tener comentarios del usuario.
fn tabla_plan(a: &mut Armado, parametro: &str, ruta: &str, entradas: &Pares, secreto: bool) {
    let e = a.e;
    let es_la_tabla = formatos::tabla_hash(e.param(parametro)).as_deref() == Some(ruta);
    let antes = if es_la_tabla { e.mapa(parametro) } else { "" };
    let igual = !antes.is_empty() && formatos::leer_mapa(antes) == *entradas;
    if (!entradas.is_empty() || !antes.is_empty()) && !igual {
        let encabezado = format!("Generado por el Panel de Administración (relays de salida).\nDespués de editarlo a mano: postmap {ruta}");
        let texto = formatos::escribir_mapa(entradas, &encabezado);
        a.escribir_con(ruta, texto, Some(if secreto { "600" } else { "644" }), secreto, Some(antes));
        if a.plan.archivos.iter().any(|archivo| archivo.ruta == ruta) {
            a.plan.postmap.insert(ruta.to_owned());
            let tipo = if es_la_tabla { formatos::tipo_tabla(e.param(parametro), ruta) } else { None };
            a.plan.tipos.push((ruta.to_owned(), tipo.unwrap_or_else(|| e.tipo_tabla.clone())));
        }
    }
    if !entradas.is_empty() {
        let tabla = a.tabla(parametro, ruta);
        a.fijar(parametro, &tabla);
    } else if es_la_tabla {
        a.fijar(parametro, "");
    }
}

// --- Vista previa ---------------------------------------------------------

/// Lo que cambia en un archivo (o en un paso), para mostrar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parte {
    pub archivo: String,
    pub texto: String,
}

fn o_vacio(texto: &str) -> &str {
    if texto.is_empty() { "(vacío)" } else { texto }
}

/// Lo que cambia en cada archivo, y los avisos.
pub fn vista_previa(e: &Estado, plan: &Plan) -> (Vec<Parte>, Vec<String>) {
    let mut partes = Vec::new();
    let mut parte = |archivo: &str, texto: String| partes.push(Parte { archivo: archivo.to_owned(), texto });
    if !plan.postconf.is_empty() {
        let lineas: Vec<String> = plan
            .postconf
            .iter()
            .flat_map(|(parametro, nuevo)| [format!("{parametro} = {}", o_vacio(nuevo)), format!("    antes: {}", o_vacio(e.param(parametro)))])
            .collect();
        parte(&format!("{}/main.cf", e.dir_postfix), lineas.join("\n"));
    }
    if !plan.master.is_empty() {
        let lineas: Vec<&str> = plan.master.iter().map(|(descripcion, _)| descripcion.as_str()).collect();
        parte(&format!("{}/master.cf", e.dir_postfix), lineas.join("\n"));
    }
    for archivo in &plan.archivos {
        let mut texto = if archivo.secreto {
            format!("Se reescribe con {} entrada(s). No se muestra porque tiene contraseñas.", formatos::leer_mapa(&archivo.despues).len())
        } else if archivo.nuevo() {
            format!("Archivo nuevo:\n\n{}", archivo.despues)
        } else {
            formatos::diferencias(&archivo.ruta, archivo.antes.as_deref().unwrap_or(""), &archivo.despues)
        };
        if plan.postmap.contains(&archivo.ruta) {
            texto += "\n(se regenera la tabla con postmap)";
        }
        parte(&archivo.ruta, texto);
    }
    for ruta in &plan.borrar {
        parte(ruta, "Se borra.".to_owned());
    }
    for (descripcion, _) in &plan.extras {
        parte("Otros pasos", descripcion.clone());
    }
    if let Some(tareas) = &plan.cron_servidor {
        let texto = if tareas.is_empty() {
            "Se quitan las tareas del panel.".to_owned()
        } else {
            tareas.iter().map(|(_, orden)| orden.as_str()).collect::<Vec<_>>().join("\n")
        };
        parte("Cron del servidor (fuera del contenedor)", texto);
    }
    let mut avisos = plan.avisos.clone();
    if plan.reiniciar_postfix {
        avisos.push("Postfix se reinicia (no solo se recarga): cambian las interfaces o los protocolos de red.".to_owned());
    }
    (partes, avisos)
}

/// La vista previa como un solo texto.
pub fn texto_vista(partes: &[Parte]) -> String {
    partes.iter().map(|parte| format!("=== {} ===\n{}", parte.archivo, parte.texto)).collect::<Vec<_>>().join("\n\n")
}

/// Crea un archivo con lo que llegue por la entrada, sin que nadie más
/// pueda leerlo mientras se escribe.
pub fn cmd_crear_archivo(ruta: &str, modo: &str) -> String {
    let carpeta = match ruta.rsplit_once('/') {
        Some(("", _)) => "/",
        Some((carpeta, _)) => carpeta,
        None => ".",
    };
    format!("umask 077 && mkdir -p {} && cat > {ruta} && chmod {modo} {ruta}", citar(carpeta), ruta = citar(ruta))
}

// --- Obtener el certificado -----------------------------------------------

/// Un archivo que hay que dejar escrito antes de llamar a certbot.
#[derive(Clone, PartialEq, Eq)]
pub struct ArchivoCertbot {
    pub ruta: String,
    pub texto: String,
    pub modo: &'static str,
}

impl fmt::Debug for ArchivoCertbot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArchivoCertbot").field("ruta", &self.ruta).field("modo", &self.modo).finish_non_exhaustive()
    }
}

impl Drop for ArchivoCertbot {
    fn drop(&mut self) {
        secreto::borrar(&mut self.texto);
    }
}

/// Lo que hace falta para obtener el certificado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certbot {
    /// La orden de certbot. No lleva secretos.
    pub orden: String,
    pub archivos: Vec<ArchivoCertbot>,
}

/// La orden de certbot y los archivos que necesita, o qué falta.
pub fn preparar_certificado(e: &Estado, v: &Valores) -> Result<Certbot, String> {
    let metodo = v.texto("metodo_cert");
    if !["standalone", "proxy", "dns"].contains(&metodo) {
        return Err("Este método no obtiene certificados con certbot.".to_owned());
    }
    if !e.certbot {
        return Err("certbot no está instalado. Instálelo desde el Administrador de programas (paquete certbot).".to_owned());
    }
    if let Some(problema) = certificados::validar_dominios(v.texto("dominios_cert"), metodo == "dns") {
        return Err(problema);
    }
    let email = v.texto("email_cert").trim();
    if !email.is_empty() && !certificados::correo_valido(email) {
        return Err("La dirección para los avisos no es válida.".to_owned());
    }
    let mut archivos = Vec::new();
    if !e.hook {
        archivos.push(ArchivoCertbot { ruta: HOOK_RENOVACION.to_owned(), texto: TEXTO_HOOK.to_owned(), modo: "755" });
    }
    let puerto = v.texto("puerto_certbot").trim();
    let mut proveedor = None;
    if metodo == "dns" {
        let p = certificados::proveedor(v.texto("proveedor_dns")).ok_or("Elija el proveedor de DNS.")?;
        if !e.complementos.iter().any(|c| c == p.complemento) {
            return Err(format!(
                "Falta el complemento {} de certbot. Instálelo desde el Administrador de programas (paquete {}).",
                p.complemento, p.paquete
            ));
        }
        let actual = e.credencial(p.clave);
        let mut guardados = certificados::leer_credenciales(p, actual);
        let mut datos = Pares::new();
        let mut falta = None;
        for campo in p.campos {
            let escrito = v.texto(&p.clave_campo(campo.dato)).trim();
            // Va a un archivo de líneas: un salto agregaría otra clave.
            if escrito.contains(['\n', '\r']) {
                return Err(format!("«{}» de {} no puede tener saltos de línea.", campo.etiqueta, p.nombre));
            }
            let dato = if escrito.is_empty() { valor(&guardados, campo.dato).unwrap_or("") } else { escrito };
            if dato.is_empty() && falta.is_none() {
                falta = Some(format!("Falta «{}» de {}.", campo.etiqueta, p.nombre));
            }
            datos.push((campo.dato.to_owned(), dato.to_owned()));
        }
        // Si los datos son los que ya están guardados, el archivo no se
        // toca: puede tener comentarios del usuario.
        let cambian = p.campos.iter().any(|campo| valor(&datos, campo.dato) != valor(&guardados, campo.dato));
        let resultado = if let Some(falta) = falta {
            Err(falta)
        } else if p.aws && !actual.trim().is_empty() && actual.contains("aws_access_key_id") && cambian {
            Err(format!(
                "Ya existe {} con otras credenciales de AWS: el panel no lo reemplaza. Edítelo a mano o deje vacíos los datos para usar los que tiene.",
                p.archivo()
            ))
        } else {
            if cambian {
                archivos.push(ArchivoCertbot { ruta: p.archivo(), texto: certificados::texto_credenciales(p, &datos), modo: "600" });
            }
            Ok(())
        };
        for (_, dato) in datos.iter_mut().chain(guardados.iter_mut()) {
            secreto::borrar(dato);
        }
        resultado?;
        proveedor = Some(p);
    } else if metodo == "proxy" && !puerto_certbot_valido(puerto) {
        return Err("Elija un puerto entre 1024 y 65535 para certbot.".to_owned());
    }
    let propagacion = v.texto("propagacion_dns");
    let orden = certificados::cmd_certbot(metodo, v.texto("dominios_cert"), email, puerto, proveedor, (!propagacion.is_empty()).then_some(propagacion));
    Ok(Certbot { orden, archivos })
}
