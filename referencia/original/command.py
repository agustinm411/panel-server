"""Ejecución de comandos sobre la sesión SSH activa.

Todo lo que se ejecuta desde el panel de administración corre en el servidor
remoto, nunca en la máquina local.

Cuando el usuario entra a un contenedor (`entrar_contenedor`), cada comando
se envuelve en `docker exec` y corre dentro de él. Como todas las secciones
del panel pasan por aquí, ninguna necesita saber dónde está trabajando. Lo que antes
iba con sudo, dentro del contenedor va como root con `docker exec -u 0`: los
contenedores casi nunca tienen sudo. Si el servidor necesita sudo para usar
Docker, es el propio `docker exec` el que va con sudo.
"""

import shlex
import socket
import threading
from collections import deque
from dataclasses import dataclass

DEFAULT_TIMEOUT = 30

# Tamaño de lectura del canal cuando la salida se sigue en vivo.
BLOQUE_LECTURA = 32768


CONEXION_PERDIDA = ("Se perdió la conexión con el servidor. Desconéctese y "
                    "vuelva a conectarse.")


class SSHSessionError(Exception):
    """La sesión SSH no está disponible o el comando no pudo completarse."""


class OperacionCancelada(SSHSessionError):
    """El usuario abortó un comando que estaba corriendo.

    No es un fallo: el comando se cortó porque se lo pidieron. Quien la
    atrapa no muestra un error, informa que la operación se canceló.
    """


class ContenedorPerdido(SSHSessionError):
    """El contenedor en el que se estaba trabajando se detuvo o ya no existe.

    Una vez que pasa, ningún comando más se envía: todos fallan con este
    error hasta que el usuario sale del contenedor desde el panel.
    """


class ConnectionLost(SSHSessionError):
    """La conexión se cortó mientras la aplicación seguía abierta.

    Se distingue del resto de los fallos porque no es un problema del comando
    ni de los datos: no hay nada que corregir y reintentar, hay que volver a
    conectarse. Sin esta distinción el usuario ve el mensaje interno de
    paramiko, que no le dice nada.
    """


@dataclass
class CommandResult:
    stdout: str
    stderr: str
    exit_status: int

    @property
    def ok(self) -> bool:
        return self.exit_status == 0

    @property
    def message(self) -> str:
        """Texto para mostrar al usuario: la salida real, o el error si falló."""
        return (self.stdout or self.stderr).strip()


class Cancelacion:
    """Permite abortar desde la interfaz un comando que corre en un hilo.

    Comprimir una carpeta grande puede llevar horas, así que la operación
    tiene que poder cortarse. El hilo que ejecuta registra aquí su canal; el
    botón Cancelar lo cierra desde el hilo de la interfaz, y la lectura que
    estaba bloqueada termina. El candado existe porque las dos cosas pasan en
    hilos distintos.
    """

    def __init__(self):
        self._canal = None
        self._pedida = False
        self._lock = threading.Lock()

    def asociar(self, canal):
        """Registra el canal en marcha; si ya se pidió cancelar, lo corta."""
        with self._lock:
            self._canal = canal
            pedida = self._pedida
        if pedida:
            self._cerrar(canal)

    def cancelar(self):
        with self._lock:
            self._pedida = True
            canal = self._canal
        if canal is not None:
            self._cerrar(canal)

    @property
    def pedida(self) -> bool:
        with self._lock:
            return self._pedida

    @staticmethod
    def _cerrar(canal):
        try:
            canal.close()
        except Exception:      # noqa: BLE001
            # El canal ya podía estar cerrado; cancelar no puede fallar.
            pass


# --- Trabajo dentro de un contenedor ---------------------------------------

@dataclass
class Contenedor:
    id: str
    nombre: str
    imagen: str
    docker: str                 # ruta del binario de docker en el servidor
    sudo: bool = False          # si docker necesita sudo en el servidor
    clave: str = None           # contraseña de sudo, si hace falta
    usuario: str = ""           # usuario con el que se entra
    perdido: bool = False
    al_perder: object = None    # se llama (desde cualquier hilo) al perderlo

    def descripcion(self):
        return f"«{self.nombre}» ({self.imagen})"


