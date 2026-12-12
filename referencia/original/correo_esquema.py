"""Descripción de los parámetros de Postfix y Dovecot que se ven en la página.

Aquí no hay interfaz ni red: solo tablas, como en `compose_esquema`. Cada
campo dice su clave, su etiqueta y de qué tipo es; `correo.js` mira el tipo
y arma el control que corresponde. Qué parámetro real de Postfix o Dovecot
hay detrás de cada clave lo sabe `logica.correo`, porque muchos campos tocan
varios parámetros a la vez o cambian de nombre según la versión.

Los tipos:

    Texto      lo que depende del usuario: nombres, dominios, direcciones
    Secreto    contraseñas y tokens; nunca vuelven a la página
    Opcion     cuadro combinado; `editable` si admite un valor propio
    Radio      botones de opción; la etiqueta es la pregunta
    SiNo       casilla
    Multiple   lista de casillas; `otros` si se pueden agregar valores
    Relays     tabla de relays, cada uno editado en un diálogo
    Nota       texto que arma la página con lo que se detectó
    Accion     un botón que hace algo en el acto (obtener el certificado)

Todo campo puede llevar `si`: las condiciones para que se muestre. Es un
diccionario {clave: [valores]}; se cumple si el valor de esa clave está en
la lista (o, si es una lista de casillas, si alguna marcada está).

Las opciones de un combo pueden ser fijas (`opciones`) o salir de una
`fuente` que manda el servidor (los usuarios del sistema, los certificados
que encontró...). Si la fuente depende de otro campo (`segun`), la fuente es
un diccionario por valor de ese campo.
"""


# --- Tipos de campo ------------------------------------------------------

class Campo:
    def __init__(self, clave, etiqueta, ayuda=None, si=None):
        self.clave = clave
        self.etiqueta = etiqueta
        self.ayuda = ayuda
        self.si = si or {}

    def serializar(self):
        datos = {"tipo": type(self).__name__, "clave": self.clave,
                 "etiqueta": self.etiqueta}
        if self.ayuda:
            datos["ayuda"] = self.ayuda
        if self.si:
            datos["si"] = self.si
        for atributo in ("opciones", "fuente", "segun", "editable", "otros",
                         "campos", "sugerencia"):
            valor = getattr(self, atributo, None)
            if valor not in (None, False):
                datos[atributo] = (
                    [c.serializar() for c in valor] if atributo == "campos"
                    else valor)
        return datos


class Texto(Campo):
    def __init__(self, clave, etiqueta, sugerencia=None, **kw):
        super().__init__(clave, etiqueta, **kw)
        # Una fuente cuyo primer valor se propone si el campo está vacío.
        self.sugerencia = sugerencia


class Secreto(Campo):
    pass


