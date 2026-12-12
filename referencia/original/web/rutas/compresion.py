"""Compresión y descompresión de archivos del servidor.

Qué motores hay, qué parámetros admite cada formato, cómo se arma y se
valida el comando y cómo se sigue el avance son los de `compresores` y
`logica.compresion`. La página manda la
operación, el formato, los elementos, el destino y lo que hay en cada
control; el comando lo arma siempre este módulo.

La operación puede tardar horas: corre como tarea del servidor
(`web.tareas`), cancelable, y la página sigue su avance (porcentaje, detalle
y cuánto falta). Si se sale de la pantalla, sigue corriendo y se retoma al
volver. Con `tar -v` salen miles de líneas por segundo, así que la tarea no
las guarda: solo el avance y, al final, los avisos que junta la herramienta.

En la vista previa la contraseña aparece tapada con asteriscos; el comando
que se ejecuta lleva la verdadera.
"""

import posixpath

from fastapi import APIRouter, Request
from pydantic import BaseModel

import compresores
from logica import compresion as logica
from logica import permisos
from web.dependencias import ErrorApi, conexion, sesion

router = APIRouter(prefix="/api/compresion")

GRUPO = "compresion"
TAPADA = "********"


def entorno_de(abierta):
    if "compresion" not in abierta.cache:
        abierta.cache["compresion"] = logica.detectar_entorno(
            abierta.ssh_client)
    return abierta.cache["compresion"]


def comprimiendo_de(modo):
    if modo not in ("comprimir", "descomprimir"):
        raise ErrorApi(400, "Operación desconocida")
    return modo == "comprimir"


def formato_de(entorno, comprimiendo, indice):
    formatos = logica.formatos(entorno, comprimiendo)
    if not isinstance(indice, int) or not 0 <= indice < len(formatos):
        raise ErrorApi(400, "Ese formato no está disponible en el servidor.")
    return formatos[indice]


def describir_formatos(entorno, comprimiendo):
    formatos = logica.formatos(entorno, comprimiendo)
    preferido = compresores.formato_preferido(formatos)
    return {"formatos": [{"id": i, "etiqueta": f.etiqueta(entorno)}
                         for i, f in enumerate(formatos)],
            "preferido": formatos.index(preferido) if preferido else None}


def describir_parametro(parametro):
    return {
        "clave": parametro.clave,
        "etiqueta": parametro.etiqueta.rstrip(":"),
        "tipo": parametro.tipo,
        "opciones": [e for e, _ in parametro.opciones],
        "indice": (logica.indice_opcion(parametro)
                   if parametro.tipo == compresores.ELECCION else None),
        "predeterminado": (parametro.predeterminado
                           if parametro.tipo != compresores.ELECCION else None),
        "minimo": parametro.minimo, "maximo": parametro.maximo,
        "ayuda": parametro.ayuda,
    }


@router.get("/entorno")
def entorno(request: Request):
    abierta = conexion(request)
    datos = entorno_de(abierta)
    if not compresores.hay_motores(datos):
        raise ErrorApi(404, logica.SIN_MOTORES, "sin_motores")
    return {"comprimir": describir_formatos(datos, True),
            "descomprimir": describir_formatos(datos, False)}


@router.get("/parametros")
def parametros(request: Request, modo: str, formato: int):
    abierta = conexion(request)
    datos = entorno_de(abierta)
    comprimiendo = comprimiendo_de(modo)
    elegido = formato_de(datos, comprimiendo, formato)
    return {"parametros": [describir_parametro(p) for p in
                           logica.parametros(elegido, datos, comprimiendo)],
            "cifrado": elegido.soporta_cifrado,
            "aviso_clave": logica.AVISO_CLAVE_VISIBLE}


class DatosOperacion(BaseModel):
    modo: str
    formato: int
    elementos: list[str] = []
    destino: str = ""
    crudos: dict = {}
    cifrar: bool = False
    clave: str = ""
    repetida: str | None = None
    root: bool = False


