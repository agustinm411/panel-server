"""Administrador de archivos.

Los comandos y los textos son los de `logica.archivos` y `logica.listado`, y
la transferencia la de `transferencia` y `sftp_contenedor`.

- Cuando falta permiso, la API no pregunta: responde `falta_permiso` y la
  página ofrece reintentar como root. Los permisos se comprueban antes de
  empezar (ver `logica.permisos`): copiar una carpeta grande y enterarse al
  final de que un archivo no se podía leer es tiempo perdido. Si para eso hace falta elevar, la API
  responde `necesita_root` y la página pide la contraseña de sudo.
- Un archivo se edita en un cuadro de texto del navegador. Al guardar, la
  página manda el texto junto con la firma (fecha y tamaño) que tenía el
  archivo al abrirlo; si en el servidor cambió desde entonces, se avisa del
  conflicto antes de pisarlo.
"""

import os
import posixpath
import re
import shlex
import shutil
import stat
import tarfile
import tempfile
import urllib.parse
import zipfile

import paramiko
from fastapi import APIRouter, File, Form, Request, UploadFile
from fastapi.responses import FileResponse, StreamingResponse
from pydantic import BaseModel
from starlette.background import BackgroundTask

import command
import edicion
import transferencia
from logica import archivos as logica
from logica import listado
from logica import permisos as acceso
from web import config
from web.dependencias import ErrorApi, conexion, sesion
from web.sesiones import NecesitaRoot, descartar

router = APIRouter(prefix="/api/archivos")

MODO_VALIDO = re.compile(r"^[0-7]{3,4}$")

BLOQUE = 64 * 1024


# --- Ejecución con reintento como root ------------------------------------

def ejecutar(abierta, cmd, como_root, error):
    """Corre el comando; si faltó permiso y no se era root, lo dice.

    Devuelve el resultado, haya salido bien o no. `falta_permiso` sale como
    ErrorApi para que la página pregunte si reintentar como root.
    """
    resultado = abierta.correr(cmd, como_root)
    if (not resultado.ok and not como_root and not abierta.es_root()
            and listado.falta_permiso(resultado)):
        raise ErrorApi(403, f"{error}.\n\n{resultado.message}",
                       "falta_permiso",
                       pregunta="¿Desea reintentarlo con privilegios de root?")
    return resultado


def exigir_permisos(abierta, como_root, comprobaciones, error,
                    limite=acceso.LIMITE_CORTA):
    """Antes de empezar: si sin root no se va a poder, lo dice ya.

    Sale como `falta_permiso`, igual que si hubiera fallado el comando, así
    que la página pregunta lo mismo y reintenta como root.
    """
    if como_root or abierta.es_root():
        return
    comprobacion = acceso.comprobar(abierta.correr, comprobaciones, limite)
    if not comprobacion.ok:
        raise ErrorApi(403, f"{error}.\n\n{comprobacion.texto()}",
                       "falta_permiso",
                       pregunta="¿Desea hacerlo con privilegios de root?")


def exigir_ok(resultado, herramienta=None):
    if not resultado.ok:
        raise ErrorApi(400, logica.mensaje_fallo(resultado, herramienta),
                       "fallo")


def error_sftp(abierta, error, titulo):
    """SFTP no pasa por `correr`, así que la caída llega cruda de paramiko."""
    if not abierta.activa():
        abierta.olvidar_elevacion()
        return ErrorApi(409, command.CONEXION_PERDIDA, "conexion_perdida")
    if isinstance(error, PermissionError):
        return ErrorApi(403, f"{titulo}: no tiene permiso. Las transferencias "
                        "usan la identidad del usuario conectado, sin "
                        "privilegios de root.", "sin_permiso_sftp")
    return ErrorApi(400, f"{titulo}: {logica.detalle_error(abierta.ssh_client, error)}",
                    "fallo")


def validar_rutas(rutas):
    if not rutas:
        raise ErrorApi(400, "Seleccione al menos un archivo o carpeta")
    if any(not r or "\0" in r for r in rutas):
        raise ErrorApi(400, "Hay una ruta vacía o inválida")


# --- Listado --------------------------------------------------------------

