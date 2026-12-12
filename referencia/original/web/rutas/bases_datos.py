"""Bases de datos: bases, tablas, estructura, filas y privilegios.

El SQL de cada motor es el de `motores_bd`, y las validaciones y los textos
los de `logica.bases_datos`, `logica.tablas_bd`, `logica.filas_bd` y
`logica.privilegios_bd`.

Todo corre como root. Si la sesión no está elevada, la API responde
`necesita_root` y la página eleva y repite. Si MySQL no deja entrar a root
sin contraseña, responde `clave_motor` con el texto del pedido; la página la
pregunta, la manda a /api/bd/clave y repite. Los motores detectados (con esa
contraseña y si el servicio está en marcha) viven en la caché de la
conexión.

Dos reglas de seguridad valen para todo el módulo:

- El SQL se arma siempre aquí. Cada columna y cada nombre se vuelven a
  validar justo antes, aunque la página ya los haya validado al escribirlos.
- Lo que "ya existía" (la columna que se modifica, la fila que se edita o
  borra, los privilegios que tiene un usuario) se toma de lo que el servidor
  leyó, no de lo que diga la página. Una fila se nombra por su posición en
  la última lectura de su tabla.

Exportar e importar una base pueden tardar mucho: corren como tareas del
servidor (`web.tareas`, grupo "bd"), cancelables, y la página sigue su
avance. Como desde el hilo de una tarea no se puede preguntar nada, antes de
lanzarla se lee la lista de bases: si falta elevar o la contraseña del motor,
la página se entera ahí.
"""

import datetime
import gzip
import os
import secrets
import shutil
import tempfile

from fastapi import APIRouter, File, Form, Request, UploadFile
from pydantic import BaseModel

import command
import motores_bd
from logica import bases_datos as logica_bd
from logica import filas_bd as logica_filas
from logica import privilegios_bd as logica_priv
from logica import tablas_bd as logica_tablas
from motores_bd import ErrorAcceso, ErrorBD
from web.dependencias import ErrorApi, conexion, sesion

router = APIRouter(prefix="/api/bd")

GRUPO = "bd"
TIMEOUT_SQL = 300
# Lecturas de filas que se recuerdan por conexión, para poder nombrar una
# fila por su posición. Con unas pocas alcanza: una por tabla abierta.
LECTURAS_RECORDADAS = 8


# --- Motores y ejecución -----------------------------------------------------

def cache(abierta):
    return abierta.cache.setdefault("bd", {"lecturas": {}})


def motores(abierta):
    datos = cache(abierta)
    if "motores" not in datos:
        datos["motores"] = logica_bd.detectar_motores(abierta.ssh_client)
    return datos["motores"]


def motor_de(abierta, clave):
    for motor in motores(abierta):
        if motor.clave == clave:
            return motor
    raise ErrorApi(400, "Ese motor de base de datos no está instalado.")


def correr_de(abierta):
    """Lo que los motores de `motores_bd` esperan para hablar con el servidor."""
    def correr(cmd, entrada=None):
        return abierta.correr(cmd, True, stdin_text=entrada,
                              timeout=TIMEOUT_SQL)
    return correr


def con_motor(motor, trabajo):
    """Ejecuta `trabajo()` traduciendo los errores del motor."""
    try:
        return trabajo()
    except ErrorAcceso:
        raise ErrorApi(403, logica_bd.pedido_clave(motor), "clave_motor",
                       motor=motor.clave, titulo=f"Contraseña de {motor.nombre}")
    except ErrorBD as e:
        raise ErrorApi(400, str(e), "bd")


def describir_motor(motor):
    return {"clave": motor.clave, "nombre": motor.nombre,
            "etiqueta": motor.etiqueta, "activo": motor.activo,
            "tipos": motor.TIPOS,
            # En PostgreSQL una columna identidad tampoco admite NULL.
            "auto_sin_nulo": isinstance(motor, motores_bd.PostgreSQL),
            "usa_host": motor.USA_HOST}


# --- Motores ---------------------------------------------------------------------

@router.get("/motores")
def listar_motores(request: Request):
    abierta = conexion(request)
    encontrados = motores(abierta)
    if not encontrados:
        raise ErrorApi(404, logica_bd.SIN_MOTORES, "sin_motores")
    return {"motores": [describir_motor(m) for m in encontrados]}


class DatosMotor(BaseModel):
    motor: str


class DatosClave(DatosMotor):
    clave: str


