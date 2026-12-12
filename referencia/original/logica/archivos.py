"""Administrador de archivos: comandos, textos y guardado desde el editor.

Este módulo arma las órdenes (copiar, mover, borrar, permisos, propietario),
lee los nombres de cuentas y grupos, y sabe cómo subir al servidor lo que se
guardó en el editor, también como root. La página navega y pregunta; las
rutas (`web.rutas.archivos`) llaman aquí.

`correr(cmd, as_root)` es la función que ejecuta en el servidor. La copia
que se sube y su firma están en `edicion`, y la transferencia por SFTP en
`transferencia`.
"""

import contextlib
import shlex

import command
import edicion
import sftp_contenedor


def citar(rutas):
    return " ".join(shlex.quote(r) for r in rutas)


def plural(cantidad):
    return "" if cantidad == 1 else "s"


def elementos(cantidad, participio):
    """"3 elementos copiados", "1 elemento eliminado"..."""
    s = plural(cantidad)
    return f"{cantidad} elemento{s} {participio}{s}"


def mensaje_fallo(resultado, herramienta=None):
    """Lo que se le dice al usuario cuando el comando falló."""
    if resultado.message:
        return resultado.message
    if herramienta:
        return f"{herramienta} devolvió el código {resultado.exit_status}"
    return f"El comando devolvió el código {resultado.exit_status}"


def descripcion(entradas):
    """Sobre qué se va a operar, para el encabezado de un diálogo."""
    if len(entradas) == 1:
        return f"Elemento: {entradas[0]['nombre']}"
    return f"{len(entradas)} elementos seleccionados"


# --- SFTP -----------------------------------------------------------------

def abrir_sftp(ssh_client):
    """La sesión SFTP (o su equivalente dentro de un contenedor), para usar
    con `with`."""
    return contextlib.closing(sftp_contenedor.abrir(ssh_client))


def detalle_error(ssh_client, error):
    """El texto de un fallo de SFTP.

    SFTP no pasa por run_remote, así que la caída de la conexión llega como
    una excepción cruda de paramiko y hay que traducirla.
    """
    if not command.is_session_active(ssh_client):
        return command.CONEXION_PERDIDA
    return str(error)


def porcentaje(hechos, totales):
    return min(int(hechos * 100 / totales) if totales else 100, 100)


# --- Archivos abiertos ----------------------------------------------------



def conflicto(sftp, copia):
    """Qué le pasó al archivo del servidor desde que se abrió, o None si
    sigue como estaba."""
    actual = edicion.firma_remota(sftp, copia.remoto)
    if actual == copia.firma_remota:
        return None
    return "fue eliminado" if actual is None else "fue modificado"


def subir_directo(sftp, copia):
    """Sube la copia con el usuario conectado. Lanza PermissionError."""
    sftp.put(copia.local, copia.remoto)


CMD_TEMPORAL = "mktemp /tmp/cliente-ssh.XXXXXXXXXX"


def subir_como_root(sftp, copia, correr):
    """Sube a un temporal propio y lo vuelca como root sobre el destino.

    SFTP no puede elevarse, pero un comando sí. `cat >` escribe sobre el
    archivo existente, así que conserva su dueño y sus permisos; `cp` o
    `mv` dejarían el archivo a nombre de root o del usuario conectado.
    `mktemp` crea el temporal con permisos 600: el contenido no queda a
    la vista de otros usuarios del servidor mientras dura la copia.
    """
    creado = correr(CMD_TEMPORAL, False)
    if not creado.ok:
        raise IOError(creado.message or "no se pudo crear un temporal")
    temporal = creado.stdout.strip()

    try:
        sftp.put(copia.local, temporal)
        volcado = correr(f"cat {shlex.quote(temporal)} > "
                         f"{shlex.quote(copia.remoto)}", True)
        if volcado is None:
            raise IOError("no se obtuvieron privilegios de root")
        if not volcado.ok:
            raise IOError(volcado.message or
                          f"código {volcado.exit_status}")
    finally:
        try:
            sftp.remove(temporal)
        except IOError:
            pass


def firmar_subida(sftp, copia):
    """Anota cómo quedó el archivo del servidor tras subir la copia."""
    copia.firma_remota = edicion.firma_remota(sftp, copia.remoto)


def pregunta_conflicto(copia, suceso):
    return (f"'{copia.remoto}' {suceso} en el servidor después de que "
            "usted lo abrió.\n\n¿Desea guardar igual su versión? Si "
            "elige Sí, se perderán los cambios hechos en el servidor.")


def pregunta_root(copia):
    return (f"No tiene permiso para escribir '{copia.remoto}'.\n\n"
            "¿Desea guardarlo con privilegios de root? Los siguientes "
            "guardados de este archivo se harán igual, sin preguntar.")


# --- Copiar, cortar y pegar -----------------------------------------------



def cmd_pegar(origenes, destino, cortar):
    # `cp -a` conserva permisos, propietario y fechas; sin ella una copia
    # hecha como root dejaría todo con el modo por defecto.
    base = "mv -- " if cortar else "cp -a -- "
    return base + citar(origenes) + " " + shlex.quote(destino)


def error_pegar(cortar):
    return ("No se pudieron mover los elementos" if cortar
            else "No se pudieron copiar los elementos")


def aviso_pegado(cantidad, cortar, destino):
    return elementos(cantidad, "movido" if cortar else "copiado") \
        + f" a {destino}"


# --- Eliminar -------------------------------------------------------------



def cmd_eliminar(rutas):
    return "rm -rf -- " + citar(rutas)


# --- Permisos y propietario -----------------------------------------------

def cmd_permisos(modo, recursivo, rutas):
    return (("chmod -R " if recursivo else "chmod ") + modo + " -- "
            + citar(rutas))


def especificacion_propietario(usuario, grupo):
    """El argumento de chown: 'usuario', ':grupo' o 'usuario:grupo'.

    Va ya citado. None si no se indicó ni propietario ni grupo.
    """
    usuario = usuario.strip()
    grupo = grupo.strip()
    if usuario and grupo:
        return shlex.quote(f"{usuario}:{grupo}")
    if usuario:
        return shlex.quote(usuario)
    if grupo:
        return shlex.quote(f":{grupo}")
    return None


def cmd_propietario(especificacion, recursivo, rutas):
    return (("chown -R " if recursivo else "chown ") + especificacion
            + " -- " + citar(rutas))


def cmd_nombres(base):
    """Cuentas (passwd) o grupos (group) del servidor."""
    return f"getent {base} 2>/dev/null || cat /etc/{base}"


def leer_nombres(correr, base):
    """Los nombres de cuentas o grupos, o [] si no se pudieron leer."""
    try:
        resultado = correr(cmd_nombres(base), False)
    except command.SSHSessionError:
        return []
    if resultado is None or not resultado.ok:
        return []
    return [linea.split(":")[0] for linea in resultado.stdout.splitlines()
            if ":" in linea]
