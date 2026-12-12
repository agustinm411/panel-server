"""Seguimiento de las operaciones largas (ver `web.tareas`)."""

from fastapi import APIRouter, Request

from web.dependencias import ErrorApi, sesion

router = APIRouter(prefix="/api/tareas")


def buscar(request, identificador):
    tarea = sesion(request).tareas.obtener(identificador)
    if tarea is None:
        raise ErrorApi(404, "La operación ya no existe: terminó hace rato o "
                       "se cerró la sesión.", "sin_tarea")
    return tarea


@router.get("")
def ultima(request: Request, grupo: str):
    """La operación más reciente de un grupo, para retomarla al volver."""
    tarea = sesion(request).tareas.del_grupo(grupo)
    return {"tarea": tarea.describir() if tarea else None}


@router.get("/{identificador}")
def seguir(identificador: str, request: Request, desde: int = 0):
    """Estado de la tarea y las líneas de salida a partir de `desde`."""
    return buscar(request, identificador).describir(max(desde, 0))


@router.post("/{identificador}/cancelar")
def cancelar(identificador: str, request: Request):
    tarea = buscar(request, identificador)
    if not tarea.cancelable:
        raise ErrorApi(400, "Esta operación no se puede cancelar: el servidor "
                       "la termina igual.")
    tarea.cancelar()
    return {"ok": True}
