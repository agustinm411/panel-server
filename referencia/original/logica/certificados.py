"""Certificados TLS del correo: quién ocupa el puerto 80, qué certificados
hay y cómo pedirle uno a certbot.

Las tablas (proveedores DNS, proxies conocidos, los scripts que instala el
panel) están en `certificados`; este módulo arma los comandos y lee lo que
contestan. Lo que hay que mirar en el servidor aunque se trabaje dentro de un
contenedor (el puerto 80, los otros contenedores) se pide con la función
`servidor(cmd, root)` que recibe cada función: la da la ruta, que sabe
dónde se está.
"""

import ipaddress
import posixpath
import re
import shlex

import certificados as C
import formatos_correo as F

TIMEOUT_DETECCION = 60
TIMEOUT_CERTBOT = 900

DIR_LETSENCRYPT = "/etc/letsencrypt"


# --- El puerto 80 ------------------------------------------------------------

class Puerto80:
    """Lo que se sabe del puerto 80 del servidor."""

    def __init__(self):
        self.ocupado = False
        self.quien = ""            # texto para mostrar: "Nginx Proxy Manager"
        self.proxy = None          # nombre del proxy reconocido
        self.npm = None            # nombre del contenedor de NPM, si lo hay
        self.ips = []              # direcciones del servidor
        self.sin_docker = True
        # Si el contenedor en el que se trabaja recibe el puerto 80.
        self.contenedor_publica = False


def cmd_puerto80(docker, contenedor_id=None):
    """El script que mira el puerto 80 y los contenedores del servidor."""
    d = shlex.quote(docker)
    partes = [
        "exec 2>/dev/null",
        "echo '@@escucha@@'",
        "ss -Hltnp 'sport = :80' || ss -Hltn 'sport = :80' "
        "|| netstat -ltnp | awk '$4 ~ /:80$/'",
        "echo '@@ips@@'",
        "hostname -I || hostname -i",
        "echo '@@docker@@'",
        f"{d} ps --format '{{{{.Names}}}}\t{{{{.Image}}}}\t{{{{.Ports}}}}'",
    ]
    if contenedor_id:
        c = shlex.quote(contenedor_id)
        partes += [
            "echo '@@publica@@'",
            f"{d} port {c} 80/tcp",
            f"{d} inspect -f '{{{{.HostConfig.NetworkMode}}}}' {c}",
        ]
    return "\n".join(partes)


def leer_puerto80(salida):
    s = F.secciones(salida)
    p = Puerto80()
    escucha = s.get("escucha", "").strip()
    p.ocupado = bool(escucha)
    p.ips = [ip for ip in s.get("ips", "").split()
             if not ip.startswith("127.") and ip != "::1"]

    contenedores = [l.split("\t") for l in s.get("docker", "").splitlines()
                    if l.count("\t") >= 2]
    p.sin_docker = not contenedores
    for nombre, imagen, puertos in contenedores:
        reconocido = C.reconocer_proxy(imagen)
        if reconocido and reconocido[1]:
            p.npm = nombre
        publica_80 = re.search(r":80->", puertos) is not None
        if publica_80:
            p.ocupado = True
            p.proxy = reconocido[0] if reconocido else None
            p.quien = (f"el contenedor «{nombre}» ({reconocido[0]})"
                       if reconocido else
                       f"el contenedor «{nombre}» (imagen {imagen})")
    if p.ocupado and not p.quien:
        proceso = re.search(r'users:\(\("([^"]+)"', escucha)
        if proceso:
            reconocido = C.reconocer_proxy(proceso.group(1))
            p.proxy = reconocido[0] if reconocido else None
            p.quien = f"el programa {proceso.group(1)}" + (
                f" ({reconocido[0]})" if reconocido else "")
        else:
            p.quien = "otro programa"

    # `docker port` da "0.0.0.0:80" si publica el 80 del servidor; la red
    # "host" comparte los puertos del servidor directamente.
    lineas = [l.strip() for l in s.get("publica", "").splitlines()]
    p.contenedor_publica = any(re.search(r":80$", l) or l == "host"
                               for l in lineas)
    return p


def texto_puerto80(p, contenedor):
    """Lo que se le dice al usuario sobre el puerto 80."""
    if not p.ocupado:
        texto = "El puerto 80 del servidor está libre: certbot puede usarlo."
        if contenedor and not p.contenedor_publica:
            texto += (" Pero el contenedor no recibe el puerto 80 del "
                      "servidor: para usarlo directamente habría que "
                      "publicarlo (-p 80:80).")
        return texto
    texto = f"El puerto 80 lo ocupa {p.quien}."
    if p.npm:
        texto += (" Certbot no puede usarlo directamente: elija el proxy "
                  "inverso, el desafío DNS o el certificado que ya renueva "
                  "Nginx Proxy Manager.")
    else:
        texto += (" Certbot no puede usarlo directamente: elija el proxy "
                  "inverso o el desafío DNS.")
    return texto


