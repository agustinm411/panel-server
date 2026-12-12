"""Gestores de paquetes del servidor remoto: detección y órdenes de cada uno.

Aquí no hay nada de paramiko ni de la web. Este módulo solo sabe dos cosas:
qué comando hay que mandar al servidor para cada operación y cómo leer lo que
el servidor contesta. Quien los ejecuta es `programas`, y lo hace en un hilo
de fondo porque listar los paquetes de un repositorio tarda.

El gestor depende de la distribución instalada:

    debian y derivados   ->  apt-get
    redhat y derivados   ->  dnf  (yum en las versiones anteriores)
    arch y derivados     ->  pacman

Todos los comandos se mandan con LC_ALL=C por delante. Sin eso, un servidor
en español contesta los campos traducidos y el parseo deja de encontrarlos.
"""

import re
import shlex

# Estados posibles de un paquete. "Solo configuración" es propio de dpkg: el
# paquete se desinstaló pero sus archivos de configuración siguen ahí, que es
# justo lo que purgar se lleva.
INSTALADO = "Instalado"
DISPONIBLE = "Disponible"
SOLO_CONFIG = "Solo configuración"

# ID (o ID_LIKE) de /etc/os-release -> clave del gestor.
FAMILIAS = {
    "debian": "apt", "ubuntu": "apt", "linuxmint": "apt", "raspbian": "apt",
    "pop": "apt", "elementary": "apt", "kali": "apt", "devuan": "apt",
    "zorin": "apt", "mx": "apt", "deepin": "apt",

    "rhel": "dnf", "fedora": "dnf", "centos": "dnf", "rocky": "dnf",
    "almalinux": "dnf", "ol": "dnf", "oracle": "dnf", "amzn": "dnf",
    "scientific": "dnf",

    "arch": "pacman", "manjaro": "pacman", "endeavouros": "pacman",
    "garuda": "pacman", "artix": "pacman", "cachyos": "pacman",
}

# Paquetes que no se pueden quitar sin consecuencias. Desinstalar el servidor
# de SSH desde un cliente de SSH es el ejemplo evidente, pero quedarse sin
# sudo, sin la libc o sin el propio gestor deja el servidor igual de perdido.
CRITICOS = {
    "openssh-server", "openssh", "openssh-clients", "openssh-server-common",
    "systemd", "systemd-sysv", "init", "sysvinit-core", "sudo", "bash", "sh",
    "dash", "glibc", "libc6", "libc-bin", "coreutils", "util-linux",
    "dpkg", "apt", "apt-utils", "rpm", "dnf", "yum", "pacman",
    "passwd", "shadow", "login", "openssl", "libssl3", "perl-base",
    "python3", "python3-minimal", "grub2-common", "grub-common",
    "linux", "linux-firmware", "filesystem", "base", "base-files",
}

PREFIJOS_CRITICOS = ("linux-image", "linux-headers", "kernel-", "linux-lts",
                     "grub-pc", "grub-efi")

MARCA_BINARIOS = "---binarios---"

# Una sola ida y vuelta: la distribución y, por si el ID no dice nada, qué
# gestores hay instalados de verdad.
CMD_DETECCION = (
    "cat /etc/os-release 2>/dev/null; "
    "echo '" + MARCA_BINARIOS + "'; "
    'for b in apt-get dnf yum pacman; do '
    'command -v "$b" >/dev/null 2>&1 && echo "$b"; done; true'
)


def es_critico(nombre):
    """True si quitar ese paquete puede dejar el servidor inservible."""
    base = nombre.split(":")[0]     # dpkg añade la arquitectura: libc6:i386
    return base in CRITICOS or base.startswith(PREFIJOS_CRITICOS)


def registro(nombre, version="", estado=DISPONIBLE, origen=""):
    """Una fila de la lista de paquetes."""
    return {"nombre": nombre, "version": version,
            "estado": estado, "origen": origen}


def combinar(instalados, disponibles):
    """Una sola entrada por paquete: lo instalado manda sobre lo del repositorio.

    El repositorio aporta el dato que al paquete instalado le falta (de dónde
    sale), así que no se descarta sin más: se traspasa.
    """
    registros = {}
    for entrada in disponibles:
        registros[entrada["nombre"]] = entrada

    for entrada in instalados:
        previo = registros.get(entrada["nombre"])
        if previo is not None and not entrada["origen"]:
            entrada["origen"] = previo["origen"]
        registros[entrada["nombre"]] = entrada

    return sorted(registros.values(), key=lambda e: e["nombre"].lower())


# --- Detección de la distribución -----------------------------------------

def leer_os_release(texto):
    """Las asignaciones CLAVE=valor del archivo, sin las comillas."""
    datos = {}
    for linea in texto.splitlines():
        clave, igual, valor = linea.partition("=")
        if igual:
            datos[clave.strip()] = valor.strip().strip('"\'')
    return datos


