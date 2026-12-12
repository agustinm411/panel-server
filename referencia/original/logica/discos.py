"""Administración de discos: lo que se le pide al servidor y cómo leerlo.

La lista sale de un solo comando, con un marcador antes de cada parte, como
la información del sistema:

- `lsblk -P`: discos, particiones, sistemas de archivos y dónde están
  montados. Se usa el formato de pares y no `-J` porque el JSON llegó
  recién en util-linux 2.27; la jerarquía se arma con PKNAME.
- `/sys/class/block/*/partition`: número, inicio y tamaño de cada
  partición, para saber cuánto espacio libre queda detrás.
- `df`: el uso de lo montado.
- `/etc/fstab`: qué se monta al arrancar.
- Qué herramientas hay (growpart, resize2fs, xfs_growfs…).

Las operaciones son cinco: reconocer cambios (que el kernel vuelva a leer
el tamaño de los discos después de agrandarlos en la consola de la nube),
ampliar (partición y sistema de archivos, solo hacia arriba), montar y
desmontar, con su línea de `/etc/fstab` si se pide, y formatear (un disco
o una partición que nadie usa, fuera del disco del sistema).

El navegador manda solo el dispositivo y las opciones elegidas. Todo se
vuelve a comprobar contra una lectura recién hecha antes de ejecutar, y los
comandos se arman aquí, con cada valor entre comillas.
"""

import posixpath
import re
import shlex

from logica.listado import tamano_legible

TIMEOUT = 30
TIMEOUT_RECONOCER = 60
TIMEOUT_AMPLIAR = 60 * 60

SECTOR = 512

# Menos que esto detrás de una partición no se cuenta como espacio libre:
# la alineación y la copia de la tabla GPT al final siempre dejan un poco.
UMBRAL_LIBRE = 16 * 1024 * 1024

# Sectores que la copia de la tabla GPT ocupa al final del disco. En MBR no
# existe, pero 17 KB de diferencia no cambian nada.
FINAL_GPT = 34

HERRAMIENTAS = ("growpart", "resize2fs", "e2fsck", "xfs_growfs", "btrfs",
                "fuser", "findmnt", "wipefs", "mkfs.ext4", "mkfs.xfs",
                "mkfs.btrfs", "mkfs.vfat")

# Qué paquete instalar si falta una herramienta.
PAQUETES = {
    "growpart": "cloud-guest-utils en Debian y Ubuntu, cloud-utils-growpart "
                "en RHEL, Rocky y CentOS",
    "resize2fs": "e2fsprogs",
    "e2fsck": "e2fsprogs",
    "xfs_growfs": "xfsprogs",
    "btrfs": "btrfs-progs",
    "wipefs": "util-linux",
    "mkfs.ext4": "e2fsprogs",
    "mkfs.xfs": "xfsprogs",
    "mkfs.btrfs": "btrfs-progs",
    "mkfs.vfat": "dosfstools",
}

# Con qué se formatea cada sistema: (programa, opciones fijas, opción de la
# etiqueta, largo máximo de la etiqueta). -F y -f pisan lo que haya sin
# preguntar (ya se preguntó en la página); -I deja a mkfs.vfat usar un disco
# entero, sin particiones.
FORMATOS = {
    "ext4": ("mkfs.ext4", "-F", "-L", 16),
    "xfs": ("mkfs.xfs", "-f", "-L", 12),
    "btrfs": ("mkfs.btrfs", "-f", "-L", 255),
    "vfat": ("mkfs.vfat", "-I", "-n", 11),
}

ETIQUETA_VALIDA = re.compile(r"^[A-Za-z0-9._-]+$")

# Lo que, aunque nadie lo esté usando ahora, guarda datos de otro sistema
# (un grupo de LVM, un RAID): formatearlo rompe más que ese dispositivo.
NO_FORMATEABLES = {
    "LVM2_member": "Es parte de un grupo de LVM: no se formatea desde aquí.",
    "crypto_LUKS": "Está cifrado con LUKS: no se formatea desde aquí.",
    "linux_raid_member": "Es parte de un RAID: no se formatea desde aquí.",
    "zfs_member": "Es parte de un pool de ZFS: no se formatea desde aquí.",
}

# Más chico que esto no es un disco de datos: suele ser la partición
# extendida de MBR (1 KB) o la de arranque de BIOS (1 MB).
MINIMO_FORMATEAR = 16 * 1024 * 1024

