"""Cuentas de correo: la configuración de Postfix y Dovecot.

La página muestra campos abstractos (`correo_esquema`); este módulo sabe qué
parámetros reales hay detrás de cada uno, cómo leerlos del servidor y cómo
escribirlos:

- Postfix se cambia con `postconf -e` (main.cf) y `postconf -M` / `-P`
  (master.cf): son las herramientas oficiales y no hay que conocer el
  formato de los archivos.
- Dovecot se cambia editando en su lugar el archivo donde está cada
  parámetro (`formatos_correo`). Si el parámetro ya está asignado en algún
  archivo, se cambia allí, para que no quede un valor en un lado que otro
  pise más adelante.
- Los nombres de Dovecot dependen de la versión: la 2.4 cambió muchos
  (mail_location, ssl_cert, disable_plaintext_auth...).

Aplicar es: copia de seguridad de cada archivo que se toca, escritura,
`postmap` de las tablas que cambiaron, validación (`postfix check` y
`doveconf -n`) y recarga. Si la validación falla, se restauran las copias.

Todo va como root: la configuración de Dovecot puede apuntar a claves
privadas que solo root lee, y `sasl_passwd` tiene contraseñas.
"""

import datetime
import ipaddress
import posixpath
import re
import shlex

import certificados as C
import correo_esquema as E
import formatos_correo as F
from logica import certificados as LC

TIMEOUT_DETECCION = 120
TIMEOUT_PASO = 120

DOVECOT_CONF = "/etc/dovecot/dovecot.conf"
USUARIOS_DOVECOT = "/etc/dovecot/users"


def conf_d(nombre):
    return "/etc/dovecot/conf.d/" + nombre


# Transporte de master.cf para los relays con TLS implícito (465): la opción
# smtp_tls_wrappermode no se puede fijar por destino en main.cf.
TRANSPORTE_TLS = "panel-smtps"

SIN_SERVICIOS = ("En el servidor no está instalado {faltan}.\n\nInstálelo "
                 "desde el Administrador de programas (paquetes {paquetes}) "
                 "y vuelva a esta pantalla.")

POSTCONF = [
    "myhostname", "mydomain", "myorigin", "mydestination", "inet_interfaces",
    "inet_protocols", "mynetworks", "message_size_limit",
    "mailbox_size_limit", "smtpd_tls_security_level", "smtpd_use_tls",
    "smtp_tls_security_level", "smtpd_tls_mandatory_protocols",
    "smtpd_tls_auth_only", "smtpd_tls_cert_file", "smtpd_tls_key_file",
    "smtpd_sasl_auth_enable", "smtpd_sasl_type", "smtpd_sasl_path",
    "smtpd_relay_restrictions", "relayhost", "default_transport",
    "smtp_fallback_relay", "sender_dependent_default_transport_maps",
    "sender_dependent_relayhost_maps", "transport_maps",
    "smtp_sasl_auth_enable", "smtp_sasl_password_maps",
    "smtp_tls_policy_maps", "smtp_sender_dependent_authentication",
    "smtp_sasl_security_options", "smtp_sasl_tls_security_options",
    "smtpd_tls_protocols",
    "mailbox_transport", "mailbox_command", "home_mailbox",
    "queue_directory", "default_database_type", "config_directory",
    "mail_version",
]

MAPAS = ["smtp_sasl_password_maps", "transport_maps",
         "sender_dependent_default_transport_maps",
         "sender_dependent_relayhost_maps", "smtp_tls_policy_maps"]

DOVECONF = {
    "2.3": ["protocols", "listen", "auth_mechanisms", "auth_username_format",
            "disable_plaintext_auth", "ssl", "ssl_min_protocol", "ssl_cert",
            "ssl_key", "mail_location"],
    "2.4": ["protocols", "listen", "auth_mechanisms", "auth_username_format",
            "auth_allow_cleartext", "ssl", "ssl_min_protocol",
            "ssl_server", "mail_driver",
            "mail_path", "mail_inbox_path"],
}

# En qué archivo va cada parámetro de Dovecot si todavía no está en ninguno.
ARCHIVO_DOVECOT = {
    "protocols": DOVECOT_CONF, "listen": DOVECOT_CONF,
    "auth_mechanisms": conf_d("10-auth.conf"),
    "auth_username_format": conf_d("10-auth.conf"),
    "disable_plaintext_auth": conf_d("10-auth.conf"),
    "auth_allow_cleartext": conf_d("10-auth.conf"),
    "ssl": conf_d("10-ssl.conf"), "ssl_min_protocol": conf_d("10-ssl.conf"),
    "ssl_cert": conf_d("10-ssl.conf"), "ssl_key": conf_d("10-ssl.conf"),
    "ssl_server_cert_file": conf_d("10-ssl.conf"),
    "ssl_server_key_file": conf_d("10-ssl.conf"),
    "mail_location": conf_d("10-mail.conf"),
    "mail_driver": conf_d("10-mail.conf"),
    "mail_path": conf_d("10-mail.conf"),
    "mail_inbox_path": conf_d("10-mail.conf"),
}

# Los orígenes de usuarios que el panel activa y desactiva en 10-auth.conf.
INCLUDES_AUTH = {"sistema": "auth-system.conf.ext",
                 "archivo": "auth-passwdfile.conf.ext",
                 "sql": "auth-sql.conf.ext", "ldap": "auth-ldap.conf.ext",
                 "checkpassword": "auth-checkpassword.conf.ext",
                 "static": "auth-static.conf.ext"}

BLOQUE_SOCKETS = "sockets para Postfix"


class ErrorCorreo(Exception):
    """Algo que impide seguir; el texto es para mostrar."""


# --- Detección ----------------------------------------------------------------

def cmd_estado():
    """El script que lee todo lo que la pantalla necesita, de una vez."""
    s = "echo '@@{}@@'".format
    lineas = [
        "exec 2>/dev/null",
        s("postfix"), "command -v postconf",
        s("postconf"), "postconf " + " ".join(POSTCONF),
        s("postconf_n"), "postconf -n",
        s("master_m"), "postconf -M",
        s("master_p"), "postconf -P",
        "for p in " + " ".join(MAPAS) + "; do",
        '  v=$(postconf -h "$p"); f=${v%%[ ,]*}; f=${f#*:}',
        '  case "$f" in /*) echo "@@mapa:$p@@"; cat "$f"; echo;; esac',
        "done",
        s("dovecot"), "command -v doveconf",
        s("dovecot_version"), "dovecot --version",
        s("doveconf"),
        'case "$(dovecot --version)" in 1.*|2.[0-3].*) doveconf '
        + " ".join(DOVECONF["2.3"]) + ";; *) doveconf "
        + " ".join(DOVECONF["2.4"]) + ";; esac",
        s("doveconf_n"), "doveconf -n",
        "for f in /etc/dovecot/dovecot.conf /etc/dovecot/conf.d/*.conf "
        "/etc/dovecot/local.conf; do",
        '  [ -f "$f" ] && { echo "@@dv:$f@@"; cat "$f"; echo; }',
        "done",
        s("ext"), "ls /etc/dovecot/conf.d/ | grep '^auth-.*\\.conf\\.ext$'",
        s("usuarios_dovecot"), f"[ -f {USUARIOS_DOVECOT} ] && echo si",
        s("hostname"), "hostname -f || hostname",
        s("redes"), "ip -o addr show",
        s("usuarios"), "getent passwd | cut -d: -f1",
        s("grupos"), "getent group | cut -d: -f1",
        s("lda"),
        "for f in /usr/lib/dovecot/dovecot-lda /usr/libexec/dovecot/dovecot-lda "
        '/usr/lib/dovecot/deliver; do [ -x "$f" ] && echo "$f"; done',
        s("certificados"),
        "find /etc/ssl/certs /etc/pki/tls/certs /etc/dovecot -maxdepth 2 "
        "-type f \\( -name '*.pem' -o -name '*.crt' \\) ! -name 'ca-*' "
        "! -name 'ca-bundle*'",
        s("claves"),
        "find /etc/ssl/private /etc/pki/tls/private /etc/dovecot/private "
        "-maxdepth 1 -type f",
        LC.cmd_listar_certificados(LC.DIR_LETSENCRYPT),
        "for f in /etc/letsencrypt/renewal/*.conf; do",
        '  [ -f "$f" ] || continue',
        '  echo "@@renov:$(basename "$f" .conf)@@"',
        "  grep -E '^(authenticator|http01_port|"
        "dns_[a-z0-9_]+_(credentials|propagation_seconds)) *=' \"$f\"",
        "done",
        s("certbot"), "command -v certbot",
        s("complementos"),
        "command -v certbot >/dev/null && certbot plugins | sed -n 's/^\\* //p'",
        s("renovacion_auto"),
        "{ systemctl is-enabled certbot.timer; "
        "systemctl is-enabled snap.certbot.renew.timer; } | grep -q enabled "
        "&& echo timer",
        "[ -f /etc/cron.d/certbot ] && echo cron",
        s("cron_d"), "[ -d /etc/cron.d ] && echo si",
        s("panel_cron"), f"cat {C.CRON}",
        s("panel"), f"[ -f {C.HOOK_RENOVACION} ] && echo hook",
        f"[ -f {C.VIGIA} ] && echo vigia",
        s("systemd"), "[ -d /run/systemd/system ] && echo si",
    ]
    for proveedor in C.PROVEEDORES:
        lineas += [s(f"cred:{proveedor.clave}"),
                   f"cat {shlex.quote(proveedor.archivo())}"]
    return "\n".join(lineas)


def _normal(texto):
    """El texto con un único salto de línea al final (o vacío)."""
    texto = texto.rstrip("\n")
    return texto + "\n" if texto else ""