def detectar(salida):
    """El gestor que corresponde al servidor, o None si no se reconoce.

    Primero manda lo que diga la distribución, porque es lo que indica con qué
    gestor está armado el sistema. Solo si el ID no figura en la tabla se mira
    qué binarios hay: una distribución derivada que nadie catalogó todavía se
    delata por tener pacman y no apt.
    """
    texto, _, binarios = salida.partition(MARCA_BINARIOS)
    instalados = [linea.strip() for linea in binarios.splitlines()
                  if linea.strip()]

    datos = leer_os_release(texto)
    identificadores = [datos.get("ID", "").lower()]
    identificadores += datos.get("ID_LIKE", "").lower().split()

    for identificador in identificadores:
        clave = FAMILIAS.get(identificador)
        if clave and disponible(clave, instalados):
            return crear(clave, instalados)

    for clave in ("apt", "dnf", "pacman"):
        if disponible(clave, instalados):
            return crear(clave, instalados)

    return None


def disponible(clave, binarios):
    if clave == "apt":
        return "apt-get" in binarios
    if clave == "dnf":
        return "dnf" in binarios or "yum" in binarios
    return "pacman" in binarios


def crear(clave, binarios):
    if clave == "apt":
        return Apt()
    if clave == "dnf":
        return Dnf() if "dnf" in binarios else Yum()
    return Pacman()


# --- Lectura de los detalles de un paquete --------------------------------

CAMPO_RE = re.compile(r"^([A-Za-z][A-Za-z0-9 ()/_-]*?)\s*:\s?(.*)$")


def parsear_campos(salida):
    """Convierte una salida de «Campo : valor» en pares (campo, valor).

    Los tres gestores describen un paquete con el mismo formato de campos y
    continuaciones sangradas, así que un solo lector sirve para todos. dnf
    marca además cada continuación con dos puntos al principio.
    """
    campos = []
    for linea in salida.splitlines():
        if not linea.strip():
            continue

        if linea[0].isspace():
            if campos:
                continuacion = linea.strip().lstrip(":").strip()
                # apt separa los párrafos de la descripción con un punto solo.
                if continuacion == ".":
                    campos[-1][1] += "\n"
                elif campos[-1][1].endswith("\n"):
                    campos[-1][1] += continuacion
                else:
                    campos[-1][1] += " " + continuacion
            continue

        coincidencia = CAMPO_RE.match(linea)
        if coincidencia:
            campos.append([coincidencia.group(1).strip(),
                           coincidencia.group(2).strip()])
        elif campos:
            campos[-1][1] += " " + linea.strip()

    return [(clave, valor.strip()) for clave, valor in campos]


# --- Gestores --------------------------------------------------------------

class Gestor:
    """Lo que hay que saber de un gestor para manejarlo a distancia.

    Las listas de comandos son alternativas en orden de preferencia: se prueba
    la siguiente cuando la anterior falla o no devuelve nada.
    """

    clave = ""
    etiqueta = ""
    binario = ""
    ETIQUETA_ORIGEN = "Repositorio"

    soporta_purga = True
    aviso_purga = ""

    # Campos que el gestor imprime pero que no le dicen nada al usuario.
    CAMPOS_RUIDO = ()

    def cmds_instalados(self):
        return []

    def cmds_disponibles(self):
        return []

    def parsear_instalados(self, salida):
        return []

    def parsear_disponibles(self, salida):
        return []

    def cmd_detalle(self, nombre, estado):
        return ""

    def parsear_detalle(self, salida):
        return [(clave, valor) for clave, valor in parsear_campos(salida)
                if clave not in self.CAMPOS_RUIDO]

    def cmd_instalar(self, nombre):
        return ""

    def cmd_desinstalar(self, nombre, purgar=False):
        return ""

    def cmd_simular(self, nombre, purgar=False):
        """Comando que dice qué pasaría, sin hacerlo. None si no hay forma."""
        return None

    def parsear_simulacion(self, salida):
        """Los paquetes que la desinstalación se llevaría por delante."""
        return []


