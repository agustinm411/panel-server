"""Administrador de programas: lo que se le pide al servidor y cómo leerlo.

Los comandos de cada gestor están en `paquetes`; este módulo los ejecuta
(desde una petición o una tarea del servidor web), filtra la lista en
memoria y arma los textos que la página muestra.
"""

import command
import paquetes
from command import SSHSessionError

TIMEOUT_DETECCION = 30
TIMEOUT_LISTA = 300
TIMEOUT_DETALLE = 60
TIMEOUT_OPERACION = 1800

# Modos del filtro, en el orden del desplegable de la página.
TODOS, INSTALADOS, DISPONIBLES = 0, 1, 2

SIN_GESTOR = ("No se reconoció el gestor de paquetes del servidor. "
              "El administrador de programas funciona con apt, dnf, yum "
              "y pacman.")


# --- Ejecución --------------------------------------------------------------

def primera_salida(ssh_client, comandos, timeout):
    """Prueba las alternativas en orden y devuelve la primera que sirva."""
    ultimo = None
    for cmd in comandos:
        resultado = command.execute_command(ssh_client, cmd, timeout=timeout)
        if resultado.ok and resultado.stdout.strip():
            return resultado.stdout
        ultimo = resultado

    if ultimo is None:
        return ""
    raise SSHSessionError(
        ultimo.message or
        "el comando devolvió el código " + str(ultimo.exit_status))


def detectar_gestor(ssh_client):
    """El gestor de paquetes del servidor, o None si no se reconoce."""
    resultado = command.execute_command(ssh_client, paquetes.CMD_DETECCION,
                                        timeout=TIMEOUT_DETECCION)
    return paquetes.detectar(resultado.stdout)


def listar(ssh_client, gestor):
    """Todos los paquetes (instalados y del repositorio) y un aviso."""
    instalados = gestor.parsear_instalados(
        primera_salida(ssh_client, gestor.cmds_instalados(), TIMEOUT_LISTA))

    # Si el repositorio no se puede leer (sin red, sin caché o sin permiso)
    # todavía queda media pantalla útil: lo instalado se sigue pudiendo
    # desinstalar. Se avisa y se sigue.
    aviso = ""
    try:
        disponibles = gestor.parsear_disponibles(
            primera_salida(ssh_client, gestor.cmds_disponibles(),
                           TIMEOUT_LISTA))
    except command.ConnectionLost:
        raise
    except SSHSessionError as e:
        disponibles = []
        aviso = "  No se pudo leer el repositorio: " + str(e)

    return paquetes.combinar(instalados, disponibles), aviso


def consultar_detalle(ssh_client, gestor, registro):
    """El nombre consultado y la respuesta del servidor."""
    nombre = registro["nombre"]
    cmd = gestor.cmd_detalle(nombre, registro["estado"])
    return nombre, command.execute_command(ssh_client, cmd,
                                           timeout=TIMEOUT_DETALLE)


# --- Lista y filtro -------------------------------------------------------

def resumen_listado(registros, aviso):
    instalados = sum(1 for r in registros
                     if r["estado"] != paquetes.DISPONIBLE)
    return (str(len(registros)) + " paquetes en total, " +
            str(instalados) + " instalados." + aviso)


def pasa_filtro(registro, modo):
    if modo == INSTALADOS:
        return registro["estado"] != paquetes.DISPONIBLE
    if modo == DISPONIBLES:
        return registro["estado"] == paquetes.DISPONIBLE
    return True


def filtrar(registros, texto, modo):
    """Filtra en memoria: no se le vuelve a preguntar nada al servidor."""
    texto = texto.strip().lower()
    return [r for r in registros
            if (not texto or texto in r["nombre"].lower())
            and pasa_filtro(r, modo)]


def resumen_visibles(visibles):
    cantidad = len(visibles)
    if cantidad == 1:
        return "1 paquete encontrado"
    return str(cantidad) + " paquetes encontrados"


def texto_detalle(gestor, resultado):
    if not resultado.stdout.strip():
        return (resultado.message or "El servidor no devolvió información "
                                     "sobre este paquete.")
    campos = gestor.parsear_detalle(resultado.stdout)
    return "\n".join(clave + ": " + valor for clave, valor in campos)


def acciones_posibles(gestor, registro):
    """(instalar, desinstalar, purgar): qué se puede hacer con el paquete."""
    if gestor is None or registro is None:
        return False, False, False
    estado = registro["estado"]
    return (estado == paquetes.DISPONIBLE,
            estado == paquetes.INSTALADO,
            estado in (paquetes.INSTALADO, paquetes.SOLO_CONFIG))


# --- Operaciones ----------------------------------------------------------

def mensaje_confirmacion(nombre, purgar, afectados=None):
    """El texto de la confirmación, con el aviso si el paquete es crítico."""
    accion = ("la purga de su configuración" if purgar
              else "la desinstalación")
    mensaje = "¿Confirma " + accion + " de «" + nombre + "»?"

    if afectados is not None:
        cantidad = len(afectados)
        mensaje += ("\n\nLa operación afecta a " + str(cantidad) +
                    (" paquete:" if cantidad == 1 else " paquetes:"))

    criticos = [p for p in (afectados or [nombre]) if paquetes.es_critico(p)]
    if criticos:
        mensaje += ("\n\nATENCIÓN: entre ellos hay paquetes del sistema (" +
                    ", ".join(criticos[:5]) +
                    "). Quitarlos puede dejar el servidor sin arrancar o "
                    "sin acceso por SSH.")
    return mensaje


def interpretar_simulacion(gestor, nombre, resultado):
    """Los paquetes afectados, o por qué no se puede seguir.

    Devuelve (afectados, None, None) si se puede seguir, o
    (None, estado, encabezado) con lo que hay que decirle al usuario.
    """
    if not resultado.ok:
        return (None,
                "No se pudo comprobar la operación sobre «" + nombre + "»",
                "El gestor no pudo simular la operación, así que no se "
                "ejecutó nada:")

    afectados = gestor.parsear_simulacion(resultado.stdout)
    # El paquete en cuestión tiene que aparecer: si la lista sale vacía, la
    # simulación no entendió la orden y es mejor no seguir a ciegas.
    if not afectados:
        return (None,
                "El gestor no informó ningún cambio para «" + nombre + "»",
                "El gestor no informó ningún paquete afectado. No se "
                "ejecutó nada.")
    return afectados, None, None


def encabezado_operacion(resultado):
    if resultado.ok:
        return ("La operación terminó correctamente. Esto respondió el "
                "servidor:")
    return ("La operación falló (código " + str(resultado.exit_status) +
            "). Esto respondió el servidor:")


def estado_operacion(titulo, resultado):
    return titulo + ": " + ("terminada correctamente" if resultado.ok
                            else "falló")


def texto_resultado(resultado):
    """Todo lo que dijo el servidor: los gestores informan por las dos salidas."""
    partes = [resultado.stdout.strip(), resultado.stderr.strip()]
    return ("\n".join(parte for parte in partes if parte) or
            "El gestor terminó sin devolver ningún mensaje.")