class Estado:
    """Lo que hay configurado en el servidor, leído de `cmd_estado`."""

    def __init__(self, salida, contenedor=None):
        s = F.secciones(salida)
        self.contenedor = contenedor
        self.postfix = bool(s.get("postfix", "").strip())
        self.dovecot = bool(s.get("dovecot", "").strip())

        self.pc = F.leer_postconf(s.get("postconf", ""))
        self.explicitos = F.leer_postconf(s.get("postconf_n", ""))
        self.servicios = F.leer_servicios(s.get("master_m", ""))
        self.params_servicio = F.leer_parametros_servicio(
            s.get("master_p", ""))
        self.mapas = {p: _normal(s[f"mapa:{p}"]) for p in MAPAS
                      if f"mapa:{p}" in s}
        self.tipo_tabla = self.pc.get("default_database_type") or "hash"
        self.dir_postfix = self.pc.get("config_directory") or "/etc/postfix"
        self.cola = self.pc.get("queue_directory") or "/var/spool/postfix"
        numeros = re.findall(r"\d+", self.pc.get("mail_version", ""))
        self.version_postfix = tuple(int(n) for n in numeros[:2]) or (0, 0)
        # {clave: "usuario:contraseña"}. Nunca sale de aquí hacia la página.
        self.sasl = dict(F.leer_mapa(self.mapas.get("smtp_sasl_password_maps",
                                                    "")))

        self.version = F.version_dovecot(s.get("dovecot_version", "")) or "2.3"
        self.dc = F.leer_doveconf(s.get("doveconf", ""))
        self.dc_n = s.get("doveconf_n", "")
        self.archivos = {nombre[3:]: _normal(texto)
                         for nombre, texto in s.items()
                         if nombre.startswith("dv:")}
        self.ext_auth = s.get("ext", "").split()
        self.hay_usuarios_dovecot = bool(s.get("usuarios_dovecot",
                                               "").strip())

        self.hostname = (s.get("hostname", "").strip().splitlines() or [""])[0]
        self.redes = _redes(s.get("redes", ""))
        self.usuarios = s.get("usuarios", "").split()
        self.grupos = s.get("grupos", "").split()
        self.lda = (s.get("lda", "").split() or [""])[0]
        self.certificados = s.get("certificados", "").split()
        self.claves = s.get("claves", "").split()
        self.certs_le = LC.leer_certificados(salida)
        self.renovaciones = {nombre[6:]: F.leer_postconf(texto)
                             for nombre, texto in s.items()
                             if nombre.startswith("renov:")}
        self.certbot = bool(s.get("certbot", "").strip())
        self.complementos = set(s.get("complementos", "").split())
        self.renovacion_auto = bool(s.get("renovacion_auto", "").strip())
        self.hay_cron_d = bool(s.get("cron_d", "").strip())
        self.cron_panel = _normal(s.get("panel_cron", ""))
        panel = s.get("panel", "").split()
        self.hook = "hook" in panel
        self.vigia = "vigia" in panel
        self.systemd = bool(s.get("systemd", "").strip())
        self.credenciales = {p.clave: s.get(f"cred:{p.clave}", "")
                             for p in C.PROVEEDORES}

        # Lo que se mira en el servidor aunque se trabaje en un contenedor;
        # lo completa quien crea el estado (ver `completar_servidor`).
        self.puerto80 = LC.Puerto80()
        self.certs_npm = []
        self.aviso_npm = ""

    def faltan(self):
        return [n for n, hay in (("Postfix", self.postfix),
                                 ("Dovecot", self.dovecot)) if not hay]

    def v24(self):
        return self.version == "2.4"


def _redes(texto):
    """Las redes a las que está conectado el servidor, en formato Postfix."""
    redes = ["127.0.0.0/8", "[::1]/128"]
    for linea in texto.splitlines():
        partes = linea.split()
        for familia in ("inet", "inet6"):
            if familia in partes:
                direccion = partes[partes.index(familia) + 1]
                try:
                    red = ipaddress.ip_interface(direccion).network
                except ValueError:
                    continue
                if red.is_loopback or red.is_link_local:
                    continue
                texto_red = (str(red) if red.version == 4 else
                             f"[{red.network_address}]/{red.prefixlen}")
                if texto_red not in redes:
                    redes.append(texto_red)
    return redes


def detectar(correr, contenedor=None):
    """El estado del servidor. `correr(cmd)` ejecuta como root."""
    resultado = correr(cmd_estado(), TIMEOUT_DETECCION)
    return Estado(resultado.stdout, contenedor)


def completar_servidor(estado, servidor, correr, docker):
    """Agrega lo que se ve desde el servidor: el puerto 80 y NPM.

    `servidor(cmd)` ejecuta en el servidor (fuera del contenedor, si se
    está en uno), con los permisos que haga falta para Docker; `correr(cmd)`
    ejecuta donde corre el correo, como root.
    """
    contenedor = estado.contenedor
    resultado = servidor(LC.cmd_puerto80(
        docker, contenedor.id if contenedor else None))
    estado.puerto80 = LC.leer_puerto80(resultado.stdout if resultado else "")
    npm = estado.puerto80.npm
    if not npm:
        return
    montajes = LC.leer_montajes(
        (servidor(LC.cmd_montajes(docker, npm)) or _vacio()).stdout)
    origen = LC.origen_de(montajes, LC.DIR_LETSENCRYPT)
    if origen is None:
        estado.aviso_npm = ("No se encontró la carpeta de certificados de "
                            f"Nginx Proxy Manager (el volumen montado en "
                            f"{LC.DIR_LETSENCRYPT} del contenedor «{npm}»).")
        return
    carpeta = origen
    if contenedor:
        propios = LC.leer_montajes(
            (servidor(LC.cmd_montajes(docker, contenedor.id))
             or _vacio()).stdout)
        carpeta = LC.ruta_dentro(propios, origen)
        if carpeta is None:
            estado.aviso_npm = (
                f"El contenedor «{contenedor.nombre}» no ve los certificados "
                f"de Nginx Proxy Manager. Monte en él la carpeta {origen} "
                "del servidor (por ejemplo en /etc/npm-letsencrypt, solo "
                "lectura) y vuelva a leer la configuración.")
            return
    resultado = correr(LC.cmd_listar_certificados(carpeta), TIMEOUT_PASO)
    estado.certs_npm = LC.leer_certificados(resultado.stdout)
    if not estado.certs_npm:
        estado.aviso_npm = ("Nginx Proxy Manager todavía no tiene "
                            "certificados de Let's Encrypt.")


class _vacio:
    stdout = ""


# --- Lectura de los valores ----------------------------------------------------

def pestanas():
    """Las pestañas, con los datos de cada proveedor DNS en su lugar."""
    resultado = []
    for titulo, campos in E.PESTANAS:
        campos = list(campos)
        if titulo == "Certificados":
            indice = next(i for i, c in enumerate(campos)
                          if c.clave == "proveedor_dns") + 1
            campos[indice:indice] = C.campos_proveedores()
        resultado.append((titulo, campos))
    return resultado


def servicio_smtps(e):
    """El nombre con que está (o va a estar) el servicio del puerto 465.

    Postfix 3.5 lo llama "submissions"; antes, "smtps". Se respeta el que ya
    haya en master.cf.
    """
    if ("submissions", "inet") in e.servicios:
        return "submissions"
    return "smtps"


def _exige_auth(parametros):
    if parametros.get("smtpd_sasl_auth_enable") != "yes":
        return False
    for clave in ("smtpd_client_restrictions", "smtpd_relay_restrictions",
                  "smtpd_recipient_restrictions"):
        lista = F.lista_postfix(parametros.get(clave))
        if "permit_sasl_authenticated" in lista and lista[-1] == "reject":
            return True
    return False


def _tls_minimo(valor):
    return ("TLSv1.3" if ">=TLSv1.3" in valor or "!TLSv1.2" in valor
            else "TLSv1.2")


def _metodo_actual(e, cert):
    """Cómo se obtiene hoy el certificado que usa Postfix, y sus datos."""
    datos = {}
    marca = re.match(r"^/etc/letsencrypt/live/([^/]+)/", cert or "")
    if marca and marca.group(1) in e.renovaciones:
        renov = e.renovaciones[marca.group(1)]
        autenticador = renov.get("authenticator", "")
        for le in e.certs_le:
            if le.nombre == marca.group(1):
                datos["dominios_cert"] = ", ".join(le.dominios)
        if autenticador == "standalone":
            puerto = renov.get("http01_port", "80")
            if puerto and puerto != "80":
                datos["puerto_certbot"] = puerto
                return "proxy", datos
            return "standalone", datos
        if autenticador.startswith("dns-"):
            for p in C.PROVEEDORES:
                if p.complemento == autenticador:
                    datos["proveedor_dns"] = p.clave
                    espera = renov.get(
                        f"{autenticador.replace('-', '_')}_propagation_seconds")
                    if espera:
                        datos["propagacion_dns"] = espera
            return "dns", datos
    for npm in e.certs_npm:
        if cert == npm.cert:
            datos["cert_npm"] = npm.cert
            return "npm", datos
    if cert:
        return "propio", datos
    # Sin certificado todavía: se propone lo que el puerto 80 permite.
    p = e.puerto80
    if p.npm and e.certs_npm:
        return "npm", datos
    if p.ocupado or (e.contenedor and not p.contenedor_publica):
        return "proxy" if p.ocupado else "dns", datos
    return "standalone", datos


