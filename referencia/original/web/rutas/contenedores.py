"""Gestor de contenedores y asistente de Compose.

Los comandos, la lectura de sus respuestas y los criterios de error son los
de `logica.contenedores`. El asistente de Compose se arma en la página a
partir de `compose_esquema`, pero convertir y validar lo que el usuario
rellenó lo hace siempre el servidor, con `logica.compose_formulario`.

Docker se prueba primero sin sudo; si responde que el usuario no puede usar
su socket (no está en el grupo docker), la API pide elevar (`necesita_root`)
y la página repite la orden ya con privilegios. Si la sesión ya es root, se
usa sudo directamente.

Entrar a un contenedor vale para toda la sesión web: desde ese momento las
demás pantallas trabajan dentro de él (ver `command.entrar_contenedor`).
"""

import posixpath
import urllib.error
from collections import namedtuple

from fastapi import APIRouter, Request
from pydantic import BaseModel

import command
import compose_esquema as E
import compose_yaml
import docker_hub
from logica import actualizacion as act
from logica import compose_formulario as cf
from logica import contenedores as logica
from web.dependencias import ErrorApi, conexion, sesion
from web.sesiones import NecesitaRoot

router = APIRouter(prefix="/api/contenedores")

GRUPO = "contenedores"

_esquema = None


def esquema():
    global _esquema
    if _esquema is None:
        _esquema = cf.serializar(E.PROYECTO)
    return _esquema


# --- Ayudas ------------------------------------------------------------------

def exigir_fuera(abierta):
    """Docker se maneja desde el servidor, no desde dentro de un contenedor."""
    if abierta.contenedor() is not None:
        raise ErrorApi(409, "Está trabajando dentro de un contenedor. Salga de "
                       "él desde el panel para gestionar los contenedores.",
                       "dentro_contenedor")


def motores(abierta):
    if "motores" not in abierta.cache:
        abierta.cache["motores"] = logica.detectar_motores(abierta.ssh_client)
    return abierta.cache["motores"]


def motor_de(abierta, clave):
    for motor in motores(abierta):
        if motor.clave == clave:
            if not logica.gestionable(motor):
                raise ErrorApi(400, f"La gestión de contenedores de "
                               f"{motor.etiqueta} todavía no está disponible.",
                               "no_gestionable")
            return motor
    raise ErrorApi(400, "Ese gestor de contenedores no está instalado.")


def docker(abierta, cmd, timeout, entrada=None,
           falta_permiso=logica.sin_permiso):
    """Ejecuta una orden de Docker, con sudo si hace falta.

    Con la sesión ya elevada va directamente con sudo. Si no, se prueba sin
    él y, solo si `falta_permiso` dice que falló por permisos, se lanza
    NecesitaRoot: la página eleva y repite la petición.
    """
    if abierta.es_root():
        resultado = abierta.correr(cmd, True, stdin_text=entrada,
                                   timeout=timeout)
        abierta.cache["docker_sudo"] = True
        return resultado
    resultado = abierta.correr(cmd, False, stdin_text=entrada,
                               timeout=timeout)
    if logica.necesita_root(resultado, falta_permiso):
        raise NecesitaRoot()
    abierta.cache["docker_sudo"] = False
    return resultado


def error_motor(que, resultado):
    return ErrorApi(400, str(logica.error_motor(que, resultado)), "fallo")


def leer_lista(abierta, motor):
    resultado = docker(abierta, logica.cmd_listar(motor), logica.TIMEOUT_LISTA)
    if not resultado.ok:
        raise error_motor("No se pudo leer la lista de contenedores de "
                          + motor.etiqueta, resultado)
    return logica.leer_contenedores(resultado.stdout)


def fila_de(filas, id_contenedor):
    for fila in filas:
        if fila[logica.COL_ID] == id_contenedor:
            return fila
    raise ErrorApi(404, "Ese contenedor ya no existe. Actualice la lista.",
                   "sin_contenedor")


def presentar(fila):
    return {"nombre": fila[logica.COL_NOMBRE],
            "imagen": fila[logica.COL_IMAGEN],
            "estado": fila[logica.COL_ESTADO],
            "puertos": fila[logica.COL_PUERTOS],
            "id": fila[logica.COL_ID],
            "en_marcha": logica.en_marcha(fila)}


def exigir_libre(actual):
    """Una operación larga a la vez; tampoco se cambia de destino con una
    operación en curso, porque seguiría corriendo en el lugar anterior."""
    if actual.tareas.hay_en_curso():
        raise ErrorApi(409, "Hay una operación en curso. Espere a que "
                       "termine.", "ocupado")


# --- Motores y lista -----------------------------------------------------------

