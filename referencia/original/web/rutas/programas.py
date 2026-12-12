"""Administrador de programas.

Qué se ejecuta, cómo se lee y qué se le dice al usuario sale de
`logica.programas` y `paquetes`.

- Cargar la lista y operar (instalar, desinstalar, purgar) son tareas en
  segundo plano (`web.tareas`): la página las sigue y ve la salida del
  gestor en vivo.
- La lista completa (decenas de miles de paquetes) queda en el servidor, en
  la caché de la conexión. La página pide solo lo que coincide con la
  búsqueda, de a tramos, y el filtro es en memoria.
"""

from fastapi import APIRouter, Request
from pydantic import BaseModel

from logica import programas as logica
from web.dependencias import ErrorApi, conexion, sesion

router = APIRouter(prefix="/api/programas")

GRUPO = "paquetes"
MAXIMO_TRAMO = 500


def lista(abierta):
    datos = abierta.cache.get("paquetes")
    if datos is None:
        raise ErrorApi(409, "La lista de paquetes todavía no está cargada.",
                       "sin_lista")
    return datos


def registro_de(datos, nombre):
    registro = datos["indice"].get(nombre)
    if registro is None:
        raise ErrorApi(404, f"No se encontró el paquete «{nombre}» en la "
                       "lista. Actualícela.", "sin_paquete")
    return registro


# --- Carga de la lista ------------------------------------------------------

class DatosCargar(BaseModel):
    recargar: bool = False


@router.post("/cargar")
def cargar(datos: DatosCargar, request: Request):
    actual = sesion(request)
    abierta = conexion(request)
    if not datos.recargar and "paquetes" in abierta.cache:
        return {"listo": True}
    actual.tareas.exigir_libre(GRUPO)

    def trabajo(tarea):
        tarea.agregar("Identificando el gestor de paquetes del servidor...")
        gestor = logica.detectar_gestor(abierta.ssh_client)
        if gestor is None:
            raise RuntimeError(logica.SIN_GESTOR)
        tarea.agregar(f"Gestor: {gestor.etiqueta}. Leyendo la lista de "
                      "paquetes instalados y del repositorio...")
        registros, aviso = logica.listar(abierta.ssh_client, gestor)
        abierta.cache["paquetes"] = {
            "gestor": gestor, "registros": registros, "aviso": aviso,
            "indice": {r["nombre"]: r for r in registros},
        }
        resumen = logica.resumen_listado(registros, aviso)
        tarea.agregar(resumen)
        return {"resumen": resumen}

    tarea = actual.tareas.lanzar(GRUPO, "Cargando la lista de paquetes",
                                 trabajo)
    return {"tarea": tarea.describir()}


# --- Consulta ---------------------------------------------------------------

@router.get("")
def buscar(request: Request, texto: str = "", modo: int = logica.TODOS,
           desde: int = 0, cantidad: int = 200):
    """Los paquetes que coinciden con la búsqueda, de a tramos."""
    abierta = conexion(request)
    datos = lista(abierta)
    if modo not in (logica.TODOS, logica.INSTALADOS, logica.DISPONIBLES):
        modo = logica.TODOS
    desde = max(desde, 0)
    cantidad = min(max(cantidad, 1), MAXIMO_TRAMO)

    visibles = logica.filtrar(datos["registros"], texto, modo)
    tramo = visibles[desde:desde + cantidad]
    gestor = datos["gestor"]
    return {
        "gestor": gestor.etiqueta,
        "etiqueta_origen": gestor.ETIQUETA_ORIGEN,
        "resumen_lista": logica.resumen_listado(datos["registros"],
                                                datos["aviso"]),
        "resumen": logica.resumen_visibles(visibles),
        "coincidencias": len(visibles),
        "desde": desde,
        "filas": tramo,
        "hay_mas": desde + len(tramo) < len(visibles),
    }


