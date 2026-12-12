"""Subida y bajada de archivos y carpetas por SFTP.

El resto del panel trabaja con comandos remotos, pero mover contenido entre
las dos máquinas necesita un canal de datos: eso es SFTP, que paramiko abre
sobre la misma conexión SSH que ya está establecida.

SFTP actúa siempre con la identidad del usuario con el que se inició sesión.
Una elevación de privilegios en el panel no alcanza a SFTP: lo que haga falta
como root va por comandos con sudo (ver `preparar_como_root` en
`web.rutas.archivos` para las descargas, y `logica.archivos.subir_como_root`
para guardar desde el editor).
"""

import os
import posixpath
import stat


class TransferenciaCancelada(Exception):
    """Quien seguía el avance pidió abortar la transferencia."""


class Progreso:
    """Avance acumulado de una transferencia, medido en bytes.

    `informar` recibe (bytes hechos, bytes totales, nombre del archivo actual)
    y devuelve False para abortar. Se comprueba en cada aviso de paramiko, que
    es el único punto en el que se puede interrumpir una copia en curso.
    """

    def __init__(self, total, informar=None):
        self.total = total
        self.hechos = 0
        self.informar = informar
        self.actual = ""

    def empezar(self, nombre):
        self.actual = nombre
        self.avisar(0)

    def avisar(self, parcial):
        """Parcial es lo transferido del archivo actual, no del total."""
        if self.informar is None:
            return
        if not self.informar(self.hechos + parcial, self.total, self.actual):
            raise TransferenciaCancelada()

    def terminar(self, tamano):
        self.hechos += tamano
        self.avisar(0)


# --- Medición previa ------------------------------------------------------



# --- Subida ---------------------------------------------------------------

def asegurar_carpeta(sftp, destino, partes, creadas):
    """Crea `destino/partes[0]/partes[1]/...` nivel a nivel y devuelve la ruta.

    `creadas` recuerda las que ya se crearon en esta subida, para no volver
    a pedirle al servidor cada carpeta por cada archivo que contiene.
    """
    carpeta = destino
    for parte in partes:
        carpeta = posixpath.join(carpeta, parte)
        if carpeta not in creadas:
            crear_carpeta(sftp, carpeta)
            creadas.add(carpeta)
    return carpeta


def crear_carpeta(sftp, remoto):
    """mkdir que no falla si la carpeta ya existe."""
    try:
        sftp.mkdir(remoto)
    except IOError as error:
        # Puede ser que ya exista, que es lo deseado, o que no se haya podido
        # crear. La diferencia la da preguntar qué hay en esa ruta: si no hay
        # nada, el que explica el problema es el error del mkdir (falta de
        # permiso, por ejemplo), no el "no existe" del stat.
        try:
            atributos = sftp.stat(remoto)
        except IOError:
            raise error
        if not stat.S_ISDIR(atributos.st_mode):
            raise IOError(f"{remoto} existe y no es una carpeta")


# --- Bajada ---------------------------------------------------------------

def descargar(sftp, rutas, carpeta_local, progreso):
    """Copia rutas del servidor dentro de una carpeta local.

    Devuelve lo que se omitió, como textos "ruta: motivo": los enlaces rotos
    y los que llevan a una carpeta que ya se está bajando (un bucle).
    """
    omitidos = []
    for ruta in rutas:
        destino = os.path.join(carpeta_local, posixpath.basename(ruta))
        if stat.S_ISDIR(sftp.stat(ruta).st_mode):
            descargar_carpeta(sftp, ruta, destino, progreso,
                              (sftp.normalize(ruta),), omitidos)
        else:
            descargar_archivo(sftp, ruta, destino, progreso)
    return omitidos


def descargar_archivo(sftp, remoto, local, progreso):
    tamano = sftp.stat(remoto).st_size or 0
    progreso.empezar(posixpath.basename(remoto))
    sftp.get(remoto, local, callback=lambda hechos, _: progreso.avisar(hechos))
    progreso.terminar(tamano)


def descargar_carpeta(sftp, remoto, local, progreso, ancestros, omitidos):
    """Baja una carpeta entera, siguiendo los enlaces como `tar -h`.

    `listdir_attr` describe cada enlace como enlace (OpenSSH responde con
    lstat), no como lo que hay del otro lado, así que hay que preguntarlo.
    `ancestros` son las rutas reales de las carpetas que contienen a esta:
    un enlace hacia una de ellas no se sigue, porque no terminaría nunca.
    """
    os.makedirs(local, exist_ok=True)
    for atributos in sorted(sftp.listdir_attr(remoto), key=lambda a: a.filename):
        origen = posixpath.join(remoto, atributos.filename)
        destino = os.path.join(local, atributos.filename)
        modo = atributos.st_mode
        real = posixpath.join(ancestros[-1], atributos.filename)
        if stat.S_ISLNK(modo):
            try:
                modo = sftp.stat(origen).st_mode
            except PermissionError:
                raise
            except IOError:
                # Roto, o un enlace que se apunta a sí mismo.
                omitidos.append(f"{origen}: el enlace no lleva a nada")
                continue
            if stat.S_ISDIR(modo):
                real = sftp.normalize(origen)
                if real in ancestros:
                    omitidos.append(f"{origen}: el enlace forma un bucle")
                    continue
        if stat.S_ISDIR(modo):
            descargar_carpeta(sftp, origen, destino, progreso,
                              ancestros + (real,), omitidos)
        else:
            descargar_archivo(sftp, origen, destino, progreso)