EXT = ("ext2", "ext3", "ext4")
AMPLIABLES = EXT + ("xfs", "btrfs")

# Lo que tiene un "sistema de archivos" según lsblk pero no se monta como
# carpeta.
NO_MONTABLES = {
    "swap": "Es espacio de intercambio (swap): no se monta como carpeta.",
    "LVM2_member": "Es parte de un grupo de LVM: se montan sus volúmenes, "
                   "no el disco.",
    "crypto_LUKS": "Está cifrado con LUKS: hay que abrirlo antes de montarlo.",
    "linux_raid_member": "Es parte de un RAID: se monta el RAID, no el disco.",
    "zfs_member": "Es parte de un pool de ZFS: lo monta ZFS.",
}

# Carpetas del sistema: no se monta nada encima ni se desmontan.
SISTEMA = ("/bin", "/boot", "/dev", "/etc", "/lib", "/lib32", "/lib64",
           "/libx32", "/proc", "/root", "/run", "/sbin", "/sys", "/usr")
SISTEMA_EXACTO = ("/", "/var")

# Sin espacios: en fstab irían escapados, y no vale la pena el riesgo.
PUNTO_VALIDO = re.compile(r"^/[A-Za-z0-9._@+\-/]*$")
LARGO_MAXIMO = 255

# `-e 1,7,11`: sin discos en RAM, loops (los snaps de Ubuntu llenan la
# lista) ni lectoras de CD.
COMANDO = (
    "echo '==LSBLK=='; "
    "LC_ALL=C lsblk -P -b -e 1,7,11 "
    "-o NAME,KNAME,PKNAME,TYPE,SIZE,FSTYPE,MOUNTPOINT,LABEL,UUID,RO 2>&1; "
    "echo '==PARTICIONES=='; "
    "for p in /sys/class/block/*/partition; do d=${p%/partition}; "
    "echo \"${d##*/} $(cat \"$p\") $(cat \"$d/start\") $(cat \"$d/size\")\"; "
    "done 2>/dev/null; "
    "echo '==DF=='; LC_ALL=C df -P -k 2>/dev/null; "
    "echo '==FSTAB=='; cat /etc/fstab 2>/dev/null; "
    "echo '==HERRAMIENTAS=='; "
    "for h in " + " ".join(HERRAMIENTAS) + "; do "
    "PATH=\"$PATH:/usr/sbin:/sbin\" command -v \"$h\" >/dev/null 2>&1 "
    "&& echo \"$h\"; done; "
    "exit 0"
)

# Que el kernel vuelva a preguntar el tamaño de cada disco SCSI (los de GCP
# en casi todas las máquinas), busque discos nuevos y, en las máquinas con
# NVMe (C3, N4…), vuelva a leer los namespaces. Cada línea dice lo que hizo.
RECONOCER = (
    "for f in /sys/class/block/*/device/rescan; do "
    "[ -e \"$f\" ] || continue; n=${f#/sys/class/block/}; n=${n%%/*}; "
    "echo 1 > \"$f\" 2>/dev/null && echo \"Releído el tamaño de $n\"; done; "
    "for f in /sys/class/scsi_host/host*/scan; do "
    "[ -e \"$f\" ] || continue; "
    "echo '- - -' > \"$f\" 2>/dev/null; done; "
    "echo 'Buscados discos nuevos'; "
    "for f in /sys/class/nvme/nvme*/rescan_controller; do "
    "[ -e \"$f\" ] || continue; n=${f#/sys/class/nvme/}; n=${n%%/*}; "
    "echo 1 > \"$f\" 2>/dev/null && echo \"Releído el controlador $n\"; done; "
    "if command -v udevadm >/dev/null 2>&1; then "
    "udevadm settle --timeout=15; fi; "
    "exit 0"
)


def aviso_contenedor(nombre):
    return (f"Está dentro del contenedor {nombre}. Los discos son del "
            "servidor anfitrión: salga del contenedor para administrarlos.")


# --- Lectura ----------------------------------------------------------------

def partes(salida):
    """La salida del comando separada por marcador: {"LSBLK": "...", ...}."""
    resultado = {}
    actual = None
    for linea in salida.splitlines():
        if linea.startswith("==") and linea.endswith("==") and len(linea) > 4:
            actual = linea[2:-2]
            resultado[actual] = []
        elif actual is not None:
            resultado[actual].append(linea)
    return {clave: "\n".join(lineas) for clave, lineas in resultado.items()}


