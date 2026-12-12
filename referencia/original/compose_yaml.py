"""Escritura del archivo Compose y comprobaciones entre campos.

El modelo es un diccionario con la misma forma que el YAML: diccionarios,
listas, cadenas, números y booleanos.

El generador es propio y pequeño a propósito: el modelo solo tiene esos
tipos, así que no hace falta una librería. Todas las cadenas se escriben
entre comillas dobles. YAML interpreta a su manera muchos valores sin
comillas: `22:22` puede leerse como un número en base 60, `yes` u `on` como
true, `010` como octal. Con comillas, lo que se escribió es lo que llega.
"""

import json
import re

# Claves que se pueden escribir sin comillas. Las palabras de la lista YAML
# las leería como booleanos o nulos.
_CLAVE_SIMPLE = re.compile(r"[A-Za-z_][A-Za-z0-9_.\-/]*")
_RESERVADAS = {"y", "n", "yes", "no", "true", "false", "on", "off", "null",
               "~"}

SANGRIA = "  "


def _escalar(valor):
    if isinstance(valor, bool):
        return "true" if valor else "false"
    if isinstance(valor, (int, float)):
        return repr(valor)
    # json.dumps produce una cadena entre comillas dobles con los escapes
    # que YAML también entiende.
    return json.dumps(str(valor), ensure_ascii=False)


def _clave(clave):
    clave = str(clave)
    if _CLAVE_SIMPLE.fullmatch(clave) and clave.lower() not in _RESERVADAS:
        return clave
    return json.dumps(clave, ensure_ascii=False)


def _lineas(valor, nivel):
    sangria = SANGRIA * nivel
    lineas = []

    if isinstance(valor, dict):
        for clave, hijo in valor.items():
            prefijo = sangria + _clave(clave) + ":"
            if isinstance(hijo, dict) and not hijo:
                lineas.append(prefijo + " {}")
            elif isinstance(hijo, list) and not hijo:
                lineas.append(prefijo + " []")
            elif isinstance(hijo, (dict, list)):
                lineas.append(prefijo)
                lineas.extend(_lineas(hijo, nivel + 1))
            else:
                lineas.append(prefijo + " " + _escalar(hijo))

    elif isinstance(valor, list):
        for hijo in valor:
            if isinstance(hijo, (dict, list)) and hijo:
                # El primer renglón del hijo va en la misma línea que el
                # guion; "- " ocupa lo mismo que un nivel de sangría.
                internas = _lineas(hijo, nivel + 1)
                internas[0] = sangria + "- " + internas[0].lstrip()
                lineas.extend(internas)
            elif isinstance(hijo, dict):
                lineas.append(sangria + "- {}")
            elif isinstance(hijo, list):
                lineas.append(sangria + "- []")
            else:
                lineas.append(sangria + "- " + _escalar(hijo))

    else:
        lineas.append(sangria + _escalar(valor))

    return lineas


def a_yaml(modelo):
    """El texto del archivo Compose."""
    return "\n".join(_lineas(modelo, 0)) + "\n"


# --- Comprobaciones entre campos -----------------------------------------

def _declarados(modelo, seccion):
    return set((modelo.get(seccion) or {}).keys())