def presentar(entrada):
    """Una entrada del listado con los textos que muestra la tabla."""
    return {**entrada,
            "navegable": listado.es_navegable(entrada),
            "tipo_texto": listado.descripcion_tipo(entrada),
            "tamano_texto": ("" if entrada["tipo"] == "d"
                             else listado.tamano_legible(entrada["tamano"]))}


@router.get("")
def listar(request: Request, ruta: str = ".", root: bool = False):
    abierta = conexion(request)
    resultado = ejecutar(abierta, listado.comando_listar(ruta or "."), root,
                         "No se pudo abrir la carpeta")

    destino, salto, registros = resultado.stdout.partition("\n")
    if not salto:
        raise ErrorApi(400, resultado.message or
                       f"No se pudo abrir '{ruta}' (código "
                       f"{resultado.exit_status})", "fallo")

    ruta_real = destino.strip() or "/"
    entradas = [presentar(e) for e in listado.parsear(registros)]
    return {
        "ruta": ruta_real,
        "entradas": entradas,
        "aviso": "" if resultado.ok else resultado.stderr.strip(),
        "como_root": root or abierta.es_root(),
    }


@router.get("/tamano")
def tamano(request: Request, ruta: str, root: bool = False):
    """Lo que ocupa una carpeta. La página lo pide aparte, después de listar,
    porque recorrer el árbol puede tardar (hasta `LIMITE_TAMANO`).

    Que falte permiso no se pregunta: el total sale marcado como parcial.
    """
    abierta = conexion(request)
    validar_rutas([ruta])
    resultado = abierta.correr(listado.comando_tamano(ruta), root,
                               timeout=listado.LIMITE_TAMANO + 15)
    return listado.leer_tamano(resultado)


@router.get("/nombres")
def nombres(request: Request):
    """Cuentas y grupos del servidor, para sugerir en Cambiar propietario."""
    abierta = conexion(request)
    return {"usuarios": sorted(logica.leer_nombres(abierta.correr_o_none,
                                                   "passwd")),
            "grupos": sorted(logica.leer_nombres(abierta.correr_o_none,
                                                 "group"))}


# --- Operaciones con comandos ---------------------------------------------

class DatosPegar(BaseModel):
    origenes: list[str]
    destino: str
    cortar: bool = False
    root: bool = False


@router.post("/pegar")
def pegar(datos: DatosPegar, request: Request):
    abierta = conexion(request)
    validar_rutas(datos.origenes + [datos.destino])
    exigir_permisos(abierta, datos.root,
                    acceso.para_pegar(datos.origenes, datos.destino,
                                        datos.cortar),
                    logica.error_pegar(datos.cortar))
    resultado = ejecutar(abierta,
                         logica.cmd_pegar(datos.origenes, datos.destino,
                                          datos.cortar),
                         datos.root, logica.error_pegar(datos.cortar))
    exigir_ok(resultado)
    return {"mensaje": logica.aviso_pegado(len(datos.origenes), datos.cortar,
                                           datos.destino)}


class DatosEliminar(BaseModel):
    rutas: list[str]
    root: bool = False


@router.post("/eliminar")
def eliminar(datos: DatosEliminar, request: Request):
    abierta = conexion(request)
    validar_rutas(datos.rutas)
    exigir_permisos(abierta, datos.root, acceso.para_eliminar(datos.rutas),
                    "No se pueden eliminar los elementos")
    resultado = ejecutar(abierta, logica.cmd_eliminar(datos.rutas),
                         datos.root, "No se pudieron eliminar los elementos")
    exigir_ok(resultado, "rm")
    return {"mensaje": logica.elementos(len(datos.rutas), "eliminado")}


class DatosPermisos(BaseModel):
    rutas: list[str]
    modo: str
    recursivo: bool = False
    root: bool = False


@router.post("/permisos")
def permisos(datos: DatosPermisos, request: Request):
    abierta = conexion(request)
    validar_rutas(datos.rutas)
    if not MODO_VALIDO.match(datos.modo):
        raise ErrorApi(400, "El modo debe ser un número octal de 3 o 4 cifras")
    exigir_permisos(abierta, datos.root,
                    acceso.para_cambiar_modo(datos.rutas, datos.recursivo),
                    "No se pueden cambiar los permisos")
    resultado = ejecutar(abierta,
                         logica.cmd_permisos(datos.modo, datos.recursivo,
                                             datos.rutas),
                         datos.root, "No se pudieron cambiar los permisos")
    exigir_ok(resultado)
    return {"mensaje": f"Permisos cambiados a {datos.modo}"}


