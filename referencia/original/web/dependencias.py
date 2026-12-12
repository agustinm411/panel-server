"""Lo que cada ruta de la API necesita antes de hacer su trabajo.

Quién es el que pregunta (la sesión), si la petición viene de esta misma
máquina, y la conexión SSH de la sesión. Los fallos salen como `ErrorApi`,
que `app` convierte en una respuesta JSON con un mensaje para mostrar y un
código para que la página decida qué hacer.
"""

import hmac

from fastapi import Request

import command
from web import cuentas

NOMBRE_COOKIE_LOCAL = "sid"
# El prefijo __Host- obliga al navegador a exigir HTTPS, ruta "/" y ningún
# dominio para esta cookie: otra página del mismo dominio no puede pisarla.
NOMBRE_COOKIE_RED = "__Host-sid"

LOOPBACK = {"127.0.0.1", "::1"}


class ErrorApi(Exception):
    def __init__(self, estado, mensaje, codigo="error", **extra):
        super().__init__(mensaje)
        self.estado = estado
        self.mensaje = mensaje
        self.codigo = codigo
        self.extra = extra


def nombre_cookie(request: Request):
    return NOMBRE_COOKIE_RED if request.app.state.red else NOMBRE_COOKIE_LOCAL


def es_local(request: Request):
    """True si el navegador corre en la misma máquina que el servidor.

    Solo desde aquí se usan las credenciales guardadas: el archivo es de la
    cuenta de Windows que corre el servidor, y quien entra desde otro equipo
    no necesariamente es su dueño.
    """
    return request.client is not None and request.client.host in LOOPBACK


def sesion(request: Request):
    """La sesión del que pregunta. Exige el token CSRF si cambia algo."""
    # Las rutas piden la sesión y después la conexión, que la vuelve a
    # pedir: la segunda vez ya está comprobada.
    actual = getattr(request.state, "sesion", None)
    if actual is not None:
        return actual
    sesiones = request.app.state.sesiones
    actual = sesiones.obtener(request.cookies.get(nombre_cookie(request)))
    if actual is None:
        raise ErrorApi(401, "La sesión no existe o venció. Vuelva a entrar.",
                       "sin_sesion")

    # Una cuenta borrada desde la consola deja de valer en el acto.
    if not cuentas.existe(actual.usuario):
        sesiones.cerrar_de(actual.usuario)
        raise ErrorApi(401, "La cuenta ya no existe.", "sin_sesion")

    if request.method not in ("GET", "HEAD"):
        recibido = request.headers.get("x-csrf-token", "")
        if not hmac.compare_digest(recibido.encode(), actual.csrf.encode()):
            raise ErrorApi(403, "Petición rechazada: falta el token de "
                           "seguridad. Recargue la página.", "csrf")
    request.state.sesion = actual
    return actual


def conexion(request: Request):
    """La conexión SSH de la sesión, viva."""
    actual = sesion(request)
    abierta = actual.conexion
    if abierta is None:
        raise ErrorApi(409, "No hay una sesión SSH activa", "sin_conexion")
    if not abierta.activa():
        abierta.olvidar_elevacion()
        raise ErrorApi(409, command.CONEXION_PERDIDA, "conexion_perdida")
    return abierta
