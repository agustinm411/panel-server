"""Del formulario al archivo Compose: leer, convertir y validar cada campo.

Los campos están descritos en `compose_esquema`; este módulo sabe, para cada
tipo, cómo se convierte lo que el usuario dejó en los controles de la página
en el valor del YAML, y qué errores impiden guardarlo.

Lo que "dejó el usuario" en un campo, antes de convertir, es su valor
**crudo**. Para cada tipo:

    Texto, Entero, Decimal   el texto escrito
    Duracion, Tamano         {"numero": "30", "unidad": "s"}
    Opcion                   el texto elegido o escrito ("" = sin especificar)
    SiNo                     True o False
    Tri                      "" (por defecto), "si" o "no"
    Multiple                 la lista de opciones marcadas
    PruebaSalud              {"tipo": "CMD", "comando": "curl -f ..."}
    Imagen                   {"nombre": "nginx", "version": "1.27"}
    Grupo                    un diccionario con el crudo de sus campos
    Pestanas                 no tiene clave: sus campos van en el mismo
                             diccionario que los de alrededor
    colecciones              la lista de elementos, cada uno el crudo del
                             formulario del elemento (ver `describir`)

Cada campo tiene un número (`ids`) con el que la página lo nombra, y
`serializar` describe el esquema entero en JSON.
"""

import copy
import re
import shlex

import compose_esquema as E
import docker_hub

SIN_ESPECIFICAR = "(sin especificar)"
POR_DEFECTO = "(por defecto)"

NUMERO_UNIDAD = re.compile(r"\d+(\.\d+)?")
ETIQUETA_IMAGEN = re.compile(r"[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}")
OCTAL = re.compile(r"[0-7]{3,4}")

COLECCIONES = (E.ListaTexto, E.Mapa, E.ListaObjetos, E.MapaObjetos)


def etiqueta_de(campo):
    """La etiqueta con la clave del YAML, para quien ya conoce Compose."""
    if campo.clave and not campo.clave.startswith("_"):
        return f"{campo.etiqueta} ({campo.clave})"
    return campo.etiqueta


def texto_celda(valor):
    if valor is None:
        return ""
    if isinstance(valor, bool):
        return "Sí" if valor else "No"
    if isinstance(valor, list):
        return ", ".join(texto_celda(v) for v in valor)
    if isinstance(valor, dict):
        return ", ".join(str(k) for k in valor)
    return str(valor)


def leer_ruta(datos, ruta):
    for parte in ruta.split("."):
        if not isinstance(datos, dict):
            return None
        datos = datos.get(parte)
    return datos


def buscar_campo(campos, ruta):
    """El campo que corresponde a "a.b", mirando dentro de grupos y pestañas."""
    primera, _, resto = ruta.partition(".")
    for campo in campos:
        if isinstance(campo, E.Pestanas):
            for _, internos in campo.paginas:
                encontrado = buscar_campo(internos, ruta)
                if encontrado:
                    return encontrado
        elif campo.clave == primera:
            if not resto:
                return campo
            if isinstance(campo, E.Grupo):
                return buscar_campo(campo.campos, resto)
    return None


# --- Colecciones: el formulario de cada elemento ----------------------------

_descripciones = {}


def describir(campo):
    """(campos del elemento, columnas de la lista, nombre del elemento).

    Una lista de textos o un mapa se editan con un formulario de uno o dos
    campos que no están en el esquema: se crean aquí, una sola vez por
    colección, para que tengan siempre la misma identidad.
    """
    guardado = _descripciones.get(id(campo))
    if guardado is not None:
        return guardado

    if isinstance(campo, E.ListaTexto):
        if campo.sugerencias or campo.fuente:
            valor = E.Opcion("valor", "Valor", campo.sugerencias,
                             fuente=campo.fuente, editable=True,
                             requerido=True, validar=campo.validar)
        else:
            valor = E.Texto("valor", "Valor", requerido=True,
                            validar=campo.validar)
        descripcion = ([valor], ["valor"], "valor")
    elif isinstance(campo, E.Mapa):
        if campo.claves:
            clave = E.Opcion("clave", campo.etiqueta_clave, campo.claves,
                             editable=True, requerido=True,
                             validar=campo.validar_clave)
        else:
            clave = E.Texto("clave", campo.etiqueta_clave, requerido=True,
                            validar=campo.validar_clave)
        valor = E.Texto("valor", campo.etiqueta_valor,
                        validar=campo.validar_valor)
        descripcion = ([clave, valor], ["clave", "valor"], "entrada")
    elif isinstance(campo, E.MapaObjetos):
        descripcion = ([campo.campo_nombre] + campo.campos,
                       ["_nombre"] + campo.columnas, campo.elemento)
    else:
        descripcion = (campo.campos, campo.columnas, campo.elemento)

    _descripciones[id(campo)] = descripcion
    return descripcion