@router.post("/clave")
def clave_motor(datos: DatosClave, request: Request):
    """La contraseña de root del motor, para los próximos pedidos."""
    motor = motor_de(conexion(request), datos.motor)
    motor.clave_acceso = datos.clave
    return {"ok": True}


@router.post("/iniciar")
def iniciar_servicio(datos: DatosMotor, request: Request):
    abierta = conexion(request)
    motor = motor_de(abierta, datos.motor)
    resultado = correr_de(abierta)(motor.CMD_INICIAR)
    if not resultado.ok:
        raise ErrorApi(400, resultado.message or "No se pudo iniciar el "
                       "servicio.", "bd")
    motor.activo = True
    return {"mensaje": "Servicio iniciado.", "motor": describir_motor(motor)}


# --- Bases -------------------------------------------------------------------------

def leer_bases(abierta, motor):
    return con_motor(motor, lambda: motor.listar_bases(correr_de(abierta)))


@router.get("/bases")
def listar_bases(request: Request, motor: str):
    abierta = conexion(request)
    elegido = motor_de(abierta, motor)
    bases = leer_bases(abierta, elegido)
    return {"bases": bases, "resumen": logica_bd.resumen_bases(bases)}


@router.get("/codificaciones")
def codificaciones(request: Request, motor: str):
    abierta = conexion(request)
    elegido = motor_de(abierta, motor)
    lista, predeterminada = con_motor(
        elegido, lambda: elegido.listar_codificaciones(correr_de(abierta)))
    return {"codificaciones": [{"valor": v, "etiqueta": e} for v, e in lista],
            "predeterminada": predeterminada}


class DatosBase(DatosMotor):
    nombre: str
    codificacion: str = ""
    ejecutar: bool = False


@router.post("/bases")
def crear_base(datos: DatosBase, request: Request):
    """Sin `ejecutar`, solo devuelve el SQL (la vista previa del diálogo)."""
    abierta = conexion(request)
    motor = motor_de(abierta, datos.motor)
    nombre = datos.nombre.strip()
    sql = motor.sql_crear_base(nombre, datos.codificacion)
    if not datos.ejecutar:
        return {"sql": sql}
    existentes = logica_bd.nombres_bases(leer_bases(abierta, motor))
    error = logica_bd.validar_base_nueva(motor, nombre, existentes)
    if error:
        raise ErrorApi(400, error, "validacion", campo="nombre")
    con_motor(motor, lambda: motor.consultar(correr_de(abierta), sql))
    return {"mensaje": f"La base de datos «{nombre}» se creó correctamente.",
            "nombre": nombre}


class DatosNombreBase(DatosMotor):
    bd: str


@router.post("/bases/eliminar")
def eliminar_base(datos: DatosNombreBase, request: Request):
    abierta = conexion(request)
    motor = motor_de(abierta, datos.motor)
    if datos.bd not in logica_bd.nombres_bases(leer_bases(abierta, motor)):
        raise ErrorApi(404, f"La base de datos «{datos.bd}» ya no existe.")
    con_motor(motor, lambda: motor.consultar(correr_de(abierta),
                                             motor.sql_eliminar_base(datos.bd)))
    return {"mensaje": f"La base de datos «{datos.bd}» se eliminó."}


# --- Exportar e importar -------------------------------------------------------

def avance(tarea, porcentaje, detalle):
    tarea.progreso = {"porcentaje": porcentaje, "detalle": detalle}


def temporal_local():
    return tempfile.mkdtemp(prefix="cliente-ssh-web-")


class DatosExportar(DatosNombreBase):
    comprimir: bool = True
    solo_estructura: bool = False