class DatosPropietario(BaseModel):
    rutas: list[str]
    usuario: str = ""
    grupo: str = ""
    recursivo: bool = False


@router.post("/propietario")
def propietario(datos: DatosPropietario, request: Request):
    abierta = conexion(request)
    validar_rutas(datos.rutas)
    especificacion = logica.especificacion_propietario(datos.usuario,
                                                       datos.grupo)
    if especificacion is None:
        raise ErrorApi(400, "Indique un propietario, un grupo, o ambos")
    # chown siempre necesita root, así que no tiene sentido intentarlo
    # como el usuario conectado para que falle y haya que reintentar.
    resultado = abierta.correr(
        logica.cmd_propietario(especificacion, datos.recursivo, datos.rutas),
        True)
    exigir_ok(resultado)
    return {"mensaje": "Propietario cambiado"}


# --- Subida ---------------------------------------------------------------

def ruta_relativa_segura(relativa, nombre):
    """Las partes de la ruta relativa de un archivo subido.

    Al subir una carpeta, el navegador manda cada archivo con su ruta dentro
    de ella ("fotos/2024/a.jpg"). Viene del cliente, así que se rechaza todo
    lo que pueda salirse de la carpeta de destino.
    """
    relativa = (relativa or nombre or "").replace("\\", "/")
    partes = [p for p in relativa.split("/") if p not in ("", ".")]
    if not partes or any(p == ".." or "\0" in p for p in partes):
        raise ErrorApi(400, f"Nombre de archivo inválido: {relativa!r}")
    return partes


def exigir_carpeta(abierta, destino):
    """Que el destino exista y sea una carpeta.

    La subida crea lo que va dentro, no el destino: si alguien lo borró
    después de listarlo, el permiso del padre daría el visto bueno y la
    subida fallaría después con un "No such file" poco claro.
    """
    ruta = shlex.quote(destino)
    resultado = abierta.correr(
        f"if [ -d {ruta} ]; then echo carpeta; "
        f"elif [ -e {ruta} ]; then echo otro; fi")
    tipo = resultado.stdout.strip()
    if tipo == "carpeta":
        return
    if tipo == "otro":
        raise ErrorApi(409, f"Subir al servidor: {destino} no es una carpeta.",
                       "destino_invalido")
    raise ErrorApi(409, f"Subir al servidor: la carpeta {destino} ya no existe "
                   "o no se puede acceder a ella. Actualice el listado.",
                   "destino_invalido")


class DatosComprobarSubida(BaseModel):
    destino: str
    nombres: list[str] = []


@router.post("/comprobar-subida")
def comprobar_subida(datos: DatosComprobarSubida, request: Request):
    """Antes de mandar los archivos: si no se van a poder escribir, que el
    navegador no los suba para nada.

    `nombres` son los del primer nivel: los archivos sueltos y las carpetas
    que se suben, que son los que pueden pisar algo que ya existe.
    """
    abierta = conexion(request)
    validar_rutas([datos.destino])
    exigir_carpeta(abierta, datos.destino)
    nombres = []
    for nombre in datos.nombres:
        partes = ruta_relativa_segura(nombre, nombre)
        if partes[0] not in nombres:
            nombres.append(partes[0])
    comprobacion = acceso.comprobar(
        abierta.correr, acceso.para_subir(datos.destino, nombres))
    if not comprobacion.ok:
        raise ErrorApi(403, "Subir al servidor: las transferencias usan la "
                       "identidad del usuario conectado, sin privilegios de "
                       "root.\n\n" + comprobacion.texto(), "sin_permiso_sftp")
    return {}


