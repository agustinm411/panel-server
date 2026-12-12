"""Servidor: información del sistema.

Qué se ejecuta y cómo se lee sale de `logica.servidor`. Es una consulta
corta y sin root, así que va en la misma petición, sin tarea en segundo
plano.
"""

from fastapi import APIRouter, Request

from logica import servidor as logica
from web.dependencias import ErrorApi, conexion

router = APIRouter(prefix="/api/servidor")


@router.get("/info")
def info(request: Request):
    abierta = conexion(request)
    resultado = abierta.correr(logica.COMANDO, timeout=logica.TIMEOUT)
    if not resultado.stdout.strip():
        raise ErrorApi(502, "El servidor no devolvió información del "
                       "sistema." + (" " + resultado.message
                                     if resultado.message else ""))
    contenedor = abierta.contenedor()
    return {
        "aviso": (logica.aviso_contenedor(contenedor.nombre)
                  if contenedor else None),
        "secciones": logica.secciones(logica.interpretar(resultado.stdout)),
    }
