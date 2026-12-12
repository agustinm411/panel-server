"""Motores de compresión del servidor remoto: detección y órdenes de cada uno.

Como `paquetes` o `motores_bd`, este módulo no sabe nada de la web ni de
paramiko. Solo sabe qué hay instalado en el servidor, qué parámetros admite
cada motor y cómo se arma el comando de cada operación. Quien los ejecuta es
`logica.compresion`, desde una tarea del servidor web.

Un formato aparece en la lista solo si están todas sus piezas: `.tar.zst`
necesita `tar` y `zstd`, `.zip` necesita `zip` o `7z`. Y lo mismo por
separado para descomprimir, porque hay formatos que el servidor puede abrir
pero no crear: `unrar` sin `rar` es el caso habitual.

Cuando hay una versión paralela del mismo compresor (`pigz` por `gzip`,
`pbzip2` por `bzip2`) se usa esa, que es idéntica en formato y aprovecha las
vCPU del servidor.

Los parámetros no están escritos en la interfaz: cada motor declara los que
admite con `Parametro`, y la página arma sus controles a partir de esa lista.
Así agregar un motor no obliga a tocar la interfaz.
"""

import posixpath
import re
import shlex
from dataclasses import dataclass, field

KiB = 1024
MiB = 1024 * 1024
GiB = 1024 * 1024 * 1024

# Tipos de control que un parámetro le pide a la interfaz.
ELECCION = "eleccion"   # lista desplegable de opciones cerradas
ENTERO = "entero"       # número dentro de un rango
CASILLA = "casilla"     # sí o no
TEXTO = "texto"         # texto libre

# Binarios que se buscan en el servidor.
BINARIOS = [
    "tar", "gzip", "pigz", "bzip2", "pbzip2", "lbzip2", "xz", "zstd",
    "lz4", "lzop", "lzip", "plzip", "brotli", "7zz", "7z", "7za",
    "zip", "unzip", "rar", "unrar",
    # No comprime nada: mide cuánto lleva leído del archivo al descomprimir.
    "dd",
]

# Tamaño de volumen: "100m", "4g", "1500k" o un número de bytes.
VOLUMEN_RE = re.compile(r"^\d+[kmgKMG]?$")


# --- Detección -----------------------------------------------------------

# Una sola ida y vuelta. Sale una línea por binario encontrado, más las
# vCPU y la memoria del servidor, que son los dos límites reales de lo que
# el usuario puede pedir.
_SCRIPT_DETECCION = r'''
export PATH="$PATH:/usr/sbin:/sbin:/usr/local/bin:/usr/local/sbin:/opt/bin"
for b in %(binarios)s; do
  p=$(command -v "$b" 2>/dev/null) || continue
  [ -n "$p" ] || continue
  # bzip2 no entiende --version: comprime la entrada y escupe binario. Se
  # deja solo texto imprimible, sin la barra que separa los campos, y
  # acotado: de esta línea únicamente se lee el número de versión.
  v=$("$b" --version </dev/null 2>&1 | head -n 1 | tr -cd '[:print:]'       | tr -d '|' | cut -c1-120)
  echo "bin|$b|$p|$v"
done
echo "cpus|$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null \
  || grep -c '^processor' /proc/cpuinfo 2>/dev/null || echo 1)"
echo "mem|$(awk '/^MemTotal:/{print $2*1024}' /proc/meminfo 2>/dev/null)|$(awk '/^MemAvailable:/{print $2*1024}' /proc/meminfo 2>/dev/null)"
tar --version </dev/null 2>/dev/null | head -n 1 | grep -qi 'gnu tar' && echo "cap|tar-gnu"
dd if=/dev/null of=/dev/null status=progress >/dev/null 2>&1 && echo "cap|dd-progreso"
true
''' % {"binarios": " ".join(BINARIOS)}

CMD_DETECCION = "sh -c " + shlex.quote(_SCRIPT_DETECCION)


@dataclass
class Herramienta:
    clave: str
    ruta: str
    version: str = ""

    @property
    def numero_version(self):
        """La versión como tupla de enteros, para poder comparar."""
        m = re.search(r"(\d+(?:\.\d+)+)", self.version)
        if not m:
            return ()
        return tuple(int(p) for p in m.group(1).split("."))


@dataclass
class Entorno:
    """Lo que el servidor puede hacer: herramientas, vCPU y memoria."""

    herramientas: dict = field(default_factory=dict)
    cpus: int = 1
    memoria_total: int = 0
    memoria_disponible: int = 0
    capacidades: set = field(default_factory=set)

    def tiene(self, *claves):
        """True si están todas las herramientas indicadas."""
        return all(clave in self.herramientas for clave in claves)

    def alguna(self, *claves):
        """La primera herramienta presente, en orden de preferencia."""
        for clave in claves:
            if clave in self.herramientas:
                return clave
        return None

    def ruta(self, clave):
        herramienta = self.herramientas.get(clave)
        return herramienta.ruta if herramienta else clave

    def version(self, clave):
        herramienta = self.herramientas.get(clave)
        return herramienta.numero_version if herramienta else ()


    @property
    def zstd_mt(self):
        """zstd solo comprime en paralelo si se compiló con multihilo.

        El propio banner de versión lo dice ("multi-threaded"); preguntárselo
        es más fiable que suponerlo por el número de versión.
        """
        herramienta = self.herramientas.get("zstd")
        return bool(herramienta) and "multi-thread" in herramienta.version.lower()

    @property
    def xz_mt(self):
        """xz comprime en paralelo desde la versión 5.2."""
        return self.version("xz") >= (5, 2)

    @property
    def dd_progreso(self):
        """True si el dd del servidor sabe informar lo que lleva copiado.

        Es la única forma portátil de saber cuánto se lleva descomprimido: el
        tamaño del contenido no se conoce, pero el del archivo sí. La opción
        es de coreutils 8.24 (2015), pero se comprueba probándola y no por el
        número de versión, que en las reescrituras como uutils empieza de
        cero otra vez.
        """
        return "dd-progreso" in self.capacidades

    @property
    def memoria_util(self):
        """Con cuánta memoria se puede contar para elegir el diccionario."""
        return self.memoria_disponible or self.memoria_total or 0


def detectar(salida):
    """Arma el Entorno a partir de la salida de CMD_DETECCION."""
    entorno = Entorno()
    for linea in salida.splitlines():
        partes = linea.split("|")
        if not partes:
            continue

        if partes[0] == "bin" and len(partes) >= 4:
            clave, ruta, version = partes[1], partes[2], "|".join(partes[3:])
            if ruta:
                entorno.herramientas[clave] = Herramienta(clave, ruta,
                                                          version.strip())
        elif partes[0] == "cpus" and len(partes) >= 2:
            entorno.cpus = max(1, _entero(partes[1], 1))
        elif partes[0] == "mem" and len(partes) >= 3:
            entorno.memoria_total = _entero(partes[1], 0)
            entorno.memoria_disponible = _entero(partes[2], 0)
        elif partes[0] == "cap" and len(partes) >= 2:
            entorno.capacidades.add(partes[1])

    return entorno


def _entero(texto, respaldo):
    try:
        return int(float(texto.strip()))
    except (TypeError, ValueError):
        return respaldo


# --- Tamaños --------------------------------------------------------------