@router.post("/exportar")
def exportar(datos: DatosExportar, request: Request):
    """Lanza el volcado; al terminar, la tarea trae el token de la descarga
    (la baja /api/archivos/descarga, como cualquier otra)."""
    actual = sesion(request)
    abierta = conexion(request)
    motor = motor_de(abierta, datos.motor)
    if datos.bd not in logica_bd.nombres_bases(leer_bases(abierta, motor)):
        raise ErrorApi(404, f"La base de datos «{datos.bd}» ya no existe.")
    cmd, entrada = motor.cmd_exportar(datos.bd, datos.solo_estructura)
    nombre = logica_bd.nombre_exportacion(
        datos.bd, datos.comprimir, datetime.date.today().isoformat())

    def trabajo(tarea):
        avance(tarea, None, "Empezando…")
        temporal = temporal_local()
        local = os.path.join(temporal, "volcado")
        try:
            archivo = (gzip.open(local, "wb", compresslevel=6)
                       if datos.comprimir else open(local, "wb"))
            with archivo:
                contador = logica_bd.Contador(archivo, lambda n: avance(
                    tarea, None,
                    logica_bd.texto_tamano(n) + " exportados"))
                resultado = abierta.correr_binario(
                    cmd, True, salida=contador, stdin_text=entrada,
                    cancelacion=tarea.cancelacion)
            if not resultado.ok:
                raise motor.error(resultado)
        except BaseException:
            shutil.rmtree(temporal, ignore_errors=True)
            raise
        tamano = os.path.getsize(local)
        token = actual.descargas.guardar({"tipo": "local", "local": local,
                                          "nombre": nombre,
                                          "temporal": temporal})
        avance(tarea, 100, logica_bd.texto_tamano(tamano))
        return {"tipo": "exportar", "token": token, "nombre": nombre,
                "mensaje": logica_bd.mensaje_exportada(datos.bd, nombre,
                                                       tamano)}

    tarea = actual.tareas.lanzar(GRUPO, f"Exportar «{datos.bd}»", trabajo,
                                 cancelable=True)
    return {"tarea": tarea.describir()}


def comprobar_importacion(abierta, motor, nombre):
    """Valida el nombre de la base nueva. Al leer las bases, también deja
    resuelto si hay que elevar o pedir la contraseña del motor."""
    existentes = logica_bd.nombres_bases(leer_bases(abierta, motor))
    error = logica_bd.validar_base_nueva(motor, nombre, existentes)
    if error:
        raise ErrorApi(400, error, "validacion", campo="nombre")


class DatosComprobarImportar(DatosMotor):
    nombre: str
    archivo: str = ""


@router.post("/importar/comprobar")
def comprobar_importar(datos: DatosComprobarImportar, request: Request):
    """Antes de subir el archivo, que puede ser grande: así un nombre que no
    sirve o una elevación pendiente no obligan a subirlo dos veces. Sin
    nombre, devuelve el que se propone para el archivo elegido."""
    abierta = conexion(request)
    motor = motor_de(abierta, datos.motor)
    nombre = datos.nombre.strip()
    if not nombre:
        return {"propuesto": logica_bd.nombre_propuesto(datos.archivo, motor)}
    comprobar_importacion(abierta, motor, nombre)
    return {"ok": True}


@router.post("/importar")
def importar(request: Request, motor: str = Form(...), nombre: str = Form(...),
             archivo: UploadFile = File(...)):
    """Crea la base nueva y carga en ella el volcado subido.

    Si la carga falla o se cancela, la base que se creó se elimina: queda
    como estaba antes de importar.
    """
    actual = sesion(request)
    abierta = conexion(request)
    elegido = motor_de(abierta, motor)
    nombre = nombre.strip()
    comprobar_importacion(abierta, elegido, nombre)
    _, predeterminada = con_motor(
        elegido, lambda: elegido.listar_codificaciones(correr_de(abierta)))

    # El archivo subido se cierra al terminar la petición, y la tarea sigue
    # después: se copia a un temporal propio.
    temporal = temporal_local()
    local = os.path.join(temporal, "volcado")
    try:
        with open(local, "wb") as copia:
            shutil.copyfileobj(archivo.file, copia, 1024 * 1024)
        if os.path.getsize(local) == 0:
            raise ErrorApi(400, logica_bd.ARCHIVO_VACIO, "validacion",
                           campo="archivo")
    except BaseException:
        shutil.rmtree(temporal, ignore_errors=True)
        raise

    correr = correr_de(abierta)
    cmd, previo = elegido.cmd_importar(nombre)

    def trabajo(tarea):
        def al_avanzar(detalle):
            def avisar(porcentaje):
                if tarea.cancelacion.pedida:
                    raise command.OperacionCancelada("La importación se canceló.")
                avance(tarea, porcentaje, f"{detalle} {porcentaje} %")
            return avisar

        creada = False
        try:
            avance(tarea, 0, "Revisando el archivo…")
            error = logica_bd.buscar_cambio_de_base(
                elegido, local, al_avanzar("Revisando el archivo…"))
            if error:
                raise ErrorBD(error)
            avance(tarea, 0, "Creando la base de datos…")
            elegido.consultar(correr, elegido.sql_crear_base(nombre,
                                                             predeterminada))
            creada = True
            with logica_bd.Volcado(local, al_avanzar("Importando…")) as volcado:
                resultado = abierta.correr_binario(
                    cmd, True, entrada=volcado, stdin_text=previo,
                    cancelacion=tarea.cancelacion)
            if not resultado.ok:
                raise ErrorBD(resultado.stderr.strip() or
                              f"El cliente terminó con el código "
                              f"{resultado.exit_status}.")
        except (ErrorBD, command.SSHSessionError) as e:
            if isinstance(e, command.ConnectionLost):
                raise
            eliminada = creada and eliminar_creada(elegido, correr, nombre)
            if isinstance(e, command.OperacionCancelada):
                raise command.OperacionCancelada(
                    "La importación se canceló." +
                    (" La base de datos que se había creado se eliminó."
                     if eliminada else ""))
            raise ErrorBD(logica_bd.mensaje_fallo_importar(str(e), eliminada))
        finally:
            shutil.rmtree(temporal, ignore_errors=True)
        avance(tarea, 100, "100 %")
        return {"tipo": "importar", "nombre": nombre,
                "mensaje": logica_bd.mensaje_importada(nombre)}

    try:
        tarea = actual.tareas.lanzar(GRUPO, f"Importar en «{nombre}»",
                                     trabajo, cancelable=True)
    except BaseException:
        shutil.rmtree(temporal, ignore_errors=True)
        raise
    return {"tarea": tarea.describir()}