def destino_proxy(p, contenedor):
    """A dónde tiene que reenviar el proxy los desafíos."""
    if contenedor:
        return contenedor.nombre
    return p.ips[0] if p.ips else "la IP de este servidor"


def instrucciones_proxy(p, contenedor):
    """Los pasos para que el proxy le pase los desafíos a certbot.

    {dominios_cert} y {puerto_certbot} los completa la página con lo que
    haya en esos campos.
    """
    destino = destino_proxy(p, contenedor)
    extra_contenedor = ""
    if contenedor:
        extra_contenedor = (
            f"\n\nEl correo corre en el contenedor «{contenedor.nombre}». "
            "El proxy lo alcanza por su nombre si los dos comparten una red "
            "de Docker; si no, use la IP del servidor y publique el puerto "
            "de certbot en el contenedor.")
    if p.npm:
        return (
            "En Nginx Proxy Manager:\n"
            "1. Hosts › Proxy Hosts › Add Proxy Host.\n"
            "2. Domain Names: {dominios_cert}.\n"
            f"3. Scheme: http. Forward Hostname / IP: {destino}. "
            "Forward Port: {puerto_certbot}.\n"
            "4. En la pestaña SSL deje «None»: sin certificado.\n"
            "5. Guarde y pulse «Obtener certificado ahora».\n\n"
            "Si ese nombre ya tiene en NPM un certificado de Let's Encrypt, "
            "NPM atiende él mismo los desafíos y el reenvío no llega a "
            "certbot: en ese caso elija «El certificado que ya renueva Nginx "
            "Proxy Manager»." + extra_contenedor)
    nombre = p.proxy or "el proxy inverso"
    return (
        f"En {nombre}, reenvíe las peticiones a "
        "http://{dominios_cert}/.well-known/acme-challenge/ hacia "
        f"http://{destino}:{{puerto_certbot}}. Con nginx, por ejemplo:\n\n"
        "location ^~ /.well-known/acme-challenge/ {\n"
        f"    proxy_pass http://{destino}:{{puerto_certbot}};\n"
        "}\n\n"
        "Después pulse «Obtener certificado ahora»." + extra_contenedor)


# --- Certificados de Nginx Proxy Manager ---------------------------------

def cmd_montajes(docker, contenedor):
    """Los volúmenes de un contenedor: destino y origen, uno por línea."""
    return (f"{shlex.quote(docker)} inspect -f "
            "'{{range .Mounts}}{{.Destination}}\t{{.Source}}{{\"\\n\"}}{{end}}' "
            + shlex.quote(contenedor))


def leer_montajes(salida):
    """[(destino, origen)] de `cmd_montajes`."""
    return [tuple(l.split("\t", 1)) for l in salida.splitlines()
            if "\t" in l]


def origen_de(montajes, destino):
    """La carpeta del servidor montada en `destino` del contenedor."""
    for dentro, fuera in montajes:
        if dentro.rstrip("/") == destino:
            return fuera
    return None


def ruta_dentro(montajes, ruta_servidor):
    """Dónde se ve `ruta_servidor` desde el contenedor, o None si no se ve."""
    for dentro, fuera in sorted(montajes, key=lambda m: -len(m[1])):
        fuera = fuera.rstrip("/")
        if ruta_servidor == fuera or ruta_servidor.startswith(fuera + "/"):
            return dentro.rstrip("/") + ruta_servidor[len(fuera):]
    return None


def cmd_listar_certificados(carpeta):
    """Los certificados de una carpeta live/ de Let's Encrypt, con sus datos."""
    c = shlex.quote(carpeta.rstrip("/"))
    return (
        "exec 2>/dev/null\n"
        f"for d in {c}/live/*/; do\n"
        '  f="$d"fullchain.pem\n'
        '  [ -f "$f" ] || continue\n'
        '  echo "@@cert:$d@@"\n'
        '  openssl x509 -in "$f" -noout -enddate\n'
        "  openssl x509 -in \"$f\" -noout -text | grep -o 'DNS:[^,]*'\n"
        "done")


class Certificado:
    def __init__(self, carpeta, dominios, vence):
        self.carpeta = carpeta.rstrip("/")
        self.dominios = dominios
        self.vence = vence

    @property
    def nombre(self):
        return posixpath.basename(self.carpeta)

    @property
    def cert(self):
        return self.carpeta + "/fullchain.pem"

    @property
    def clave(self):
        return self.carpeta + "/privkey.pem"

    def etiqueta(self):
        dominios = ", ".join(self.dominios) or "sin nombre"
        vence = f" (vence {self.vence})" if self.vence else ""
        return f"{self.nombre}: {dominios}{vence}"


def leer_certificados(salida):
    """[Certificado] de `cmd_listar_certificados`."""
    resultado = []
    for nombre, texto in F.secciones(salida).items():
        if not nombre.startswith("cert:"):
            continue
        dominios = [l.strip()[4:] for l in texto.splitlines()
                    if l.strip().startswith("DNS:")]
        vence = ""
        for linea in texto.splitlines():
            if linea.startswith("notAfter="):
                vence = linea.split("=", 1)[1].strip()
        resultado.append(Certificado(nombre[5:], dominios, vence))
    return resultado


