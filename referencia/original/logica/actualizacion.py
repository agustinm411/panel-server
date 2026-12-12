"""Actualizar contenedores: saber si hay una versión nueva y aplicarla.

Un contenedor no se puede cambiar de imagen: hay que crear otro igual con la
imagen nueva. Cómo se hace depende de dónde salió:

- De un proyecto Compose: Compose sabe recrearlo (`up -d` del servicio). Si
  el servicio tiene `build:`, la imagen se reconstruye en vez de descargarse.
- De un `docker run`: hay que volver a armar su `docker run` a partir de lo
  que dice `docker inspect` (ver `argumentos_crear`).

Para saber si hay versión nueva sin descargar nada se compara el digest con
el que el servidor descargó la imagen (sus RepoDigests) con el que el
registro tiene ahora para esa etiqueta. Las imágenes de Docker Hub se
consultan desde este equipo; las de otros registros, desde el servidor con
`docker buildx imagetools`, que usa las credenciales que allí haya.

Este módulo arma los comandos y lee las respuestas; cuándo ejecutarlos lo
decide `web.rutas.contenedores`.
"""

import json
import posixpath
import re
import shlex
import time
import urllib.error
from collections import namedtuple
from concurrent.futures import ThreadPoolExecutor

import docker_hub

TIMEOUT_INSPECCION = 60
# Una consulta al registro por imagen, una detrás de otra.
TIMEOUT_REGISTROS = 300
TIMEOUT_LEER = 60
TIMEOUT_COMPOSE = 120
# Descargar o construir una imagen grande lleva minutos.
TIMEOUT_DESCARGA = 1800
# Detener (hasta 10 s), crear, arrancar y esperar a ver que siga en marcha.
TIMEOUT_RECREAR = 300

# Las consultas a Docker Hub de una comprobación, en paralelo.
_HILOS = ThreadPoolExecutor(max_workers=4)

# Cuánto se espera tras arrancar el contenedor nuevo antes de mirar si
# sigue en marcha: uno que falla al arrancar suele caerse enseguida.
ESPERA_ARRANQUE = 5

# Salidas del script de recreación (ver cmd_recrear).
REC_SIN_DETENER = 10       # no se pudo detener: no se tocó nada
REC_RESTAURADO = 11        # falló, y el contenedor anterior quedó como estaba
REC_SIN_RESTAURAR = 12     # falló, y tampoco se pudo restaurar el anterior

_MARCA = "@@contenedor-ssh@@"

ETIQUETA_IMAGEN = re.compile(r"^[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}$")
_POR_ID = re.compile(r"^(sha256:)?[0-9a-f]{12,64}$")


def q(texto):
    return shlex.quote(str(texto))


# --- Referencias a imágenes -----------------------------------------------

Referencia = namedtuple("Referencia", "texto nombre etiqueta fijada por_id")


def referencia(texto):
    """Lo que el contenedor tiene como imagen ("nginx:1.27", "app@sha256:…")."""
    texto = (texto or "").strip()
    if _POR_ID.match(texto):
        return Referencia(texto, "", "", False, True)
    if "@" in texto:
        nombre = texto.split("@", 1)[0]
        return Referencia(texto, docker_hub.partir_imagen(nombre)[0], "",
                          True, False)
    nombre, etiqueta = docker_hub.partir_imagen(texto)
    return Referencia(texto, nombre, etiqueta or "latest", False, False)


def con_etiqueta(ref, etiqueta):
    return f"{ref.nombre}:{etiqueta}"


def repo_normal(nombre):
    """El mismo nombre de repositorio se escribe de varias formas:
    "nginx", "library/nginx" y "docker.io/library/nginx" son la misma."""
    nombre = nombre.strip().lower()
    for prefijo in ("docker.io/", "index.docker.io/"):
        if nombre.startswith(prefijo):
            nombre = nombre[len(prefijo):]
    if nombre.startswith("library/") and nombre.count("/") == 1:
        nombre = nombre[len("library/"):]
    return nombre


def clave_ref(nombre, etiqueta):
    return f"{repo_normal(nombre)}:{etiqueta or 'latest'}"


def fuente(ref):
    """"oficial", "hub" o "registro"."""
    if docker_hub.repositorio_hub(ref.nombre) is None:
        return "registro"
    return "oficial" if "/" not in repo_normal(ref.nombre) else "hub"


# --- Inspección ---------------------------------------------------------------

def cmd_inspeccionar(motor, ids):
    return (q(motor.binario) + " inspect --type container "
            + " ".join(q(i) for i in ids))