def entrar_contenedor(ssh_client, contenedor):
    """A partir de ahora, los comandos de esta conexión corren en el contenedor."""
    ssh_client.contenedor_destino = contenedor


def salir_contenedor(ssh_client):
    ssh_client.contenedor_destino = None


def contenedor_actual(ssh_client):
    return getattr(ssh_client, "contenedor_destino", None)


# Lo que responde Docker cuando el contenedor ya no puede recibir comandos.
_SIN_CONTENEDOR = ("is not running", "no such container", "is paused",
                   "is restarting")


def _destino(ssh_client, command, stdin_text, como_root):
    """El comando y su entrada tal como hay que enviarlos al servidor.

    Fuera de un contenedor no cambia nada. Dentro, el comando va en un
    `docker exec`, y si Docker necesita sudo, la contraseña va primero por
    la entrada. `sudo -k` fuerza a que la pida siempre: si sudo tuviera las
    credenciales en caché no la leería, y la contraseña le llegaría al
    comando del contenedor como si fuera parte de sus datos.
    """
    contenedor = contenedor_actual(ssh_client)
    if contenedor is None:
        return command, stdin_text
    if contenedor.perdido:
        raise ContenedorPerdido(_mensaje_perdido(contenedor))

    envuelto = (f"{shlex.quote(contenedor.docker)} exec -i "
                + ("-u 0 " if como_root else "")
                + f"{shlex.quote(contenedor.id)} sh -c {shlex.quote(command)}")
    if not contenedor.sudo:
        return envuelto, stdin_text

    envuelto = "sudo -k -S -p '' -- " + envuelto
    payload = (f"{contenedor.clave}\n" if contenedor.clave else "") \
        + (stdin_text or "")
    return envuelto, payload or None


def _mensaje_perdido(contenedor):
    return (f"El contenedor {contenedor.descripcion()} ya no está en marcha. "
            "Pulse «Salir del contenedor» en el panel para volver a trabajar "
            "en el servidor.")


def _comprobar_contenedor(ssh_client, resultado):
    """Si Docker dice que el contenedor ya no está, se deja de usarlo."""
    contenedor = contenedor_actual(ssh_client)
    if contenedor is None or resultado.exit_status == 0:
        return
    texto = (resultado.stderr + resultado.stdout).lower()
    if "error response from daemon" not in texto or \
            not any(frase in texto for frase in _SIN_CONTENEDOR):
        return
    contenedor.perdido = True
    if contenedor.al_perder is not None:
        contenedor.al_perder()
    raise ContenedorPerdido(_mensaje_perdido(contenedor))


def is_session_active(ssh_client) -> bool:
    if ssh_client is None:
        return False
    transport = ssh_client.get_transport()
    return transport is not None and transport.is_active()


def remote_username(ssh_client) -> str:
    if not is_session_active(ssh_client):
        return ""
    return ssh_client.get_transport().get_username() or ""


def execute_command(ssh_client, command: str, stdin_text: str = None,
                    timeout: int = DEFAULT_TIMEOUT,
                    como_root: bool = False,
                    en_servidor: bool = False) -> CommandResult:
    """Ejecuta un comando en el servidor remoto y devuelve su resultado completo.

    Si se entró a un contenedor, corre dentro de él; `como_root` lo ejecuta
    allí como root (fuera de un contenedor, para eso está `execute_sudo`).
    Con `en_servidor` corre en el servidor aunque se haya entrado a uno (ver
    `execute_en_servidor`).
    """
    _exigir_sesion(ssh_client)

    if not en_servidor:
        command, stdin_text = _destino(ssh_client, command, stdin_text,
                                       como_root)

    try:
        stdin, stdout, stderr = ssh_client.exec_command(command, timeout=timeout)

        if stdin_text is not None:
            stdin.write(stdin_text)
            stdin.flush()
        stdin.channel.shutdown_write()

        out = stdout.read().decode("utf-8", errors="replace")
        err = stderr.read().decode("utf-8", errors="replace")
        status = stdout.channel.recv_exit_status()
    except socket.timeout:
        raise SSHSessionError(f"El comando superó el tiempo límite de {timeout}s")
    except Exception as e:
        # La conexión pudo caerse entre la comprobación de arriba y esta
        # llamada, o en mitad de la lectura. Si el transporte quedó muerto, lo
        # que falló es la conexión y no el comando.
        if not is_session_active(ssh_client):
            raise ConnectionLost(CONEXION_PERDIDA)
        raise SSHSessionError(f"Fallo al ejecutar el comando: {e}")

    resultado = CommandResult(out, err, status)
    if not en_servidor:
        _comprobar_contenedor(ssh_client, resultado)
    return resultado