def leer_relays(e):
    """(modo, criterios, relays) de lo que hay en Postfix.

    Solo cuenta lo escrito en main.cf: los valores por defecto de estos
    parámetros son variables ($fallback_relay), no relays.
    """
    pc = e.explicitos
    relays = {}

    def relay(nexthop, uso, transporte="smtp"):
        destino = F.leer_nexthop(nexthop)
        if destino is None:
            return None
        host, puerto = destino
        clave = (host, puerto, uso)
        if clave not in relays:
            usuario = e.sasl.get(F.nexthop(host, puerto), "").split(":", 1)[0]
            relays[clave] = {
                "uso": uso, "servidor": host, "puerto": puerto,
                "seguridad": "tls" if transporte == TRANSPORTE_TLS else None,
                "autenticar": bool(usuario), "usuario": usuario, "clave": "",
                "tiene_clave": F.nexthop(host, puerto) in e.sasl,
                "aplica": [], "dominios": [],
                "original": F.nexthop(host, puerto),
            }
        return relays[clave]

    transporte_defecto = pc.get("default_transport", "")
    if transporte_defecto.startswith(TRANSPORTE_TLS + ":"):
        relay(transporte_defecto.split(":", 1)[1], "principal", TRANSPORTE_TLS)
    elif pc.get("relayhost"):
        relay(pc["relayhost"], "principal")

    for mapa, con_transporte in (
            ("sender_dependent_default_transport_maps", True),
            ("sender_dependent_relayhost_maps", False)):
        for remitente, valor in F.leer_mapa(e.mapas.get(mapa, "")):
            transporte, nexthop = ((valor.split(":", 1) + [""])[:2]
                                   if con_transporte else ("smtp", valor))
            r = relay(nexthop, "remitente", transporte)
            if r is not None:
                r["aplica"].append(remitente)

    for dominio, valor in _entradas_relay_transporte(e):
        transporte, nexthop = valor.split(":", 1)
        r = relay(nexthop, "destino", transporte)
        if r is not None:
            r["dominios"].append(dominio)

    respaldo = F.lista_postfix(pc.get("smtp_fallback_relay"))
    if respaldo:
        relay(respaldo[0], "respaldo")

    politica = dict(F.leer_mapa(e.mapas.get("smtp_tls_policy_maps", "")))
    salida_sin_tls = e.pc.get("smtp_tls_security_level", "") in ("", "none")
    lista = []
    for r in relays.values():
        if r["seguridad"] is None:
            nivel = politica.get(r["original"], "").split()
            if nivel and nivel[0] == "none":
                r["seguridad"] = "ninguna"
            elif nivel or not salida_sin_tls:
                r["seguridad"] = "starttls"
            else:
                r["seguridad"] = "ninguna"
        r["aplica"] = ", ".join(r["aplica"])
        r["dominios"] = ", ".join(r["dominios"])
        lista.append(r)

    if not lista:
        return "directo", [], []
    if len(lista) == 1 and lista[0]["uso"] == "principal":
        return "uno", [], lista
    criterios = sorted({r["uso"] for r in lista} - {"principal"})
    return "varios", criterios, lista


def _entradas_relay_transporte(e):
    """Las entradas de transport_maps que mandan un dominio a un relay."""
    entradas = []
    for dominio, valor in F.leer_mapa(e.mapas.get("transport_maps", "")):
        transporte, _, nexthop = valor.partition(":")
        if (transporte in ("smtp", "relay", TRANSPORTE_TLS)
                and nexthop.startswith("[")):
            entradas.append((dominio, valor))
    return entradas


def leer_valores(e):
    """{clave: valor} de todos los campos, con lo que tiene el servidor."""
    pc, dc = e.pc, e.dc
    v = {
        "hostname": pc.get("myhostname", ""),
        "dominio": pc.get("mydomain", ""),
        "origen": pc.get("myorigin", "$myhostname"),
        "destinos": F.lista_postfix(pc.get("mydestination")),
        "interfaces": pc.get("inet_interfaces", "all"),
        "protocolos_ip": pc.get("inet_protocols", "all"),
        "redes": F.lista_postfix(pc.get("mynetworks")),
        "tamano_mensaje": pc.get("message_size_limit", ""),
        "tamano_buzon": pc.get("mailbox_size_limit", ""),
    }

    sub = e.params_servicio.get(("submission", "inet"), {})
    v["submission"] = ("submission", "inet") in e.servicios
    v["submission_tls"] = sub.get("smtpd_tls_security_level") == "encrypt"
    v["submission_auth"] = _exige_auth(sub)
    nombre = servicio_smtps(e)
    v["smtps"] = (nombre, "inet") in e.servicios
    v["smtps_auth"] = _exige_auth(e.params_servicio.get((nombre, "inet"), {}))

    cert = pc.get("smtpd_tls_cert_file", "")
    metodo, datos = _metodo_actual(e, cert)
    v["metodo_cert"] = metodo
    v["dominios_cert"] = datos.get("dominios_cert") or e.pc.get(
        "myhostname", "")
    v["email_cert"] = ""
    v["puerto_certbot"] = datos.get("puerto_certbot", E.PUERTOS_CERTBOT[0])
    v["proveedor_dns"] = datos.get("proveedor_dns", C.PROVEEDORES[0].clave)
    v["propagacion_dns"] = datos.get("propagacion_dns", "30")
    for proveedor in C.PROVEEDORES:
        guardados = LC.leer_credenciales(proveedor,
                                         e.credenciales[proveedor.clave])
        for dato, _, tipo in proveedor.campos:
            clave = proveedor.clave_campo(dato)
            if tipo == C.SECRETO:
                v[clave] = ""
            elif isinstance(tipo, list):
                v[clave] = guardados.get(dato, tipo[0][0])
            else:
                v[clave] = guardados.get(dato, "")
    v["cert_npm"] = datos.get("cert_npm") or (
        e.certs_npm[0].cert if e.certs_npm else "")
    v["cert_propio"] = cert
    v["clave_propia"] = pc.get("smtpd_tls_key_file", "")

    nivel = pc.get("smtpd_tls_security_level", "")
    if not nivel:
        nivel = "may" if pc.get("smtpd_use_tls") == "yes" else "none"
    v["tls_entrada"] = nivel
    v["tls_salida"] = pc.get("smtp_tls_security_level") or "none"
    v["tls_minimo"] = _tls_minimo(pc.get("smtpd_tls_mandatory_protocols", ""))
    v["tls_solo_auth"] = pc.get("smtpd_tls_auth_only") == "yes"
    v["dovecot_ssl"] = dc.get("ssl", "yes")

    v["relay_modo"], v["relay_criterios"], v["relays"] = leer_relays(e)

    v["sasl_entrada"] = (pc.get("smtpd_sasl_auth_enable") == "yes"
                         and pc.get("smtpd_sasl_type") == "dovecot")
    v["restricciones"] = F.lista_postfix(pc.get("smtpd_relay_restrictions"))
    v["mecanismos"] = (dc.get("auth_mechanisms") or "plain").split()
    if e.v24():
        v["sin_cifrar"] = dc.get("auth_allow_cleartext", "no") == "no"
    else:
        v["sin_cifrar"] = dc.get("disable_plaintext_auth", "yes") == "yes"
    v["formato_usuario"] = dc.get("auth_username_format", "")
    v["origen_usuarios"] = _origen_usuarios(e)

    v["formato"], v["ubicacion"] = _ubicacion(e)
    transporte = pc.get("mailbox_transport", "")
    orden = pc.get("mailbox_command", "")
    if "dovecot-lmtp" in transporte:
        v["entrega"] = "lmtp"
    elif "dovecot-lda" in orden or "deliver" in orden:
        v["entrega"] = "lda"
    else:
        v["entrega"] = "local"
    v["socket_auth"] = "private/auth" in e.dc_n
    v["socket_lmtp"] = "private/dovecot-lmtp" in e.dc_n
    propio = F.bloque(e.archivos.get(conf_d("10-master.conf"), "")
                      or e.archivos.get(DOVECOT_CONF, ""), BLOQUE_SOCKETS)
    usuario = re.search(r"^\s*user\s*=\s*(\S+)", propio or "", re.M)
    grupo = re.search(r"^\s*group\s*=\s*(\S+)", propio or "", re.M)
    v["socket_usuario"] = usuario.group(1) if usuario else "postfix"
    v["socket_grupo"] = grupo.group(1) if grupo else "postfix"

    if "protocols" in dc:
        v["protocolos"] = [p for p in dc["protocols"].split()
                           if not p.startswith("$")]
    else:
        # 2.4: protocols { imap = yes ... }
        v["protocolos"] = [clave[len("protocols_"):] for clave, valor
                           in dc.items() if clave.startswith("protocols_")
                           and valor == "yes"]
    v["escuchar"] = _escuchar(dc.get("listen", "*, ::"))
    return v


def _escuchar(valor):
    """El listen de Dovecot como en las opciones: "*, ::" o "127.0.0.1, ::1".

    La 2.3 separa con comas y la 2.4 con espacios.
    """
    partes = [p for p in re.split(r"[\s,]+", valor) if p]
    for opcion, _ in E.ESCUCHAR:
        if sorted(opcion.split(", ")) == sorted(partes):
            return opcion
    return valor


def _origen_usuarios(e):
    activos = {}
    for texto in e.archivos.values():
        for archivo, activo in F.includes(texto).items():
            activos[archivo] = activos.get(archivo, False) or activo
    for origen, archivo in INCLUDES_AUTH.items():
        if activos.get(archivo):
            return origen
    return "sistema"


def _ubicacion(e):
    """(formato, ubicación) de los buzones, en la sintaxis de la versión."""
    if e.v24():
        formato = e.dc.get("mail_driver", "")
        ruta = e.dc.get("mail_path", "")
        bandeja = e.dc.get("mail_inbox_path", "")
        if bandeja:
            ruta += ":INBOX=" + bandeja
        return formato, ruta
    ubicacion = e.dc.get("mail_location", "")
    formato, _, ruta = ubicacion.partition(":")
    return formato, ruta


def secretos_guardados(e):
    """Las claves de los secretos que ya tienen un valor guardado."""
    guardados = []
    for proveedor in C.PROVEEDORES:
        datos = LC.leer_credenciales(proveedor, e.credenciales[proveedor.clave])
        for dato, _, tipo in proveedor.campos:
            if tipo == C.SECRETO and datos.get(dato):
                guardados.append(proveedor.clave_campo(dato))
    return guardados


# --- Fuentes y notas -------------------------------------------------------------

def fuentes(e):
    """Las opciones que dependen del servidor, para los combos y casillas."""
    certificados = sorted({le.cert for le in e.certs_le} | set(e.certificados))
    claves = sorted({le.clave for le in e.certs_le} | set(e.claves))
    return {
        "hostname": [e.hostname] if e.hostname else [],
        "redes": e.redes,
        "usuarios": e.usuarios,
        "grupos": e.grupos,
        "certificados": certificados,
        "claves": claves,
        "certs_npm": [[c.cert, c.etiqueta()] for c in e.certs_npm],
        "proveedores_dns": [[p.clave, p.nombre] for p in C.PROVEEDORES],
        "formatos_usuario": E.FORMATOS_USUARIO[e.version],
        "ubicaciones": E.UBICACIONES[e.version],
    }


