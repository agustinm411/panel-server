"""Leer y escribir los archivos de configuración de Postfix y Dovecot.

Aquí no hay red ni interfaz: solo texto que entra y texto que sale.

- Postfix se escribe con `postconf`, que conoce su propio formato; aquí solo
  se lee lo que contesta (`postconf -n`, `-M`, `-P`) y se arman y leen sus
  tablas de búsqueda (`sasl_passwd`, `transport`...).
- Los archivos de Dovecot se editan en su lugar: se cambia la línea del
  parámetro y se conserva todo lo demás (los comentarios, lo que el panel no
  maneja). Solo se tocan asignaciones de primer nivel, fuera de toda
  sección `{ }`; lo que va dentro de secciones (los sockets para Postfix)
  vive en un bloque propio del panel, delimitado con marcas.
"""

import difflib
import re

# --- Salida por secciones ----------------------------------------------------
#
# Para no hacer veinte viajes al servidor, la detección corre un solo script
# que separa lo que lee con líneas "@@nombre@@".

MARCA_SECCION = re.compile(r"^@@([a-z0-9_.:/-]+)@@$")


def secciones(salida):
    """{nombre: texto} de la salida de un script con marcas @@nombre@@."""
    resultado = {}
    actual = None
    for linea in salida.splitlines():
        marca = MARCA_SECCION.match(linea.strip())
        if marca:
            actual = marca.group(1)
            resultado.setdefault(actual, [])
        elif actual is not None:
            resultado[actual].append(linea)
    return {nombre: "\n".join(lineas) for nombre, lineas in resultado.items()}


# --- Postfix -------------------------------------------------------------------

def leer_postconf(texto):
    """{parámetro: valor} de lo que imprime `postconf` o `doveconf`.

    postconf parte los valores largos en varias líneas; las que siguen
    empiezan con espacios.
    """
    valores = {}
    ultima = None
    for linea in texto.splitlines():
        if not linea.strip():
            continue
        if linea[0].isspace() and ultima is not None:
            valores[ultima] = (valores[ultima] + " " + linea.strip()).strip()
            continue
        if "=" not in linea:
            continue
        clave, valor = linea.split("=", 1)
        ultima = clave.strip()
        valores[ultima] = valor.strip()
    return valores


def leer_doveconf(texto):
    """{parámetro: valor} de lo que imprime `doveconf`.

    La 2.4 agrupa algunos parámetros en secciones: `ssl_server_cert_file`
    sale como `ssl_server { cert_file = ... }` y los protocolos como
    `protocols { imap = yes }`. Lo de una sección se aplana con el nombre
    de la sección delante (ssl_server_cert_file, protocols_imap).
    """
    valores = {}
    seccion = []
    for linea in texto.splitlines():
        limpia = linea.strip()
        if not limpia or limpia.startswith("#"):
            continue
        if limpia.endswith("{"):
            seccion.append(limpia[:-1].strip().split()[0])
            continue
        if limpia == "}":
            if seccion:
                seccion.pop()
            continue
        if "=" not in limpia:
            continue
        clave, valor = limpia.split("=", 1)
        clave = "_".join(seccion + [clave.strip()])
        valores[clave] = valor.strip()
    return valores


def leer_servicios(texto):
    """{(servicio, tipo): [campos]} de `postconf -M`.

    Cada entrada ocupa una línea lógica: las de continuación (con -o)
    empiezan con espacios.
    """
    servicios = {}
    ultima = None
    for linea in texto.splitlines():
        if not linea.strip() or linea.lstrip().startswith("#"):
            continue
        if linea[0].isspace() and ultima is not None:
            servicios[ultima].extend(linea.split())
            continue
        campos = linea.split()
        if len(campos) < 8:
            continue
        ultima = (campos[0], campos[1])
        servicios[ultima] = campos
    return servicios


def leer_parametros_servicio(texto):
    """{(servicio, tipo): {parámetro: valor}} de `postconf -P`."""
    parametros = {}
    for clave, valor in leer_postconf(texto).items():
        partes = clave.split("/")
        if len(partes) != 3:
            continue
        parametros.setdefault((partes[0], partes[1]), {})[partes[2]] = valor
    return parametros


def lista_postfix(valor):
    """Una lista de Postfix ("a, b c") como lista de Python."""
    return [v for v in re.split(r"[\s,]+", valor or "") if v]


def unir_postfix(valores):
    return ", ".join(valores)