def eliminar_creada(motor, correr, nombre):
    """Borra la base que se creó para una importación fallida. True si se
    pudo; si no, queda a la vista en la lista y el usuario decide."""
    try:
        motor.consultar(correr, motor.sql_eliminar_base(nombre))
        return True
    except Exception:                               # noqa: BLE001
        return False


# --- Tablas ----------------------------------------------------------------------

def leer_tablas(abierta, motor, bd):
    return con_motor(motor, lambda: motor.listar_tablas(correr_de(abierta), bd))


def describir_tabla(motor, tabla):
    return {"esquema": tabla.esquema, "nombre": tabla.nombre,
            "filas": tabla.filas, "etiqueta": motor.etiqueta_tabla(tabla)}


def tabla_de(abierta, motor, bd, esquema, nombre):
    """La tabla como la ve el servidor ahora."""
    for tabla in leer_tablas(abierta, motor, bd):
        if tabla.esquema == esquema and tabla.nombre == nombre:
            return tabla
    raise ErrorApi(404, f"La tabla «{nombre}» ya no existe.", "sin_tabla")


@router.get("/tablas")
def listar_tablas(request: Request, motor: str, bd: str):
    abierta = conexion(request)
    elegido = motor_de(abierta, motor)
    tablas = leer_tablas(abierta, elegido, bd)
    return {"tablas": [describir_tabla(elegido, t) for t in tablas],
            "resumen": logica_tablas.resumen_tablas(tablas)}


class DatosColumna(BaseModel):
    nombre: str = ""
    tipo: str = ""
    nulo: bool = True
    clave: bool = False
    auto: bool = False
    pred_modo: str = motores_bd.SIN_PRED
    pred_valor: str = ""


def armar(original, columna):
    return logica_tablas.armar_columna(
        original, nombre=columna.nombre, tipo=columna.tipo, nulo=columna.nulo,
        clave=columna.clave, auto=columna.auto, modo=columna.pred_modo,
        valor=columna.pred_valor)


def validar_o_error(motor, columna, original, existentes, modificar):
    error, campo = logica_tablas.validar_columna(motor, columna, original,
                                                 existentes, modificar)
    if error:
        raise ErrorApi(400, error, "validacion", campo=campo)


class DatosValidarColumna(DatosMotor):
    columna: DatosColumna
    existentes: list[str] = []


@router.post("/columna/validar")
def validar_columna(datos: DatosValidarColumna, request: Request):
    """Valida una columna del diálogo de crear tabla antes de sumarla a la
    lista. La tabla todavía no existe, así que no hay nada que leer."""
    abierta = conexion(request)
    motor = motor_de(abierta, datos.motor)
    columna = armar(logica_tablas.COLUMNA_VACIA, datos.columna)
    validar_o_error(motor, columna, logica_tablas.COLUMNA_VACIA,
                    datos.existentes, False)
    return {"columna": columna,
            "fila": logica_tablas.fila_columna(motor, columna)}


class DatosCrearTabla(DatosMotor):
    bd: str
    nombre: str
    columnas: list[DatosColumna] = []
    ejecutar: bool = False