class Apt(Gestor):
    clave = "apt"
    etiqueta = "apt (Debian y derivados)"
    binario = "apt-get"
    ETIQUETA_ORIGEN = "Arquitectura"

    CAMPOS_RUIDO = ("MD5sum", "SHA1", "SHA256", "SHA512", "Filename",
                    "Description-md5", "Tag", "Size", "Supported")

    # dpkg-query con formato explícito: la salida legible de dpkg -l corta los
    # nombres largos y aquí hacen falta enteros.
    #   ${db:Status-Abbrev} deseo/estado/error, p. ej. "ii " o "rc "
    #   ${binary:Package}   el nombre con la arquitectura si no es la nativa
    FORMATO_DPKG = (r"${db:Status-Abbrev}\t${binary:Package}\t"
                    r"${Version}\t${Architecture}\n")

    def cmds_instalados(self):
        return ["LC_ALL=C dpkg-query -W -f='" + self.FORMATO_DPKG + "'"]

    def cmds_disponibles(self):
        # Solo los nombres. Pedirle a apt la versión y el origen de las decenas
        # de miles de entradas del repositorio significa volcar el índice
        # entero, varios megabytes, para llenar dos columnas; esos datos se
        # consultan por paquete en el panel de detalles, que es donde se miran.
        return ["LC_ALL=C apt-cache pkgnames"]

    def parsear_instalados(self, salida):
        entradas = []
        for linea in salida.splitlines():
            campos = linea.split("\t")
            if len(campos) < 4:
                continue
            marca, nombre, version, arquitectura = campos[:4]
            if len(marca) < 2 or not nombre:
                continue

            if marca[1] == "i":
                estado = INSTALADO
            elif marca[1] == "c":
                estado = SOLO_CONFIG
                version = ""        # ya no hay paquete, solo su configuración
            else:
                continue            # a medio instalar o a medio desempaquetar

            entradas.append(registro(nombre, version, estado, arquitectura))
        return entradas

    def parsear_disponibles(self, salida):
        return [registro(nombre.strip()) for nombre in salida.splitlines()
                if nombre.strip()]

    def cmd_detalle(self, nombre, estado):
        objetivo = shlex.quote(nombre)
        # Un paquete que se instaló y después desapareció del repositorio no
        # está en la caché de apt, pero dpkg sigue sabiendo de él.
        return ("LC_ALL=C apt-cache show --no-all-versions " + objetivo +
                " 2>/dev/null || LC_ALL=C dpkg-query -s " + objetivo)

    def cmd_instalar(self, nombre):
        # Sin DEBIAN_FRONTEND un paquete puede abrir su diálogo de
        # configuración, y al otro lado no hay terminal que lo conteste: el
        # comando se quedaría esperando hasta agotar el tiempo límite.
        return ("DEBIAN_FRONTEND=noninteractive LC_ALL=C "
                "apt-get install -y -q " + shlex.quote(nombre))

    def cmd_desinstalar(self, nombre, purgar=False):
        accion = "purge" if purgar else "remove"
        return ("DEBIAN_FRONTEND=noninteractive LC_ALL=C apt-get " + accion +
                " -y -q " + shlex.quote(nombre))

    def cmd_simular(self, nombre, purgar=False):
        accion = "purge" if purgar else "remove"
        return "LC_ALL=C apt-get -s " + accion + " " + shlex.quote(nombre)

    def parsear_simulacion(self, salida):
        # En la simulación apt lista una línea por paquete afectado: "Remv
        # nombre [versión]" para desinstalar y "Purg nombre" para purgar.
        afectados = []
        for linea in salida.splitlines():
            partes = linea.split()
            if len(partes) >= 2 and partes[0] in ("Remv", "Purg"):
                afectados.append(partes[1])
        return afectados


