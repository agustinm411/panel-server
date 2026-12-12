"""Tablas y columnas de una base de datos: validación y presentación.

El SQL de cada motor está en `motores_bd`; este módulo decide si una columna
o una tabla es válida, qué combinaciones de opciones acepta el motor y cómo
se muestra una columna en la lista de estructura.

Las validaciones devuelven el mensaje y la clave del campo culpable
("nombre", "tipo", "valor" o "modo"); la página sabe qué control es cada
uno y le pone el foco.
"""

import motores_bd
from logica.bases_datos import con_aviso
from motores_bd import PRED_EXPR, PRED_NULO, PRED_VALOR, SIN_PRED


COLUMNA_VACIA = {"nombre": "", "tipo": "", "nulo": True, "clave": False,
                 "auto": False, "pred_modo": SIN_PRED, "pred_valor": ""}


def fila_columna(motor, columna):
    """Cómo se ve una columna en las listas de estructura."""
    extra = columna.get("extra")
    if extra is None:
        extra = "autoincremental" if columna.get("auto") else ""
    return (columna["nombre"], columna["tipo"],
            "Sí" if columna["nulo"] else "No",
            "Primaria" if columna["clave"] else "",
            motor.texto_predeterminado(columna), extra)


def nombres_columnas(columnas):
    return [c["nombre"] for c in columnas]


# --- Tablas ---------------------------------------------------------------



def nombres_tablas(tablas):
    return [t.nombre for t in tablas]


def resumen_tablas(tablas, aviso=""):
    cantidad = len(tablas)
    texto = ("La base de datos no tiene tablas." if cantidad == 0 else
             "1 tabla." if cantidad == 1 else str(cantidad) + " tablas.")
    return con_aviso(aviso, texto)


def resumen_columnas(columnas, aviso=""):
    texto = ("1 columna." if len(columnas) == 1
             else str(len(columnas)) + " columnas.")
    return con_aviso(aviso, texto)


def validar_tabla_nueva(motor, nombre, existentes, columnas):
    """(error, campo) si la tabla no se puede crear; (None, None) si sí."""
    error = motores_bd.validar_nombre(nombre, "La tabla", motor.MAX_NOMBRE)
    if error is None and nombre in existentes:
        error = "Ya existe una tabla llamada «" + nombre + "»."
    if error:
        return error, "nombre"
    if not columnas:
        return "La tabla necesita al menos una columna.", None
    return None, None


def sql_crear_tabla(motor, bd, nombre, columnas):
    return motor.sql_crear_tabla(motor.tabla_nueva(bd, nombre), columnas)


def validar_renombre(motor, actual, nuevo):
    """(cambia, error): si hay algo que hacer y, si no vale, por qué."""
    if nuevo == actual:
        return False, None
    return True, motores_bd.validar_nombre(nuevo, "La tabla", motor.MAX_NOMBRE)


def tabla_renombrada(tabla, nuevo):
    return motores_bd.Tabla(tabla.esquema, nuevo, tabla.filas)


# --- Columnas -------------------------------------------------------------



def usa_valor(modo):
    """Si el modo del predeterminado necesita un valor escrito."""
    return modo in (PRED_VALOR, PRED_EXPR)


def armar_columna(original, nombre, tipo, nulo, clave, auto, modo, valor):
    """La columna tal como quedó, conservando lo que el formulario no toca."""
    return dict(original,
                nombre=nombre.strip(),
                tipo=tipo.strip(),
                nulo=nulo,
                clave=clave,
                auto=auto,
                pred_modo=modo,
                pred_valor=valor if usa_valor(modo) else "")


def validar_columna(motor, columna, original, existentes, modificar):
    """(error, campo) si la columna no vale; (None, None) si vale.

    `existentes` son los nombres de las otras columnas de la tabla.
    """
    nombre = columna["nombre"]
    if modificar and nombre == original["nombre"]:
        error = None      # un nombre que ya existía se respeta tal cual
    else:
        error = motores_bd.validar_nombre(nombre, "La columna",
                                          motor.MAX_NOMBRE)
    if error:
        return error, "nombre"
    if nombre in existentes:
        return "Ya hay una columna llamada «" + nombre + "».", "nombre"

    if columna["tipo"] != original["tipo"] or not columna["tipo"]:
        error = motores_bd.validar_fragmento(columna["tipo"], "El tipo")
        if error:
            return error, "tipo"

    if columna["pred_modo"] == PRED_EXPR:
        error = motores_bd.validar_fragmento(columna["pred_valor"],
                                             "La expresión")
        if error:
            return error, "valor"
    if columna["pred_modo"] == PRED_NULO and not columna["nulo"]:
        return ("Una columna que no admite NULL no puede tener NULL como "
                "valor predeterminado.", "modo")
    return None, None


def encabezado_modificar(original, nueva):
    """Lo que se le dice al usuario antes de modificar una columna."""
    if nueva["tipo"] != original["tipo"]:
        return ("Se cambiará el tipo de la columna. Si los datos "
                "actuales no caben en el tipo nuevo, el servidor "
                "rechazará el cambio o los recortará. SQL:")
    return "Se modificará la columna con este SQL:"


def encabezado_eliminar_columna(columna):
    return ("Se eliminará la columna «" + columna["nombre"] +
            "» con todos sus datos. Esta acción no se puede deshacer. SQL:")