@router.post("/tablas")
def crear_tabla(datos: DatosCrearTabla, request: Request):
    """Sin `ejecutar`, solo devuelve el SQL (la vista previa del diálogo)."""
    abierta = conexion(request)
    motor = motor_de(abierta, datos.motor)
    nombre = datos.nombre.strip()
    columnas = [armar(logica_tablas.COLUMNA_VACIA, c) for c in datos.columnas]
    sql = logica_tablas.sql_crear_tabla(motor, datos.bd, nombre, columnas)
    if not datos.ejecutar:
        return {"sql": sql}

    existentes = logica_tablas.nombres_tablas(leer_tablas(abierta, motor,
                                                          datos.bd))
    error, campo = logica_tablas.validar_tabla_nueva(motor, nombre, existentes,
                                                     columnas)
    if error:
        raise ErrorApi(400, error, "validacion", campo=campo)
    for indice, columna in enumerate(columnas):
        otras = [c["nombre"] for i, c in enumerate(columnas) if i != indice]
        validar_o_error(motor, columna, logica_tablas.COLUMNA_VACIA, otras,
                        False)
    con_motor(motor, lambda: motor.consultar(correr_de(abierta), sql, datos.bd))
    return {"mensaje": f"La tabla «{nombre}» se creó correctamente.",
            "nombre": nombre}


class DatosTabla(DatosMotor):
    bd: str
    esquema: str
    tabla: str


@router.post("/tablas/eliminar")
def eliminar_tabla(datos: DatosTabla, request: Request):
    abierta = conexion(request)
    motor = motor_de(abierta, datos.motor)
    tabla = tabla_de(abierta, motor, datos.bd, datos.esquema, datos.tabla)
    etiqueta = motor.etiqueta_tabla(tabla)
    con_motor(motor, lambda: motor.consultar(
        correr_de(abierta), motor.sql_eliminar_tabla(tabla), datos.bd))
    return {"mensaje": f"La tabla «{etiqueta}» se eliminó."}


# --- Estructura --------------------------------------------------------------------

def leer_columnas(abierta, motor, bd, tabla):
    return con_motor(motor, lambda: motor.columnas(correr_de(abierta), bd,
                                                   tabla))


@router.get("/columnas")
def listar_columnas(request: Request, motor: str, bd: str, esquema: str,
                    tabla: str):
    abierta = conexion(request)
    elegido = motor_de(abierta, motor)
    objeto = tabla_de(abierta, elegido, bd, esquema, tabla)
    columnas = leer_columnas(abierta, elegido, bd, objeto)
    return {"tabla": describir_tabla(elegido, objeto),
            "columnas": columnas,
            "filas": [logica_tablas.fila_columna(elegido, c) for c in columnas],
            "resumen": logica_tablas.resumen_columnas(columnas)}


class DatosEstructura(DatosTabla):
    accion: str                     # agregar, modificar, eliminar, renombrar
    columna: DatosColumna | None = None
    original: str = ""              # nombre de la columna que se modifica
    nuevo_nombre: str = ""          # al renombrar la tabla
    ejecutar: bool = False