def tabla_hash(valor):
    """El archivo de una tabla `hash:/ruta` o `lmdb:/ruta`, o None."""
    for parte in lista_postfix(valor):
        tipo, _, ruta = parte.partition(":")
        if tipo in ("hash", "lmdb", "btree", "cdb") and ruta.startswith("/"):
            return ruta
    return None


def leer_mapa(texto):
    """[(clave, valor)] de una tabla de búsqueda de Postfix."""
    entradas = []
    for linea in texto.splitlines():
        limpia = linea.strip()
        if not limpia or limpia.startswith("#"):
            continue
        partes = limpia.split(None, 1)
        entradas.append((partes[0], partes[1].strip() if len(partes) > 1
                         else ""))
    return entradas


def escribir_mapa(entradas, encabezado):
    lineas = [f"# {l}" if l else "#" for l in encabezado.splitlines()]
    lineas += [f"{clave} {valor}" for clave, valor in entradas]
    return "\n".join(lineas) + "\n"


def nexthop(host, puerto):
    """El destino de un relay tal como lo escribe Postfix: [host]:puerto.

    Los corchetes evitan que Postfix busque los registros MX del nombre.
    """
    return f"[{host}]:{puerto}"


NEXTHOP = re.compile(r"^\[([^\]]+)\](?::(\d+))?$")


def leer_nexthop(texto):
    """(host, puerto) de "[host]:puerto" o "host:puerto"; None si no es eso."""
    texto = (texto or "").strip()
    if not texto:
        return None
    marca = NEXTHOP.match(texto)
    if marca:
        return marca.group(1), marca.group(2) or "25"
    if texto.count(":") == 1:
        host, puerto = texto.split(":")
        if puerto.isdigit():
            return host, puerto
    if " " not in texto and ":" not in texto:
        return texto, "25"
    return None


# --- Dovecot -------------------------------------------------------------------

def version_dovecot(texto):
    """"2.3" o "2.4" según `dovecot --version`; None si no se entiende."""
    marca = re.match(r"\s*(\d+)\.(\d+)", texto or "")
    if not marca:
        return None
    mayor, menor = int(marca.group(1)), int(marca.group(2))
    return "2.4" if (mayor, menor) >= (2, 4) else "2.3"


def _sin_comentario(linea):
    """La línea sin el comentario, respetando las comillas."""
    if "#" not in linea:
        return linea
    comillas = None
    for i, c in enumerate(linea):
        if comillas:
            if c == comillas:
                comillas = None
        elif c in "\"'":
            comillas = c
        elif c == "#":
            return linea[:i]
    return linea


def _profundidades(lineas):
    """La profundidad de secciones { } al empezar cada línea."""
    profundidad = 0
    resultado = []
    for linea in lineas:
        resultado.append(profundidad)
        util = _sin_comentario(linea)
        profundidad += util.count("{") - util.count("}")
        profundidad = max(profundidad, 0)
    return resultado


def _asignacion(clave):
    return re.compile(r"^\s*" + re.escape(clave) + r"\s*=")


def _comentada(clave):
    return re.compile(r"^\s*#+\s*" + re.escape(clave) + r"\s*=")


def valor_activo(texto, clave):
    """El valor de la última asignación de primer nivel, o None."""
    lineas = texto.splitlines()
    patron = _asignacion(clave)
    valor = None
    for linea, profundidad in zip(lineas, _profundidades(lineas)):
        if profundidad == 0 and patron.match(linea):
            valor = _sin_comentario(linea).split("=", 1)[1].strip()
    return valor


def asignada_al_final(texto, clave):
    """True si la última asignación de `clave` está después de todo !include.

    Así se sabe si un valor puesto al final (ver `logica.correo`) sigue
    ahí y se puede cambiar en su lugar.
    """
    lineas = texto.splitlines()
    patron = _asignacion(clave)
    ultima = ultimo_include = -1
    for i, (linea, profundidad) in enumerate(zip(lineas,
                                                 _profundidades(lineas))):
        if profundidad:
            continue
        if patron.match(linea):
            ultima = i
        elif INCLUDE.match(linea) and not INCLUDE.match(linea).group(2):
            ultimo_include = i
    return ultima > ultimo_include


def tiene_asignacion(texto, clave):
    return valor_activo(texto, clave) is not None


