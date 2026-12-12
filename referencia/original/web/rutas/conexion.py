"""Credenciales guardadas, conexión SSH y elevación de privilegios.

Las credenciales guardadas solo se ofrecen a quien usa el navegador en esta
misma máquina (ver `dependencias.es_local`). Desde otro equipo hay que escribir la contraseña o
subir el archivo de la llave, que se usa en memoria y no se guarda.
"""

import socket

import paramiko
from fastapi import APIRouter, File, Form, Request, UploadFile
from pydantic import BaseModel

import command
import credenciales
from logica import conexion as logica
from web.dependencias import ErrorApi, conexion, es_local, sesion
from web.sesiones import Conexion

router = APIRouter(prefix="/api")

# Una llave privada ocupa unos pocos KB; más que esto no es una llave.
MAXIMO_LLAVE = 64 * 1024


def exigir_local(request):
    if not es_local(request):
        raise ErrorApi(403, "Las credenciales guardadas solo pueden usarse "
                       "desde el propio equipo que corre el servidor.",
                       "solo_local")


def buscar_perfil(nombre):
    for perfil in credenciales.cargar():
        if credenciales.nombre(perfil) == nombre:
            return perfil
    raise ErrorApi(404, f"No existen las credenciales '{nombre}'",
                   "sin_perfil")


# --- Credenciales guardadas -----------------------------------------------

@router.get("/perfiles")
def perfiles(request: Request):
    sesion(request)
    if not es_local(request):
        return {"disponibles": False, "perfiles": []}
    # La contraseña nunca sale del servidor: solo si hay una guardada.
    return {"disponibles": True, "perfiles": [
        {"nombre": credenciales.nombre(p), "servidor": p["servidor"],
         "puerto": p["puerto"], "usuario": p["usuario"],
         "autenticacion": p["autenticacion"], "llave": p["llave"],
         "con_clave": bool(p["password"]), "ilegible": p["ilegible"]}
        for p in credenciales.cargar()]}


@router.delete("/perfiles/{nombre}")
def eliminar_perfil(nombre: str, request: Request):
    sesion(request)
    exigir_local(request)
    perfiles = credenciales.cargar()
    restantes = [p for p in perfiles if credenciales.nombre(p) != nombre]
    if len(restantes) == len(perfiles):
        raise ErrorApi(404, f"No existen las credenciales '{nombre}'",
                       "sin_perfil")
    try:
        credenciales.guardar(restantes)
    except OSError as e:
        raise ErrorApi(500, f"No se pudieron eliminar las credenciales: {e}")
    return {"ok": True}


# --- Conexión -------------------------------------------------------------

def mensaje_fallo(error, servidor, puerto, con_llave):
    """El fallo de paramiko o del socket, dicho para el usuario."""
    if isinstance(error, paramiko.AuthenticationException):
        return ("El servidor no aceptó la llave para ese usuario" if con_llave
                else "Usuario o contraseña incorrectos")
    if isinstance(error, socket.gaierror):
        return f"No se encontró el servidor '{servidor}'"
    if isinstance(error, ConnectionRefusedError):
        return f"El servidor rechazó la conexión en el puerto {puerto}"
    if isinstance(error, (socket.timeout, TimeoutError)):
        return "El servidor no respondió a tiempo"
    if isinstance(error, paramiko.ssh_exception.NoValidConnectionsError):
        return f"No se pudo conectar a {servidor} en el puerto {puerto}"
    return f"No se pudo conectar: {error}"