def notas(e):
    p = e.puerto80
    contenedor = e.contenedor
    npm_texto = e.aviso_npm or (
        f"Nginx Proxy Manager tiene {len(e.certs_npm)} certificado(s)."
        if e.certs_npm else "No se encontró Nginx Proxy Manager en el "
        "servidor.")
    complemento = {}
    for proveedor in C.PROVEEDORES:
        if not e.certbot:
            complemento[proveedor.clave] = (
                "Certbot no está instalado. Instálelo desde el Administrador "
                f"de programas (paquete certbot) junto con {proveedor.paquete}.")
        elif proveedor.complemento in e.complementos:
            complemento[proveedor.clave] = (
                f"El complemento {proveedor.complemento} está instalado.")
        else:
            complemento[proveedor.clave] = (
                f"Falta el complemento {proveedor.complemento}. Instálelo "
                f"desde el Administrador de programas (paquete "
                f"{proveedor.paquete}).")

    certbot = ("certbot no está instalado: instálelo desde el Administrador "
               "de programas (paquete certbot) antes de obtener el "
               "certificado. " if not e.certbot else "")
    if contenedor:
        automatica = (
            "Como el correo corre en un contenedor, el panel agrega al cron "
            "del servidor una tarea que ejecuta «certbot renew» dentro de él "
            "dos veces por día, y un script que recarga Postfix y Dovecot "
            "después de cada renovación.")
    elif e.renovacion_auto:
        automatica = ("certbot ya se renueva solo (temporizador o cron del "
                      "paquete); el panel agrega un script que recarga "
                      "Postfix y Dovecot después de cada renovación.")
    else:
        automatica = ("El panel agrega una tarea de cron que ejecuta «certbot "
                      "renew» dos veces por día, y un script que recarga "
                      "Postfix y Dovecot después de cada renovación.")
    vigia = ("Nginx Proxy Manager renueva el certificado por su cuenta. "
             "Para que Postfix y Dovecot lean el nuevo, una tarea periódica "
             "compara cada 30 minutos la huella del certificado y los recarga "
             "cuando cambia" + (
                 ", disparada desde el cron del servidor con docker exec."
                 if contenedor else "."))
    renovacion = {
        "standalone": certbot + automatica,
        "proxy": certbot + automatica,
        "dns": certbot + automatica,
        "npm": npm_texto + " " + vigia,
        "propio": "Un certificado propio no se renueva desde el panel: "
                  "cuando lo reemplace, recargue Postfix y Dovecot.",
    }
    cert = e.pc.get("smtpd_tls_cert_file", "")
    en_uso = (f"Postfix y Dovecot usan el certificado {cert}. Se elige en la "
              "pestaña Certificados." if cert else
              "Todavía no hay un certificado configurado: elíjalo en la "
              "pestaña Certificados.")
    return {
        "deteccion_80": LC.texto_puerto80(p, contenedor),
        "instrucciones_proxy": LC.instrucciones_proxy(p, contenedor),
        "estado_complemento": complemento,
        "renovacion": renovacion,
        "certificado_en_uso": en_uso,
    }


# --- Validación ---------------------------------------------------------------------

NOMBRE = re.compile(r"^([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?\.)*"
                    r"[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$", re.I)
VARIABLE = re.compile(r"^(\$[a-z_]+|[a-z0-9.-]*\$[a-z_]+[a-z0-9.-]*)$", re.I)
DIRECCION = re.compile(r"^([^@\s,]+)?@[a-z0-9.-]+\.[a-z]{2,63}$", re.I)


def _lista(texto):
    return [t for t in re.split(r"[\s,]+", texto or "") if t]


def _red_valida(texto):
    limpio = texto.replace("[", "").replace("]", "")
    try:
        ipaddress.ip_network(limpio, strict=False)
        return True
    except ValueError:
        return False


def validar(e, v, existe=lambda ruta: True):
    """[{clave, mensaje, indice?}] de lo que impide aplicar."""
    errores = []

    def error(clave, mensaje, indice=None):
        errores.append({"clave": clave, "mensaje": mensaje,
                        **({"indice": indice} if indice is not None else {})})

    hostname = v["hostname"].strip()
    if not hostname or "." not in hostname or not NOMBRE.match(hostname):
        error("hostname", "Escriba el nombre completo del servidor, por "
              "ejemplo mail.ejemplo.com.")
    dominio = v["dominio"].strip()
    if not dominio or "." not in dominio or not NOMBRE.match(dominio):
        error("dominio", "Escriba el dominio, por ejemplo ejemplo.com.")
    for destino in v["destinos"]:
        if not (NOMBRE.match(destino) or VARIABLE.match(destino)):
            error("destinos", f"«{destino}» no es un destino válido.")
    if not v["redes"]:
        error("redes", "Marque al menos la red de este equipo (127.0.0.0/8).")
    for red in v["redes"]:
        if not _red_valida(red):
            error("redes", f"«{red}» no es una red válida. Escríbala como "
                  "192.168.1.0/24 o [2001:db8::]/64.")
    mensaje, buzon = (str(v[c]).strip() for c in ("tamano_mensaje",
                                                   "tamano_buzon"))
    for clave, valor in (("tamano_mensaje", mensaje), ("tamano_buzon", buzon)):
        if not valor.isdigit():
            error(clave, "Elija un tamaño de la lista.")
    mensaje = int(mensaje) if mensaje.isdigit() else 0
    buzon = int(buzon) if buzon.isdigit() else 0
    if buzon and (not mensaje or mensaje > buzon):
        error("tamano_buzon", "El buzón tiene que admitir al menos un "
              "mensaje del tamaño máximo: si no, Postfix no entrega nada.")

    if not any(r in v["restricciones"] for r in ("reject_unauth_destination",
                                                 "defer_unauth_destination")):
        error("restricciones", "Marque «Rechazar el resto de los destinos "
              "ajenos» (o aplazarlos): sin eso Postfix se niega a recibir "
              "correo, para no quedar como relay abierto.")
    if (v["submission"] and v["submission_auth"]
            or v["smtps"] and v["smtps_auth"]) and not v["sasl_entrada"]:
        error("sasl_entrada", "Para exigir autenticación en los puertos 587 "
              "o 465 hay que autenticar a los clientes con Dovecot.")
    if v["sasl_entrada"] and not v["socket_auth"]:
        error("socket_auth", "Postfix autentica con Dovecot a través de este "
              "socket: márquelo.")
    if v["socket_auth"] or v["socket_lmtp"]:
        if v["socket_usuario"] not in e.usuarios:
            error("socket_usuario", "Elija un usuario que exista.")
        if v["socket_grupo"] not in e.grupos:
            error("socket_grupo", "Elija un grupo que exista.")
    if not v["mecanismos"]:
        error("mecanismos", "Marque al menos un mecanismo de autenticación.")
    if v["entrega"] == "lmtp":
        if "lmtp" not in v["protocolos"]:
            error("protocolos", "Para entregar por LMTP, Dovecot tiene que "
                  "tener activado el protocolo LMTP.")
        if not v["socket_lmtp"]:
            error("socket_lmtp", "Para entregar por LMTP hace falta el socket "
                  "LMTP para Postfix.")
    if v["entrega"] == "lda" and not e.lda:
        error("entrega", "No se encontró el agente de entrega de Dovecot "
              "(dovecot-lda) en el servidor.")
    if v["formato"] and not v["ubicacion"].strip():
        error("ubicacion", "Indique dónde están los buzones.")
    if v["origen_usuarios"] in INCLUDES_AUTH and \
            INCLUDES_AUTH[v["origen_usuarios"]] not in e.ext_auth:
        error("origen_usuarios", f"No existe /etc/dovecot/conf.d/"
              f"{INCLUDES_AUTH[v['origen_usuarios']]}; esta versión de "
              "Dovecot no lo trae.")
    if not v["protocolos"]:
        error("protocolos", "Marque al menos un protocolo.")

    _validar_certificado(e, v, error, existe)
    _validar_relays(e, v, error)
    return errores


def usa_tls(v):
    return (v["tls_entrada"] != "none" or v["dovecot_ssl"] != "no"
            or (v["submission"] and v["submission_tls"]) or v["smtps"])


def cmd_crear_archivo(ruta, modo):
    """Crea el archivo (y su carpeta) con lo que llega por la entrada.

    Con umask 077 nadie más puede leerlo mientras se escribe; el modo
    definitivo se pone al final.
    """
    q = shlex.quote(ruta)
    return (f"umask 077 && mkdir -p {shlex.quote(posixpath.dirname(ruta))}"
            f" && cat > {q} && chmod {modo} {q}")


def rutas_certificado(v):
    """(certificado, clave) que van a usar Postfix y Dovecot."""
    metodo = v["metodo_cert"]
    if metodo in ("standalone", "proxy", "dns"):
        return LC.rutas_certbot(v["dominios_cert"])
    if metodo == "npm":
        cert = v["cert_npm"]
        return cert, posixpath.join(posixpath.dirname(cert), "privkey.pem")
    return v["cert_propio"].strip(), v["clave_propia"].strip()


def _validar_certificado(e, v, error, existe):
    metodo = v["metodo_cert"]
    if metodo in ("standalone", "proxy", "dns"):
        problema = LC.validar_dominios(v["dominios_cert"], metodo == "dns")
        if problema:
            error("dominios_cert", problema)
        if v["email_cert"].strip() and not LC.CORREO.match(
                v["email_cert"].strip()):
            error("email_cert", "Escriba una dirección de correo válida, o "
                  "déjela vacía.")
        if metodo == "proxy":
            puerto = v["puerto_certbot"].strip()
            if not puerto.isdigit() or not 1024 <= int(puerto) <= 65535:
                error("puerto_certbot", "Elija un puerto entre 1024 y 65535.")
    if not usa_tls(v):
        return
    cert, clave = rutas_certificado(v)
    if metodo in ("standalone", "proxy", "dns"):
        nombre = LC.nombre_certificado(v["dominios_cert"])
        if nombre and nombre not in {le.nombre for le in e.certs_le}:
            error("obtener_cert", "Todavía no hay un certificado para "
                  f"{nombre}: pulse «Obtener certificado ahora» antes de "
                  "aplicar.")
    elif metodo == "npm":
        if not cert:
            error("cert_npm", e.aviso_npm or "Elija un certificado.")
    elif not cert or not clave:
        error("cert_propio" if not cert else "clave_propia",
              "Indique el certificado y la clave: TLS está activado.")
    else:
        for campo, ruta in (("cert_propio", cert), ("clave_propia", clave)):
            if not ruta.startswith("/"):
                error(campo, "Escriba la ruta completa, empezando por /.")
            elif not existe(ruta):
                error(campo, f"No existe el archivo {ruta}.")


