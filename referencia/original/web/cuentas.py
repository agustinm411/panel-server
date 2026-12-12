"""Cuentas de acceso a la interfaz web.

Son independientes de las cuentas de los servidores: sirven para entrar a la
web, y recién después cada uno se conecta por SSH con sus propios datos.
Todas las cuentas pueden lo mismo. Se crean y se borran desde la consola de
la máquina que corre el servidor (`python -m web usuarios ...`), nunca desde
la web: quien no tiene acceso a esa máquina no puede darse de alta.

De cada contraseña se guarda solo un hash scrypt con su sal. scrypt es lento
a propósito y gasta memoria, así que probar contraseñas contra una copia
robada del archivo sale caro.
"""

import hashlib
import hmac
import json
import os
import re
import secrets
import threading
import time

from web import config

VERSION = 1

# Parámetros de scrypt: unos 16 MB y algunas decenas de milisegundos por
# intento, lo recomendado para contraseñas de acceso interactivo.
SCRYPT_N = 2 ** 14
SCRYPT_R = 8
SCRYPT_P = 1
LARGO_HASH = 32

LARGO_MINIMO = 10

NOMBRE_VALIDO = re.compile(r"^[A-Za-z0-9._-]{1,32}$")

_lock = threading.Lock()


class ErrorCuenta(Exception):
    """Algo que se le dice tal cual a quien administra las cuentas."""


def _hash(clave, sal):
    return hashlib.scrypt(clave.encode("utf-8"), salt=sal, n=SCRYPT_N,
                          r=SCRYPT_R, p=SCRYPT_P, dklen=LARGO_HASH)


# Se compara contra esto cuando el usuario no existe, para que la respuesta
# tarde lo mismo y no delate qué nombres son cuentas.
_SAL_FALSA = secrets.token_bytes(16)
_HASH_FALSO = _hash(secrets.token_urlsafe(16), _SAL_FALSA)


# --- Archivo --------------------------------------------------------------

# Lo último que se leyó del archivo, con la firma (identificador, fecha y
# tamaño) que tenía. Se consulta en cada petición, así que solo se vuelve a
# leer cuando el archivo cambió.
_leido = (None, {})


def cargar():
    """{nombre: {"sal": hex, "hash": hex}}. Vacío si no hay archivo."""
    global _leido
    ruta = config.ruta_usuarios()
    try:
        info = os.stat(ruta)
        firma = (info.st_ino, info.st_mtime_ns, info.st_size)
        if firma != _leido[0]:
            with open(ruta, encoding="utf-8") as archivo:
                datos = json.load(archivo)
            _leido = (firma, dict(datos.get("usuarios", {})))
    except FileNotFoundError:
        return {}
    except (OSError, ValueError) as e:
        # Un archivo dañado no puede tratarse como "no hay cuentas": eso
        # dejaría crear una nueva encima sin darse cuenta de lo que pasó.
        raise ErrorCuenta(f"No se pudo leer {ruta}: {e}")
    return dict(_leido[1])


def _guardar(usuarios):
    ruta = config.ruta_usuarios()
    temporal = ruta + ".tmp"
    with open(temporal, "w", encoding="utf-8") as archivo:
        json.dump({"version": VERSION, "usuarios": usuarios}, archivo,
                  ensure_ascii=False, indent=2)
    os.replace(temporal, ruta)


def hay_cuentas():
    return bool(cargar())


# --- Alta, baja y cambio de contraseña ------------------------------------

def validar_nombre(nombre):
    if not NOMBRE_VALIDO.match(nombre):
        raise ErrorCuenta("El nombre solo puede tener letras sin acentos, "
                          "números, punto, guion y guion bajo (hasta 32)")


def validar_clave(clave):
    if len(clave) < LARGO_MINIMO:
        raise ErrorCuenta(f"La contraseña debe tener al menos {LARGO_MINIMO} "
                          "caracteres")


def _registro(clave):
    sal = secrets.token_bytes(16)
    return {"sal": sal.hex(), "hash": _hash(clave, sal).hex()}