@router.get("/motores")
def listar_motores(request: Request):
    abierta = conexion(request)
    exigir_fuera(abierta)
    encontrados = motores(abierta)
    if not encontrados:
        raise ErrorApi(404, logica.SIN_MOTORES, "sin_motores")
    return {"motores": [{"clave": m.clave, "etiqueta": m.etiqueta,
                         "descripcion": logica.describir(m),
                         "gestionable": logica.gestionable(m)}
                        for m in encontrados]}


@router.get("")
def listar(request: Request, motor: str):
    abierta = conexion(request)
    exigir_fuera(abierta)
    filas = leer_lista(abierta, motor_de(abierta, motor))
    return {"contenedores": [presentar(f) for f in filas],
            "resumen": logica.resumen(filas)}


# --- Entrar y salir -------------------------------------------------------------

# También la usan detener, reiniciar y eliminar, al final del archivo.
class DatosContenedor(BaseModel):
    motor: str
    id: str


@router.post("/entrar")
def entrar(datos: DatosContenedor, request: Request):
    actual = sesion(request)
    abierta = conexion(request)
    exigir_fuera(abierta)
    exigir_libre(actual)
    motor = motor_de(abierta, datos.motor)
    fila = fila_de(leer_lista(abierta, motor), datos.id)
    nombre = fila[logica.COL_NOMBRE]
    if not logica.en_marcha(fila):
        raise ErrorApi(400, f"El contenedor «{nombre}» no está en marcha.",
                       "no_aplica")

    resultado = docker(abierta, logica.cmd_probar_shell(motor, datos.id),
                       logica.TIMEOUT_LISTA)
    if not resultado.ok:
        if logica.sin_shell(resultado):
            raise ErrorApi(400, f"El contenedor «{nombre}» no tiene un "
                           "intérprete de comandos (sh), así que no se puede "
                           "trabajar dentro de él. Pasa con las imágenes "
                           "mínimas, como las distroless.", "sin_shell")
        raise error_motor(f"No se pudo entrar al contenedor «{nombre}»",
                          resultado)

    contenedor = logica.contenedor_para_entrar(
        fila, motor, abierta.cache.get("docker_sudo", False),
        abierta.sudo_password, resultado.stdout)
    command.entrar_contenedor(abierta.ssh_client, contenedor)
    # Lo que se recordaba del servidor (la lista de paquetes, por ejemplo)
    # no vale dentro del contenedor.
    abierta.cache.clear()
    usuario = f" como {contenedor.usuario}" if contenedor.usuario else ""
    return {"mensaje": f"Dentro del contenedor {contenedor.descripcion()}"
                       f"{usuario}. Las acciones se ejecutan dentro del "
                       "contenedor."}


@router.post("/salir")
def salir(request: Request):
    actual = sesion(request)
    abierta = conexion(request)
    contenedor = abierta.contenedor()
    if contenedor is None:
        return {"mensaje": "No estaba dentro de ningún contenedor."}
    exigir_libre(actual)
    command.salir_contenedor(abierta.ssh_client)
    abierta.cache.clear()
    return {"mensaje": f"Se salió del contenedor {contenedor.descripcion()}. "
                       "Las acciones vuelven a ejecutarse en el servidor."}


# --- Arrancar un proyecto ------------------------------------------------------------

class DatosArrancar(BaseModel):
    motor: str
    ruta: str
    root: bool = False


@router.post("/arrancar")
def arrancar(datos: DatosArrancar, request: Request):
    """docker compose up -d, como tarea: descargar imágenes lleva minutos."""
    actual = sesion(request)
    abierta = conexion(request)
    exigir_fuera(abierta)
    exigir_libre(actual)
    motor = motor_de(abierta, datos.motor)
    ruta = datos.ruta.strip()
    if not ruta:
        raise ErrorApi(400, "Elija el archivo Compose del proyecto")

    # La decisión de usar sudo se toma antes de lanzar la tarea: desde su
    # hilo no se le puede pedir la contraseña a la página.
    como_root = datos.root or abierta.es_root() \
        or abierta.cache.get("docker_sudo", False)
    if como_root:
        abierta.exigir_root()
    cmd = logica.cmd_arrancar(motor, ruta)

    def trabajo(tarea):
        tarea.agregar(f"Arrancando el proyecto de {ruta}... Si hay que "
                      "descargar imágenes puede tardar varios minutos.")
        resultado = abierta.correr_en_vivo(cmd, como_root,
                                           al_llegar=tarea.agregar,
                                           timeout=logica.TIMEOUT_ARRANCAR)
        # La salida de error llega mezclada con la normal.
        falta_permiso = (not resultado.ok and not como_root
                         and "permission denied" in resultado.stdout.lower())
        if resultado.ok:
            estado = f"Proyecto de {ruta} arrancado."
        else:
            estado = f"No se pudo arrancar el proyecto de {ruta}."
        return {"ok": resultado.ok, "estado": estado,
                "falta_permiso": falta_permiso, "ruta": ruta}

    tarea = actual.tareas.lanzar(GRUPO, f"Arrancar el proyecto de {ruta}",
                                 trabajo)
    return {"tarea": tarea.describir()}


