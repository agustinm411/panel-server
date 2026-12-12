"""Usuarios y grupos del servidor.

La lectura de passwd y group y las operaciones son las de
`logica.usuarios.UserManager`; los comandos se arman con
`logica.formularios_cuentas`.

El navegador manda los valores de los campos y las casillas marcadas, nunca
un comando. Y en una modificación, los valores "de antes" (lo que no cambió
no se manda a usermod) se vuelven a leer del servidor en el momento de
aplicar, no se toman de lo que diga la página.
"""

from fastapi import APIRouter, Request
from pydantic import BaseModel

from logica import formularios_cuentas as cuentas
from logica.archivos import mensaje_fallo
from logica.usuarios import UserManager
from web.dependencias import ErrorApi, conexion

router = APIRouter(prefix="/api")

FORMULARIOS = {
    "usuario_nuevo": cuentas.USUARIO_NUEVO,
    "usuario_modificar": cuentas.USUARIO_MODIFICAR,
    "grupo_nuevo": cuentas.GRUPO_NUEVO,
    "grupo_modificar": cuentas.GRUPO_MODIFICAR,
}


def gestor(abierta):
    """Un UserManager con los datos recién leídos del servidor."""
    manager = UserManager(
        abierta.ssh_client,
        lambda cmd, stdin_text=None: abierta.correr(cmd, True,
                                                    stdin_text=stdin_text))
    manager.refresh()
    return manager


def describir_formulario(formulario):
    """La tabla del formulario, para que la página arme los controles."""
    return {
        "titulo": formulario.titulo,
        "campos": [{"etiqueta": e.rstrip(":"), "clave": c,
                    "solo_lectura": c in formulario.solo_lectura}
                   for e, c, _ in formulario.campos],
        "banderas": [{"bandera": b, "etiqueta": e, "conflicto": c,
                      "inicial": b in formulario.banderas_iniciales}
                     for b, e, c in formulario.banderas],
    }


def resultado_o_error(resultado, herramienta, exito):
    if resultado is None:
        # Nada que hacer (no debería pasar: la validación lo impide).
        raise ErrorApi(400, "No hay ningún cambio que aplicar")
    if not resultado.ok:
        raise ErrorApi(400, mensaje_fallo(resultado, herramienta), "fallo")
    return {"mensaje": exito}


# --- Listas y formularios ---------------------------------------------------

@router.get("/usuarios")
def listar(request: Request):
    manager = gestor(conexion(request))
    return {
        "usuarios": list(manager.users.values()),
        "grupos": manager.groups,
        "formularios": {clave: describir_formulario(f)
                        for clave, f in FORMULARIOS.items()},
    }


@router.get("/usuarios/formulario")
def formulario_usuario(request: Request, usuario: str):
    """Los valores actuales de la cuenta, para precargar Modificar."""
    manager = gestor(conexion(request))
    if usuario not in manager.users:
        raise ErrorApi(404, f"El usuario '{usuario}' ya no existe")
    return {"valores": manager.user_form_values(usuario),
            "grupos": manager.group_names()}


@router.get("/grupos/formulario")
def formulario_grupo(request: Request, grupo: str):
    manager = gestor(conexion(request))
    if grupo not in manager.group_names():
        raise ErrorApi(404, f"El grupo '{grupo}' ya no existe")
    return {"valores": manager.group_form_values(grupo),
            "usuarios": manager.user_names()}


# --- Vista previa -------------------------------------------------------------

class DatosFormulario(BaseModel):
    tipo: str = ""
    valores: dict = {}
    inicial: dict = {}
    banderas: list[str] = []
    primario: str = ""
    secundarios: list[str] = []
    miembros: list[str] = []
    clave: str = ""
    repetida: str = ""


def formulario_de(tipo):
    formulario = FORMULARIOS.get(tipo)
    if formulario is None:
        raise ErrorApi(400, "Formulario desconocido")
    return formulario


def armar(formulario, datos, inicial):
    """(comando, error) del formulario con esos datos."""
    if formulario in (cuentas.USUARIO_NUEVO, cuentas.USUARIO_MODIFICAR):
        extra = cuentas.partes_grupos(datos.primario, datos.secundarios,
                                      inicial)
        error = cuentas.validar_usuario(
            formulario, datos.valores, inicial, datos.banderas,
            datos.primario, datos.secundarios, datos.clave, datos.repetida)
    else:
        extra = ()
        error = cuentas.validar_grupo(formulario, datos.valores, inicial,
                                      datos.banderas, datos.miembros)
    return (cuentas.comando(formulario, datos.valores, inicial,
                            datos.banderas, extra), error)


@router.post("/usuarios/vista-previa")
def vista_previa(datos: DatosFormulario, request: Request):
    """El comando que se ejecutaría, para la vista previa del formulario.

    Es solo para mostrar: usa los valores de antes que manda la página, para
    no leer passwd y group en cada tecla. Al aplicar se vuelven a leer.
    """
    conexion(request)
    formulario = formulario_de(datos.tipo)
    comando, error = armar(formulario, datos, datos.inicial)
    return {"comando": comando, "error": error}


# --- Usuarios -------------------------------------------------------------------