def cmd_inspeccionar_imagenes(motor, refs):
    # Las que no existen dan error, pero las demás salen igual.
    return (q(motor.binario) + " image inspect "
            + " ".join(q(r) for r in refs))


def leer_json(salida):
    """La lista que devuelve docker inspect; vacía si no se entiende."""
    try:
        datos = json.loads(salida or "[]")
    except ValueError:
        return []
    return datos if isinstance(datos, list) else []


def indexar_imagenes(imagenes):
    """Las imágenes inspeccionadas por su ID y por cada una de sus etiquetas."""
    indice = {}
    for imagen in imagenes:
        indice[imagen.get("Id", "")] = imagen
        for etiqueta in imagen.get("RepoTags") or []:
            nombre, tag = docker_hub.partir_imagen(etiqueta)
            indice[clave_ref(nombre, tag)] = imagen
    return indice


def refs_a_inspeccionar(contenedores):
    """Las imágenes de los contenedores: la de su etiqueta y la que usan."""
    refs = []
    for c in contenedores:
        ref = referencia(c.get("Config", {}).get("Image", ""))
        if not ref.por_id and not ref.fijada:
            refs.append(ref.texto)
        refs.append(c.get("Image", ""))
    return sorted({r for r in refs if r})


Analisis = namedtuple("Analisis",
                      "ref imagen_contenedor imagen_etiqueta propios")


def digests_propios(imagen, nombre):
    """Los digests con los que el servidor descargó la imagen de ese repo."""
    if not imagen:
        return set()
    propios = set()
    for entrada in imagen.get("RepoDigests") or []:
        repo, _, digest = entrada.partition("@")
        if digest and repo_normal(repo) == repo_normal(nombre):
            propios.add(digest)
    return propios


def analizar(contenedor, indice):
    ref = referencia(contenedor.get("Config", {}).get("Image", ""))
    imagen_contenedor = indice.get(contenedor.get("Image", ""))
    imagen_etiqueta = None
    if not ref.por_id and not ref.fijada:
        imagen_etiqueta = indice.get(clave_ref(ref.nombre, ref.etiqueta))
    propios = digests_propios(imagen_etiqueta or imagen_contenedor,
                              ref.nombre)
    return Analisis(ref, imagen_contenedor, imagen_etiqueta, propios)


def consulta_remota(analisis):
    """La referencia que hay que preguntar al registro, o None."""
    ref = analisis.ref
    if ref.por_id or ref.fijada or not analisis.propios:
        return None
    return con_etiqueta(ref, ref.etiqueta)


# --- Estado ---------------------------------------------------------------------

AL_DIA = "al_dia"
DISPONIBLE = "disponible"
PENDIENTE = "pendiente"
LOCAL = "local"
FIJADA = "fijada"
DESCONOCIDO = "desconocido"

# Lo que vale en `remotos` cuando Docker Hub dice que una imagen oficial (un
# nombre sin "/") no existe. Las oficiales son públicas, así que es una
# imagen construida en el servidor. Hace falta saberlo así porque con el
# almacén de containerd las imágenes construidas también tienen digest.
NO_EXISTE = frozenset({"no-existe"})

TEXTOS = {
    AL_DIA: "Al día",
    DISPONIBLE: "Hay actualización",
    PENDIENTE: "Descargada, falta aplicarla",
    LOCAL: "Imagen local",
    FIJADA: "Fijada por digest",
    DESCONOCIDO: "No se puede comprobar",
}

DETALLES = {
    AL_DIA: "El registro no tiene una versión más nueva de esta etiqueta.",
    DISPONIBLE: "El registro tiene una versión más nueva de esta etiqueta.",
    PENDIENTE: "El servidor ya tiene una versión más nueva de la imagen, "
               "pero el contenedor sigue usando la anterior.",
    LOCAL: "La imagen se construyó en el servidor: no hay un registro con "
           "el que comparar. Se sabrá al reconstruirla.",
    FIJADA: "El contenedor usa una versión exacta de la imagen (por "
            "digest): esa versión no cambia nunca.",
    DESCONOCIDO: "No se pudo consultar el registro; se sabrá al actualizar.",
}


def es_local(analisis, remotos):
    """True si la imagen se construyó en el servidor (no está en un registro).

    `remotos` es lo que contestaron los registros: {referencia: digests}.
    """
    return (not analisis.propios
            or remotos.get(consulta_remota(analisis)) is NO_EXISTE)