# --- Asistente de Compose --------------------------------------------------------------

def nombres_imagen(servidor):
    """Primero las imágenes que ya están en el servidor, después las oficiales."""
    vistos, lista = set(), []
    locales = [docker_hub.partir_imagen(i)[0] for i in servidor["imagenes"]]
    for nombre in locales + servidor["oficiales"]:
        if nombre not in vistos:
            vistos.add(nombre)
            lista.append(nombre)
    return lista


@router.get("/compose/asistente")
def asistente(request: Request, motor: str):
    """El esquema del formulario y lo que se puede sugerir en sus campos."""
    abierta = conexion(request)
    exigir_fuera(abierta)
    elegido = motor_de(abierta, motor)
    # Mientras se consulta el servidor, en paralelo se pide a GitHub la
    # lista de imágenes oficiales.
    pedido = logica.pedir_oficiales()
    resultado = docker(abierta, logica.cmd_sugerencias(elegido),
                       logica.TIMEOUT_LISTA)
    try:
        oficiales = logica.esperar_oficiales(pedido)
    except Exception:                               # noqa: BLE001
        # Sin la lista el asistente funciona igual.
        oficiales = None
    servidor, aviso = logica.sugerencias_asistente(resultado, oficiales)
    servidor["nombres_imagen"] = nombres_imagen(servidor)
    abierta.cache["compose_servidor"] = servidor
    return {"esquema": esquema(), "servidor": servidor, "aviso": aviso}


@router.get("/compose/versiones")
def versiones(request: Request, nombre: str):
    """Las versiones de una imagen: las del servidor y las de Docker Hub."""
    abierta = conexion(request)
    servidor = abierta.cache.get("compose_servidor") or {
        "imagenes": [], "oficiales": []}
    nombre = docker_hub.partir_imagen(nombre)[0]
    locales = [etiqueta for n, etiqueta in
               map(docker_hub.partir_imagen, servidor["imagenes"])
               if n == nombre and etiqueta]

    # Un nombre suelto como "mi-app" solo está en Docker Hub si es una
    # imagen oficial; si no, es una imagen local del servidor.
    en_hub = docker_hub.repositorio_hub(nombre) is not None
    if "/" not in nombre and servidor["oficiales"] \
            and nombre not in servidor["oficiales"]:
        en_hub = False
    if not nombre or not en_hub:
        return {"versiones": locales, "aviso": ""}
    try:
        hub = docker_hub.etiquetas(nombre)
    except urllib.error.HTTPError as error:
        # 404: la imagen no está en Docker Hub; no es un fallo.
        hub = [] if error.code == 404 else None
    except Exception:                               # noqa: BLE001
        hub = None
    if hub is None:
        return {"versiones": locales,
                "aviso": "No se pudo consultar Docker Hub; escriba la "
                         "versión si la conoce."}
    lista = locales + [v for v in hub if v not in locales]
    return {"versiones": lista,
            "aviso": "" if hub else "Docker Hub no tiene versiones de esta "
                                    "imagen."}


def describir_error(error):
    mensaje, ruta, parte = error
    return {"mensaje": mensaje, "ruta": ruta, "parte": parte}


class DatosElemento(BaseModel):
    campo: int
    crudo: dict
    otros: list[str] = []


@router.post("/compose/elemento")
def elemento(datos: DatosElemento, request: Request):
    """Valida un elemento de una lista (un puerto, un servicio...) y
    devuelve cómo se ve en la tabla."""
    sesion(request)
    coleccion = cf.campo_por_id(datos.campo)
    if coleccion is None or not isinstance(coleccion, cf.COLECCIONES):
        raise ErrorApi(400, "Campo desconocido")
    error, convertido = cf.validar_elemento(coleccion, datos.crudo,
                                            datos.otros)
    if error:
        return {"error": describir_error(error)}
    return {"celdas": cf.celdas(coleccion, convertido),
            "nombre": cf.nombre_elemento(coleccion, convertido)}


class DatosProyecto(BaseModel):
    crudo: dict


def modelo_de(crudo):
    return cf.convertir_formulario([E.PROYECTO], crudo)


@router.post("/compose/vista-previa")
def vista_previa(datos: DatosProyecto, request: Request):
    sesion(request)
    return {"yaml": compose_yaml.a_yaml(modelo_de(datos.crudo))}