class Operacion:
    """Lo que pidió la página, ya leído y resuelto contra el servidor."""

    def __init__(self, abierta, datos):
        self.entorno = entorno_de(abierta)
        self.comprimiendo = comprimiendo_de(datos.modo)
        self.formato = formato_de(self.entorno, self.comprimiendo,
                                  datos.formato)
        self.elementos = [e for e in datos.elementos if e.strip()]
        if not self.comprimiendo:
            self.elementos = self.elementos[:1]
        self.destino = datos.destino.strip()
        self.parametros = logica.parametros(self.formato, self.entorno,
                                            self.comprimiendo)
        self.cifrar = self.formato.soporta_cifrado and datos.cifrar
        self.valores = logica.valores_desde(
            self.parametros, datos.crudos,
            datos.cifrar if self.formato.soporta_cifrado else None)
        self.clave = datos.clave if self.cifrar else None
        self.repetida = datos.repetida

    def comando(self, clave=None):
        return logica.construir_comando(
            self.entorno, self.formato, self.comprimiendo, self.elementos,
            self.destino, self.valores, clave)


@router.post("/vista")
def vista(datos: DatosOperacion, request: Request):
    """La vista previa: el comando (con la contraseña tapada), la memoria y
    el destino que se propone."""
    abierta = conexion(request)
    op = Operacion(abierta, datos)
    respuesta = {
        "comando": op.comando(TAPADA if op.cifrar and op.clave else op.clave),
        "memoria": logica.texto_memoria(op.entorno, op.formato,
                                        op.comprimiendo, op.valores),
        "destino_propuesto": "", "guardar_como": None,
    }
    if op.elementos:
        respuesta["destino_propuesto"] = logica.destino_propuesto(
            op.elementos, op.formato, op.entorno, op.comprimiendo)
        if op.comprimiendo:
            carpeta, nombre = logica.partes_guardar_como(
                op.destino, logica.carpeta_de(op.elementos[0]), op.elementos,
                op.formato, op.entorno)
            respuesta["guardar_como"] = {"carpeta": carpeta, "nombre": nombre}
    return respuesta


class DatosReconocer(BaseModel):
    archivo: str


@router.post("/reconocer")
def reconocer(datos: DatosReconocer, request: Request):
    """El formato de un archivo comprimido: por el nombre o, si no, por su
    contenido. `formato` es None si no se reconoce."""
    abierta = conexion(request)
    entorno_ = entorno_de(abierta)
    formatos = logica.formatos(entorno_, False)
    formato = compresores.reconocer(datos.archivo, entorno_)
    por_contenido = False
    if formato not in formatos:
        formato = logica.identificar(abierta.ssh_client, datos.archivo,
                                     entorno_)
        por_contenido = True
    if formato not in formatos:
        return {"formato": None,
                "mensaje": "No se pudo reconocer el formato de '"
                           + posixpath.basename(datos.archivo) + "'.\n\n"
                           "Elíjalo a mano en la lista de formatos."}
    return {"formato": formatos.index(formato),
            "mensaje": ("Formato reconocido por el contenido del archivo: "
                        + formato.etiqueta(entorno_)) if por_contenido else ""}


