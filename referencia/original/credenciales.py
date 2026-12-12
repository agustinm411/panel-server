"""Credenciales guardadas, para no volver a escribirlas en cada conexión.

El archivo vive en el perfil del usuario de Windows y no junto al programa,
de modo que queda por cuenta, sobrevive a mover la aplicación de carpeta y no
se va con ella si algún día se comprime para pasarla a otro lado.

De todo lo que se guarda, la contraseña es el único campo secreto, y va
cifrada con DPAPI, el servicio de protección de datos de Windows. La clave la
deriva el sistema de la cuenta con la que se inició sesión, así que el archivo
no sirve para otro usuario del equipo ni copiado a otra máquina. Lo que DPAPI
no impide es que algo que ya corra bajo esa misma cuenta lo descifre igual:
es la misma garantía que dan los navegadores con sus contraseñas guardadas.

Donde no hay DPAPI, los perfiles siguen funcionando sin contraseña. Nunca se
escribe una contraseña en claro como respaldo.
"""

import base64
import ctypes
import json
import os
from ctypes import wintypes

VERSION = 1
PUERTO_POR_DEFECTO = 22
CARPETA = "cliente-ssh"
ARCHIVO = "credenciales.json"

# Sin interfaz: DPAPI puede pedir confirmación al usuario y aquí no hay nadie
# esperando ese diálogo.
CRYPTPROTECT_UI_FORBIDDEN = 0x1

# Etiqueta que Windows guarda junto al blob; sirve para reconocerlo, no para
# protegerlo.
DESCRIPCION = "Credenciales de cliente-ssh"


class _Blob(ctypes.Structure):
    """DATA_BLOB: el par (longitud, puntero) con el que habla DPAPI."""

    _fields_ = [("cbData", wintypes.DWORD),
                ("pbData", ctypes.POINTER(ctypes.c_char))]


def _cargar_api():
    """Las dos DLL de Windows, o None donde no existan."""
    try:
        crypt32 = ctypes.windll.crypt32
        kernel32 = ctypes.windll.kernel32
    except (AttributeError, OSError):
        return None, None

    puntero_blob = ctypes.POINTER(_Blob)
    for funcion in (crypt32.CryptProtectData, crypt32.CryptUnprotectData):
        funcion.argtypes = [puntero_blob, wintypes.LPCWSTR, puntero_blob,
                            ctypes.c_void_p, ctypes.c_void_p, wintypes.DWORD,
                            puntero_blob]
        funcion.restype = wintypes.BOOL

    kernel32.LocalFree.argtypes = [ctypes.c_void_p]
    kernel32.LocalFree.restype = ctypes.c_void_p
    return crypt32, kernel32


_crypt32, _kernel32 = _cargar_api()


def disponible():
    """True si este sistema puede cifrar y descifrar contraseñas."""
    return _crypt32 is not None


def _entrada(datos):
    return _Blob(len(datos), ctypes.cast(ctypes.c_char_p(datos),
                                         ctypes.POINTER(ctypes.c_char)))


def _leer(blob):
    """Copia lo que devolvió DPAPI y libera su memoria."""
    datos = ctypes.string_at(blob.pbData, blob.cbData)
    _kernel32.LocalFree(blob.pbData)
    return datos


def proteger(texto):
    """Cifra una contraseña. Devuelve el blob de DPAPI."""
    salida = _Blob()
    if not _crypt32.CryptProtectData(
            ctypes.byref(_entrada(texto.encode("utf-8"))), DESCRIPCION,
            None, None, None, CRYPTPROTECT_UI_FORBIDDEN,
            ctypes.byref(salida)):
        raise OSError("Windows no pudo cifrar la contraseña")
    return _leer(salida)


def desproteger(datos):
    """Descifra un blob de DPAPI. Falla si viene de otra cuenta o está roto."""
    salida = _Blob()
    if not _crypt32.CryptUnprotectData(
            ctypes.byref(_entrada(datos)), None, None, None, None,
            CRYPTPROTECT_UI_FORBIDDEN, ctypes.byref(salida)):
        raise OSError("Windows no pudo descifrar la contraseña guardada")
    return _leer(salida).decode("utf-8")