def comprobar_proyecto(crudo):
    """(error de un campo, errores entre campos, modelo)."""
    error = cf.validar_formulario([E.PROYECTO], crudo)
    if error:
        return describir_error(error), [], None
    modelo = modelo_de(crudo)
    return None, compose_yaml.validar(modelo), modelo


@router.post("/compose/comprobar")
def comprobar(datos: DatosProyecto, request: Request):
    sesion(request)
    error, errores, modelo = comprobar_proyecto(datos.crudo)
    if error:
        return {"error": error}
    if errores:
        return {"errores": errores}
    return {"nombre": modelo["name"]}


@router.get("/compose/destino")
def destino(request: Request, ruta: str, proyecto: str):
    """La ruta dentro de una carpeta propia del proyecto, si no lo está ya."""
    sesion(request)
    return {"dentro": logica.ruta_en_carpeta_propia(ruta, proyecto)}


class DatosGuardar(BaseModel):
    motor: str
    ruta: str
    crudo: dict
    sobrescribir: bool = False


@router.post("/compose/guardar")
def guardar(datos: DatosGuardar, request: Request):
    abierta = conexion(request)
    exigir_fuera(abierta)
    motor_de(abierta, datos.motor)
    error, errores, modelo = comprobar_proyecto(datos.crudo)
    if error or errores:
        raise ErrorApi(400, "El proyecto tiene errores; revíselo en el "
                       "asistente.", "validacion")
    ruta = datos.ruta.strip()
    resultado = docker(abierta, logica.cmd_escribir(ruta, datos.sobrescribir),
                       logica.TIMEOUT_ESCRIBIR,
                       entrada=compose_yaml.a_yaml(modelo),
                       falta_permiso=logica.sin_permiso_archivo)
    if resultado.exit_status == logica.YA_EXISTE:
        return {"ya_existe": True}
    if not resultado.ok:
        raise error_motor(f"No se pudo guardar {ruta}", resultado)
    return {"guardado": ruta}


class DatosValidar(BaseModel):
    motor: str
    ruta: str


@router.post("/compose/validar")
def validar(datos: DatosValidar, request: Request):
    """docker compose config: dice si Compose entiende el archivo."""
    abierta = conexion(request)
    exigir_fuera(abierta)
    motor = motor_de(abierta, datos.motor)
    ruta = datos.ruta.strip()
    resultado = docker(abierta, logica.cmd_validar(motor, ruta),
                       logica.TIMEOUT_VALIDAR,
                       falta_permiso=logica.sin_permiso_compose)
    if resultado.ok:
        return {"valido": True,
                "mensaje": f"Archivo guardado en {ruta} y validado por "
                           "Docker Compose."}
    if logica.falta_compose(resultado):
        return {"valido": False, "sin_compose": True,
                "mensaje": f"Archivo guardado en {ruta}. No se pudo validar: "
                           "el servidor no tiene el plugin compose de Docker."}
    return {"valido": False,
            "mensaje": f"El archivo se guardó en {ruta}, pero Docker Compose "
                       "dice:\n\n" + (resultado.message
                                      or "El comando terminó con un error.")}


# --- Actualizar contenedores ----------------------------------------------------
#
# Ver `logica.actualizacion`. Comprobar no descarga nada; actualizar corre
# como tarea, porque descargar o construir una imagen lleva minutos.

def inspeccionar(abierta, motor, ids):
    resultado = docker(abierta, act.cmd_inspeccionar(motor, ids),
                       act.TIMEOUT_INSPECCION)
    if not resultado.ok:
        raise error_motor("No se pudieron inspeccionar los contenedores",
                          resultado)
    return act.leer_json(resultado.stdout)


def indice_imagenes(abierta, motor, contenedores):
    refs = act.refs_a_inspeccionar(contenedores)
    if not refs:
        return {}
    # Si alguna etiqueta ya no existe, docker falla pero lista las demás.
    resultado = docker(abierta, act.cmd_inspeccionar_imagenes(motor, refs),
                       act.TIMEOUT_INSPECCION)
    return act.indexar_imagenes(act.leer_json(resultado.stdout))


def digests_remotos(abierta, motor, analisis):
    """{referencia: digests} de las imágenes que el registro contestó.

    Docker Hub se consulta desde este equipo; lo que no se pudo (otros
    registros, imágenes privadas), desde el servidor.
    """
    refs = sorted({r for r in map(act.consulta_remota, analisis) if r})
    encontrados = act.consultar_hub(refs)
    faltan = [r for r in refs if r not in encontrados]
    if faltan:
        resultado = docker(abierta, act.cmd_consultar_registros(motor, faltan),
                           act.TIMEOUT_REGISTROS)
        encontrados.update(act.leer_registros(resultado.stdout))
    return encontrados


def estado_de(analisis, remotos):
    return act.estado(analisis, remotos.get(act.consulta_remota(analisis)))