PAR = re.compile(r'([A-Z:]+)="((?:[^"\\]|\\.)*)"')
ESCAPE = re.compile(rb"\\x([0-9a-fA-F]{2})")


def decodificar(valor):
    """Un valor de `lsblk -P`, que escapa lo no imprimible como \\xNN."""
    crudo = ESCAPE.sub(lambda m: bytes([int(m.group(1), 16)]),
                       valor.encode("utf-8"))
    return crudo.decode("utf-8", errors="replace")


def entero(texto, defecto=0):
    try:
        return int(str(texto).strip())
    except (TypeError, ValueError):
        return defecto


def leer_lsblk(texto):
    """Los dispositivos de `lsblk -P`, en el orden del árbol."""
    dispositivos = []
    for linea in texto.splitlines():
        campos = {clave.lower(): decodificar(valor)
                  for clave, valor in PAR.findall(linea)}
        if not campos.get("kname"):
            continue
        dispositivos.append(campos)
    return dispositivos


def leer_particiones(texto):
    """{kname: (número, inicio, tamaño)}, en sectores de 512 bytes."""
    resultado = {}
    for linea in texto.splitlines():
        trozos = linea.split()
        if len(trozos) != 4 or not all(t.isdigit() for t in trozos[1:]):
            continue
        resultado[trozos[0]] = tuple(int(t) for t in trozos[1:])
    return resultado


def leer_df(texto):
    """{punto de montaje: (total, usado, libre, porcentaje)}, en bytes."""
    resultado = {}
    for linea in texto.splitlines()[1:]:
        trozos = linea.split()
        if len(trozos) < 6:
            continue
        # El punto de montaje puede tener espacios: es todo lo que sigue.
        punto = " ".join(trozos[5:])
        total, usado, libre = (entero(t) * 1024 for t in trozos[1:4])
        resultado[punto] = (total, usado, libre, trozos[4])
    return resultado


def leer_herramientas(texto):
    return {linea.strip() for linea in texto.splitlines() if linea.strip()}


# --- /etc/fstab ---------------------------------------------------------------

def desescapar_fstab(campo):
    """fstab escapa los espacios y otros caracteres como \\040."""
    return re.sub(r"\\([0-7]{3})", lambda m: chr(int(m.group(1), 8)), campo)


def entradas_fstab(texto):
    """[(origen, punto)] de las líneas que no son comentarios."""
    entradas = []
    for linea in texto.splitlines():
        trozos = linea.split()
        if len(trozos) < 2 or trozos[0].startswith("#"):
            continue
        entradas.append((trozos[0], desescapar_fstab(trozos[1])))
    return entradas


def origenes(fila):
    """Las formas en que una línea de fstab puede nombrar al dispositivo."""
    nombres = {fila["ruta"], "/dev/" + fila["nombre"],
               "/dev/mapper/" + fila["nombre"]}
    if fila["uuid"]:
        nombres |= {"UUID=" + fila["uuid"], "/dev/disk/by-uuid/" + fila["uuid"]}
    if fila["etiqueta"]:
        nombres |= {"LABEL=" + fila["etiqueta"],
                    "/dev/disk/by-label/" + fila["etiqueta"]}
    return nombres


def en_fstab(texto, fila):
    nombres = origenes(fila)
    return any(origen in nombres or (fila["punto"] and punto == fila["punto"])
               for origen, punto in entradas_fstab(texto))


def linea_fstab(uuid, punto, fs, solo_lectura):
    # nofail: si el disco falta (se lo quitó en la consola), la máquina
    # arranca igual. Es lo que recomienda Google para los discos extra.
    opciones = "defaults,nofail" + (",ro" if solo_lectura else "")
    revisar = 2 if fs in EXT or fs == "vfat" else 0
    return f"UUID={uuid} {punto} {fs} {opciones} 0 {revisar}"


def agregar_fstab(texto, linea):
    if texto and not texto.endswith("\n"):
        texto += "\n"
    return texto + linea + "\n"