def _validar_relays(e, v, error):
    modo = v["relay_modo"]
    if modo == "directo":
        return
    relays = v["relays"]
    if not relays:
        error("relays", "Agregue el relay.")
        return
    if modo == "uno" and len(relays) > 1:
        error("relays", "Con un solo relay la tabla tiene que tener uno: "
              "quite los demás o elija «Por varios relays».")
    permitidos = {"principal"} | set(v["relay_criterios"])
    usos = [r["uso"] if modo == "varios" else "principal" for r in relays]
    for uso in ("principal", "respaldo"):
        if usos.count(uso) > 1:
            error("relays", "Solo puede haber un relay "
                  + ("principal." if uso == "principal" else "de respaldo."))
    if "respaldo" in usos and "principal" not in usos:
        error("relays", "El relay de respaldo necesita un relay principal.")
    if modo == "varios":
        for criterio in v["relay_criterios"]:
            if criterio not in usos:
                error("relays", "Eligió elegir el relay «" + dict(
                    E.CAMPOS_RELAY[0].opciones).get(criterio, criterio).lower()
                      + "», pero ningún relay es de ese tipo.")
    vistos = set()
    for i, (r, uso) in enumerate(zip(relays, usos)):
        host = r["servidor"].strip()
        if not host or not (NOMBRE.match(host) or LC.validar_ip(host)):
            error("relays", "Escriba el nombre o la IP del relay.", i)
            continue
        if not str(r["puerto"]).isdigit():
            error("relays", f"El puerto de {host} no es válido.", i)
        if uso not in permitidos:
            error("relays", f"El relay {host} es para un uso que no eligió "
                  "en «¿Cómo se elige el relay?».", i)
        if uso == "respaldo" and r["seguridad"] == "tls":
            error("relays", "El relay de respaldo no puede usar TLS "
                  "implícito: Postfix no permite elegir su transporte. Use "
                  "STARTTLS (puerto 587).", i)
        if r["autenticar"]:
            if not r["usuario"].strip():
                error("relays", f"Escriba el usuario de {host}.", i)
            if not r["clave"] and F.nexthop(host, r["puerto"]) not in e.sasl \
                    and r.get("original") not in e.sasl:
                error("relays", f"Escriba la contraseña de {host}.", i)
        if uso == "remitente":
            remitentes = _lista(r["aplica"])
            if not remitentes:
                error("relays", f"Indique qué remitentes salen por {host}.", i)
            for remitente in remitentes:
                if not DIRECCION.match(remitente):
                    error("relays", f"«{remitente}» no es una dirección ni "
                          "un @dominio.", i)
                if remitente in vistos:
                    error("relays", f"«{remitente}» está en dos relays.", i)
                vistos.add(remitente)
        if uso == "destino":
            dominios = _lista(r["dominios"])
            if not dominios:
                error("relays", f"Indique a qué dominios va {host}.", i)
            for dominio in dominios:
                if not NOMBRE.match(dominio.lstrip(".")):
                    error("relays", f"«{dominio}» no es un dominio.", i)
                if dominio in vistos:
                    error("relays", f"«{dominio}» está en dos relays.", i)
                vistos.add(dominio)


# --- El plan de cambios ---------------------------------------------------------------

class Plan:
    """Todo lo que hay que cambiar, antes de tocar nada.

    Sirve para la vista previa y para aplicar: los dos salen del mismo
    cálculo, así que lo que se ve es lo que se hace.
    """

    def __init__(self, e):
        self.e = e
        self.postconf = {}          # parámetro de main.cf -> valor nuevo
        self.master = []            # (descripción, argumentos de postconf)
        self.archivos = {}          # ruta -> [antes, después, modo, secreto]
        self.borrar = []            # archivos que sobran
        self.postmap = set()
        self.extras = []            # (descripción, comando como root)
        self.avisos = []
        self.reiniciar_postfix = False
        # None: no se toca el cron del servidor. Lista: las líneas que tiene
        # que tener (vacía para quitarlas). Solo dentro de un contenedor.
        self.cron_servidor = None

    # --- Postfix --------------------------------------------------------

    def fijar(self, parametro, valor):
        if self.e.pc.get(parametro, "") != valor:
            self.postconf[parametro] = valor

    def maestro(self, descripcion, *argumentos):
        self.master.append((descripcion, list(argumentos)))

    def tabla(self, parametro, ruta):
        """El valor de un parámetro de tablas, con `ruta` incluida."""
        actual = self.e.pc.get(parametro, "")
        if F.tabla_hash(actual) == ruta:
            return actual
        return f"{self.e.tipo_tabla}:{ruta}"

    # --- Archivos ------------------------------------------------------------

    def texto(self, ruta):
        if ruta in self.archivos:
            return self.archivos[ruta][1]
        return self.e.archivos.get(ruta, "")

    def escribir(self, ruta, texto, modo=None, secreto=False, antes=None):
        if ruta in self.archivos:
            self.archivos[ruta][1] = texto
            return
        if antes is None:
            antes = self.e.archivos.get(ruta)
        if antes is not None and _normal(antes) == _normal(texto):
            return
        self.archivos[ruta] = [antes, texto, modo, secreto]

    def dovecot(self, clave, valor, al_final=False):
        """Fija un parámetro de Dovecot donde ya esté, o en su archivo.

        Si está asignado en varios archivos, se cambia en todos: si no, el
        que Dovecot lea último pisaría el cambio. `al_final` lo pone al
        final de dovecot.conf, después de todos los !include, para
        parámetros que los paquetes vuelven a fijar en sus propios archivos
        (protocols).
        """
        if F.leer_postconf(f"x = {self.e.dc.get(clave, '')}").get("x") == \
                valor and not al_final:
            return
        donde = [ruta for ruta in self.e.archivos
                 if F.tiene_asignacion(self.texto(ruta), clave)]
        if al_final:
            # Si ya se había puesto al final, se cambia en su lugar; las
            # asignaciones anteriores a los !include se comentan.
            ya_al_final = F.asignada_al_final(self.texto(DOVECOT_CONF), clave)
            for ruta in donde:
                if not (ruta == DOVECOT_CONF and ya_al_final):
                    self.escribir(ruta, F.comentar(self.texto(ruta), clave))
            if ya_al_final:
                self.escribir(DOVECOT_CONF, F.fijar(self.texto(DOVECOT_CONF),
                                                   clave, valor))
                return
            texto = self.texto(DOVECOT_CONF).rstrip("\n")
            self.escribir(DOVECOT_CONF, texto + f"\n{clave} = {valor}\n")
            return
        if not donde:
            preferido = ARCHIVO_DOVECOT.get(clave, DOVECOT_CONF)
            donde = [preferido if preferido in self.e.archivos
                     else DOVECOT_CONF]
        for ruta in donde:
            self.escribir(ruta, F.fijar(self.texto(ruta), clave, valor))

    def quitar_dovecot(self, clave):
        for ruta in self.e.archivos:
            texto = self.texto(ruta)
            if F.tiene_asignacion(texto, clave):
                self.escribir(ruta, F.comentar(texto, clave))

    def vacio(self):
        return not (self.postconf or self.master or self.archivos
                    or self.borrar or self.extras or self.cron_servidor
                    is not None)


# Listas en las que el orden no cambia nada: la página muestra las casillas
# en su propio orden, y eso no puede contar como un cambio.
SIN_ORDEN = {"destinos", "redes", "mecanismos", "protocolos",
             "relay_criterios"}


def _comparable(clave, valor):
    if clave in SIN_ORDEN and isinstance(valor, list):
        return sorted(set(valor))
    return valor


