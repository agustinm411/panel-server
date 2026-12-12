"""Imágenes oficiales de Docker y sus versiones, desde las fuentes oficiales.

Se consulta desde este equipo, no desde el servidor: así no hace falta que
el servidor tenga curl ni salida a estas direcciones.

La lista de imágenes oficiales sale del repositorio donde Docker las define,
docker-library/official-images: su carpeta library/ tiene un archivo por
cada imagen oficial mantenida. La API de Docker Hub también lista las
oficiales, pero sin iniciar sesión no deja pasar de las primeras 100, y
además incluye las retiradas.

Las versiones (etiquetas) de una imagen sí salen de Docker Hub. Sin sesión
solo se puede leer la primera página, que son las 100 etiquetas más
recientes: para elegir una versión es lo que interesa.

Todo queda guardado en memoria durante la sesión: cada cosa se pide una
sola vez. Los digests de una etiqueta son la excepción: sirven para saber si
salió una versión nueva, así que se guardan solo unos minutos. Las funciones bloquean: se llaman desde las peticiones del
servidor web, que corren cada una en su hilo.
"""

import json
import re
import threading
import time
import urllib.parse
import urllib.request

URL_OFICIALES = ("https://api.github.com/repos/docker-library/"
                 "official-images/contents/library")
URL_ETIQUETAS = ("https://hub.docker.com/v2/repositories/{repositorio}/tags"
                 "?page_size=100")
URL_ETIQUETA = ("https://hub.docker.com/v2/repositories/{repositorio}/tags/"
                "{etiqueta}")
TIMEOUT = 15
AGENTE = "cliente-ssh"

# Etiquetas que no son versiones: firmas y metadatos que algunos
# repositorios publican junto a las imágenes.
_RUIDO = re.compile(r"^sha256-|\.(sig|att|sbom)$|-metadata$")

_cache_oficiales = None
_cache_etiquetas = {}
_cache_digests = {}
# Lo que dura un digest guardado: comprobar dos veces seguidas no vuelve a
# preguntar, pero una versión publicada hace un rato sí se ve.
DURACION_DIGESTS = 5 * 60
# Las etiquetas cambian poco, pero sin vencimiento una versión publicada
# después de arrancar no aparecería nunca.
DURACION_ETIQUETAS = 60 * 60
_candado = threading.Lock()


def _leer_json(url):
    peticion = urllib.request.Request(
        url, headers={"User-Agent": AGENTE, "Accept": "application/json"})
    with urllib.request.urlopen(peticion, timeout=TIMEOUT) as respuesta:
        return json.load(respuesta)


def imagenes_oficiales():
    """Los nombres de las imágenes oficiales, en orden alfabético.

    Lanza una excepción (URLError, HTTPError, ValueError...) si no se pudo
    consultar; quien llama decide qué hacer sin la lista.
    """
    global _cache_oficiales
    with _candado:
        if _cache_oficiales is not None:
            return list(_cache_oficiales)

    entradas = _leer_json(URL_OFICIALES)
    nombres = sorted(e["name"] for e in entradas
                     if e.get("type") == "file"
                     and not e["name"].startswith("."))

    with _candado:
        _cache_oficiales = nombres
    return list(nombres)


def repositorio_hub(nombre):
    """El repositorio de Docker Hub de una imagen, o None si es de otro registro.

    "nginx" es "library/nginx"; "usuario/app" queda igual; "ghcr.io/org/app"
    o "registro:5000/app" no están en Docker Hub.
    """
    partes = nombre.split("/")
    if len(partes) > 1 and ("." in partes[0] or ":" in partes[0]
                            or partes[0] == "localhost"):
        if partes[0] not in ("docker.io", "index.docker.io"):
            return None
        partes = partes[1:]
    if len(partes) == 1:
        return "library/" + partes[0]
    if len(partes) == 2:
        return "/".join(partes)
    return None


def etiquetas(nombre):
    """Las etiquetas más recientes de una imagen de Docker Hub.

    Lista vacía si la imagen no es de Docker Hub. Lanza una excepción si no
    se pudo consultar.
    """
    repositorio = repositorio_hub(nombre)
    if repositorio is None:
        return []
    with _candado:
        guardado = _cache_etiquetas.get(repositorio)
        if guardado and time.monotonic() - guardado[0] < DURACION_ETIQUETAS:
            return list(guardado[1])

    datos = _leer_json(URL_ETIQUETAS.format(
        repositorio=urllib.parse.quote(repositorio)))
    lista = [r["name"] for r in datos.get("results", [])
             if not _RUIDO.search(r["name"])]
    # "latest" primero: es la que se propone si no se elige otra.
    if "latest" in lista:
        lista.remove("latest")
        lista.insert(0, "latest")

    with _candado:
        _cache_etiquetas[repositorio] = (time.monotonic(), lista)
    return list(lista)


def digests(nombre, etiqueta):
    """Los digests que Docker Hub tiene ahora para `nombre:etiqueta`.

    Una imagen para varias arquitecturas tiene el digest de su índice y uno
    por arquitectura; se devuelven todos, porque el servidor puede haber
    guardado cualquiera de ellos. Lanza HTTPError (404 si la etiqueta no
    existe o la imagen es privada) u otra excepción si no se pudo consultar.
    """
    repositorio = repositorio_hub(nombre)
    if repositorio is None:
        raise ValueError(f"{nombre} no es una imagen de Docker Hub")
    clave = (repositorio, etiqueta)
    with _candado:
        guardado = _cache_digests.get(clave)
        if guardado and time.monotonic() - guardado[0] < DURACION_DIGESTS:
            return set(guardado[1])

    datos = _leer_json(URL_ETIQUETA.format(
        repositorio=urllib.parse.quote(repositorio),
        etiqueta=urllib.parse.quote(etiqueta, safe="")))
    encontrados = {d for d in [datos.get("digest")]
                   + [i.get("digest") for i in datos.get("images") or []]
                   if d}

    with _candado:
        ahora = time.monotonic()
        for vieja in [c for c, (cuando, _) in _cache_digests.items()
                      if ahora - cuando >= DURACION_DIGESTS]:
            del _cache_digests[vieja]
        _cache_digests[clave] = (ahora, encontrados)
    return set(encontrados)


def partir_imagen(texto):
    """("nginx", "1.27") para "nginx:1.27"; la etiqueta vacía si no hay.

    El ":" de un puerto de registro ("registro:5000/app") no es una
    etiqueta: la etiqueta va después de la última "/".
    """
    texto = texto.strip()
    if "@" in texto:
        # Imagen fijada por digest: se deja entera como nombre.
        return texto, ""
    ultima = texto.rsplit("/", 1)[-1]
    if ":" in ultima:
        nombre, _, etiqueta = texto.rpartition(":")
        return nombre, etiqueta
    return texto, ""