def resumen_estados(estados):
    pendientes = sum(e["estado"] in (act.DISPONIBLE, act.PENDIENTE)
                     for e in estados.values())
    if not pendientes:
        return "Ningún contenedor tiene actualizaciones."
    if pendientes == 1:
        return "1 contenedor tiene actualización."
    return f"{pendientes} contenedores tienen actualización."


@router.get("/comprobar")
def comprobar_actualizaciones(request: Request, motor: str):
    """Si hay versión nueva de la imagen de cada contenedor, sin descargar."""
    abierta = conexion(request)
    exigir_fuera(abierta)
    elegido = motor_de(abierta, motor)
    filas = leer_lista(abierta, elegido)
    if not filas:
        return {"estados": {}, "resumen": "No hay contenedores."}
    contenedores = inspeccionar(abierta, elegido,
                                [f[logica.COL_ID] for f in filas])
    indice = indice_imagenes(abierta, elegido, contenedores)
    analisis = {c.get("Id", ""): act.analizar(c, indice)
                for c in contenedores}
    remotos = digests_remotos(abierta, elegido, analisis.values())
    # La lista usa el ID corto, y docker inspect el largo.
    estados = {}
    for fila in filas:
        corto = fila[logica.COL_ID]
        for completo, uno in analisis.items():
            if completo.startswith(corto):
                estados[corto] = act.presentar_estado(estado_de(uno, remotos))
    return {"estados": estados, "resumen": resumen_estados(estados)}


Plan = namedtuple("Plan", "contenedor analisis remotos origen construir "
                          "editable motivo_version avisos")


def leer_archivos(abierta, rutas):
    textos = []
    for ruta in rutas:
        resultado = docker(abierta, act.cmd_leer(ruta), act.TIMEOUT_LEER,
                           falta_permiso=logica.sin_permiso_archivo)
        if not resultado.ok:
            raise error_motor(f"No se pudo leer {ruta}", resultado)
        textos.append((ruta, resultado.stdout))
    return textos


def planear(abierta, motor, id_contenedor):
    """Qué hay que hacer para actualizar el contenedor. Lanza ErrorApi."""
    fila = fila_de(leer_lista(abierta, motor), id_contenedor)
    nombre = fila[logica.COL_NOMBRE]
    encontrados = inspeccionar(abierta, motor, [id_contenedor])
    if not encontrados:
        raise ErrorApi(404, "Ese contenedor ya no existe. Actualice la lista.",
                       "sin_contenedor")
    contenedor = encontrados[0]
    analisis = act.analizar(contenedor,
                            indice_imagenes(abierta, motor, [contenedor]))
    if analisis.ref.por_id:
        raise ErrorApi(400, f"El contenedor «{nombre}» se creó a partir del "
                       "ID de una imagen, sin nombre ni etiqueta: no hay de "
                       "dónde sacar una versión nueva.", "no_aplica")
    remotos = digests_remotos(abierta, motor, [analisis])
    o = act.origen(contenedor)
    construir, editable, motivo, avisos = False, None, "", []

    if o.clave == "compose":
        if not o.archivos:
            raise ErrorApi(400, f"No se sabe con qué archivo Compose se creó "
                           f"«{nombre}».", "no_aplica")
        resultado = docker(abierta, act.cmd_compose_config(motor, o),
                           act.TIMEOUT_COMPOSE,
                           falta_permiso=logica.sin_permiso_compose)
        if not resultado.ok:
            raise error_motor(f"Docker Compose no pudo leer el proyecto "
                              f"«{o.proyecto}»", resultado)
        servicio = act.servicio_config(resultado.stdout, o.servicio)
        if servicio is None:
            raise ErrorApi(400, f"El servicio «{o.servicio}» ya no está en el "
                           f"proyecto «{o.proyecto}».", "no_aplica")
        construir = "build" in servicio
        if construir:
            motivo = ("La imagen se construye con build:, así que la versión "
                      "la decide su Dockerfile.")
        else:
            try:
                editable = act.archivo_editable(
                    leer_archivos(abierta, o.archivos), o.servicio)
            except act.NoEditable as e:
                motivo = f"No se puede cambiar la versión desde aquí: {e}"
    else:
        construir = act.es_local(analisis, remotos)
        if construir:
            motivo = ("La imagen se construyó en el servidor; se reconstruye "
                      "con la misma etiqueta.")
        try:
            _, _, avisos = act.argumentos_crear(
                contenedor, analisis.imagen_contenedor, analisis.ref.texto)
        except act.NoRecreable as e:
            raise ErrorApi(400, str(e), "no_aplica") from None
    return Plan(contenedor, analisis, remotos, o, construir, editable, motivo,
                avisos)


