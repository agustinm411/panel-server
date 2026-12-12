"""Servidor: administración de discos.

Qué se ejecuta y cómo se lee sale de `logica.discos`.

- La lista es una consulta corta y sin root, en la misma petición.
- Reconocer cambios, montar y desmontar van como root y terminan en
  segundos: también en la misma petición.
- Ampliar y formatear son tareas en segundo plano (`web.tareas`): revisar
  un ext4 sin montar o formatear un disco grande puede tardar, y la página
  ve la salida en vivo.

Antes de montar, desmontar, ampliar o formatear se vuelve a leer el estado
de los discos: lo que diga la página solo indica qué dispositivo se eligió.
Al formatear, además, tiene que coincidir con lo que la página mostró.
"""

from fastapi import APIRouter, Request
from pydantic import BaseModel

from logica import discos as logica
from web.dependencias import ErrorApi, conexion, sesion

router = APIRouter(prefix="/api/servidor/discos")

GRUPO = "discos"


def fuera_de_contenedor(abierta):
    contenedor = abierta.contenedor()
    if contenedor is not None:
        raise ErrorApi(409, logica.aviso_contenedor(contenedor.nombre),
                       "en_contenedor")


def leer(abierta):
    resultado = abierta.correr(logica.COMANDO, timeout=logica.TIMEOUT)
    lectura = logica.leer(resultado.stdout)
    if lectura["lsblk_falla"]:
        detalle = lectura["lsblk"] or resultado.message
        raise ErrorApi(502, "No se pudo leer la lista de discos (lsblk)."
                       + (" " + detalle if detalle else ""))
    return lectura


def validar(funcion, *argumentos):
    """Corre una función de `logica` que avisa con ValueError."""
    try:
        return funcion(*argumentos)
    except ValueError as e:
        raise ErrorApi(400, str(e), "validacion") from None


def publicas(lectura):
    return {"filas": lectura["filas"]}


def escribir_fstab(abierta, texto):
    return abierta.correr(logica.ESCRIBIR_FSTAB, True, stdin_text=texto,
                          timeout=logica.TIMEOUT)


def salida_de(comando, resultado):
    texto = (resultado.stdout + resultado.stderr).strip()
    return f"$ {comando}" + (f"\n{texto}" if texto else "")


# --- Lista y reconocer cambios ------------------------------------------------

@router.get("")
def listar(request: Request):
    abierta = conexion(request)
    contenedor = abierta.contenedor()
    if contenedor is not None:
        return {"aviso": logica.aviso_contenedor(contenedor.nombre),
                "filas": []}
    return {"aviso": None, **publicas(leer(abierta))}


@router.post("/reconocer")
def reconocer(request: Request):
    actual = sesion(request)
    abierta = conexion(request)
    fuera_de_contenedor(abierta)
    actual.tareas.exigir_libre(GRUPO)
    abierta.exigir_root()
    antes = leer(abierta)
    resultado = abierta.correr(logica.RECONOCER, True,
                               timeout=logica.TIMEOUT_RECONOCER)
    despues = leer(abierta)
    cambios = logica.diferencias(antes["filas"], despues["filas"])
    if cambios:
        mensaje = ("Cambios: " + "; ".join(cambios) + ". Para usar el "
                   "espacio nuevo, elija la partición y pulse Ampliar.")
    else:
        mensaje = ("No cambió ningún disco. Si acaba de agrandarlo en la "
                   "consola, espere unos segundos y vuelva a intentarlo.")
    return {"mensaje": mensaje,
            "salida": (resultado.stdout + resultado.stderr).strip(),
            **publicas(despues)}


# --- Ampliar --------------------------------------------------------------------

class DatosDisco(BaseModel):
    dispositivo: str


def preparar_ampliar(abierta, datos):
    lectura = leer(abierta)
    fila = validar(logica.buscar, lectura, datos.dispositivo)
    pasos, avisos = validar(logica.plan_ampliar, fila,
                            lectura["herramientas"])
    return fila, pasos, avisos


@router.post("/ampliar/vista-previa")
def vista_previa_ampliar(datos: DatosDisco, request: Request):
    abierta = conexion(request)
    fuera_de_contenedor(abierta)
    fila, pasos, avisos = preparar_ampliar(abierta, datos)
    return {"titulo": f"Ampliar {fila['ruta']}",
            "comandos": [comando for _, comando, _ in pasos],
            "avisos": avisos}


