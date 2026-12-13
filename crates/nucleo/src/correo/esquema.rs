//! Descripción de los parámetros de Postfix y Dovecot que se ven en la
//! sección.
//!
//! Aquí no hay interfaz ni red: solo tablas. Cada campo dice su clave, su
//! etiqueta y de qué tipo es; la interfaz mira el tipo y arma el control
//! que corresponde. Qué parámetro real de Postfix o Dovecot hay detrás de
//! cada clave lo saben `lectura` y `plan`, porque muchos campos tocan
//! varios parámetros a la vez o cambian de nombre según la versión.
//!
//! Todo campo puede llevar `si`: las condiciones para que se muestre.
//!
//! Las opciones de un combo pueden ser fijas (`opciones`) o salir de una
//! `fuente` que da el servidor (los usuarios del sistema, los certificados
//! que encontró...). Si la fuente depende de otro campo (`segun`), da unas
//! opciones por cada valor de ese campo.

use std::sync::OnceLock;

use super::certificados::{PROVEEDORES, TipoDato};

/// Valor y texto de cada opción.
pub type Opciones = Vec<(String, String)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condicion {
    Texto(&'static str),
    Logico(bool),
}

/// Las opciones que dependen del servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fuente {
    Hostname,
    Redes,
    Usuarios,
    Grupos,
    Certificados,
    Claves,
    CertsNpm,
    ProveedoresDns,
    FormatosUsuario,
    Ubicaciones,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tipo {
    /// Lo que depende del usuario: nombres, dominios, direcciones. La
    /// sugerencia es una fuente cuyo primer valor se propone.
    Texto { sugerencia: Option<Fuente> },
    /// Contraseñas y tokens; nunca vuelven del servidor.
    Secreto,
    /// Cuadro combinado; `editable` si admite un valor propio.
    Opcion { opciones: Opciones, fuente: Option<Fuente>, segun: Option<&'static str>, editable: bool },
    /// Una pregunta con sus respuestas.
    Radio { opciones: Opciones },
    /// Casilla.
    SiNo,
    /// Lista de casillas; `otros` si se pueden agregar valores.
    Multiple { opciones: Opciones, fuente: Option<Fuente>, otros: bool },
    /// Tabla de relays, cada uno editado en un diálogo.
    Relays { campos: Vec<Campo> },
    /// Texto que se arma con lo que se detectó. Con `segun`, hay un texto
    /// por cada valor de ese campo.
    Nota { segun: Option<&'static str> },
    /// Un botón que hace algo en el acto (obtener el certificado).
    Accion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Campo {
    pub clave: String,
    pub etiqueta: String,
    pub ayuda: Option<String>,
    pub si: Vec<(&'static str, Vec<Condicion>)>,
    pub tipo: Tipo,
}

impl Campo {
    fn nuevo(clave: &str, etiqueta: &str, tipo: Tipo) -> Campo {
        Campo { clave: clave.to_owned(), etiqueta: etiqueta.to_owned(), ayuda: None, si: Vec::new(), tipo }
    }

    fn ayuda(mut self, ayuda: &str) -> Campo {
        self.ayuda = Some(ayuda.to_owned());
        self
    }

    /// Se muestra solo si `clave` vale alguno de `valores`.
    fn si(mut self, clave: &'static str, valores: &[&'static str]) -> Campo {
        self.si.push((clave, valores.iter().map(|v| Condicion::Texto(v)).collect()));
        self
    }

    /// Se muestra solo si la casilla `clave` está marcada.
    fn si_marcada(mut self, clave: &'static str) -> Campo {
        self.si.push((clave, vec![Condicion::Logico(true)]));
        self
    }
}

fn pares(opciones: &[(&str, &str)]) -> Opciones {
    opciones.iter().map(|(valor, texto)| (valor.to_string(), texto.to_string())).collect()
}

fn iguales(opciones: &[&str]) -> Opciones {
    opciones.iter().map(|valor| (valor.to_string(), valor.to_string())).collect()
}

fn texto(clave: &str, etiqueta: &str) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Texto { sugerencia: None })
}

fn secreto(clave: &str, etiqueta: &str) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Secreto)
}

fn opcion(clave: &str, etiqueta: &str, opciones: Opciones) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Opcion { opciones, fuente: None, segun: None, editable: false })
}

