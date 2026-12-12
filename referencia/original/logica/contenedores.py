"""Docker y Podman en el servidor remoto: detección, comandos y respuestas.

Este módulo sabe qué comando mandar, cómo leer lo que contesta el motor y qué
significa un error. Cuándo ejecutar cada comando y qué preguntarle al usuario
lo deciden la página y `web.rutas.contenedores`.
"""

import posixpath
import shlex
from collections import namedtuple
from concurrent.futures import ThreadPoolExecutor

import command
import docker_hub

TIMEOUT_DETECCION = 30
TIMEOUT_LISTA = 60
# docker stop espera 10 s a que el contenedor cierre solo antes de forzarlo.
TIMEOUT_DETENER = 60
# restart es un stop seguido de un start.
TIMEOUT_REINICIAR = 60
TIMEOUT_ELIMINAR = 60
TIMEOUT_ESCRIBIR = 60
TIMEOUT_VALIDAR = 60
# up -d descarga las imágenes que falten: con imágenes grandes, minutos.
TIMEOUT_ARRANCAR = 1800

# Consultas a internet que corren mientras se habla con el servidor.
_HILOS = ThreadPoolExecutor(max_workers=2)

# Código de salida con el que el script de escritura dice "ya existe".
YA_EXISTE = 3

Motor = namedtuple("Motor", "clave etiqueta binario version")

ETIQUETAS = {"docker": "Docker", "podman": "Podman"}

SIN_MOTORES = ("No hay ningún gestor de contenedores disponible en el "
               "servidor.\n\nPara usar esta característica instale uno "
               "(Docker o Podman), por ejemplo desde el Administrador de "
               "programas.")

# Una sola ida y vuelta. Por cada motor instalado sale una línea:
#     clave|ruta del binario|salida de --version
# --version no necesita permisos ni que el servicio esté en marcha, así que
# aquí solo se sabe que está instalado, no que se pueda usar.
_SCRIPT_DETECCION = r'''
export PATH="$PATH:/usr/sbin:/sbin:/usr/local/sbin:/usr/local/bin"
for m in docker podman; do
  bin=$(command -v "$m")
  if [ -n "$bin" ]; then
    ver=$("$bin" --version 2>/dev/null | head -n 1)
    echo "$m|$bin|$ver"
  fi
done
true
'''

CMD_DETECCION = "sh -c " + shlex.quote(_SCRIPT_DETECCION)


def detectar(salida):
    """Los motores instalados, a partir de la salida de CMD_DETECCION."""
    motores = []
    for linea in salida.splitlines():
        partes = linea.split("|", 2)
        if len(partes) != 3:
            continue
        clave, binario, version = (p.strip() for p in partes)
        if clave in ETIQUETAS:
            motores.append(Motor(clave, ETIQUETAS[clave], binario, version))
    return motores


def detectar_motores(ssh_client):
    """Los motores instalados en el servidor. Lanza SSHSessionError."""
    resultado = command.execute_command(ssh_client, CMD_DETECCION,
                                        timeout=TIMEOUT_DETECCION)
    return detectar(resultado.stdout)


def describir(motor):
    return motor.version or motor.etiqueta


def gestionable(motor):
    """Por ahora solo Docker se gestiona; Podman se detecta y nada más."""
    return motor.clave == "docker"


# --- Comandos de Docker --------------------------------------------------

# Una línea por contenedor, con los campos separados por tabuladores. Es el
# mismo orden que las columnas de la lista.
FORMATO_LISTA = "{{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}\t{{.ID}}"

CAMPOS = ("Nombre", "Imagen", "Estado", "Puertos", "ID")
COL_NOMBRE, COL_IMAGEN, COL_ESTADO, COL_PUERTOS, COL_ID = range(len(CAMPOS))


def cmd_listar(motor):
    return (shlex.quote(motor.binario) + " ps -a --format "
            + shlex.quote(FORMATO_LISTA))


def cmd_detener(motor, id_contenedor):
    return (shlex.quote(motor.binario) + " stop "
            + shlex.quote(id_contenedor))


def cmd_reiniciar(motor, id_contenedor):
    return (shlex.quote(motor.binario) + " restart "
            + shlex.quote(id_contenedor))


def cmd_eliminar(motor, id_contenedor):
    # Sin -v: los volúmenes anónimos pueden tener todos los datos del
    # contenedor, así que se conservan. Sin -f: uno en marcha no se borra.
    return (shlex.quote(motor.binario) + " rm "
            + shlex.quote(id_contenedor))


def leer_contenedores(salida):
    """Las filas de la lista, a partir de la salida de cmd_listar."""
    filas = []
    for linea in salida.splitlines():
        if not linea.strip():
            continue
        partes = linea.split("\t")
        partes += [""] * (len(CAMPOS) - len(partes))
        filas.append(partes[:len(CAMPOS)])
    return filas


def en_marcha(fila):
    """True si el contenedor está corriendo (también si está en pausa)."""
    return fila[COL_ESTADO].startswith("Up")


def resumen(filas):
    if not filas:
        return "No hay contenedores."
    if len(filas) == 1:
        return "1 contenedor."
    return f"{len(filas)} contenedores."


def cmd_sugerencias(motor):
    """Imágenes, redes y volúmenes del servidor, en tres bloques."""
    docker = shlex.quote(motor.binario)
    return (f"{docker} image ls --format '{{{{.Repository}}}}:{{{{.Tag}}}}'; "
            "echo ---; "
            f"{docker} network ls --format '{{{{.Name}}}}'; "
            "echo ---; "
            f"{docker} volume ls --format '{{{{.Name}}}}'")