def describir_plan(plan):
    o, ref = plan.origen, plan.analisis.ref
    if o.clave == "compose":
        texto = (f"Servicio «{o.servicio}» del proyecto Compose "
                 f"«{o.proyecto}» ({', '.join(o.archivos)}).")
    else:
        texto = "Contenedor creado con docker run."
    if plan.construir:
        return texto + " Imagen construida en el servidor."
    procedencia = {"oficial": "imagen oficial de Docker Hub",
                   "hub": "imagen de Docker Hub",
                   "registro": "imagen del registro "
                               + ref.nombre.split("/")[0]}[act.fuente(ref)]
    return texto + f" {ref.texto}: {procedencia}."


@router.get("/actualizacion")
def actualizacion(request: Request, motor: str, id: str):
    """Lo que el diálogo de actualizar necesita saber del contenedor."""
    abierta = conexion(request)
    exigir_fuera(abierta)
    elegido = motor_de(abierta, motor)
    plan = planear(abierta, elegido, id)
    ref = plan.analisis.ref
    cambiar = not plan.construir and not plan.motivo_version
    versiones = []
    if cambiar and act.fuente(ref) != "registro":
        try:
            versiones = docker_hub.etiquetas(ref.nombre)
        except Exception:                           # noqa: BLE001
            # Sin la lista se puede escribir la versión a mano.
            versiones = []
    if ref.etiqueta and ref.etiqueta not in versiones:
        versiones = [ref.etiqueta] + versiones
    return {
        "nombre": act.nombre_contenedor(plan.contenedor),
        "imagen": ref.texto,
        "etiqueta": ref.etiqueta,
        "origen": plan.origen.clave,
        "descripcion": describir_plan(plan),
        "estado": act.presentar_estado(estado_de(plan.analisis,
                                                 plan.remotos)),
        "construir": plan.construir,
        # Un contenedor de docker run también se puede reconstruir desde un
        # Dockerfile aunque su imagen parezca de un registro: una propia con
        # "/" en el nombre que nunca se subió no se distingue de una privada.
        "puede_construir": plan.origen.clave == "run",
        "cambiar_version": cambiar,
        "motivo_version": plan.motivo_version,
        "archivo": plan.editable or "",
        "versiones": versiones,
        "avisos": plan.avisos,
        "en_marcha": bool(plan.contenedor.get("State", {}).get("Running")),
    }


class DatosActualizar(BaseModel):
    motor: str
    id: str
    version: str = ""
    dockerfile: str = ""
    contexto: str = ""
    forzar: bool = False
    # Solo para docker run: None deja lo que se detectó.
    construir: bool | None = None
    root: bool = False