def agregar(nombre, clave):
    validar_nombre(nombre)
    validar_clave(clave)
    with _lock:
        usuarios = cargar()
        if nombre in usuarios:
            raise ErrorCuenta(f"Ya existe la cuenta '{nombre}'")
        usuarios[nombre] = _registro(clave)
        _guardar(usuarios)


def cambiar_clave(nombre, clave):
    validar_clave(clave)
    with _lock:
        usuarios = cargar()
        if nombre not in usuarios:
            raise ErrorCuenta(f"No existe la cuenta '{nombre}'")
        usuarios[nombre] = _registro(clave)
        _guardar(usuarios)


def quitar(nombre):
    with _lock:
        usuarios = cargar()
        if nombre not in usuarios:
            raise ErrorCuenta(f"No existe la cuenta '{nombre}'")
        del usuarios[nombre]
        _guardar(usuarios)


def nombres():
    return sorted(cargar())


# --- Verificación ---------------------------------------------------------

def verificar(nombre, clave):
    """True si la contraseña corresponde a la cuenta.

    Se lee el archivo en cada intento: una cuenta borrada o una contraseña
    cambiada desde la consola vale de inmediato, sin reiniciar el servidor.
    """
    registro = cargar().get(nombre)
    if registro is None:
        hmac.compare_digest(_hash(clave, _SAL_FALSA), _HASH_FALSO)
        return False
    calculado = _hash(clave, bytes.fromhex(registro["sal"]))
    return hmac.compare_digest(calculado, bytes.fromhex(registro["hash"]))


def existe(nombre):
    return nombre in cargar()


class Freno:
    """Frena los intentos de adivinar contraseñas.

    Se cuentan los fallos por dirección y por cuenta. A partir del quinto,
    cada nuevo fallo obliga a esperar el doble que el anterior (30 s, 1 min,
    2 min...), hasta una hora. Contar por cuenta frena a quien prueba desde
    muchas direcciones contra un mismo usuario; contar por dirección, a quien
    prueba muchos usuarios desde un mismo equipo. Un acierto limpia la cuenta
    de esa dirección y ese usuario.

    Vive en memoria: reiniciar el servidor lo pone a cero, cosa que solo
    puede hacer quien tiene acceso a la máquina.
    """

    TOLERADOS = 5
    ESPERA_INICIAL = 30
    ESPERA_MAXIMA = 60 * 60

    # Pasado este tamaño se olvidan los fallos de más de un día: sin eso,
    # probar nombres al azar haría crecer la lista sin fin.
    LIMITE = 1000
    OLVIDO = 24 * 60 * 60

    def __init__(self):
        self._fallos = {}       # clave -> (cantidad, bloqueado_hasta, último)
        self._lock = threading.Lock()

    def _claves(self, direccion, nombre):
        return (("ip", direccion), ("cuenta", nombre.lower()))

    def espera(self, direccion, nombre):
        """Segundos que faltan para poder intentar, o 0."""
        ahora = time.monotonic()
        with self._lock:
            hasta = max((self._fallos.get(c, (0, 0, 0))[1]
                         for c in self._claves(direccion, nombre)), default=0)
        return max(0, int(hasta - ahora + 0.999))

    def fallo(self, direccion, nombre):
        ahora = time.monotonic()
        with self._lock:
            if len(self._fallos) > self.LIMITE:
                self._olvidar(ahora)
            for clave in self._claves(direccion, nombre):
                cantidad = self._fallos.get(clave, (0,))[0]
                cantidad += 1
                hasta = 0
                if cantidad >= self.TOLERADOS:
                    # El exponente se acota para no calcular potencias
                    # enormes cuando alguien insiste durante días.
                    exponente = min(cantidad - self.TOLERADOS, 16)
                    espera = min(self.ESPERA_INICIAL * 2 ** exponente,
                                 self.ESPERA_MAXIMA)
                    hasta = ahora + espera
                self._fallos[clave] = (cantidad, hasta, ahora)

    def _olvidar(self, ahora):
        viejas = [c for c, (_, hasta, ultimo) in self._fallos.items()
                  if ahora - max(hasta, ultimo) > self.OLVIDO]
        for clave in viejas:
            del self._fallos[clave]

    def acierto(self, direccion, nombre):
        with self._lock:
            for clave in self._claves(direccion, nombre):
                self._fallos.pop(clave, None)
