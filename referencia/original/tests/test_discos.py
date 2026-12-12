"""Lectura de discos y armado de comandos (`logica.discos`).

    python -m unittest discover tests
"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from logica import discos  # noqa: E402

GB = 1024 ** 3

# Una VM de GCP: disco de arranque de 20 GB (ya agrandado en la consola, con
# la partición todavía en 10 GB) y un disco extra de 50 GB sin particiones.
LSBLK = (
    'NAME="sda" KNAME="sda" PKNAME="" TYPE="disk" SIZE="21474836480" '
    'FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="0"\n'
    'NAME="sda1" KNAME="sda1" PKNAME="sda" TYPE="part" SIZE="10630446592" '
    'FSTYPE="ext4" MOUNTPOINT="/" LABEL="cloudimg-rootfs" '
    'UUID="1111-aaaa" RO="0"\n'
    'NAME="sda14" KNAME="sda14" PKNAME="sda" TYPE="part" SIZE="4194304" '
    'FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="0"\n'
    'NAME="sda15" KNAME="sda15" PKNAME="sda" TYPE="part" SIZE="111149056" '
    'FSTYPE="vfat" MOUNTPOINT="/boot/efi" LABEL="UEFI" UUID="2222-bbbb" RO="0"\n'
    'NAME="sdb" KNAME="sdb" PKNAME="" TYPE="disk" SIZE="53687091200" '
    'FSTYPE="ext4" MOUNTPOINT="" LABEL="datos" UUID="3333-cccc" RO="0"\n'
    'NAME="sdc" KNAME="sdc" PKNAME="" TYPE="disk" SIZE="10737418240" '
    'FSTYPE="xfs" MOUNTPOINT="/srv/web" LABEL="" UUID="4444-dddd" RO="0"\n'
)
# Inicio y tamaño en sectores: sda1 empieza en 227328 y mide ~10 GB.
PARTICIONES = (
    "sda1 1 227328 20762591\n"
    "sda14 14 2048 8192\n"
    "sda15 15 10240 217088\n"
    "* \n"
)
DF = (
    "Filesystem     1024-blocks    Used Available Capacity Mounted on\n"
    "/dev/sda1         10213572 3145728   7051460      31% /\n"
    "/dev/sda15          106858    6182    100677       6% /boot/efi\n"
    "/dev/sdc          10475520  104580  10370940       1% /srv/web\n"
)
FSTAB = (
    "# /etc/fstab\n"
    "LABEL=cloudimg-rootfs / ext4 discard,errors=remount-ro 0 1\n"
    "LABEL=UEFI /boot/efi vfat umask=0077 0 1\n"
    "UUID=4444-dddd /srv/web xfs defaults,nofail 0 0\n"
)
HERRAMIENTAS = ("growpart\nresize2fs\ne2fsck\nxfs_growfs\nfuser\nfindmnt\n"
                "wipefs\nmkfs.ext4\nmkfs.xfs\n")


def salida(lsblk=LSBLK, particiones=PARTICIONES, df=DF, fstab=FSTAB,
           herramientas=HERRAMIENTAS):
    return (f"==LSBLK==\n{lsblk}==PARTICIONES==\n{particiones}"
            f"==DF==\n{df}==FSTAB==\n{fstab}"
            f"==HERRAMIENTAS==\n{herramientas}")


class Lectura(unittest.TestCase):
    def setUp(self):
        self.lectura = discos.leer(salida())
        self.filas = {f["id"]: f for f in self.lectura["filas"]}

    def test_filas_en_orden_y_niveles(self):
        self.assertEqual([f["id"] for f in self.lectura["filas"]],
                         ["sda", "sda1", "sda14", "sda15", "sdb", "sdc"])
        self.assertEqual(self.filas["sda"]["nivel"], 0)
        self.assertEqual(self.filas["sda1"]["nivel"], 1)
        self.assertEqual(self.filas["sda1"]["padre"], "sda")
        self.assertEqual(self.filas["sda"]["hijos"], 3)

    def test_datos_de_una_particion(self):
        raiz = self.filas["sda1"]
        self.assertEqual(raiz["fs"], "ext4")
        self.assertEqual(raiz["punto"], "/")
        self.assertEqual(raiz["particion"], 1)
        self.assertEqual(raiz["ruta"], "/dev/sda1")
        self.assertIn("31%", raiz["uso"])
        self.assertTrue(raiz["en_fstab"])

    def test_libre_detras_de_la_ultima_particion(self):
        # 20 GB de disco, la partición termina cerca de los 10 GB.
        libre = self.filas["sda1"]["libre"]
        self.assertGreater(libre, 9 * GB)
        self.assertLess(libre, 11 * GB)
        # Entre sda14 y sda15 no queda nada que valga la pena.
        self.assertEqual(self.filas["sda14"]["libre"], 0)

    def test_acciones(self):
        raiz = self.filas["sda1"]["acciones"]
        self.assertIsNone(raiz["ampliar"])
        self.assertIsNotNone(raiz["montar"])           # ya montada
        self.assertIn("sistema", raiz["desmontar"])    # es /
        self.assertIn("particiones", self.filas["sda"]["acciones"]["montar"])
        self.assertIn("sistema", self.filas["sda15"]["acciones"]["desmontar"])
        # Un disco entero con ext4, sin montar: se monta y se amplía.
        datos = self.filas["sdb"]["acciones"]
        self.assertIsNone(datos["montar"])
        self.assertIsNone(datos["ampliar"])
        self.assertEqual(datos["desmontar"], "No está montado.")
        # xfs montado fuera del sistema: se desmonta y se amplía.
        web = self.filas["sdc"]["acciones"]
        self.assertIsNone(web["desmontar"])
        self.assertIsNone(web["ampliar"])
        self.assertIn("formatear", self.filas["sda14"]["acciones"]["montar"])

    def test_xfs_sin_montar_no_se_amplia(self):
        lsblk = LSBLK.replace('MOUNTPOINT="/srv/web"', 'MOUNTPOINT=""')
        filas = {f["id"]: f for f in discos.leer(salida(lsblk=lsblk))["filas"]}
        self.assertIn("móntelo", filas["sdc"]["acciones"]["ampliar"])

    def test_escapes_de_lsblk(self):
        lsblk = ('NAME="sdd" KNAME="sdd" PKNAME="" TYPE="disk" SIZE="1" '
                 'FSTYPE="ext4" MOUNTPOINT="/mnt/mis\\x20datos" '
                 'LABEL="a\\xc3\\xb1o" UUID="u" RO="0"\n')
        fila = discos.leer(salida(lsblk=lsblk))["filas"][0]
        self.assertEqual(fila["punto"], "/mnt/mis datos")
        self.assertEqual(fila["etiqueta"], "año")

    def test_lsblk_que_falla(self):
        lectura = discos.leer(salida(lsblk="lsblk: unknown column\n"))
        self.assertTrue(lectura["lsblk_falla"])
        self.assertEqual(lectura["filas"], [])

    def test_buscar(self):
        self.assertEqual(discos.buscar(self.lectura, "sdb")["fs"], "ext4")
        with self.assertRaises(ValueError):
            discos.buscar(self.lectura, "sdz")


class Diferencias(unittest.TestCase):
    def test_tamano_nuevo_y_quitado(self):
        antes = discos.leer(salida())["filas"]
        lsblk = (LSBLK.replace('SIZE="53687091200"', 'SIZE="107374182400"')
                 .replace('NAME="sdc" KNAME="sdc"', 'NAME="sde" KNAME="sde"'))
        despues = discos.leer(salida(lsblk=lsblk))["filas"]
        cambios = discos.diferencias(antes, despues)
        self.assertIn("/dev/sdb: 50.0 GB → 100.0 GB", cambios)
        self.assertIn("Nuevo: /dev/sde (10.0 GB)", cambios)
        self.assertIn("Ya no está: /dev/sdc", cambios)

    def test_sin_cambios(self):
        filas = discos.leer(salida())["filas"]
        self.assertEqual(discos.diferencias(filas, filas), [])


class Ampliar(unittest.TestCase):
    def setUp(self):
        self.lectura = discos.leer(salida())

    def fila(self, nombre):
        return discos.buscar(self.lectura, nombre)

    def test_particion_con_espacio_libre(self):
        pasos, avisos = discos.plan_ampliar(self.fila("sda1"),
                                            self.lectura["herramientas"])
        comandos = [c for _, c, _ in pasos]
        self.assertEqual(comandos, ["growpart /dev/sda 1",
                                    "resize2fs /dev/sda1"])
        self.assertEqual(pasos[0][2], (1,))
        self.assertEqual(avisos, [])

    def test_disco_entero_sin_montar_se_revisa_antes(self):
        pasos, avisos = discos.plan_ampliar(self.fila("sdb"),
                                            self.lectura["herramientas"])
        self.assertEqual([c for _, c, _ in pasos],
                         ["e2fsck -f -p /dev/sdb", "resize2fs /dev/sdb"])
        self.assertTrue(any("e2fsck" in a for a in avisos))

    def test_xfs_por_punto_de_montaje(self):
        pasos, _ = discos.plan_ampliar(self.fila("sdc"),
                                       self.lectura["herramientas"])
        self.assertEqual([c for _, c, _ in pasos], ["xfs_growfs /srv/web"])

    def test_sin_espacio_avisa_reconocer(self):
        lsblk = LSBLK.replace('SIZE="21474836480"', 'SIZE="10737418240"')
        lectura = discos.leer(salida(lsblk=lsblk))
        pasos, avisos = discos.plan_ampliar(discos.buscar(lectura, "sda1"),
                                            lectura["herramientas"])
        self.assertEqual([c for _, c, _ in pasos], ["resize2fs /dev/sda1"])
        self.assertTrue(any("Reconocer cambios" in a for a in avisos))

    def test_falta_growpart(self):
        with self.assertRaises(ValueError) as error:
            discos.plan_ampliar(self.fila("sda1"), {"resize2fs"})
        self.assertIn("cloud-guest-utils", str(error.exception))

    def test_no_aplica(self):
        with self.assertRaises(ValueError):
            discos.plan_ampliar(self.fila("sda"), self.lectura["herramientas"])

    def test_guion_acepta_los_codigos_indicados(self):
        texto = discos.guion([("Paso", "growpart /dev/sda 1", (1,))])
        self.assertIn('case " 0 1 " in *" $r "*) ;; *) exit $r;; esac', texto)
        self.assertIn("echo '$ growpart /dev/sda 1'", texto)


class Montar(unittest.TestCase):
    def setUp(self):
        self.lectura = discos.leer(salida())
        self.sdb = discos.buscar(self.lectura, "sdb")

    def test_validar_punto(self):
        self.assertEqual(discos.validar_punto(" /mnt/datos/ "), "/mnt/datos")
        self.assertEqual(discos.validar_punto("/var/lib/docker"),
                         "/var/lib/docker")
        for malo in ("", "mnt/datos", "/mnt/mis datos", "/mnt/../etc",
                     "/", "/etc", "/etc/algo", "/usr/local", "/boot",
                     "/var", "/mnt/$(reboot)", "/mnt/a;b"):
            with self.subTest(punto=malo), self.assertRaises(ValueError):
                discos.validar_punto(malo)

    def test_plan_con_fstab(self):
        comandos, avisos, linea = discos.plan_montar(
            self.sdb, "/mnt/datos", False, True, self.lectura, "")
        self.assertEqual(comandos, ["mkdir -p /mnt/datos",
                                    "mount /dev/sdb /mnt/datos"])
        self.assertEqual(avisos, [])
        self.assertEqual(linea,
                         "UUID=3333-cccc /mnt/datos ext4 defaults,nofail 0 2")

    def test_solo_lectura_sin_fstab(self):
        comandos, _, linea = discos.plan_montar(
            self.sdb, "/mnt/datos", True, False, self.lectura, "")
        self.assertEqual(comandos[1], "mount -o ro /dev/sdb /mnt/datos")
        self.assertIsNone(linea)

    def test_carpeta_no_vacia_avisa(self):
        _, avisos, _ = discos.plan_montar(
            self.sdb, "/mnt/datos", False, False, self.lectura, "NO_VACIA\n")
        self.assertTrue(any("oculto" in a for a in avisos))

    def test_rechazos(self):
        casos = [
            ("/mnt/datos", "NO_ES_CARPETA\n"),
            ("/mnt/datos", "MONTADO\n"),
            ("/srv/web", ""),           # ya hay algo montado ahí
        ]
        for punto, estado in casos:
            with self.subTest(punto=punto, estado=estado), \
                    self.assertRaises(ValueError):
                discos.plan_montar(self.sdb, punto, False, False,
                                   self.lectura, estado)

    def test_punto_ocupado_en_fstab(self):
        fstab = FSTAB + "UUID=9999 /mnt/datos ext4 defaults 0 2\n"
        lectura = discos.leer(salida(fstab=fstab))
        with self.assertRaises(ValueError) as error:
            discos.plan_montar(discos.buscar(lectura, "sdb"), "/mnt/datos",
                               False, True, lectura, "")
        self.assertIn("ya tiene una línea", str(error.exception))

    def test_ya_figura_en_fstab_no_duplica(self):
        fstab = FSTAB + "LABEL=datos /otro ext4 defaults 0 2\n"
        lectura = discos.leer(salida(fstab=fstab))
        _, avisos, linea = discos.plan_montar(
            discos.buscar(lectura, "sdb"), "/mnt/datos", False, True,
            lectura, "")
        self.assertIsNone(linea)
        self.assertTrue(any("ya figura" in a for a in avisos))

    def test_xfs_no_se_revisa_al_arrancar(self):
        self.assertEqual(discos.linea_fstab("u", "/d", "xfs", True),
                         "UUID=u /d xfs defaults,nofail,ro 0 0")


class Fstab(unittest.TestCase):
    def setUp(self):
        self.lectura = discos.leer(salida())

    def test_agregar_sin_salto_final(self):
        self.assertEqual(discos.agregar_fstab("a b", "c d"), "a b\nc d\n")
        self.assertEqual(discos.agregar_fstab("", "c d"), "c d\n")

    def test_quitar_por_punto_o_por_uuid(self):
        sdc = discos.buscar(self.lectura, "sdc")
        nuevo, quitadas = discos.quitar_fstab(FSTAB, sdc, "/srv/web")
        self.assertEqual(quitadas,
                         ["UUID=4444-dddd /srv/web xfs defaults,nofail 0 0"])
        self.assertNotIn("4444", nuevo)
        self.assertIn("# /etc/fstab\n", nuevo)
        self.assertIn("LABEL=UEFI", nuevo)

    def test_punto_escapado(self):
        texto = "UUID=x /mnt/mis\\040datos ext4 defaults 0 2\n"
        self.assertEqual(discos.entradas_fstab(texto),
                         [("UUID=x", "/mnt/mis datos")])

    def test_comentarios_no_cuentan(self):
        texto = "#UUID=3333-cccc /mnt/datos ext4 defaults 0 2\n"
        sdb = discos.buscar(self.lectura, "sdb")
        self.assertFalse(discos.en_fstab(texto, sdb))
        _, quitadas = discos.quitar_fstab(texto, sdb, "/mnt/datos")
        self.assertEqual(quitadas, [])


class Desmontar(unittest.TestCase):
    def test_comando(self):
        lectura = discos.leer(salida())
        self.assertEqual(
            discos.comando_desmontar(discos.buscar(lectura, "sdc")),
            "umount /srv/web")
        with self.assertRaises(ValueError):
            discos.comando_desmontar(discos.buscar(lectura, "sda1"))


class Formatear(unittest.TestCase):
    def setUp(self):
        self.lectura = discos.leer(salida())
        self.filas = {f["id"]: f for f in self.lectura["filas"]}

    def visto(self, fila):
        return {"fs": fila["fs"], "uuid": fila["uuid"],
                "tamano": fila["tamano"]}

    def plan(self, nombre, fs="ext4", etiqueta="", confirmacion=None,
             visto=None, lectura=None):
        lectura = lectura or self.lectura
        fila = discos.buscar(lectura, nombre)
        return discos.plan_formatear(
            fila, fs, etiqueta,
            nombre if confirmacion is None else confirmacion,
            visto or self.visto(fila), lectura, lectura["herramientas"])

    def test_que_se_puede_formatear(self):
        motivo = {k: f["acciones"]["formatear"] for k, f in self.filas.items()}
        self.assertIsNone(motivo["sdb"])                  # datos, sin montar
        self.assertIn("particiones", motivo["sda"])
        self.assertIn("montado en /", motivo["sda1"])
        self.assertIn("disco del sistema", motivo["sda14"])
        self.assertIn("montado en /srv/web", motivo["sdc"])

    def test_otros_motivos(self):
        lsblk = (
            'NAME="sdd" KNAME="sdd" PKNAME="" TYPE="disk" SIZE="10737418240" '
            'FSTYPE="LVM2_member" MOUNTPOINT="" LABEL="" UUID="l" RO="0"\n'
            'NAME="sde" KNAME="sde" PKNAME="" TYPE="disk" SIZE="10737418240" '
            'FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="1"\n'
            'NAME="sdf" KNAME="sdf" PKNAME="" TYPE="disk" SIZE="10737418240" '
            'FSTYPE="swap" MOUNTPOINT="[SWAP]" LABEL="" UUID="s" RO="0"\n'
            'NAME="sdg" KNAME="sdg" PKNAME="" TYPE="disk" SIZE="10737418240" '
            'FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="0"\n'
            'NAME="sdg1" KNAME="sdg1" PKNAME="sdg" TYPE="part" SIZE="1024" '
            'FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="0"\n'
            'NAME="sdg5" KNAME="sdg5" PKNAME="sdg" TYPE="part" '
            'SIZE="5368709120" FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" '
            'RO="0"\n'
        )
        filas = {f["id"]: f["acciones"]["formatear"]
                 for f in discos.leer(salida(lsblk=lsblk))["filas"]}
        self.assertIn("LVM", filas["sdd"])
        self.assertIn("solo lectura", filas["sde"])
        self.assertIn("swap", filas["sdf"])
        self.assertIn("chico", filas["sdg1"])     # extendida de MBR
        self.assertIsNone(filas["sdg5"])

    def test_comandos_ext4_con_etiqueta(self):
        pasos, avisos, fstab, quitadas = self.plan("sdb", etiqueta="backup")
        self.assertEqual([c for _, c, _ in pasos],
                         ["wipefs -a /dev/sdb",
                          "mkfs.ext4 -F -L backup /dev/sdb",
                          "udevadm settle --timeout=15"])
        self.assertEqual(pasos[2][2], (127,))
        self.assertIn("No se puede deshacer", avisos[0])
        self.assertIn("«datos»", avisos[0])
        self.assertIsNone(fstab)
        self.assertEqual(quitadas, [])

    def test_xfs_sin_etiqueta(self):
        pasos, _, _, _ = self.plan("sdb", fs="xfs")
        self.assertEqual(pasos[1][1], "mkfs.xfs -f /dev/sdb")

    def test_falta_mkfs(self):
        with self.assertRaises(ValueError) as error:
            self.plan("sdb", fs="vfat")
        self.assertIn("dosfstools", str(error.exception))

    def test_etiquetas(self):
        self.assertEqual(discos.validar_etiqueta("vfat", " datos "), "DATOS")
        self.assertEqual(discos.validar_etiqueta("ext4", ""), "")
        for fs, mala in (("ext4", "con espacio"), ("ext4", "año"),
                         ("ext4", "$(reboot)"), ("xfs", "a" * 13),
                         ("vfat", "a" * 12)):
            with self.subTest(fs=fs, etiqueta=mala), \
                    self.assertRaises(ValueError):
                discos.validar_etiqueta(fs, mala)

    def test_confirmacion_y_sistema(self):
        for malo in ({"confirmacion": "sdc"}, {"confirmacion": ""},
                     {"fs": "ntfs"}):
            with self.subTest(**malo), self.assertRaises(ValueError):
                self.plan("sdb", **malo)

    def test_cambio_desde_la_lista(self):
        visto = self.visto(self.filas["sdb"])
        for clave, valor in (("uuid", "otro"), ("tamano", 1), ("fs", "")):
            with self.subTest(clave=clave), \
                    self.assertRaises(ValueError) as error:
                self.plan("sdb", visto={**visto, clave: valor})
            self.assertIn("cambió", str(error.exception))

    def test_no_aplica(self):
        with self.assertRaises(ValueError):
            self.plan("sda1")

    def test_quita_su_linea_de_fstab(self):
        fstab = FSTAB + "UUID=3333-cccc /mnt/datos ext4 defaults,nofail 0 2\n"
        lectura = discos.leer(salida(fstab=fstab))
        _, avisos, nuevo, quitadas = self.plan("sdb", lectura=lectura)
        self.assertEqual(quitadas,
                         ["UUID=3333-cccc /mnt/datos ext4 defaults,nofail 0 2"])
        self.assertEqual(nuevo, FSTAB)
        self.assertTrue(any("/etc/fstab" in a for a in avisos))


if __name__ == "__main__":
    unittest.main()