@router.post("/actualizar")
def actualizar(datos: DatosActualizar, request: Request):
    """Descarga (o construye) la imagen y recrea el contenedor, como tarea."""
    actual = sesion(request)
    abierta = conexion(request)
    exigir_fuera(abierta)
    exigir_libre(actual)
    motor = motor_de(abierta, datos.motor)
    plan = planear(abierta, motor, datos.id)
    ref, o = plan.analisis.ref, plan.origen
    nombre = act.nombre_contenedor(plan.contenedor)
    construir = plan.construir
    if o.clave == "run" and datos.construir is not None:
        construir = datos.construir

    version = datos.version.strip()
    cambia = bool(version) and version != ref.etiqueta
    if cambia:
        if construir or plan.motivo_version:
            raise ErrorApi(400, plan.motivo_version
                           or "La versión de este contenedor no se puede "
                              "cambiar.", "no_aplica")
        if not act.ETIQUETA_IMAGEN.match(version):
            raise ErrorApi(400, f"«{version}» no es una versión válida: use "
                           "letras, números, puntos, guiones y guiones bajos.",
                           "validacion")
    imagen = act.con_etiqueta(ref, version) if cambia else ref.texto
    dockerfile, contexto = datos.dockerfile.strip(), datos.contexto.strip()
    if construir and o.clave == "run":
        if not dockerfile:
            raise ErrorApi(400, "Elija el Dockerfile con el que se construye "
                           "la imagen.", "validacion")
        contexto = contexto or posixpath.dirname(dockerfile) or "."

    # Como en arrancar: el sudo se decide antes, desde el hilo de la tarea no
    # se le puede pedir la contraseña a la página.
    como_root = datos.root or abierta.es_root() \
        or abierta.cache.get("docker_sudo", False)
    if como_root:
        abierta.exigir_root()
    # Para repetir la petición como root si el servidor niega un permiso.
    repetir = datos.model_dump()
    anterior = {"id": plan.contenedor.get("Image", "")}

    def en_vivo(tarea, cmd, timeout=act.TIMEOUT_DESCARGA):
        return abierta.correr_en_vivo(cmd, como_root, al_llegar=tarea.agregar,
                                      timeout=timeout)

    def correr(cmd, entrada=None):
        return abierta.correr(cmd, como_root, stdin_text=entrada,
                              timeout=act.TIMEOUT_COMPOSE)

    def fallo(tarea, estado, resultado=None):
        texto = ""
        if resultado is not None:
            texto = (resultado.stdout + resultado.stderr).lower()
            if resultado.stderr.strip():
                tarea.agregar(resultado.stderr.strip())
        return {"ok": False, "estado": estado, "repetir": repetir,
                "falta_permiso": not como_root
                and "permission denied" in texto}

    def leer_nueva(referencia):
        """(ID de la imagen descargada o construida, True si es la misma
        que ya usaba el contenedor)."""
        leida = correr(act.cmd_inspeccionar_imagenes(motor, [referencia]))
        imagenes = act.leer_json(leida.stdout) if leida.ok else []
        if not imagenes:
            return "", False
        nueva = imagenes[0]
        vieja = plan.analisis.imagen_contenedor
        # La huella de la anterior se tomó al planear: con el almacén de
        # containerd, cuando la etiqueta pasa a la nueva, la anterior ya no
        # se puede inspeccionar aunque el contenedor la siga usando.
        misma = (nueva.get("Id") == anterior["id"]
                 or (vieja is not None
                     and act.huella(nueva) == act.huella(vieja)))
        return nueva.get("Id", ""), misma

    def al_dia():
        return {"ok": True, "actualizado": False,
                "estado": f"«{nombre}» ya estaba al día: la imagen no "
                          "cambió."}

    def exito(nueva):
        resultado = {"ok": True, "actualizado": True,
                     "estado": f"«{nombre}» actualizado a {imagen}."}
        if nueva and anterior["id"] and nueva != anterior["id"]:
            # Sus etiquetas ahora: la que se actualizó ya no es suya.
            leida = correr(act.cmd_inspeccionar_imagenes(motor,
                                                         [anterior["id"]]))
            imagenes = act.leer_json(leida.stdout) if leida.ok else []
            if imagenes:
                resultado["imagen_anterior"] = {
                    "id": anterior["id"],
                    "texto": act.describir_imagen(imagenes[0])}
        return resultado

    que = "construir" if construir else "descargar"

    def trabajo_run(tarea):
        if construir:
            tarea.agregar(f"Construyendo {imagen} con {dockerfile}...")
            resultado = en_vivo(tarea, act.cmd_construir(
                motor, imagen, dockerfile, contexto))
        else:
            tarea.agregar(f"Descargando {imagen}...")
            resultado = en_vivo(tarea, act.cmd_descargar(motor, imagen))
        if not resultado.ok:
            return fallo(tarea, f"No se pudo {que} {imagen}. El contenedor "
                         f"«{nombre}» no se tocó.", resultado)
        nueva, misma = leer_nueva(imagen)
        if misma and not (datos.forzar or cambia):
            return al_dia()

        crear, conexiones, avisos = act.argumentos_crear(
            plan.contenedor, plan.analisis.imagen_contenedor, imagen)
        for aviso in avisos:
            tarea.agregar("Aviso: " + aviso)
        en_marcha = bool(plan.contenedor.get("State", {}).get("Running"))
        resultado = en_vivo(tarea, act.cmd_recrear(
            motor, nombre, crear, conexiones, en_marcha), act.TIMEOUT_RECREAR)
        if resultado.ok:
            return exito(nueva)
        estado = {
            act.REC_SIN_DETENER: f"No se pudo detener «{nombre}»; no se "
                                 "cambió nada.",
            act.REC_RESTAURADO: f"No se pudo poner en marcha «{nombre}» con "
                                "la imagen nueva; el contenedor anterior "
                                "quedó como estaba.",
            act.REC_SIN_RESTAURAR: f"Falló la actualización de «{nombre}» y "
                                   "no se pudo restaurar el contenedor "
                                   "anterior. Revise la lista: conserva sus "
                                   "datos con otro nombre.",
        }.get(resultado.exit_status, f"No se pudo actualizar «{nombre}».")
        return fallo(tarea, estado, resultado)

    def trabajo_compose(tarea):
        archivo = plan.editable

        def restaurar():
            if cambia:
                tarea.agregar(f"Restaurando {archivo} desde {archivo}.bak...")
                correr(act.cmd_restaurar(archivo))

        if cambia:
            tarea.agregar(f"Cambiando la imagen de «{o.servicio}» a {imagen} "
                          f"en {archivo} (copia en {archivo}.bak)...")
            leido = correr(act.cmd_leer(archivo))
            if not leido.ok:
                return fallo(tarea, f"No se pudo leer {archivo}.", leido)
            try:
                texto = act.cambiar_imagen(leido.stdout, o.servicio, imagen)
            except act.NoEditable as e:
                return fallo(tarea, f"No se puede cambiar la versión: {e}")
            escrito = correr(act.cmd_reemplazar(archivo), texto)
            if not escrito.ok:
                return fallo(tarea, f"No se pudo guardar {archivo}.", escrito)
            config = correr(act.cmd_compose_config(motor, o))
            servicio = (act.servicio_config(config.stdout, o.servicio)
                        if config.ok else None)
            if not servicio or servicio.get("image") != imagen:
                restaurar()
                return fallo(tarea, f"Docker Compose no aceptó el cambio en "
                             f"{archivo}; se dejó como estaba.", config)

        if plan.construir:
            tarea.agregar(f"Reconstruyendo la imagen de «{o.servicio}»...")
            resultado = en_vivo(tarea, act.cmd_compose_build(motor, o))
        else:
            tarea.agregar(f"Descargando {imagen}...")
            resultado = en_vivo(tarea, act.cmd_compose_pull(motor, o))
        if not resultado.ok:
            restaurar()
            return fallo(tarea, f"No se pudo {que} la imagen. El contenedor "
                         f"«{nombre}» no se tocó.", resultado)

        nueva, misma = leer_nueva(imagen)
        if misma and not (datos.forzar or cambia):
            return al_dia()

        tarea.agregar(f"Recreando el servicio «{o.servicio}»...")
        resultado = en_vivo(tarea, act.cmd_compose_up(motor, o, datos.forzar))
        if resultado.ok:
            return exito(nueva)
        if cambia:
            restaurar()
            tarea.agregar("Volviendo a la versión anterior...")
            en_vivo(tarea, act.cmd_compose_up(motor, o, False))
            return fallo(tarea, f"No se pudo recrear «{nombre}» con {imagen}; "
                         "se volvió a la versión anterior.", resultado)
        return fallo(tarea, f"No se pudo recrear «{nombre}».", resultado)

    tarea = actual.tareas.lanzar(
        GRUPO, f"Actualizar el contenedor {nombre}",
        trabajo_compose if o.clave == "compose" else trabajo_run)
    return {"tarea": tarea.describir()}