fn opcion_de(clave: &str, etiqueta: &str, fuente: Fuente, editable: bool) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Opcion { opciones: Vec::new(), fuente: Some(fuente), segun: None, editable })
}

fn radio(clave: &str, etiqueta: &str, opciones: &[(&str, &str)]) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Radio { opciones: pares(opciones) })
}

fn si_no(clave: &str, etiqueta: &str) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::SiNo)
}

fn multiple(clave: &str, etiqueta: &str, opciones: Opciones, fuente: Option<Fuente>, otros: bool) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Multiple { opciones, fuente, otros })
}

fn nota(clave: &str, etiqueta: &str, segun: Option<&'static str>) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Nota { segun })
}

// --- Valores fijos ---------------------------------------------------------

const MEGA: u64 = 1024 * 1024;

fn tamanos(megas: &[(u64, &str)]) -> Opciones {
    let mut opciones: Opciones = megas.iter().map(|(cantidad, texto)| ((cantidad * MEGA).to_string(), texto.to_string())).collect();
    opciones.push(("0".to_owned(), "Sin límite".to_owned()));
    opciones
}

/// Los destinos locales habituales; se agregan los que ya tenga el servidor.
const DESTINOS: &[&str] = &["$myhostname", "localhost.$mydomain", "localhost", "$mydomain"];

pub const RESTRICCIONES_RELAY: &[(&str, &str)] = &[
    ("permit_mynetworks", "Permitir a las redes de confianza"),
    ("permit_sasl_authenticated", "Permitir a los usuarios autenticados"),
    ("reject_unauth_destination", "Rechazar el resto de los destinos ajenos (evita ser un relay abierto)"),
    ("defer_unauth_destination", "Aplazar el resto de los destinos ajenos (como rechazar, pero el remitente reintenta)"),
];

const MECANISMOS: &[(&str, &str)] = &[
    ("plain", "PLAIN"),
    ("login", "LOGIN (clientes antiguos de Outlook)"),
    ("cram-md5", "CRAM-MD5"),
    ("digest-md5", "DIGEST-MD5"),
    ("scram-sha-1", "SCRAM-SHA-1"),
    ("scram-sha-256", "SCRAM-SHA-256"),
];

const FORMATOS_BUZON: &[(&str, &str)] = &[
    ("maildir", "Maildir (un archivo por mensaje)"),
    ("mbox", "mbox (un archivo por carpeta)"),
    ("sdbox", "sdbox (formato propio de Dovecot, un archivo por mensaje)"),
    ("mdbox", "mdbox (formato propio de Dovecot, varios mensajes por archivo)"),
];

const PUERTOS_RELAY: &[(&str, &str)] = &[("587", "587 (submission)"), ("465", "465 (smtps)"), ("25", "25 (smtp)"), ("2525", "2525")];

pub const SEGURIDAD_RELAY: &[(&str, &str)] = &[("starttls", "STARTTLS (obligatorio)"), ("tls", "TLS implícito"), ("ninguna", "Ninguna")];

pub const USOS_RELAY: &[(&str, &str)] = &[
    ("principal", "Todo el correo saliente"),
    ("remitente", "El de ciertos remitentes"),
    ("destino", "El dirigido a ciertos dominios"),
    ("respaldo", "Respaldo, si el principal no responde"),
];

const PROPAGACION_DNS: &[(&str, &str)] = &[("10", "10 segundos"), ("30", "30 segundos"), ("60", "1 minuto"), ("120", "2 minutos"), ("300", "5 minutos")];

pub const PUERTOS_CERTBOT: &[&str] = &["8080", "8888", "8402"];

pub const ESCUCHAR: &[(&str, &str)] = &[("*, ::", "Todas"), ("127.0.0.1, ::1", "Solo este equipo")];

const CERTBOT: &[&str] = &["standalone", "proxy", "dns"];

// --- Los campos de un relay ----------------------------------------------