@router.post("/estructura")
def estructura(datos: DatosEstructura, request: Request):
    """Cambia la estructura de una tabla, en dos pasos.

    Sin `ejecutar` valida y devuelve el SQL con el texto que lo acompaña,
    para que la página lo muestre y pida confirmación. Con `ejecutar` vuelve
    a armar el mismo SQL desde cero y lo ejecuta.
    """
    abierta = conexion(request)
    motor = motor_de(abierta, datos.motor)
    tabla = tabla_de(abierta, motor, datos.bd, datos.esquema, datos.tabla)
    columnas = leer_columnas(abierta, motor, datos.bd, tabla)
    nombres = logica_tablas.nombres_columnas(columnas)

    if datos.accion == "agregar":
        if datos.columna is None:
            raise ErrorApi(400, "Falta la columna")
        columna = armar(logica_tablas.COLUMNA_VACIA, datos.columna)
        validar_o_error(motor, columna, logica_tablas.COLUMNA_VACIA, nombres,
                        False)
        plan = ("Agregar columna", "Se agregará la columna con este SQL:",
                motor.sql_agregar_columna(tabla, columna), "Columna agregada.",
                columna["nombre"])
    elif datos.accion in ("modificar", "eliminar"):
        original = next((c for c in columnas if c["nombre"] == datos.original),
                        None)
        if original is None:
            raise ErrorApi(404, f"La columna «{datos.original}» ya no existe.")
        if datos.accion == "eliminar":
            plan = ("Eliminar columna",
                    logica_tablas.encabezado_eliminar_columna(original),
                    motor.sql_eliminar_columna(tabla, original),
                    "Columna eliminada.", None)
        else:
            if datos.columna is None:
                raise ErrorApi(400, "Falta la columna")
            nueva = armar(original, datos.columna)
            otras = [n for n in nombres if n != original["nombre"]]
            validar_o_error(motor, nueva, original, otras, True)
            sql = motor.sql_modificar_columna(tabla, original, nueva)
            if sql is None:
                return {"sin_cambios": True,
                        "mensaje": "No se cambió nada en la columna."}
            plan = ("Modificar columna",
                    logica_tablas.encabezado_modificar(original, nueva), sql,
                    "Columna modificada.", nueva["nombre"])
    elif datos.accion == "renombrar":
        nuevo = datos.nuevo_nombre.strip()
        cambia, error = logica_tablas.validar_renombre(motor, tabla.nombre,
                                                       nuevo)
        if not cambia:
            return {"sin_cambios": True, "mensaje": ""}
        if error:
            raise ErrorApi(400, error, "validacion", campo="nombre")
        plan = ("Renombrar tabla", "Se renombrará la tabla con este SQL:",
                motor.sql_renombrar_tabla(tabla, nuevo), "Tabla renombrada.",
                None)
    else:
        raise ErrorApi(400, "Acción desconocida")

    titulo, encabezado, sql, aviso, seleccionar = plan
    if not datos.ejecutar:
        return {"titulo": titulo, "encabezado": encabezado, "sql": sql}
    con_motor(motor, lambda: motor.consultar(correr_de(abierta), sql, datos.bd))
    respuesta = {"mensaje": aviso, "seleccionar": seleccionar}
    if datos.accion == "renombrar":
        respuesta["tabla"] = describir_tabla(
            motor, logica_tablas.tabla_renombrada(tabla, nuevo))
    return respuesta


# --- Filas -------------------------------------------------------------------------

def recordar_lectura(abierta, lectura):
    lecturas = cache(abierta)["lecturas"]
    while len(lecturas) >= LECTURAS_RECORDADAS:
        lecturas.pop(next(iter(lecturas)))
    identificador = secrets.token_urlsafe(9)
    lecturas[identificador] = lectura
    return identificador


def lectura_de(abierta, identificador):
    lectura = cache(abierta)["lecturas"].get(identificador)
    if lectura is None:
        raise ErrorApi(409, "La lista de filas ya no está al día. Vuelva a "
                       "cargarla.", "sin_lectura")
    return lectura


def fila_de(lectura, indice):
    if not 0 <= indice < len(lectura["filas"]):
        raise ErrorApi(409, "Esa fila ya no está en la lista. Vuelva a "
                       "cargarla.", "sin_lectura")
    return lectura["filas"][indice]


def presentar_fila(fila):
    return [logica_filas.texto_visible(v) for v in fila["valores"]]


@router.get("/filas")
def leer_filas(request: Request, motor: str, bd: str, esquema: str,
               tabla: str):
    """Lee las filas (hasta LIMITE_FILAS) y las recuerda con un número.

    La página las pide después de a tramos con /filas/tramo.
    """
    abierta = conexion(request)
    elegido = motor_de(abierta, motor)
    objeto = tabla_de(abierta, elegido, bd, esquema, tabla)
    correr = correr_de(abierta)

    def leer():
        columnas = elegido.columnas(correr, bd, objeto)
        filas, hay_mas = elegido.leer_filas(correr, bd, objeto, columnas)
        return columnas, filas, hay_mas

    columnas, filas, hay_mas = con_motor(elegido, leer)
    identificador = recordar_lectura(abierta, {
        "motor": elegido.clave, "bd": bd, "tabla": objeto,
        "columnas": columnas, "filas": filas})
    return {
        "lectura": identificador,
        "tabla": describir_tabla(elegido, objeto),
        "columnas": [{"nombre": c["nombre"], "tipo": c["tipo"]}
                     for c in columnas],
        "total": len(filas),
        "hay_mas": hay_mas,
        "nota_binarias": (logica_filas.NOTA_BINARIAS
                          if logica_filas.hay_binarias(elegido, columnas)
                          else ""),
        "resumen": logica_filas.resumen(elegido, columnas, filas, hay_mas),
    }


