"""Lectura del tamaño de una carpeta (`listado.leer_tamano`).

    python -m unittest discover tests
"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from command import CommandResult  # noqa: E402
from logica import listado  # noqa: E402


def leer(stdout, stderr="", estado=0):
    return listado.leer_tamano(CommandResult(stdout, stderr, estado))


class LeerTamano(unittest.TestCase):
    def test_bytes_exactos(self):
        tamano = leer("b\n300005\t/srv/app\n")
        self.assertEqual(tamano["bytes"], 300005)
        self.assertEqual(tamano["texto"], "293.0 KB")
        self.assertEqual(tamano["motivo"], "")

    def test_sin_permiso_en_una_subcarpeta_es_parcial(self):
        tamano = leer("b\n4096\t/srv/app\n",
                      "du: cannot read directory '/srv/app/s': Permission denied\n", 1)
        self.assertTrue(tamano["parcial"])
        self.assertEqual(tamano["texto"], "≥ 4.0 KB")

    def test_busybox_da_kilobytes(self):
        tamano = leer("k\n12\t/srv/app\n")
        self.assertEqual(tamano["bytes"], 12 * 1024)
        self.assertIn("disco", tamano["motivo"])

    def test_cortado_por_timeout(self):
        for estado in (124, 143):
            tamano = leer("b\n", "", estado)
            self.assertTrue(tamano["agotado"])
            self.assertEqual(tamano["texto"], "—")

    def test_error_de_du(self):
        tamano = leer("b\n", "du: cannot access '/x': No such file or directory\n", 1)
        self.assertFalse(tamano["agotado"])
        self.assertIsNone(tamano["bytes"])
        self.assertIn("No such file", tamano["motivo"])


if __name__ == "__main__":
    unittest.main()
