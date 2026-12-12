"""Tablas de los certificados TLS del correo: proveedores DNS y proxies.

Aquí no hay red ni interfaz. Cada proveedor DNS dice qué complemento de
certbot lo maneja, en qué paquete viene y qué datos pide; agregar otro es
agregar una fila. Los proxies inversos conocidos sirven para explicar quién
ocupa el puerto 80.
"""

import correo_esquema as E


class Proveedor:
    def __init__(self, clave, nombre, complemento, paquete, campos,
                 formato="ini", propagacion=True):
        self.clave = clave
        self.nombre = nombre
        # El autenticador de certbot: dns-cloudflare, dns-ovh...
        self.complemento = complemento
        # El paquete de Debian y de Fedora/RHEL (se llaman igual).
        self.paquete = paquete
        # [(dato, etiqueta, secreto u opciones)]: lo que pide el proveedor.
        self.campos = campos
        # "ini" para los complementos que leen un archivo de credenciales;
        # "aws" para Route 53, que usa la configuración de AWS de root.
        self.formato = formato
        # Route 53 no admite elegir la espera de propagación: la calcula.
        self.propagacion = propagacion

    def clave_campo(self, dato):
        return f"dns_{self.clave}_{dato}"

    def archivo(self):
        if self.formato == "aws":
            return "/root/.aws/credentials"
        return f"/etc/letsencrypt/panel-correo-{self.clave}.ini"

    def parametro(self, dato):
        """La línea del archivo de credenciales para ese dato."""
        if self.formato == "aws":
            return dato
        return f"{self.complemento.replace('-', '_')}_{dato}"


SECRETO = "secreto"

PROVEEDORES = [
    Proveedor("cloudflare", "Cloudflare", "dns-cloudflare",
              "python3-certbot-dns-cloudflare",
              [("api_token", "Token de la API (permiso Zone › DNS › Edit)",
                SECRETO)]),
    Proveedor("digitalocean", "DigitalOcean", "dns-digitalocean",
              "python3-certbot-dns-digitalocean",
              [("token", "Token de acceso personal (con escritura)",
                SECRETO)]),
    Proveedor("ovh", "OVH", "dns-ovh", "python3-certbot-dns-ovh",
              [("endpoint", "Región de la API",
                [("ovh-eu", "Europa (ovh-eu)"), ("ovh-ca", "Canadá (ovh-ca)"),
                 ("ovh-us", "Estados Unidos (ovh-us)")]),
               ("application_key", "Application key", None),
               ("application_secret", "Application secret", SECRETO),
               ("consumer_key", "Consumer key", SECRETO)]),
    Proveedor("route53", "Amazon Route 53", "dns-route53",
              "python3-certbot-dns-route53",
              [("aws_access_key_id", "Access key ID", None),
               ("aws_secret_access_key", "Secret access key", SECRETO)],
              formato="aws", propagacion=False),
]

POR_CLAVE = {p.clave: p for p in PROVEEDORES}


def campos_proveedores():
    """Los campos de la página para los datos de cada proveedor."""
    campos = []
    for p in PROVEEDORES:
        si = {"metodo_cert": ["dns"], "proveedor_dns": [p.clave]}
        for dato, etiqueta, tipo in p.campos:
            clave = p.clave_campo(dato)
            if tipo == SECRETO:
                campos.append(E.Secreto(
                    clave, etiqueta, si=si,
                    ayuda="Si ya hay uno guardado, déjelo vacío para "
                          "conservarlo."))
            elif isinstance(tipo, list):
                campos.append(E.Opcion(clave, etiqueta, opciones=tipo, si=si))
            else:
                campos.append(E.Texto(clave, etiqueta, si=si))
    return campos


def secretos():
    """Las claves de los campos que nunca se mandan a la página."""
    return {p.clave_campo(dato) for p in PROVEEDORES
            for dato, _, tipo in p.campos if tipo == SECRETO}


# --- Quién ocupa el puerto 80 ---------------------------------------------

# (fragmento de la imagen o del proceso, nombre para mostrar, es NPM)
PROXIES = [
    ("nginx-proxy-manager", "Nginx Proxy Manager", True),
    ("traefik", "Traefik", False),
    ("caddy", "Caddy", False),
    ("haproxy", "HAProxy", False),
    ("nginx", "nginx", False),
    ("httpd", "Apache", False),
    ("apache", "Apache", False),
    ("lighttpd", "lighttpd", False),
]

def reconocer_proxy(texto):
    """(nombre, es_npm) del proxy que aparece en el texto, o None."""
    texto = texto.lower()
    for fragmento, nombre, npm in PROXIES:
        if fragmento in texto:
            return nombre, npm
    return None


# --- Archivos que instala el panel ----------------------------------------

HOOK_RENOVACION = "/etc/letsencrypt/renewal-hooks/deploy/panel-correo.sh"
VIGIA = "/usr/local/sbin/panel-correo-certificado"
HUELLA = "/var/lib/panel-correo/huella"
CRON = "/etc/cron.d/panel-correo"
MARCA_CRON = "# panel-correo"

TEXTO_HOOK = """#!/bin/sh
# Instalado por el Panel de Administración: después de renovar un
# certificado, Postfix y Dovecot vuelven a leerlo.
postfix reload >/dev/null 2>&1
doveadm reload >/dev/null 2>&1
exit 0
"""


def texto_vigia(certificado):
    """El script que recarga Postfix y Dovecot cuando cambia el certificado.

    Sirve para el certificado de Nginx Proxy Manager: lo renueva NPM, no
    nuestro certbot, así que nadie avisa. El script compara la huella con la
    anterior y, si cambió, recarga.
    """
    return f"""#!/bin/sh
# Instalado por el Panel de Administración: recarga Postfix y Dovecot
# cuando cambia el certificado (lo renueva Nginx Proxy Manager).
cert='{certificado}'
estado='{HUELLA}'
nueva=$(sha256sum "$cert" 2>/dev/null | cut -d' ' -f1)
[ -n "$nueva" ] || exit 0
[ "$nueva" = "$(cat "$estado" 2>/dev/null)" ] && exit 0
mkdir -p "$(dirname "$estado")"
echo "$nueva" > "$estado"
postfix reload >/dev/null 2>&1
doveadm reload >/dev/null 2>&1
exit 0
"""
