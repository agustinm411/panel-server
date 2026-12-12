"""Bases de datos del servidor: detección de motores y lo que se muestra.

El SQL de cada motor está en `motores_bd`; este módulo detecta los motores,
valida los datos de una base nueva y arma los textos que la página muestra.
"""

import gzip
import os
import re

import command
import motores_bd

TIMEOUT_DETECCION = 30

SIN_MOTORES = ("No hay ningún motor de base de datos disponible en el "
               "servidor.\n\nPara usar esta característica instale uno "
               "(MySQL, MariaDB o PostgreSQL), por ejemplo desde el "
               "Administrador de programas.")


def detectar_motores(ssh_client):
    """Los motores instalados en el servidor. Lanza SSHSessionError."""
    resultado = command.execute_command(ssh_client, motores_bd.CMD_DETECCION,
                                        timeout=TIMEOUT_DETECCION)
    return motores_bd.detectar(resultado.stdout)


def con_aviso(aviso, texto):
    return (aviso + " " if aviso else "") + texto


# --- Motor ----------------------------------------------------------------



def pedido_clave(motor):
    """El texto con que se pide la contraseña de root del motor."""
    if motor.clave_acceso is None:
        return (motor.nombre + " no permite entrar a root sin "
                "contraseña.\n\nContraseña del usuario root de " +
                motor.nombre + ":")
    return ("La contraseña no es correcta.\n\nContraseña del "
            "usuario root de " + motor.nombre + ":")


# --- Lista de bases -------------------------------------------------------



def nombres_bases(bases):
    return [b["nombre"] for b in bases]


def resumen_bases(bases, aviso=""):
    cantidad = len(bases)
    if cantidad == 0:
        texto = "No hay bases de datos."
    elif cantidad == 1:
        texto = "1 base de datos."
    else:
        texto = str(cantidad) + " bases de datos."
    return con_aviso(aviso, texto)


# --- Crear ----------------------------------------------------------------



def validar_base_nueva(motor, nombre, existentes):
    """El error que impide crear la base, o None."""
    error = motores_bd.validar_nombre(nombre, "La base de datos",
                                      motor.MAX_NOMBRE)
    if error is None and nombre in existentes:
        error = "Ya existe una base de datos llamada «" + nombre + "»."
    return error


def pregunta_eliminar(nombre):
    return ("¿Está seguro de que desea eliminar la base de datos «" +
            nombre + "»?\n\nSe borrarán todas sus tablas y datos. Esta "
            "acción no se puede deshacer.")


# --- Exportar e importar --------------------------------------------------
#
# El volcado viaja por el canal SSH, sin pasar por el disco del servidor: al
# exportar, lo que escribe la herramienta del motor llega aquí y se guarda en
# un temporal local que después baja el navegador; al importar, el archivo
# subido se manda tal cual a la entrada del cliente del motor. Comprimir y
# descomprimir se hace de este lado, así el servidor no necesita gzip.

GZIP_MAGICO = b"\x1f\x8b"

CAMBIA_DE_BASE = (
    "El archivo no se puede importar a una base nueva: en la línea {linea} "
    "cambia de base de datos ({sentencia}).\n\nEso pasa con los volcados de "
    "varias bases o de todo el servidor (mysqldump --databases o "
    "--all-databases, pg_dumpall). Genere un volcado de una sola base, por "
    "ejemplo con Exportar base de datos.")

ARCHIVO_VACIO = "El archivo está vacío."


def texto_tamano(bytes_):
    for unidad in ("bytes", "KB", "MB", "GB"):
        if bytes_ < 1024 or unidad == "GB":
            if unidad == "bytes":
                return str(bytes_) + " bytes"
            return f"{bytes_:.1f} {unidad}".replace(".", ",")
        bytes_ /= 1024
    return ""