def quitar_fstab(texto, fila, punto):
    """(texto nuevo, líneas quitadas): las de ese punto de montaje o ese
    dispositivo. Los comentarios y el resto quedan como estaban."""
    nombres = origenes(fila)
    quedan, quitadas = [], []
    for linea in texto.splitlines(keepends=True):
        trozos = linea.split()
        if (len(trozos) >= 2 and not trozos[0].startswith("#")
                and (desescapar_fstab(trozos[1]) == punto
                     or trozos[0] in nombres)):
            quitadas.append(linea.rstrip("\n"))
        else:
            quedan.append(linea)
    return "".join(quedan), quitadas


# El fstab nuevo llega por la entrada. Se escribe aparte, se comprueba con
# findmnt (si el actual ya pasa la comprobación: si no, cualquier error
# viejo impediría tocarlo) y recién entonces reemplaza al actual, después de
# guardar una copia con fecha. `cat >` en vez de mover conserva dueño,
# permisos y etiqueta de SELinux.
ESCRIBIR_FSTAB = (
    "nuevo=/etc/fstab.panel-nuevo; "
    "cat > \"$nuevo\" || exit 1; "
    "if command -v findmnt >/dev/null 2>&1 "
    "&& findmnt --verify --tab-file /etc/fstab >/dev/null 2>&1; then "
    "if ! findmnt --verify --tab-file \"$nuevo\"; then "
    "rm -f \"$nuevo\"; "
    "echo 'El fstab nuevo no pasó la comprobación: no se cambió.' >&2; "
    "exit 1; fi; fi; "
    "copia=/etc/fstab.panel-$(date +%Y%m%d-%H%M%S); "
    "cp -p /etc/fstab \"$copia\" || { rm -f \"$nuevo\"; exit 1; }; "
    "cat \"$nuevo\" > /etc/fstab && rm -f \"$nuevo\" "
    "&& echo \"Copia del fstab anterior: $copia\""
)


# --- Filas ----------------------------------------------------------------------

def es_del_sistema(punto):
    punto = posixpath.normpath(punto)
    return punto in SISTEMA_EXACTO or any(
        punto == s or punto.startswith(s + "/") for s in SISTEMA)


def libre_de_particiones(dispositivos, particiones):
    """{kname: bytes libres detrás} de cada partición y de cada disco."""
    por_disco = {}
    for kname, (_, inicio, tamano) in particiones.items():
        padre = next((d["pkname"] for d in dispositivos
                      if d["kname"] == kname), "")
        por_disco.setdefault(padre, []).append((inicio, inicio + tamano, kname))

    libre = {}
    for disco in dispositivos:
        if disco["kname"] not in por_disco:
            continue
        sectores = entero(disco["size"]) // SECTOR
        tramos = sorted(por_disco[disco["kname"]])
        fin_util = max(sectores - FINAL_GPT, 0)
        for i, (_, fin, kname) in enumerate(tramos):
            siguiente = tramos[i + 1][0] if i + 1 < len(tramos) else fin_util
            libre[kname] = max(siguiente - fin, 0) * SECTOR
        libre[disco["kname"]] = max(fin_util - tramos[-1][1], 0) * SECTOR
    return {k: (v if v >= UMBRAL_LIBRE else 0) for k, v in libre.items()}


def texto_uso(uso):
    if uso is None:
        return ""
    total, usado, _, porcentaje = uso
    return f"{tamano_legible(usado)} de {tamano_legible(total)} ({porcentaje})"


def motivo_montar(fila):
    if fila["hijos"]:
        return "Tiene particiones: elija una de ellas."
    if not fila["fs"]:
        return "No tiene un sistema de archivos (está sin formatear)."
    if fila["fs"] in NO_MONTABLES:
        return NO_MONTABLES[fila["fs"]]
    if fila["punto"]:
        return f"Ya está montado en {fila['punto']}."
    return None


def motivo_desmontar(fila):
    if not fila["punto"]:
        return "No está montado."
    if fila["fs"] == "swap" or fila["punto"] == "[SWAP]":
        return "Es espacio de intercambio (swap): no se desmonta."
    if es_del_sistema(fila["punto"]):
        return (f"{fila['punto']} es parte del sistema: no se puede "
                "desmontar desde aquí.")
    return None