@router.post("/subir")
def subir(request: Request,
          destino: str = Form(...),
          archivos: list[UploadFile] = File([]),
          rutas: list[str] = Form([]),
          carpetas: list[str] = Form([])):
    """Los archivos de una tanda, con su ruta relativa, y las carpetas que
    hay que crear aunque no traigan nada: al subir una carpeta, las
    subcarpetas vacías solo llegan por `carpetas`.
    """
    abierta = conexion(request)
    validar_rutas([destino])
    if rutas and len(rutas) != len(archivos):
        raise ErrorApi(400, "La lista de rutas no coincide con la de archivos")
    if not archivos and not carpetas:
        raise ErrorApi(400, "No hay nada que subir")

    planes = []
    for indice, archivo in enumerate(archivos):
        partes = ruta_relativa_segura(rutas[indice] if rutas else "",
                                      archivo.filename)
        planes.append((archivo, partes))
    vacias = [ruta_relativa_segura(carpeta, "") for carpeta in carpetas]

    try:
        with logica.abrir_sftp(abierta.ssh_client) as sftp:
            creadas = set()
            for partes in vacias:
                transferencia.asegurar_carpeta(sftp, destino, partes, creadas)
            for archivo, partes in planes:
                carpeta = transferencia.asegurar_carpeta(sftp, destino,
                                                         partes[:-1], creadas)
                archivo.file.seek(0)
                sftp.putfo(archivo.file, posixpath.join(carpeta, partes[-1]))
    except ErrorApi:
        raise
    except Exception as e:                          # noqa: BLE001
        raise error_sftp(abierta, e, "Subir al servidor")
    if not planes:
        return {"mensaje": f"{len(vacias)} carpeta"
                + ("" if len(vacias) == 1 else "s") + f" en {destino}"}
    return {"mensaje": logica.elementos(len(planes), "subido")
            + f" a {destino}"}


# --- Descarga -------------------------------------------------------------

def disposicion(nombre):
    """Content-Disposition con el nombre en UTF-8 (RFC 6266)."""
    ascii_ = nombre.encode("ascii", "replace").decode().replace('"', "_")
    return (f'attachment; filename="{ascii_}"; '
            f"filename*=UTF-8''{urllib.parse.quote(nombre)}")


class DatosDescarga(BaseModel):
    rutas: list[str]
    root: bool = False


def armar_zip(sftp, rutas, temporal):
    """Baja las rutas y las empaqueta.

    Devuelve (ruta del zip, nombre, omitidos): ver `transferencia.descargar`.
    """
    carpeta = os.path.join(temporal, "contenido")
    os.makedirs(carpeta)
    omitidos = transferencia.descargar(sftp, rutas, carpeta,
                                       transferencia.Progreso(0))
    return (*zipear(carpeta, rutas, temporal), omitidos)


def zipear(carpeta, rutas, temporal):
    """Empaqueta lo bajado a `carpeta`. Devuelve (ruta del zip, nombre)."""
    base = (posixpath.basename(rutas[0].rstrip("/")) if len(rutas) == 1
            else "descarga") or "descarga"
    archivo_zip = os.path.join(temporal, base + ".zip")
    # Sin comprimir (ZIP_STORED): el zip solo agrupa, y armarlo no cuesta
    # más que copiar los archivos.
    # Sin `strict_timestamps` una fecha anterior a 1980 (las hay, y tar las
    # conserva) haría fallar todo el zip; así se ajusta a 1980.
    with zipfile.ZipFile(archivo_zip, "w", zipfile.ZIP_STORED,
                         strict_timestamps=False) as zipeado:
        for raiz, carpetas, nombres_ in os.walk(carpeta):
            for n in nombres_:
                completo = os.path.join(raiz, n)
                zipeado.write(completo, os.path.relpath(completo, carpeta))
            if not nombres_ and not carpetas and raiz != carpeta:
                # Una carpeta vacía también es parte de lo pedido.
                zipeado.write(raiz, os.path.relpath(raiz, carpeta))
    return archivo_zip, base + ".zip"


def miembro_seguro(miembro, destino):
    """Filtro de `tarfile`: lo que no se puede extraer sin riesgo se omite.

    El filtro "data" rechaza rutas absolutas, enlaces que salen de la carpeta
    y archivos especiales (dispositivos, tuberías). Uno de esos no tiene por
    qué hacer fallar toda la descarga: por SFTP tampoco se habría bajado.
    """
    try:
        return tarfile.data_filter(miembro, destino)
    except tarfile.FilterError:
        return None