def nombre_exportacion(bd, comprimido, fecha):
    """El nombre con que el navegador guarda el volcado."""
    limpio = re.sub(r'[\\/:*?"<>|\x00-\x1f]', "_", bd).strip(". ") or "base"
    return limpio + "-" + fecha + (".sql.gz" if comprimido else ".sql")


def nombre_propuesto(archivo, motor):
    """Un nombre válido para la base nueva, a partir del nombre del archivo.

    mi-base-2026-10-01.sql.gz se propone como mi_base: sin extensiones, sin
    la fecha que pone Exportar, y con lo que no vale cambiado por _.
    """
    nombre = re.sub(r"(\.gz)?$", "", archivo, flags=re.I)
    nombre = re.sub(r"\.sql$", "", nombre, flags=re.I)
    nombre = re.sub(r"-\d{4}-\d{2}-\d{2}$", "", nombre)
    nombre = re.sub(r"[^A-Za-z0-9_]", "_", nombre).strip("_")
    if not nombre:
        return ""
    if nombre[0].isdigit():
        nombre = "_" + nombre
    return nombre[:motor.MAX_NOMBRE]


def es_gzip(ruta):
    with open(ruta, "rb") as archivo:
        return archivo.read(2) == GZIP_MAGICO


class Volcado:
    """El archivo que se importa, leído en SQL plano aunque venga comprimido.

    El avance se mide sobre el archivo tal como se subió: es el único total
    que se conoce de antemano (el tamaño descomprimido no figura en un gzip
    de más de 4 GB).
    """

    def __init__(self, ruta, al_avanzar=None):
        self.total = os.path.getsize(ruta)
        self.crudo = open(ruta, "rb")
        self.texto = (gzip.GzipFile(fileobj=self.crudo)
                      if es_gzip(ruta) else self.crudo)
        self.al_avanzar = al_avanzar

    def porcentaje(self):
        if not self.total:
            return 100
        return min(int(self.crudo.tell() * 100 / self.total), 100)

    def avisar(self):
        if self.al_avanzar is not None:
            self.al_avanzar(self.porcentaje())

    def read(self, cantidad=-1):
        datos = self.texto.read(cantidad)
        self.avisar()
        return datos

    def __iter__(self):
        for linea in self.texto:
            yield linea

    def close(self):
        self.texto.close()
        self.crudo.close()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


def buscar_cambio_de_base(motor, ruta, al_avanzar=None):
    """El texto del error si el volcado cambia de base, o None.

    Hay que revisar el archivo entero antes de mandar nada: una vez que el
    cliente lee un USE, lo que sigue ya se escribe en la otra base.
    """
    with Volcado(ruta, al_avanzar) as volcado:
        for numero, linea in enumerate(volcado, 1):
            if numero % 2000 == 0:
                volcado.avisar()
            if motor.cambia_de_base(linea):
                sentencia = linea.strip()[:60].decode("utf-8", "replace")
                return CAMBIA_DE_BASE.format(linea=numero, sentencia=sentencia)
    return None


class Contador:
    """Envuelve el archivo donde se guarda el volcado para medir el avance."""

    def __init__(self, archivo, al_avanzar):
        self.archivo = archivo
        self.al_avanzar = al_avanzar
        self.escritos = 0

    def write(self, datos):
        self.archivo.write(datos)
        self.escritos += len(datos)
        self.al_avanzar(self.escritos)


def mensaje_exportada(bd, nombre, tamano):
    return (f"La base de datos «{bd}» se exportó ({texto_tamano(tamano)}). "
            f"El navegador guarda {nombre} en su carpeta de descargas.")


def mensaje_importada(bd):
    return f"El archivo se importó en la nueva base de datos «{bd}»."


def mensaje_fallo_importar(error, eliminada):
    texto = "No se pudo importar el archivo.\n\n" + error
    if eliminada:
        texto += ("\n\nLa base de datos que se había creado para la "
                  "importación se eliminó, para no dejarla a medio cargar.")
    return texto