# --- Ubicación del archivo -----------------------------------------------

def carpeta():
    base = os.environ.get("APPDATA") or os.path.expanduser("~")
    return os.path.join(base, CARPETA)


def ruta():
    return os.path.join(carpeta(), ARCHIVO)


# --- Identidad de un perfil ----------------------------------------------

def nombre(perfil):
    """Etiqueta del perfil, que también es su identidad.

    Guardar dos veces la misma combinación de usuario, servidor y puerto
    actualiza la entrada en vez de duplicarla, así que no hace falta pedirle
    un nombre al usuario ni abrir un diálogo para eso.
    """
    usuario = perfil.get("usuario", "")
    servidor = perfil.get("servidor", "")
    puerto = perfil.get("puerto", PUERTO_POR_DEFECTO)
    if puerto == PUERTO_POR_DEFECTO:
        return f"{usuario}@{servidor}"
    return f"{usuario}@{servidor}:{puerto}"


def agregar(perfiles, perfil):
    """Deja el perfil en la lista, reemplazando el que tuviera igual nombre."""
    etiqueta = nombre(perfil)
    restantes = [p for p in perfiles if nombre(p) != etiqueta]
    return sorted(restantes + [perfil], key=nombre)


# --- Lectura y escritura --------------------------------------------------

def cargar():
    """Los perfiles guardados. Lista vacía si no hay archivo o está dañado."""
    try:
        with open(ruta(), encoding="utf-8") as archivo:
            datos = json.load(archivo)
    except (OSError, ValueError):
        return []

    if not isinstance(datos, dict):
        return []

    perfiles = [_de_disco(p) for p in datos.get("perfiles", [])
                if isinstance(p, dict)]
    return sorted(perfiles, key=nombre)


def guardar(perfiles):
    """Reescribe el archivo entero, cifrando las contraseñas."""
    datos = {"version": VERSION,
             "perfiles": [_a_disco(p) for p in perfiles]}

    os.makedirs(carpeta(), exist_ok=True)

    # Se escribe aparte y se reemplaza de una sola vez: si algo falla a mitad
    # de camino, el archivo anterior queda intacto en vez de quedar truncado.
    temporal = ruta() + ".tmp"
    with open(temporal, "w", encoding="utf-8") as archivo:
        json.dump(datos, archivo, ensure_ascii=False, indent=2)
    os.replace(temporal, ruta())


def _a_disco(perfil):
    """Pasa un perfil a la forma que se escribe: con la contraseña cifrada."""
    guardado = {
        "servidor": perfil.get("servidor", ""),
        "puerto": _puerto(perfil.get("puerto")),
        "usuario": perfil.get("usuario", ""),
        "autenticacion": perfil.get("autenticacion", "password"),
        "llave": perfil.get("llave", ""),
        "secreto": "",
    }

    contrasena = perfil.get("password", "")
    if contrasena and disponible():
        guardado["secreto"] = base64.b64encode(
            proteger(contrasena)).decode("ascii")
    return guardado


def _de_disco(guardado):
    """Pasa un perfil leído a la forma que usa la web."""
    perfil = {
        "servidor": str(guardado.get("servidor", "")),
        "puerto": _puerto(guardado.get("puerto")),
        "usuario": str(guardado.get("usuario", "")),
        "autenticacion": guardado.get("autenticacion", "password"),
        "llave": str(guardado.get("llave", "")),
        "password": "",
        "ilegible": False,
    }

    secreto = guardado.get("secreto") or ""
    if secreto:
        try:
            perfil["password"] = desproteger(base64.b64decode(secreto))
        except Exception:
            # El blob viene de otra cuenta de Windows, de otra máquina, o está
            # alterado. El resto del perfil sigue sirviendo: lo único que hay
            # que volver a escribir es la contraseña.
            perfil["ilegible"] = True

    return perfil


def _puerto(valor):
    try:
        return int(valor)
    except (TypeError, ValueError):
        return PUERTO_POR_DEFECTO