def bajar_como_root(abierta, cmd, salida):
    """Corre `cmd` como root mandando su salida a `salida`."""
    with open(salida, "wb") as archivo:
        return abierta.correr_binario(cmd, True, salida=archivo)


def preparar_como_root(abierta, rutas):
    """Prepara la descarga leyendo con sudo, para lo que SFTP no puede leer.

    SFTP no puede elevarse, pero un comando sí: `cat` para un archivo solo,
    `tar` para varios elementos o una carpeta. Todo se baja a un temporal
    local antes de mandarlo, así que el plan es siempre "local". Si la sesión
    no está elevada, `correr_binario` lanza NecesitaRoot y la página pide la
    contraseña de sudo.
    """
    unico = rutas[0] if len(rutas) == 1 else None
    es_carpeta = (unico is None
                  or abierta.correr(f"test -d {shlex.quote(unico)}", True).ok)

    temporal = tempfile.mkdtemp(prefix="cliente-ssh-web-")
    try:
        if not es_carpeta:
            local = os.path.join(temporal, "archivo")
            resultado = bajar_como_root(abierta,
                                        f"cat -- {shlex.quote(unico)}", local)
            exigir_ok(resultado, "cat")
            nombre = posixpath.basename(unico.rstrip("/")) or "archivo"
            return {"tipo": "local", "local": local, "nombre": nombre,
                    "temporal": temporal}

        # `-C carpeta ./nombre` por cada ruta: así pueden venir de carpetas
        # distintas, y un nombre que empiece por "-" no se toma por opción.
        # `-h` sigue los enlaces, como hace la descarga por SFTP.
        partes = []
        for ruta in rutas:
            limpia = ruta.rstrip("/") or "/"
            padre = posixpath.dirname(limpia) or "."
            nombre = posixpath.basename(limpia) or "."
            partes.append(f"-C {shlex.quote(padre)} "
                          f"{shlex.quote('./' + nombre)}")
        archivo_tar = os.path.join(temporal, "contenido.tar")
        resultado = bajar_como_root(abierta,
                                    "tar -chf - " + " ".join(partes),
                                    archivo_tar)
        # tar sale con 1 si un archivo cambió mientras lo leía: el paquete
        # está completo igual. Con 2 o más, algo no se pudo leer.
        if resultado.exit_status not in (0, 1):
            exigir_ok(resultado, "tar")

        carpeta = os.path.join(temporal, "contenido")
        os.makedirs(carpeta)
        with tarfile.open(archivo_tar, "r:") as paquete:
            paquete.extractall(carpeta, filter=miembro_seguro)
        os.remove(archivo_tar)
        local, nombre = zipear(carpeta, rutas, temporal)
        return {"tipo": "local", "local": local, "nombre": nombre,
                "temporal": temporal}
    except (ErrorApi, NecesitaRoot, command.SSHSessionError):
        shutil.rmtree(temporal, ignore_errors=True)
        raise
    except Exception as e:                          # noqa: BLE001
        # Lo que falle aquí es local: el paquete, o un nombre que no se
        # puede crear en este disco.
        shutil.rmtree(temporal, ignore_errors=True)
        raise ErrorApi(400, f"Descargar del servidor: {e}", "fallo")