def inicial_usuario(manager, datos):
    """Valores actuales de la cuenta que se modifica, leídos del servidor."""
    nombre = str(datos.valores.get("username", "")).strip()
    if nombre not in manager.users:
        raise ErrorApi(404, f"El usuario '{nombre}' ya no existe")
    return manager.user_form_values(nombre)


@router.post("/usuarios")
def crear_usuario(datos: DatosFormulario, request: Request):
    manager = gestor(conexion(request))
    formulario = cuentas.USUARIO_NUEVO
    cmd, error = armar(formulario, datos, {})
    if error:
        raise ErrorApi(400, error, "validacion")
    nombre = cuentas.limpiar(formulario, datos.valores)["username"]
    return resultado_o_error(
        manager.create_user(cmd, nombre, datos.clave), "useradd",
        f"Usuario '{nombre}' creado correctamente")


@router.post("/usuarios/modificar")
def modificar_usuario(datos: DatosFormulario, request: Request):
    manager = gestor(conexion(request))
    formulario = cuentas.USUARIO_MODIFICAR
    inicial = inicial_usuario(manager, datos)
    # El nombre de la cuenta no se edita: se toma del servidor.
    datos.valores["username"] = inicial["username"]
    cmd, error = armar(formulario, datos, inicial)
    if error:
        raise ErrorApi(400, error, "validacion")
    extra = cuentas.partes_grupos(datos.primario, datos.secundarios, inicial)
    # Sin parámetros no hay nada que pedirle a usermod: puede que el único
    # cambio sea la contraseña.
    if not cuentas.partes(formulario, datos.valores, inicial, datos.banderas,
                          extra):
        cmd = None
    nuevo = cuentas.nombre_final(datos.valores, "username")
    return resultado_o_error(
        manager.update_user(cmd, nuevo, datos.clave), "usermod",
        f"Usuario '{inicial['username']}' modificado correctamente")


@router.get("/usuarios/aviso-eliminar")
def aviso_eliminar_usuario(request: Request, usuario: str):
    manager = gestor(conexion(request))
    if usuario not in manager.users:
        raise ErrorApi(404, f"El usuario '{usuario}' ya no existe")
    return {"mensaje": manager.delete_user_warning(usuario),
            "home": manager.home(usuario)}


class DatosEliminarUsuario(BaseModel):
    usuario: str
    borrar_home: bool = False


@router.post("/usuarios/eliminar")
def eliminar_usuario(datos: DatosEliminarUsuario, request: Request):
    manager = gestor(conexion(request))
    if datos.usuario not in manager.users:
        raise ErrorApi(404, f"El usuario '{datos.usuario}' ya no existe")
    return resultado_o_error(
        manager.delete_user(datos.usuario, datos.borrar_home), "userdel",
        f"Usuario '{datos.usuario}' eliminado correctamente")


# --- Grupos -----------------------------------------------------------------------

@router.post("/grupos")
def crear_grupo(datos: DatosFormulario, request: Request):
    manager = gestor(conexion(request))
    formulario = cuentas.GRUPO_NUEVO
    cmd, error = armar(formulario, datos, {})
    if error:
        raise ErrorApi(400, error, "validacion")
    nombre = cuentas.limpiar(formulario, datos.valores)["groupname"]
    return resultado_o_error(
        manager.create_group(cmd, nombre, sorted(datos.miembros)), "groupadd",
        f"Grupo '{nombre}' creado correctamente")


@router.post("/grupos/modificar")
def modificar_grupo(datos: DatosFormulario, request: Request):
    manager = gestor(conexion(request))
    formulario = cuentas.GRUPO_MODIFICAR
    nombre = str(datos.valores.get("groupname", "")).strip()
    if nombre not in manager.group_names():
        raise ErrorApi(404, f"El grupo '{nombre}' ya no existe")
    inicial = manager.group_form_values(nombre)
    cmd, error = armar(formulario, datos, inicial)
    if error:
        raise ErrorApi(400, error, "validacion")
    # Sin parámetros no hay nada que pedirle a groupmod: puede que el único
    # cambio sean los miembros.
    if not cuentas.partes(formulario, datos.valores, inicial, datos.banderas):
        cmd = None
    miembros = sorted(datos.miembros)
    if miembros == sorted(cuentas.separar(inicial["members"])):
        miembros = None
    nuevo = cuentas.nombre_final(datos.valores, "groupname")
    return resultado_o_error(
        manager.update_group(cmd, nuevo, miembros), "groupmod",
        f"Grupo '{nombre}' modificado correctamente")


@router.get("/grupos/aviso-eliminar")
def aviso_eliminar_grupo(request: Request, grupo: str):
    manager = gestor(conexion(request))
    if grupo not in manager.group_names():
        raise ErrorApi(404, f"El grupo '{grupo}' ya no existe")
    return {"mensaje": manager.delete_group_warning(grupo)}


class DatosEliminarGrupo(BaseModel):
    grupo: str


@router.post("/grupos/eliminar")
def eliminar_grupo(datos: DatosEliminarGrupo, request: Request):
    manager = gestor(conexion(request))
    if datos.grupo not in manager.group_names():
        raise ErrorApi(404, f"El grupo '{datos.grupo}' ya no existe")
    return resultado_o_error(manager.delete_group(datos.grupo), "groupdel",
                             f"Grupo '{datos.grupo}' eliminado correctamente")