def fijar(texto, clave, valor):
    """El texto con `clave = valor` en el primer nivel.

    Si la clave ya está asignada, se cambia esa línea (todas, si hay
    varias). Si no, se agrega justo después de la línea comentada que la
    documenta, como haría quien edita a mano; y si tampoco hay, al final.
    """
    lineas = texto.splitlines()
    profundidades = _profundidades(lineas)
    nueva = f"{clave} = {valor}"
    activa = _asignacion(clave)
    cambiadas = False
    for i, (linea, profundidad) in enumerate(zip(lineas, profundidades)):
        if profundidad == 0 and activa.match(linea):
            sangria = linea[:len(linea) - len(linea.lstrip())]
            lineas[i] = sangria + nueva
            cambiadas = True
    if not cambiadas:
        comentada = _comentada(clave)
        posicion = None
        for i, (linea, profundidad) in enumerate(zip(lineas, profundidades)):
            if profundidad == 0 and comentada.match(linea):
                posicion = i + 1
        if posicion is None:
            if lineas and lineas[-1].strip():
                lineas.append("")
            lineas.append(nueva)
        else:
            lineas.insert(posicion, nueva)
    return "\n".join(lineas) + "\n"


def comentar(texto, clave):
    """El texto con las asignaciones de primer nivel de `clave` comentadas."""
    lineas = texto.splitlines()
    activa = _asignacion(clave)
    for i, (linea, profundidad) in enumerate(zip(lineas,
                                                 _profundidades(lineas))):
        if profundidad == 0 and activa.match(linea):
            lineas[i] = "#" + linea
    return "\n".join(lineas) + "\n"


INCLUDE = re.compile(r"^(\s*)(#*)\s*(!include(?:_try)?)\s+(\S+)\s*$")


def includes(texto):
    """{archivo: activo} de los !include de primer nivel."""
    resultado = {}
    lineas = texto.splitlines()
    for linea, profundidad in zip(lineas, _profundidades(lineas)):
        marca = INCLUDE.match(linea)
        if profundidad == 0 and marca:
            activo = not marca.group(2)
            resultado[marca.group(4)] = resultado.get(marca.group(4),
                                                      False) or activo
    return resultado


def fijar_include(texto, archivo, activo):
    """El texto con `!include archivo` activo o comentado."""
    lineas = texto.splitlines()
    encontrado = False
    for i, (linea, profundidad) in enumerate(zip(lineas,
                                                 _profundidades(lineas))):
        marca = INCLUDE.match(linea)
        if profundidad or not marca or marca.group(4) != archivo:
            continue
        encontrado = True
        lineas[i] = (marca.group(1) + ("" if activo else "#")
                     + marca.group(3) + " " + archivo)
    if not encontrado and activo:
        lineas.append(f"!include {archivo}")
    return "\n".join(lineas) + "\n"


INICIO_BLOQUE = "# --- Panel de Administración: {nombre} (no editar a mano) ---"
FIN_BLOQUE = "# --- Fin: {nombre} ---"


def bloque(texto, nombre):
    """El contenido del bloque del panel con ese nombre, o None si no está."""
    inicio = INICIO_BLOQUE.format(nombre=nombre)
    fin = FIN_BLOQUE.format(nombre=nombre)
    lineas = texto.splitlines()
    if inicio not in lineas:
        return None
    desde = lineas.index(inicio) + 1
    hasta = lineas.index(fin, desde) if fin in lineas[desde:] else len(lineas)
    return "\n".join(lineas[desde:hasta])


def poner_bloque(texto, nombre, contenido):
    """El texto con el bloque reemplazado; sin contenido, se quita."""
    inicio = INICIO_BLOQUE.format(nombre=nombre)
    fin = FIN_BLOQUE.format(nombre=nombre)
    lineas = texto.splitlines()
    if inicio in lineas:
        desde = lineas.index(inicio)
        hasta = (lineas.index(fin, desde) + 1 if fin in lineas[desde:]
                 else len(lineas))
        del lineas[desde:hasta]
        # Sin la línea en blanco que lo separaba del resto.
        if desde and desde <= len(lineas) and not lineas[desde - 1].strip():
            del lineas[desde - 1]
    if contenido:
        if lineas and lineas[-1].strip():
            lineas.append("")
        lineas += [inicio, *contenido.rstrip("\n").splitlines(), fin]
    return "\n".join(lineas) + "\n"


# --- Vista previa ----------------------------------------------------------------

def diferencias(nombre, antes, despues):
    """Las líneas que cambian, en formato diff unificado."""
    return "".join(difflib.unified_diff(
        antes.splitlines(keepends=True), despues.splitlines(keepends=True),
        fromfile=f"{nombre} (actual)", tofile=f"{nombre} (nuevo)", n=1))
