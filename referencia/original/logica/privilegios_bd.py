"""Usuarios del motor y sus privilegios sobre una base: decisiones y textos.

El SQL está en `motores_bd`; este módulo sabe qué privilegios se otorgan y
cuáles se quitan al aplicar, cómo se pregunta y cómo se valida un usuario
nuevo.
"""

AYUDA_HOST = ("localhost: solo desde el propio servidor. %: desde cualquier "
              "equipo. También puede escribir una dirección IP o un nombre.")

HOSTS_SUGERIDOS = ["localhost", "%", "127.0.0.1"]


def nombres(motor):
    return [p for p, _ in motor.PRIVILEGIOS]


def originales(motor, actuales):
    """Los privilegios de la lista que el usuario tiene ahora."""
    return set(actuales) & set(nombres(motor))


def cambios(marcados, originales_):
    """(agregar, quitar) para pasar de lo que tiene a lo marcado."""
    marcados = set(marcados)
    return marcados - originales_, originales_ - marcados


def pregunta_aplicar(motor, etiqueta, bd, agregar, quitar):
    orden = nombres(motor)
    partes = []
    if agregar:
        partes.append("Se otorgarán: " +
                      ", ".join(p for p in orden if p in agregar) + ".")
    if quitar:
        partes.append("Se quitarán: " +
                      ", ".join(p for p in orden if p in quitar) + ".")
    return ("Privilegios de " + etiqueta + " sobre «" + bd + "»:\n\n" +
            "\n".join(partes) + "\n\n¿Continuar?")


def resumen(etiqueta, cantidad, aviso=""):
    texto = (etiqueta + " no tiene privilegios sobre esta base."
             if cantidad == 0 else
             etiqueta + " tiene " + str(cantidad) +
             (" privilegio." if cantidad == 1 else " privilegios."))
    return (aviso + " " if aviso else "") + texto


def etiqueta_usuario(nombre, host):
    return nombre + ("@" + host if host else "")


def validar_usuario_nuevo(motor, nombre, host, clave, confirmacion,
                          existentes):
    """(error, campo) si el usuario no se puede crear; (None, None) si sí.

    `campo` es "nombre", "host", "clave" o "confirmacion". `host` es None
    en los motores que no lo usan.
    """
    error = motor.validar_usuario(nombre)
    if error:
        return error, "nombre"
    if host is not None:
        error = motor.validar_host(host)
        if error:
            return error, "host"
    if (nombre, host) in existentes:
        return "Ese usuario ya existe.", "nombre"
    if not clave:
        return "Escriba una contraseña.", "clave"
    if clave != confirmacion:
        return "Las contraseñas no coinciden.", "confirmacion"
    return None, None