def coleccion_a_yaml(campo, elementos):
    """La colección en la forma del YAML, a partir de los elementos ya
    convertidos (cada uno como lo devuelve `convertir_formulario`)."""
    if not elementos:
        return None
    if isinstance(campo, E.ListaTexto):
        return [e["valor"] for e in elementos]
    if isinstance(campo, E.Mapa):
        return {e["clave"]: e.get("valor", "") for e in elementos}
    if isinstance(campo, E.MapaObjetos):
        return {e["_nombre"]: {k: v for k, v in e.items() if k != "_nombre"}
                for e in elementos}
    if campo.a_yaml:
        return [campo.a_yaml(e) for e in elementos]
    return [copy.deepcopy(e) for e in elementos]


def nombre_elemento(campo, elemento):
    """El nombre que identifica al elemento convertido, si lo tiene."""
    if isinstance(campo, E.MapaObjetos):
        return elemento.get("_nombre")
    if isinstance(campo, E.Mapa):
        return elemento.get("clave")
    return None


# --- Conversión: del crudo al valor del YAML ---------------------------------

def _texto(crudo):
    return "" if crudo is None else str(crudo).strip()


def convertir_campo(campo, crudo):
    """El valor del YAML de un campo, o None si no se rellenó.

    Un número que no se puede leer se devuelve como texto, para que la vista
    previa lo muestre; quien avisa del error es `validar_campo`.
    """
    if isinstance(campo, E.Pestanas):
        return convertir_formulario(
            [c for _, internos in campo.paginas for c in internos], crudo)
    if isinstance(campo, E.Grupo):
        return convertir_formulario(campo.campos, crudo) or None
    if isinstance(campo, COLECCIONES):
        subcampos = describir(campo)[0]
        elementos = [convertir_formulario(subcampos, e)
                     for e in (crudo or [])]
        return coleccion_a_yaml(campo, elementos)
    if isinstance(campo, E.Multiple):
        return list(crudo or []) or None
    if isinstance(campo, E.PruebaSalud):
        return _convertir_prueba(crudo or {})
    if isinstance(campo, E.Imagen):
        return _convertir_imagen(crudo or {})
    if isinstance(campo, E.SiNo):
        return True if crudo else None
    if isinstance(campo, E.Tri):
        return {"si": True, "no": False}.get(crudo)
    if isinstance(campo, (E.Duracion, E.Tamano)):
        crudo = crudo or {}
        numero = _texto(crudo.get("numero"))
        if not numero:
            return None
        return numero + (crudo.get("unidad") or campo.POR_DEFECTO)
    if isinstance(campo, E.Opcion):
        texto = _texto(crudo)
        if not texto:
            return None
        if campo.octal and OCTAL.fullmatch(texto):
            return int(texto, 8)
        if campo.entero and texto.isdigit():
            return int(texto)
        return texto
    if isinstance(campo, (E.Entero, E.Decimal)):
        texto = _texto(crudo)
        if not texto:
            return None
        try:
            return int(texto) if isinstance(campo, E.Entero) else float(texto)
        except ValueError:
            return texto
    return _texto(crudo) or None


def convertir_formulario(campos, crudo):
    """Lo mismo que el formulario: un diccionario con lo que se rellenó."""
    crudo = crudo or {}
    datos = {}
    for campo in campos:
        if campo.clave is None:
            datos.update(convertir_campo(campo, crudo) or {})
            continue
        valor = convertir_campo(campo, crudo.get(campo.clave))
        if valor is not None:
            datos[campo.clave] = valor
    return datos


def _convertir_prueba(crudo):
    tipo = crudo.get("tipo") or ""
    comando = _texto(crudo.get("comando"))
    if not tipo or tipo == SIN_ESPECIFICAR:
        return None
    if tipo == "NONE":
        return ["NONE"]
    if tipo == "CMD-SHELL":
        return ["CMD-SHELL", comando]
    try:
        return ["CMD"] + shlex.split(comando)
    except ValueError:
        return ["CMD", comando]


