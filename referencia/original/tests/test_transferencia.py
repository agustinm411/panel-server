"""Bajada de carpetas con enlaces simbólicos (`transferencia.descargar`).

Usa un SFTP simulado en memoria que responde como OpenSSH: `stat` y
`normalize` siguen los enlaces, `listdir_attr` los describe como enlaces
(lstat), y leer una carpeta o resolver un enlace en bucle da "Failure".

    python -m unittest discover tests
"""

import os
import posixpath
import shutil
import stat
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import transferencia  # noqa: E402


class Atributos:
    def __init__(self, st_mode, st_size=0, filename=""):
        self.st_mode = st_mode
        self.st_size = st_size
        self.filename = filename


class SftpFalso:
    """`arbol` es {ruta: ("dir", None) | ("archivo", bytes) | ("enlace", destino)}."""

    def __init__(self, arbol, sin_permiso=()):
        self.arbol = arbol
        self.sin_permiso = set(sin_permiso)

    def _lstat(self, ruta):
        tipo, valor = self.arbol[ruta]
        if tipo == "dir":
            return Atributos(stat.S_IFDIR | 0o755)
        if tipo == "archivo":
            return Atributos(stat.S_IFREG | 0o644, len(valor))
        return Atributos(stat.S_IFLNK | 0o777)

    def normalize(self, ruta):
        partes = [p for p in ruta.split("/") if p]
        actual = "/"
        saltos = 0
        while partes:
            parte = partes.pop(0)
            if parte == "..":
                actual = posixpath.dirname(actual)
                continue
            if parte == ".":
                continue
            actual = posixpath.join(actual, parte)
            if actual not in self.arbol:
                raise FileNotFoundError(2, "No such file", ruta)
            tipo, valor = self.arbol[actual]
            if tipo == "enlace":
                saltos += 1
                if saltos > 40:
                    raise IOError("Failure")
                partes = [p for p in valor.split("/") if p] + partes
                actual = "/" if valor.startswith("/") else posixpath.dirname(actual)
        return actual

    def stat(self, ruta):
        real = self.normalize(ruta)
        if real in self.sin_permiso:
            raise PermissionError(13, "Permission denied", ruta)
        return self._lstat(real)

    def listdir_attr(self, ruta):
        real = self.normalize(ruta)
        entradas = []
        for otra in self.arbol:
            if otra != "/" and posixpath.dirname(otra) == real:
                atributos = self._lstat(otra)
                atributos.filename = posixpath.basename(otra)
                entradas.append(atributos)
        return entradas

    def get(self, remoto, local, callback=None):
        tipo, valor = self.arbol[self.normalize(remoto)]
        if tipo == "dir":
            raise IOError("Failure")
        with open(local, "wb") as archivo:
            archivo.write(valor)


def arbol(**extra):
    base = {
        "/": ("dir", None),
        "/srv": ("dir", None),
        "/srv/app": ("dir", None),
        "/srv/app/a.txt": ("archivo", b"a"),
        "/srv/datos": ("dir", None),
        "/srv/datos/b.txt": ("archivo", b"b"),
    }
    base.update({"/srv/app/" + k: v for k, v in extra.items()})
    return base


