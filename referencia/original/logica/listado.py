"""Listado de carpetas del servidor remoto: el comando y cómo leerlo.

Lo usan el administrador de archivos y el selector de archivos de la
página, a través de `web.rutas.archivos`.
"""

import shlex

# Un registro por entrada, terminado en NUL para que los nombres con
# saltos de línea no rompan el listado. Los campos van separados por
# tabulador y el nombre va último: si el nombre tuviera un tabulador,
# el corte limitado lo deja intacto.
#   %y tipo   %Y tipo del destino (si es enlace)   %m modo octal
#   %M modo rwx   %u usuario   %g grupo   %s tamaño   %T fecha   %f nombre
FORMATO_FIND = (r"%y\t%Y\t%m\t%M\t%u\t%g\t%s"
                r"\t%TY-%Tm-%Td %TH:%TM\t%f\0")


# Lo mismo que FORMATO_FIND, para cuando `find` no tiene -printf: el de
# busybox, que es el que traen muchos contenedores (Alpine, por ejemplo).
# Los tres patrones cubren los archivos ocultos sin "." ni ".."; los que no
# coinciden con nada quedan tal cual y el primer `[` los descarta. Los
# tabuladores del formato de stat son literales: -c no entiende "\t".
LISTAR_SIN_PRINTF = 'for f in * .[!.]* ..?*; do\n  [ -e "$f" ] || [ -L "$f" ] || continue\n  if [ -L "$f" ]; then t=l\n    if [ -d "$f" ]; then d=d; elif [ -e "$f" ]; then d=f; else d=N; fi\n  elif [ -d "$f" ]; then t=d; d=d\n  else t=f; d=f; fi\n  printf \'%s\\t%s\\t%s\\t%.16s\\t%s\\0\' "$t" "$d" "$(stat -c \'%a\t%A\t%U\t%G\t%s\' -- "$f")" "$(stat -c \'%y\' -- "$f")" "$f"\ndone\n'


def comando_listar(ruta):
    """Comando que imprime la ruta real y luego un registro por entrada."""
    return (f"cd {shlex.quote(ruta)} && pwd && "
            f"if find . -maxdepth 0 -printf '' 2>/dev/null; then "
            f"find . -maxdepth 1 -mindepth 1 -printf "
            f"{shlex.quote(FORMATO_FIND)}; "
            f"else {LISTAR_SIN_PRINTF}fi")


def a_octal(modo):
    try:
        return int(modo, 8)
    except ValueError:
        return 0


def parsear(crudo):
    """Convierte la salida de find en un registro por entrada."""
    entradas = []
    for registro in crudo.split("\0"):
        if not registro:
            continue
        campos = registro.split("\t", 8)
        if len(campos) < 9:
            continue
        tipo, destino, modo, permisos, usuario, grupo, tamano, fecha, nombre = campos
        entradas.append({
            "nombre": nombre,
            "tipo": tipo,
            "destino": destino,
            "modo": a_octal(modo),
            "permisos": permisos,
            "usuario": usuario,
            "grupo": grupo,
            "tamano": tamano,
            "fecha": fecha,
        })

    # Las carpetas primero, y dentro de cada bloque por nombre.
    entradas.sort(key=lambda e: (e["tipo"] != "d", e["nombre"].lower()))
    return entradas


def es_navegable(entrada):
    """Una carpeta, o un enlace que apunta a una."""
    return entrada["tipo"] == "d" or (entrada["tipo"] == "l"
                                      and entrada["destino"] == "d")


def descripcion_tipo(fila):
    if fila["tipo"] == "d":
        return "Carpeta"
    if fila["tipo"] == "l":
        return "Enlace a carpeta" if fila["destino"] == "d" else "Enlace"
    return "Archivo"


def tamano_legible(bytes_):
    try:
        valor = float(bytes_)
    except (TypeError, ValueError):
        return str(bytes_)
    for unidad in ("B", "KB", "MB", "GB", "TB"):
        if valor < 1024 or unidad == "TB":
            return f"{valor:.0f} {unidad}" if unidad == "B" \
                else f"{valor:.1f} {unidad}"
        valor /= 1024


# --- Tamaño de una carpeta ---------------------------------------------------

# Cuánto puede tardar `du` en una carpeta. Lo corta `timeout` en el servidor,
# no solo la espera de este lado: si no, seguiría recorriendo el disco.
LIMITE_TAMANO = 60

# El primer renglón dice en qué viene el total: "b" bytes reales, como la
# columna de los archivos, o "k" kilobytes ocupados en disco, del `du` de
# busybox, que no tiene -b. `-x` no sale del sistema de archivos: listando
# "/" no recorre /proc ni los discos montados. `timeout 1 true` descarta el
# `timeout` de busybox viejo, que solo entiende `-t SEGUNDOS`.
_DU = (f"T=; if timeout 1 true 2>/dev/null; then T='timeout {LIMITE_TAMANO}'; fi; "
       "if du -sxb /dev/null >/dev/null 2>&1; then echo b; $T du -sxb -- \"$1\"; "
       "else echo k; $T du -sxk -- \"$1\"; fi")


def comando_tamano(ruta):
    """Comando que mide lo que ocupa el contenido de una carpeta."""
    return f"sh -c {shlex.quote(_DU)} sh {shlex.quote(ruta)}"


def leer_tamano(resultado):
    """De la salida de `comando_tamano`, lo que muestra la tabla.

    `parcial` es que du no pudo leer alguna subcarpeta (el total se queda
    corto) y `agotado` que se cortó por LIMITE_TAMANO.
    """
    unidad, _, resto = resultado.stdout.partition("\n")
    try:
        cantidad = int(resto.split()[0])
    except (IndexError, ValueError):
        # Sin total: se cortó por tiempo (124 el timeout de GNU, 143 el de
        # busybox, que devuelve lo que devolvió du al recibir SIGTERM) o du
        # no pudo ni empezar.
        agotado = resultado.exit_status in (124, 137, 143)
        motivo = (f"Tardó más de {LIMITE_TAMANO} s en medirse" if agotado
                  else resultado.stderr.strip() or "No se pudo medir")
        return {"bytes": None, "texto": "—", "parcial": False,
                "agotado": agotado, "motivo": motivo}

    aproximado = unidad.strip() == "k"
    bytes_ = cantidad * 1024 if aproximado else cantidad
    parcial = not resultado.ok
    texto = tamano_legible(bytes_)
    motivos = []
    if parcial:
        texto = "≥ " + texto
        motivos.append("No se pudo leer todo su contenido: el total es "
                       "un mínimo")
    if aproximado:
        motivos.append("Espacio ocupado en disco: el servidor no puede "
                       "medir el tamaño exacto")
    return {"bytes": bytes_, "texto": texto, "parcial": parcial,
            "agotado": False, "motivo": ". ".join(motivos)}


# Mensajes con los que el servidor indica que falta permiso, en las dos
# localizaciones que suelen estar instaladas.
FALTA_PERMISO = ("permission denied", "permiso denegado",
                 "operation not permitted", "operación no permitida",
                 "not permitted", "no se permite")


def falta_permiso(resultado):
    """True si el comando falló porque el usuario no tenía permiso."""
    texto = (resultado.stderr + resultado.stdout).lower()
    return any(pista in texto for pista in FALTA_PERMISO)
