"""Lectura de la información del sistema (`logica.servidor`).

    python -m unittest discover tests
"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from logica import servidor  # noqa: E402

DEBIAN = """==CPUINFO==
processor\t: 0
model name\t: Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz
physical id\t: 0
core id\t\t: 0

processor\t: 1
model name\t: Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz
physical id\t: 0
core id\t\t: 0

processor\t: 2
model name\t: Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz
physical id\t: 0
core id\t\t: 1

processor\t: 3
model name\t: Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz
physical id\t: 0
core id\t\t: 1
==NPROC==
4
==LSCPU==
Architecture:        x86_64
Model name:          Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz
==OS==
PRETTY_NAME="Debian GNU/Linux 12 (bookworm)"
NAME="Debian GNU/Linux"
==KERNEL==
6.1.0-18-amd64
==ARQUITECTURA==
x86_64
==MEMINFO==
MemTotal:        8000000 kB
MemFree:         1000000 kB
MemAvailable:    6000000 kB
SwapTotal:       2000000 kB
SwapFree:        1500000 kB
==DF==
Filesystem     1024-blocks     Used Available Capacity Mounted on
/dev/sda1         51475068 20590028  28237364      43% /
==UPTIME==
273600.52 1000000.00
==LOADAVG==
0.15 0.10 0.05 1/234 5678
"""

# Alpine dentro de un contenedor: sin lscpu ni swap, df de busybox.
ALPINE = """==CPUINFO==
processor\t: 0
==NPROC==
2
==LSCPU==
==OS==
NAME="Alpine Linux"
VERSION_ID=3.19.1
PRETTY_NAME="Alpine Linux v3.19"
==KERNEL==
6.1.0-18-amd64
==ARQUITECTURA==
x86_64
==MEMINFO==
MemTotal:        2048000 kB
MemAvailable:    1024000 kB
SwapTotal:             0 kB
SwapFree:              0 kB
==DF==
Filesystem           1024-blocks    Used Available Capacity Mounted on
overlay               51475068  20590028  28237364  43% /
==UPTIME==
59.9 100.0
==LOADAVG==
0.00 0.01 0.05 1/20 30
"""


def valores(salida):
    return {(s["titulo"], d["etiqueta"]): d["valor"]
            for s in servidor.secciones(servidor.interpretar(salida))
            for d in s["datos"]}


class Interpretar(unittest.TestCase):
    def test_debian_completo(self):
        info = servidor.interpretar(DEBIAN)
        self.assertEqual(info["procesador"],
                         {"modelo": "Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz",
                          "fisicos": 2, "logicos": 4})
        self.assertEqual(info["sistema"]["nombre"],
                         "Debian GNU/Linux 12 (bookworm)")
        self.assertEqual(info["ram"], {"total": 8000000 * 1024,
                                       "usado": 2000000 * 1024,
                                       "disponible": 6000000 * 1024})
        self.assertEqual(info["swap"]["usado"], 500000 * 1024)
        self.assertEqual(info["disco"]["dispositivo"], "/dev/sda1")
        self.assertEqual(info["disco"]["total"], 51475068 * 1024)
        self.assertEqual(info["actividad"]["segundos"], 273600)

    def test_textos(self):
        v = valores(DEBIAN)
        self.assertEqual(v[("Actividad", "Tiempo encendido")],
                         "3 días y 4 horas")
        self.assertEqual(v[("Actividad", "Carga promedio")],
                         "0.15, 0.10, 0.05 (últimos 1, 5 y 15 minutos)")
        self.assertEqual(v[("Memoria RAM", "En uso")], "1.9 GB (25 %)")
        self.assertEqual(v[("Disco (raíz /)", "Espacio disponible")],
                         "26.9 GB (55 %)")

    def test_alpine_sin_lscpu_ni_swap(self):
        v = valores(ALPINE)
        self.assertEqual(v[("Procesador", "Modelo")], servidor.NO_DISPONIBLE)
        self.assertEqual(v[("Procesador", "Núcleos físicos")],
                         servidor.NO_DISPONIBLE)
        self.assertEqual(v[("Procesador", "Núcleos lógicos (hilos)")], "2")
        self.assertEqual(v[("Memoria swap", "Total")],
                         "Sin memoria swap configurada")
        self.assertEqual(v[("Sistema operativo", "Sistema operativo")],
                         "Alpine Linux v3.19")
        self.assertEqual(v[("Actividad", "Tiempo encendido")], "0 minutos")

    def test_salida_vacia_no_falla(self):
        v = valores("")
        self.assertTrue(all(valor == servidor.NO_DISPONIBLE
                            for valor in v.values()))


class Duracion(unittest.TestCase):
    def test_formas(self):
        self.assertEqual(servidor.duracion(60), "1 minuto")
        self.assertEqual(servidor.duracion(3600 + 120), "1 hora y 2 minutos")
        self.assertEqual(servidor.duracion(86400 * 2 + 3600 * 3 + 60 * 4),
                         "2 días, 3 horas y 4 minutos")


if __name__ == "__main__":
    unittest.main()