def motivo_ampliar(fila, tipo_padre):
    if fila["hijos"]:
        return "Tiene particiones: elija la partición que quiere ampliar."
    if not fila["fs"]:
        return "No tiene un sistema de archivos que ampliar."
    if fila["fs"] == "LVM2_member":
        return "Es parte de un grupo de LVM: LVM no se amplía desde aquí."
    if fila["fs"] not in AMPLIABLES:
        return f"Un sistema de archivos {fila['fs']} no se amplía desde aquí."
    if fila["tipo"] not in ("part", "disk"):
        return "Solo se amplían particiones y discos enteros."
    if fila["tipo"] == "part" and tipo_padre != "disk":
        return "La partición no está en un disco común."
    if fila["fs"] in ("xfs", "btrfs") and not fila["punto"]:
        return f"Un sistema {fila['fs']} solo se amplía montado: móntelo primero."
    return None


def motivo_formatear(fila, disco_del_sistema):
    """`disco_del_sistema`: el disco de la fila (o ella misma) tiene montado
    algo del sistema o swap."""
    if fila["hijos"]:
        return ("Tiene particiones u otros dispositivos encima: elija una "
                "partición que nadie use.")
    if fila["punto"] == "[SWAP]" or (fila["fs"] == "swap" and fila["punto"]):
        return "Es espacio de intercambio (swap) en uso."
    if fila["punto"]:
        return f"Está montado en {fila['punto']}: desmóntelo primero."
    if fila["tipo"] not in ("part", "disk"):
        return "Solo se formatean discos enteros y particiones."
    if fila["solo_lectura"]:
        return "Es de solo lectura."
    if fila["fs"] in NO_FORMATEABLES:
        return NO_FORMATEABLES[fila["fs"]]
    if disco_del_sistema:
        return (f"Está en el disco del sistema (/dev/{disco_del_sistema}): "
                "no se formatea desde aquí.")
    if fila["tamano"] < MINIMO_FORMATEAR:
        return "Es demasiado chico para formatearlo."
    return None


def discos_del_sistema(dispositivos):
    """{kname: disco del sistema al que pertenece, o ""}. Un disco es del
    sistema si algo suyo está montado en una carpeta del sistema o es swap."""
    padres = {d["kname"]: d.get("pkname", "") for d in dispositivos}

    def raiz(kname):
        vistos = set()
        while padres.get(kname) and kname not in vistos:
            vistos.add(kname)
            kname = padres[kname]
        return kname

    del_sistema = set()
    for d in dispositivos:
        punto = d.get("mountpoint", "")
        if punto and (punto == "[SWAP]" or es_del_sistema(punto)):
            del_sistema.add(raiz(d["kname"]))
    return {d["kname"]: (raiz(d["kname"]) if raiz(d["kname"]) in del_sistema
                         else "")
            for d in dispositivos}


def filas(salida):
    """Las filas de la tabla, con lo que se puede hacer con cada una."""
    datos = partes(salida)
    dispositivos = leer_lsblk(datos.get("LSBLK", ""))
    particiones = leer_particiones(datos.get("PARTICIONES", ""))
    uso = leer_df(datos.get("DF", ""))
    fstab = datos.get("FSTAB", "")
    libre = libre_de_particiones(dispositivos, particiones)
    sistema = discos_del_sistema(dispositivos)

    tipos = {d["kname"]: d.get("type", "") for d in dispositivos}
    padres = {d["kname"]: d.get("pkname", "") for d in dispositivos}
    hijos = {}
    for d in dispositivos:
        if d.get("pkname"):
            hijos[d["pkname"]] = hijos.get(d["pkname"], 0) + 1

    resultado = []
    vistos = set()
    for d in dispositivos:
        clave = (d["kname"], d.get("pkname", ""))
        # Un volumen sobre varios discos (RAID, LVM) sale una vez por padre.
        if d["kname"] in vistos:
            continue
        vistos.add(d["kname"])
        nivel, padre = 0, d.get("pkname", "")
        while padre and nivel < 5:
            nivel += 1
            padre = padres.get(padre, "")
        tamano = entero(d.get("size"))
        punto = d.get("mountpoint", "")
        particion = particiones.get(d["kname"])
        fila = {
            "id": d["kname"],
            "nombre": d.get("name") or d["kname"],
            "ruta": "/dev/" + d["kname"],
            "tipo": d.get("type", ""),
            "padre": clave[1],
            "nivel": nivel,
            "tamano": tamano,
            "tamano_texto": tamano_legible(tamano),
            "fs": d.get("fstype", ""),
            "punto": punto,
            "etiqueta": d.get("label", ""),
            "uuid": d.get("uuid", ""),
            "solo_lectura": d.get("ro", "0") in ("1", "true"),
            "particion": particion[0] if particion else None,
            "uso": texto_uso(uso.get(punto)) if punto else "",
            "libre": libre.get(d["kname"], 0),
            "hijos": hijos.get(d["kname"], 0),
        }
        fila["libre_texto"] = (tamano_legible(fila["libre"])
                               if fila["libre"] else "")
        fila["en_fstab"] = en_fstab(fstab, fila)
        fila["acciones"] = {
            "ampliar": motivo_ampliar(fila, tipos.get(fila["padre"], "")),
            "montar": motivo_montar(fila),
            "desmontar": motivo_desmontar(fila),
            "formatear": motivo_formatear(fila, sistema.get(d["kname"], "")),
        }
        resultado.append(fila)
    return resultado