def estado(analisis, remotos):
    """El estado de actualización de un contenedor.

    `remotos` son los digests que el registro tiene ahora para la etiqueta,
    None si no se pudieron consultar (o no hacía falta), o NO_EXISTE.
    """
    ref = analisis.ref
    if ref.por_id:
        return DESCONOCIDO
    if ref.fijada:
        return FIJADA
    pendiente = (analisis.imagen_etiqueta is not None
                 and analisis.imagen_contenedor is not None
                 and analisis.imagen_etiqueta.get("Id")
                 != analisis.imagen_contenedor.get("Id"))
    if not analisis.propios or remotos is NO_EXISTE:
        return PENDIENTE if pendiente else LOCAL
    if remotos is None:
        return PENDIENTE if pendiente else DESCONOCIDO
    if remotos & analisis.propios:
        return PENDIENTE if pendiente else AL_DIA
    return DISPONIBLE


def presentar_estado(clave):
    return {"estado": clave, "texto": TEXTOS[clave],
            "detalle": DETALLES[clave]}


def consultar_hub(refs):
    """Los digests de Docker Hub de cada referencia que se pudo consultar.

    Las que no (privadas, de otro registro, sin internet) quedan fuera:
    quien llama las pregunta al servidor. Las oficiales que no existen
    quedan con NO_EXISTE.
    """
    def una(texto):
        ref = referencia(texto)
        try:
            return texto, docker_hub.digests(ref.nombre, ref.etiqueta)
        except urllib.error.HTTPError as e:
            if e.code == 404 and fuente(ref) == "oficial":
                return texto, NO_EXISTE
            return texto, None
        except Exception:                           # noqa: BLE001
            return texto, None

    en_hub = [r for r in refs
              if docker_hub.repositorio_hub(referencia(r).nombre)]
    resultados = dict(_HILOS.map(una, en_hub))
    return {r: d for r, d in resultados.items() if d}


def cmd_consultar_registros(motor, refs):
    """Pregunta al registro por cada imagen, sin descargarla."""
    script = ('for r in "$@"; do echo "' + _MARCA + ' $r"; '
              '"$0" buildx imagetools inspect --format "{{json .Manifest}}" '
              '"$r" 2>&1; done; true')
    return ("sh -c " + q(script) + " " + q(motor.binario) + " "
            + " ".join(q(r) for r in refs))


def leer_registros(salida):
    """{referencia: digests} de las que el registro contestó."""
    encontrados = {}
    for bloque in salida.split(_MARCA + " ")[1:]:
        ref, _, resto = bloque.partition("\n")
        try:
            manifiesto = json.loads(resto)
        except ValueError:
            continue
        digests = {manifiesto.get("digest")} | {
            m.get("digest") for m in manifiesto.get("manifests") or []}
        digests.discard(None)
        if digests:
            encontrados[ref.strip()] = digests
    return encontrados


# --- Origen del contenedor ----------------------------------------------------------

Origen = namedtuple("Origen", "clave proyecto servicio archivos carpeta")

ET_PROYECTO = "com.docker.compose.project"
ET_SERVICIO = "com.docker.compose.service"
ET_ARCHIVOS = "com.docker.compose.project.config_files"
ET_CARPETA = "com.docker.compose.project.working_dir"


def origen(contenedor):
    etiquetas = contenedor.get("Config", {}).get("Labels") or {}
    if etiquetas.get(ET_PROYECTO) and etiquetas.get(ET_SERVICIO):
        archivos = tuple(a for a in etiquetas.get(ET_ARCHIVOS, "").split(",")
                         if a)
        return Origen("compose", etiquetas[ET_PROYECTO],
                      etiquetas[ET_SERVICIO], archivos,
                      etiquetas.get(ET_CARPETA, ""))
    return Origen("run", "", "", (), "")


def nombre_contenedor(contenedor):
    return contenedor.get("Name", "").lstrip("/")


# --- Docker Compose ------------------------------------------------------------------

def _compose(motor, o):
    partes = [q(motor.binario), "compose", "-p", q(o.proyecto)]
    if o.carpeta:
        partes += ["--project-directory", q(o.carpeta)]
    for archivo in o.archivos:
        partes += ["-f", q(archivo)]
    return " ".join(partes)


def cmd_compose_config(motor, o):
    return _compose(motor, o) + " config --format json"


def cmd_compose_pull(motor, o):
    return _compose(motor, o) + " pull " + q(o.servicio)


def cmd_compose_build(motor, o):
    return _compose(motor, o) + " build --pull " + q(o.servicio)


def cmd_compose_up(motor, o, forzar):
    return (_compose(motor, o) + " up -d --no-deps "
            + ("--force-recreate " if forzar else "") + q(o.servicio))