class BajarCarpeta(unittest.TestCase):
    def setUp(self):
        self.local = tempfile.mkdtemp()

    def tearDown(self):
        shutil.rmtree(self.local, ignore_errors=True)

    def bajar(self, sftp, rutas=("/srv/app",)):
        omitidos = transferencia.descargar(sftp, list(rutas), self.local,
                                           transferencia.Progreso(0))
        archivos = sorted(
            os.path.relpath(os.path.join(raiz, n), self.local).replace(os.sep, "/")
            for raiz, _, nombres in os.walk(self.local) for n in nombres)
        return archivos, omitidos

    def test_enlace_a_archivo(self):
        archivos, omitidos = self.bajar(SftpFalso(arbol(
            enlace=("enlace", "/srv/app/a.txt"))))
        self.assertEqual(archivos, ["app/a.txt", "app/enlace"])
        self.assertEqual(omitidos, [])

    def test_enlace_a_carpeta_se_sigue(self):
        archivos, omitidos = self.bajar(SftpFalso(arbol(
            datos=("enlace", "/srv/datos"))))
        self.assertEqual(archivos, ["app/a.txt", "app/datos/b.txt"])
        self.assertEqual(omitidos, [])

    def test_enlace_relativo_a_carpeta(self):
        archivos, _ = self.bajar(SftpFalso(arbol(datos=("enlace", "../datos"))))
        self.assertIn("app/datos/b.txt", archivos)

    def test_dos_enlaces_a_la_misma_carpeta_no_son_bucle(self):
        archivos, omitidos = self.bajar(SftpFalso(arbol(
            uno=("enlace", "/srv/datos"), dos=("enlace", "/srv/datos"))))
        self.assertEqual(archivos,
                         ["app/a.txt", "app/dos/b.txt", "app/uno/b.txt"])
        self.assertEqual(omitidos, [])

    def test_enlace_roto_se_omite(self):
        archivos, omitidos = self.bajar(SftpFalso(arbol(
            roto=("enlace", "/srv/no_existe"))))
        self.assertEqual(archivos, ["app/a.txt"])
        self.assertEqual(len(omitidos), 1)
        self.assertIn("/srv/app/roto", omitidos[0])

    def test_enlace_a_si_mismo_se_omite(self):
        archivos, omitidos = self.bajar(SftpFalso(arbol(
            yo=("enlace", "/srv/app/yo"))))
        self.assertEqual(archivos, ["app/a.txt"])
        self.assertEqual(len(omitidos), 1)

    def test_enlace_a_la_carpeta_padre_es_bucle(self):
        archivos, omitidos = self.bajar(SftpFalso(arbol(
            arriba=("enlace", "/srv/app"))))
        self.assertEqual(archivos, ["app/a.txt"])
        self.assertIn("bucle", omitidos[0])

    def test_bucle_a_traves_de_otra_carpeta(self):
        sftp = SftpFalso(arbol(datos=("enlace", "/srv/datos")))
        sftp.arbol["/srv/datos/vuelta"] = ("enlace", "/srv/app")
        archivos, omitidos = self.bajar(sftp)
        self.assertEqual(archivos, ["app/a.txt", "app/datos/b.txt"])
        self.assertEqual(omitidos, ["/srv/app/datos/vuelta: el enlace forma un bucle"])

    def test_carpeta_elegida_que_es_enlace(self):
        sftp = SftpFalso(arbol(arriba=("enlace", "/srv/app")))
        sftp.arbol["/srv/atajo"] = ("enlace", "/srv/app")
        archivos, omitidos = self.bajar(sftp, ["/srv/atajo"])
        self.assertEqual(archivos, ["atajo/a.txt"])
        self.assertIn("bucle", omitidos[0])

    def test_sin_permiso_no_se_omite(self):
        # Que falte permiso no es un enlace roto: tiene que llegar a la
        # página para que ofrezca reintentar como root.
        sftp = SftpFalso(arbol(datos=("enlace", "/srv/datos")),
                         sin_permiso=["/srv/datos"])
        with self.assertRaises(PermissionError):
            self.bajar(sftp)


if __name__ == "__main__":
    unittest.main()


class SftpCarpetas:
    """Solo mkdir y stat, que es lo que usa `asegurar_carpeta`."""

    def __init__(self, existentes=(), sin_permiso=()):
        self.carpetas = set(existentes)
        self.sin_permiso = set(sin_permiso)
        self.mkdirs = []

    def mkdir(self, ruta):
        self.mkdirs.append(ruta)
        if ruta in self.sin_permiso:
            raise PermissionError(13, "Permission denied", ruta)
        if ruta in self.carpetas:
            raise IOError("Failure")
        self.carpetas.add(ruta)

    def stat(self, ruta):
        if ruta not in self.carpetas:
            raise FileNotFoundError(2, "No such file", ruta)
        return Atributos(stat.S_IFDIR | 0o755)


class SubidaCarpetas(unittest.TestCase):

    def test_crea_cada_nivel_y_devuelve_la_ruta(self):
        sftp = SftpCarpetas()
        ruta = transferencia.asegurar_carpeta(sftp, "/d", ["a", "b", "c"], set())
        self.assertEqual(ruta, "/d/a/b/c")
        self.assertEqual(sftp.mkdirs, ["/d/a", "/d/a/b", "/d/a/b/c"])

    def test_sin_partes_es_el_destino(self):
        sftp = SftpCarpetas()
        self.assertEqual(transferencia.asegurar_carpeta(sftp, "/d", [], set()),
                         "/d")
        self.assertEqual(sftp.mkdirs, [])

    def test_no_repite_las_que_ya_creo(self):
        sftp = SftpCarpetas()
        creadas = set()
        transferencia.asegurar_carpeta(sftp, "/d", ["a"], creadas)
        transferencia.asegurar_carpeta(sftp, "/d", ["a", "vacia"], creadas)
        transferencia.asegurar_carpeta(sftp, "/d", ["a", "b"], creadas)
        self.assertEqual(sftp.mkdirs, ["/d/a", "/d/a/vacia", "/d/a/b"])

    def test_la_que_ya_existe_en_el_servidor_no_falla(self):
        sftp = SftpCarpetas(existentes={"/d/a"})
        transferencia.asegurar_carpeta(sftp, "/d", ["a", "b"], set())
        self.assertEqual(sftp.mkdirs, ["/d/a", "/d/a/b"])

    def test_sin_permiso_sale_el_error_del_mkdir(self):
        sftp = SftpCarpetas(sin_permiso={"/d/a"})
        with self.assertRaises(PermissionError):
            transferencia.asegurar_carpeta(sftp, "/d", ["a", "b"], set())