def partes_imagen(crudo):
    """(imagen, versión escrita en el nombre, versión elegida aparte)."""
    nombre, en_nombre = docker_hub.partir_imagen(_texto(crudo.get("nombre")))
    return nombre, en_nombre, _texto(crudo.get("version"))


def _convertir_imagen(crudo):
    nombre, en_nombre, version = partes_imagen(crudo)
    if not nombre:
        return None
    version = version or en_nombre
    return f"{nombre}:{version}" if version else nombre


# --- Validación ------------------------------------------------------------------

def validar_campo(campo, crudo):
    """(mensaje, parte) con el primer error del campo, o None.

    El mensaje no lleva la etiqueta del campo. `parte` dice qué control del
    campo tiene el error cuando son varios: "version" en una imagen,
    "comando" en una prueba de salud, "anadir" en una colección; None si es
    el principal. Los grupos y las pestañas se validan con
    `validar_formulario`.
    """
    requerido = campo.requerido

    if isinstance(campo, COLECCIONES):
        # Cada elemento se validó al aceptarlo en su propio formulario.
        if requerido and not crudo:
            return f"añada al menos un {describir(campo)[2]}.", "anadir"
        return None

    if isinstance(campo, E.Multiple):
        if requerido and not crudo:
            return "marque al menos una opción.", None
        return None

    if isinstance(campo, E.PruebaSalud):
        crudo = crudo or {}
        tipo = crudo.get("tipo") or ""
        comando = _texto(crudo.get("comando"))
        if tipo in ("CMD", "CMD-SHELL") and not comando:
            return "escriba el comando de la prueba.", "comando"
        if tipo == "CMD":
            try:
                shlex.split(comando)
            except ValueError:
                return "el comando tiene comillas sin cerrar.", "comando"
        return None

    if isinstance(campo, E.Imagen):
        nombre, en_nombre, version = partes_imagen(crudo or {})
        if not nombre:
            return ("es obligatorio.", None) if requerido else None
        if en_nombre and version and en_nombre != version:
            return (f"la imagen ya lleva la versión «{en_nombre}» y además "
                    f"se eligió «{version}»; deje solo una.", "version")
        version = version or en_nombre
        if any(c.isspace() for c in nombre) or nombre != nombre.lower() \
                and "@" not in nombre:
            return ("el nombre de la imagen va en minúsculas y sin "
                    "espacios.", None)
        if version and not ETIQUETA_IMAGEN.fullmatch(version):
            return ("la versión solo admite letras, dígitos, puntos, guiones "
                    "y guiones bajos.", "version")
        return None

    if isinstance(campo, (E.SiNo, E.Tri)):
        return None

    if isinstance(campo, (E.Duracion, E.Tamano)):
        texto = _texto((crudo or {}).get("numero"))
        if not texto:
            return ("es obligatorio.", None) if requerido else None
        if not NUMERO_UNIDAD.fullmatch(texto):
            return ("escriba solo el número; la unidad se elige al lado.",
                    None)
        return None

    texto = _texto(crudo)
    if not texto:
        return ("es obligatorio.", None) if requerido else None

    if isinstance(campo, (E.Entero, E.Decimal)):
        entero = isinstance(campo, E.Entero)
        try:
            numero = int(texto) if entero else float(texto)
        except ValueError:
            return ("debe ser un número entero." if entero
                    else "debe ser un número (use punto decimal)."), None
        minimo = campo.minimo
        maximo = getattr(campo, "maximo", None)
        if minimo is not None and numero < minimo:
            return f"no puede ser menor que {minimo}.", None
        if maximo is not None and numero > maximo:
            return f"no puede ser mayor que {maximo}.", None
        return None

    if isinstance(campo, E.Opcion) and campo.octal \
            and not OCTAL.fullmatch(texto):
        return "los permisos se escriben en octal, p. ej. 0440.", None

    if campo.validar:
        mensaje = campo.validar(texto)
        if mensaje:
            return mensaje, None
    return None


