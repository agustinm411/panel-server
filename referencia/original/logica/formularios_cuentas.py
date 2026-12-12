"""Formularios de usuarios y grupos: qué campos tienen y qué comando arman.

Cada formulario (alta y modificación de usuario, alta y modificación de
grupo) es una tabla declarativa: cada campo con contenido agrega su
parámetro y cada casilla marcada agrega su bandera. De eso salen el comando
que se ejecuta en el servidor y los errores que impiden ejecutarlo.

Es además una garantía: el navegador manda los valores de los campos, nunca
un comando, y el comando lo arma siempre este módulo en el servidor.

En una modificación solo va al comando lo que cambió respecto de los valores
con los que se abrió el formulario (`inicial`).
"""

import re
import shlex
from dataclasses import dataclass, field

NAME_RE = re.compile(r"^[a-z_][a-z0-9_-]*\$?$")

INVALIDO_USUARIO = ("Nombre de usuario inválido. Debe empezar con una letra "
                    "minúscula o guion bajo y contener solo minúsculas, "
                    "dígitos, guiones o guiones bajos.")
INVALIDO_GRUPO = ("Nombre de grupo inválido. Debe empezar con una letra "
                  "minúscula o guion bajo y contener solo minúsculas, "
                  "dígitos, guiones o guiones bajos.")


@dataclass(frozen=True)
class Formulario:
    titulo: str
    comando: str                 # ejecutable base, p. ej. "useradd"
    clave_nombre: str            # campo que va como argumento posicional
    # (etiqueta, clave, parámetro; None = fuera del comando)
    campos: tuple
    # (bandera, etiqueta, bandera incompatible)
    banderas: tuple = ()
    banderas_iniciales: tuple = ()
    solo_lectura: tuple = ()
    numericos: dict = field(default_factory=dict)   # clave -> error
    mensaje_requerido: str = "El nombre es obligatorio"
    mensaje_invalido: str = INVALIDO_USUARIO

    def claves(self):
        return [clave for _, clave, _ in self.campos]


USUARIO_NUEVO = Formulario(
    titulo="Agregar usuario",
    comando="useradd",
    clave_nombre="username",
    campos=(
        ("Nombre de usuario:", "username", None),
        ("UID:", "uid", "-u"),
        ("Directorio personal:", "home", "-d"),
        ("Shell:", "shell", "-s"),
        ("Comentario:", "comment", "-c"),
        ("Expiración (AAAA-MM-DD):", "expire", "-e"),
    ),
    banderas=(
        ("-m", "Crear el directorio personal", "-M"),
        ("-M", "No crear el directorio personal", "-m"),
        ("-r", "Cuenta de sistema", None),
        ("-U", "Crear un grupo con el mismo nombre", "-N"),
        ("-N", "No crear un grupo propio", "-U"),
        ("-o", "Permitir un UID duplicado", None),
    ),
    # Casi siempre se quiere el directorio personal creado
    banderas_iniciales=("-m",),
    numericos={"uid": "El UID debe ser un número entero"},
    mensaje_requerido="El nombre de usuario es obligatorio",
)

# El usuario a modificar va como argumento posicional y no se edita: para
# renombrarlo está el campo "Nuevo nombre", que se traduce a -l.
USUARIO_MODIFICAR = Formulario(
    titulo="Modificar usuario",
    comando="usermod",
    clave_nombre="username",
    campos=(
        ("Usuario:", "username", None),
        ("Nuevo nombre:", "newname", "-l"),
        ("UID:", "uid", "-u"),
        ("Directorio personal:", "home", "-d"),
        ("Shell:", "shell", "-s"),
        ("Comentario:", "comment", "-c"),
        ("Expiración (AAAA-MM-DD):", "expire", "-e"),
    ),
    banderas=(
        ("-a", "Agregar a los grupos en vez de reemplazarlos", None),
        ("-m", "Mover el contenido del directorio personal", None),
        ("-L", "Bloquear la cuenta", "-U"),
        ("-U", "Desbloquear la cuenta", "-L"),
        ("-o", "Permitir un UID duplicado", None),
    ),
    solo_lectura=("username",),
    numericos={"uid": "El UID debe ser un número entero"},
    mensaje_requerido="No hay ningún usuario seleccionado",
)

GRUPO_NUEVO = Formulario(
    titulo="Agregar grupo",
    comando="groupadd",
    clave_nombre="groupname",
    campos=(
        ("Nombre del grupo:", "groupname", None),
        ("GID:", "gid", "-g"),
    ),
    banderas=(
        ("-r", "Grupo de sistema", None),
        ("-f", "No fallar si el grupo ya existe", None),
        ("-o", "Permitir un GID duplicado", None),
    ),
    numericos={"gid": "El GID debe ser un número entero"},
    mensaje_requerido="El nombre del grupo es obligatorio",
    mensaje_invalido=INVALIDO_GRUPO,
)

# Igual que en usuarios: el grupo va como argumento y "Nuevo nombre" es -n.
GRUPO_MODIFICAR = Formulario(
    titulo="Modificar grupo",
    comando="groupmod",
    clave_nombre="groupname",
    campos=(
        ("Grupo:", "groupname", None),
        ("Nuevo nombre:", "newname", "-n"),
        ("GID:", "gid", "-g"),
    ),
    banderas=(
        ("-o", "Permitir un GID duplicado", None),
    ),
    solo_lectura=("groupname",),
    numericos={"gid": "El GID debe ser un número entero"},
    mensaje_requerido="No hay ningún grupo seleccionado",
    mensaje_invalido=INVALIDO_GRUPO,
)