fn armar_relay() -> Vec<Campo> {
    vec![
        radio("uso", "¿Qué correo sale por este relay?", USOS_RELAY),
        texto("servidor", "Servidor del relay").ayuda("Por ejemplo smtp.proveedor.com"),
        opcion("puerto", "Puerto", pares(PUERTOS_RELAY)),
        radio("seguridad", "Seguridad de la conexión", SEGURIDAD_RELAY),
        si_no("autenticar", "El relay pide usuario y contraseña"),
        texto("usuario", "Usuario").si_marcada("autenticar"),
        secreto("clave", "Contraseña").si_marcada("autenticar").ayuda("Si el relay ya tenía una contraseña guardada, déjela vacía para conservarla."),
        texto("aplica", "Remitentes")
            .si("uso", &["remitente"])
            .ayuda("Direcciones completas o dominios con @ delante, separados por comas: ana@ejemplo.com, @ventas.ejemplo.com"),
        texto("dominios", "Dominios de destino").si("uso", &["destino"]).ayuda("Separados por comas: gmail.com, outlook.com"),
    ]
}

pub fn campos_relay() -> &'static [Campo] {
    static CAMPOS: OnceLock<Vec<Campo>> = OnceLock::new();
    CAMPOS.get_or_init(armar_relay)
}

// --- Pestañas ---------------------------------------------------------------

/// Los campos para los datos de cada proveedor DNS.
fn campos_proveedores() -> Vec<Campo> {
    let mut campos = Vec::new();
    for proveedor in PROVEEDORES {
        for dato in proveedor.campos {
            let clave = proveedor.clave_campo(dato.dato);
            let campo = match dato.tipo {
                TipoDato::Secreto => secreto(&clave, dato.etiqueta).ayuda("Si ya hay uno guardado, déjelo vacío para conservarlo."),
                TipoDato::Opciones(opciones) => opcion(&clave, dato.etiqueta, pares(opciones)),
                TipoDato::Texto => texto(&clave, dato.etiqueta),
            };
            campos.push(campo.si("metodo_cert", &["dns"]).si("proveedor_dns", &[proveedor.clave]));
        }
    }
    campos
}

