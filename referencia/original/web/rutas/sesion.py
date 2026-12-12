"""Entrar a la web, salir, y el estado de la sesión."""

from fastapi import APIRouter, Request, Response
from pydantic import BaseModel

import command
from web import cuentas
from web.dependencias import ErrorApi, es_local, nombre_cookie, sesion

router = APIRouter(prefix="/api")


class DatosEntrada(BaseModel):
    usuario: str
    clave: str


@router.post("/entrar")
def entrar(datos: DatosEntrada, request: Request, response: Response):
    freno = request.app.state.freno
    direccion = request.client.host if request.client else ""
    nombre = datos.usuario.strip()

    espera = freno.espera(direccion, nombre)
    if espera:
        raise ErrorApi(429, f"Demasiados intentos fallidos. Espere {espera} "
                       "segundos antes de volver a probar.", "freno",
                       espera=espera)

    if not cuentas.verificar(nombre, datos.clave):
        freno.fallo(direccion, nombre)
        raise ErrorApi(401, "Usuario o contraseña incorrectos",
                       "credenciales")
    freno.acierto(direccion, nombre)

    # Una sesión nueva en cada entrada: si alguien hubiera plantado un
    # identificador en el navegador, no sirve para nada.
    sesiones = request.app.state.sesiones
    sesiones.cerrar(request.cookies.get(nombre_cookie(request)))
    nueva = sesiones.crear(nombre)

    response.set_cookie(nombre_cookie(request), nueva.id, httponly=True,
                        secure=request.app.state.red, samesite="strict",
                        path="/")
    return {"usuario": nueva.usuario, "csrf": nueva.csrf}


@router.post("/salir")
def salir(request: Request, response: Response):
    actual = sesion(request)
    request.app.state.sesiones.cerrar(actual.id)
    response.delete_cookie(nombre_cookie(request), path="/",
                           secure=request.app.state.red, httponly=True,
                           samesite="strict")
    return {"ok": True}


def describir_conexion(abierta):
    if abierta is None:
        return None
    activa = abierta.activa()
    contenedor = abierta.contenedor() if activa else None
    return {
        "descripcion": abierta.descripcion,
        "activa": activa,
        "root": abierta.is_root and activa,
        "usuario_remoto": command.remote_username(abierta.ssh_client),
        "contenedor": contenedor.descripcion() if contenedor else None,
        # Docker dijo que el contenedor ya no está: hay que salir de él.
        "contenedor_perdido": bool(contenedor and contenedor.perdido),
        "mensaje": None if activa else command.CONEXION_PERDIDA,
    }


@router.get("/estado")
def estado(request: Request):
    actual = sesion(request)
    return {
        "usuario": actual.usuario,
        "csrf": actual.csrf,
        "local": es_local(request),
        "conexion": describir_conexion(actual.conexion),
    }