# --- Banderas y comando ---------------------------------------------------

def normalizar_banderas(formulario, marcadas):
    """Las banderas marcadas que valen, en el orden del formulario.

    Hace lo mismo que la página cuando se marca una casilla: la bandera
    incompatible con una marcada queda desmarcada. Así un pedido que llegue
    con las dos (desde la web, por ejemplo) se resuelve igual.
    """
    marcadas = set(marcadas)
    conocidas = [b for b, _, _ in formulario.banderas]
    for bandera, _, conflicto in formulario.banderas:
        if conflicto is not None and conflicto in marcadas:
            marcadas.discard(bandera)
    return [b for b in conocidas if b in marcadas]


def limpiar(formulario, valores):
    """Los valores de los campos del formulario, sin espacios alrededor."""
    return {clave: str(valores.get(clave, "") or "").strip()
            for clave in formulario.claves()}


def partes(formulario, valores, inicial, marcadas, extra=()):
    """Banderas marcadas y campos modificados. Vacío = nada que hacer."""
    valores = limpiar(formulario, valores)
    resultado = list(normalizar_banderas(formulario, marcadas))
    for _, clave, parametro in formulario.campos:
        if parametro is None:
            continue
        valor = valores[clave]
        if valor != (inicial or {}).get(clave, ""):
            resultado.extend([parametro, shlex.quote(valor)])
    return resultado + list(extra)


def comando(formulario, valores, inicial, marcadas, extra=()):
    lista = [formulario.comando] + partes(formulario, valores, inicial,
                                          marcadas, extra)
    nombre = limpiar(formulario, valores)[formulario.clave_nombre]
    if nombre:
        lista.append(shlex.quote(nombre))
    return " ".join(lista)


def validar_base(formulario, valores):
    """Nombre obligatorio y válido, y campos numéricos. None si está bien."""
    valores = limpiar(formulario, valores)
    nombre = valores[formulario.clave_nombre]
    if not nombre:
        return formulario.mensaje_requerido
    if not NAME_RE.match(nombre):
        return formulario.mensaje_invalido
    for clave, mensaje in formulario.numericos.items():
        valor = valores[clave]
        if valor and not valor.isdigit():
            return mensaje
    return None


# --- Usuarios ---------------------------------------------------------------

def separar(texto):
    """"a, b,c" -> ["a", "b", "c"]."""
    return [p.strip() for p in (texto or "").split(",") if p.strip()]


def partes_grupos(primario, secundarios, inicial):
    """-g y -G, solo si cambiaron respecto de `inicial`."""
    resultado = []
    inicial = inicial or {}
    if primario and primario != inicial.get("group", ""):
        resultado.extend(["-g", shlex.quote(primario)])
    secundarios = sorted(secundarios)
    if secundarios != sorted(separar(inicial.get("groups", ""))):
        resultado.extend(["-G", shlex.quote(",".join(secundarios))])
    return resultado


def validar_usuario(formulario, valores, inicial, marcadas, primario,
                    secundarios, clave, repetida):
    """Los errores de un formulario de usuario, alta o modificación."""
    error = validar_base(formulario, valores)
    if error:
        return error
    if clave != repetida:
        return "Las contraseñas no coinciden"

    marcadas = normalizar_banderas(formulario, marcadas)
    if formulario is USUARIO_NUEVO:
        # -U crea un grupo con el nombre del usuario: no tiene sentido pedirlo
        # y a la vez elegir otro grupo primario.
        if "-U" in marcadas and primario:
            return ("No marque un grupo primario si pidió crear un grupo con "
                    "el mismo nombre del usuario (-U)")
        return None

    valores = limpiar(formulario, valores)
    nuevo = valores.get("newname", "")
    if nuevo and not NAME_RE.match(nuevo):
        return formulario.mensaje_invalido

    lista = partes(formulario, valores, inicial, marcadas,
                   partes_grupos(primario, secundarios, inicial))
    # Dependencias que usermod rechazaría con un error poco claro
    if "-a" in marcadas:
        if "-G" not in lista:
            return ("La opción -a solo se puede usar junto con un cambio "
                    "de grupos secundarios")
        if not secundarios:
            return ("Marque al menos un grupo secundario: con -a y ninguno "
                    "marcado no se agrega nada")
    if "-m" in marcadas and "-d" not in lista:
        return ("La opción -m solo se puede usar junto con un cambio de "
                "directorio personal")
    if not lista and not clave:
        return "No hay ningún cambio que aplicar"
    return None


def nombre_final(valores, clave_nombre):
    """Nombre con el que queda la cuenta o el grupo tras renombrarlo."""
    return (str(valores.get("newname", "") or "").strip()
            or str(valores.get(clave_nombre, "") or "").strip())


# --- Grupos -----------------------------------------------------------------

def validar_grupo(formulario, valores, inicial, marcadas, miembros):
    """Los errores de un formulario de grupo, alta o modificación."""
    error = validar_base(formulario, valores)
    if error or formulario is GRUPO_NUEVO:
        return error

    valores = limpiar(formulario, valores)
    nuevo = valores.get("newname", "")
    if nuevo and not NAME_RE.match(nuevo):
        return formulario.mensaje_invalido
    cambian = sorted(miembros) != sorted(separar((inicial or {}).get("members", "")))
    if not partes(formulario, valores, inicial, marcadas) and not cambian:
        return "No hay ningún cambio que aplicar"
    return None