@router.post("/preparar")
def preparar(datos: DatosOperacion, request: Request):
    """Lo que se comprueba antes de ejecutar.

    Devuelve el primer error, o las preguntas que la página tiene que hacer
    (falta permiso, memoria insuficiente, destino que ya existe) antes de
    ejecutar. Los permisos se miran aquí y no al final: una compresión
    puede tardar horas, y enterarse entonces de que un archivo no se podía
    leer es haberlas perdido.
    """
    abierta = conexion(request)
    op = Operacion(abierta, datos)
    if not op.elementos:
        raise ErrorApi(400, "Elija primero sobre qué hay que trabajar",
                       "validacion", campo="elementos")
    if not op.destino:
        raise ErrorApi(400, "Indique el destino", "validacion",
                       campo="destino")
    error = logica.validar(op.formato, op.comprimiendo, op.destino,
                           op.valores, op.cifrar, op.clave,
                           op.repetida if op.comprimiendo else None)
    if error:
        raise ErrorApi(400, error, "validacion")
    existe = op.comprimiendo and logica.destino_existe(abierta.ssh_client,
                                                       op.destino)
    comprobacion = permisos.Resultado()
    if not datos.root:
        comprobacion = permisos.comprobar(
            abierta.correr,
            permisos.para_comprimir(op.elementos, op.destino)
            if op.comprimiendo
            else permisos.para_descomprimir(op.elementos[0], op.destino),
            permisos.LIMITE_LARGA)
    return {"permiso": None if comprobacion.ok else (
                comprobacion.texto() + "\n\n¿Desea ejecutarla con "
                "privilegios de root?"),
            "permiso_incompleto": comprobacion.agotado,
            "memoria": logica.aviso_memoria(op.entorno, op.formato,
                                            op.comprimiendo, op.valores),
            "existe": ("Ya hay algo en '" + op.destino + "'.\n\n¿Desea "
                       "reemplazarlo?") if existe else None}


@router.post("/ejecutar")
def ejecutar(datos: DatosOperacion, request: Request):
    actual = sesion(request)
    abierta = conexion(request)
    op = Operacion(abierta, datos)
    if not op.elementos or not op.destino:
        raise ErrorApi(400, "Faltan datos para ejecutar", "validacion")
    error = logica.validar(op.formato, op.comprimiendo, op.destino,
                           op.valores, op.cifrar, op.clave,
                           op.repetida if op.comprimiendo else None)
    if error:
        raise ErrorApi(400, error, "validacion")
    # Primero va con la identidad del usuario conectado; root solo si se
    # pidió al reintentar, después de que el servidor negara el permiso. La elevación se
    # consigue antes: desde el hilo de la tarea no se puede preguntar.
    if datos.root:
        abierta.exigir_root()

    cmd = op.comando(op.clave)
    medicion = logica.medicion(op.entorno, op.formato, op.comprimiendo,
                               op.elementos, op.clave)
    titulo = ("Comprimir en " if op.comprimiendo
              else "Descomprimir en ") + op.destino

    def trabajo(tarea):
        tarea.progreso = {"porcentaje": None, "detalle": "Empezando…",
                          "ultima": "", "midiendo": False}

        def notificar(porcentaje, detalle, ultima):
            tarea.progreso = {"porcentaje": porcentaje, "detalle": detalle,
                              "ultima": ultima[:300], "midiendo": False}

        def al_medir():
            tarea.progreso = {"porcentaje": None, "midiendo": True,
                              "detalle": "Calculando el tamaño de lo que hay "
                                         "que procesar…", "ultima": ""}

        ejecucion = logica.Ejecucion(
            abierta.ssh_client, cmd, datos.root, abierta.sudo_password,
            medicion, notificar=notificar, al_medir=al_medir)
        # Cancelar la tarea corta el canal de esta ejecución.
        ejecucion.cancelacion = tarea.cancelacion
        resultado = ejecucion()
        desenlace = ejecucion.desenlace(resultado, op.formato)
        if desenlace in (logica.EXITO, logica.CON_AVISOS):
            # El último aviso del seguidor puede ser de antes del final.
            tarea.progreso = dict(tarea.progreso or {}, porcentaje=100,
                                  detalle="100 %")
        return {"desenlace": desenlace,
                "exito": logica.mensaje_exito(op.comprimiendo, op.destino),
                "problemas": ejecucion.problemas(resultado),
                "codigo": resultado.exit_status}

    tarea = actual.tareas.lanzar(GRUPO, titulo, trabajo, cancelable=True)
    return {"tarea": tarea.describir()}