@router.post("/ampliar")
def ampliar(datos: DatosDisco, request: Request):
    actual = sesion(request)
    abierta = conexion(request)
    fuera_de_contenedor(abierta)
    actual.tareas.exigir_libre(GRUPO)
    fila, pasos, _ = preparar_ampliar(abierta, datos)
    abierta.exigir_root()
    titulo = f"Ampliación de {fila['ruta']}"
    guion = logica.guion(pasos)

    def trabajo(tarea):
        resultado = abierta.correr_en_vivo(guion, True,
                                           al_llegar=tarea.agregar,
                                           timeout=logica.TIMEOUT_AMPLIAR)
        if resultado.ok:
            estado = f"{titulo}: terminada."
            encabezado = "El disco se amplió correctamente."
        else:
            estado = f"{titulo}: falló."
            encabezado = (f"La ampliación falló (código "
                          f"{resultado.exit_status}). La salida dice por qué.")
        return {"ok": resultado.ok, "estado": estado,
                "encabezado": encabezado}

    tarea = actual.tareas.lanzar(GRUPO, titulo, trabajo)
    return {"tarea": tarea.describir()}


# --- Montar ---------------------------------------------------------------------

class DatosMontar(BaseModel):
    dispositivo: str
    punto: str = ""
    solo_lectura: bool = False
    al_arrancar: bool = False


def preparar_montar(abierta, datos):
    lectura = leer(abierta)
    fila = validar(logica.buscar, lectura, datos.dispositivo)
    punto = validar(logica.validar_punto, datos.punto)
    estado = abierta.correr(logica.comprobar_punto(punto),
                            timeout=logica.TIMEOUT).stdout
    comandos, avisos, linea = validar(
        logica.plan_montar, fila, punto, datos.solo_lectura,
        datos.al_arrancar, lectura, estado)
    return lectura, fila, punto, comandos, avisos, linea


@router.post("/montar/vista-previa")
def vista_previa_montar(datos: DatosMontar, request: Request):
    abierta = conexion(request)
    fuera_de_contenedor(abierta)
    _, fila, punto, comandos, avisos, linea = preparar_montar(abierta, datos)
    if linea:
        comandos = comandos + [f"# Línea nueva en /etc/fstab:\n{linea}"]
    return {"titulo": f"Montar {fila['ruta']} en {punto}",
            "comandos": comandos, "avisos": avisos}


@router.post("/montar")
def montar(datos: DatosMontar, request: Request):
    actual = sesion(request)
    abierta = conexion(request)
    fuera_de_contenedor(abierta)
    actual.tareas.exigir_libre(GRUPO)
    abierta.exigir_root()
    lectura, fila, punto, comandos, _, linea = preparar_montar(abierta, datos)

    salida = []
    for comando in comandos:
        resultado = abierta.correr(comando, True, timeout=logica.TIMEOUT)
        salida.append(salida_de(comando, resultado))
        if not resultado.ok:
            raise ErrorApi(400, f"No se pudo montar {fila['ruta']}: "
                           + (resultado.message or "error desconocido"),
                           "fallo", salida="\n".join(salida))

    mensaje = f"{fila['ruta']} quedó montado en {punto}."
    if linea:
        nuevo = logica.agregar_fstab(lectura["fstab"], linea)
        resultado = escribir_fstab(abierta, nuevo)
        salida.append(salida_de("Agregar a /etc/fstab: " + linea, resultado))
        if resultado.ok:
            mensaje += " Se montará también al arrancar."
        else:
            mensaje += (" Pero no se pudo agregar a /etc/fstab, así que no "
                        "se montará al arrancar: "
                        + (resultado.message or "error desconocido"))
    return {"mensaje": mensaje, "salida": "\n".join(salida),
            **publicas(leer(abierta))}


# --- Desmontar ------------------------------------------------------------------

class DatosDesmontar(BaseModel):
    dispositivo: str
    quitar_fstab: bool = False


