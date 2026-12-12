"""Descripción de los campos de un archivo Docker Compose.

Aquí no hay interfaz: solo tablas. Cada campo dice su clave en el
YAML, su etiqueta y de qué tipo es; `compose_dialogos` mira el tipo y arma el
control que corresponde (un cuadro combinado, una casilla, una lista...).
Así, cubrir la referencia completa de Compose es escribir tablas y no
programar cien controles a mano.

Los tipos:

    Texto        lo que depende del usuario: nombres, rutas, comandos
    Entero       número entero, con límites opcionales
    Decimal      número con decimales (p. ej. cpus: 0.5)
    Duracion     número más unidad (ms, s, m, h)            -> "30s"
    Tamano       número más unidad (b, k, m, g)             -> "512m"
    Opcion       cuadro combinado; `editable` si admite valores propios
    SiNo         casilla; solo escribe `true` si está marcada
    Tri          (por defecto) / Sí / No, para cuando "sin especificar" y
                 "false" no significan lo mismo
    Multiple     lista con casillas                          -> lista
    ListaTexto   lista de valores sueltos                    -> lista
    Mapa         pares nombre = valor                        -> diccionario
    Grupo        un objeto anidado                           -> diccionario
    ListaObjetos lista de objetos, cada uno con sus campos   -> lista
    MapaObjetos  objetos con nombre, cada uno con sus campos -> diccionario
    Pestanas     reparte campos del mismo objeto en pestañas
    PruebaSalud  el `test` de un healthcheck
    Imagen       imagen más versión: las del servidor y las oficiales de
                 Docker, con las versiones de cada una -> "nginx:1.27"

Las opciones de un combo pueden ser fijas (`opciones`) o salir de una
`fuente`: los servicios, redes o volúmenes del propio proyecto, o las
imágenes que ya hay en el servidor. Las fuentes las resuelve la interfaz.
"""

import ipaddress
import re


# --- Tipos de campo ------------------------------------------------------

class Campo:
    def __init__(self, clave, etiqueta, requerido=False, validar=None):
        self.clave = clave
        self.etiqueta = etiqueta
        self.requerido = requerido
        self.validar = validar


class Texto(Campo):
    pass