@router.post("/conectar")
def conectar(request: Request,
             servidor: str = Form(""),
             puerto: int = Form(22),
             usuario: str = Form(""),
             autenticacion: str = Form("password"),
             password: str = Form(""),
             frase: str = Form(""),
             ruta_llave: str = Form(""),
             perfil: str = Form(""),
             recordar: bool = Form(False),
             llave: UploadFile | None = File(None)):
    actual = sesion(request)
    local = es_local(request)
    guardado = None

    if perfil:
        exigir_local(request)
        guardado = buscar_perfil(perfil)
    if (recordar or ruta_llave) and not local:
        exigir_local(request)

    servidor = servidor.strip()
    usuario = usuario.strip()
    if not servidor or not usuario:
        raise ErrorApi(400, "Servidor y usuario son obligatorios")
    if not 1 <= puerto <= 65535:
        raise ErrorApi(400, "El puerto debe estar entre 1 y 65535")

    argumentos = {}
    con_llave = autenticacion == "key"
    if con_llave:
        if llave is not None and llave.filename:
            contenido = llave.file.read(MAXIMO_LLAVE + 1)
            if len(contenido) > MAXIMO_LLAVE:
                raise ErrorApi(400, "El archivo es demasiado grande para ser "
                               "una llave SSH")
            try:
                argumentos["pkey"] = logica.leer_llave(
                    contenido.decode("utf-8", errors="replace"), frase)
            except logica.LlaveInvalida as e:
                raise ErrorApi(400, str(e))
        else:
            # Una ruta del disco de esta máquina: solo tiene sentido si quien
            # la pide está sentado frente a ella.
            ruta = ruta_llave.strip() or (guardado or {}).get("llave", "")
            if not ruta or not local:
                raise ErrorApi(400, "Seleccione el archivo de la llave SSH")
            argumentos["key_filename"] = ruta
            argumentos["passphrase"] = frase or None
    else:
        if not password and guardado is not None and guardado["password"]:
            password = guardado["password"]
        if not password:
            raise ErrorApi(400, "Contraseña requerida")
        argumentos["password"] = password

    try:
        cliente = logica.conectar(servidor, puerto, usuario, **argumentos)
    except Exception as e:                          # noqa: BLE001
        raise ErrorApi(502, mensaje_fallo(e, servidor, puerto, con_llave),
                       "conexion")

    descripcion = credenciales.nombre(
        {"usuario": usuario, "servidor": servidor, "puerto": puerto})
    actual.poner_conexion(Conexion(cliente, descripcion))

    aviso = None
    # Se guarda recién ahora, con la conexión ya probada: así no queda
    # registrada una contraseña equivocada.
    if recordar:
        aviso = guardar_perfil(servidor, puerto, usuario, con_llave,
                               password, argumentos.get("key_filename", ""),
                               bool(argumentos.get("pkey")))
    return {"ok": True, "descripcion": descripcion, "aviso": aviso}


def guardar_perfil(servidor, puerto, usuario, con_llave, password, ruta,
                   llave_subida):
    perfil = {
        "servidor": servidor, "puerto": puerto, "usuario": usuario,
        "autenticacion": "key" if con_llave else "password",
        "password": "" if con_llave else password,
        "llave": ruta if con_llave else "",
    }
    try:
        credenciales.guardar(credenciales.agregar(credenciales.cargar(),
                                                  perfil))
    except OSError as e:
        return ("La conexión se estableció, pero no se pudieron guardar las "
                f"credenciales: {e}")
    if con_llave and llave_subida:
        return ("Se guardaron el servidor y el usuario. La llave subida no "
                "se guarda: la próxima vez vuelva a elegirla, o escriba su "
                "ruta en este equipo.")
    if not con_llave and not credenciales.disponible():
        return ("Este sistema no tiene DPAPI, así que la contraseña no se "
                "guardó. El resto de los datos sí.")
    return None


@router.post("/desconectar")
def desconectar(request: Request):
    sesion(request).poner_conexion(None)
    return {"ok": True}


# --- Elevación de privilegios ---------------------------------------------

@router.get("/root")
def estado_root(request: Request):
    """Si la sesión ya es root y, si no, si sudo va a pedir contraseña."""
    abierta = conexion(request)
    if abierta.es_root():
        return {"root": True, "necesita_clave": False}
    return {"root": False, "necesita_clave": not abierta.sudo_sin_clave(),
            "usuario": command.remote_username(abierta.ssh_client)}


class DatosElevar(BaseModel):
    clave: str = ""


@router.post("/elevar")
def elevar(datos: DatosElevar, request: Request):
    abierta = conexion(request)
    if not abierta.elevar(datos.clave):
        raise ErrorApi(403, "No se pudieron obtener privilegios de root. "
                       "Verifique la contraseña y que el usuario esté "
                       "autorizado en sudoers.", "elevacion")
    return {"ok": True}