def execute_en_servidor(ssh_client, command: str, stdin_text: str = None,
                        timeout: int = DEFAULT_TIMEOUT, como_root: bool = False,
                        sudo_password: str = None) -> CommandResult:
    """Ejecuta en el servidor, aunque se haya entrado a un contenedor.

    Hay cosas que solo existen fuera del contenedor: quién ocupa el puerto
    80, los otros contenedores, el cron que dispara tareas dentro de él.
    Dentro de un contenedor, root en el servidor se consigue con la misma
    contraseña de sudo que usa Docker; si Docker no necesita sudo, no se
    tiene esa contraseña y quien llama no debe pedir `como_root`.
    """
    contenedor = contenedor_actual(ssh_client)
    if como_root:
        clave = contenedor.clave if contenedor is not None else sudo_password
        command, stdin_text = _envolver_sudo(command, clave, stdin_text)
    return execute_command(ssh_client, command, stdin_text=stdin_text or None,
                           timeout=timeout, en_servidor=True)


def _exigir_sesion(ssh_client):
    # Nunca haber conectado y haberse quedado sin conexión son dos cosas
    # distintas, y el usuario necesita saber cuál de las dos le pasó.
    if ssh_client is None:
        raise SSHSessionError("No hay una sesión SSH activa")
    if not is_session_active(ssh_client):
        raise ConnectionLost(CONEXION_PERDIDA)


def _abrir_canal(ssh_client, cancelacion):
    """Un canal nuevo en la conexión, asociado a la cancelación si la hay."""
    try:
        canal = ssh_client.get_transport().open_session(timeout=DEFAULT_TIMEOUT)
    except Exception as e:                          # noqa: BLE001
        if not is_session_active(ssh_client):
            raise ConnectionLost(CONEXION_PERDIDA)
        raise SSHSessionError(f"Fallo al abrir la sesión remota: {e}")
    if cancelacion is not None:
        cancelacion.asociar(canal)
    return canal


def execute_stream(ssh_client, command: str, al_llegar=None,
                   stdin_text: str = None, timeout: int = DEFAULT_TIMEOUT,
                   cancelacion: Cancelacion = None,
                   lineas_recordadas: int = 40,
                   como_root: bool = False) -> CommandResult:
    """Ejecuta un comando entregando su salida por líneas mientras corre.

    `execute_command` espera a que el comando termine para devolver todo
    junto; eso sirve para un `chmod`, no para una compresión que tarda una
    hora y de la que hay que ir mostrando el avance.

    `al_llegar(linea)` recibe cada línea apenas llega. Corre en el hilo que
    llamó (el de una tarea del servidor web), así que lo que haga con ella
    tiene que poder hacerse desde cualquier hilo.

    La salida de error va mezclada con la normal: las herramientas de
    compresión informan el avance por una u otra según cuál sea y si escriben
    a un archivo o a una tubería, y separarlas obligaría a leer dos flujos en
    paralelo para no bloquearse. Del total se recuerdan las últimas
    `lineas_recordadas` líneas, que son las que explican un fallo.

    `timeout` es el tiempo máximo sin recibir nada, no la duración total: un
    comando puede tardar horas mientras siga dando señales de vida. None
    espera indefinidamente.
    """
    _exigir_sesion(ssh_client)
    command, stdin_text = _destino(ssh_client, command, stdin_text, como_root)
    canal = _abrir_canal(ssh_client, cancelacion)

    ultimas = deque(maxlen=lineas_recordadas)
    try:
        canal.settimeout(timeout)
        canal.set_combine_stderr(True)
        canal.exec_command(command)

        if stdin_text:
            canal.sendall(stdin_text.encode("utf-8"))
        canal.shutdown_write()

        pendiente = ""
        while True:
            datos = canal.recv(BLOQUE_LECTURA)
            if not datos:
                break

            # El retorno de carro también termina línea: 7-Zip y rar dibujan
            # el porcentaje reescribiendo la misma con '\r', y sin esto el
            # avance no llegaría hasta el final del comando.
            texto = datos.decode("utf-8", errors="replace")
            texto = texto.replace("\r\n", "\n").replace("\r", "\n")
            # Se parte solo lo recién llegado: una línea muy larga no se
            # vuelve a recorrer entera con cada bloque.
            if "\n" not in texto:
                pendiente += texto
                continue
            *lineas, resto = texto.split("\n")
            lineas[0] = pendiente + lineas[0]
            pendiente = resto

            for linea in lineas:
                ultimas.append(linea)
                if al_llegar is not None:
                    al_llegar(linea)

        if pendiente:
            ultimas.append(pendiente)
            if al_llegar is not None:
                al_llegar(pendiente)

        estado = canal.recv_exit_status()
    except socket.timeout:
        raise SSHSessionError(
            f"El comando estuvo {timeout}s sin dar señales de vida")
    except Exception as e:                          # noqa: BLE001
        # Cancelar cierra el canal por debajo, así que la lectura falla: eso
        # no es un error, es lo que se pidió.
        if cancelacion is not None and cancelacion.pedida:
            raise OperacionCancelada("La operación se canceló")
        if not is_session_active(ssh_client):
            raise ConnectionLost(CONEXION_PERDIDA)
        raise SSHSessionError(f"Fallo al ejecutar el comando: {e}")
    finally:
        canal.close()

    if cancelacion is not None and cancelacion.pedida:
        raise OperacionCancelada("La operación se canceló")

    resultado = CommandResult("\n".join(ultimas), "", estado)
    _comprobar_contenedor(ssh_client, resultado)
    return resultado