@router.post("/desmontar")
def desmontar(datos: DatosDesmontar, request: Request):
    actual = sesion(request)
    abierta = conexion(request)
    fuera_de_contenedor(abierta)
    actual.tareas.exigir_libre(GRUPO)
    abierta.exigir_root()
    lectura = leer(abierta)
    fila = validar(logica.buscar, lectura, datos.dispositivo)
    comando = validar(logica.comando_desmontar, fila)
    punto = fila["punto"]

    resultado = abierta.correr(comando, True, timeout=logica.TIMEOUT)
    salida = [salida_de(comando, resultado)]
    if not resultado.ok:
        mensaje = (f"No se pudo desmontar {punto}: "
                   + (resultado.message or "error desconocido"))
        if logica.ocupado(resultado):
            procesos = abierta.correr(logica.comando_ocupado(punto), True,
                                      timeout=logica.TIMEOUT).stdout.strip()
            mensaje = (f"No se pudo desmontar {punto}: está en uso. Cierre "
                       "los programas que lo usan y vuelva a intentarlo.")
            if procesos:
                mensaje += "\n\nLo están usando:\n" + procesos
                salida.append(procesos)
        raise ErrorApi(400, mensaje, "fallo", salida="\n".join(salida))

    mensaje = f"{punto} quedó desmontado."
    if datos.quitar_fstab:
        nuevo, quitadas = logica.quitar_fstab(lectura["fstab"], fila, punto)
        if quitadas:
            resultado = escribir_fstab(abierta, nuevo)
            salida.append(salida_de("Quitar de /etc/fstab: "
                                    + " | ".join(quitadas), resultado))
            if resultado.ok:
                mensaje += " Se quitó de /etc/fstab."
            else:
                mensaje += (" Pero no se pudo quitar de /etc/fstab: "
                            + (resultado.message or "error desconocido"))
        else:
            mensaje += " No figuraba en /etc/fstab."
    return {"mensaje": mensaje, "salida": "\n".join(salida),
            **publicas(leer(abierta))}


# --- Formatear ------------------------------------------------------------------

class Visto(BaseModel):
    """Lo que la página mostraba del dispositivo al elegirlo."""
    fs: str = ""
    uuid: str = ""
    tamano: int = 0


class DatosFormatear(BaseModel):
    dispositivo: str
    fs: str
    etiqueta: str = ""
    confirmacion: str = ""
    visto: Visto


def preparar_formatear(abierta, datos):
    lectura = leer(abierta)
    fila = validar(logica.buscar, lectura, datos.dispositivo)
    pasos, avisos, fstab, quitadas = validar(
        logica.plan_formatear, fila, datos.fs, datos.etiqueta,
        datos.confirmacion, datos.visto.model_dump(), lectura,
        lectura["herramientas"])
    return fila, pasos, avisos, fstab, quitadas


@router.post("/formatear/vista-previa")
def vista_previa_formatear(datos: DatosFormatear, request: Request):
    abierta = conexion(request)
    fuera_de_contenedor(abierta)
    fila, pasos, avisos, _, quitadas = preparar_formatear(abierta, datos)
    comandos = [comando for _, comando, _ in pasos]
    if quitadas:
        comandos = (["# Líneas que se quitan de /etc/fstab:"] + quitadas
                    + comandos)
    return {"titulo": f"Formatear {fila['ruta']} como {datos.fs}",
            "comandos": comandos, "avisos": avisos}


@router.post("/formatear")
def formatear(datos: DatosFormatear, request: Request):
    actual = sesion(request)
    abierta = conexion(request)
    fuera_de_contenedor(abierta)
    actual.tareas.exigir_libre(GRUPO)
    fila, pasos, _, fstab, quitadas = preparar_formatear(abierta, datos)
    abierta.exigir_root()
    titulo = f"Formateo de {fila['ruta']}"
    guion = logica.guion(pasos)

    def trabajo(tarea):
        # El fstab primero: si no se puede corregir, no se formatea y la
        # línea sigue apuntando a un disco que existe.
        if fstab is not None:
            tarea.agregar(">> Quitar de /etc/fstab: " + " | ".join(quitadas))
            resultado = escribir_fstab(abierta, fstab)
            for linea in (resultado.stdout + resultado.stderr).splitlines():
                tarea.agregar(linea)
            if not resultado.ok:
                return {"ok": False, "estado": f"{titulo}: falló.",
                        "encabezado": "No se pudo quitar el dispositivo de "
                                      "/etc/fstab, así que no se formateó. "
                                      "La salida dice por qué."}
        resultado = abierta.correr_en_vivo(guion, True,
                                           al_llegar=tarea.agregar,
                                           timeout=logica.TIMEOUT_AMPLIAR)
        if resultado.ok:
            estado = f"{titulo}: terminado."
            encabezado = (f"{fila['ruta']} quedó formateado como {datos.fs}. "
                          "Para usarlo, elíjalo y pulse Montar.")
        else:
            estado = f"{titulo}: falló."
            encabezado = (f"El formateo falló (código "
                          f"{resultado.exit_status}). La salida dice por qué.")
        return {"ok": resultado.ok, "estado": estado,
                "encabezado": encabezado}

    tarea = actual.tareas.lanzar(GRUPO, titulo, trabajo)
    return {"tarea": tarea.describir()}