@router.get("/filas/tramo")
def tramo(request: Request, lectura: str, desde: int = 0, cantidad: int = 200):
    datos = lectura_de(conexion(request), lectura)
    desde = max(desde, 0)
    cantidad = min(max(cantidad, 1), 500)
    filas = datos["filas"][desde:desde + cantidad]
    return {"desde": desde, "filas": [presentar_fila(f) for f in filas],
            "hay_mas": desde + len(filas) < len(datos["filas"])}


def campos_de(motor, columnas, fila):
    """Lo que el formulario de la fila muestra por columna."""
    editando = fila is not None
    campos = []
    for indice, columna in enumerate(columnas):
        original = fila["valores"][indice] if editando else None
        claves = logica_filas.modos(columna, editando)
        campos.append({
            "nombre": columna["nombre"], "tipo": columna["tipo"],
            "valor": original, "largo": logica_filas.es_largo(columna, original),
            "modos": [{"clave": c, "etiqueta": logica_filas.MODOS[c]}
                      for c in claves],
            "modo": logica_filas.modo_inicial(columna, original, editando),
        })
    return campos


@router.get("/filas/formulario")
def formulario_fila(request: Request, lectura: str, indice: int = -1):
    """Los campos para agregar (sin índice) o editar una fila."""
    abierta = conexion(request)
    datos = lectura_de(abierta, lectura)
    motor = motor_de(abierta, datos["motor"])
    fila = fila_de(datos, indice) if indice >= 0 else None
    return {"campos": campos_de(motor, datos["columnas"], fila)}


class DatosFila(BaseModel):
    lectura: str
    indice: int = -1
    # Por columna y en orden: [modo, texto escrito]. Un modo None es una
    # columna que calcula el motor.
    entradas: list[list] = []


def entradas_de(datos, columnas):
    if len(datos.entradas) != len(columnas):
        raise ErrorApi(409, "Las columnas de la tabla cambiaron. Vuelva a "
                       "cargar la lista.", "sin_lectura")
    return [(e[0] if e else None, str(e[1]) if len(e) > 1 and e[1] is not None
             else "") for e in datos.entradas]


def ejecutar_fila(abierta, datos, sql, contar):
    motor = motor_de(abierta, datos["motor"])
    filas = con_motor(motor, lambda: motor.consultar(correr_de(abierta), sql,
                                                     datos["bd"]))
    return motor.contar(filas) if contar else None


@router.post("/filas/agregar")
def agregar_fila(datos: DatosFila, request: Request):
    abierta = conexion(request)
    lectura = lectura_de(abierta, datos.lectura)
    motor = motor_de(abierta, lectura["motor"])
    columnas = lectura["columnas"]
    valores = logica_filas.valores(columnas, entradas_de(datos, columnas))
    ejecutar_fila(abierta, lectura,
                  motor.sql_insertar(lectura["tabla"], columnas, valores),
                  False)
    return {"mensaje": "Fila agregada."}


@router.post("/filas/editar")
def editar_fila(datos: DatosFila, request: Request):
    abierta = conexion(request)
    lectura = lectura_de(abierta, datos.lectura)
    motor = motor_de(abierta, lectura["motor"])
    columnas = lectura["columnas"]
    fila = fila_de(lectura, datos.indice)
    cambios = logica_filas.valores(columnas, entradas_de(datos, columnas),
                                   fila)
    if not cambios:
        return {"sin_cambios": True, "mensaje": "No se cambió ningún valor."}
    afectadas = ejecutar_fila(
        abierta, lectura,
        motor.sql_actualizar(lectura["tabla"], columnas, fila, cambios), True)
    if afectadas == 0:
        return {"ninguna": True, "mensaje": logica_filas.SIN_FILAS_AFECTADAS}
    return {"mensaje": "Fila modificada."}


@router.get("/filas/pregunta-eliminar")
def pregunta_eliminar_fila(request: Request, lectura: str, indice: int):
    datos = lectura_de(conexion(request), lectura)
    return {"mensaje": logica_filas.pregunta_eliminar(
        datos["columnas"], fila_de(datos, indice))}


@router.post("/filas/eliminar")
def eliminar_fila(datos: DatosFila, request: Request):
    abierta = conexion(request)
    lectura = lectura_de(abierta, datos.lectura)
    motor = motor_de(abierta, lectura["motor"])
    fila = fila_de(lectura, datos.indice)
    afectadas = ejecutar_fila(
        abierta, lectura,
        motor.sql_eliminar_fila(lectura["tabla"], lectura["columnas"], fila),
        True)
    if afectadas == 0:
        return {"ninguna": True, "mensaje": logica_filas.SIN_FILAS_AFECTADAS}
    return {"mensaje": "Fila eliminada."}