class DatosImagen(BaseModel):
    motor: str
    imagen: str


@router.post("/imagen/eliminar")
def eliminar_imagen(datos: DatosImagen, request: Request):
    """Borra la imagen que dejó una actualización."""
    abierta = conexion(request)
    exigir_fuera(abierta)
    motor = motor_de(abierta, datos.motor)
    resultado = docker(abierta, act.cmd_eliminar_imagen(motor, datos.imagen),
                       logica.TIMEOUT_ELIMINAR)
    if not resultado.ok:
        raise error_motor("No se pudo eliminar la imagen anterior", resultado)
    return {"mensaje": "Imagen anterior eliminada."}


# --- Detener, reiniciar, eliminar ------------------------------------------------

OPERACIONES = {
    # clave: (comando, timeout, participio, infinitivo, condición)
    "detener": (logica.cmd_detener, logica.TIMEOUT_DETENER, "detenido",
                "detener", lambda fila: logica.en_marcha(fila)),
    "reiniciar": (logica.cmd_reiniciar, logica.TIMEOUT_REINICIAR,
                  "reiniciado", "reiniciar", lambda fila: True),
    "eliminar": (logica.cmd_eliminar, logica.TIMEOUT_ELIMINAR, "eliminado",
                 "eliminar", lambda fila: not logica.en_marcha(fila)),
}


# Va al final del archivo: la ruta con parámetro atraparía /entrar, /salir
# y /arrancar si se registrara antes que ellas.
@router.post("/{operacion}")
def operar(operacion: str, datos: DatosContenedor, request: Request):
    if operacion not in OPERACIONES:
        raise ErrorApi(404, "Operación desconocida")
    abierta = conexion(request)
    exigir_fuera(abierta)
    motor = motor_de(abierta, datos.motor)
    armar, timeout, participio, infinitivo, permitido = OPERACIONES[operacion]
    fila = fila_de(leer_lista(abierta, motor), datos.id)
    nombre = fila[logica.COL_NOMBRE]
    if not permitido(fila):
        raise ErrorApi(400, f"No se puede {infinitivo} el contenedor "
                       f"«{nombre}» en su estado actual "
                       f"({fila[logica.COL_ESTADO]}).", "no_aplica")
    resultado = docker(abierta, armar(motor, datos.id), timeout)
    if not resultado.ok:
        raise error_motor(f"No se pudo {infinitivo} el contenedor «{nombre}»",
                          resultado)
    return {"mensaje": f"Contenedor «{nombre}» {participio}."}