def execute_binary(ssh_client, command: str, entrada=None, salida=None,
                   al_avanzar=None, timeout: int = None,
                   como_root: bool = False, stdin_text: str = None,
                   cancelacion: Cancelacion = None) -> CommandResult:
    """Ejecuta un comando pasando datos binarios, sin convertirlos a texto.

    `entrada` es un archivo abierto en binario cuyo contenido llega al
    comando por su entrada; `salida`, uno donde se escribe lo que el comando
    devuelva. `al_avanzar(bytes)` recibe lo transferido hasta el momento, y
    si lanza una excepción la transferencia se corta. Sirve para mover
    archivos a un contenedor, donde SFTP no llega.

    `stdin_text` llega antes que `entrada` (una contraseña, por ejemplo).
    Con `cancelacion`, cancelar corta el canal, igual que en
    `execute_stream`.

    El resultado trae solo la salida de error; la normal fue a `salida`.
    """
    _exigir_sesion(ssh_client)
    command, previo = _destino(ssh_client, command, stdin_text, como_root)
    canal = _abrir_canal(ssh_client, cancelacion)

    hechos = 0
    try:
        canal.settimeout(timeout)
        canal.exec_command(command)
        if previo:
            canal.sendall(previo.encode("utf-8"))
        if entrada is not None:
            try:
                while True:
                    bloque = entrada.read(BLOQUE_LECTURA)
                    if not bloque:
                        break
                    canal.sendall(bloque)
                    hechos += len(bloque)
                    if al_avanzar is not None:
                        al_avanzar(hechos)
            except OSError:
                # El comando puede terminar sin leer toda la entrada (un
                # cliente SQL que se detiene en el primer error) y entonces
                # el canal se cierra. No es un fallo de la conexión: lo que
                # importa es lo que dijo el comando, que se lee abajo.
                if cancelacion is not None and cancelacion.pedida:
                    raise
                if not canal.status_event.wait(5):
                    raise
        canal.shutdown_write()

        while True:
            bloque = canal.recv(BLOQUE_LECTURA)
            if not bloque:
                break
            if salida is not None:
                salida.write(bloque)
            hechos += len(bloque)
            if al_avanzar is not None:
                al_avanzar(hechos)

        errores = bytearray()
        while True:
            bloque = canal.recv_stderr(BLOQUE_LECTURA)
            if not bloque:
                break
            errores += bloque
        estado = canal.recv_exit_status()
    except socket.timeout:
        raise SSHSessionError(
            f"El comando estuvo {timeout}s sin dar señales de vida")
    except (SSHSessionError, OSError, EOFError):
        if cancelacion is not None and cancelacion.pedida:
            raise OperacionCancelada("La operación se canceló")
        if not is_session_active(ssh_client):
            raise ConnectionLost(CONEXION_PERDIDA)
        raise
    finally:
        canal.close()

    if cancelacion is not None and cancelacion.pedida:
        raise OperacionCancelada("La operación se canceló")

    resultado = CommandResult("", errores.decode("utf-8", errors="replace"),
                              estado)
    _comprobar_contenedor(ssh_client, resultado)
    return resultado


