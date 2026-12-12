"""Sesiones de la web y la conexión SSH de cada una.

El estado de la conexión (el SSHClient, la contraseña de sudo, si ya se es
root) vive en `Conexion`, y cada sesión web tiene a lo sumo una. Nada de
esto sale del servidor: el navegador solo guarda el identificador de la
sesión en una cookie, y las contraseñas quedan en memoria y se olvidan al
desconectar o al vencer la sesión.

Las peticiones llegan en hilos distintos, así que el estado que se toca se
cuida con candados. paramiko ya admite varios canales a la vez sobre la
misma conexión.
"""

import secrets
import shutil
import threading
import time

import command
from web import config
from web.tareas import Tareas


class NecesitaRoot(Exception):
    """La operación va como root y la sesión todavía no se elevó.

    No es un error para mostrar: la página lo recibe, pide la contraseña de
    sudo si hace falta, eleva y vuelve a intentar.
    """


class Conexion:
    """La conexión SSH de una sesión web, con su elevación de privilegios."""

    def __init__(self, ssh_client, descripcion):
        self.ssh_client = ssh_client
        self.descripcion = descripcion          # usuario@servidor[:puerto]
        self.sudo_password = None
        self.is_root = False
        # Lo que conviene no volver a pedirle al servidor en cada petición,
        # como la lista de paquetes. Es de esta conexión: una nueva empieza
        # vacía, y así nunca se mezclan datos de dos servidores.
        self.cache = {}
        self._lock = threading.Lock()

    # --- Estado -----------------------------------------------------------

    def activa(self):
        return command.is_session_active(self.ssh_client)

    def contenedor(self):
        return command.contenedor_actual(self.ssh_client)

    def es_root(self):
        """Dentro de un contenedor lo que pide root va con docker exec -u 0."""
        return self.is_root or self.contenedor() is not None

    def exigir_root(self):
        """Lanza NecesitaRoot si la sesión no está elevada.

        Se comprueba antes de lanzar una tarea: desde su hilo ya no se le
        puede pedir la contraseña a la página, que es quien eleva.
        """
        if not self.es_root():
            raise NecesitaRoot()

    def cerrar(self):
        self.olvidar_elevacion()
        try:
            self.ssh_client.close()
        except Exception:                       # noqa: BLE001
            # Cerrar una conexión ya caída no puede impedir cerrar la sesión.
            pass

    def olvidar_elevacion(self):
        with self._lock:
            self.is_root = False
            self.sudo_password = None

    # --- Ejecución --------------------------------------------------------

    def correr(self, cmd, como_root=False, stdin_text=None,
               timeout=command.DEFAULT_TIMEOUT):
        """Punto único de ejecución remota, como `run_remote` en el panel.

        Si hace falta root y la sesión no está elevada, lanza NecesitaRoot en
        vez de preguntar: quien pregunta es la página.
        """
        try:
            if como_root:
                if not self.es_root():
                    raise NecesitaRoot()
                return command.execute_sudo(self.ssh_client, cmd,
                                            self.sudo_password,
                                            stdin_text=stdin_text,
                                            timeout=timeout)
            return command.execute_command(self.ssh_client, cmd,
                                           stdin_text=stdin_text,
                                           timeout=timeout)
        except command.ConnectionLost:
            # La elevación de una conexión que ya no existe no vale nada.
            self.olvidar_elevacion()
            raise

    def correr_en_vivo(self, cmd, como_root=False, al_llegar=None,
                       timeout=command.DEFAULT_TIMEOUT, cancelacion=None):
        """`correr` entregando la salida por líneas mientras llega.

        Se usa desde el hilo de una tarea (ver `tareas`). La elevación tiene
        que estar conseguida antes de lanzarla: desde el hilo no se le puede
        preguntar nada a la página.
        """
        try:
            if como_root:
                if not self.es_root():
                    raise NecesitaRoot()
                return command.execute_sudo_stream(
                    self.ssh_client, cmd, self.sudo_password,
                    al_llegar=al_llegar, timeout=timeout,
                    cancelacion=cancelacion)
            return command.execute_stream(
                self.ssh_client, cmd, al_llegar=al_llegar, timeout=timeout,
                cancelacion=cancelacion, lineas_recordadas=400)
        except command.ConnectionLost:
            self.olvidar_elevacion()
            raise

    def correr_binario(self, cmd, como_root=False, entrada=None, salida=None,
                       stdin_text=None, cancelacion=None):
        """`correr` pasando datos binarios (ver `command.execute_binary`).

        Como `correr_en_vivo`, se usa desde el hilo de una tarea: la
        elevación tiene que estar conseguida antes.
        """
        try:
            if como_root:
                if not self.es_root():
                    raise NecesitaRoot()
                return command.execute_sudo_binary(
                    self.ssh_client, cmd, self.sudo_password, entrada=entrada,
                    salida=salida, stdin_text=stdin_text,
                    cancelacion=cancelacion)
            return command.execute_binary(
                self.ssh_client, cmd, entrada=entrada, salida=salida,
                stdin_text=stdin_text, cancelacion=cancelacion)
        except command.ConnectionLost:
            self.olvidar_elevacion()
            raise

    def correr_en_servidor(self, cmd, como_root=False, stdin_text=None,
                           timeout=command.DEFAULT_TIMEOUT):
        """`correr` en el servidor aunque se haya entrado a un contenedor.

        Dentro de un contenedor, root en el servidor solo se tiene si Docker
        necesita sudo (ver `command.execute_en_servidor`).
        """
        if self.contenedor() is None:
            return self.correr(cmd, como_root, stdin_text, timeout)
        try:
            return command.execute_en_servidor(
                self.ssh_client, cmd, stdin_text=stdin_text, timeout=timeout,
                como_root=como_root)
        except command.ConnectionLost:
            self.olvidar_elevacion()
            raise

    def correr_o_none(self, cmd, como_root):
        """`correr` con la firma que esperan las funciones de `logica`.

        Esas funciones reciben `correr(cmd, as_root)` y entienden None como
        "no se obtuvieron privilegios".
        """
        try:
            return self.correr(cmd, como_root)
        except NecesitaRoot:
            return None

    # --- Elevación --------------------------------------------------------

    def sudo_sin_clave(self):
        return command.sudo_available_without_password(self.ssh_client)

    def elevar(self, clave=None):
        """Verifica sudo y, si funciona, deja la sesión elevada. True si quedó."""
        if self.es_root():
            return True
        if not command.verify_root(self.ssh_client, clave or None):
            return False
        with self._lock:
            self.sudo_password = clave or None
            self.is_root = True
        return True