def leer(salida):
    """Filas, fstab y herramientas de una lectura."""
    datos = partes(salida)
    return {
        "filas": filas(salida),
        "fstab": datos.get("FSTAB", ""),
        "herramientas": leer_herramientas(datos.get("HERRAMIENTAS", "")),
        "lsblk_falla": not leer_lsblk(datos.get("LSBLK", "")),
        "lsblk": datos.get("LSBLK", "").strip(),
    }


def buscar(lectura, identificador):
    for fila in lectura["filas"]:
        if fila["id"] == identificador:
            return fila
    raise ValueError(f"El dispositivo «{identificador}» ya no está. "
                     "Actualice la lista.")


def exigir(fila, accion):
    motivo = fila["acciones"][accion]
    if motivo:
        raise ValueError(motivo)


# --- Reconocer cambios ----------------------------------------------------------

def diferencias(antes, despues):
    """Lo que cambió entre dos listas de filas, en frases."""
    viejas = {f["id"]: f for f in antes}
    nuevas = {f["id"]: f for f in despues}
    cambios = []
    for identificador, fila in nuevas.items():
        vieja = viejas.get(identificador)
        if vieja is None:
            cambios.append(f"Nuevo: {fila['ruta']} ({fila['tamano_texto']})")
        elif vieja["tamano"] != fila["tamano"]:
            cambios.append(f"{fila['ruta']}: {vieja['tamano_texto']} → "
                           f"{fila['tamano_texto']}")
    for identificador, fila in viejas.items():
        if identificador not in nuevas:
            cambios.append(f"Ya no está: {fila['ruta']}")
    return cambios


# --- Ampliar --------------------------------------------------------------------

def faltantes(necesarias, herramientas):
    """Mensaje con lo que falta instalar, o None."""
    faltan = [h for h in necesarias if h not in herramientas]
    if not faltan:
        return None
    detalle = "; ".join(f"{h} (paquete {PAQUETES.get(h, h)})" for h in faltan)
    return f"Falta en el servidor: {detalle}."


def plan_ampliar(fila, herramientas):
    """(pasos, avisos). Cada paso es (descripción, comando, códigos que
    también valen además del 0)."""
    exigir(fila, "ampliar")
    pasos, avisos, necesarias = [], [], []
    ruta = shlex.quote(fila["ruta"])

    if fila["tipo"] == "part":
        if fila["libre"]:
            necesarias.append("growpart")
            disco = shlex.quote("/dev/" + fila["padre"])
            # growpart sale con 1 cuando no hay nada que agrandar (NOCHANGE).
            pasos.append((f"Agrandar la partición {fila['particion']} de "
                          f"/dev/{fila['padre']} hasta el final del espacio "
                          f"libre ({fila['libre_texto']})",
                          f"growpart {disco} {fila['particion']}", (1,)))
        else:
            avisos.append("No hay espacio libre detrás de la partición. Si "
                          "agrandó el disco en la consola, use antes "
                          "«Reconocer cambios». Se ampliará solo el sistema "
                          "de archivos, por si es más chico que la partición.")

    fs = fila["fs"]
    if fs in EXT:
        necesarias.append("resize2fs")
        if not fila["punto"]:
            necesarias.append("e2fsck")
            avisos.append("El sistema de archivos no está montado: antes de "
                          "ampliarlo se revisa con e2fsck, que en un disco "
                          "grande puede tardar.")
            # e2fsck: 1 es «errores corregidos», que no impide seguir.
            pasos.append(("Revisar el sistema de archivos",
                          f"e2fsck -f -p {ruta}", (1,)))
        pasos.append(("Ampliar el sistema de archivos " + fs,
                      f"resize2fs {ruta}", ()))
    elif fs == "xfs":
        necesarias.append("xfs_growfs")
        pasos.append(("Ampliar el sistema de archivos xfs",
                      f"xfs_growfs {shlex.quote(fila['punto'])}", ()))
    elif fs == "btrfs":
        necesarias.append("btrfs")
        pasos.append(("Ampliar el sistema de archivos btrfs",
                      "btrfs filesystem resize max "
                      f"{shlex.quote(fila['punto'])}", ()))

    falta = faltantes(necesarias, herramientas)
    if falta:
        raise ValueError(falta)
    return pasos, avisos