def leer_sugerencias(salida):
    bloques = (salida.split("---\n") + ["", "", ""])[:3]
    imagenes, redes, volumenes = (
        [linea.strip() for linea in bloque.splitlines() if linea.strip()]
        for bloque in bloques)
    # Las imágenes sin nombre salen como "<none>:<none>".
    imagenes = sorted({i for i in imagenes if "<none>" not in i})
    return {"imagenes": imagenes, "redes_servidor": redes,
            "volumenes_servidor": volumenes}


def pedir_oficiales():
    """Empieza a pedir a GitHub la lista de imágenes oficiales, en paralelo.

    Devuelve un Future; la segunda vez la lista sale de la caché.
    """
    return _HILOS.submit(docker_hub.imagenes_oficiales)


def esperar_oficiales(pedido):
    return pedido.result(timeout=docker_hub.TIMEOUT * 2)


def sugerencias_asistente(resultado, oficiales):
    """Lo que el asistente de Compose ofrece en sus combos, y los avisos.

    `resultado` es la respuesta de cmd_sugerencias y `oficiales` la lista de
    imágenes oficiales, o None si no se pudo obtener.
    """
    servidor = leer_sugerencias(resultado.stdout)
    servidor["oficiales"] = oficiales or []
    # El asistente tapa la pantalla: el aviso se repite en el campo.
    servidor["sin_oficiales"] = oficiales is None

    avisos = []
    if not resultado.ok:
        # Sin sugerencias el asistente funciona igual.
        avisos.append("No se pudo consultar lo que hay en el servidor; "
                      "el asistente no mostrará sus imágenes, redes ni "
                      "volúmenes.")
    if oficiales is None:
        avisos.append("No se pudo obtener la lista de imágenes oficiales "
                      "de Docker (¿hay conexión a internet?).")
    return servidor, " ".join(avisos)


def ruta_en_carpeta_propia(ruta, proyecto):
    """La ruta dentro de una carpeta nueva con el nombre del proyecto, o None
    si ya está en una carpeta que se llama así."""
    carpeta = posixpath.dirname(ruta)
    if posixpath.basename(carpeta) == proyecto:
        return None
    return posixpath.join(carpeta, proyecto, posixpath.basename(ruta))


def cmd_escribir(ruta, sobrescribir):
    """Escribe lo que llegue por la entrada en `ruta`, creando la carpeta.

    Sin `sobrescribir`, si el archivo ya existe sale con YA_EXISTE sin tocar
    nada. LC_ALL=C deja los mensajes en inglés, que es como se reconoce
    "Permission denied" aunque el servidor esté en otro idioma.
    """
    carpeta, archivo = posixpath.dirname(ruta) or ".", shlex.quote(ruta)
    script = ""
    if not sobrescribir:
        script += f"[ -e {archivo} ] && exit {YA_EXISTE}; "
    script += f"mkdir -p -- {shlex.quote(carpeta)} && cat > {archivo}"
    return "LC_ALL=C sh -c " + shlex.quote(script)


def cmd_validar(motor, ruta):
    # config no arranca nada ni necesita el servicio de Docker en marcha:
    # solo lee el archivo y dice si Compose lo entiende.
    return (shlex.quote(motor.binario) + " compose -f " + shlex.quote(ruta)
            + " config --quiet")


def cmd_probar_shell(motor, id_contenedor):
    """Comprueba que el contenedor tiene sh, y con qué usuario se entra."""
    return (shlex.quote(motor.binario) + " exec " + shlex.quote(id_contenedor)
            + " sh -c 'id -un 2>/dev/null || id -u'")


def sin_shell(resultado):
    """True si el contenedor no tiene sh (imágenes distroless, scratch...)."""
    texto = (resultado.stderr + resultado.stdout).lower()
    return (resultado.exit_status in (126, 127)
            or "executable file not found" in texto
            or "no such file or directory" in texto)


def cmd_arrancar(motor, ruta):
    return (shlex.quote(motor.binario) + " compose -f " + shlex.quote(ruta)
            + " up -d")


def sin_permiso_compose(resultado):
    """El socket de Docker, o un archivo que el usuario no puede leer."""
    return "permission denied" in resultado.stderr.lower()


def falta_compose(resultado):
    """True si el servidor no tiene el plugin compose de Docker."""
    texto = resultado.stderr.lower()
    return ("is not a docker command" in texto
            or "unknown shorthand flag: 'f'" in texto
            or "unknown command" in texto)


def sin_permiso_archivo(resultado):
    return (resultado.exit_status != YA_EXISTE
            and "permission denied" in resultado.stderr.lower())


def sin_permiso(resultado):
    """True si Docker rechazó al usuario por no poder usar su socket."""
    texto = resultado.stderr.lower()
    return "permission denied" in texto and "docker" in texto


def necesita_root(resultado, falta_permiso=sin_permiso):
    """True si el comando falló por permisos y hay que repetirlo con sudo."""
    return not resultado.ok and falta_permiso(resultado)


class ErrorMotor(Exception):
    """El motor respondió, pero con un error (p. ej. el servicio no corre)."""


def error_motor(que, resultado):
    return ErrorMotor(
        que + ":\n\n"
        + (resultado.message or "El comando terminó con un error."))


def contenedor_para_entrar(fila, motor, con_sudo, clave, usuario):
    """El destino que el panel usa para ejecutar dentro del contenedor."""
    return command.Contenedor(
        id=fila[COL_ID], nombre=fila[COL_NOMBRE], imagen=fila[COL_IMAGEN],
        docker=motor.binario, sudo=con_sudo,
        clave=clave if con_sudo else None,
        usuario=usuario.strip())