def planificar(e, actuales, nuevos):
    """El Plan que lleva el servidor de `actuales` a `nuevos`."""
    plan = Plan(e)
    cambio = lambda *claves: any(_comparable(c, actuales.get(c))
                                 != _comparable(c, nuevos.get(c))
                                 for c in claves)
    v = nuevos

    # General
    simples = {"hostname": "myhostname", "dominio": "mydomain",
               "origen": "myorigin", "interfaces": "inet_interfaces",
               "protocolos_ip": "inet_protocols",
               "tamano_mensaje": "message_size_limit",
               "tamano_buzon": "mailbox_size_limit",
               "tls_entrada": "smtpd_tls_security_level",
               "tls_salida": "smtp_tls_security_level"}
    for clave, parametro in simples.items():
        if cambio(clave):
            plan.fijar(parametro, str(v[clave]).strip())
    if cambio("interfaces", "protocolos_ip"):
        # Postfix no cambia de interfaces con un reload: hay que reiniciarlo.
        plan.reiniciar_postfix = True
    if cambio("destinos"):
        plan.fijar("mydestination", F.unir_postfix(v["destinos"]))
    if cambio("redes"):
        plan.fijar("mynetworks", F.unir_postfix(v["redes"]))
    if cambio("tls_solo_auth"):
        plan.fijar("smtpd_tls_auth_only", "yes" if v["tls_solo_auth"] else "no")
    if cambio("tls_minimo"):
        _tls_minimo_plan(plan, v["tls_minimo"])

    _servicios_plan(plan, actuales, v)
    _certificado_plan(plan, actuales, v)
    _relays_plan(plan, actuales, v)

    # Autenticación
    if cambio("sasl_entrada"):
        if v["sasl_entrada"]:
            plan.fijar("smtpd_sasl_auth_enable", "yes")
            plan.fijar("smtpd_sasl_type", "dovecot")
            plan.fijar("smtpd_sasl_path", "private/auth")
        else:
            plan.fijar("smtpd_sasl_auth_enable", "no")
    if cambio("restricciones"):
        orden = [c for c, _ in E.RESTRICCIONES_RELAY]
        conocidas = [r for r in orden if r in v["restricciones"]]
        otras = [r for r in v["restricciones"] if r not in orden]
        # Las propias del usuario van antes del rechazo final.
        final = [r for r in conocidas if r.endswith("_unauth_destination")]
        plan.fijar("smtpd_relay_restrictions", F.unir_postfix(
            [r for r in conocidas if r not in final] + otras + final))
    if cambio("mecanismos"):
        plan.dovecot("auth_mechanisms", " ".join(v["mecanismos"]))
    if cambio("sin_cifrar"):
        if e.v24():
            plan.dovecot("auth_allow_cleartext",
                         "no" if v["sin_cifrar"] else "yes")
        else:
            plan.dovecot("disable_plaintext_auth",
                         "yes" if v["sin_cifrar"] else "no")
    if cambio("formato_usuario") and v["formato_usuario"]:
        plan.dovecot("auth_username_format", v["formato_usuario"])
    if cambio("origen_usuarios"):
        _origen_plan(plan, v["origen_usuarios"])

    # Buzones y entrega
    if cambio("formato", "ubicacion") and v["formato"]:
        _buzones_plan(plan, v["formato"], v["ubicacion"].strip())
        if actuales.get("formato") and cambio("formato"):
            plan.avisos.append("Cambiar el formato de los buzones no "
                               "convierte el correo que ya hay: los mensajes "
                               "existentes dejan de verse hasta migrarlos "
                               "(por ejemplo con dsync).")
    if cambio("entrega", "formato", "ubicacion"):
        _entrega_plan(plan, v)
    if cambio("socket_auth", "socket_lmtp", "socket_usuario", "socket_grupo"):
        _sockets_plan(plan, actuales, v)

    # Protocolos
    if cambio("protocolos"):
        plan.dovecot("protocols", " ".join(v["protocolos"]), al_final=True)
    if cambio("escuchar"):
        plan.dovecot("listen", v["escuchar"] if not e.v24()
                     else v["escuchar"].replace(",", ""))
    if cambio("dovecot_ssl"):
        plan.dovecot("ssl", v["dovecot_ssl"])
    return plan


def _tls_minimo_plan(plan, minimo):
    if plan.e.version_postfix >= (3, 6):
        valor = ">=" + minimo
    else:
        valor = "!SSLv2, !SSLv3, !TLSv1, !TLSv1.1" + (
            ", !TLSv1.2" if minimo == "TLSv1.3" else "")
    plan.fijar("smtpd_tls_mandatory_protocols", valor)
    plan.fijar("smtpd_tls_protocols", valor)
    plan.dovecot("ssl_min_protocol", minimo)


def _entrada_servicio(e, nombre, tipo="inet", orden="smtpd", base="smtp"):
    """La línea de master.cf de un servicio nuevo.

    Las columnas de privado, sin privilegios y chroot se copian del
    servicio base: cada distribución usa las suyas (Debian, chroot "y").
    """
    campos = e.servicios.get((base, tipo)) or [base, tipo, "n", "-", "n",
                                               "-", "-", orden]
    return f"{nombre} {tipo} {campos[2]} {campos[3]} {campos[4]} - - {orden}"


AUTH_SERVICIO = {"smtpd_sasl_auth_enable": "yes",
                 "smtpd_client_restrictions": "permit_sasl_authenticated,reject",
                 "smtpd_relay_restrictions": "permit_sasl_authenticated,reject"}


def _servicio_plan(plan, nombre, activo, estaba, parametros_nuevos):
    e = plan.e
    clave = f"{nombre}/inet"
    actuales = e.params_servicio.get((nombre, "inet"), {})
    if not activo:
        if estaba:
            plan.maestro(f"Desactivar el servicio {nombre} (se comenta en "
                         "master.cf)", "-M#", clave)
        return
    if not estaba:
        plan.maestro(f"Activar el servicio {nombre}", "-M",
                     f"{clave}={_entrada_servicio(e, nombre)}")
    for parametro, valor in parametros_nuevos.items():
        if valor is None:
            if parametro in actuales:
                plan.maestro(f"{nombre}: quitar -o {parametro}", "-PX",
                             f"{clave}/{parametro}")
        elif actuales.get(parametro) != valor or not estaba:
            plan.maestro(f"{nombre}: -o {parametro}={valor}", "-P",
                         f"{clave}/{parametro}={valor}")


def _servicios_plan(plan, actuales, v):
    cambio = lambda *c: any(actuales.get(x) != v.get(x) for x in c)
    if cambio("submission", "submission_tls", "submission_auth"):
        parametros = {"syslog_name": "postfix/submission",
                      "smtpd_tls_security_level":
                          "encrypt" if v["submission_tls"] else None}
        for p, valor in AUTH_SERVICIO.items():
            parametros[p] = valor if v["submission_auth"] else None
        _servicio_plan(plan, "submission", v["submission"],
                       actuales["submission"], parametros)
    if cambio("smtps", "smtps_auth"):
        nombre = servicio_smtps(plan.e)
        parametros = {"syslog_name": f"postfix/{nombre}",
                      "smtpd_tls_wrappermode": "yes"}
        for p, valor in AUTH_SERVICIO.items():
            parametros[p] = valor if v["smtps_auth"] else None
        _servicio_plan(plan, nombre, v["smtps"], actuales["smtps"],
                       parametros)


def _certificado_plan(plan, actuales, v):
    e = plan.e
    metodo = v["metodo_cert"]
    cert, clave = rutas_certificado(v)
    cambio_metodo = actuales.get("metodo_cert") != metodo
    actual_cert = e.pc.get("smtpd_tls_cert_file", "")
    if cert and (cert != actual_cert
                 or clave != e.pc.get("smtpd_tls_key_file", "")):
        plan.fijar("smtpd_tls_cert_file", cert)
        plan.fijar("smtpd_tls_key_file", clave)
    if cert:
        if e.v24():
            plan.dovecot("ssl_server_cert_file", cert)
            plan.dovecot("ssl_server_key_file", clave)
        else:
            plan.dovecot("ssl_cert", "<" + cert)
            plan.dovecot("ssl_key", "<" + clave)

    # La renovación: qué tiene que quedar instalado para este método.
    certbot = metodo in ("standalone", "proxy", "dns")
    if certbot and not e.hook:
        plan.escribir(C.HOOK_RENOVACION, C.TEXTO_HOOK, "755", antes="")
    if metodo == "npm" and cert and (not e.vigia or cert != actual_cert):
        # El script lleva la ruta del certificado: se rehace si cambia.
        plan.escribir(C.VIGIA, C.texto_vigia(cert), "755", antes="")

    lineas = []
    if e.contenedor:
        orden = f"{shlex.quote(e.contenedor.docker)} exec " \
                f"{shlex.quote(e.contenedor.nombre)}"
        if certbot:
            lineas.append(("renovar", f"{orden} certbot renew -q"))
        elif metodo == "npm":
            lineas.append(("vigia", f"{orden} {C.VIGIA}"))
        if cambio_metodo or cert != actual_cert or (lineas and not (
                e.hook or e.vigia)):
            plan.cron_servidor = lineas
        return

    if certbot and not e.renovacion_auto:
        lineas.append(LC.linea_cron_renovar("certbot renew -q", True))
    elif metodo == "npm":
        lineas.append(LC.linea_cron(C.VIGIA, True))
    deseado = LC.cron_d(lineas) if lineas else ""
    if deseado and not e.hay_cron_d:
        plan.avisos.append("El servidor no tiene cron (/etc/cron.d): instale "
                           "el paquete cron para que la renovación funcione.")
    elif deseado and _normal(deseado) != e.cron_panel:
        plan.escribir(C.CRON, deseado, "644", antes=e.cron_panel)
    elif not deseado and e.cron_panel:
        plan.borrar.append(C.CRON)


def _origen_plan(plan, origen):
    if origen not in ("sistema", "archivo"):
        return
    ruta = conf_d("10-auth.conf")
    if ruta not in plan.e.archivos:
        ruta = DOVECOT_CONF
    texto = plan.texto(ruta)
    for nombre, archivo in INCLUDES_AUTH.items():
        activos = F.includes(texto)
        if nombre == origen or activos.get(archivo):
            texto = F.fijar_include(texto, archivo, nombre == origen)
    plan.escribir(ruta, texto)
    if origen == "archivo" and not plan.e.hay_usuarios_dovecot:
        plan.extras.append((
            f"Crear {USUARIOS_DOVECOT} vacío (root:dovecot, 640) para las "
            "cuentas de Dovecot",
            f"touch {USUARIOS_DOVECOT} && chown root:dovecot "
            f"{USUARIOS_DOVECOT} && chmod 640 {USUARIOS_DOVECOT}"))


def _buzones_plan(plan, formato, ubicacion):
    if plan.e.v24():
        ruta, _, bandeja = ubicacion.partition(":INBOX=")
        plan.dovecot("mail_driver", formato)
        plan.dovecot("mail_path", ruta)
        if bandeja:
            plan.dovecot("mail_inbox_path", bandeja)
        elif plan.e.dc.get("mail_inbox_path"):
            plan.quitar_dovecot("mail_inbox_path")
    else:
        plan.dovecot("mail_location", f"{formato}:{ubicacion}")


def _entrega_plan(plan, v):
    e = plan.e
    if v["entrega"] == "lmtp":
        plan.fijar("mailbox_transport", "lmtp:unix:private/dovecot-lmtp")
        plan.fijar("mailbox_command", "")
    elif v["entrega"] == "lda":
        plan.fijar("mailbox_command",
                   f'{e.lda} -f "$SENDER" -a "$RECIPIENT"')
        plan.fijar("mailbox_transport", "")
    else:
        plan.fijar("mailbox_transport", "")
        plan.fijar("mailbox_command", "")
        # El agente local de Postfix tiene que escribir donde Dovecot lee.
        maildir = (v["formato"] == "maildir"
                   and v["ubicacion"].startswith("~/Maildir"))
        plan.fijar("home_mailbox", "Maildir/" if maildir else "")