def validar(modelo):
    """Errores que un campo solo no puede ver. Lista de textos, vacía si no hay."""
    errores = []
    servicios = modelo.get("services") or {}
    redes = _declarados(modelo, "networks") | {"default"}
    volumenes = _declarados(modelo, "volumes")
    secretos = _declarados(modelo, "secrets")
    configs = _declarados(modelo, "configs")

    if not servicios:
        errores.append("El proyecto necesita al menos un servicio.")

    for nombre, s in servicios.items():
        donde = f"Servicio «{nombre}»: "

        if "image" not in s and "build" not in s and "extends" not in s:
            errores.append(donde + "indique una imagen o una construcción "
                           "(build).")

        if s.get("network_mode") and s.get("networks"):
            errores.append(donde + "no se puede usar un modo de red y a la "
                           "vez elegir redes.")

        if s.get("container_name") and (
                (s.get("scale") or 1) > 1
                or ((s.get("deploy") or {}).get("replicas") or 1) > 1):
            errores.append(donde + "con un nombre de contenedor fijo solo "
                           "puede haber una réplica.")

        for red in s.get("networks") or {}:
            if red not in redes:
                errores.append(donde + f"usa la red «{red}», que no está "
                               "declarada en la pestaña Redes.")

        for montaje in s.get("volumes") or []:
            origen = montaje.get("source")
            if montaje.get("type") == "volume" and origen \
                    and origen not in volumenes:
                errores.append(donde + f"usa el volumen «{origen}», que no "
                               "está declarado en la pestaña Volúmenes.")
            if montaje.get("type") in ("bind", "npipe") and not origen:
                errores.append(donde + "un montaje de tipo "
                               f"{montaje['type']} necesita un origen.")

        for seccion, declarados, pestana in (
                ("secrets", secretos, "Secretos"),
                ("configs", configs, "Configs")):
            for ref in s.get(seccion) or []:
                if ref["source"] not in declarados:
                    errores.append(donde + f"usa «{ref['source']}», que no "
                                   f"está declarado en la pestaña {pestana}.")

        for secreto in (s.get("build") or {}).get("secrets") or []:
            if secreto not in secretos:
                errores.append(donde + f"la construcción usa el secreto "
                               f"«{secreto}», que no está declarado.")

        for dependencia in s.get("depends_on") or {}:
            if dependencia == nombre:
                errores.append(donde + "no puede depender de sí mismo.")
            elif dependencia not in servicios:
                errores.append(donde + f"depende de «{dependencia}», que no "
                               "es un servicio del proyecto.")

        for otro in (s.get("links") or []) + (s.get("volumes_from") or []):
            base = otro.split(":")[0]
            if base not in servicios:
                errores.append(donde + f"hace referencia a «{base}», que no "
                               "es un servicio del proyecto.")

        modo = s.get("network_mode") or ""
        if modo.startswith("service:") and modo[8:] not in servicios:
            errores.append(donde + f"el modo de red usa «{modo[8:]}», que no "
                           "es un servicio del proyecto.")

        reservas = ((s.get("deploy") or {}).get("resources") or {}) \
            .get("reservations") or {}
        for dispositivo in reservas.get("devices") or []:
            if "count" in dispositivo and "device_ids" in dispositivo:
                errores.append(donde + "un dispositivo reservado lleva "
                               "cantidad o IDs de dispositivo, no las dos "
                               "cosas.")

        test = (s.get("healthcheck") or {}).get("test")
        if s.get("healthcheck") and not test \
                and not s["healthcheck"].get("disable"):
            errores.append(donde + "la comprobación de salud necesita una "
                           "prueba.")

    # Un recurso externo ya existe: Compose no admite que se lo configure.
    for seccion, nombre_seccion, externo in (
            ("networks", "La red", "externa"),
            ("volumes", "El volumen", "externo"),
            ("secrets", "El secreto", "externo"),
            ("configs", "El config", "externo")):
        for nombre, recurso in (modelo.get(seccion) or {}).items():
            if recurso.get("external") and set(recurso) - {"external", "name"}:
                errores.append(f"{nombre_seccion} «{nombre}» es {externo}: "
                               "solo puede tener además un nombre.")
            if seccion in ("secrets", "configs") and not recurso.get("external"):
                origenes = [k for k in ("file", "environment") if recurso.get(k)]
                if len(origenes) != 1:
                    errores.append(f"{nombre_seccion} «{nombre}» necesita un "
                                   "archivo" + (" o una variable de entorno"
                                                if seccion == "secrets" else "")
                                   + ", o marcarse como externo.")

    return errores