def sudo_available_without_password(ssh_client, timeout: int = DEFAULT_TIMEOUT) -> bool:
    """True si el usuario puede usar sudo sin que le pidan la contraseña."""
    return execute_command(ssh_client, "sudo -n -v", timeout=timeout).ok


def execute_sudo(ssh_client, command: str, password: str = None,
                 stdin_text: str = None,
                 timeout: int = DEFAULT_TIMEOUT) -> CommandResult:
    """Ejecuta un comando como root.

    Usa `sudo -S` para leer la contraseña por stdin y `-p ''` para suprimir el
    prompt, de modo que no contamine la salida. No se usa `sudo -i` porque abre
    un shell de login interactivo que no puede funcionar sin terminal.

    `stdin_text` se entrega al comando: sudo consume solo la primera línea (la
    contraseña) y el resto llega al proceso hijo. Sirve para pasarle datos
    sensibles a algo como `chpasswd` sin exponerlos en la línea de comandos.

    Dentro de un contenedor no se usa sudo: el comando va como root.
    """
    if contenedor_actual(ssh_client) is not None:
        return execute_command(ssh_client, command, stdin_text=stdin_text,
                               timeout=timeout, como_root=True)
    wrapped, payload = _envolver_sudo(command, password, stdin_text)
    return execute_command(ssh_client, wrapped, stdin_text=payload or None,
                           timeout=timeout)


def _envolver_sudo(command: str, password: str, stdin_text: str):
    """El comando envuelto en sudo y lo que hay que darle por la entrada."""
    wrapped = f"sudo -S -p '' -- /bin/sh -c {shlex.quote(command)}"

    payload = ""
    if password:
        payload += f"{password}\n"
    if stdin_text:
        payload += stdin_text

    return wrapped, payload


def execute_sudo_stream(ssh_client, command: str, password: str = None,
                        al_llegar=None, stdin_text: str = None,
                        timeout: int = DEFAULT_TIMEOUT,
                        cancelacion: Cancelacion = None) -> CommandResult:
    """`execute_stream` para lo que hay que correr como root."""
    if contenedor_actual(ssh_client) is not None:
        return execute_stream(ssh_client, command, al_llegar=al_llegar,
                              stdin_text=stdin_text, timeout=timeout,
                              cancelacion=cancelacion, como_root=True)
    wrapped, payload = _envolver_sudo(command, password, stdin_text)
    return execute_stream(ssh_client, wrapped, al_llegar=al_llegar,
                          stdin_text=payload or None, timeout=timeout,
                          cancelacion=cancelacion)


def execute_sudo_binary(ssh_client, command: str, password: str = None,
                        entrada=None, salida=None, al_avanzar=None,
                        stdin_text: str = None, timeout: int = None,
                        cancelacion: Cancelacion = None) -> CommandResult:
    """`execute_binary` para lo que hay que correr como root."""
    if contenedor_actual(ssh_client) is not None:
        return execute_binary(ssh_client, command, entrada, salida,
                              al_avanzar, timeout, como_root=True,
                              stdin_text=stdin_text, cancelacion=cancelacion)
    wrapped, payload = _envolver_sudo(command, password, stdin_text)
    return execute_binary(ssh_client, wrapped, entrada, salida, al_avanzar,
                          timeout, stdin_text=payload or None,
                          cancelacion=cancelacion)


def verify_root(ssh_client, password: str = None,
                timeout: int = DEFAULT_TIMEOUT) -> bool:
    """Comprueba de forma efectiva que sudo funciona, preguntando quién somos."""
    result = execute_sudo(ssh_client, "id -un", password, timeout=timeout)
    return result.ok and result.stdout.strip() == "root"