def _sockets_plan(plan, actuales, v):
    e = plan.e
    ruta = conf_d("10-master.conf")
    if ruta not in e.archivos:
        ruta = DOVECOT_CONF
    texto = plan.texto(ruta)
    propio = F.bloque(texto, BLOQUE_SOCKETS) or ""
    privado = posixpath.join(e.cola, "private")
    partes = []
    for marcado, servicio, socket, modo in (
            (v["socket_auth"], "auth", "auth", "0660"),
            (v["socket_lmtp"], "lmtp", "dovecot-lmtp", "0600")):
        if marcado:
            partes.append(
                f"service {servicio} {{\n"
                f"  unix_listener {privado}/{socket} {{\n"
                f"    mode = {modo}\n"
                f"    user = {v['socket_usuario']}\n"
                f"    group = {v['socket_grupo']}\n"
                "  }\n}")
        elif (actuales.get(f"socket_{servicio}") and
              f"private/{socket}" not in propio):
            plan.avisos.append(
                f"El socket {privado}/{socket} está configurado a mano en "
                "los archivos de Dovecot, fuera del bloque del panel: "
                "quítelo usted si ya no lo quiere.")
    plan.escribir(ruta, F.poner_bloque(texto, BLOQUE_SOCKETS,
                                       "\n".join(partes)))


def _normalizar_relays(v):
    modo = v["relay_modo"]
    if modo == "directo":
        return []
    relays = []
    for r in v["relays"]:
        relays.append({
            "uso": r["uso"] if modo == "varios" else "principal",
            "servidor": r["servidor"].strip(),
            "puerto": str(r["puerto"]).strip(),
            "seguridad": r["seguridad"],
            "autenticar": bool(r["autenticar"]),
            "usuario": r["usuario"].strip() if r["autenticar"] else "",
            "aplica": _lista(r.get("aplica")) if r["uso"] == "remitente"
            else [],
            "dominios": _lista(r.get("dominios")) if r["uso"] == "destino"
            else [],
        })
    return relays


def _relays_plan(plan, actuales, v):
    e = plan.e
    viejos = _normalizar_relays(actuales)
    nuevos = _normalizar_relays(v)
    claves_nuevas = [r.get("clave") for r in v["relays"]
                     if v["relay_modo"] != "directo"]
    if viejos == nuevos and not any(claves_nuevas):
        return

    directorio = e.dir_postfix
    archivo = lambda parametro, nombre: (
        F.tabla_hash(e.pc.get(parametro, "")) or f"{directorio}/{nombre}")
    sasl = archivo("smtp_sasl_password_maps", "sasl_passwd")
    transporte = archivo("transport_maps", "transport")
    remitentes = archivo("sender_dependent_default_transport_maps",
                         "sender_relay")
    politica = archivo("smtp_tls_policy_maps", "tls_policy")

    # Lo que en cada tabla es de los relays anteriores se reemplaza; lo
    # demás (entradas propias del usuario) se conserva.
    nexthops_viejos = {F.nexthop(r["servidor"], r["puerto"]) for r in viejos}
    remitentes_viejos = {a for r in viejos for a in r["aplica"]}
    dominios_viejos = {d for d, _ in _entradas_relay_transporte(e)}

    entradas_sasl = [(k, x) for k, x in F.leer_mapa(e.mapas.get(
        "smtp_sasl_password_maps", "")) if k not in nexthops_viejos
        and k not in remitentes_viejos]
    entradas_politica = [(k, x) for k, x in F.leer_mapa(e.mapas.get(
        "smtp_tls_policy_maps", "")) if k not in nexthops_viejos]
    entradas_transporte = [(k, x) for k, x in F.leer_mapa(e.mapas.get(
        "transport_maps", "")) if k not in dominios_viejos]
    entradas_remitentes = []

    principal = respaldo = None
    con_tls = con_auth = auth_remitente = False
    for r, original in zip(nuevos, v["relays"]):
        nexthop = F.nexthop(r["servidor"], r["puerto"])
        destino = (f"{TRANSPORTE_TLS}:{nexthop}" if r["seguridad"] == "tls"
                   else f"smtp:{nexthop}")
        con_tls = con_tls or r["seguridad"] == "tls"
        entradas_politica.append(
            (nexthop, "none" if r["seguridad"] == "ninguna" else "encrypt"))
        if r["autenticar"]:
            con_auth = True
            anterior = e.sasl.get(original.get("original") or "",
                                  e.sasl.get(nexthop, ""))
            clave = original.get("clave") or anterior.split(":", 1)[-1]
            credencial = f"{r['usuario']}:{clave}"
            entradas_sasl.append((nexthop, credencial))
            if r["uso"] == "remitente":
                auth_remitente = True
                entradas_sasl += [(a, credencial) for a in r["aplica"]]
        if r["uso"] == "principal":
            principal = (r, nexthop, destino)
        elif r["uso"] == "respaldo":
            respaldo = nexthop
        elif r["uso"] == "remitente":
            entradas_remitentes += [(a, destino) for a in r["aplica"]]
        elif r["uso"] == "destino":
            entradas_transporte += [(d, destino) for d in r["dominios"]]

    # Relay principal: relayhost; con TLS implícito, el transporte propio.
    transporte_defecto = e.explicitos.get("default_transport", "smtp")
    if principal and principal[0]["seguridad"] == "tls":
        plan.fijar("relayhost", "")
        plan.fijar("default_transport", principal[2])
    else:
        plan.fijar("relayhost", principal[1] if principal else "")
        if transporte_defecto.startswith(TRANSPORTE_TLS + ":"):
            plan.fijar("default_transport", "smtp")
    if respaldo or e.explicitos.get("smtp_fallback_relay"):
        plan.fijar("smtp_fallback_relay", respaldo or "")

    encabezado = ("Generado por el Panel de Administración (relays de "
                  "salida).\nDespués de editarlo a mano: postmap " + "{}")

    def tabla(parametro, ruta, entradas, secreto=False):
        texto = F.escribir_mapa(entradas, encabezado.format(ruta))
        antes = e.mapas.get(parametro) if F.tabla_hash(
            e.pc.get(parametro, "")) == ruta else None
        if entradas or antes:
            plan.escribir(ruta, texto, "600" if secreto else "644",
                          secreto=secreto, antes=antes or "")
            if ruta in plan.archivos:
                plan.postmap.add(ruta)
        if entradas:
            plan.fijar(parametro, plan.tabla(parametro, ruta))
        elif F.tabla_hash(e.pc.get(parametro, "")) == ruta:
            plan.fijar(parametro, "")

    tabla("sender_dependent_default_transport_maps", remitentes,
          entradas_remitentes)
    tabla("transport_maps", transporte, entradas_transporte)
    tabla("smtp_tls_policy_maps", politica, entradas_politica)
    tabla("smtp_sasl_password_maps", sasl, entradas_sasl, secreto=True)
    if e.pc.get("sender_dependent_relayhost_maps") and any(
            r["aplica"] for r in viejos):
        # Sus entradas pasaron a la tabla de transportes por remitente.
        plan.fijar("sender_dependent_relayhost_maps", "")

    if con_auth:
        plan.fijar("smtp_sasl_auth_enable", "yes")
        plan.fijar("smtp_sasl_security_options", "noanonymous")
        plan.fijar("smtp_sasl_tls_security_options", "noanonymous")
    elif e.pc.get("smtp_sasl_auth_enable") == "yes":
        plan.fijar("smtp_sasl_auth_enable", "no")
    plan.fijar("smtp_sender_dependent_authentication",
               "yes" if auth_remitente else "no")

    existe = (TRANSPORTE_TLS, "unix") in e.servicios
    clave = f"{TRANSPORTE_TLS}/unix"
    if con_tls and not existe:
        plan.maestro(f"Crear el transporte {TRANSPORTE_TLS} para los relays "
                     "con TLS implícito", "-M",
                     f"{clave}={_entrada_servicio(e, TRANSPORTE_TLS, 'unix', 'smtp', 'smtp')}")
        plan.maestro(f"{TRANSPORTE_TLS}: -o smtp_tls_wrappermode=yes", "-P",
                     f"{clave}/smtp_tls_wrappermode=yes")
        plan.maestro(f"{TRANSPORTE_TLS}: -o smtp_tls_security_level=encrypt",
                     "-P", f"{clave}/smtp_tls_security_level=encrypt")
    elif not con_tls and existe:
        plan.maestro(f"Quitar el transporte {TRANSPORTE_TLS}", "-MX", clave)


# --- Vista previa ------------------------------------------------------------------

def vista_previa(plan):
    """[{archivo, texto}] con lo que cambia en cada archivo, y los avisos."""
    e = plan.e
    partes = []
    if plan.postconf:
        lineas = []
        for parametro, valor in plan.postconf.items():
            antes = e.pc.get(parametro, "")
            lineas.append(f"{parametro} = {valor}" if valor else
                          f"{parametro} = (vacío)")
            lineas.append(f"    antes: {antes}" if antes else
                          "    antes: (vacío)")
        partes.append({"archivo": f"{e.dir_postfix}/main.cf",
                       "texto": "\n".join(lineas)})
    if plan.master:
        partes.append({"archivo": f"{e.dir_postfix}/master.cf",
                       "texto": "\n".join(d for d, _ in plan.master)})
    for ruta, (antes, despues, _, secreto) in plan.archivos.items():
        if secreto:
            cantidad = len(F.leer_mapa(despues))
            texto = (f"Se reescribe con {cantidad} entrada(s). No se muestra "
                     "porque tiene contraseñas.")
        elif not antes:
            texto = "Archivo nuevo:\n\n" + despues
        else:
            texto = F.diferencias(ruta, antes, despues)
        if ruta in plan.postmap:
            texto += "\n(se regenera la tabla con postmap)"
        partes.append({"archivo": ruta, "texto": texto})
    for ruta in plan.borrar:
        partes.append({"archivo": ruta, "texto": "Se borra."})
    for descripcion, _ in plan.extras:
        partes.append({"archivo": "Otros pasos", "texto": descripcion})
    if plan.cron_servidor is not None:
        texto = ("\n".join(orden for _, orden in plan.cron_servidor)
                 if plan.cron_servidor else "Se quitan las tareas del panel.")
        partes.append({"archivo": "Cron del servidor (fuera del contenedor)",
                       "texto": texto})
    avisos = list(plan.avisos)
    if plan.reiniciar_postfix:
        avisos.append("Postfix se reinicia (no solo se recarga): cambian las "
                      "interfaces o los protocolos de red.")
    return partes, avisos