def tamano_legible(bytes_):
    valor = float(bytes_ or 0)
    for unidad in ("B", "KiB", "MiB", "GiB", "TiB"):
        if valor < 1024 or unidad == "TiB":
            if unidad == "B":
                return f"{valor:.0f} B"
            return f"{valor:.0f} {unidad}" if valor == int(valor) \
                else f"{valor:.1f} {unidad}"
        valor /= 1024


def sufijo(bytes_):
    """El tamaño como lo escriben los compresores: 64MiB, 256KiB, 1GiB."""
    if bytes_ >= GiB and bytes_ % GiB == 0:
        return f"{bytes_ // GiB}GiB"
    if bytes_ >= MiB and bytes_ % MiB == 0:
        return f"{bytes_ // MiB}MiB"
    return f"{bytes_ // KiB}KiB"


def sufijo_corto(bytes_):
    """El mismo tamaño en la notación de 7-Zip y rar: 64m, 256k, 1g."""
    if bytes_ >= GiB and bytes_ % GiB == 0:
        return f"{bytes_ // GiB}g"
    if bytes_ >= MiB and bytes_ % MiB == 0:
        return f"{bytes_ // MiB}m"
    return f"{bytes_ // KiB}k"


def potencias(minimo, maximo):
    """Las potencias de dos entre los dos tamaños, ambos incluidos."""
    valores = []
    valor = minimo
    while valor <= maximo:
        valores.append(valor)
        valor *= 2
    return valores


# --- Medición del avance --------------------------------------------------

# De dónde sale el porcentaje. Ningún motor los da todos, así que cada
# formato declara cuál le sirve.
PORCENTAJE = "porcentaje"   # la propia herramienta lo imprime (7-Zip, rar)
BYTES = "bytes"             # bytes procesados contra un total conocido
ENTRADAS = "entradas"       # archivos procesados contra un total conocido

# Palabra con la que tar marca sus puntos de control. La elegimos nosotros
# para que el mensaje no dependa del idioma del servidor.
MARCA_TAR = "avance"

PATRON_PORCENTAJE = r"(\d{1,3})\s*%"
PATRON_TAR = MARCA_TAR + r"\D*(\d+)"
PATRON_DD = r"(\d+)\s+bytes"
# zip y unzip nombran cada entrada sangrada: "  adding: x" / "  inflating: x".
# La sangría es lo que distingue una entrada del encabezado "Archive:  x",
# que si no se contaría como un archivo más.
PATRON_ENTRADA = r"^\s+\S+:\s+\S"

# Palabras con las que las herramientas avisan de un problema, en inglés y en
# español. Una línea que no lleve ninguna es trabajo normal (un nombre de
# archivo, un porcentaje), aunque venga con el prefijo del programa.
PALABRAS_PROBLEMA = (
    "error", "cannot", "can't", "unable", "failed", "failure",
    "denied", "not permitted", "no such file", "removed before",
    "changed as we read", "ignored", "skipping", "warning",
    "no se puede", "no se pudo", "imposible", "falló", "fallo",
    "denegado", "no permitido", "no existe", "eliminado antes",
    "cambió", "ignorado", "omitiendo", "aviso", "advertencia",
)

# Los mensajes vienen precedidos por el nombre del programa ("tar: ...",
# "gzip: ...", "ERROR: ..."), pero eso solo no alcanza: los puntos de control
# de tar y el encabezado de unzip tienen la misma forma.
PATRON_DIAGNOSTICO = r"^\s*[\w.+-]{1,24}:\s|^\s*ERROR"


def parece_problema(linea):
    """True si la línea es un aviso o un error de la herramienta."""
    minusculas = linea.lower()
    return any(palabra in minusculas for palabra in PALABRAS_PROBLEMA)


# Cada cuántos registros informa tar. Un registro son 10 KiB, así que el
# avance llega cada 5 MiB: suficiente para que la barra se mueva sin llenar
# la conexión de mensajes en un archivo de cientos de gigabytes.
REGISTROS_CHECKPOINT = 500


@dataclass
class Medicion:
    """Cómo seguir el avance de una operación."""

    tipo: str
    patron: str
    comando_total: str = ""    # comando remoto que imprime el total
    unidad: str = ""           # cómo se cuenta lo hecho, para el texto


def comando_tamano(base, nombres):
    """Bytes que ocupa lo que se va a comprimir."""
    citados = " ".join(shlex.quote(n) for n in nombres)
    return (f"cd {shlex.quote(base)} && du -sb -- {citados} 2>/dev/null | "
            "awk '{s+=$1} END {print s+0}'")


def comando_tamano_archivo(ruta):
    citada = shlex.quote(ruta)
    return f"stat -c %s -- {citada} 2>/dev/null || wc -c < {citada}"


def comando_contar(base, nombres):
    """Cuántas entradas hay, para los motores que solo nombran archivos."""
    citados = " ".join(shlex.quote("./" + n) for n in nombres)
    return f"cd {shlex.quote(base)} && find {citados} 2>/dev/null | wc -l"


def comando_contar_zip(ruta):
    # -Z -1 lee solo el índice del zip: no descomprime nada.
    return f"unzip -Z -1 {shlex.quote(ruta)} 2>/dev/null | wc -l"


# --- Parámetros -----------------------------------------------------------

@dataclass
class Parametro:
    """Un control que la página tiene que ofrecer para este motor."""

    clave: str
    etiqueta: str
    tipo: str
    opciones: list = field(default_factory=list)   # [(etiqueta, valor)]
    predeterminado: object = None
    minimo: int = 1
    maximo: int = 1
    ayuda: str = ""


def parametro_nivel(minimo, maximo, predeterminado, notas=None):
    """Lista de niveles con su descripción, de la mínima a la máxima."""
    notas = notas or {}
    opciones = []
    for nivel in range(minimo, maximo + 1):
        partes = [str(nivel)]
        if nivel in notas:
            partes.append(notas[nivel])
        elif nivel == minimo:
            partes.append("la más rápida")
        elif nivel == maximo:
            partes.append("la más alta")
        if nivel == predeterminado:
            partes.append("predeterminado")
        etiqueta = partes[0] if len(partes) == 1 \
            else f"{partes[0]} - {', '.join(partes[1:])}"
        opciones.append((etiqueta, nivel))

    return Parametro("nivel", "Nivel de compresión:", ELECCION,
                     opciones, predeterminado)


def parametro_hilos(entorno, etiqueta="Hilos de vCPU:"):
    return Parametro(
        "hilos", etiqueta, ENTERO, predeterminado=entorno.cpus,
        minimo=1, maximo=max(1, entorno.cpus),
        ayuda=f"El servidor tiene {entorno.cpus} vCPU disponibles.")


def parametro_diccionario(minimo, maximo, etiqueta="Diccionario:",
                          ayuda="Un diccionario más grande comprime mejor y "
                                "consume más memoria, al comprimir y al "
                                "descomprimir."):
    opciones = [("El del nivel de compresión elegido", None)]
    opciones += [(tamano_legible(v), v) for v in potencias(minimo, maximo)]
    return Parametro("diccionario", etiqueta, ELECCION, opciones, None,
                     ayuda=ayuda)


def parametro_volumen():
    return Parametro(
        "volumen", "Dividir en volúmenes de:", TEXTO, predeterminado="",
        ayuda="Vacío para un solo archivo. Admite 100m, 4g o 700k.")


def parametro_solido():
    return Parametro(
        "solido", "Bloque sólido (comprime el conjunto como uno solo)",
        CASILLA, predeterminado=True,
        ayuda="Comprime más, pero para sacar un archivo suelto hay que leer "
              "todo el bloque.")