def validar_formulario(campos, crudo):
    """El primer error de un formulario: (mensaje, ruta de ids, parte), o None.

    El mensaje ya lleva la etiqueta del campo. La ruta son los números de
    los campos desde el formulario hasta el que falló (entrando en grupos y
    pestañas), para que la página pueda llevar el foco hasta él.
    """
    crudo = crudo or {}
    for campo in campos:
        if isinstance(campo, E.Pestanas):
            for _, internos in campo.paginas:
                error = validar_formulario(internos, crudo)
                if error:
                    mensaje, ruta, parte = error
                    return mensaje, [ids(campo)] + ruta, parte
            continue
        valor = crudo.get(campo.clave)
        if isinstance(campo, E.Grupo):
            error = validar_formulario(campo.campos, valor)
            if error:
                mensaje, ruta, parte = error
                return mensaje, [ids(campo)] + ruta, parte
            continue
        error = validar_campo(campo, valor)
        if error:
            mensaje, parte = error
            return f"{campo.etiqueta}: {mensaje}", [ids(campo)], parte
    return None


def validar_elemento(coleccion, crudo, otros_nombres=()):
    """Valida el formulario de un elemento antes de guardarlo en la lista.

    Devuelve (error, convertido): el error como en `validar_formulario`, o
    el elemento ya convertido si está bien. Un elemento con nombre no puede
    repetir el de otro de la misma lista.
    """
    subcampos, _, elemento = describir(coleccion)
    error = validar_formulario(subcampos, crudo)
    if error:
        return error, None
    convertido = convertir_formulario(subcampos, crudo)
    nombre = nombre_elemento(coleccion, convertido)
    if nombre is not None and nombre in set(otros_nombres):
        primero = ids(subcampos[0]) if subcampos else None
        return (f"Ya hay un {elemento} llamado «{nombre}».",
                [primero] if primero is not None else [], None), None
    return None, convertido


def celdas(coleccion, convertido):
    """Los textos de la fila de un elemento en la lista de su colección."""
    columnas = describir(coleccion)[1]
    return [texto_celda(leer_ruta(convertido, ruta)) for ruta in columnas]


# --- Identidad y descripción para la web -------------------------------------

_ids = {}
_campos = {}


def ids(campo):
    """El número del campo. Se asignan al importar, recorriendo el esquema."""
    return _ids[id(campo)]


def campo_por_id(numero):
    return _campos.get(numero)


def _registrar(campo):
    if id(campo) in _ids:
        return
    numero = len(_ids) + 1
    _ids[id(campo)] = numero
    _campos[numero] = campo
    if isinstance(campo, E.Pestanas):
        for _, internos in campo.paginas:
            for interno in internos:
                _registrar(interno)
    elif isinstance(campo, E.Grupo):
        for interno in campo.campos:
            _registrar(interno)
    elif isinstance(campo, COLECCIONES):
        for interno in describir(campo)[0]:
            _registrar(interno)


def serializar(campo):
    """La descripción del campo que la página usa para armar su control."""
    datos = {
        "id": ids(campo),
        "tipo": type(campo).__name__,
        "clave": campo.clave,
        "etiqueta": campo.etiqueta,
        "etiqueta_completa": etiqueta_de(campo),
        "requerido": campo.requerido,
    }
    for atributo in ("opciones", "fuente", "editable", "sugerencias"):
        if hasattr(campo, atributo):
            datos[atributo] = getattr(campo, atributo)
    if isinstance(campo, (E.Duracion, E.Tamano)):
        datos["unidades"] = campo.UNIDADES
        datos["por_defecto"] = campo.POR_DEFECTO
    if isinstance(campo, E.PruebaSalud):
        datos["tipos"] = E.PruebaSalud.TIPOS
    if isinstance(campo, E.Pestanas):
        datos["paginas"] = [{"titulo": titulo,
                             "campos": [serializar(c) for c in internos]}
                            for titulo, internos in campo.paginas]
    if isinstance(campo, E.Grupo):
        datos["campos"] = [serializar(c) for c in campo.campos]
    if isinstance(campo, COLECCIONES):
        subcampos, columnas, elemento = describir(campo)
        datos["subcampos"] = [serializar(c) for c in subcampos]
        datos["columnas"] = [
            {"ruta": ruta,
             "titulo": (buscar_campo(subcampos, ruta).etiqueta
                        if buscar_campo(subcampos, ruta) else ruta)}
            for ruta in columnas]
        datos["elemento"] = elemento
        datos["duplicable"] = isinstance(campo, (E.ListaObjetos,
                                                 E.MapaObjetos))
        datos["con_nombre"] = isinstance(campo, (E.Mapa, E.MapaObjetos))
    return datos


_registrar(E.PROYECTO)