fn armar_pestanas() -> Vec<(&'static str, Vec<Campo>)> {
    let niveles_tls: &[(&str, &str)] = &[("none", "Sin TLS"), ("may", "Opcional (recomendado)"), ("encrypt", "Obligatorio")];
    let mut certificados = vec![
        nota("deteccion_80", "Uso del puerto 80", None),
        radio(
            "metodo_cert",
            "¿Cómo se obtiene y renueva el certificado?",
            &[
                ("standalone", "Certbot, usando el puerto 80 directamente"),
                ("proxy", "Certbot, a través del proxy inverso"),
                ("dns", "Certbot, con el desafío DNS (no usa puertos)"),
                ("npm", "El certificado que ya renueva Nginx Proxy Manager"),
                ("propio", "Un certificado propio"),
            ],
        ),
        texto("dominios_cert", "Dominios del certificado")
            .si("metodo_cert", CERTBOT)
            .ayuda("Separados por comas. El primero da nombre al certificado. Con el desafío DNS se admite *.ejemplo.com"),
        texto("email_cert", "Correo para los avisos de Let's Encrypt")
            .si("metodo_cert", CERTBOT)
            .ayuda("Opcional: sirve para que avisen si la renovación falla."),
        Campo::nuevo(
            "puerto_certbot",
            "Puerto en el que escucha certbot",
            Tipo::Opcion { opciones: iguales(PUERTOS_CERTBOT), fuente: None, segun: None, editable: true },
        )
        .si("metodo_cert", &["proxy"]),
        nota("instrucciones_proxy", "Qué configurar en el proxy", None).si("metodo_cert", &["proxy"]),
        opcion_de("proveedor_dns", "Proveedor de DNS", Fuente::ProveedoresDns, false).si("metodo_cert", &["dns"]),
    ];
    certificados.extend(campos_proveedores());
    certificados.extend([
        opcion("propagacion_dns", "Espera para que se propague el registro", pares(PROPAGACION_DNS)).si("metodo_cert", &["dns"]),
        nota("estado_complemento", "Complemento de certbot", Some("proveedor_dns")).si("metodo_cert", &["dns"]),
        opcion_de("cert_npm", "Certificado de Nginx Proxy Manager", Fuente::CertsNpm, false).si("metodo_cert", &["npm"]),
        opcion_de("cert_propio", "Archivo del certificado (cadena completa)", Fuente::Certificados, true).si("metodo_cert", &["propio"]),
        opcion_de("clave_propia", "Archivo de la clave privada", Fuente::Claves, true).si("metodo_cert", &["propio"]),
        nota("renovacion", "Renovación", Some("metodo_cert")),
        Campo::nuevo("obtener_cert", "Obtener certificado ahora", Tipo::Accion).si("metodo_cert", CERTBOT),
    ]);

    vec![
        (
            "General",
            vec![
                Campo::nuevo("hostname", "Nombre del servidor (myhostname)", Tipo::Texto { sugerencia: Some(Fuente::Hostname) })
                    .ayuda("El nombre completo con que el servidor se presenta, por ejemplo mail.ejemplo.com"),
                texto("dominio", "Dominio (mydomain)").ayuda("Por ejemplo ejemplo.com"),
                radio(
                    "origen",
                    "¿Qué se pone después de la @ en el correo que sale del servidor? (myorigin)",
                    &[("$myhostname", "El nombre del servidor"), ("$mydomain", "El dominio")],
                ),
                multiple("destinos", "Destinos que este servidor entrega en sus buzones (mydestination)", iguales(DESTINOS), None, true),
                radio("interfaces", "¿En qué interfaces recibe correo? (inet_interfaces)", &[("all", "Todas"), ("loopback-only", "Solo este equipo")]),
                radio("protocolos_ip", "Protocolos de red (inet_protocols)", &[("all", "IPv4 e IPv6"), ("ipv4", "Solo IPv4"), ("ipv6", "Solo IPv6")]),
                multiple("redes", "Redes de confianza, que pueden enviar sin autenticarse (mynetworks)", Vec::new(), Some(Fuente::Redes), true),
                opcion("tamano_mensaje", "Tamaño máximo de un mensaje (message_size_limit)", tamanos(&[(10, "10 MB"), (25, "25 MB"), (50, "50 MB"), (100, "100 MB")])),
                opcion("tamano_buzon", "Tamaño máximo de un buzón (mailbox_size_limit)", tamanos(&[(512, "512 MB"), (1024, "1 GB"), (5 * 1024, "5 GB"), (10 * 1024, "10 GB")])),
            ],
        ),
        (
            "Servicios y puertos",
            vec![
                si_no("submission", "Activar submission, puerto 587 (envío de los clientes de correo)"),
                si_no("submission_tls", "Exigir TLS en el puerto 587").si_marcada("submission"),
                si_no("submission_auth", "Exigir autenticación en el puerto 587").si_marcada("submission"),
                si_no("smtps", "Activar smtps, puerto 465 (TLS implícito)"),
                si_no("smtps_auth", "Exigir autenticación en el puerto 465").si_marcada("smtps"),
            ],
        ),
        ("Certificados", certificados),
        (
            "TLS",
            vec![
                radio("tls_entrada", "TLS en el correo que llega al puerto 25 (smtpd_tls_security_level)", niveles_tls),
                radio("tls_salida", "TLS en el correo que sale hacia otros servidores (smtp_tls_security_level)", niveles_tls),
                opcion("tls_minimo", "Versión mínima de TLS", pares(&[("TLSv1.2", "TLS 1.2"), ("TLSv1.3", "TLS 1.3")])),
                si_no("tls_solo_auth", "Autenticar solo sobre conexiones cifradas (smtpd_tls_auth_only)"),
                radio("dovecot_ssl", "TLS en IMAP y POP3 (ssl de Dovecot)", &[("no", "Desactivado"), ("yes", "Activado"), ("required", "Obligatorio")]),
                nota("certificado_en_uso", "Certificado", None),
            ],
        ),
        (
            "Relay de salida",
            vec![
                radio(
                    "relay_modo",
                    "¿Cómo sale el correo?",
                    &[("directo", "Directo a cada destino, sin relay"), ("uno", "Por un relay, todo el correo"), ("varios", "Por varios relays")],
                ),
                multiple(
                    "relay_criterios",
                    "¿Cómo se elige el relay?",
                    pares(&[("remitente", "Según el remitente"), ("destino", "Según el dominio de destino"), ("respaldo", "Con un relay de respaldo")]),
                    None,
                    false,
                )
                .si("relay_modo", &["varios"]),
                Campo::nuevo("relays", "Relays", Tipo::Relays { campos: armar_relay() }).si("relay_modo", &["uno", "varios"]),
            ],
        ),
        (
            "Autenticación",
            vec![
                si_no("sasl_entrada", "Autenticar a los clientes con Dovecot (smtpd_sasl_auth_enable)"),
                multiple("restricciones", "Quién puede enviar a destinos ajenos (smtpd_relay_restrictions)", pares(RESTRICCIONES_RELAY), None, false),
                multiple("mecanismos", "Mecanismos de autenticación de Dovecot (auth_mechanisms)", pares(MECANISMOS), None, false),
                si_no("sin_cifrar", "Prohibir contraseñas sin cifrar fuera de TLS"),
                opcion_de("formato_usuario", "Cómo se escribe el nombre de usuario (auth_username_format)", Fuente::FormatosUsuario, false),
                radio(
                    "origen_usuarios",
                    "¿De dónde salen los usuarios?",
                    &[("sistema", "Los usuarios del sistema"), ("archivo", "Un archivo propio de Dovecot (/etc/dovecot/users)")],
                ),
            ],
        ),
        (
            "Buzones y entrega",
            vec![
                radio("formato", "Formato de los buzones", FORMATOS_BUZON),
                Campo::nuevo(
                    "ubicacion",
                    "Ubicación de los buzones",
                    Tipo::Opcion { opciones: Vec::new(), fuente: Some(Fuente::Ubicaciones), segun: Some("formato"), editable: true },
                ),
                radio(
                    "entrega",
                    "¿Cómo entrega Postfix el correo a los buzones?",
                    &[
                        ("local", "Con su propio agente de entrega (local)"),
                        ("lmtp", "A Dovecot por LMTP (recomendado)"),
                        ("lda", "A Dovecot con su agente de entrega (LDA)"),
                    ],
                ),
                si_no("socket_auth", "Socket de autenticación para Postfix"),
                si_no("socket_lmtp", "Socket LMTP para Postfix"),
                opcion_de("socket_usuario", "Usuario dueño de los sockets", Fuente::Usuarios, false).si_marcada("socket_auth"),
                opcion_de("socket_grupo", "Grupo de los sockets", Fuente::Grupos, false).si_marcada("socket_auth"),
            ],
        ),
        (
            "Protocolos de Dovecot",
            vec![
                multiple("protocolos", "Protocolos (protocols)", pares(&[("imap", "IMAP"), ("pop3", "POP3"), ("lmtp", "LMTP")]), None, false),
                radio("escuchar", "¿En qué interfaces escucha? (listen)", ESCUCHAR),
            ],
        ),
    ]
}