class Descargas:
    """Descargas preparadas, a la espera de que el navegador las pida.

    Descargar va en dos pasos. Primero la página pide preparar: ahí se
    comprueba que se puede leer lo pedido (y, si son varios elementos, se
    arma el zip), y cualquier fallo vuelve como un mensaje que la página
    muestra. Recién después el navegador baja el resultado con un enlace
    normal, que es lo que le permite guardarlo sin cargarlo en memoria. Si
    la descarga fallara en ese segundo paso, el navegador solo diría
    "error de red", sin explicar nada.
    """

    VIGENCIA = 10 * 60

    def __init__(self):
        self._planes = {}         # token -> (preparado_en, plan)
        self._lock = threading.Lock()

    def guardar(self, plan):
        self.limpiar(vencidas=True)
        token = secrets.token_urlsafe(24)
        with self._lock:
            self._planes[token] = (time.monotonic(), plan)
        return token

    def tomar(self, token):
        """El plan de ese token, una sola vez. None si no existe o venció."""
        with self._lock:
            guardado = self._planes.pop(token, None)
        if guardado is None:
            return None
        preparado, plan = guardado
        if time.monotonic() - preparado > self.VIGENCIA:
            descartar(plan)
            return None
        return plan

    def limpiar(self, vencidas=False):
        ahora = time.monotonic()
        with self._lock:
            tokens = [t for t, (preparado, _) in self._planes.items()
                      if not vencidas or ahora - preparado > self.VIGENCIA]
            planes = [self._planes.pop(t)[1] for t in tokens]
        for plan in planes:
            descartar(plan)


