"""Un SFTP para cuando se trabaja dentro de un contenedor.

SFTP habla con el disco del servidor y no puede entrar en un contenedor.
Pero el administrador de archivos solo usa unas pocas operaciones de SFTP
(stat, normalize, listdir_attr, mkdir, put, get y remove; la web, además,
putfo y getfo), así que esta clase las imita con comandos que corren dentro
del contenedor: `stat`, `readlink`, `mkdir`, `rm` y `cat` para el contenido. Están en cualquier contenedor con shell, incluso
en los mínimos que traen busybox en vez de las herramientas de GNU.

Con esto `transferencia` y `edicion` siguen igual: reciben algo que se porta
como SFTP y no saben si del otro lado hay un servidor o un contenedor.
"""

import errno
import shlex

import command

# Hasta cuánto se espera sin recibir nada en una transferencia.
TIMEOUT_DATOS = 120


def abrir(ssh_client):
    """El SFTP que corresponde: el de verdad, o este si se está en un contenedor."""
    if command.contenedor_actual(ssh_client) is None:
        return ssh_client.open_sftp()
    return SftpContenedor(ssh_client)


class Atributos:
    """Lo mismo que usa el panel de un SFTPAttributes de paramiko."""

    def __init__(self, st_mode, st_size, st_mtime, filename=""):
        self.st_mode = st_mode
        self.st_size = st_size
        self.st_mtime = st_mtime
        self.filename = filename


def _atributos(texto, nombre=""):
    """De "81a4 1024 1700000000" (modo en hexadecimal, tamaño, fecha)."""
    modo, tamano, fecha = texto.split()
    return Atributos(int(modo, 16), int(tamano), int(fecha), nombre)


def _error(resultado, ruta):
    """El IOError que corresponde a lo que contestó el contenedor."""
    texto = resultado.stderr.strip() or f"código {resultado.exit_status}"
    minusculas = texto.lower()
    if "permission denied" in minusculas:
        return PermissionError(errno.EACCES, texto, ruta)
    if "no such file" in minusculas or "can't stat" in minusculas:
        return FileNotFoundError(errno.ENOENT, texto, ruta)
    return IOError(texto)


# Lista una carpeta sin `find -printf`, que busybox no tiene. Los tres
# patrones cubren también los archivos ocultos sin incluir "." ni ".."; los
# que no coinciden con nada quedan tal cual y el primer `[` los descarta.
_LISTAR = r'''
for f in * .[!.]* ..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  printf '%s\t%s\0' "$(stat -c '%f %s %Y' -- "$f")" "$f"
done
'''


class SftpContenedor:
    def __init__(self, ssh_client):
        self.ssh_client = ssh_client

    def _correr(self, comando):
        return command.execute_command(self.ssh_client, comando,
                                       timeout=TIMEOUT_DATOS)

    def close(self):
        pass

    def stat(self, ruta):
        resultado = self._correr(
            f"stat -L -c '%f %s %Y' -- {shlex.quote(ruta)}")
        if not resultado.ok:
            raise _error(resultado, ruta)
        return _atributos(resultado.stdout)

    def normalize(self, ruta):
        """La ruta real, sin enlaces: el REALPATH de SFTP."""
        resultado = self._correr(f"readlink -f -- {shlex.quote(ruta)}")
        if not resultado.ok or not resultado.stdout.strip():
            raise _error(resultado, ruta)
        return resultado.stdout.strip()

    def listdir_attr(self, ruta):
        resultado = self._correr(f"cd -- {shlex.quote(ruta)} && {_LISTAR}")
        if not resultado.ok and not resultado.stdout:
            raise _error(resultado, ruta)
        entradas = []
        for registro in resultado.stdout.split("\0"):
            if not registro:
                continue
            datos, _, nombre = registro.partition("\t")
            try:
                entradas.append(_atributos(datos, nombre))
            except ValueError:
                # stat no pudo con esa entrada; se sigue con las demás.
                continue
        return entradas

    def mkdir(self, ruta):
        resultado = self._correr(f"mkdir -- {shlex.quote(ruta)}")
        if not resultado.ok:
            raise _error(resultado, ruta)

    def remove(self, ruta):
        resultado = self._correr(f"rm -f -- {shlex.quote(ruta)}")
        if not resultado.ok:
            raise _error(resultado, ruta)

    def put(self, local, remoto, callback=None):
        with open(local, "rb") as archivo:
            self.putfo(archivo, remoto, callback)

    def get(self, remoto, local, callback=None):
        with open(local, "wb") as archivo:
            self.getfo(remoto, archivo, callback)

    # putfo y getfo son las variantes de paramiko que trabajan con un archivo
    # ya abierto en vez de una ruta; la web las usa para no pasar por disco.

    def putfo(self, archivo, remoto, callback=None):
        total = _tamano(archivo)
        resultado = command.execute_binary(
            self.ssh_client, f"cat > {shlex.quote(remoto)}",
            entrada=archivo, timeout=TIMEOUT_DATOS,
            al_avanzar=_avisador(callback, total))
        if not resultado.ok:
            raise _error(resultado, remoto)

    def getfo(self, remoto, archivo, callback=None):
        total = self.stat(remoto).st_size
        resultado = command.execute_binary(
            self.ssh_client, f"cat -- {shlex.quote(remoto)}",
            salida=archivo, timeout=TIMEOUT_DATOS,
            al_avanzar=_avisador(callback, total))
        if not resultado.ok:
            raise _error(resultado, remoto)


def _tamano(archivo):
    archivo.seek(0, 2)
    total = archivo.tell()
    archivo.seek(0)
    return total


def _avisador(callback, total):
    """Adapta al callback de paramiko: (bytes hechos, bytes totales)."""
    if callback is None:
        return None
    return lambda hechos: callback(hechos, total)