class Entero(Campo):
    def __init__(self, clave, etiqueta, minimo=None, maximo=None, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.minimo = minimo
        self.maximo = maximo


class Decimal(Campo):
    def __init__(self, clave, etiqueta, minimo=0, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.minimo = minimo


class Duracion(Campo):
    UNIDADES = ["ms", "s", "m", "h"]
    POR_DEFECTO = "s"


class Tamano(Campo):
    UNIDADES = ["b", "k", "m", "g"]
    POR_DEFECTO = "m"


class Opcion(Campo):
    def __init__(self, clave, etiqueta, opciones=(), fuente=None,
                 editable=False, entero=False, octal=False, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.opciones = list(opciones)
        self.fuente = fuente
        self.editable = editable
        # "3" se escribe como 3; "all" se queda como texto.
        self.entero = entero
        # Permisos como "0440": Compose los quiere como número.
        self.octal = octal


class SiNo(Campo):
    pass


class Tri(Campo):
    pass


class Multiple(Campo):
    def __init__(self, clave, etiqueta, opciones=(), fuente=None, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.opciones = list(opciones)
        self.fuente = fuente


class ListaTexto(Campo):
    def __init__(self, clave, etiqueta, sugerencias=(), fuente=None,
                 entero=False, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.sugerencias = list(sugerencias)
        self.fuente = fuente
        self.entero = entero


class Mapa(Campo):
    def __init__(self, clave, etiqueta, claves=(), valores=(),
                 etiqueta_clave="Nombre", etiqueta_valor="Valor",
                 validar_clave=None, validar_valor=None, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.claves = list(claves)
        self.valores = list(valores)
        self.etiqueta_clave = etiqueta_clave
        self.etiqueta_valor = etiqueta_valor
        self.validar_clave = validar_clave
        self.validar_valor = validar_valor


class Grupo(Campo):
    def __init__(self, clave, etiqueta, campos, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.campos = campos


class ListaObjetos(Campo):
    """`columnas` son las claves que se ven en la lista (admiten "a.b").

    `a_yaml` y `de_yaml` convierten cada elemento cuando en el archivo se
    escribe distinto de como se edita (p. ej. un dispositivo es una cadena).
    """

    def __init__(self, clave, etiqueta, campos, columnas, elemento,
                 a_yaml=None, de_yaml=None, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.campos = campos
        self.columnas = columnas
        self.elemento = elemento          # "puerto", "volumen"...
        self.a_yaml = a_yaml
        self.de_yaml = de_yaml


class MapaObjetos(Campo):
    """`campo_nombre` es el que da la clave del objeto en el diccionario."""

    def __init__(self, clave, etiqueta, campo_nombre, campos, columnas,
                 elemento, **kw):
        super().__init__(clave, etiqueta, **kw)
        self.campo_nombre = campo_nombre
        self.campos = campos
        self.columnas = columnas
        self.elemento = elemento


class Pestanas(Campo):
    """Campos del mismo objeto repartidos en pestañas; no añade nivel."""

    def __init__(self, paginas):
        super().__init__(None, "")
        self.paginas = paginas            # [(etiqueta, [campos])]


class PruebaSalud(Campo):
    TIPOS = ["CMD", "CMD-SHELL", "NONE"]


class Imagen(Campo):
    pass


# --- Validaciones --------------------------------------------------------

def _regex(patron, mensaje):
    compilado = re.compile(patron)

    def validar(texto):
        return None if compilado.fullmatch(texto) else mensaje
    return validar


nombre_proyecto = _regex(
    r"[a-z0-9][a-z0-9_-]*",
    "Solo minúsculas, dígitos, guiones y guiones bajos, empezando por una "
    "letra o un dígito.")

nombre_servicio = _regex(
    r"[a-zA-Z0-9][a-zA-Z0-9_.-]*",
    "Solo letras, dígitos, puntos, guiones y guiones bajos, empezando por "
    "una letra o un dígito.")

nombre_recurso = nombre_servicio

nombre_variable = _regex(
    r"[A-Za-z_][A-Za-z0-9_.-]*",
    "Debe empezar por una letra o guion bajo y contener solo letras, "
    "dígitos, puntos, guiones y guiones bajos.")

mac = _regex(r"([0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}",
             "No es una dirección MAC válida (p. ej. 02:42:ac:11:00:02).")

ruta_absoluta = _regex(r"/.*", "Debe ser una ruta absoluta (empezar por /).")


def ip(texto):
    try:
        ipaddress.ip_address(texto)
    except ValueError:
        return "No es una dirección IP válida."
    return None


def ipv4(texto):
    try:
        ipaddress.IPv4Address(texto)
    except ValueError:
        return "No es una dirección IPv4 válida."
    return None


def ipv6(texto):
    try:
        ipaddress.IPv6Address(texto)
    except ValueError:
        return "No es una dirección IPv6 válida."
    return None


def cidr(texto):
    try:
        ipaddress.ip_network(texto, strict=False)
    except ValueError:
        return "No es una subred válida (p. ej. 172.28.0.0/16)."
    if "/" not in texto:
        return "Falta el prefijo de la subred (p. ej. /16)."
    return None


def puerto(texto):
    if not texto.isdigit() or not 1 <= int(texto) <= 65535:
        return "El puerto debe ser un número entre 1 y 65535."
    return None


def puerto_o_rango(texto):
    partes = texto.split("-")
    if len(partes) > 2:
        return "Escriba un puerto (8080) o un rango (8000-8010)."
    for parte in partes:
        error = puerto(parte)
        if error:
            return error
    if len(partes) == 2 and int(partes[0]) > int(partes[1]):
        return "El rango de puertos está al revés."
    return None


def expose(texto):
    """Un puerto o rango, con protocolo opcional: 3000, 3000-3005/udp."""
    base, _, protocolo = texto.partition("/")
    if protocolo and protocolo not in ("tcp", "udp", "sctp"):
        return "El protocolo debe ser tcp, udp o sctp."
    return puerto_o_rango(base)


# --- Listas de opciones ---------------------------------------------------

CAPACIDADES = [
    "AUDIT_CONTROL", "AUDIT_READ", "AUDIT_WRITE", "BLOCK_SUSPEND", "BPF",
    "CHECKPOINT_RESTORE", "CHOWN", "DAC_OVERRIDE", "DAC_READ_SEARCH",
    "FOWNER", "FSETID", "IPC_LOCK", "IPC_OWNER", "KILL", "LEASE",
    "LINUX_IMMUTABLE", "MAC_ADMIN", "MAC_OVERRIDE", "MKNOD", "NET_ADMIN",
    "NET_BIND_SERVICE", "NET_BROADCAST", "NET_RAW", "PERFMON", "SETFCAP",
    "SETGID", "SETPCAP", "SETUID", "SYS_ADMIN", "SYS_BOOT", "SYS_CHROOT",
    "SYS_MODULE", "SYS_NICE", "SYS_PACCT", "SYS_PTRACE", "SYS_RAWIO",
    "SYS_RESOURCE", "SYS_TIME", "SYS_TTY_CONFIG", "SYSLOG", "WAKE_ALARM",
]

SENALES = ["SIGTERM", "SIGINT", "SIGQUIT", "SIGKILL", "SIGHUP", "SIGUSR1",
           "SIGUSR2", "SIGWINCH", "SIGSTOP"]

PLATAFORMAS = ["linux/amd64", "linux/arm64", "linux/arm/v7", "linux/arm/v6",
               "linux/386", "linux/ppc64le", "linux/s390x", "linux/riscv64",
               "windows/amd64"]

DRIVERS_LOG = ["json-file", "local", "syslog", "journald", "gelf", "fluentd",
               "awslogs", "splunk", "etwlogs", "gcplogs", "none"]

OPCIONES_LOG = ["max-size", "max-file", "compress", "mode",
                "max-buffer-size", "tag", "labels", "env", "env-regex",
                "syslog-address", "syslog-facility", "gelf-address",
                "fluentd-address", "awslogs-region", "awslogs-group"]

ULIMITS = ["nofile", "nproc", "core", "memlock", "stack", "cpu", "fsize",
           "locks", "msgqueue", "nice", "rtprio", "sigpending", "as", "data",
           "rss", "rttime"]

SYSCTLS = ["net.core.somaxconn", "net.ipv4.ip_forward",
           "net.ipv4.tcp_syncookies", "net.ipv4.ip_unprivileged_port_start",
           "net.ipv4.ip_local_port_range", "net.ipv4.tcp_keepalive_time",
           "net.ipv6.conf.all.disable_ipv6", "kernel.shmmax", "kernel.msgmax"]

SECURITY_OPT = ["no-new-privileges:true", "apparmor=unconfined",
                "seccomp=unconfined", "label=disable", "label=type:svirt_apache_t",
                "systempaths=unconfined"]

DNS_OPT = ["ndots:1", "ndots:5", "timeout:2", "attempts:3", "rotate",
           "edns0", "use-vc", "single-request", "single-request-reopen",
           "no-tld-query"]

DRIVERS_RED = ["bridge", "overlay", "host", "none", "macvlan", "ipvlan"]

OPCIONES_RED = ["com.docker.network.bridge.name",
                "com.docker.network.bridge.enable_icc",
                "com.docker.network.bridge.enable_ip_masquerade",
                "com.docker.network.bridge.host_binding_ipv4",
                "com.docker.network.driver.mtu", "parent", "ipvlan_mode",
                "macvlan_mode"]

OPCIONES_VOLUMEN = ["type", "o", "device"]

PERMISOS = ["0400", "0440", "0444", "0600", "0640", "0644", "0755"]


# --- Servicio ------------------------------------------------------------

def _devices_a_yaml(d):
    texto = d["source"] + ":" + d.get("target", d["source"])
    if d.get("permissions"):
        texto += ":" + d["permissions"]
    return texto


def _devices_de_yaml(valor):
    if isinstance(valor, dict):
        return valor
    partes = str(valor).split(":")
    d = {"source": partes[0]}
    if len(partes) > 1:
        d["target"] = partes[1]
    if len(partes) > 2:
        d["permissions"] = partes[2]
    return d


def _actualizacion(clave, etiqueta, acciones):
    return Grupo(clave, etiqueta, [
        Entero("parallelism", "Contenedores a la vez", minimo=0),
        Duracion("delay", "Espera entre lotes"),
        Opcion("failure_action", "Si falla", acciones),
        Duracion("monitor", "Tiempo de vigilancia"),
        Decimal("max_failure_ratio", "Proporción de fallos tolerada"),
        Opcion("order", "Orden", ["stop-first", "start-first"]),
    ])


def _recursos(clave, etiqueta, reservas):
    campos = [
        Decimal("cpus", "CPU"),
        Tamano("memory", "Memoria"),
    ]
    if not reservas:
        # Compose solo admite pids en los límites.
        campos.append(Entero("pids", "Máximo de procesos", minimo=-1))
    else:
        campos.append(ListaObjetos(
            "devices", "Dispositivos (GPU…)", [
                Multiple("capabilities", "Capacidades",
                         ["gpu", "compute", "utility", "graphics", "video",
                          "display", "compat32"], requerido=True),
                Opcion("driver", "Driver", ["nvidia"], editable=True),
                Opcion("count", "Cantidad", ["all", "1", "2", "4"],
                       editable=True, entero=True),
                ListaTexto("device_ids", "IDs de dispositivo"),
                Mapa("options", "Opciones del driver"),
            ], ["capabilities", "driver", "count"], "dispositivo"))
    return Grupo(clave, etiqueta, campos)


PAGINA_IMAGEN = ("Imagen y build", [
    Imagen("image", "Imagen"),
    Opcion("pull_policy", "Política de descarga",
           ["always", "never", "missing", "build", "daily", "weekly"]),
    Grupo("build", "Construcción", [
        Texto("context", "Contexto"),
        Texto("dockerfile", "Dockerfile"),
        Mapa("args", "Argumentos", validar_clave=nombre_variable),
        Texto("target", "Etapa objetivo"),
        ListaTexto("cache_from", "Caché desde"),
        ListaTexto("cache_to", "Caché hacia"),
        Mapa("labels", "Etiquetas"),
        Opcion("network", "Red durante la construcción",
               ["default", "host", "none"], editable=True),
        Multiple("platforms", "Plataformas", PLATAFORMAS),
        Multiple("secrets", "Secretos", fuente="secretos"),
        ListaTexto("ssh", "SSH", sugerencias=["default"]),
        Tamano("shm_size", "Memoria compartida"),
        Mapa("extra_hosts", "Hosts adicionales",
             etiqueta_clave="Host", etiqueta_valor="IP", validar_valor=ip),
        ListaTexto("tags", "Etiquetas de imagen"),
        SiNo("no_cache", "Sin caché"),
        SiNo("pull", "Descargar siempre la imagen base"),
    ]),
])

PAGINA_EJECUCION = ("Ejecución", [
    Texto("command", "Comando"),
    Texto("entrypoint", "Punto de entrada"),
    Texto("working_dir", "Directorio de trabajo", validar=ruta_absoluta),
    Texto("user", "Usuario"),
    Texto("hostname", "Nombre del host"),
    Texto("domainname", "Dominio"),
    Texto("mac_address", "Dirección MAC", validar=mac),
    Opcion("platform", "Plataforma", PLATAFORMAS),
    SiNo("init", "Usar un proceso init"),
    SiNo("tty", "Asignar terminal"),
    SiNo("stdin_open", "Mantener la entrada abierta"),
    SiNo("privileged", "Privilegiado"),
    SiNo("read_only", "Sistema de archivos de solo lectura"),
    Opcion("stop_signal", "Señal para detener", SENALES),
    Duracion("stop_grace_period", "Espera antes de forzar la detención"),
    Opcion("pid", "Espacio de procesos", ["host"], editable=True),
    Opcion("ipc", "Espacio IPC", ["host", "private", "shareable", "none"],
           editable=True),
    Opcion("uts", "Espacio UTS", ["host"]),
])

PAGINA_VARIABLES = ("Variables", [
    Mapa("environment", "Variables de entorno", validar_clave=nombre_variable),
    ListaTexto("env_file", "Archivos de variables", sugerencias=[".env"]),
    Mapa("labels", "Etiquetas"),
    Mapa("annotations", "Anotaciones"),
])

PAGINA_REDES = ("Redes", [
    ListaObjetos("ports", "Puertos", [
        Entero("target", "Puerto del contenedor", 1, 65535, requerido=True),
        Texto("published", "Puerto publicado en el host",
              validar=puerto_o_rango),
        Texto("host_ip", "IP del host", validar=ip),
        Opcion("protocol", "Protocolo", ["tcp", "udp", "sctp"]),
        Opcion("mode", "Modo", ["host", "ingress"]),
        Opcion("app_protocol", "Protocolo de aplicación",
               ["http", "https", "http2", "grpc", "tcp"], editable=True),
        Texto("name", "Nombre"),
    ], ["published", "target", "protocol", "host_ip"], "puerto"),
    ListaTexto("expose", "Puertos expuestos (solo entre contenedores)",
               validar=expose),
    MapaObjetos(
        "networks", "Redes del servicio",
        Opcion("_nombre", "Red", fuente="redes", editable=True,
               requerido=True, validar=nombre_recurso),
        [
            ListaTexto("aliases", "Alias", validar=nombre_servicio),
            Texto("ipv4_address", "Dirección IPv4", validar=ipv4),
            Texto("ipv6_address", "Dirección IPv6", validar=ipv6),
            Entero("priority", "Prioridad"),
            Texto("mac_address", "Dirección MAC", validar=mac),
        ], ["aliases", "ipv4_address"], "red"),
    Opcion("network_mode", "Modo de red", fuente="modos_red", editable=True),
    ListaTexto("dns", "Servidores DNS", sugerencias=["1.1.1.1", "8.8.8.8"],
               validar=ip),
    ListaTexto("dns_search", "Dominios de búsqueda DNS"),
    ListaTexto("dns_opt", "Opciones DNS", sugerencias=DNS_OPT),
    Mapa("extra_hosts", "Hosts adicionales",
         etiqueta_clave="Host", etiqueta_valor="IP", validar_valor=ip),
    ListaTexto("links", "Enlaces (heredado)", fuente="servicios"),
    ListaTexto("external_links", "Enlaces externos"),
])

PAGINA_ALMACENAMIENTO = ("Almacenamiento", [
    ListaObjetos("volumes", "Volúmenes y montajes", [
        Opcion("type", "Tipo",
               ["volume", "bind", "tmpfs", "npipe", "cluster", "image"],
               requerido=True),
        Opcion("source", "Origen", fuente="volumenes", editable=True),
        Texto("target", "Ruta en el contenedor", requerido=True,
              validar=ruta_absoluta),
        SiNo("read_only", "Solo lectura"),
        Opcion("consistency", "Consistencia",
               ["consistent", "cached", "delegated"]),
        Grupo("bind", "Opciones de bind", [
            Opcion("propagation", "Propagación",
                   ["rprivate", "private", "rshared", "shared", "rslave",
                    "slave"]),
            Tri("create_host_path", "Crear la ruta en el host"),
            Opcion("selinux", "Etiqueta SELinux", ["z", "Z"]),
        ]),
        Grupo("volume", "Opciones de volumen", [
            SiNo("nocopy", "No copiar el contenido de la imagen"),
            Texto("subpath", "Subruta"),
        ]),
        Grupo("tmpfs", "Opciones de tmpfs", [
            Tamano("size", "Tamaño"),
            Opcion("mode", "Permisos", ["1777", "0755", "0700"],
                   editable=True, octal=True),
        ]),
    ], ["type", "source", "target", "read_only"], "montaje"),
    ListaTexto("volumes_from", "Volúmenes de otro servicio",
               fuente="servicios"),
    ListaTexto("tmpfs", "Montajes tmpfs", validar=ruta_absoluta),
    Mapa("storage_opt", "Opciones de almacenamiento", claves=["size"]),
])

PAGINA_DEPENDENCIAS = ("Dependencias", [
    MapaObjetos(
        "depends_on", "Depende de",
        Opcion("_nombre", "Servicio", fuente="servicios", editable=True,
               requerido=True, validar=nombre_servicio),
        [
            Opcion("condition", "Condición",
                   ["service_started", "service_healthy",
                    "service_completed_successfully"],
                   requerido=True),
            SiNo("restart", "Reiniciar si se reinicia la dependencia"),
            Tri("required", "Obligatoria"),
        ], ["condition", "restart"], "dependencia"),
    Opcion("restart", "Reinicio",
           ["no", "always", "on-failure", "unless-stopped"], editable=True),
    Grupo("healthcheck", "Comprobación de salud", [
        PruebaSalud("test", "Prueba"),
        Duracion("interval", "Intervalo"),
        Duracion("timeout", "Tiempo máximo"),
        Entero("retries", "Reintentos", minimo=0),
        Duracion("start_period", "Periodo de arranque"),
        Duracion("start_interval", "Intervalo durante el arranque"),
        SiNo("disable", "Desactivar"),
    ]),
])

PAGINA_SEGURIDAD = ("Seguridad", [
    Multiple("cap_add", "Añadir capacidades", ["ALL"] + CAPACIDADES),
    Multiple("cap_drop", "Quitar capacidades", ["ALL"] + CAPACIDADES),
    ListaTexto("security_opt", "Opciones de seguridad",
               sugerencias=SECURITY_OPT),
    Opcion("userns_mode", "Espacio de usuarios", ["host"]),
    ListaTexto("group_add", "Grupos adicionales"),
    ListaObjetos("devices", "Dispositivos", [
        Texto("source", "Dispositivo del host", requerido=True,
              validar=ruta_absoluta),
        Texto("target", "Ruta en el contenedor", validar=ruta_absoluta),
        Opcion("permissions", "Permisos", ["rwm", "rw", "r"]),
    ], ["source", "target", "permissions"], "dispositivo",
        a_yaml=_devices_a_yaml, de_yaml=_devices_de_yaml),
    ListaTexto("device_cgroup_rules", "Reglas de cgroup",
               sugerencias=["c 1:3 mr", "a *:* rwm"]),
])

PAGINA_RECURSOS = ("Recursos", [
    Grupo("deploy", "Despliegue", [
        Entero("replicas", "Réplicas", minimo=0),
        Opcion("mode", "Modo",
               ["replicated", "global", "replicated-job", "global-job"]),
        Opcion("endpoint_mode", "Modo de acceso", ["vip", "dnsrr"]),
        Mapa("labels", "Etiquetas"),
        Grupo("resources", "Recursos", [
            _recursos("limits", "Límites", False),
            _recursos("reservations", "Reservas", True),
        ]),
        Grupo("restart_policy", "Política de reinicio", [
            Opcion("condition", "Condición", ["none", "on-failure", "any"]),
            Duracion("delay", "Espera"),
            Entero("max_attempts", "Máximo de intentos", minimo=0),
            Duracion("window", "Ventana"),
        ]),
        Grupo("placement", "Ubicación", [
            ListaTexto("constraints", "Restricciones",
                       sugerencias=["node.role==manager",
                                    "node.role==worker"]),
            ListaObjetos("preferences", "Preferencias", [
                Texto("spread", "Repartir según", requerido=True),
            ], ["spread"], "preferencia"),
            Entero("max_replicas_per_node", "Máximo de réplicas por nodo",
                   minimo=1),
        ]),
        _actualizacion("update_config", "Actualización",
                       ["continue", "rollback", "pause"]),
        _actualizacion("rollback_config", "Reversión", ["continue", "pause"]),
    ]),
    Tamano("mem_limit", "Límite de memoria"),
    Tamano("mem_reservation", "Reserva de memoria"),
    Tamano("memswap_limit", "Límite de memoria más swap"),
    Entero("mem_swappiness", "Uso de swap (0-100)", 0, 100),
    Decimal("cpus", "CPU"),
    Entero("cpu_shares", "Peso de CPU", minimo=2),
    Entero("cpu_quota", "Cuota de CPU (µs)", minimo=1000),
    Entero("cpu_period", "Periodo de CPU (µs)", minimo=1000),
    Texto("cpuset", "CPU permitidas (p. ej. 0-3)"),
    SiNo("oom_kill_disable", "No matar por falta de memoria"),
    Entero("oom_score_adj", "Ajuste de prioridad OOM", -1000, 1000),
    Entero("pids_limit", "Máximo de procesos", minimo=-1),
    MapaObjetos(
        "ulimits", "Límites del sistema",
        Opcion("_nombre", "Límite", ULIMITS, editable=True, requerido=True),
        [
            Entero("soft", "Suave", minimo=-1, requerido=True),
            Entero("hard", "Duro", minimo=-1, requerido=True),
        ], ["soft", "hard"], "límite"),
    Tamano("shm_size", "Memoria compartida"),
    Grupo("blkio_config", "Entrada/salida de disco", [
        Entero("weight", "Peso (10-1000)", 10, 1000),
        ListaObjetos("weight_device", "Peso por dispositivo", [
            Texto("path", "Dispositivo", requerido=True, validar=ruta_absoluta),
            Entero("weight", "Peso (10-1000)", 10, 1000, requerido=True),
        ], ["path", "weight"], "dispositivo"),
    ] + [
        ListaObjetos(clave, etiqueta, [
            Texto("path", "Dispositivo", requerido=True, validar=ruta_absoluta),
            Texto("rate", "Límite", requerido=True),
        ], ["path", "rate"], "dispositivo")
        for clave, etiqueta in [
            ("device_read_bps", "Lectura (bytes/s, p. ej. 20mb)"),
            ("device_write_bps", "Escritura (bytes/s, p. ej. 20mb)"),
            ("device_read_iops", "Lectura (operaciones/s)"),
            ("device_write_iops", "Escritura (operaciones/s)"),
        ]
    ]),
])

PAGINA_LOGGING = ("Logging", [
    Grupo("logging", "Registro", [
        Opcion("driver", "Driver", DRIVERS_LOG),
        Mapa("options", "Opciones", claves=OPCIONES_LOG),
    ]),
])


def _referencias(clave, etiqueta, fuente):
    """Los secretos o configs que usa el servicio."""
    return ListaObjetos(clave, etiqueta, [
        Opcion("source", "Nombre", fuente=fuente, editable=True,
               requerido=True, validar=nombre_recurso),
        Texto("target", "Destino en el contenedor"),
        Texto("uid", "UID"),
        Texto("gid", "GID"),
        Opcion("mode", "Permisos", PERMISOS, editable=True, octal=True),
    ], ["source", "target", "mode"], "referencia")


PAGINA_OTROS = ("Otros", [
    Texto("container_name", "Nombre del contenedor", validar=nombre_servicio),
    ListaTexto("profiles", "Perfiles", validar=nombre_servicio),
    Mapa("sysctls", "Parámetros del kernel", claves=SYSCTLS),
    _referencias("secrets", "Secretos", "secretos"),
    _referencias("configs", "Configs", "configs"),
    Opcion("isolation", "Aislamiento", ["default", "process", "hyperv"]),
    Opcion("runtime", "Runtime", ["runc", "crun", "runsc", "kata", "nvidia"],
           editable=True),
    Entero("scale", "Escala", minimo=0),
    Grupo("credential_spec", "Credenciales (solo Windows)", [
        Texto("file", "Archivo"),
        Texto("registry", "Registro"),
        Texto("config", "Config"),
    ]),
    Grupo("develop", "Desarrollo (watch)", [
        ListaObjetos("watch", "Vigilar cambios", [
            Opcion("action", "Acción",
                   ["sync", "rebuild", "restart", "sync+restart",
                    "sync+exec"], requerido=True),
            Texto("path", "Ruta en el host", requerido=True),
            Texto("target", "Ruta en el contenedor"),
            ListaTexto("ignore", "Ignorar"),
            SiNo("initial_sync", "Sincronizar al empezar"),
        ], ["action", "path", "target"], "regla"),
    ]),
    Grupo("extends", "Extender otro servicio", [
        Texto("file", "Archivo"),
        Opcion("service", "Servicio", fuente="servicios", editable=True),
    ]),
])

SERVICIO = Pestanas([
    PAGINA_IMAGEN, PAGINA_EJECUCION, PAGINA_VARIABLES, PAGINA_REDES,
    PAGINA_ALMACENAMIENTO, PAGINA_DEPENDENCIAS, PAGINA_SEGURIDAD,
    PAGINA_RECURSOS, PAGINA_LOGGING, PAGINA_OTROS,
])


# --- Nivel raíz ----------------------------------------------------------

RED = [
    Opcion("driver", "Driver", DRIVERS_RED, editable=True),
    Mapa("driver_opts", "Opciones del driver", claves=OPCIONES_RED),
    Grupo("ipam", "Direcciones IP", [
        Opcion("driver", "Driver", ["default"], editable=True),
        ListaObjetos("config", "Subredes", [
            Texto("subnet", "Subred", requerido=True, validar=cidr),
            Texto("gateway", "Puerta de enlace", validar=ip),
            Texto("ip_range", "Rango de IP", validar=cidr),
            Mapa("aux_addresses", "Direcciones reservadas",
                 etiqueta_clave="Host", etiqueta_valor="IP",
                 validar_valor=ip),
        ], ["subnet", "gateway", "ip_range"], "subred"),
    ]),
    Tri("external", "Externa (ya existe en el servidor)"),
    SiNo("internal", "Interna (sin salida al exterior)"),
    Tri("attachable", "Conectable"),
    Tri("enable_ipv6", "Habilitar IPv6"),
    Mapa("labels", "Etiquetas"),
    Opcion("name", "Nombre real en Docker", fuente="redes_servidor",
           editable=True, validar=nombre_recurso),
]

VOLUMEN = [
    Opcion("driver", "Driver", ["local"], editable=True),
    Mapa("driver_opts", "Opciones del driver", claves=OPCIONES_VOLUMEN),
    Tri("external", "Externo (ya existe en el servidor)"),
    Mapa("labels", "Etiquetas"),
    Opcion("name", "Nombre real en Docker", fuente="volumenes_servidor",
           editable=True, validar=nombre_recurso),
]

CONFIG = [
    Texto("file", "Archivo"),
    Tri("external", "Externo (ya existe en el servidor)"),
    Texto("name", "Nombre real en Docker", validar=nombre_recurso),
    Mapa("labels", "Etiquetas"),
]

SECRETO = CONFIG[:1] + [
    Texto("environment", "Variable de entorno", validar=nombre_variable),
] + CONFIG[1:]


def _recursos_raiz(clave, etiqueta, campos, elemento):
    return MapaObjetos(
        clave, etiqueta,
        Texto("_nombre", "Nombre", requerido=True, validar=nombre_recurso),
        campos, ["driver", "external"] if "driver" in
        [c.clave for c in campos] else ["file", "external"], elemento)


PROYECTO = Pestanas([
    ("Proyecto", [
        Texto("name", "Nombre del proyecto", requerido=True,
              validar=nombre_proyecto),
        ListaObjetos("include", "Incluir otros archivos Compose", [
            Texto("path", "Archivo", requerido=True),
            Texto("project_directory", "Directorio del proyecto"),
            Texto("env_file", "Archivo de variables"),
        ], ["path", "project_directory"], "archivo"),
    ]),
    ("Servicios", [
        MapaObjetos(
            "services", "Servicios",
            Texto("_nombre", "Nombre del servicio", requerido=True,
                  validar=nombre_servicio),
            [SERVICIO], ["image", "build.context", "restart"], "servicio",
            requerido=True),
    ]),
    ("Redes", [_recursos_raiz("networks", "Redes", RED, "red")]),
    ("Volúmenes", [_recursos_raiz("volumes", "Volúmenes", VOLUMEN, "volumen")]),
    ("Configs", [_recursos_raiz("configs", "Configs", CONFIG, "config")]),
    ("Secretos", [_recursos_raiz("secrets", "Secretos", SECRETO, "secreto")]),
])