def servicio_config(salida, servicio):
    """El servicio tal como lo entiende Compose, o None."""
    try:
        datos = json.loads(salida)
    except ValueError:
        return None
    return (datos.get("services") or {}).get(servicio)


def cmd_leer(ruta):
    return "LC_ALL=C cat -- " + q(ruta)


def cmd_reemplazar(ruta):
    """Guarda una copia en .bak y escribe lo que llegue por la entrada.

    `cat >` en vez de mover un archivo nuevo encima: así se conservan el
    propietario y los permisos del original.
    """
    a, bak = q(ruta), q(ruta + ".bak")
    return ("LC_ALL=C sh -c "
            + q(f"cp -p -- {a} {bak} && cat > {a}"))


def cmd_restaurar(ruta):
    a, bak = q(ruta), q(ruta + ".bak")
    return "LC_ALL=C sh -c " + q(f"cat -- {bak} > {a}")


# --- Cambiar la etiqueta en el archivo Compose ----------------------------------------
#
# No hay un analizador de YAML entre las dependencias, y reescribir el archivo
# entero perdería los comentarios y el formato. Se cambia solo la línea
# `image:` del servicio, y si el archivo hace algo que esta lectura sencilla
# no entiende, no se toca y se explica por qué.

_LINEA = re.compile(r"^(?P<sangria> *)(?P<clave>\"[^\"]*\"|'[^']*'|"
                    r"[^\s\"'#\-][^:#]*?)\s*:(?P<resto>(?:\s.*)?)$")


class NoEditable(Exception):
    """El archivo no se puede editar con seguridad; el texto dice por qué."""


def _significativa(linea):
    texto = linea.strip()
    return texto and not texto.startswith("#") and texto not in ("---",
                                                                  "...")


def _sangria(linea):
    return len(linea) - len(linea.lstrip(" "))


def _clave(m):
    clave = m.group("clave")
    if clave[:1] in "\"'":
        clave = clave[1:-1]
    return clave


def _sin_comentario(resto):
    resto = resto.strip()
    return "" if resto.startswith("#") else resto


def _bloque(lineas, desde, sangria):
    """Las líneas de un bloque: las que siguen a `desde` con más sangría."""
    fin = desde + 1
    while fin < len(lineas):
        if _significativa(lineas[fin]) and _sangria(lineas[fin]) <= sangria:
            break
        fin += 1
    return range(desde + 1, fin)


def _hijos(lineas, rango):
    """Las líneas clave: valor del primer nivel de un bloque."""
    nivel = None
    for i in rango:
        if not _significativa(lineas[i]):
            continue
        if nivel is None:
            nivel = _sangria(lineas[i])
        if _sangria(lineas[i]) != nivel:
            continue
        m = _LINEA.match(lineas[i].rstrip("\r\n"))
        if m:
            yield i, m


def buscar_imagen(texto, servicio):
    """(número de línea, valor) de la línea `image:` del servicio.

    None si el servicio no está o no tiene `image:` en este archivo; lanza
    NoEditable si está, pero de una forma que no se puede editar sin riesgo.
    """
    lineas = texto.splitlines(keepends=True)
    servicios = None
    for i, linea in enumerate(lineas):
        if not _significativa(linea) or _sangria(linea):
            continue
        m = _LINEA.match(linea.rstrip("\r\n"))
        if m and _clave(m) == "services":
            if _sin_comentario(m.group("resto")):
                raise NoEditable("los servicios están escritos en una sola "
                                 "línea ({…}).")
            servicios = i
            break
    if servicios is None:
        return None

    for i, m in _hijos(lineas, _bloque(lineas, servicios, 0)):
        if _clave(m) != servicio:
            continue
        resto = _sin_comentario(m.group("resto"))
        if resto and not resto.startswith("&"):
            raise NoEditable(f"el servicio «{servicio}» está escrito en una "
                             "sola línea o es una referencia YAML (*).")
        hijos = list(_hijos(lineas, _bloque(lineas, i, _sangria(lineas[i]))))
        for j, h in hijos:
            if _clave(h) == "image":
                return j, _valor(h.group("resto"))
        if any(_clave(h) == "<<" for _, h in hijos):
            raise NoEditable(f"el servicio «{servicio}» toma su "
                             "configuración de una plantilla YAML (<<).")
        return None
    return None