def guion(pasos):
    """Los pasos como un solo guion: se corta en el primero que falla."""
    partes_guion = []
    for descripcion, comando, tambien in pasos:
        aceptados = " ".join(str(c) for c in (0,) + tuple(tambien))
        partes_guion.append(
            f"echo {shlex.quote('>> ' + descripcion)}; "
            f"echo {shlex.quote('$ ' + comando)}; "
            f"{comando}; r=$?; "
            f"case \" {aceptados} \" in *\" $r \"*) ;; *) exit $r;; esac")
    return "\n".join(partes_guion)


# --- Montar y desmontar --------------------------------------------------------------

def validar_punto(texto):
    """La carpeta donde montar, normalizada. ValueError si no sirve."""
    texto = (texto or "").strip()
    if not texto:
        raise ValueError("Escriba la carpeta donde montar.")
    if not texto.startswith("/"):
        raise ValueError("La carpeta tiene que ser una ruta absoluta, que "
                         "empiece con /.")
    if len(texto) > LARGO_MAXIMO or not PUNTO_VALIDO.match(texto):
        raise ValueError("La carpeta solo puede tener letras sin acentos, "
                         "números y . _ - @ +, sin espacios.")
    if ".." in texto.split("/"):
        raise ValueError("La carpeta no puede tener «..».")
    punto = posixpath.normpath(texto)
    if es_del_sistema(punto):
        raise ValueError(f"{punto} es una carpeta del sistema: no se monta "
                         "nada encima.")
    return punto


def comprobar_punto(punto):
    """Comando sin root que dice cómo está la carpeta: NO_ES_CARPETA,
    NO_VACIA o MONTADO, una palabra por línea."""
    p = shlex.quote(punto)
    return (f"if [ -e {p} ] && [ ! -d {p} ]; then echo NO_ES_CARPETA; fi; "
            f"if [ -d {p} ] && [ -n \"$(ls -A {p} 2>/dev/null)\" ]; then "
            "echo NO_VACIA; fi; "
            f"if command -v mountpoint >/dev/null 2>&1 && mountpoint -q {p}; "
            "then echo MONTADO; fi; exit 0")


def plan_montar(fila, punto, solo_lectura, al_arrancar, lectura, estado):
    """(comandos, avisos, línea de fstab o None). `estado` es la salida de
    `comprobar_punto`."""
    exigir(fila, "montar")
    marcas = set(estado.split())
    if "NO_ES_CARPETA" in marcas:
        raise ValueError(f"{punto} existe y no es una carpeta.")
    if "MONTADO" in marcas or any(f["punto"] == punto
                                  for f in lectura["filas"]):
        raise ValueError(f"Ya hay algo montado en {punto}.")

    avisos = []
    if "NO_VACIA" in marcas:
        avisos.append(f"{punto} no está vacía: lo que tiene quedará oculto "
                      "mientras el disco esté montado (no se borra).")

    linea = None
    if al_arrancar:
        if not fila["uuid"]:
            raise ValueError("El dispositivo no tiene UUID: no se puede "
                             "agregar a /etc/fstab de forma segura.")
        for origen, destino in entradas_fstab(lectura["fstab"]):
            if destino == punto:
                raise ValueError(f"/etc/fstab ya tiene una línea para {punto} "
                                 f"({origen}). Quítela o elija otra carpeta.")
        if fila["en_fstab"]:
            avisos.append("El dispositivo ya figura en /etc/fstab: no se "
                          "agrega otra línea.")
        else:
            linea = linea_fstab(fila["uuid"], punto, fila["fs"], solo_lectura)

    opciones = "-o ro " if solo_lectura else ""
    comandos = [f"mkdir -p {shlex.quote(punto)}",
                f"mount {opciones}{shlex.quote(fila['ruta'])} "
                f"{shlex.quote(punto)}"]
    return comandos, avisos, linea