# --- Aplicar -------------------------------------------------------------------------

def aplicar(plan, correr, informar):
    """Ejecuta el plan. `correr(cmd, entrada=None)` va como root.

    Devuelve el texto final para mostrar. Si la validación falla, restaura
    las copias y lanza ErrorCorreo.
    """
    e = plan.e
    sello = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    copias = []

    def paso(descripcion, cmd, entrada=None, fatal=True):
        informar(descripcion)
        resultado = correr(cmd, entrada)
        for linea in (resultado.stdout + resultado.stderr).splitlines():
            if linea.strip():
                informar("    " + linea)
        if fatal and not resultado.ok:
            raise ErrorCorreo(f"Falló: {descripcion}\n\n"
                              + (resultado.message or
                                 f"código {resultado.exit_status}"))
        return resultado

    respaldar = []
    if plan.postconf:
        respaldar.append(f"{e.dir_postfix}/main.cf")
    if plan.master:
        respaldar.append(f"{e.dir_postfix}/master.cf")
    respaldar += [ruta for ruta, (antes, *_) in plan.archivos.items()
                  if antes]
    respaldar += plan.borrar
    for ruta in respaldar:
        copia = f"{ruta}.bak-panel-{sello}"
        paso(f"Copia de seguridad: {copia}",
             f"cp -a {shlex.quote(ruta)} {shlex.quote(copia)}")
        copias.append((ruta, copia))

    try:
        if plan.postconf:
            argumentos = " ".join(shlex.quote(f"{k}={v}")
                                  for k, v in plan.postconf.items())
            paso("Cambiando main.cf con postconf", f"postconf -e {argumentos}")
        for descripcion, argumentos in plan.master:
            paso(descripcion,
                 "postconf " + " ".join(shlex.quote(a) for a in argumentos))
        for ruta, (antes, despues, modo, _) in plan.archivos.items():
            q = shlex.quote(ruta)
            if antes:
                # `cat >` conserva el dueño y los permisos del archivo.
                paso(f"Escribiendo {ruta}", f"cat > {q}", despues)
            else:
                paso(f"Creando {ruta}", cmd_crear_archivo(ruta, modo or "644"),
                     despues)
        for ruta in plan.borrar:
            paso(f"Borrando {ruta}", f"rm -f {shlex.quote(ruta)}")
        for ruta in sorted(plan.postmap):
            paso(f"postmap {ruta}",
                 f"postmap {shlex.quote(e.tipo_tabla + ':' + ruta)}")
        for descripcion, cmd in plan.extras:
            paso(descripcion, cmd)

        informar("Validando la configuración…")
        problemas = []
        postfix = correr("postfix check", None)
        if not postfix.ok:
            problemas.append("postfix check:\n" + postfix.message)
        elif postfix.message:
            informar("    " + postfix.message.replace("\n", "\n    "))
        dovecot = correr("doveconf -n >/dev/null", None)
        if not dovecot.ok:
            problemas.append("doveconf -n:\n" + dovecot.message)
        if problemas:
            raise ErrorCorreo("La configuración nueva no es válida:\n\n"
                              + "\n\n".join(problemas))
    except ErrorCorreo:
        _restaurar(plan, copias, correr, informar)
        raise

    return _recargar(plan, correr, informar, copias)


def _restaurar(plan, copias, correr, informar):
    informar("Restaurando las copias de seguridad…")
    for ruta, copia in copias:
        correr(f"cp -a {shlex.quote(copia)} {shlex.quote(ruta)}", None)
    for ruta, (antes, *_) in plan.archivos.items():
        if not antes:
            correr(f"rm -f {shlex.quote(ruta)}", None)
    for ruta in plan.postmap:
        if any(r == ruta for r, _ in copias):
            correr(f"postmap {shlex.quote(plan.e.tipo_tabla + ':' + ruta)}",
                   None)
    informar("Se dejó la configuración como estaba.")


def _recargar(plan, correr, informar, copias):
    mensajes = []
    if plan.reiniciar_postfix:
        orden = ("if [ -d /run/systemd/system ] && systemctl is-active -q "
                 "postfix; then systemctl restart postfix; "
                 "elif postfix status >/dev/null 2>&1; then postfix stop "
                 "&& postfix start; else exit 3; fi")
    else:
        orden = ("if postfix status >/dev/null 2>&1; then postfix reload; "
                 "else exit 3; fi")
    informar("Recargando Postfix…")
    resultado = correr(orden, None)
    if resultado.exit_status == 3:
        mensajes.append("Postfix no está en marcha: los cambios valdrán "
                        "cuando se inicie.")
    elif not resultado.ok:
        mensajes.append("No se pudo recargar Postfix: " + resultado.message)
    informar("Recargando Dovecot…")
    resultado = correr("doveadm reload", None)
    if not resultado.ok:
        mensajes.append("Dovecot no está en marcha (o no se pudo recargar): "
                        "los cambios valdrán cuando se inicie.")
    texto = "Configuración aplicada."
    if copias:
        texto += (f" Las copias de seguridad quedaron junto a cada archivo "
                  f"(terminan en {copias[0][1].rsplit('.', 1)[-1]}).")
    if mensajes:
        texto += "\n\n" + "\n".join(mensajes)
    return texto


def instalar_cron_servidor(contenedor, lineas, servidor, informar):
    """Pone en el cron del servidor las tareas del contenedor.

    Si Docker necesita sudo, la tarea va en /etc/cron.d (como root, que es
    quien puede usar Docker). Si no, en el crontab del usuario conectado,
    que ya puede usar Docker sin sudo.
    """
    nombre = re.sub(r"[^A-Za-z0-9_-]", "_", contenedor.nombre)
    if contenedor.sudo:
        ruta = f"{C.CRON}-{nombre}"
        if not lineas:
            servidor(f"rm -f {shlex.quote(ruta)}", True)
            informar(f"Tareas quitadas de {ruta}.")
            return
        texto = LC.cron_d([
            LC.linea_cron_renovar(o, True) if tipo == "renovar"
            else LC.linea_cron(o, True) for tipo, o in lineas])
        resultado = servidor(f"cat > {shlex.quote(ruta)} && chmod 644 "
                             f"{shlex.quote(ruta)}", True, texto)
        destino = ruta
    else:
        actual = servidor("crontab -l 2>/dev/null", False).stdout
        marca = f"{C.MARCA_CRON}-{nombre}"
        nuevas = [(LC.linea_cron_renovar(o, False) if tipo == "renovar"
                   else LC.linea_cron(o, False)).replace(C.MARCA_CRON, marca)
                  for tipo, o in lineas]
        texto = LC.crontab_con(actual, nuevas, marca)
        resultado = servidor("crontab -", False, texto)
        destino = "el crontab del usuario conectado"
    if not resultado.ok:
        raise ErrorCorreo("No se pudo instalar la tarea periódica en el "
                          "servidor: " + resultado.message)
    informar(f"Tarea periódica instalada en {destino}.")


# --- Obtener el certificado ---------------------------------------------------------

def preparar_certificado(e, v):
    """(orden de certbot, [(ruta, texto, modo)]) para obtener el certificado.

    Lanza ErrorCorreo si falta algo.
    """
    metodo = v["metodo_cert"]
    if metodo not in ("standalone", "proxy", "dns"):
        raise ErrorCorreo("Este método no obtiene certificados con certbot.")
    if not e.certbot:
        raise ErrorCorreo("certbot no está instalado. Instálelo desde el "
                          "Administrador de programas (paquete certbot).")
    problema = LC.validar_dominios(v["dominios_cert"], metodo == "dns")
    if problema:
        raise ErrorCorreo(problema)
    email = v["email_cert"].strip()
    if email and not LC.CORREO.match(email):
        raise ErrorCorreo("La dirección para los avisos no es válida.")
    archivos = []
    if not e.hook:
        archivos.append((C.HOOK_RENOVACION, C.TEXTO_HOOK, "755"))
    proveedor = None
    if metodo == "dns":
        proveedor = C.POR_CLAVE.get(v["proveedor_dns"])
        if proveedor is None:
            raise ErrorCorreo("Elija el proveedor de DNS.")
        if proveedor.complemento not in e.complementos:
            raise ErrorCorreo(
                f"Falta el complemento {proveedor.complemento} de certbot. "
                "Instálelo desde el Administrador de programas (paquete "
                f"{proveedor.paquete}).")
        guardados = LC.leer_credenciales(proveedor,
                                         e.credenciales[proveedor.clave])
        datos = {}
        for dato, etiqueta, _ in proveedor.campos:
            datos[dato] = (v.get(proveedor.clave_campo(dato)) or "").strip() \
                or guardados.get(dato, "")
            if not datos[dato]:
                raise ErrorCorreo(f"Falta «{etiqueta}» de {proveedor.nombre}.")
        texto = LC.texto_credenciales(proveedor, datos)
        actual = e.credenciales[proveedor.clave]
        if proveedor.formato == "aws" and actual.strip() and \
                "aws_access_key_id" in actual and datos != guardados:
            raise ErrorCorreo(
                f"Ya existe {proveedor.archivo()} con otras credenciales de "
                "AWS: el panel no lo reemplaza. Edítelo a mano o deje vacíos "
                "los datos para usar los que tiene.")
        if _normal(texto) != _normal(actual):
            archivos.append((proveedor.archivo(), texto, "600"))
    elif metodo == "proxy":
        puerto = v["puerto_certbot"].strip()
        if not puerto.isdigit() or not 1024 <= int(puerto) <= 65535:
            raise ErrorCorreo("Elija un puerto entre 1024 y 65535 para certbot.")
    orden = LC.cmd_certbot(metodo, v["dominios_cert"], email,
                           v["puerto_certbot"].strip(), proveedor,
                           v.get("propagacion_dns"))
    return orden, archivos