# --- Privilegios --------------------------------------------------------------------

def leer_usuarios(abierta, motor):
    return con_motor(motor, lambda: motor.listar_usuarios(correr_de(abierta)))


def usuario_de(abierta, motor, nombre, host):
    for usuario in leer_usuarios(abierta, motor):
        if usuario["nombre"] == nombre and usuario["host"] == (host or None):
            return usuario
    raise ErrorApi(404, "Ese usuario ya no existe.", "sin_usuario")


@router.get("/usuarios")
def listar_usuarios(request: Request, motor: str):
    abierta = conexion(request)
    elegido = motor_de(abierta, motor)
    return {"usuarios": leer_usuarios(abierta, elegido),
            "privilegios": [{"nombre": p, "descripcion": d}
                            for p, d in elegido.PRIVILEGIOS],
            "nota": elegido.NOTA_PRIVILEGIOS,
            "usa_host": elegido.USA_HOST,
            "hosts": logica_priv.HOSTS_SUGERIDOS,
            "ayuda_host": logica_priv.AYUDA_HOST}


@router.get("/privilegios")
def leer_privilegios(request: Request, motor: str, bd: str, nombre: str,
                     host: str = ""):
    abierta = conexion(request)
    elegido = motor_de(abierta, motor)
    usuario = usuario_de(abierta, elegido, nombre, host)
    actuales = con_motor(elegido, lambda: elegido.leer_privilegios(
        correr_de(abierta), bd, usuario))
    originales = logica_priv.originales(elegido, actuales)
    return {"privilegios": sorted(originales),
            "resumen": logica_priv.resumen(usuario["etiqueta"],
                                           len(originales))}


class DatosPrivilegios(DatosMotor):
    bd: str
    nombre: str
    host: str = ""
    marcados: list[str] = []
    ejecutar: bool = False


@router.post("/privilegios")
def aplicar_privilegios(datos: DatosPrivilegios, request: Request):
    """En dos pasos: sin `ejecutar` devuelve la pregunta; con `ejecutar`
    aplica. En los dos se parte de lo que el usuario tiene ahora."""
    abierta = conexion(request)
    motor = motor_de(abierta, datos.motor)
    usuario = usuario_de(abierta, motor, datos.nombre, datos.host)
    correr = correr_de(abierta)
    actuales = con_motor(motor, lambda: motor.leer_privilegios(correr, datos.bd,
                                                               usuario))
    validos = set(logica_priv.nombres(motor))
    marcados = {p for p in datos.marcados if p in validos}
    agregar, quitar = logica_priv.cambios(
        marcados, logica_priv.originales(motor, actuales))
    if not agregar and not quitar:
        return {"sin_cambios": True, "mensaje": "No hay cambios que aplicar."}
    if not datos.ejecutar:
        return {"pregunta": logica_priv.pregunta_aplicar(
            motor, usuario["etiqueta"], datos.bd, agregar, quitar)}
    con_motor(motor, lambda: motor.aplicar_privilegios(
        correr, datos.bd, usuario, actuales, agregar, quitar))
    return {"mensaje": "Privilegios actualizados."}


class DatosUsuarioBD(DatosMotor):
    nombre: str
    host: str | None = None
    clave: str = ""
    confirmacion: str = ""


@router.post("/usuarios")
def crear_usuario(datos: DatosUsuarioBD, request: Request):
    abierta = conexion(request)
    motor = motor_de(abierta, datos.motor)
    nombre = datos.nombre.strip()
    host = (datos.host or "").strip() if motor.USA_HOST else None
    existentes = [(u["nombre"], u["host"]) for u in leer_usuarios(abierta,
                                                                   motor)]
    error, campo = logica_priv.validar_usuario_nuevo(
        motor, nombre, host, datos.clave, datos.confirmacion, existentes)
    if error:
        raise ErrorApi(400, error, "validacion", campo=campo)
    con_motor(motor, lambda: motor.consultar(
        correr_de(abierta), motor.sql_crear_usuario(nombre, host, datos.clave)))
    etiqueta = logica_priv.etiqueta_usuario(nombre, host)
    return {"mensaje": f"El usuario {etiqueta} se creó correctamente. Marque "
                       "sus privilegios y pulse Aplicar cambios.",
            "nombre": nombre, "host": host}

