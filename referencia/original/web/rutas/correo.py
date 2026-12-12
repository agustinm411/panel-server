"""Cuentas de correo: la configuración de Postfix y Dovecot.

Qué parámetros hay, cómo se leen, se validan y se escriben es de
`logica.correo`; los certificados, de `logica.certificados`. La página manda
los valores de todos los campos; el servidor vuelve a leer la configuración
en cada petición y calcula qué cambió contra eso, así que lo que se aplica
siempre parte de lo que el servidor tiene de verdad.

Todo va como root (ver `logica.correo`): si la sesión no está elevada, la
página recibe NecesitaRoot, eleva y repite.

Aplicar y obtener el certificado corren como tareas del servidor
(`web.tareas`), con su salida en vivo: certbot puede tardar minutos
esperando que se propague un registro DNS.
"""

import shlex

from fastapi import APIRouter, Request
from pydantic import BaseModel

import command
import correo_esquema as E
from logica import correo as logica
from web.dependencias import ErrorApi, conexion, sesion

router = APIRouter(prefix="/api/correo")

GRUPO = "correo"

_pestanas = None


def pestanas():
    """Las pestañas serializadas: no cambian, se arman una sola vez."""
    global _pestanas
    if _pestanas is None:
        _pestanas = E.serializar(logica.pestanas())
    return _pestanas


# --- Acceso al servidor ------------------------------------------------------

def correr_de(abierta):
    """Ejecuta como root donde corre el correo."""
    def correr(cmd, entrada=None, timeout=logica.TIMEOUT_PASO):
        return abierta.correr(cmd, True, stdin_text=entrada, timeout=timeout)
    return correr


def servidor_de(abierta):
    """Ejecuta en el servidor, fuera del contenedor si se está en uno.

    Sin decir si va como root, va con lo que hace falta para usar Docker:
    fuera de un contenedor la sesión ya es root; dentro, root en el servidor
    solo si Docker necesita sudo.
    """
    contenedor = abierta.contenedor()

    def servidor(cmd, root=None, entrada=None):
        if root is None:
            root = contenedor.sudo if contenedor else True
        return abierta.correr_en_servidor(cmd, root, stdin_text=entrada,
                                          timeout=logica.TIMEOUT_PASO)
    return servidor


def leer_estado(abierta):
    abierta.exigir_root()
    contenedor = abierta.contenedor()
    correr = correr_de(abierta)
    estado = logica.detectar(lambda cmd, t: correr(cmd, timeout=t),
                             contenedor)
    faltan = estado.faltan()
    if faltan:
        paquetes = []
        if not estado.postfix:
            paquetes.append("postfix")
        if not estado.dovecot:
            paquetes.append("dovecot-imapd y dovecot-lmtpd, o dovecot")
        raise ErrorApi(404, logica.SIN_SERVICIOS.format(
            faltan=" ni ".join(faltan), paquetes=", ".join(paquetes)),
            "sin_servicios")
    servidor = servidor_de(abierta)

    def servidor_tolerante(cmd):
        # Mirar el puerto 80 o los contenedores puede fallar (no hay
        # Docker, no hay permiso): no impide configurar el correo.
        try:
            return servidor(cmd)
        except command.ConnectionLost:
            raise
        except command.SSHSessionError:
            return None

    logica.completar_servidor(
        estado, servidor_tolerante, lambda cmd, t: correr(cmd, timeout=t),
        contenedor.docker if contenedor else "docker")
    return estado


# --- Valores que manda la página --------------------------------------------

CAMPOS_RELAY = ("uso", "servidor", "puerto", "seguridad", "autenticar",
                "usuario", "clave", "aplica", "dominios", "original")


def combinar(actuales, recibidos):
    """Los valores nuevos: los actuales, con lo que mandó la página encima.

    Cada valor se lleva al tipo del actual, así el resto del código no tiene
    que desconfiar de lo que llegue.
    """
    nuevos = dict(actuales)
    for clave, actual in actuales.items():
        if clave not in recibidos:
            continue
        valor = recibidos[clave]
        if clave == "relays":
            nuevos[clave] = [
                {c: (bool(r.get(c)) if c == "autenticar"
                     else str(r.get(c) or "")) for c in CAMPOS_RELAY}
                for r in (valor if isinstance(valor, list) else [])
                if isinstance(r, dict)]
        elif isinstance(actual, bool):
            nuevos[clave] = bool(valor)
        elif isinstance(actual, list):
            nuevos[clave] = [str(x).strip() for x in (
                valor if isinstance(valor, list) else []) if str(x).strip()]
        else:
            nuevos[clave] = "" if valor is None else str(valor)
    return nuevos