def valor(valores, clave, respaldo=None):
    dato = valores.get(clave, respaldo)
    return respaldo if dato is None else dato


# --- Compresores que usa tar ---------------------------------------------

class Compresor:
    """Un compresor de flujo: lo que tar enchufa con -I.

    `binarios` va en orden de preferencia: primero los paralelos, que
    producen exactamente el mismo formato y aprovechan las vCPU.
    """

    clave = ""
    nombre = ""
    extension = ""
    binarios = ()
    hilos_por_binario = {}      # binario -> bandera de hilos, p. ej. "-p"
    nivel_min = 1
    nivel_max = 9
    nivel_pred = 6
    notas_nivel = None

    def binario(self, entorno):
        return entorno.alguna(*self.binarios)

    def disponible(self, entorno):
        return self.binario(entorno) is not None

    def etiqueta(self, entorno):
        binario = self.binario(entorno)
        if binario and binario != self.binarios[-1]:
            return f"{self.nombre} ({binario}, multihilo)"
        return self.nombre

    # --- Parámetros -------------------------------------------------------

    def parametros(self, entorno):
        lista = [parametro_nivel(self.nivel_min, self.nivel_max,
                                 self.nivel_pred, self.notas_nivel)]
        if self.bandera_hilos(entorno):
            lista.append(parametro_hilos(entorno))
        return lista

    def parametros_extraer(self, entorno):
        return []

    def bandera_hilos(self, entorno):
        return self.hilos_por_binario.get(self.binario(entorno))

    # --- Comando ----------------------------------------------------------

    def opciones(self, valores, entorno):
        opciones = [f"-{valor(valores, 'nivel', self.nivel_pred)}"]
        bandera = self.bandera_hilos(entorno)
        hilos = valor(valores, "hilos", 1)
        if bandera and hilos:
            opciones.append(f"{bandera}{hilos}")
        return opciones

    def opciones_extraer(self, valores, entorno):
        bandera = self.bandera_hilos(entorno)
        hilos = valor(valores, "hilos", 1)
        return [f"{bandera}{hilos}"] if bandera and hilos else []

    def filtro(self, valores, entorno):
        """Lo que va en `tar -I`: el binario con sus opciones."""
        return " ".join([self.binario(entorno)]
                        + [o for o in self.opciones(valores, entorno) if o])

    def filtro_extraer(self, valores, entorno):
        return " ".join([self.binario(entorno)]
                        + [o for o in self.opciones_extraer(valores, entorno) if o])

    def comando_suelto(self, valores, entorno, origen, destino,
                       por_tuberia=False):
        """Descomprimir un archivo que no es un tar, sino un solo archivo.

        `por_tuberia` deja que el contenido entre por la entrada estándar, que
        es como se lo pasa `dd` cuando hay que medir el avance.
        """
        partes = [self.binario(entorno), "-d", "-c"]
        partes += [o for o in self.opciones_extraer(valores, entorno) if o]
        if not por_tuberia:
            partes += ["--", shlex.quote(origen)]
        return " ".join(partes) + f" > {shlex.quote(destino)}"

    def memoria_estimada(self, valores, entorno):
        """Memoria aproximada que va a usar la compresión, en bytes."""
        return 0


class SinCompresion(Compresor):
    clave = "tar"
    nombre = "Sin compresión"
    extension = ""

    def binario(self, entorno):
        return "tar" if entorno.tiene("tar") else None

    def etiqueta(self, entorno):
        return self.nombre

    def parametros(self, entorno):
        return []

    def filtro(self, valores, entorno):
        return ""

    def filtro_extraer(self, valores, entorno):
        return ""


class Gzip(Compresor):
    clave = "gzip"
    nombre = "gzip"
    extension = ".gz"
    binarios = ("pigz", "gzip")
    hilos_por_binario = {"pigz": "-p"}
    nivel_pred = 6

    def parametros(self, entorno):
        lista = super().parametros(entorno)
        if self.binario(entorno) == "pigz":
            # pigz agrega el nivel 11, que usa zopfli: comprime algo más y
            # tarda muchísimo, así que no se ofrece dentro del rango normal.
            lista[0].opciones.append(("11 - zopfli, extremadamente lento", 11))
        lista.append(Parametro(
            "rsyncable", "Compatible con rsync (--rsyncable)", CASILLA, [],
            False, ayuda="Comprime un poco menos, pero al cambiar una parte "
                         "del contenido rsync solo transfiere esa parte."))
        return lista

    def opciones(self, valores, entorno):
        opciones = super().opciones(valores, entorno)
        if valores.get("rsyncable"):
            opciones.append("--rsyncable")
        return opciones


class Bzip2(Compresor):
    clave = "bzip2"
    nombre = "bzip2"
    extension = ".bz2"
    binarios = ("pbzip2", "lbzip2", "bzip2")
    hilos_por_binario = {"pbzip2": "-p", "lbzip2": "-n"}
    nivel_pred = 9
    notas_nivel = {1: "bloques de 100 kB, la más rápida",
                   9: "bloques de 900 kB, la más alta"}

    def memoria_estimada(self, valores, entorno):
        # bzip2 necesita unas 7,6 veces el tamaño de bloque por hilo.
        bloque = valor(valores, "nivel", 9) * 100000
        return int(bloque * 7.6 * max(1, valor(valores, "hilos", 1)))


class Xz(Compresor):
    clave = "xz"
    nombre = "xz (LZMA2)"
    extension = ".xz"
    binarios = ("xz",)
    nivel_min = 0
    nivel_max = 9
    nivel_pred = 6

    # Diccionario que usa cada preajuste, para estimar la memoria cuando el
    # usuario no elige uno a mano.
    DICCIONARIO_PRESET = {0: 256 * KiB, 1: MiB, 2: 2 * MiB, 3: 4 * MiB,
                          4: 4 * MiB, 5: 8 * MiB, 6: 8 * MiB, 7: 16 * MiB,
                          8: 32 * MiB, 9: 64 * MiB}

    def bandera_hilos(self, entorno):
        return "--threads=" if entorno.xz_mt else None

    def parametros(self, entorno):
        lista = super().parametros(entorno)
        lista.append(Parametro(
            "extremo", "Compresión extrema (-e)", CASILLA, [], False,
            ayuda="Aprieta más sin cambiar el diccionario. Tarda bastante "
                  "más y no siempre mejora."))
        lista.append(parametro_diccionario(64 * KiB, 512 * MiB))
        lista.append(Parametro(
            "memoria", "Límite de memoria:", ELECCION,
            [("Sin límite", None)] + [(tamano_legible(v), v)
                                      for v in self._limites(entorno)],
            None, ayuda="Si la compresión necesitara más, xz baja los "
                        "parámetros en vez de fallar."))
        return lista

    def parametros_extraer(self, entorno):
        return [Parametro(
            "memoria", "Límite de memoria:", ELECCION,
            [("Sin límite", None)] + [(tamano_legible(v), v)
                                      for v in self._limites(entorno)],
            None)]

    @staticmethod
    def _limites(entorno):
        tope = entorno.memoria_total or 4 * GiB
        return [v for v in potencias(64 * MiB, 64 * GiB) if v <= tope]

    def opciones(self, valores, entorno):
        nivel = valor(valores, "nivel", self.nivel_pred)
        extremo = "e" if valores.get("extremo") else ""
        diccionario = valores.get("diccionario")

        # El diccionario a medida reemplaza al preajuste: `-9 --lzma2=dict=…`
        # deja el filtro con el preajuste 6, no con el 9. Hay que darle los
        # dos datos a --lzma2 en la misma opción.
        if diccionario:
            opciones = [f"--lzma2=preset={nivel}{extremo},dict={sufijo(diccionario)}"]
        else:
            opciones = [f"-{nivel}{extremo}"]

        if entorno.xz_mt:
            opciones.append(f"--threads={valor(valores, 'hilos', 1)}")
        limite = valores.get("memoria")
        if limite:
            opciones.append(f"--memlimit-compress={sufijo(limite)}")
        return opciones

    def opciones_extraer(self, valores, entorno):
        opciones = []
        if entorno.xz_mt:
            opciones.append(f"--threads={valor(valores, 'hilos', 1)}")
        limite = valores.get("memoria")
        if limite:
            opciones.append(f"--memlimit-decompress={sufijo(limite)}")
        return opciones

    def memoria_estimada(self, valores, entorno):
        diccionario = valores.get("diccionario") or self.DICCIONARIO_PRESET.get(
            valor(valores, "nivel", self.nivel_pred), 8 * MiB)
        # xz documenta algo más de 10 veces el diccionario por hilo.
        return int(diccionario * 10.5 * max(1, valor(valores, "hilos", 1)))