class Dnf(Gestor):
    clave = "dnf"
    etiqueta = "dnf (RedHat y derivados)"
    binario = "dnf"

    soporta_purga = False
    aviso_purga = (
        "RPM no tiene una operación equivalente a purgar. Al desinstalar "
        "conserva la configuración que se haya modificado, renombrada con la "
        "extensión .rpmsave, y no existe una orden que le pida borrarla: hay "
        "que buscar esos archivos y eliminarlos a mano.")

    CAMPOS_RUIDO = ("From repo", "Signature", "Source RPM", "Build Date",
                    "Build Host", "Packager", "Buildtime")

    FORMATO_REPOQUERY = r"%{name}\t%{version}-%{release}\t%{reponame}"
    FORMATO_RPM = r"%{NAME}\t%{VERSION}-%{RELEASE}\t%{ARCH}\n"

    def cmds_instalados(self):
        # rpm en vez de dnf: pregunta a la base de datos local y no toca la red.
        return ["LC_ALL=C rpm -qa --qf '" + self.FORMATO_RPM + "'"]

    def cmds_disponibles(self):
        # Primero con la caché que ya esté descargada, que responde al momento.
        # Si está vacía o vencida, la segunda forma la renueva, y eso sí baja
        # metadatos del repositorio.
        consulta = " repoquery --available --qf '" + self.FORMATO_REPOQUERY + "'"
        return ["LC_ALL=C " + self.binario + " -q --cacheonly" + consulta,
                "LC_ALL=C " + self.binario + " -q" + consulta,
                "LC_ALL=C " + self.binario + " -q list available"]

    def parsear_instalados(self, salida):
        entradas = []
        for linea in salida.splitlines():
            campos = linea.split("\t")
            if len(campos) < 3 or not campos[0]:
                continue
            entradas.append(registro(campos[0], campos[1], INSTALADO))
        return entradas

    def parsear_disponibles(self, salida):
        """Lee tanto la salida de repoquery como la de «list available».

        La primera lleva los campos separados por tabulador porque se pidió
        así; la segunda los separa con espacios y nombra los paquetes con su
        arquitectura pegada (bash.x86_64). Se distinguen por el tabulador.
        """
        entradas = []
        for linea in salida.splitlines():
            if not linea.strip():
                continue

            if "\t" in linea:
                campos = linea.split("\t")
                if len(campos) < 3 or not campos[0]:
                    continue
                entradas.append(registro(campos[0], campos[1], DISPONIBLE,
                                         campos[2]))
                continue

            campos = linea.split()
            # El encabezado "Available Packages" tiene dos columnas; las
            # entradas de verdad tienen tres: nombre.arquitectura, versión y
            # repositorio.
            if len(campos) != 3 or "." not in campos[0]:
                continue
            nombre = campos[0].rsplit(".", 1)[0]
            entradas.append(registro(nombre, campos[1], DISPONIBLE, campos[2]))
        return entradas

    def cmd_detalle(self, nombre, estado):
        objetivo = shlex.quote(nombre)
        return ("LC_ALL=C " + self.binario + " -q --cacheonly info " + objetivo +
                " 2>/dev/null || LC_ALL=C " + self.binario + " -q info " + objetivo)

    def cmd_instalar(self, nombre):
        return "LC_ALL=C " + self.binario + " install -y " + shlex.quote(nombre)

    def cmd_desinstalar(self, nombre, purgar=False):
        return "LC_ALL=C " + self.binario + " remove -y " + shlex.quote(nombre)


class Yum(Dnf):
    """RedHat 7 y anteriores. Las órdenes son las mismas, el binario no."""

    clave = "yum"
    etiqueta = "yum (RedHat y derivados)"
    binario = "yum"

    def cmds_disponibles(self):
        # yum no trae repoquery como subcomando: viene en yum-utils y no
        # siempre está instalado.
        return ["LC_ALL=C " + self.binario + " -q --cacheonly list available",
                "LC_ALL=C " + self.binario + " -q list available"]


class Pacman(Gestor):
    clave = "pacman"
    etiqueta = "pacman (Arch y derivados)"
    binario = "pacman"

    CAMPOS_RUIDO = ("Validated By", "MD5 Sum", "SHA-256 Sum", "Signatures",
                    "Packager", "Build Date", "Install Script")

    def cmds_instalados(self):
        return ["LC_ALL=C pacman -Q"]

    def cmds_disponibles(self):
        return ["LC_ALL=C pacman -Sl"]

    def parsear_instalados(self, salida):
        entradas = []
        for linea in salida.splitlines():
            campos = linea.split()
            if len(campos) < 2:
                continue
            entradas.append(registro(campos[0], campos[1], INSTALADO))
        return entradas

    def parsear_disponibles(self, salida):
        """pacman -Sl: «repositorio nombre versión [installed]»."""
        entradas = []
        for linea in salida.splitlines():
            campos = linea.split()
            if len(campos) < 3:
                continue
            repositorio, nombre, version = campos[:3]
            marcado = len(campos) > 3 and campos[3].startswith("[installed")
            entradas.append(registro(nombre, version,
                                     INSTALADO if marcado else DISPONIBLE,
                                     repositorio))
        return entradas

    def cmd_detalle(self, nombre, estado):
        objetivo = shlex.quote(nombre)
        # -Qi describe lo instalado y -Si lo del repositorio. Un paquete del
        # AUR está instalado y no figura en ningún repositorio, así que se
        # pregunta primero por la base local.
        return ("LC_ALL=C pacman -Qi " + objetivo +
                " 2>/dev/null || LC_ALL=C pacman -Si " + objetivo)

    def cmd_instalar(self, nombre):
        return "LC_ALL=C pacman -S --noconfirm " + shlex.quote(nombre)

    def cmd_desinstalar(self, nombre, purgar=False):
        # -Rns se lleva también la configuración y las dependencias que queden
        # huérfanas, que es lo más parecido a purgar que existe aquí.
        banderas = "-Rns" if purgar else "-R"
        return ("LC_ALL=C pacman " + banderas + " --noconfirm " +
                shlex.quote(nombre))

    def cmd_simular(self, nombre, purgar=False):
        banderas = "-Rns" if purgar else "-R"
        return ("LC_ALL=C pacman " + banderas + " --print --print-format '%n' " +
                shlex.quote(nombre))

    def parsear_simulacion(self, salida):
        return [linea.strip() for linea in salida.splitlines() if linea.strip()]