def descartar(plan):
    """Borra lo que un plan de descarga haya dejado en el disco."""
    if plan.get("temporal"):
        shutil.rmtree(plan["temporal"], ignore_errors=True)


class Sesion:
    """Una sesión web: quién entró y, si ya se conectó, su conexión SSH."""

    def __init__(self, usuario):
        self.id = secrets.token_urlsafe(32)
        # Se exige en la cabecera X-CSRF-Token de toda petición que cambia
        # algo. Otra página no puede leerlo, así que no puede falsificarla.
        self.csrf = secrets.token_urlsafe(32)
        self.usuario = usuario
        self.creada = time.monotonic()
        self.ultimo_uso = self.creada
        self.conexion = None
        self.descargas = Descargas()
        self.tareas = Tareas()
        self._lock = threading.Lock()

    def vencida(self, ahora):
        # Mientras corre una operación la sesión no vence por inactividad:
        # cerrarla cortaría la conexión SSH y, con ella, una instalación a
        # medias. El tope de duración total vale igual.
        inactiva = (ahora - self.ultimo_uso > config.INACTIVIDAD_MAXIMA
                    and not self.tareas.hay_en_curso())
        return inactiva or ahora - self.creada > config.DURACION_MAXIMA

    def tocar(self):
        self.ultimo_uso = time.monotonic()

    def poner_conexion(self, conexion):
        with self._lock:
            anterior, self.conexion = self.conexion, conexion
        if anterior is not None:
            anterior.cerrar()

    def cerrar(self):
        self.poner_conexion(None)
        self.descargas.limpiar()


class Sesiones:
    """Todas las sesiones abiertas, con su vencimiento."""

    REVISION = 60       # segundos entre barridas de sesiones vencidas

    def __init__(self):
        self._sesiones = {}
        self._lock = threading.Lock()
        hilo = threading.Thread(target=self._barrer_siempre, daemon=True,
                                name="barrido-sesiones")
        hilo.start()

    def crear(self, usuario):
        sesion = Sesion(usuario)
        with self._lock:
            self._sesiones[sesion.id] = sesion
        return sesion

    def obtener(self, identificador):
        """La sesión viva con ese identificador, o None."""
        if not identificador:
            return None
        with self._lock:
            sesion = self._sesiones.get(identificador)
        if sesion is None:
            return None
        if sesion.vencida(time.monotonic()):
            self.cerrar(identificador)
            return None
        sesion.tocar()
        return sesion

    def cerrar(self, identificador):
        with self._lock:
            sesion = self._sesiones.pop(identificador, None)
        if sesion is not None:
            sesion.cerrar()

    def cerrar_de(self, usuario):
        """Cierra todas las sesiones de una cuenta (por ejemplo, si se borró)."""
        with self._lock:
            ids = [i for i, s in self._sesiones.items() if s.usuario == usuario]
        for identificador in ids:
            self.cerrar(identificador)

    def _barrer_siempre(self):
        while True:
            time.sleep(self.REVISION)
            ahora = time.monotonic()
            with self._lock:
                vencidas = [i for i, s in self._sesiones.items()
                            if s.vencida(ahora)]
            for identificador in vencidas:
                self.cerrar(identificador)
            # Lo preparado para descargar y nunca pedido ocupa disco.
            with self._lock:
                vivas = list(self._sesiones.values())
            for sesion in vivas:
                sesion.descargas.limpiar(vencidas=True)
