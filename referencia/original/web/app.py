"""La aplicación FastAPI: rutas de la API, archivos estáticos y protecciones.

Las protecciones que no dependen de cada ruta viven aquí:

- En modo local se rechaza toda petición cuyo Host no sea esta máquina. Sin
  eso, una página maliciosa podría hacer que un nombre de su dominio apunte a
  127.0.0.1 (DNS rebinding) y hablar con la API desde el navegador.
- Las cabeceras de seguridad: una política de contenido que solo admite
  scripts y estilos propios (un texto inyectado no puede ejecutar código),
  prohibición de mostrarse dentro de otra página, y que las respuestas de la
  API no queden en ninguna caché.
"""

import os

from fastapi import FastAPI, Request
from fastapi.exceptions import RequestValidationError
from fastapi.responses import JSONResponse
from fastapi.staticfiles import StaticFiles

import command
from web import cuentas
from web.dependencias import ErrorApi
from web.rutas import (archivos, bases_datos, compresion, conexion,
                       contenedores, correo, discos, programas, servidor,
                       sesion, tareas, usuarios)
from web.sesiones import NecesitaRoot, Sesiones
from web.tareas import TareaOcupada

ESTATICOS = os.path.join(os.path.dirname(__file__), "static")

HOSTS_LOCALES = {"localhost", "127.0.0.1", "[::1]"}

POLITICA_CONTENIDO = ("default-src 'self'; script-src 'self'; "
                      "style-src 'self'; img-src 'self' data:; "
                      "connect-src 'self'; object-src 'none'; "
                      "frame-ancestors 'none'; base-uri 'none'; "
                      "form-action 'self'")


def _host_sin_puerto(host):
    if host.startswith("["):
        return host.split("]")[0] + "]"
    return host.rsplit(":", 1)[0] if host.count(":") == 1 else host


def crear(red):
    app = FastAPI(title="Panel de Administración", docs_url=None,
                  redoc_url=None, openapi_url=None)
    app.state.red = red
    app.state.sesiones = Sesiones()
    app.state.freno = cuentas.Freno()

    @app.middleware("http")
    async def protecciones(request: Request, siguiente):
        if not red:
            host = _host_sin_puerto(request.headers.get("host", "")).lower()
            if host not in HOSTS_LOCALES:
                return JSONResponse({"error": "Host no permitido",
                                     "codigo": "host"}, status_code=400)

        respuesta = await siguiente(request)
        cabeceras = respuesta.headers
        cabeceras["Content-Security-Policy"] = POLITICA_CONTENIDO
        cabeceras["X-Content-Type-Options"] = "nosniff"
        cabeceras["X-Frame-Options"] = "DENY"
        cabeceras["Referrer-Policy"] = "no-referrer"
        cabeceras["Cross-Origin-Opener-Policy"] = "same-origin"
        if request.url.path.startswith("/api/"):
            cabeceras["Cache-Control"] = "no-store"
        else:
            # Las páginas y los scripts se revalidan siempre (con su ETag,
            # así que casi nunca se vuelven a bajar): sin esto el navegador
            # decide por su cuenta que siguen vigentes y, tras actualizar la
            # aplicación, mezcla scripts nuevos con viejos.
            cabeceras["Cache-Control"] = "no-cache"
        return respuesta

    @app.exception_handler(ErrorApi)
    async def error_api(request, error: ErrorApi):
        return JSONResponse({"error": error.mensaje, "codigo": error.codigo,
                             **error.extra}, status_code=error.estado)

    @app.exception_handler(NecesitaRoot)
    async def necesita_root(request, error):
        return JSONResponse({"error": "Hace falta elevar privilegios",
                             "codigo": "necesita_root"}, status_code=403)

    @app.exception_handler(TareaOcupada)
    async def tarea_ocupada(request, error: TareaOcupada):
        return JSONResponse({"error": str(error), "codigo": "ocupado",
                             "tarea": error.tarea.describir()},
                            status_code=409)

    @app.exception_handler(command.ConnectionLost)
    async def conexion_perdida(request, error):
        return JSONResponse({"error": command.CONEXION_PERDIDA,
                             "codigo": "conexion_perdida"}, status_code=409)

    @app.exception_handler(command.SSHSessionError)
    async def error_ssh(request, error):
        return JSONResponse({"error": str(error), "codigo": "ssh"},
                            status_code=502)

    @app.exception_handler(RequestValidationError)
    async def datos_invalidos(request, error):
        return JSONResponse({"error": "Los datos enviados no son válidos",
                             "codigo": "validacion"}, status_code=422)

    app.include_router(sesion.router)
    app.include_router(conexion.router)
    app.include_router(archivos.router)
    app.include_router(usuarios.router)
    app.include_router(programas.router)
    app.include_router(tareas.router)
    app.include_router(contenedores.router)
    app.include_router(bases_datos.router)
    app.include_router(compresion.router)
    app.include_router(correo.router)
    app.include_router(servidor.router)
    app.include_router(discos.router)

    # Lo último: todo lo que no es /api/ son las páginas.
    app.mount("/", StaticFiles(directory=ESTATICOS, html=True),
              name="estaticos")
    return app
