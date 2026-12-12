"""Apertura de la conexión SSH.

Se autentica con una contraseña o con una llave. La llave puede ser un
archivo del disco de esta máquina (el de unas credenciales guardadas) o
llegar subida desde el navegador; en ese caso nunca se escribe en el disco,
así que aquí se la acepta también como texto.
"""

import io

import paramiko

# Segundos de inactividad tras los que se manda un paquete de mantenimiento.
# Los NAT suelen olvidar una conexión callada al minuto o los cinco minutos,
# así que 30 segundos queda cómodamente por debajo del más corto.
KEEPALIVE_INTERVAL = 30

# Tiempo máximo para establecer la conexión TCP y completar la autenticación.
# Sin él, un servidor que no contesta deja la petición colgada minutos.
TIMEOUT_CONEXION = 20

# Tipos de llave que se prueban, en orden, cuando llega el contenido de una.
_TIPOS_LLAVE = (paramiko.Ed25519Key, paramiko.ECDSAKey, paramiko.RSAKey)


class LlaveInvalida(Exception):
    """El contenido no es una llave privada que paramiko sepa leer."""


def leer_llave(texto, frase=None):
    """Convierte el contenido de un archivo de llave privada en una PKey.

    `frase` es la contraseña de la llave, si está cifrada. Lanza
    LlaveInvalida con un texto para el usuario si no se puede leer.
    """
    frase = frase or None
    necesita_frase = False
    for tipo in _TIPOS_LLAVE:
        try:
            return tipo.from_private_key(io.StringIO(texto), password=frase)
        except paramiko.PasswordRequiredException:
            necesita_frase = True
        except (paramiko.SSHException, ValueError, TypeError):
            # No es de este tipo, o la frase no la abre: se prueba el siguiente.
            continue
    if necesita_frase and not frase:
        raise LlaveInvalida("La llave está protegida: escriba su frase de paso")
    if frase:
        raise LlaveInvalida("No se pudo abrir la llave: la frase de paso no "
                            "es correcta o el archivo no es una llave privada")
    raise LlaveInvalida("El archivo no es una llave privada SSH reconocible")


def conectar(servidor, puerto, usuario, password=None, key_filename=None,
             pkey=None, passphrase=None):
    """Abre la conexión y la deja con keepalive. Devuelve el SSHClient.

    Se indica una sola forma de autenticarse: `password`, `key_filename` (una
    llave en el disco) o `pkey` (una llave ya leída con `leer_llave`). Los
    fallos salen como las excepciones de paramiko o de socket.

    Solo se usa lo indicado: paramiko no prueba las llaves del agente ni las
    de ~/.ssh de esta máquina, porque quien se conecta desde otro equipo no
    es necesariamente su dueño.
    """
    cliente = paramiko.SSHClient()
    cliente.set_missing_host_key_policy(paramiko.AutoAddPolicy())
    try:
        cliente.connect(servidor, port=puerto, username=usuario,
                        password=password, key_filename=key_filename,
                        pkey=pkey, passphrase=passphrase,
                        timeout=TIMEOUT_CONEXION,
                        auth_timeout=TIMEOUT_CONEXION,
                        banner_timeout=TIMEOUT_CONEXION,
                        allow_agent=False, look_for_keys=False)
    except Exception:
        cliente.close()
        raise

    # Entre un comando y el siguiente la conexión no lleva tráfico, y ese
    # silencio la mata por dos lados: el NAT del medio descarta su entrada de
    # la tabla sin avisar a nadie, y el ClientAliveInterval del servidor da
    # la sesión por abandonada. El keepalive manda cada tanto un paquete que
    # el servidor ignora, solo para que la conexión nunca esté callada.
    cliente.get_transport().set_keepalive(KEEPALIVE_INTERVAL)
    return cliente
