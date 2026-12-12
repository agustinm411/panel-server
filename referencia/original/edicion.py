"""El archivo que se guarda desde el editor, y cómo saber si alguien lo cambió.

El editor de la web manda el texto; el servidor lo deja en un archivo
temporal (la copia) y lo sube sobre el original. Antes de pisarlo compara la
firma del archivo del servidor (fecha y tamaño) con la que tenía cuando se
abrió: si no coincide, alguien lo cambió mientras se editaba y hay que
preguntar antes de guardar (ver `logica.archivos.conflicto`).

Aquí no hay red ni interfaz: el módulo solo lleva la cuenta.
"""

import posixpath


class Copia:
    """La copia local de un archivo del servidor, lista para subir."""

    def __init__(self, remoto, local, firma_remota):
        self.remoto = remoto
        self.local = local
        # Cómo estaba el archivo del servidor cuando se abrió en el editor.
        # Si al subir no coincide, alguien lo cambió mientras se editaba.
        self.firma_remota = firma_remota

    @property
    def nombre(self):
        return posixpath.basename(self.remoto)


def firma_remota(sftp, remoto):
    """Fecha y tamaño del archivo en el servidor; None si ya no existe."""
    try:
        datos = sftp.stat(remoto)
    except IOError:
        return None
    return datos.st_mtime, datos.st_size