/// Las pestañas de la sección, con los datos de cada proveedor DNS en su
/// lugar.
pub fn pestanas() -> &'static [(&'static str, Vec<Campo>)] {
    static PESTANAS: OnceLock<Vec<(&'static str, Vec<Campo>)>> = OnceLock::new();
    PESTANAS.get_or_init(armar_pestanas)
}

// --- Formatos de usuario y ubicaciones según la versión de Dovecot -------
//
// La 2.4 cambió la sintaxis de las variables: %u pasó a %{user}, %n a
// %{user|username} y %d a %{user|domain}.

pub fn formatos_usuario(version: &str) -> &'static [(&'static str, &'static str)] {
    if version == "2.4" {
        &[
            ("%{user | lower}", "Completo, en minúsculas (ana@ejemplo.com)"),
            ("%{user | username | lower}", "Solo la parte local, en minúsculas (ana)"),
            ("%{user}", "Tal como lo escribe el usuario"),
        ]
    } else {
        &[
            ("%Lu", "Completo, en minúsculas (ana@ejemplo.com)"),
            ("%Ln", "Solo la parte local, en minúsculas (ana)"),
            ("%u", "Tal como lo escribe el usuario"),
        ]
    }
}

pub fn ubicaciones(version: &str, formato: &str) -> &'static [&'static str] {
    match (version == "2.4", formato) {
        (false, "maildir") => &["~/Maildir", "/var/vmail/%d/%n/Maildir"],
        (false, "mbox") => &["~/mail:INBOX=/var/mail/%u"],
        (false, "sdbox") => &["~/mail", "/var/vmail/%d/%n"],
        (false, "mdbox") => &["~/mdbox", "/var/vmail/%d/%n"],
        (true, "maildir") => &["~/Maildir", "/var/vmail/%{user | domain}/%{user | username}/Maildir"],
        (true, "mbox") => &["~/mail:INBOX=/var/mail/%{user}"],
        (true, "sdbox") => &["~/mail", "/var/vmail/%{user | domain}/%{user | username}"],
        (true, "mdbox") => &["~/mdbox", "/var/vmail/%{user | domain}/%{user | username}"],
        _ => &[],
    }
}