def _valor(resto):
    """(valor, comillas, lo que sigue) de lo que va tras `image:`.

    Lo que sigue es el comentario con los espacios que lo separaban.
    """
    resto = resto.strip()
    if resto[:1] in "\"'":
        cierre = resto.find(resto[0], 1)
        if cierre < 0:
            raise NoEditable("la línea image: tiene unas comillas sin cerrar.")
        return resto[1:cierre], resto[0], resto[cierre + 1:]
    valor, marca, comentario = resto.partition(" #")
    hueco = valor[len(valor.rstrip()):]
    return valor.strip(), "", (hueco + marca + comentario if marca else "")


def cambiar_imagen(texto, servicio, imagen):
    """El texto con la imagen del servicio cambiada. Lanza NoEditable."""
    encontrada = buscar_imagen(texto, servicio)
    if encontrada is None:
        raise NoEditable(f"el servicio «{servicio}» no tiene una línea image:.")
    numero, (valor, comillas, comentario) = encontrada
    _comprobar_valor(valor)
    lineas = texto.splitlines(keepends=True)
    linea = lineas[numero]
    fin = linea[len(linea.rstrip("\r\n")):]
    m = _LINEA.match(linea.rstrip("\r\n"))
    separacion = m.group("resto")[:len(m.group("resto"))
                                  - len(m.group("resto").lstrip())] or " "
    nueva = (m.group("sangria") + m.group("clave") + ":" + separacion
             + comillas + imagen + comillas + comentario)
    lineas[numero] = nueva + fin
    return "".join(lineas)


def _comprobar_valor(valor):
    if not valor or valor in ("|", ">") or valor[0] in "|>":
        raise NoEditable("la imagen no está escrita en la misma línea que "
                         "image:.")
    if "$" in valor:
        raise NoEditable("la imagen usa una variable (" + valor + "). Cambie "
                         "su valor en el archivo .env del proyecto o en el "
                         "entorno.")
    if valor[0] in "*&!":
        raise NoEditable("la imagen es una referencia YAML.")


def archivo_editable(textos, servicio):
    """De los archivos del proyecto, el que define la imagen del servicio.

    `textos` es una lista de (ruta, texto) en el orden de -f: el último que
    la define es el que manda. Devuelve la ruta; lanza NoEditable.
    """
    for ruta, texto in reversed(textos):
        try:
            encontrada = buscar_imagen(texto, servicio)
        except NoEditable as e:
            raise NoEditable(f"{posixpath.basename(ruta)}: {e}") from None
        if encontrada is not None:
            try:
                _comprobar_valor(encontrada[1][0])
            except NoEditable as e:
                raise NoEditable(f"{posixpath.basename(ruta)}: {e}") from None
            return ruta
    raise NoEditable(f"ningún archivo del proyecto tiene una línea image: "
                     f"para el servicio «{servicio}».")


# --- Recrear un contenedor de docker run -------------------------------------------------

class NoRecreable(Exception):
    """El contenedor no se puede recrear sin perder algo importante."""


def _segundos(nanos):
    return f"{nanos / 1e9:g}s"


def _puerto(contenedor_puerto, enlace):
    ip = enlace.get("HostIp") or ""
    host = enlace.get("HostPort") or ""
    if ip in ("0.0.0.0", "::"):
        ip = ""
    if ":" in ip:
        ip = f"[{ip}]"
    partes = [p for p in (ip, host) if p]
    if not host and ip:
        partes.append("")
    return ":".join(partes + [contenedor_puerto])


def _red_args(red, nombre, id_corto, para_conectar):
    args = []
    ipam = red.get("IPAMConfig") or {}
    if ipam.get("IPv4Address"):
        args += ["--ip", ipam["IPv4Address"]]
    if ipam.get("IPv6Address"):
        args += ["--ip6", ipam["IPv6Address"]]
    for alias in red.get("Aliases") or []:
        # Docker añade solo el nombre y el ID corto del contenedor.
        if alias not in (nombre, id_corto):
            args += ["--alias" if para_conectar else "--network-alias", alias]
    return args


