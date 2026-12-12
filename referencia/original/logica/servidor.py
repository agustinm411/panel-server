"""Información del sistema: lo que se le pide al servidor y cómo leerlo.

Todo sale de un solo comando, con un marcador antes de cada parte, para no
hacer una ida y vuelta por dato. Las fuentes son las estándar de Linux
(`/proc`, `/etc/os-release`, `df`) y ninguna necesita root. Lo que falta
en el servidor (`lscpu` en Alpine, por ejemplo) se muestra como «No
disponible» en vez de hacer fallar el resto.
"""

from logica.discos import partes as partes_sin_recortar
from logica.listado import tamano_legible

TIMEOUT = 30

NO_DISPONIBLE = "No disponible"

# `df -P -k` en vez de `-B1`: el df de busybox no conoce -B. Con -P la fila
# de cada sistema de archivos nunca se parte en dos líneas.
COMANDO = (
    "echo '==CPUINFO=='; cat /proc/cpuinfo 2>/dev/null; "
    "echo '==NPROC=='; nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null; "
    "echo '==LSCPU=='; LC_ALL=C lscpu 2>/dev/null; "
    "echo '==OS=='; cat /etc/os-release 2>/dev/null; "
    "echo '==KERNEL=='; uname -r 2>/dev/null; "
    "echo '==ARQUITECTURA=='; uname -m 2>/dev/null; "
    "echo '==MEMINFO=='; cat /proc/meminfo 2>/dev/null; "
    "echo '==DF=='; LC_ALL=C df -P -k / 2>/dev/null; "
    "echo '==UPTIME=='; cat /proc/uptime 2>/dev/null; "
    "echo '==LOADAVG=='; cat /proc/loadavg 2>/dev/null; "
    "exit 0"
)


def aviso_contenedor(nombre):
    return (f"Está dentro del contenedor {nombre}. El procesador, la memoria, "
            "el tiempo encendido y la carga que se muestran son los del "
            "servidor anfitrión, que el contenedor comparte. El disco es el "
            "sistema de archivos raíz del contenedor.")


# --- Lectura ----------------------------------------------------------------

def partes(salida):
    """La salida del comando separada por marcador: {"CPUINFO": "...", ...}."""
    return {clave: texto.strip()
            for clave, texto in partes_sin_recortar(salida).items()}


def pares(texto, separador=":"):
    """Líneas «clave: valor» como diccionario (la primera aparición gana)."""
    datos = {}
    for linea in texto.splitlines():
        if separador not in linea:
            continue
        clave, valor = linea.split(separador, 1)
        datos.setdefault(clave.strip(), valor.strip())
    return datos


def entero(texto):
    try:
        return int(str(texto).split()[0])
    except (ValueError, IndexError):
        return None


def procesador(cpuinfo, nproc, lscpu):
    info = pares(cpuinfo)
    tabla_lscpu = pares(lscpu)
    # En x86 es «model name»; en ARM suele faltar y lo dice lscpu, o
    # cpuinfo como «Hardware» o «Processor».
    modelo = (info.get("model name") or tabla_lscpu.get("Model name")
              or info.get("Hardware") or info.get("Processor")
              or info.get("cpu model"))

    logicos = entero(nproc)
    if logicos is None:
        logicos = sum(1 for linea in cpuinfo.splitlines()
                      if linea.split(":")[0].strip() == "processor") or None

    # Físicos: los pares (zócalo, núcleo) distintos de cpuinfo; si no
    # están, lo que cuenta lscpu.
    nucleos = set()
    zocalo = None
    for linea in cpuinfo.splitlines():
        clave, _, valor = linea.partition(":")
        clave = clave.strip()
        if clave == "physical id":
            zocalo = valor.strip()
        elif clave == "core id":
            nucleos.add((zocalo, valor.strip()))
    fisicos = len(nucleos) or None
    if fisicos is None:
        por_zocalo = entero(tabla_lscpu.get("Core(s) per socket"))
        zocalos = entero(tabla_lscpu.get("Socket(s)"))
        if por_zocalo and zocalos:
            fisicos = por_zocalo * zocalos

    return {"modelo": modelo, "fisicos": fisicos, "logicos": logicos}


def sistema(os_release, kernel, arquitectura):
    datos = {}
    for linea in os_release.splitlines():
        clave, _, valor = linea.partition("=")
        datos[clave.strip()] = valor.strip().strip('"').strip("'")
    nombre = datos.get("PRETTY_NAME") or " ".join(
        v for v in (datos.get("NAME"), datos.get("VERSION")) if v)
    return {"nombre": nombre or None, "kernel": kernel or None,
            "arquitectura": arquitectura or None}


def memoria(meminfo):
    """RAM y swap en bytes (/proc/meminfo cuenta en kB)."""
    datos = {clave: valor * 1024 for clave, valor in
             ((c, entero(v)) for c, v in pares(meminfo).items())
             if valor is not None}
    total = datos.get("MemTotal")
    disponible = datos.get("MemAvailable")
    if disponible is None and total is not None:
        # Kernels anteriores a 3.14 no tienen MemAvailable.
        disponible = sum(datos.get(c, 0) for c in
                         ("MemFree", "Buffers", "Cached"))
    ram = None
    if total is not None and disponible is not None:
        ram = {"total": total, "usado": total - disponible,
               "disponible": disponible}

    swap = None
    if "SwapTotal" in datos and "SwapFree" in datos:
        swap = {"total": datos["SwapTotal"],
                "usado": datos["SwapTotal"] - datos["SwapFree"],
                "libre": datos["SwapFree"]}
    return ram, swap