# --- Validación ------------------------------------------------------------

NOMBRE_DNS = re.compile(
    r"^(\*\.)?([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}$",
    re.IGNORECASE)
CORREO = re.compile(r"^[^@\s]+@[^@\s]+\.[^@\s]+$")


def dominios_de(texto):
    return [d.strip().lower() for d in re.split(r"[\s,]+", texto or "")
            if d.strip()]


def validar_dominios(texto, con_comodin):
    """El error de la lista de dominios del certificado, o None."""
    dominios = dominios_de(texto)
    if not dominios:
        return "Indique al menos un dominio para el certificado."
    for dominio in dominios:
        if not NOMBRE_DNS.match(dominio):
            return f"«{dominio}» no es un nombre de dominio válido."
        if dominio.startswith("*.") and not con_comodin:
            return (f"«{dominio}» es un comodín: solo se puede obtener con "
                    "el desafío DNS.")
    return None


def validar_ip(texto):
    try:
        ipaddress.ip_address(texto)
        return True
    except ValueError:
        return False


def nombre_certificado(dominios_texto):
    """El nombre con que certbot guarda el certificado: el primer dominio."""
    dominios = dominios_de(dominios_texto)
    return dominios[0].removeprefix("*.") if dominios else ""


def rutas_certbot(dominios_texto):
    nombre = nombre_certificado(dominios_texto)
    carpeta = f"{DIR_LETSENCRYPT}/live/{nombre}"
    return carpeta + "/fullchain.pem", carpeta + "/privkey.pem"


# --- certbot ---------------------------------------------------------------

def cmd_certbot(metodo, dominios_texto, email, puerto, proveedor=None,
                propagacion=None):
    """La orden de certbot para obtener (o renovar ya) el certificado."""
    partes = ["certbot", "certonly", "--non-interactive", "--agree-tos",
              "--keep-until-expiring", "--expand",
              "--cert-name", nombre_certificado(dominios_texto)]
    partes += (["-m", email] if email
               else ["--register-unsafely-without-email"])
    if metodo == "standalone":
        partes += ["--standalone", "--preferred-challenges", "http"]
    elif metodo == "proxy":
        partes += ["--standalone", "--preferred-challenges", "http",
                   "--http-01-port", str(puerto)]
    elif metodo == "dns":
        partes += ["--authenticator", proveedor.complemento]
        if proveedor.formato == "ini":
            partes += [f"--{proveedor.complemento}-credentials",
                       proveedor.archivo()]
        if proveedor.propagacion and propagacion:
            partes += [f"--{proveedor.complemento}-propagation-seconds",
                       str(propagacion)]
    for dominio in dominios_de(dominios_texto):
        partes += ["-d", dominio]
    return " ".join(shlex.quote(p) for p in partes)


def texto_credenciales(proveedor, datos):
    """El archivo de credenciales del proveedor, con los datos dados."""
    if proveedor.formato == "aws":
        lineas = ["[default]"]
    else:
        lineas = ["# Credenciales de certbot para el desafío DNS "
                  f"({proveedor.nombre}). Instalado por el Panel de "
                  "Administración."]
    for dato, _, _ in proveedor.campos:
        lineas.append(f"{proveedor.parametro(dato)} = {datos[dato]}")
    return "\n".join(lineas) + "\n"


def leer_credenciales(proveedor, texto):
    """{dato: valor} del archivo de credenciales del proveedor."""
    valores = {}
    for linea in (texto or "").splitlines():
        if "=" not in linea or linea.lstrip().startswith(("#", "[")):
            continue
        clave, valor = linea.split("=", 1)
        for dato, _, _ in proveedor.campos:
            if clave.strip() == proveedor.parametro(dato):
                valores[dato] = valor.strip()
    return valores


# --- Tarea periódica ------------------------------------------------------

def linea_cron(orden, con_usuario):
    """Una línea de cron del panel; `con_usuario` para /etc/cron.d."""
    return f"*/30 * * * * {'root ' if con_usuario else ''}{orden} {C.MARCA_CRON}"


def linea_cron_renovar(orden, con_usuario):
    return f"17 3,15 * * * {'root ' if con_usuario else ''}{orden} {C.MARCA_CRON}"


def cron_d(lineas):
    """El archivo /etc/cron.d del panel."""
    return ("# Instalado por el Panel de Administración (correo).\n"
            "SHELL=/bin/sh\n"
            "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\n"
            + "".join(l + "\n" for l in lineas))


def crontab_con(actual, lineas, marca=C.MARCA_CRON):
    """El crontab del usuario con las líneas del panel reemplazadas."""
    propias = [l for l in (actual or "").splitlines()
               if not l.rstrip().endswith(marca)]
    return "\n".join(propias + lineas).strip("\n") + "\n"
