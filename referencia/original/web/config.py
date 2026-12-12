"""Dónde guarda la interfaz web lo suyo, y cuánto duran las cosas.

Todo va en el perfil del usuario de Windows, junto al archivo de
credenciales guardadas (ver `credenciales.carpeta`), en una subcarpeta
propia.
"""

import os

import credenciales

# Una sesión web sin actividad durante este tiempo se cierra, y con ella la
# conexión SSH que tuviera abierta.
INACTIVIDAD_MAXIMA = 30 * 60

# Aunque se use sin pausa, una sesión no dura más que esto.
DURACION_MAXIMA = 12 * 60 * 60

# Tamaño máximo de un archivo que se abre en el editor del navegador. Más
# que eso no se edita cómodamente en un cuadro de texto: se descarga.
MAXIMO_EDITABLE = 2 * 1024 * 1024

PUERTO_LOCAL = 8765
PUERTO_RED = 8443


def carpeta():
    ruta = os.path.join(credenciales.carpeta(), "web")
    os.makedirs(ruta, exist_ok=True)
    return ruta


def ruta_usuarios():
    return os.path.join(carpeta(), "usuarios.json")


def ruta_certificado():
    return os.path.join(carpeta(), "certificado.pem")


def ruta_llave_certificado():
    return os.path.join(carpeta(), "llave.pem")