@router.post("/preparar-descarga")
def preparar_descarga(datos: DatosDescarga, request: Request):
    """Primer paso de una descarga (ver `sesiones.Descargas`).

    Un archivo solo, con SFTP de verdad, se manda después mientras se lee:
    aquí solo se comprueba que se puede abrir. Varios elementos o una
    carpeta se bajan ahora y se empaquetan en un zip. Dentro de un
    contenedor, también el archivo solo se baja ahora.

    Si SFTP no tiene permiso, la página ofrece reintentar como root (o, si
    la sesión ya está elevada, se hace sin preguntar): ver
    `preparar_como_root`.
    """
    actual = sesion(request)
    abierta = conexion(request)
    validar_rutas(datos.rutas)

    if not datos.root:
        # Antes de bajar una carpeta entera: si algo no se puede leer, la
        # descarga por SFTP fallaría recién al llegar a eso.
        comprobacion = acceso.comprobar(abierta.correr,
                                        acceso.para_descargar(datos.rutas),
                                        acceso.LIMITE_LARGA)
        if not comprobacion.ok:
            if not abierta.es_root():
                raise ErrorApi(403, "Descargar del servidor.\n\n"
                               + comprobacion.texto(), "falta_permiso",
                               pregunta="¿Desea descargarlo con privilegios "
                                        "de root?")
            datos.root = True

    if datos.root:
        plan = preparar_como_root(abierta, datos.rutas)
        return {"token": actual.descargas.guardar(plan),
                "nombre": plan["nombre"]}

    temporal = None
    try:
        with logica.abrir_sftp(abierta.ssh_client) as sftp:
            unico = datos.rutas[0] if len(datos.rutas) == 1 else None
            if unico is not None and not stat.S_ISDIR(sftp.stat(unico).st_mode):
                nombre = posixpath.basename(unico.rstrip("/")) or "archivo"
                if isinstance(sftp, paramiko.SFTPClient):
                    sftp.open(unico, "rb").close()
                    plan = {"tipo": "remoto", "ruta": unico, "nombre": nombre}
                else:
                    temporal = tempfile.mkdtemp(prefix="cliente-ssh-web-")
                    local = os.path.join(temporal, "archivo")
                    sftp.get(unico, local)
                    plan = {"tipo": "local", "local": local, "nombre": nombre,
                            "temporal": temporal}
            else:
                temporal = tempfile.mkdtemp(prefix="cliente-ssh-web-")
                local, nombre, omitidos = armar_zip(sftp, datos.rutas,
                                                    temporal)
                plan = {"tipo": "local", "local": local, "nombre": nombre,
                        "temporal": temporal, "omitidos": omitidos}
    except ErrorApi:
        raise
    except Exception as e:                          # noqa: BLE001
        if temporal:
            shutil.rmtree(temporal, ignore_errors=True)
        if isinstance(e, PermissionError) and abierta.activa():
            if abierta.es_root():
                plan = preparar_como_root(abierta, datos.rutas)
                return {"token": actual.descargas.guardar(plan),
                        "nombre": plan["nombre"]}
            raise ErrorApi(403, "Descargar del servidor: no tiene permiso "
                           "para leer lo seleccionado.", "falta_permiso",
                           pregunta="¿Desea descargarlo con privilegios "
                                    "de root?")
        raise error_sftp(abierta, e, "Descargar del servidor")

    return {"token": actual.descargas.guardar(plan), "nombre": plan["nombre"],
            "omitidos": plan.get("omitidos", [])}


@router.get("/descarga/{token}")
def descarga(token: str, request: Request):
    """Segundo paso: el navegador baja lo que se preparó."""
    actual = sesion(request)
    abierta = conexion(request)
    plan = actual.descargas.tomar(token)
    if plan is None:
        raise ErrorApi(404, "La descarga venció o ya se hizo. Vuelva a "
                       "pedirla.", "sin_descarga")

    if plan["tipo"] == "local":
        return FileResponse(plan["local"], filename=plan["nombre"],
                            media_type="application/octet-stream",
                            background=BackgroundTask(descartar, plan))

    # SFTP de verdad: se manda mientras se lee, sin pasar por el disco.
    sftp = None
    try:
        sftp = abierta.ssh_client.open_sftp()
        tamano = sftp.stat(plan["ruta"]).st_size
        remoto = sftp.open(plan["ruta"], "rb")
        remoto.prefetch()
    except Exception as e:                          # noqa: BLE001
        if sftp is not None:
            sftp.close()
        raise error_sftp(abierta, e, "Descargar del servidor")

    def trozos():
        try:
            while True:
                datos = remoto.read(BLOQUE)
                if not datos:
                    break
                yield datos
        finally:
            remoto.close()
            sftp.close()

    cabeceras = {"Content-Disposition": disposicion(plan["nombre"])}
    if tamano is not None:
        cabeceras["Content-Length"] = str(tamano)
    return StreamingResponse(trozos(), media_type="application/octet-stream",
                             headers=cabeceras)


# --- Editor ---------------------------------------------------------------