def argumentos_crear(contenedor, imagen_vieja, imagen_nueva):
    """El `docker create` que hace otro contenedor igual con `imagen_nueva`.

    `imagen_vieja` es el inspect de la imagen que usa ahora: lo que el
    contenedor tiene igual que ella (variables, comando, etiquetas...) vino
    de la imagen y no se repite, así la imagen nueva pone sus propios
    valores.

    Devuelve (argumentos de create, lista de argumentos de `network
    connect`, avisos). Lanza NoRecreable.
    """
    config = contenedor.get("Config") or {}
    host = contenedor.get("HostConfig") or {}
    base = (imagen_vieja or {}).get("Config") or {}
    nombre = nombre_contenedor(contenedor)
    id_corto = contenedor.get("Id", "")[:12]
    args, avisos = ["--name", nombre], []

    if host.get("AutoRemove"):
        raise NoRecreable("El contenedor se creó con --rm: al detenerlo, "
                          "Docker lo borra, así que no se puede recrear de "
                          "forma segura.")

    # --- Config
    if config.get("Hostname") and config["Hostname"] != id_corto \
            and not host.get("NetworkMode", "").startswith("container:"):
        args += ["--hostname", config["Hostname"]]
    if config.get("Domainname"):
        args += ["--domainname", config["Domainname"]]
    if config.get("User") and config["User"] != base.get("User", ""):
        args += ["--user", config["User"]]
    if config.get("WorkingDir") and \
            config["WorkingDir"] != base.get("WorkingDir", ""):
        args += ["--workdir", config["WorkingDir"]]
    entorno_base = set(base.get("Env") or [])
    for variable in config.get("Env") or []:
        if variable not in entorno_base:
            args += ["--env", variable]
    etiquetas_base = base.get("Labels") or {}
    for clave, valor in sorted((config.get("Labels") or {}).items()):
        if etiquetas_base.get(clave) != valor:
            args += ["--label", f"{clave}={valor}"]
    for puerto in sorted(config.get("ExposedPorts") or {}):
        if puerto not in (base.get("ExposedPorts") or {}):
            args += ["--expose", puerto]
    if config.get("Tty"):
        args.append("--tty")
    if config.get("OpenStdin"):
        args.append("--interactive")
    if config.get("StopSignal") and \
            config["StopSignal"] != base.get("StopSignal"):
        args += ["--stop-signal", config["StopSignal"]]
    if config.get("StopTimeout") is not None:
        args += ["--stop-timeout", str(config["StopTimeout"])]
    args += _salud(config.get("Healthcheck"), base.get("Healthcheck"), avisos)

    # --- Almacenamiento: primero lo de -v, después lo de --mount y los
    # volúmenes anónimos, que se montan por su nombre para no perderlos.
    destinos = set()
    for bind in host.get("Binds") or []:
        args += ["--volume", bind]
        partes = bind.split(":")
        if len(partes) >= 2:
            destinos.add(partes[1])
    for montaje in contenedor.get("Mounts") or []:
        destino = montaje.get("Destination", "")
        if destino in destinos:
            continue
        solo_lectura = "" if montaje.get("RW", True) else ":ro"
        if montaje.get("Type") == "volume":
            args += ["--volume",
                     f"{montaje.get('Name')}:{destino}{solo_lectura}"]
        elif montaje.get("Type") == "bind":
            args += ["--volume",
                     f"{montaje.get('Source')}:{destino}{solo_lectura}"]
        elif montaje.get("Type") != "tmpfs":
            avisos.append(f"El montaje de tipo {montaje.get('Type')} en "
                          f"{destino} no se conserva.")
    for destino, opciones in sorted((host.get("Tmpfs") or {}).items()):
        args += ["--tmpfs", f"{destino}:{opciones}" if opciones else destino]
    for origen_vol in host.get("VolumesFrom") or []:
        args += ["--volumes-from", origen_vol]

    # --- Puertos
    for puerto, enlaces in sorted((host.get("PortBindings") or {}).items()):
        for enlace in enlaces or [{}]:
            args += ["--publish", _puerto(puerto, enlace)]
    if host.get("PublishAllPorts"):
        args.append("--publish-all")

    # --- Redes: la primera va en create; las demás se conectan después.
    modo = host.get("NetworkMode") or "default"
    redes = (contenedor.get("NetworkSettings") or {}).get("Networks") or {}
    conexiones = []
    if modo in ("host", "none") or modo.startswith("container:"):
        args += ["--network", modo]
    else:
        principal = modo if modo != "default" else "bridge"
        if principal != "bridge" or len(redes) > 1:
            args += ["--network", principal]
        if principal in redes:
            args += _red_args(redes[principal], nombre, id_corto, False)
        for nombre_red, red in sorted(redes.items()):
            if nombre_red != principal:
                conexiones.append(_red_args(red, nombre, id_corto, True)
                                  + [nombre_red, nombre])
    for servidor in host.get("Dns") or []:
        args += ["--dns", servidor]
    for dominio in host.get("DnsSearch") or []:
        args += ["--dns-search", dominio]
    for opcion in host.get("DnsOptions") or []:
        args += ["--dns-option", opcion]
    for entrada in host.get("ExtraHosts") or []:
        args += ["--add-host", entrada]
    if host.get("Links"):
        avisos.append("Los enlaces antiguos (--link) no se conservan; use "
                      "una red propia.")

    # --- Reinicio, seguridad y recursos
    reinicio = host.get("RestartPolicy") or {}
    if reinicio.get("Name") not in (None, "", "no"):
        politica = reinicio["Name"]
        if politica == "on-failure" and reinicio.get("MaximumRetryCount"):
            politica += f":{reinicio['MaximumRetryCount']}"
        args += ["--restart", politica]
    if host.get("Privileged"):
        args.append("--privileged")
    for cap in host.get("CapAdd") or []:
        args += ["--cap-add", cap]
    for cap in host.get("CapDrop") or []:
        args += ["--cap-drop", cap]
    for opcion in host.get("SecurityOpt") or []:
        args += ["--security-opt", opcion]
    for dispositivo in host.get("Devices") or []:
        args += ["--device", ":".join(
            [dispositivo.get("PathOnHost", ""),
             dispositivo.get("PathInContainer", ""),
             dispositivo.get("CgroupPermissions", "") or "rwm"])]
    if host.get("DeviceRequests"):
        avisos.append("El acceso a GPU (--gpus) no se conserva.")
    for grupo in host.get("GroupAdd") or []:
        args += ["--group-add", grupo]
    for clave, valor in sorted((host.get("Sysctls") or {}).items()):
        args += ["--sysctl", f"{clave}={valor}"]
    for limite in host.get("Ulimits") or []:
        args += ["--ulimit", f"{limite['Name']}={limite['Soft']}:"
                             f"{limite['Hard']}"]
    for opcion, clave in (("--pid", "PidMode"), ("--uts", "UTSMode"),
                          ("--userns", "UsernsMode"),
                          ("--cgroup-parent", "CgroupParent")):
        if host.get(clave):
            args += [opcion, host[clave]]
    ipc = host.get("IpcMode") or ""
    if ipc == "host" or ipc.startswith("container:"):
        args += ["--ipc", ipc]
    if host.get("Init"):
        args.append("--init")
    if host.get("ReadonlyRootfs"):
        args.append("--read-only")
    if host.get("OomKillDisable"):
        args.append("--oom-kill-disable")
    if host.get("Runtime") and host["Runtime"] != "runc":
        args += ["--runtime", host["Runtime"]]
    for opcion, clave in (("--memory", "Memory"),
                          ("--memory-reservation", "MemoryReservation"),
                          ("--cpu-shares", "CpuShares"),
                          ("--cpu-period", "CpuPeriod"),
                          ("--cpu-quota", "CpuQuota")):
        if host.get(clave):
            args += [opcion, str(host[clave])]
    if host.get("MemorySwap") and host.get("Memory"):
        args += ["--memory-swap", str(host["MemorySwap"])]
    if host.get("NanoCpus"):
        args += ["--cpus", f"{host['NanoCpus'] / 1e9:g}"]
    if host.get("CpusetCpus"):
        args += ["--cpuset-cpus", host["CpusetCpus"]]
    if host.get("PidsLimit") and host["PidsLimit"] > 0:
        args += ["--pids-limit", str(host["PidsLimit"])]
    if host.get("ShmSize") and host["ShmSize"] != 64 * 1024 * 1024:
        args += ["--shm-size", str(host["ShmSize"])]
    registro = host.get("LogConfig") or {}
    if registro.get("Type"):
        args += ["--log-driver", registro["Type"]]
        for clave, valor in sorted((registro.get("Config") or {}).items()):
            args += ["--log-opt", f"{clave}={valor}"]

    # --- Imagen, entrypoint y comando. Si se cambió el entrypoint, Docker
    # olvida el comando de la imagen, así que entonces se pasa siempre.
    entrypoint = config.get("Entrypoint") or []
    comando = config.get("Cmd") or []
    propio_entrypoint = entrypoint != (base.get("Entrypoint") or [])
    if propio_entrypoint:
        args += ["--entrypoint", entrypoint[0] if entrypoint else ""]
        comando = entrypoint[1:] + comando
    elif comando == (base.get("Cmd") or []):
        comando = []
    return args + [imagen_nueva] + comando, conexiones, avisos