def comando_desmontar(fila):
    exigir(fila, "desmontar")
    return f"umount {shlex.quote(fila['punto'])}"


def comando_ocupado(punto):
    """Qué procesos usan el punto de montaje (fuser escribe en stderr)."""
    return f"fuser -vm {shlex.quote(punto)} 2>&1; exit 0"


def ocupado(resultado):
    texto = (resultado.stdout + resultado.stderr).lower()
    return "busy" in texto or "ocupado" in texto


# --- Formatear -------------------------------------------------------------------

def validar_etiqueta(fs, texto):
    """La etiqueta para el sistema `fs`, o "" si no se quiere. ValueError si
    no sirve. En vfat va en mayúsculas, como la escribe Windows."""
    texto = (texto or "").strip()
    if not texto:
        return ""
    largo = FORMATOS[fs][3]
    if not ETIQUETA_VALIDA.match(texto):
        raise ValueError("La etiqueta solo puede tener letras sin acentos, "
                         "números y . _ -, sin espacios.")
    if len(texto) > largo:
        raise ValueError(f"En {fs} la etiqueta puede tener hasta {largo} "
                         "caracteres.")
    return texto.upper() if fs == "vfat" else texto


def comprobar_visto(fila, visto):
    """Que el dispositivo siga siendo el que se eligió en la página: si
    entre la lista y la confirmación cambió (otro disco tomó el nombre, se
    formateó por otro lado), no se toca."""
    actual = {"fs": fila["fs"], "uuid": fila["uuid"], "tamano": fila["tamano"]}
    if any(visto.get(clave) != valor for clave, valor in actual.items()):
        raise ValueError(f"{fila['ruta']} cambió desde que se leyó la lista. "
                         "Actualice la lista y vuelva a elegirlo.")


def plan_formatear(fila, fs, etiqueta, confirmacion, visto, lectura,
                   herramientas):
    """(pasos, avisos, fstab nuevo o None, líneas de fstab quitadas). Los
    pasos son como los de `plan_ampliar`."""
    exigir(fila, "formatear")
    comprobar_visto(fila, visto)
    if fs not in FORMATOS:
        raise ValueError("Elija ext4, xfs, btrfs o vfat.")
    if (confirmacion or "").strip() != fila["id"]:
        raise ValueError(f"Para confirmar, escriba {fila['id']}.")
    etiqueta = validar_etiqueta(fs, etiqueta)

    programa, opciones, opcion_etiqueta, _ = FORMATOS[fs]
    falta = faltantes(("wipefs", programa), herramientas)
    if falta:
        raise ValueError(falta)

    ruta = shlex.quote(fila["ruta"])
    con_etiqueta = (f" {opcion_etiqueta} {shlex.quote(etiqueta)}"
                    if etiqueta else "")
    pasos = [
        # Sin esto, una tabla de particiones vieja (su copia al final del
        # disco) o la firma de otro sistema pueden confundir a blkid.
        ("Borrar las firmas anteriores (sistema de archivos, tabla de "
         "particiones)", f"wipefs -a {ruta}", ()),
        (f"Crear el sistema de archivos {fs}",
         f"{programa} {opciones}{con_etiqueta} {ruta}", ()),
        # Que lsblk vea ya el UUID nuevo al volver a leer. 127: no hay udevadm.
        ("Esperar a que el sistema reconozca el formato nuevo",
         "udevadm settle --timeout=15", (127,)),
    ]

    descripcion = fila["fs"] or "sin formato"
    if fila["etiqueta"]:
        descripcion += f", etiqueta «{fila['etiqueta']}»"
    avisos = [f"Se borrará todo lo que tiene {fila['ruta']} "
              f"({fila['tamano_texto']}, {descripcion}). No se puede deshacer."]

    # El UUID cambia: una línea vieja en fstab apuntaría a algo que ya no
    # existe. Se quita antes de formatear, con copia del fstab anterior.
    nuevo, quitadas = None, []
    if fila["en_fstab"]:
        nuevo, quitadas = quitar_fstab(lectura["fstab"], fila, "")
        if quitadas:
            avisos.append("Se quitará de /etc/fstab: " + " | ".join(quitadas))
        else:
            nuevo = None
    return pasos, avisos, nuevo, quitadas