@router.get("/contenido")
def contenido(request: Request, ruta: str):
    """El texto de un archivo para editarlo en el navegador."""
    abierta = conexion(request)
    validar_rutas([ruta])
    try:
        with logica.abrir_sftp(abierta.ssh_client) as sftp:
            atributos = sftp.stat(ruta)
            if stat.S_ISDIR(atributos.st_mode):
                raise ErrorApi(400, f"'{ruta}' es una carpeta")
            if (atributos.st_size or 0) > config.MAXIMO_EDITABLE:
                raise ErrorApi(413, "El archivo es demasiado grande para "
                               "editarlo aquí. Descárguelo.", "grande")
            with tempfile.SpooledTemporaryFile() as buffer:
                sftp.getfo(ruta, buffer)
                buffer.seek(0)
                datos = buffer.read()
            firma = edicion.firma_remota(sftp, ruta)
    except ErrorApi:
        raise
    except Exception as e:                          # noqa: BLE001
        raise error_sftp(abierta, e, "Abrir archivo")

    bom = datos.startswith(b"\xef\xbb\xbf")
    if bom:
        datos = datos[3:]
    if b"\0" in datos:
        raise ErrorApi(415, "El archivo no es de texto. Descárguelo para "
                       "abrirlo con otro programa.", "binario")
    try:
        texto = datos.decode("utf-8")
    except UnicodeDecodeError:
        raise ErrorApi(415, "El archivo no está en UTF-8, y editarlo aquí "
                       "podría dañar sus caracteres. Descárguelo para "
                       "abrirlo con otro programa.", "codificacion")

    # El cuadro de texto del navegador trabaja con saltos "\n"; si el archivo
    # usaba "\r\n", se restituyen al guardar.
    crlf = "\r\n" in texto
    return {"ruta": ruta, "nombre": posixpath.basename(ruta),
            "texto": texto.replace("\r\n", "\n"), "firma": firma,
            "crlf": crlf, "bom": bom}


class DatosGuardar(BaseModel):
    ruta: str
    texto: str
    firma: list | None = None
    crlf: bool = False
    bom: bool = False
    forzar: bool = False
    root: bool = False


@router.post("/guardar")
def guardar(datos: DatosGuardar, request: Request):
    abierta = conexion(request)
    validar_rutas([datos.ruta])
    if datos.root and not abierta.es_root():
        # Se comprueba antes de tocar nada: la página eleva y reintenta.
        abierta.correr("true", True)
    if not datos.root and not acceso.comprobar(
            abierta.correr, acceso.para_guardar(datos.ruta)).ok:
        raise ErrorApi(403, logica.pregunta_root(edicion.Copia(
            datos.ruta, None, None)), "falta_permiso")

    texto = datos.texto.replace("\r\n", "\n")
    if datos.crlf:
        texto = texto.replace("\n", "\r\n")
    contenido_ = (b"\xef\xbb\xbf" if datos.bom else b"") + texto.encode("utf-8")

    temporal = tempfile.mkdtemp(prefix="cliente-ssh-web-")
    try:
        local = os.path.join(temporal, "copia")
        with open(local, "wb") as archivo:
            archivo.write(contenido_)
        firma = tuple(datos.firma) if datos.firma else None
        copia = edicion.Copia(datos.ruta, local, firma)

        with logica.abrir_sftp(abierta.ssh_client) as sftp:
            if not datos.forzar:
                suceso = logica.conflicto(sftp, copia)
                if suceso is not None:
                    raise ErrorApi(409, logica.pregunta_conflicto(copia, suceso),
                                   "conflicto")
            if datos.root:
                logica.subir_como_root(sftp, copia, abierta.correr_o_none)
            else:
                try:
                    logica.subir_directo(sftp, copia)
                except PermissionError:
                    raise ErrorApi(403, logica.pregunta_root(copia),
                                   "falta_permiso")
            logica.firmar_subida(sftp, copia)
            return {"mensaje": f"Se guardó '{copia.nombre}' en el servidor.",
                    "firma": copia.firma_remota}
    except ErrorApi:
        raise
    except command.SSHSessionError:
        raise
    except Exception as e:                          # noqa: BLE001
        raise error_sftp(abierta, e, "Guardar")
    finally:
        shutil.rmtree(temporal, ignore_errors=True)
