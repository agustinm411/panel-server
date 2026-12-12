"""Operaciones largas en segundo plano, con su salida en vivo.

Instalar un paquete puede tardar minutos, y una petición HTTP abierta tanto
tiempo termina cortada por el navegador o por lo que haya en el medio. Por
eso la operación corre en un hilo del servidor web: la petición que la pide
vuelve enseguida con el identificador de la tarea, y la página pregunta cada
tanto cómo va (`GET /api/tareas/{id}`), recibiendo las líneas nuevas de la
salida desde la última vez que preguntó.

La tarea no depende de que la página siga abierta: si se cierra la pestaña,
sigue corriendo, y al volver se retoma lo que haya (`GET /api/tareas`).

Cada tarea pertenece a un grupo ("paquetes", por ejemplo). En un grupo corre
una sola tarea a la vez: no se lanza una operación mientras hay otra en
curso.
"""

import secrets
import threading
import time
from collections import deque
from itertools import islice

import command

# Las líneas se guardan hasta este tope; las más viejas se descartan. Es de
# sobra para seguir una instalación y para leer por qué falló.
MAXIMO_LINEAS = 5000

# Una tarea terminada se conserva este tiempo, para que la página que la
# siguía pueda leer el resultado aunque haya estado cerrada un rato.
CONSERVAR_TERMINADA = 60 * 60

CORRIENDO = "corriendo"
TERMINADA = "terminada"
FALLIDA = "fallida"
CANCELADA = "cancelada"


class TareaOcupada(Exception):
    """Ya hay una tarea en curso en ese grupo."""

    def __init__(self, tarea):
        super().__init__(f"Hay una operación en curso: {tarea.titulo}")
        self.tarea = tarea


class Tarea:
    def __init__(self, grupo, titulo, cancelable=False):
        self.id = secrets.token_urlsafe(12)
        self.grupo = grupo
        self.titulo = titulo
        self.cancelable = cancelable
        self.cancelacion = command.Cancelacion() if cancelable else None
        self.estado = CORRIENDO
        self.resultado = None
        # Avance que la tarea informa por su cuenta, aparte de las líneas
        # (la compresión: porcentaje y detalle). None si no informa.
        self.progreso = None
        self.error = None
        self.codigo_error = None
        self.creada = time.time()
        self.terminada_en = None
        # Número de la primera línea que sigue guardada y de la próxima.
        self._primera = 0
        self._siguiente = 0
        self._lineas = deque(maxlen=MAXIMO_LINEAS)
        self._lock = threading.Lock()

    def agregar(self, linea):
        """Anota una línea de salida. Se llama desde el hilo de la tarea."""
        with self._lock:
            if len(self._lineas) == self._lineas.maxlen:
                self._primera += 1
            self._lineas.append(linea)
            self._siguiente += 1

    def lineas_desde(self, desde):
        """Las líneas nuevas a partir de `desde`, y el número siguiente."""
        with self._lock:
            desde = max(desde, self._primera)
            nuevas = list(islice(self._lineas, desde - self._primera, None))
            return nuevas, self._siguiente

    def describir(self, desde=0):
        lineas, siguiente = self.lineas_desde(desde)
        return {
            "id": self.id,
            "grupo": self.grupo,
            "titulo": self.titulo,
            "estado": self.estado,
            "cancelable": self.cancelable and self.estado == CORRIENDO,
            "lineas": lineas,
            "siguiente": siguiente,
            "resultado": self.resultado,
            "progreso": self.progreso,
            "error": self.error,
            "codigo_error": self.codigo_error,
            "segundos": int((self.terminada_en or time.time()) - self.creada),
        }

    def cancelar(self):
        if self.cancelacion is not None:
            self.cancelacion.cancelar()


class Tareas:
    """Las tareas de una sesión web."""

    def __init__(self):
        self._tareas = {}
        self._lock = threading.Lock()

    def lanzar(self, grupo, titulo, trabajo, cancelable=False):
        """Arranca `trabajo(tarea)` en un hilo. Devuelve la tarea.

        Lo que `trabajo` devuelva queda como resultado (tiene que poder
        pasarse a JSON). Si lanza una excepción, su texto queda como error.
        """
        with self._lock:
            self._limpiar()
            en_curso = self._en_curso(grupo)
            if en_curso is not None:
                raise TareaOcupada(en_curso)
            tarea = Tarea(grupo, titulo, cancelable)
            self._tareas[tarea.id] = tarea

        def correr():
            try:
                tarea.resultado = trabajo(tarea)
                tarea.estado = TERMINADA
            except command.OperacionCancelada as e:
                tarea.error = str(e)
                tarea.estado = CANCELADA
            except Exception as e:                  # noqa: BLE001
                # Cualquier fallo tiene que quedar anotado: si no, la página
                # se quedaría esperando una tarea que ya no termina.
                tarea.error = str(e) or e.__class__.__name__
                tarea.codigo_error = ("conexion_perdida"
                                      if isinstance(e, command.ConnectionLost)
                                      else "error")
                tarea.estado = FALLIDA
            finally:
                tarea.terminada_en = time.time()

        threading.Thread(target=correr, daemon=True,
                         name=f"tarea-{grupo}").start()
        return tarea

    def obtener(self, identificador):
        with self._lock:
            return self._tareas.get(identificador)

    def del_grupo(self, grupo):
        """La tarea más reciente del grupo, o None."""
        with self._lock:
            del_grupo = [t for t in self._tareas.values() if t.grupo == grupo]
        return max(del_grupo, key=lambda t: t.creada, default=None)

    def hay_en_curso(self):
        with self._lock:
            return any(t.estado == CORRIENDO for t in self._tareas.values())

    def exigir_libre(self, grupo):
        """Lanza TareaOcupada si hay una tarea en curso en el grupo."""
        with self._lock:
            en_curso = self._en_curso(grupo)
        if en_curso is not None:
            raise TareaOcupada(en_curso)

    def _en_curso(self, grupo):
        for tarea in self._tareas.values():
            if tarea.grupo == grupo and tarea.estado == CORRIENDO:
                return tarea
        return None

    def _limpiar(self):
        ahora = time.time()
        for identificador in [i for i, t in self._tareas.items()
                              if t.terminada_en is not None
                              and ahora - t.terminada_en > CONSERVAR_TERMINADA]:
            del self._tareas[identificador]