def disco(df):
    """El sistema de archivos raíz, en bytes. Se lee desde el final de la
    fila: el nombre del dispositivo podría tener espacios."""
    lineas = [l for l in df.splitlines() if l.strip()]
    if len(lineas) < 2:
        return None
    campos = lineas[-1].split()
    if len(campos) < 6:
        return None
    total, usado, disponible = (entero(c) for c in campos[-5:-2])
    if None in (total, usado, disponible):
        return None
    return {"dispositivo": " ".join(campos[:-5]), "total": total * 1024,
            "usado": usado * 1024, "disponible": disponible * 1024}


def actividad(uptime, loadavg):
    try:
        segundos = int(float(uptime.split()[0]))
    except (ValueError, IndexError):
        segundos = None
    carga = loadavg.split()[:3]
    return {"segundos": segundos, "carga": carga if len(carga) == 3 else None}


def interpretar(salida):
    """Todo lo que se pudo leer, con None en lo que no."""
    p = partes(salida)
    ram, swap = memoria(p.get("MEMINFO", ""))
    return {
        "sistema": sistema(p.get("OS", ""), p.get("KERNEL", ""),
                           p.get("ARQUITECTURA", "")),
        "actividad": actividad(p.get("UPTIME", ""), p.get("LOADAVG", "")),
        "procesador": procesador(p.get("CPUINFO", ""), p.get("NPROC", ""),
                                 p.get("LSCPU", "")),
        "ram": ram,
        "swap": swap,
        "disco": disco(p.get("DF", "")),
    }


# --- Textos -----------------------------------------------------------------

def plural(cantidad, singular, varios):
    return f"{cantidad} {singular if cantidad == 1 else varios}"


def duracion(segundos):
    """«3 días, 4 horas y 12 minutos»."""
    if segundos is None:
        return NO_DISPONIBLE
    dias, resto = divmod(segundos, 86400)
    horas, resto = divmod(resto, 3600)
    minutos = resto // 60
    trozos = []
    if dias:
        trozos.append(plural(dias, "día", "días"))
    if horas:
        trozos.append(plural(horas, "hora", "horas"))
    if minutos or not trozos:
        trozos.append(plural(minutos, "minuto", "minutos"))
    if len(trozos) == 1:
        return trozos[0]
    return ", ".join(trozos[:-1]) + " y " + trozos[-1]


def con_porcentaje(parte, total):
    if not total:
        return tamano_legible(parte)
    return f"{tamano_legible(parte)} ({parte * 100 / total:.0f} %)"


def o_no_disponible(valor):
    return NO_DISPONIBLE if valor in (None, "") else str(valor)


def dato(etiqueta, valor):
    return {"etiqueta": etiqueta, "valor": o_no_disponible(valor)}


def secciones(info):
    """Lo que muestra la página: secciones con pares etiqueta y valor."""
    so = info["sistema"]
    act = info["actividad"]
    cpu = info["procesador"]
    ram = info["ram"]
    swap = info["swap"]
    raiz = info["disco"]

    carga = None
    if act["carga"]:
        carga = (", ".join(act["carga"])
                 + " (últimos 1, 5 y 15 minutos)")

    if ram:
        datos_ram = [
            dato("Total", tamano_legible(ram["total"])),
            dato("En uso", con_porcentaje(ram["usado"], ram["total"])),
            dato("Disponible", con_porcentaje(ram["disponible"],
                                              ram["total"])),
        ]
    else:
        datos_ram = [dato("Total", None), dato("En uso", None),
                     dato("Disponible", None)]

    if swap and swap["total"]:
        datos_swap = [
            dato("Total", tamano_legible(swap["total"])),
            dato("En uso", con_porcentaje(swap["usado"], swap["total"])),
            dato("Libre", con_porcentaje(swap["libre"], swap["total"])),
        ]
    elif swap:
        datos_swap = [dato("Total", "Sin memoria swap configurada")]
    else:
        datos_swap = [dato("Total", None)]

    if raiz:
        datos_disco = [
            dato("Sistema de archivos", raiz["dispositivo"]),
            dato("Tamaño total", tamano_legible(raiz["total"])),
            dato("Espacio utilizado", con_porcentaje(raiz["usado"],
                                                     raiz["total"])),
            dato("Espacio disponible", con_porcentaje(raiz["disponible"],
                                                      raiz["total"])),
        ]
    else:
        datos_disco = [dato("Tamaño total", None),
                       dato("Espacio utilizado", None),
                       dato("Espacio disponible", None)]

    return [
        {"titulo": "Sistema operativo", "datos": [
            dato("Sistema operativo", so["nombre"]),
            dato("Kernel", so["kernel"]),
            dato("Arquitectura", so["arquitectura"]),
        ]},
        {"titulo": "Actividad", "datos": [
            dato("Tiempo encendido", duracion(act["segundos"])),
            dato("Carga promedio", carga),
        ]},
        {"titulo": "Procesador", "datos": [
            dato("Modelo", cpu["modelo"]),
            dato("Núcleos físicos", cpu["fisicos"]),
            dato("Núcleos lógicos (hilos)", cpu["logicos"]),
        ]},
        {"titulo": "Memoria RAM", "datos": datos_ram},
        {"titulo": "Memoria swap", "datos": datos_swap},
        {"titulo": "Disco (raíz /)", "datos": datos_disco},
    ]