class Opcion(Campo):
    def __init__(self, clave, etiqueta, opciones=None, fuente=None,
                 segun=None, editable=False, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.opciones = opciones
        self.fuente = fuente
        self.segun = segun
        self.editable = editable


class Radio(Campo):
    def __init__(self, clave, etiqueta, opciones, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.opciones = opciones


class SiNo(Campo):
    pass


class Multiple(Campo):
    def __init__(self, clave, etiqueta, opciones=None, fuente=None,
                 otros=False, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.opciones = opciones
        self.fuente = fuente
        # Si se pueden agregar valores que no están en la lista (una red
        # propia, un destino más).
        self.otros = otros


class Relays(Campo):
    def __init__(self, clave, etiqueta, campos, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.campos = campos


class Nota(Campo):
    """Un texto informativo; `clave` dice cuál de los que manda el servidor.

    Con `segun`, el servidor manda un texto por cada valor de ese campo.
    El texto puede nombrar otros campos entre llaves ({puerto_certbot}) y
    la página los reemplaza por lo que tengan en ese momento.
    """

    def __init__(self, clave, etiqueta, segun=None, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.segun = segun


class Accion(Campo):
    pass


# --- Valores fijos ---------------------------------------------------------

MEGA = 1024 * 1024

TAMANOS_MENSAJE = [
    (str(10 * MEGA), "10 MB"),
    (str(25 * MEGA), "25 MB"),
    (str(50 * MEGA), "50 MB"),
    (str(100 * MEGA), "100 MB"),
    ("0", "Sin límite"),
]

TAMANOS_BUZON = [
    (str(512 * MEGA), "512 MB"),
    (str(1024 * MEGA), "1 GB"),
    (str(5 * 1024 * MEGA), "5 GB"),
    (str(10 * 1024 * MEGA), "10 GB"),
    ("0", "Sin límite"),
]

# Los destinos locales habituales; se agregan los que ya tenga el servidor.
DESTINOS = ["$myhostname", "localhost.$mydomain", "localhost", "$mydomain"]

RESTRICCIONES_RELAY = [
    ("permit_mynetworks", "Permitir a las redes de confianza"),
    ("permit_sasl_authenticated", "Permitir a los usuarios autenticados"),
    ("reject_unauth_destination",
     "Rechazar el resto de los destinos ajenos (evita ser un relay abierto)"),
    ("defer_unauth_destination",
     "Aplazar el resto de los destinos ajenos (como rechazar, pero el "
     "remitente reintenta)"),
]

MECANISMOS = [
    ("plain", "PLAIN"),
    ("login", "LOGIN (clientes antiguos de Outlook)"),
    ("cram-md5", "CRAM-MD5"),
    ("digest-md5", "DIGEST-MD5"),
    ("scram-sha-1", "SCRAM-SHA-1"),
    ("scram-sha-256", "SCRAM-SHA-256"),
]

FORMATOS_BUZON = [
    ("maildir", "Maildir (un archivo por mensaje)"),
    ("mbox", "mbox (un archivo por carpeta)"),
    ("sdbox", "sdbox (formato propio de Dovecot, un archivo por mensaje)"),
    ("mdbox", "mdbox (formato propio de Dovecot, varios mensajes por archivo)"),
]

PUERTOS_RELAY = [("587", "587 (submission)"), ("465", "465 (smtps)"),
                 ("25", "25 (smtp)"), ("2525", "2525")]

SEGURIDAD_RELAY = [
    ("starttls", "STARTTLS (obligatorio)"),
    ("tls", "TLS implícito"),
    ("ninguna", "Ninguna"),
]

USOS_RELAY = [
    ("principal", "Todo el correo saliente"),
    ("remitente", "El de ciertos remitentes"),
    ("destino", "El dirigido a ciertos dominios"),
    ("respaldo", "Respaldo, si el principal no responde"),
]

PROPAGACION_DNS = [("10", "10 segundos"), ("30", "30 segundos"),
                   ("60", "1 minuto"), ("120", "2 minutos"),
                   ("300", "5 minutos")]

PUERTOS_CERTBOT = ["8080", "8888", "8402"]

ESCUCHAR = [("*, ::", "Todas"), ("127.0.0.1, ::1", "Solo este equipo")]


# --- Los campos de un relay ----------------------------------------------

CAMPOS_RELAY = [
    Radio("uso", "¿Qué correo sale por este relay?", USOS_RELAY),
    Texto("servidor", "Servidor del relay",
          ayuda="Por ejemplo smtp.proveedor.com"),
    Opcion("puerto", "Puerto", opciones=PUERTOS_RELAY),
    Radio("seguridad", "Seguridad de la conexión", SEGURIDAD_RELAY),
    SiNo("autenticar", "El relay pide usuario y contraseña"),
    Texto("usuario", "Usuario", si={"autenticar": [True]}),
    Secreto("clave", "Contraseña", si={"autenticar": [True]},
            ayuda="Si el relay ya tenía una contraseña guardada, déjela "
                  "vacía para conservarla."),
    Texto("aplica", "Remitentes", si={"uso": ["remitente"]},
          ayuda="Direcciones completas o dominios con @ delante, separados "
                "por comas: ana@ejemplo.com, @ventas.ejemplo.com"),
    Texto("dominios", "Dominios de destino", si={"uso": ["destino"]},
          ayuda="Separados por comas: gmail.com, outlook.com"),
]


# --- Pestañas ---------------------------------------------------------------

PESTANAS = [
    ("General", [
        Texto("hostname", "Nombre del servidor (myhostname)",
              sugerencia="hostname",
              ayuda="El nombre completo con que el servidor se presenta, "
                    "por ejemplo mail.ejemplo.com"),
        Texto("dominio", "Dominio (mydomain)", ayuda="Por ejemplo ejemplo.com"),
        Radio("origen", "¿Qué se pone después de la @ en el correo que sale "
              "del servidor? (myorigin)",
              [("$myhostname", "El nombre del servidor"),
               ("$mydomain", "El dominio")]),
        Multiple("destinos", "Destinos que este servidor entrega en sus "
                 "buzones (mydestination)", opciones=DESTINOS, otros=True),
        Radio("interfaces", "¿En qué interfaces recibe correo? "
              "(inet_interfaces)",
              [("all", "Todas"), ("loopback-only", "Solo este equipo")]),
        Radio("protocolos_ip", "Protocolos de red (inet_protocols)",
              [("all", "IPv4 e IPv6"), ("ipv4", "Solo IPv4"),
               ("ipv6", "Solo IPv6")]),
        Multiple("redes", "Redes de confianza, que pueden enviar sin "
                 "autenticarse (mynetworks)", fuente="redes", otros=True),
        Opcion("tamano_mensaje", "Tamaño máximo de un mensaje "
               "(message_size_limit)", opciones=TAMANOS_MENSAJE),
        Opcion("tamano_buzon", "Tamaño máximo de un buzón "
               "(mailbox_size_limit)", opciones=TAMANOS_BUZON),
    ]),
    ("Servicios y puertos", [
        SiNo("submission", "Activar submission, puerto 587 (envío de los "
             "clientes de correo)"),
        SiNo("submission_tls", "Exigir TLS en el puerto 587",
             si={"submission": [True]}),
        SiNo("submission_auth", "Exigir autenticación en el puerto 587",
             si={"submission": [True]}),
        SiNo("smtps", "Activar smtps, puerto 465 (TLS implícito)"),
        SiNo("smtps_auth", "Exigir autenticación en el puerto 465",
             si={"smtps": [True]}),
    ]),
    ("Certificados", [
        Nota("deteccion_80", "Uso del puerto 80"),
        Radio("metodo_cert", "¿Cómo se obtiene y renueva el certificado?",
              [("standalone", "Certbot, usando el puerto 80 directamente"),
               ("proxy", "Certbot, a través del proxy inverso"),
               ("dns", "Certbot, con el desafío DNS (no usa puertos)"),
               ("npm", "El certificado que ya renueva Nginx Proxy Manager"),
               ("propio", "Un certificado propio")]),
        Texto("dominios_cert", "Dominios del certificado",
              si={"metodo_cert": ["standalone", "proxy", "dns"]},
              ayuda="Separados por comas. El primero da nombre al "
                    "certificado. Con el desafío DNS se admite *.ejemplo.com"),
        Texto("email_cert", "Correo para los avisos de Let's Encrypt",
              si={"metodo_cert": ["standalone", "proxy", "dns"]},
              ayuda="Opcional: sirve para que avisen si la renovación falla."),
        Opcion("puerto_certbot", "Puerto en el que escucha certbot",
               opciones=PUERTOS_CERTBOT, editable=True,
               si={"metodo_cert": ["proxy"]}),
        Nota("instrucciones_proxy", "Qué configurar en el proxy",
             si={"metodo_cert": ["proxy"]}),
        Opcion("proveedor_dns", "Proveedor de DNS", fuente="proveedores_dns",
               si={"metodo_cert": ["dns"]}),
        # Los datos de cada proveedor se agregan desde `certificados`.
        Opcion("propagacion_dns", "Espera para que se propague el registro",
               opciones=PROPAGACION_DNS, si={"metodo_cert": ["dns"]}),
        Nota("estado_complemento", "Complemento de certbot",
             segun="proveedor_dns", si={"metodo_cert": ["dns"]}),
        Opcion("cert_npm", "Certificado de Nginx Proxy Manager",
               fuente="certs_npm", si={"metodo_cert": ["npm"]}),
        Opcion("cert_propio", "Archivo del certificado (cadena completa)",
               fuente="certificados", editable=True,
               si={"metodo_cert": ["propio"]}),
        Opcion("clave_propia", "Archivo de la clave privada",
               fuente="claves", editable=True,
               si={"metodo_cert": ["propio"]}),
        Nota("renovacion", "Renovación", segun="metodo_cert"),
        Accion("obtener_cert", "Obtener certificado ahora",
               si={"metodo_cert": ["standalone", "proxy", "dns"]}),
    ]),
    ("TLS", [
        Radio("tls_entrada", "TLS en el correo que llega al puerto 25 "
              "(smtpd_tls_security_level)",
              [("none", "Sin TLS"), ("may", "Opcional (recomendado)"),
               ("encrypt", "Obligatorio")]),
        Radio("tls_salida", "TLS en el correo que sale hacia otros "
              "servidores (smtp_tls_security_level)",
              [("none", "Sin TLS"), ("may", "Opcional (recomendado)"),
               ("encrypt", "Obligatorio")]),
        Opcion("tls_minimo", "Versión mínima de TLS",
               opciones=[("TLSv1.2", "TLS 1.2"), ("TLSv1.3", "TLS 1.3")]),
        SiNo("tls_solo_auth", "Autenticar solo sobre conexiones cifradas "
             "(smtpd_tls_auth_only)"),
        Radio("dovecot_ssl", "TLS en IMAP y POP3 (ssl de Dovecot)",
              [("no", "Desactivado"), ("yes", "Activado"),
               ("required", "Obligatorio")]),
        Nota("certificado_en_uso", "Certificado"),
    ]),
    ("Relay de salida", [
        Radio("relay_modo", "¿Cómo sale el correo?",
              [("directo", "Directo a cada destino, sin relay"),
               ("uno", "Por un relay, todo el correo"),
               ("varios", "Por varios relays")]),
        Multiple("relay_criterios", "¿Cómo se elige el relay?",
                 opciones=[("remitente", "Según el remitente"),
                           ("destino", "Según el dominio de destino"),
                           ("respaldo", "Con un relay de respaldo")],
                 si={"relay_modo": ["varios"]}),
        Relays("relays", "Relays", CAMPOS_RELAY,
               si={"relay_modo": ["uno", "varios"]}),
    ]),
    ("Autenticación", [
        SiNo("sasl_entrada", "Autenticar a los clientes con Dovecot "
             "(smtpd_sasl_auth_enable)"),
        Multiple("restricciones", "Quién puede enviar a destinos ajenos "
                 "(smtpd_relay_restrictions)", opciones=RESTRICCIONES_RELAY),
        Multiple("mecanismos", "Mecanismos de autenticación de Dovecot "
                 "(auth_mechanisms)", opciones=MECANISMOS),
        SiNo("sin_cifrar", "Prohibir contraseñas sin cifrar fuera de TLS"),
        Opcion("formato_usuario", "Cómo se escribe el nombre de usuario "
               "(auth_username_format)", fuente="formatos_usuario"),
        Radio("origen_usuarios", "¿De dónde salen los usuarios?",
              [("sistema", "Los usuarios del sistema"),
               ("archivo", "Un archivo propio de Dovecot (/etc/dovecot/users)")]),
    ]),
    ("Buzones y entrega", [
        Radio("formato", "Formato de los buzones", FORMATOS_BUZON),
        Opcion("ubicacion", "Ubicación de los buzones", fuente="ubicaciones",
               segun="formato", editable=True),
        Radio("entrega", "¿Cómo entrega Postfix el correo a los buzones?",
              [("local", "Con su propio agente de entrega (local)"),
               ("lmtp", "A Dovecot por LMTP (recomendado)"),
               ("lda", "A Dovecot con su agente de entrega (LDA)")]),
        SiNo("socket_auth", "Socket de autenticación para Postfix"),
        SiNo("socket_lmtp", "Socket LMTP para Postfix"),
        Opcion("socket_usuario", "Usuario dueño de los sockets",
               fuente="usuarios", si={"socket_auth": [True]}),
        Opcion("socket_grupo", "Grupo de los sockets", fuente="grupos",
               si={"socket_auth": [True]}),
    ]),
    ("Protocolos de Dovecot", [
        Multiple("protocolos", "Protocolos (protocols)",
                 opciones=[("imap", "IMAP"), ("pop3", "POP3"),
                           ("lmtp", "LMTP")]),
        Radio("escuchar", "¿En qué interfaces escucha? (listen)", ESCUCHAR),
    ]),
]


# --- Formatos de usuario y ubicaciones según la versión de Dovecot -------
#
# La 2.4 cambió la sintaxis de las variables: %u pasó a %{user}, %n a
# %{user|username} y %d a %{user|domain}.

FORMATOS_USUARIO = {
    "2.3": [("%Lu", "Completo, en minúsculas (ana@ejemplo.com)"),
            ("%Ln", "Solo la parte local, en minúsculas (ana)"),
            ("%u", "Tal como lo escribe el usuario")],
    "2.4": [("%{user | lower}", "Completo, en minúsculas (ana@ejemplo.com)"),
            ("%{user | username | lower}", "Solo la parte local, en "
             "minúsculas (ana)"),
            ("%{user}", "Tal como lo escribe el usuario")],
}

UBICACIONES = {
    "2.3": {
        "maildir": ["~/Maildir", "/var/vmail/%d/%n/Maildir"],
        "mbox": ["~/mail:INBOX=/var/mail/%u"],
        "sdbox": ["~/mail", "/var/vmail/%d/%n"],
        "mdbox": ["~/mdbox", "/var/vmail/%d/%n"],
    },
    "2.4": {
        "maildir": ["~/Maildir",
                    "/var/vmail/%{user | domain}/%{user | username}/Maildir"],
        "mbox": ["~/mail:INBOX=/var/mail/%{user}"],
        "sdbox": ["~/mail", "/var/vmail/%{user | domain}/%{user | username}"],
        "mdbox": ["~/mdbox", "/var/vmail/%{user | domain}/%{user | username}"],
    },
}


def serializar(pestanas):
    return [{"titulo": titulo, "campos": [c.serializar() for c in campos]}
            for titulo, campos in pestanas]