def _salud(propia, de_imagen, avisos):
    if not propia or propia == de_imagen:
        return []
    prueba = propia.get("Test") or []
    if prueba[:1] == ["NONE"]:
        return ["--no-healthcheck"]
    if prueba[:1] == ["CMD-SHELL"] and len(prueba) == 2:
        args = ["--health-cmd", prueba[1]]
    elif prueba[:1] == ["CMD"]:
        args = ["--health-cmd", shlex.join(prueba[1:])]
    else:
        avisos.append("La comprobación de salud propia del contenedor no se "
                      "conserva.")
        return []
    for opcion, clave in (("--health-interval", "Interval"),
                          ("--health-timeout", "Timeout"),
                          ("--health-start-period", "StartPeriod")):
        if propia.get(clave):
            args += [opcion, _segundos(propia[clave])]
    if propia.get("Retries"):
        args += ["--health-retries", str(propia["Retries"])]
    return args


def nombre_anterior(nombre):
    return f"{nombre}-anterior-{int(time.time())}"


def cmd_recrear(motor, nombre, crear, conexiones, arrancar):
    """Cambia el contenedor por uno nuevo, volviendo atrás si algo falla.

    Se detiene y se renombra el actual; se crea el nuevo con el nombre
    original y, si estaba en marcha, se arranca y se comprueba que siga en
    marcha unos segundos después. Solo entonces se borra el anterior (sin
    -v: sus volúmenes los usa el nuevo). Si algo falla, se borra el nuevo y
    el anterior recupera su nombre y su estado.
    """
    d, n = q(motor.binario), q(nombre)
    v = q(nombre_anterior(nombre))
    volver = f"{d} start {n} >/dev/null" if arrancar else "true"
    lineas = [
        "restaurar() {",
        '  echo "Restaurando el contenedor anterior..."',
        f"  {d} rm -f {n} >/dev/null 2>&1",
        f"  if {d} rename {v} {n} && {volver}; then",
        '    echo "El contenedor anterior quedó como estaba."',
        f"    exit {REC_RESTAURADO}",
        "  fi",
        f'  echo "No se pudo restaurar: el contenedor anterior se llama "{v}',
        f"  exit {REC_SIN_RESTAURAR}",
        "}",
        f'echo "Deteniendo el contenedor "{n}"..."',
        f"{d} stop {n} >/dev/null || exit {REC_SIN_DETENER}",
        f"{d} rename {n} {v} || {{ {volver}; exit {REC_SIN_DETENER}; }}",
        'echo "Creando el contenedor nuevo..."',
        f"{d} create {shlex.join(crear)} >/dev/null || restaurar",
    ]
    for conexion in conexiones:
        lineas.append(f"{d} network connect {shlex.join(conexion)} "
                      "|| restaurar")
    if arrancar:
        lineas += [
            f"{d} start {n} >/dev/null || restaurar",
            f'echo "Comprobando que siga en marcha ({ESPERA_ARRANQUE} s)..."',
            f"sleep {ESPERA_ARRANQUE}",
            f"estado=$({d} inspect -f "
            "'{{.State.Running}} {{.State.Restarting}}' " + n + ")",
            '[ "$estado" = "true false" ] || {',
            '  echo "El contenedor nuevo no se quedó en marcha. Últimas '
            'líneas de su registro:"',
            f"  {d} logs --tail 30 {n} 2>&1",
            "  restaurar",
            "}",
        ]
    lineas += [
        f"{d} rm {v} >/dev/null && echo \"Contenedor anterior eliminado.\"",
        "true",
    ]
    return "sh -c " + q("\n".join(lineas))