@router.get("/detalle")
def detalle(request: Request, nombre: str):
    abierta = conexion(request)
    datos = lista(abierta)
    registro = registro_de(datos, nombre)
    gestor = datos["gestor"]
    _, resultado = logica.consultar_detalle(abierta.ssh_client, gestor,
                                            registro)
    instalar, desinstalar, purgar = logica.acciones_posibles(gestor, registro)
    return {"nombre": nombre, "estado": registro["estado"],
            "texto": logica.texto_detalle(gestor, resultado),
            "acciones": {"instalar": instalar, "desinstalar": desinstalar,
                         "purgar": purgar}}


# --- Operaciones --------------------------------------------------------------

class DatosQuitar(BaseModel):
    nombre: str
    purgar: bool = False


def comprobar_quitar(datos, gestor, registro, purgar):
    titulo = "Purgar configuración" if purgar else "Desinstalar"
    if purgar and not gestor.soporta_purga:
        raise ErrorApi(400, gestor.aviso_purga, "sin_purga")
    _, desinstalar, purgable = logica.acciones_posibles(gestor, registro)
    if not (purgable if purgar else desinstalar):
        raise ErrorApi(400, f"«{registro['nombre']}» no está instalado.",
                       "no_aplica")
    return titulo


@router.post("/simular")
def simular(datos: DatosQuitar, request: Request):
    """Qué se llevaría por delante desinstalar o purgar, antes de hacerlo."""
    actual = sesion(request)
    abierta = conexion(request)
    actual.tareas.exigir_libre(GRUPO)
    cache = lista(abierta)
    gestor = cache["gestor"]
    registro = registro_de(cache, datos.nombre)
    comprobar_quitar(datos, gestor, registro, datos.purgar)
    abierta.exigir_root()

    cmd = gestor.cmd_simular(datos.nombre, datos.purgar)
    if cmd is None:
        return {"afectados": None,
                "mensaje": logica.mensaje_confirmacion(datos.nombre,
                                                       datos.purgar)}

    resultado = abierta.correr(cmd, True, timeout=logica.TIMEOUT_LISTA)
    afectados, estado, encabezado = logica.interpretar_simulacion(
        gestor, datos.nombre, resultado)
    if afectados is None:
        return {"bloqueado": True, "estado": estado, "encabezado": encabezado,
                "texto": logica.texto_resultado(resultado)}
    return {"afectados": afectados,
            "mensaje": logica.mensaje_confirmacion(datos.nombre, datos.purgar,
                                                   afectados)}


class DatosOperar(BaseModel):
    accion: str             # instalar, desinstalar o purgar
    nombre: str


@router.post("/operar")
def operar(datos: DatosOperar, request: Request):
    actual = sesion(request)
    abierta = conexion(request)
    actual.tareas.exigir_libre(GRUPO)
    cache = lista(abierta)
    gestor = cache["gestor"]
    registro = registro_de(cache, datos.nombre)
    nombre = datos.nombre

    if datos.accion == "instalar":
        if not logica.acciones_posibles(gestor, registro)[0]:
            raise ErrorApi(400, f"«{nombre}» ya está instalado.", "no_aplica")
        cmd = gestor.cmd_instalar(nombre)
        titulo = "Instalación de " + nombre
        descripcion = ("Instalando «" + nombre + "». Esto puede tardar "
                       "varios minutos...")
    elif datos.accion in ("desinstalar", "purgar"):
        purgar = datos.accion == "purgar"
        base = comprobar_quitar(datos, gestor, registro, purgar)
        cmd = gestor.cmd_desinstalar(nombre, purgar)
        titulo = base + " - " + nombre
        descripcion = base + " «" + nombre + "»..."
    else:
        raise ErrorApi(400, "Acción desconocida")
    abierta.exigir_root()

    def trabajo(tarea):
        tarea.agregar(descripcion)
        resultado = abierta.correr_en_vivo(cmd, True, al_llegar=tarea.agregar,
                                           timeout=logica.TIMEOUT_OPERACION)
        # La lista cambió aunque la operación haya fallado: puede haber
        # quedado a medias. La página la vuelve a pedir.
        abierta.cache.pop("paquetes", None)
        return {"ok": resultado.ok,
                "estado": logica.estado_operacion(titulo, resultado),
                "encabezado": logica.encabezado_operacion(resultado)}

    tarea = actual.tareas.lanzar(GRUPO, titulo, trabajo)
    return {"tarea": tarea.describir()}
