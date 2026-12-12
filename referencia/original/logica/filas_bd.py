"""Filas de una tabla: qué se muestra, qué se ofrece y qué se manda.

El SQL está en `motores_bd`; este módulo decide cómo se ve un valor en la
lista, qué puede usar cada columna al agregar o editar una fila (el valor
escrito, NULL o su predeterminado), qué valores se mandan al servidor y los
textos de la pantalla.

Los valores se leen y se escriben como texto, en la misma forma en que el
motor los acepta de vuelta. NULL es None, nunca la palabra "NULL": una
columna puede contener ese texto sin ser nula.
"""

import motores_bd
from motores_bd import PRED_NULO, PRED_VALOR, SIN_PRED

# Caracteres de un valor que se muestran en la lista; el resto se ve al
# editar la fila.
LARGO_VISIBLE = 200

TIPOS_TEXTO_LARGO = {"text", "tinytext", "mediumtext", "longtext", "json",
                     "jsonb", "xml"}

# Lo que se puede usar en cada campo. None: la columna la calcula el motor.
CALCULADA = None
MODOS = {PRED_VALOR: "Valor escrito", PRED_NULO: "NULL",
         SIN_PRED: "Valor predeterminado", CALCULADA: "Lo calcula el motor"}

NOTA_BINARIAS = ("Las columnas binarias se muestran en hexadecimal (0x...). "
                 "Para escribir en ellas use el mismo formato.")

SIN_FILAS_AFECTADAS = ("El servidor no cambió ninguna fila. Puede que los "
                       "valores fueran los mismos, o que otra persona haya "
                       "modificado o eliminado la fila. La lista se volverá "
                       "a cargar.")


def texto_visible(valor):
    """Un valor tal como se ve en la lista: en una línea y recortado."""
    if valor is None:
        return "(NULL)"
    texto = valor[:LARGO_VISIBLE + 1].replace("\n", " ")
    if len(texto) > LARGO_VISIBLE:
        texto = texto[:LARGO_VISIBLE] + "…"
    return texto


def es_largo(columna, original):
    """Si el campo necesita varias líneas para editarse cómodo."""
    return (columna.get("tipo_base") in TIPOS_TEXTO_LARGO
            or (original is not None and "\n" in original))


def hay_binarias(motor, columnas):
    return isinstance(motor, motores_bd.MySQL) and any(
        motor.es_binaria(c) for c in columnas)


# --- Qué se puede usar en cada campo ------------------------------------

def modos(columna, editando):
    """Las claves de lo que se ofrece para la columna, en orden."""
    if columna.get("solo_lectura"):
        return [CALCULADA]
    claves = [PRED_VALOR]
    if columna["nulo"]:
        claves.append(PRED_NULO)
    if not editando:
        claves.append(SIN_PRED)
    return claves


def modo_inicial(columna, original, editando):
    """Lo que viene elegido al abrir el formulario de la fila."""
    claves = modos(columna, editando)
    if claves == [CALCULADA]:
        return CALCULADA
    if editando:
        return PRED_NULO if original is None else PRED_VALOR
    # Al agregar se propone el predeterminado siempre que la columna lo
    # tenga, se genere sola o admita NULL; si no, hay que escribir algo.
    if (columna["auto"] or columna["nulo"] or
            columna.get("pred_modo", SIN_PRED) != SIN_PRED):
        return SIN_PRED
    return PRED_VALOR


def valores(columnas, entradas, fila=None):
    """Nombre de columna -> texto o None (NULL), lo que se manda al servidor.

    `entradas` es, por columna y en el mismo orden, (modo, texto escrito).
    Al agregar (sin `fila`), las columnas con su predeterminado no
    aparecen. Al editar, solo aparecen las que cambiaron.
    """
    resultado = {}
    for indice, (modo, texto) in enumerate(entradas):
        if modo is CALCULADA or modo == SIN_PRED:
            continue
        valor = None if modo == PRED_NULO else texto
        if fila is not None and valor == fila["valores"][indice]:
            continue
        resultado[columnas[indice]["nombre"]] = valor
    return resultado


# --- Textos ------------------------------------------------------------------

def descripcion_fila(columnas, fila):
    """Unas pocas columnas para que la confirmación diga de qué fila se trata."""
    indices = [i for i, c in enumerate(columnas) if c["clave"]]
    if not indices:
        indices = list(range(min(3, len(columnas))))
    return ", ".join(columnas[i]["nombre"] + " = " +
                     texto_visible(fila["valores"][i]) for i in indices)


def pregunta_eliminar(columnas, fila):
    return ("¿Está seguro de que desea eliminar esta fila?\n\n" +
            descripcion_fila(columnas, fila) +
            "\n\nEsta acción no se puede deshacer.")


def resumen(motor, columnas, filas, hay_mas, aviso=""):
    partes = [aviso] if aviso else []
    if hay_mas:
        partes.append("Se muestran las primeras " +
                      str(motores_bd.LIMITE_FILAS) + " filas.")
    elif not filas:
        partes.append("La tabla está vacía.")
    else:
        partes.append("1 fila." if len(filas) == 1
                      else str(len(filas)) + " filas.")
    if (not any(c["clave"] for c in columnas) and
            isinstance(motor, motores_bd.MySQL)):
        partes.append("La tabla no tiene clave primaria: cada fila se "
                      "identifica por el valor de todas sus columnas, y "
                      "si hay filas idénticas se modificará solo una.")
    return " ".join(partes)