def cmd_descargar(motor, imagen):
    return q(motor.binario) + " pull " + q(imagen)


def cmd_construir(motor, imagen, dockerfile, contexto):
    return (q(motor.binario) + " build --pull -t " + q(imagen) + " -f "
            + q(dockerfile) + " " + q(contexto))


def huella(imagen):
    """Las capas y la configuración de una imagen inspeccionada.

    Con el almacén de containerd, construir dos veces lo mismo da dos IDs
    distintos (cambian los metadatos de procedencia), aunque la imagen sea
    idéntica. Si coinciden capas y configuración, no hay nada que actualizar.
    """
    return json.dumps([(imagen.get("RootFS") or {}).get("Layers"),
                       imagen.get("Config")], sort_keys=True)


def cmd_eliminar_imagen(motor, id_imagen):
    # Sin -f: si otro contenedor la usa, Docker se niega y lo dice.
    return q(motor.binario) + " image rm " + q(id_imagen)


def describir_imagen(imagen):
    """"nginx:1.26 (sha256:abc123…)" para mostrar la imagen anterior."""
    if not imagen:
        return ""
    corto = imagen.get("Id", "").replace("sha256:", "")[:12]
    etiquetas = ", ".join(imagen.get("RepoTags") or [])
    return f"{etiquetas} ({corto})" if etiquetas else corto