def para_la_pagina(valores):
    """Los valores sin nada secreto."""
    limpios = dict(valores)
    limpios["relays"] = [{k: v for k, v in r.items() if k != "clave"}
                         for r in valores["relays"]]
    return limpios


class DatosValores(BaseModel):
    valores: dict = {}


def plan_de(abierta, datos):
    """(estado, nuevos, plan) o un ErrorApi con los errores de validación."""
    estado = leer_estado(abierta)
    actuales = logica.leer_valores(estado)
    nuevos = combinar(actuales, datos.valores)

    def existe(ruta):
        return abierta.correr(f"test -r {shlex.quote(ruta)}", True).ok

    errores = logica.validar(estado, nuevos, existe)
    if errores:
        raise ErrorApi(400, errores[0]["mensaje"], "validacion",
                       errores=errores)
    return estado, nuevos, logica.planificar(estado, actuales, nuevos)


# --- Rutas ---------------------------------------------------------------------

@router.get("/estado")
def estado(request: Request):
    abierta = conexion(request)
    datos = leer_estado(abierta)
    valores = logica.leer_valores(datos)
    return {
        "pestanas": pestanas(),
        "valores": para_la_pagina(valores),
        "fuentes": logica.fuentes(datos),
        "notas": logica.notas(datos),
        "secretos_guardados": logica.secretos_guardados(datos),
        "versiones": {"postfix": datos.pc.get("mail_version", ""),
                      "dovecot": datos.version},
        "contenedor": datos.contenedor.nombre if datos.contenedor else None,
    }


@router.post("/vista-previa")
def vista_previa(datos: DatosValores, request: Request):
    abierta = conexion(request)
    _, _, plan = plan_de(abierta, datos)
    cambios, avisos = logica.vista_previa(plan)
    return {"cambios": cambios, "avisos": avisos, "vacio": plan.vacio()}


@router.post("/aplicar")
def aplicar(datos: DatosValores, request: Request):
    actual = sesion(request)
    abierta = conexion(request)
    estado_, _, plan = plan_de(abierta, datos)
    if plan.vacio():
        raise ErrorApi(400, "No hay nada que cambiar.", "sin_cambios")
    correr = correr_de(abierta)
    servidor = servidor_de(abierta)

    def trabajo(tarea):
        texto = logica.aplicar(plan, correr, tarea.agregar)
        if plan.cron_servidor is not None:
            try:
                logica.instalar_cron_servidor(estado_.contenedor,
                                              plan.cron_servidor, servidor,
                                              tarea.agregar)
            except logica.ErrorCorreo as e:
                texto += "\n\n" + str(e)
        tarea.agregar(texto)
        return {"mensaje": texto}

    tarea = actual.tareas.lanzar(GRUPO, "Aplicar la configuración del correo",
                                 trabajo)
    return {"tarea": tarea.describir()}


@router.post("/certificado")
def certificado(datos: DatosValores, request: Request):
    actual = sesion(request)
    abierta = conexion(request)
    estado_ = leer_estado(abierta)
    nuevos = combinar(logica.leer_valores(estado_), datos.valores)
    try:
        orden, archivos = logica.preparar_certificado(estado_, nuevos)
    except logica.ErrorCorreo as e:
        raise ErrorApi(400, str(e), "validacion") from None
    correr = correr_de(abierta)

    def trabajo(tarea):
        for ruta, texto, modo in archivos:
            tarea.agregar(f"Escribiendo {ruta}")
            resultado = correr(logica.cmd_crear_archivo(ruta, modo), texto)
            if not resultado.ok:
                raise logica.ErrorCorreo(f"No se pudo escribir {ruta}: "
                                         + resultado.message)
        tarea.agregar("$ " + orden)
        resultado = abierta.correr_en_vivo(
            orden, True, al_llegar=tarea.agregar,
            timeout=logica.LC.TIMEOUT_CERTBOT, cancelacion=tarea.cancelacion)
        if not resultado.ok:
            raise logica.ErrorCorreo("certbot no pudo obtener el certificado. "
                                     "La salida de arriba explica por qué.")
        mensaje = ("Certificado obtenido. Pulse «Revisar y aplicar…» para que "
                   "Postfix y Dovecot lo usen.")
        tarea.agregar(mensaje)
        return {"mensaje": mensaje}

    tarea = actual.tareas.lanzar(GRUPO, "Obtener el certificado", trabajo,
                                 cancelable=True)
    return {"tarea": tarea.describir()}