class Zstd(Compresor):
    clave = "zstd"
    nombre = "zstd"
    extension = ".zst"
    binarios = ("zstd",)
    nivel_min = 1
    nivel_max = 22
    nivel_pred = 3
    notas_nivel = {19: "la más alta sin --ultra",
                   20: "ultra", 21: "ultra", 22: "ultra, la más alta"}

    def bandera_hilos(self, entorno):
        return "-T" if entorno.zstd_mt else None

    def parametros(self, entorno):
        lista = super().parametros(entorno)
        lista.append(parametro_diccionario(
            4 * MiB, 2 * GiB, "Ventana (--long):",
            "Cuánto contenido anterior mira zstd para encontrar repeticiones. "
            "Para descomprimir hace falta la misma memoria."))
        lista.append(Parametro(
            "adaptativo", "Ajustar el nivel al vuelo (--adapt)", CASILLA, [],
            False, ayuda="Baja el nivel si el disco o la red no dan abasto."))
        return lista

    def parametros_extraer(self, entorno):
        lista = []
        if entorno.zstd_mt:
            lista.append(parametro_hilos(entorno))
        lista.append(Parametro(
            "memoria", "Límite de memoria:", ELECCION,
            [("Sin límite", None)] + [(tamano_legible(v), v)
                                      for v in potencias(64 * MiB, 2 * GiB)],
            None, ayuda="Un archivo creado con ventana grande necesita esa "
                        "misma memoria para abrirse."))
        return lista

    def opciones(self, valores, entorno):
        nivel = valor(valores, "nivel", self.nivel_pred)
        opciones = [f"-{nivel}"]
        if nivel > 19:
            # Sin --ultra, zstd rechaza los niveles 20 a 22.
            opciones.insert(0, "--ultra")
        if entorno.zstd_mt:
            opciones.append(f"-T{valor(valores, 'hilos', 1)}")
        ventana = valores.get("diccionario")
        if ventana:
            opciones.append(f"--long={ventana.bit_length() - 1}")
        if valores.get("adaptativo"):
            opciones.append("--adapt")
        return opciones

    def opciones_extraer(self, valores, entorno):
        opciones = []
        if entorno.zstd_mt:
            opciones.append(f"-T{valor(valores, 'hilos', 1)}")
        limite = valores.get("memoria")
        if limite:
            opciones.append(f"--memory={sufijo_corto(limite)}")
        return opciones

    def memoria_estimada(self, valores, entorno):
        ventana = valores.get("diccionario")
        if not ventana:
            nivel = valor(valores, "nivel", self.nivel_pred)
            ventana = min(2 ** min(27, 17 + nivel // 2), 128 * MiB)
        return int(ventana * 4.5 * max(1, valor(valores, "hilos", 1)))


class Lz4(Compresor):
    clave = "lz4"
    nombre = "lz4"
    extension = ".lz4"
    binarios = ("lz4",)
    nivel_min = 1
    nivel_max = 12
    nivel_pred = 1
    notas_nivel = {9: "a partir de aquí usa el modo de alta compresión",
                   12: "la más alta"}

    def parametros(self, entorno):
        lista = super().parametros(entorno)
        lista.append(Parametro(
            "bloque", "Tamaño de bloque:", ELECCION,
            [("Predeterminado", None), ("64 KiB (-B4)", 4),
             ("256 KiB (-B5)", 5), ("1 MiB (-B6)", 6), ("4 MiB (-B7)", 7)],
            None))
        lista.append(Parametro(
            "descompresion", "Favorecer la velocidad al descomprimir",
            CASILLA, [], False))
        return lista

    def opciones(self, valores, entorno):
        opciones = super().opciones(valores, entorno)
        bloque = valores.get("bloque")
        if bloque:
            opciones.append(f"-B{bloque}")
        if valores.get("descompresion"):
            opciones.append("--favor-decSpeed")
        return opciones


class Lzop(Compresor):
    clave = "lzop"
    nombre = "lzop"
    extension = ".lzo"
    binarios = ("lzop",)
    nivel_pred = 3


class Lzip(Compresor):
    clave = "lzip"
    nombre = "lzip"
    extension = ".lz"
    binarios = ("plzip", "lzip")
    hilos_por_binario = {"plzip": "-n"}
    nivel_min = 0
    nivel_max = 9
    nivel_pred = 6


class Brotli(Compresor):
    clave = "brotli"
    nombre = "brotli"
    extension = ".br"
    binarios = ("brotli",)
    nivel_min = 0
    nivel_max = 11
    nivel_pred = 11

    def parametros(self, entorno):
        lista = super().parametros(entorno)
        lista[0].etiqueta = "Calidad:"
        lista.append(Parametro(
            "ventana", "Ventana:", ELECCION,
            [("Predeterminada (4 MiB)", None)]
            + [(tamano_legible(2 ** n), n) for n in range(16, 31)],
            None, ayuda="Por encima de 16 MiB usa --large_window, que solo "
                        "entienden las versiones nuevas de brotli."))
        return lista

    def opciones(self, valores, entorno):
        nivel = valor(valores, "nivel", self.nivel_pred)
        opciones = [f"-q{nivel}"]
        ventana = valores.get("ventana")
        if ventana:
            opciones.append(f"--large_window={ventana}" if ventana > 24
                            else f"--lgwin={ventana}")
        return opciones


COMPRESORES = [SinCompresion(), Gzip(), Bzip2(), Xz(), Zstd(), Lz4(), Lzop(),
               Lzip(), Brotli()]


# --- Formatos -------------------------------------------------------------

class Formato:
    """Un formato de archivo comprimido: qué parámetros tiene y qué comando."""

    clave = ""
    extensiones = ()          # la primera es la que se propone al guardar
    soporta_cifrado = False
    soporta_volumenes = False

    # Código de salida con el que la herramienta dice "terminé, pero no todo
    # salió como esperaba". En tar es el de los archivos que cambiaron
    # mientras se los leía; en 7-Zip y rar, el de los que quedaron afuera. El
    # archivo quedó hecho y sirve, así que no es un fracaso.
    CODIGOS_AVISO = (1,)

    def etiqueta(self, entorno):
        return f"{self.clave} ({self.extensiones[0]})"

    def disponible(self, entorno):
        return False

    def disponible_extraer(self, entorno):
        return self.disponible(entorno)

    def extension(self, entorno):
        return self.extensiones[0]

    def parametros(self, entorno):
        return []

    def parametros_extraer(self, entorno):
        return []

    def memoria_estimada(self, valores, entorno):
        return 0

    # --- Avance -----------------------------------------------------------

    def medicion(self, entorno, base, nombres, clave=None):
        """Cómo seguir el avance, o None si este motor no deja medirlo."""
        return None

    def medicion_extraer(self, entorno, archivo, clave=None):
        return None

    @staticmethod
    def lectura_medida(entorno, archivo):
        """`dd` delante del comando para contar lo que se lleva leído.

        Devuelve el trozo de tubería y el argumento con el que la herramienta
        recibe el archivo: por la entrada estándar si se puede medir, y
        directamente si el servidor tiene un dd sin `status=progress`.
        """
        if not entorno.dd_progreso:
            return "", shlex.quote(archivo)
        return (f"dd if={shlex.quote(archivo)} bs=1M status=progress | ", "-")

    @staticmethod
    def medicion_lectura(entorno, archivo):
        """El avance de `lectura_medida`: lo que dd lleva leído del archivo."""
        if not entorno.dd_progreso:
            return None
        return Medicion(BYTES, PATRON_DD, comando_tamano_archivo(archivo),
                        "bytes")

    @staticmethod
    def parametros_compresor_extraer(compresor, entorno, sobrescribir,
                                     predeterminado):
        """Los del compresor para descomprimir, con hilos y sobrescribir."""
        lista = list(compresor.parametros_extraer(entorno))
        if compresor.bandera_hilos(entorno) and \
                not any(p.clave == "hilos" for p in lista):
            lista.insert(0, parametro_hilos(entorno))
        lista.append(Parametro("sobrescribir", sobrescribir, CASILLA, [],
                               predeterminado))
        return lista

    def validar(self, valores, clave):
        """Texto del error, o None si los parámetros sirven."""
        volumen = (valores.get("volumen") or "").strip()
        if volumen and not VOLUMEN_RE.match(volumen):
            return ("El tamaño de volumen no es válido. Escriba un número con "
                    "k, m o g al final, por ejemplo 100m.")
        if valores.get("cifrar") and not clave:
            return "Escriba la contraseña con la que se va a cifrar el archivo."
        return None

    # --- Comandos ---------------------------------------------------------

    def comando(self, entorno, base, nombres, destino, valores, clave=None):
        raise NotImplementedError

    def comando_extraer(self, entorno, archivo, destino, valores, clave=None):
        raise NotImplementedError

    @staticmethod
    def en_carpeta(base, resto):
        """Todo corre dentro de la carpeta de origen, así el archivo queda
        con rutas relativas y no con el árbol entero desde la raíz."""
        return f"cd {shlex.quote(base)} && {resto}"

    @staticmethod
    def preparar_destino(destino):
        return f"mkdir -p {shlex.quote(destino)} && cd {shlex.quote(destino)}"


class FormatoTar(Formato):
    """tar con un compresor de flujo enchufado, o sin ninguno."""

    soporta_volumenes = False

    def __init__(self, compresor):
        self.compresor = compresor
        self.clave = "tar" if isinstance(compresor, SinCompresion) \
            else f"tar + {compresor.nombre}"
        self.extensiones = self._extensiones(compresor)

    @staticmethod
    def _extensiones(compresor):
        principal = ".tar" + compresor.extension
        cortas = {".tar.gz": (".tgz",), ".tar.bz2": (".tbz2", ".tbz"),
                  ".tar.xz": (".txz",), ".tar.lzo": (".tzo",),
                  ".tar.lz": (".tlz",), ".tar.zst": (".tzst",)}
        return (principal,) + cortas.get(principal, ())

    def etiqueta(self, entorno):
        if isinstance(self.compresor, SinCompresion):
            return "tar sin comprimir (.tar)"
        return (f"tar + {self.compresor.etiqueta(entorno)} "
                f"({self.extensiones[0]})")

    def disponible(self, entorno):
        return entorno.tiene("tar") and self.compresor.disponible(entorno)

    def parametros(self, entorno):
        return list(self.compresor.parametros(entorno)) + [Parametro(
            "seguir_errores",
            "Seguir aunque algún archivo no se pueda leer", CASILLA, [],
            False,
            ayuda="Sin esto, un archivo sin permiso de lectura corta la "
                  "compresión. Con esto queda afuera y el resto se comprime "
                  "igual.")]

    def parametros_extraer(self, entorno):
        return self.parametros_compresor_extraer(
            self.compresor, entorno,
            "Sobrescribir los archivos que ya existan", True)

    def memoria_estimada(self, valores, entorno):
        return self.compresor.memoria_estimada(valores, entorno)

    def medicion(self, entorno, base, nombres, clave=None):
        return Medicion(BYTES, PATRON_TAR, comando_tamano(base, nombres),
                        "bytes")

    def medicion_extraer(self, entorno, archivo, clave=None):
        # Del contenido no se sabe el tamaño (está comprimido), pero del
        # archivo sí: lo que se mide es cuánto se lleva leído de él.
        return self.medicion_lectura(entorno, archivo)

    def comando(self, entorno, base, nombres, destino, valores, clave=None):
        partes = ["tar", "--create", "--verbose"] + self.puntos_de_control()
        if valores.get("seguir_errores"):
            partes.append("--ignore-failed-read")
        filtro = self.compresor.filtro(valores, entorno)
        if filtro:
            partes += ["--use-compress-program", shlex.quote(filtro)]
        partes += ["--file", shlex.quote(destino), "--"]
        partes += [shlex.quote(n) for n in nombres]
        return self.en_carpeta(base, " ".join(partes))

    def comando_extraer(self, entorno, archivo, destino, valores, clave=None):
        partes = ["tar", "--extract", "--verbose"]
        filtro = self.compresor.filtro_extraer(valores, entorno)
        if filtro:
            partes += ["--use-compress-program", shlex.quote(filtro)]
        if not valores.get("sobrescribir", True):
            partes.append("--keep-old-files")

        lectura, entrada = self.lectura_medida(entorno, archivo)
        partes += ["--file", entrada]
        return (f"{self.preparar_destino(destino)} && {lectura}"
                + " ".join(partes))

    @staticmethod
    def puntos_de_control():
        """Lo que hace que tar cuente cuánto lleva hecho.

        tar no informa avance por sí solo. Con un punto de control cada tantos
        registros imprime los bytes procesados, y la palabra que los precede
        la elegimos nosotros para no depender del idioma del servidor.
        """
        return [f"--checkpoint={REGISTROS_CHECKPOINT}",
                shlex.quote("--checkpoint-action=echo=" + MARCA_TAR
                            + " %{r}T")]


class FormatoFlujo(Formato):
    """Un archivo suelto comprimido (.gz, .xz, .zst): solo se descomprime.

    Comprimir uno de estos desde el panel no tendría sentido (no guarda
    nombres ni permisos, y solo admite un archivo), pero el servidor está
    lleno de registros y volcados así, y hay que poder abrirlos.
    """

    def __init__(self, compresor):
        self.compresor = compresor
        self.clave = compresor.nombre
        self.extensiones = (compresor.extension,)

    def etiqueta(self, entorno):
        return f"{self.compresor.etiqueta(entorno)} ({self.extensiones[0]})"

    def disponible(self, entorno):
        return False        # no se ofrece para comprimir

    def disponible_extraer(self, entorno):
        return self.compresor.disponible(entorno)

    def parametros_extraer(self, entorno):
        return self.parametros_compresor_extraer(
            self.compresor, entorno, "Sobrescribir el archivo si ya existe",
            False)

    def medicion_extraer(self, entorno, archivo, clave=None):
        return self.medicion_lectura(entorno, archivo)

    def comando_extraer(self, entorno, archivo, destino, valores, clave=None):
        nombre = posixpath.basename(archivo)
        for extension in self.extensiones:
            if nombre.lower().endswith(extension):
                nombre = nombre[:-len(extension)]
                break
        else:
            nombre += ".sin_comprimir"

        salida = posixpath.join(destino, nombre)
        lectura, _ = self.lectura_medida(entorno, archivo)
        descomprimir = lectura + self.compresor.comando_suelto(
            valores, entorno, archivo, salida, por_tuberia=bool(lectura))
        if not valores.get("sobrescribir"):
            # noclobber hace que la redirección falle en vez de pisar lo que
            # haya. Va dentro de las llaves para que solo afecte a esto.
            descomprimir = f"{{ set -C; {descomprimir}; }}"
        return f"mkdir -p {shlex.quote(destino)} && {descomprimir}"


class Formato7z(Formato):
    clave = "7z"
    extensiones = (".7z",)
    soporta_cifrado = True
    soporta_volumenes = True

    METODOS = [("LZMA2 (predeterminado)", "LZMA2"), ("LZMA", "LZMA"),
               ("PPMd (texto)", "PPMd"), ("BZip2", "BZip2"),
               ("Deflate (compatible con zip)", "Deflate")]

    NIVELES = [(0, "sin comprimir, solo empaqueta"), (1, "la más rápida"),
               (3, "rápida"), (5, "normal, predeterminado"), (7, "máxima"),
               (9, "ultra, la más alta")]

    # 7-Zip muestra un consumo de alrededor de once veces el diccionario por
    # hilo con LZMA2; es la cuenta que conviene mirar antes de subirlo.
    FACTOR_MEMORIA = 11

    def binario(self, entorno):
        return entorno.alguna("7zz", "7z", "7za")

    def disponible(self, entorno):
        return self.binario(entorno) is not None

    def etiqueta(self, entorno):
        return f"7-Zip ({self.extensiones[0]})"

    def tipo(self):
        return "7z"

    def parametros(self, entorno):
        opciones_nivel = [(f"{n} - {texto}", n) for n, texto in self.NIVELES]
        return [
            Parametro("nivel", "Nivel de compresión:", ELECCION,
                      opciones_nivel, 5),
            Parametro("metodo", "Método:", ELECCION, list(self.METODOS),
                      "LZMA2"),
            parametro_hilos(entorno),
            parametro_diccionario(64 * KiB, GiB),
            Parametro("palabras", "Palabras (fast bytes):", ELECCION,
                      [("El del nivel elegido", None)]
                      + [(str(v), v) for v in (32, 64, 128, 273)], None,
                      ayuda="Cuánto mira el buscador de coincidencias. Más "
                            "alto comprime algo mejor y tarda más."),
            parametro_solido(),
            parametro_volumen(),
        ]

    def parametros_extraer(self, entorno):
        return [
            parametro_hilos(entorno),
            Parametro("sobrescribir", "Sobrescribir los archivos que ya "
                      "existan", CASILLA, [], True),
        ]

    def memoria_estimada(self, valores, entorno):
        diccionario = valores.get("diccionario")
        if not diccionario:
            nivel = valor(valores, "nivel", 5)
            diccionario = {0: 0, 1: MiB, 3: 4 * MiB, 5: 16 * MiB,
                           7: 32 * MiB, 9: 64 * MiB}.get(nivel, 16 * MiB)
        return int(diccionario * self.FACTOR_MEMORIA
                   * max(1, valor(valores, "hilos", 1)))

    def medicion(self, entorno, base, nombres, clave=None):
        # -bsp1 (que ya va en el comando) imprime el porcentaje en la salida.
        return Medicion(PORCENTAJE, PATRON_PORCENTAJE)

    def medicion_extraer(self, entorno, archivo, clave=None):
        return Medicion(PORCENTAJE, PATRON_PORCENTAJE)

    def opciones(self, valores, entorno, clave):
        opciones = [f"-t{self.tipo()}", f"-mx={valor(valores, 'nivel', 5)}",
                    f"-mmt={valor(valores, 'hilos', entorno.cpus)}"]

        metodo = valores.get("metodo")
        if metodo:
            opciones.append(f"-m0={metodo}")
        diccionario = valores.get("diccionario")
        if diccionario:
            opciones.append(f"-md={sufijo_corto(diccionario)}")
        palabras = valores.get("palabras")
        if palabras:
            opciones.append(f"-mfb={palabras}")
        opciones.append("-ms=on" if valores.get("solido", True) else "-ms=off")

        volumen = (valores.get("volumen") or "").strip()
        if volumen:
            opciones.append(f"-v{volumen}")

        if clave:
            opciones.append(f"-p{clave}")
            if self.tipo() == "7z":
                # Cifra también la lista de archivos: sin esto, los nombres
                # se leen sin la contraseña.
                opciones.append("-mhe=on")
            else:
                opciones.append("-mem=AES256")
        return opciones

    def comando(self, entorno, base, nombres, destino, valores, clave=None):
        partes = [self.binario(entorno), "a"]
        partes += [shlex.quote(o) for o in self.opciones(valores, entorno, clave)]
        # -bb1 nombra cada archivo y -bsp1 manda el porcentaje a la salida
        # normal: las dos cosas son las que alimentan el avance en pantalla.
        partes += ["-bb1", "-bsp1", "-y", "--", shlex.quote(destino)]
        partes += [shlex.quote(n) for n in nombres]
        return self.en_carpeta(base, " ".join(partes))

    def comando_extraer(self, entorno, archivo, destino, valores, clave=None):
        partes = [self.binario(entorno), "x",
                  f"-mmt={valor(valores, 'hilos', entorno.cpus)}",
                  "-aoa" if valores.get("sobrescribir", True) else "-aos",
                  "-bb1", "-bsp1", "-y"]
        if clave:
            partes.append(shlex.quote(f"-p{clave}"))
        partes += [f"-o{shlex.quote(destino)}", "--", shlex.quote(archivo)]
        return f"mkdir -p {shlex.quote(destino)} && " + " ".join(partes)


class FormatoZip(Formato):
    """zip, con el binario `zip` si está y con 7-Zip si no.

    El cifrado de `zip` es el clásico de PKZIP, que se rompe con un ataque
    conocido desde hace décadas; 7-Zip escribe el mismo formato con AES-256.
    Por eso, cuando hay que cifrar y 7-Zip está instalado, se usa ese.
    """

    clave = "zip"
    extensiones = (".zip",)
    soporta_cifrado = True
    soporta_volumenes = True

    def __init__(self):
        self.siete = Formato7zComoZip()

    def usa_7z(self, entorno, cifrado=False):
        if not entorno.tiene("zip"):
            return self.siete.disponible(entorno)
        return cifrado and self.siete.disponible(entorno)

    def disponible(self, entorno):
        return entorno.tiene("zip") or self.siete.disponible(entorno)

    def disponible_extraer(self, entorno):
        return entorno.tiene("unzip") or self.siete.disponible(entorno)

    def etiqueta(self, entorno):
        return "zip (.zip)"

    def parametros(self, entorno):
        if not entorno.tiene("zip"):
            return self.siete.parametros(entorno)
        return [
            parametro_nivel(0, 9, 6, {0: "sin comprimir, solo empaqueta"}),
            Parametro("metodo", "Método:", ELECCION,
                      [("Deflate (compatible con todo)", "deflate"),
                       ("Almacenar sin comprimir", "store"),
                       ("BZip2 (mejor, menos compatible)", "bzip2")],
                      "deflate"),
            parametro_volumen(),
        ]

    def parametros_extraer(self, entorno):
        if not entorno.tiene("unzip"):
            return self.siete.parametros_extraer(entorno)
        return [Parametro("sobrescribir", "Sobrescribir los archivos que ya "
                          "existan", CASILLA, [], True)]

    def medicion(self, entorno, base, nombres, clave=None):
        if self.usa_7z(entorno, bool(clave)):
            return self.siete.medicion(entorno, base, nombres, clave)
        # zip no dice cuánto lleva del total: solo nombra cada entrada, así
        # que el avance se cuenta en archivos y no en bytes.
        return Medicion(ENTRADAS, PATRON_ENTRADA, comando_contar(base, nombres),
                        "archivos")

    def medicion_extraer(self, entorno, archivo, clave=None):
        if not entorno.tiene("unzip"):
            return self.siete.medicion_extraer(entorno, archivo, clave)
        return Medicion(ENTRADAS, PATRON_ENTRADA, comando_contar_zip(archivo),
                        "archivos")

    def comando(self, entorno, base, nombres, destino, valores, clave=None):
        if self.usa_7z(entorno, bool(clave)):
            return self.siete.comando(entorno, base, nombres, destino,
                                      valores, clave)

        partes = ["zip", "--recurse-paths",
                  f"-{valor(valores, 'nivel', 6)}"]
        metodo = valores.get("metodo", "deflate")
        if metodo != "deflate":
            partes += ["-Z", metodo]
        volumen = (valores.get("volumen") or "").strip()
        if volumen:
            partes += ["-s", volumen]
        if clave:
            partes += ["-P", shlex.quote(clave)]
        partes.append(shlex.quote(destino))
        # zip no reconoce «--» para cerrar las opciones, así que los nombres
        # van con «./» delante: si no, uno que empiece con guion se leería
        # como una opción.
        partes += [shlex.quote("./" + n) for n in nombres]
        return self.en_carpeta(base, " ".join(partes))

    def comando_extraer(self, entorno, archivo, destino, valores, clave=None):
        if not entorno.tiene("unzip"):
            return self.siete.comando_extraer(entorno, archivo, destino,
                                              valores, clave)

        partes = ["unzip", "-o" if valores.get("sobrescribir", True) else "-n"]
        if clave:
            partes += ["-P", shlex.quote(clave)]
        partes += [shlex.quote(archivo), "-d", shlex.quote(destino)]
        return " ".join(partes)


class Formato7zComoZip(Formato7z):
    """7-Zip escribiendo un .zip.

    El formato zip no tiene diccionario configurable ni bloque sólido, y el
    método se elige con `-mm=` y no con `-m0=`, que es solo del formato 7z.
    """

    clave = "zip"
    extensiones = (".zip",)

    # Nombres del método, vengan de los parámetros de `zip` o de los de 7-Zip.
    METODOS_ZIP = {"deflate": "Deflate", "store": "Copy", "bzip2": "BZip2",
                   "Deflate": "Deflate", "BZip2": "BZip2", "LZMA": "LZMA",
                   "PPMd": "PPMd", "LZMA2": "Deflate"}

    def tipo(self):
        return "zip"

    def parametros(self, entorno):
        return [p for p in super().parametros(entorno)
                if p.clave not in ("diccionario", "solido", "palabras",
                                   "metodo")]

    def opciones(self, valores, entorno, clave):
        opciones = ["-tzip", f"-mx={valor(valores, 'nivel', 5)}",
                    f"-mmt={valor(valores, 'hilos', entorno.cpus)}"]

        metodo = self.METODOS_ZIP.get(valores.get("metodo"))
        if metodo:
            opciones.append(f"-mm={metodo}")
        volumen = (valores.get("volumen") or "").strip()
        if volumen:
            opciones.append(f"-v{volumen}")
        if clave:
            opciones += [f"-p{clave}", "-mem=AES256"]
        return opciones


class FormatoRar(Formato):
    clave = "rar"
    extensiones = (".rar",)
    soporta_cifrado = True
    soporta_volumenes = True

    NIVELES = [(0, "sin comprimir, solo empaqueta"), (1, "la más rápida"),
               (2, "rápida"), (3, "normal, predeterminado"), (4, "buena"),
               (5, "la más alta")]

    def disponible(self, entorno):
        return entorno.tiene("rar")

    def disponible_extraer(self, entorno):
        return entorno.alguna("unrar", "rar") is not None

    def etiqueta(self, entorno):
        if not entorno.tiene("rar"):
            return "rar (.rar, solo para descomprimir)"
        return "rar (.rar)"

    def parametros(self, entorno):
        return [
            Parametro("nivel", "Nivel de compresión:", ELECCION,
                      [(f"{n} - {texto}", n) for n, texto in self.NIVELES], 3),
            Parametro("hilos", "Hilos de vCPU:", ENTERO,
                      predeterminado=min(entorno.cpus, 32), minimo=1,
                      maximo=min(max(1, entorno.cpus), 32),
                      ayuda=f"El servidor tiene {entorno.cpus} vCPU "
                            "disponibles; rar admite hasta 32."),
            parametro_diccionario(MiB, GiB),
            parametro_solido(),
            Parametro("recuperacion", "Registro de recuperación (%):",
                      ELECCION,
                      [("Sin registro", None)]
                      + [(f"{v} %", v) for v in (1, 3, 5, 10)], None,
                      ayuda="Ocupa ese porcentaje de más y permite reparar el "
                            "archivo si se daña."),
            parametro_volumen(),
        ]

    def parametros_extraer(self, entorno):
        return [Parametro("sobrescribir", "Sobrescribir los archivos que ya "
                          "existan", CASILLA, [], True)]

    def memoria_estimada(self, valores, entorno):
        diccionario = valores.get("diccionario") or 32 * MiB
        return int(diccionario * 4 * max(1, valor(valores, "hilos", 1)))

    def medicion(self, entorno, base, nombres, clave=None):
        return Medicion(PORCENTAJE, PATRON_PORCENTAJE)

    def medicion_extraer(self, entorno, archivo, clave=None):
        return Medicion(PORCENTAJE, PATRON_PORCENTAJE)

    def comando(self, entorno, base, nombres, destino, valores, clave=None):
        partes = ["rar", "a", f"-m{valor(valores, 'nivel', 3)}",
                  f"-mt{valor(valores, 'hilos', 1)}"]
        diccionario = valores.get("diccionario")
        if diccionario:
            partes.append(f"-md{sufijo_corto(diccionario)}")
        partes.append("-s" if valores.get("solido", True) else "-s-")
        recuperacion = valores.get("recuperacion")
        if recuperacion:
            partes.append(f"-rr{recuperacion}p")
        volumen = (valores.get("volumen") or "").strip()
        if volumen:
            partes.append(f"-v{volumen}")
        if clave:
            # -hp cifra también los nombres de los archivos.
            partes.append(shlex.quote(f"-hp{clave}"))
        partes += ["-y", "--", shlex.quote(destino)]
        partes += [shlex.quote(n) for n in nombres]
        return self.en_carpeta(base, " ".join(partes))

    def comando_extraer(self, entorno, archivo, destino, valores, clave=None):
        binario = entorno.alguna("unrar", "rar")
        partes = [binario, "x",
                  "-o+" if valores.get("sobrescribir", True) else "-o-", "-y"]
        # Sin contraseña hay que decírselo igual: si el archivo está cifrado,
        # rar se queda esperando que alguien la escriba y no hay terminal.
        partes.append(shlex.quote(f"-p{clave}") if clave else "-p-")
        partes += ["--", shlex.quote(archivo),
                   shlex.quote(destino.rstrip("/") + "/")]
        return f"mkdir -p {shlex.quote(destino)} && " + " ".join(partes)


# --- Catálogo -------------------------------------------------------------

def _catalogo():
    formatos = [FormatoTar(c) for c in COMPRESORES]
    formatos += [FormatoFlujo(c) for c in COMPRESORES
                 if not isinstance(c, SinCompresion)]
    formatos += [Formato7z(), FormatoZip(), FormatoRar()]
    return formatos


CATALOGO = _catalogo()


def formatos_comprimir(entorno):
    return [f for f in CATALOGO if f.disponible(entorno)]


def formatos_descomprimir(entorno):
    return [f for f in CATALOGO if f.disponible_extraer(entorno)]


# Con qué formato conviene abrir la pantalla, de más a menos compatible: el
# que se propone tiene que ser uno que cualquier máquina pueda abrir, no el
# que mejor comprime.
PREFERIDOS = (".tar.gz", ".tar.zst", ".tar.xz", ".7z", ".zip", ".tar.bz2",
              ".tar")


def formato_preferido(formatos):
    for extension in PREFERIDOS:
        for formato in formatos:
            if formato.extensiones[0] == extension:
                return formato
    return formatos[0] if formatos else None


def hay_motores(entorno):
    return bool(formatos_comprimir(entorno) or formatos_descomprimir(entorno))


def reconocer(nombre, entorno=None):
    """El formato que corresponde a un nombre de archivo, o None.

    Las extensiones largas se prueban primero: `.tar.gz` antes que `.gz`, o
    todo terminaría reconocido como un archivo suelto de gzip.
    """
    minusculas = nombre.lower()
    candidatos = []
    for formato in CATALOGO:
        for extension in formato.extensiones:
            if extension and minusculas.endswith(extension):
                candidatos.append((len(extension), formato))

    candidatos.sort(key=lambda par: par[0], reverse=True)
    for _, formato in candidatos:
        if entorno is None or formato.disponible_extraer(entorno):
            return formato
    return None


# Cuando la extensión no dice nada se le pregunta al servidor: el tipo real
# del contenido y, si es un flujo comprimido, si adentro hay un tar.
MIMES = {
    "application/gzip": ".gz", "application/x-gzip": ".gz",
    "application/x-bzip2": ".bz2", "application/x-xz": ".xz",
    "application/zstd": ".zst", "application/x-zstd": ".zst",
    "application/x-lz4": ".lz4", "application/x-lzop": ".lzo",
    "application/x-lzip": ".lz", "application/x-brotli": ".br",
    "application/x-tar": ".tar", "application/zip": ".zip",
    "application/x-7z-compressed": ".7z", "application/vnd.rar": ".rar",
    "application/x-rar": ".rar", "application/x-rar-compressed": ".rar",
}


def comando_identificar(ruta):
    """Tipo real del archivo y si es un tar por dentro."""
    citada = shlex.quote(ruta)
    # `head -n 1` corta a tar apenas nombra la primera entrada: sin eso,
    # comprobar si adentro hay un tar descomprimiría el archivo entero.
    return (f"file -b --mime-type -- {citada} 2>/dev/null; "
            f"if tar -tf {citada} 2>/dev/null | head -n 1 | grep -q .; "
            f"then echo 'tar|si'; else echo 'tar|no'; fi")


def reconocer_por_tipo(salida, entorno):
    """El formato a partir de la salida de `comando_identificar`."""
    lineas = [l.strip() for l in salida.splitlines() if l.strip()]
    if not lineas:
        return None

    mime = lineas[0]
    es_tar = any(l == "tar|si" for l in lineas)
    extension = MIMES.get(mime)
    if extension is None:
        return None
    if es_tar and extension != ".tar":
        extension = ".tar" + extension

    return reconocer("archivo" + extension, entorno)


# --- Nombres y rutas ------------------------------------------------------

def carpeta_comun(rutas):
    """La carpeta desde la que se van a nombrar los elementos elegidos.

    Trabajar desde el ancestro común deja adentro del archivo rutas cortas y
    relativas. Si se comprimiera desde la raíz, un `/home/ana/docs` entraría
    como `home/ana/docs` y al extraerlo recrearía todo ese árbol.
    """
    if not rutas:
        return "/"
    carpetas = [posixpath.dirname(r.rstrip("/")) or "/" for r in rutas]
    comun = carpetas[0]
    for carpeta in carpetas[1:]:
        while comun != "/" and not (carpeta == comun
                                    or carpeta.startswith(comun + "/")):
            comun = posixpath.dirname(comun) or "/"
    return comun or "/"


def nombres_relativos(rutas, base):
    """Los elementos elegidos, nombrados desde la carpeta común."""
    nombres = []
    for ruta in rutas:
        limpia = ruta.rstrip("/")
        if base == "/":
            nombres.append(limpia.lstrip("/"))
        elif limpia.startswith(base + "/"):
            nombres.append(limpia[len(base) + 1:])
        else:
            nombres.append(posixpath.basename(limpia))
    return nombres


def nombre_propuesto(rutas, formato, entorno):
    """Nombre de archivo que se propone según lo que se eligió comprimir."""
    if not rutas:
        return "archivo" + formato.extension(entorno)
    if len(rutas) == 1:
        base = posixpath.basename(rutas[0].rstrip("/")) or "raiz"
    else:
        base = posixpath.basename(carpeta_comun(rutas).rstrip("/")) or "archivos"
    return base + formato.extension(entorno)


def carpeta_propuesta(archivo):
    """Dónde extraer: una subcarpeta con el nombre del archivo.

    Un archivo que no tiene una sola carpeta adentro desparrama su contenido
    sobre el destino, y después hay que ir a mano juntando qué era de quién.
    """
    nombre = posixpath.basename(archivo)
    for extension in sorted(
            {e for f in CATALOGO for e in f.extensiones if e},
            key=len, reverse=True):
        if nombre.lower().endswith(extension):
            nombre = nombre[:-len(extension)]
            break
    return posixpath.join(posixpath.dirname(archivo), nombre or "extraido")


def comando_existe(ruta):
    """Comprueba si algo ocupa ya esa ruta en el servidor."""
    return f"test -e {shlex.quote(ruta)} && echo existe || echo libre"
