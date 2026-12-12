"""Actualización de contenedores (`logica.actualizacion`).

    python -m unittest discover tests
"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from logica import actualizacion as act  # noqa: E402
from logica.contenedores import Motor  # noqa: E402

DOCKER = Motor("docker", "Docker", "/usr/bin/docker", "Docker 27")

IMAGEN_VIEJA = {
    "Id": "sha256:" + "a" * 64,
    "RepoTags": ["nginx:1.27"],
    "RepoDigests": ["nginx@sha256:viejo"],
    "Config": {
        "Env": ["PATH=/usr/bin", "NGINX_VERSION=1.27.0"],
        "Cmd": ["nginx", "-g", "daemon off;"],
        "Entrypoint": ["/docker-entrypoint.sh"],
        "ExposedPorts": {"80/tcp": {}},
        "Labels": {"maintainer": "NGINX"},
        "StopSignal": "SIGQUIT",
    },
}


def contenedor(**cambios):
    base = {
        "Id": "b" * 64,
        "Name": "/web",
        "Image": IMAGEN_VIEJA["Id"],
        "State": {"Running": True},
        "Config": {
            "Hostname": "b" * 12,
            "Image": "nginx:1.27",
            "Env": ["PATH=/usr/bin", "NGINX_VERSION=1.27.0", "TZ=Europe/Madrid"],
            "Cmd": ["nginx", "-g", "daemon off;"],
            "Entrypoint": ["/docker-entrypoint.sh"],
            "ExposedPorts": {"80/tcp": {}},
            "Labels": {"maintainer": "NGINX", "app": "web"},
            "StopSignal": "SIGQUIT",
        },
        "HostConfig": {
            "Binds": ["/srv/web:/usr/share/nginx/html:ro"],
            "PortBindings": {"80/tcp": [{"HostIp": "", "HostPort": "8080"}]},
            "RestartPolicy": {"Name": "unless-stopped"},
            "NetworkMode": "bridge",
            "LogConfig": {"Type": "json-file", "Config": {}},
            "ShmSize": 64 * 1024 * 1024,
        },
        "Mounts": [
            {"Type": "bind", "Source": "/srv/web",
             "Destination": "/usr/share/nginx/html", "RW": False},
            {"Type": "volume", "Name": "f" * 64, "Destination": "/var/cache",
             "RW": True},
        ],
        "NetworkSettings": {"Networks": {"bridge": {}}},
    }
    for clave, valor in cambios.items():
        base[clave] = {**base[clave], **valor} if isinstance(valor, dict) \
            else valor
    return base


class Referencias(unittest.TestCase):
    def test_sin_etiqueta_es_latest(self):
        ref = act.referencia("nginx")
        self.assertEqual((ref.nombre, ref.etiqueta), ("nginx", "latest"))

    def test_registro_con_puerto(self):
        ref = act.referencia("registro:5000/equipo/app:2.1")
        self.assertEqual((ref.nombre, ref.etiqueta),
                         ("registro:5000/equipo/app", "2.1"))
        self.assertEqual(act.fuente(ref), "registro")

    def test_fijada_y_por_id(self):
        self.assertTrue(act.referencia("nginx@sha256:abc").fijada)
        self.assertTrue(act.referencia("sha256:" + "c" * 64).por_id)
        self.assertTrue(act.referencia("0123456789ab").por_id)

    def test_fuentes(self):
        self.assertEqual(act.fuente(act.referencia("postgres:16")), "oficial")
        self.assertEqual(act.fuente(act.referencia("docker.io/library/redis")),
                         "oficial")
        self.assertEqual(act.fuente(act.referencia("usuario/app:1")), "hub")
        self.assertEqual(act.fuente(act.referencia("ghcr.io/org/app")),
                         "registro")

    def test_repo_normal(self):
        self.assertEqual(act.repo_normal("docker.io/library/nginx"), "nginx")
        self.assertEqual(act.repo_normal("library/nginx"), "nginx")
        self.assertEqual(act.repo_normal("docker.io/usuario/app"),
                         "usuario/app")


class Estado(unittest.TestCase):
    def analisis(self, c=None, nueva_local=None):
        imagenes = [IMAGEN_VIEJA] + ([nueva_local] if nueva_local else [])
        if nueva_local:
            # La etiqueta pasó a la imagen nueva.
            imagenes[0] = {**IMAGEN_VIEJA, "RepoTags": []}
        return act.analizar(c or contenedor(), act.indexar_imagenes(imagenes))

    def test_al_dia(self):
        a = self.analisis()
        self.assertEqual(act.consulta_remota(a), "nginx:1.27")
        self.assertEqual(act.estado(a, {"sha256:viejo", "sha256:otro"}),
                         act.AL_DIA)

    def test_disponible(self):
        self.assertEqual(act.estado(self.analisis(), {"sha256:nuevo"}),
                         act.DISPONIBLE)

    def test_sin_respuesta_del_registro(self):
        self.assertEqual(act.estado(self.analisis(), None), act.DESCONOCIDO)

    def test_descargada_sin_aplicar(self):
        nueva = {"Id": "sha256:" + "d" * 64, "RepoTags": ["nginx:1.27"],
                 "RepoDigests": ["nginx@sha256:nuevo"]}
        a = self.analisis(nueva_local=nueva)
        self.assertEqual(act.estado(a, {"sha256:nuevo"}), act.PENDIENTE)
        # Y si el registro ya tiene otra más nueva todavía, eso manda.
        self.assertEqual(act.estado(a, {"sha256:otra"}), act.DISPONIBLE)

    def test_imagen_local(self):
        local = {"Id": "sha256:" + "e" * 64, "RepoTags": ["mi-app:latest"],
                 "RepoDigests": []}
        c = contenedor(Image=local["Id"],
                       Config={"Image": "mi-app"})
        a = act.analizar(c, act.indexar_imagenes([local]))
        self.assertIsNone(act.consulta_remota(a))
        self.assertEqual(act.estado(a, None), act.LOCAL)

    def test_imagen_local_con_containerd(self):
        # Con el almacén de containerd las construidas también tienen digest.
        local = {"Id": "sha256:" + "e" * 64, "RepoTags": ["mi-app:1"],
                 "RepoDigests": ["mi-app@sha256:" + "e" * 64]}
        c = contenedor(Image=local["Id"], Config={"Image": "mi-app:1"})
        a = act.analizar(c, act.indexar_imagenes([local]))
        remotos = {"mi-app:1": act.NO_EXISTE}
        self.assertTrue(act.es_local(a, remotos))
        self.assertEqual(act.estado(a, act.NO_EXISTE), act.LOCAL)
        self.assertFalse(act.es_local(self.analisis(), {}))

    def test_fijada(self):
        c = contenedor(Config={"Image": "nginx@sha256:viejo"})
        a = act.analizar(c, act.indexar_imagenes([IMAGEN_VIEJA]))
        self.assertIsNone(act.consulta_remota(a))
        self.assertEqual(act.estado(a, None), act.FIJADA)

    def test_digest_de_otro_repositorio_no_cuenta(self):
        imagen = {**IMAGEN_VIEJA,
                  "RepoDigests": ["otro/nginx@sha256:viejo"]}
        a = act.analizar(contenedor(), act.indexar_imagenes([imagen]))
        self.assertEqual(act.estado(a, None), act.LOCAL)


class Huella(unittest.TestCase):
    def test_mismo_contenido_con_otro_id(self):
        a = {"Id": "sha256:1", "RootFS": {"Layers": ["sha256:c"]},
             "Config": {"Cmd": ["sleep", "infinity"]}}
        b = {**a, "Id": "sha256:2"}
        self.assertEqual(act.huella(a), act.huella(b))
        c = {**a, "Config": {"Cmd": ["sleep", "1"]}}
        self.assertNotEqual(act.huella(a), act.huella(c))


class Registros(unittest.TestCase):
    def test_leer(self):
        salida = (f"{act._MARCA} nginx:1.27\n"
                  '{"digest": "sha256:i", "manifests": [{"digest": "sha256:m"}]}\n'
                  f"{act._MARCA} ghcr.io/org/privada:1\n"
                  "ERROR: unauthorized\n")
        self.assertEqual(act.leer_registros(salida),
                         {"nginx:1.27": {"sha256:i", "sha256:m"}})


class Recrear(unittest.TestCase):
    def crear(self, c=None, imagen="nginx:1.28"):
        return act.argumentos_crear(c or contenedor(), IMAGEN_VIEJA, imagen)

    def test_conserva_lo_propio_y_no_lo_de_la_imagen(self):
        args, conexiones, avisos = self.crear()
        self.assertEqual(args[:2], ["--name", "web"])
        self.assertIn("TZ=Europe/Madrid", args)
        # Lo que venía de la imagen vieja lo pone la nueva.
        self.assertNotIn("NGINX_VERSION=1.27.0", args)
        self.assertNotIn("maintainer=NGINX", args)
        self.assertIn("app=web", args)
        self.assertEqual(args[-1], "nginx:1.28")
        self.assertNotIn("--hostname", args)
        self.assertNotIn("--entrypoint", args)
        self.assertNotIn("--network", args)
        self.assertNotIn("--shm-size", args)
        self.assertEqual(conexiones, [])
        self.assertEqual(avisos, [])

    def test_volumenes_y_puertos(self):
        args, _, _ = self.crear()
        self.assertIn("/srv/web:/usr/share/nginx/html:ro", args)
        # El volumen anónimo se monta por su nombre: así no se pierde.
        self.assertIn("f" * 64 + ":/var/cache", args)
        self.assertIn("8080:80/tcp", args)
        self.assertEqual(args.count("/srv/web:/usr/share/nginx/html:ro"), 1)
        i = args.index("--restart")
        self.assertEqual(args[i + 1], "unless-stopped")

    def test_puertos_con_ip(self):
        self.assertEqual(act._puerto("80/tcp", {"HostIp": "127.0.0.1",
                                                "HostPort": "8080"}),
                         "127.0.0.1:8080:80/tcp")
        self.assertEqual(act._puerto("53/udp", {"HostIp": "", "HostPort": ""}),
                         "53/udp")
        self.assertEqual(act._puerto("80/tcp", {"HostIp": "127.0.0.1",
                                                "HostPort": ""}),
                         "127.0.0.1::80/tcp")
        self.assertEqual(act._puerto("80/tcp", {"HostIp": "::1",
                                                "HostPort": "80"}),
                         "[::1]:80:80/tcp")

    def test_comando_propio(self):
        c = contenedor(Config={"Cmd": ["nginx-debug", "-g", "daemon off;"]})
        args, _, _ = self.crear(c)
        self.assertEqual(args[-4:], ["nginx:1.28", "nginx-debug", "-g",
                                     "daemon off;"])

    def test_entrypoint_propio_pasa_el_comando(self):
        c = contenedor(Config={"Entrypoint": ["/bin/sh", "-c"],
                               "Cmd": ["echo hola"]})
        args, _, _ = self.crear(c)
        i = args.index("--entrypoint")
        self.assertEqual(args[i + 1], "/bin/sh")
        self.assertEqual(args[-3:], ["nginx:1.28", "-c", "echo hola"])

    def test_redes(self):
        c = contenedor(
            HostConfig={"NetworkMode": "interna"},
            NetworkSettings={"Networks": {
                "interna": {"Aliases": ["web", "b" * 12, "portada"],
                            "IPAMConfig": {"IPv4Address": "10.0.0.5"}},
                "externa": {"Aliases": ["publica"]}}})
        args, conexiones, _ = self.crear(c)
        i = args.index("--network")
        self.assertEqual(args[i + 1], "interna")
        self.assertIn("10.0.0.5", args)
        self.assertEqual(args.count("--network-alias"), 1)
        self.assertEqual(conexiones, [["--alias", "publica", "externa",
                                       "web"]])

    def test_auto_remove_no_se_recrea(self):
        with self.assertRaises(act.NoRecreable):
            self.crear(contenedor(HostConfig={"AutoRemove": True}))

    def test_avisos(self):
        c = contenedor(HostConfig={"DeviceRequests": [{"Count": -1}],
                                   "Links": ["/db:/web/db"]})
        _, _, avisos = self.crear(c)
        self.assertEqual(len(avisos), 2)

    def test_script(self):
        args, conexiones, _ = self.crear()
        cmd = act.cmd_recrear(DOCKER, "web", args, conexiones, True)
        self.assertTrue(cmd.startswith("sh -c "))
        self.assertIn("restaurar", cmd)
        self.assertIn("unless-stopped", cmd)


COMPOSE = """\
# Proyecto de ejemplo
name: tienda
services:
  db:
    image: postgres:16   # base de datos
    volumes:
      - datos:/var/lib/postgresql/data
  web:
    build: .
    image: "registro.local/tienda:1.0"
    environment:
      IMAGEN: falsa:1.0
  cache:
    image: ${CACHE_IMAGEN:-redis:7}
volumes:
  datos:
"""


class EditarYaml(unittest.TestCase):
    def test_cambia_solo_la_linea_del_servicio(self):
        nuevo = act.cambiar_imagen(COMPOSE, "db", "postgres:17")
        self.assertEqual(nuevo.replace("postgres:17", "postgres:16"), COMPOSE)

    def test_conserva_comillas(self):
        nuevo = act.cambiar_imagen(COMPOSE, "web", "registro.local/tienda:1.1")
        self.assertIn('    image: "registro.local/tienda:1.1"\n', nuevo)
        self.assertIn("IMAGEN: falsa:1.0", nuevo)

    def test_variable(self):
        with self.assertRaisesRegex(act.NoEditable, "variable"):
            act.cambiar_imagen(COMPOSE, "cache", "redis:8")

    def test_servicio_sin_image(self):
        texto = "services:\n  app:\n    build: .\n"
        self.assertIsNone(act.buscar_imagen(texto, "app"))
        with self.assertRaises(act.NoEditable):
            act.cambiar_imagen(texto, "app", "x:1")

    def test_plantilla_yaml(self):
        texto = ("x-base: &base\n  image: nginx:1\n"
                 "services:\n  web:\n    <<: *base\n    ports: ['80:80']\n")
        with self.assertRaisesRegex(act.NoEditable, "plantilla"):
            act.buscar_imagen(texto, "web")

    def test_servicios_en_una_linea(self):
        with self.assertRaises(act.NoEditable):
            act.buscar_imagen("services: {web: {image: nginx}}\n", "web")

    def test_fin_de_linea_windows(self):
        texto = "services:\r\n  web:\r\n    image: nginx:1.27\r\n"
        self.assertEqual(act.cambiar_imagen(texto, "web", "nginx:1.28"),
                         "services:\r\n  web:\r\n    image: nginx:1.28\r\n")

    def test_otro_servicio_con_el_mismo_nombre_mas_adentro(self):
        texto = ("services:\n  app:\n    environment:\n      web: 1\n"
                 "  web:\n    image: nginx:1\n")
        self.assertIn("image: nginx:2",
                      act.cambiar_imagen(texto, "web", "nginx:2"))

    def test_archivo_editable_elige_el_ultimo(self):
        override = "services:\n  db:\n    image: postgres:16-alpine\n"
        textos = [("/p/compose.yaml", COMPOSE),
                  ("/p/compose.override.yaml", override)]
        self.assertEqual(act.archivo_editable(textos, "db"),
                         "/p/compose.override.yaml")
        solo_puertos = "services:\n  db:\n    ports: ['5432:5432']\n"
        textos[1] = ("/p/compose.override.yaml", solo_puertos)
        self.assertEqual(act.archivo_editable(textos, "db"), "/p/compose.yaml")
        with self.assertRaisesRegex(act.NoEditable, "compose.yaml"):
            act.archivo_editable(textos, "cache")


class Compose(unittest.TestCase):
    def test_origen_y_comandos(self):
        c = contenedor(Config={"Labels": {
            act.ET_PROYECTO: "tienda", act.ET_SERVICIO: "db",
            act.ET_ARCHIVOS: "/srv/tienda/compose.yaml,/srv/tienda/extra.yaml",
            act.ET_CARPETA: "/srv/tienda"}})
        o = act.origen(c)
        self.assertEqual(o.clave, "compose")
        self.assertEqual(len(o.archivos), 2)
        self.assertEqual(
            act.cmd_compose_up(DOCKER, o, False),
            "/usr/bin/docker compose -p tienda --project-directory /srv/tienda"
            " -f /srv/tienda/compose.yaml -f /srv/tienda/extra.yaml"
            " up -d --no-deps db")

    def test_servicio_config(self):
        salida = '{"services": {"db": {"image": "postgres:17"}}}'
        self.assertEqual(act.servicio_config(salida, "db"),
                         {"image": "postgres:17"})
        self.assertIsNone(act.servicio_config("no es json", "db"))


if __name__ == "__main__":
    unittest.main()
