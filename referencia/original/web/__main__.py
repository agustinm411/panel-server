"""Arranque de la interfaz web y administración de sus cuentas.

    python -m web                    solo en este equipo (http://127.0.0.1:8765)
    python -m web --red              en la red, por HTTPS (puerto 8443)
    python -m web usuarios listar
    python -m web usuarios agregar NOMBRE
    python -m web usuarios clave NOMBRE
    python -m web usuarios quitar NOMBRE

Se ejecuta desde la carpeta del proyecto, para que se encuentren `command`,
`logica` y los demás módulos de la raíz.

Sin ninguna cuenta la web no arranca: la primera vez pregunta en la consola
por la primera. En la red exige además HTTPS; si no se indica un certificado
propio, genera uno autofirmado y muestra su huella para comprobarla en el
navegador.
"""

import argparse
import getpass
import sys

from web import config, cuentas


def pedir_clave(nombre):
    while True:
        clave = getpass.getpass(f"Contraseña para '{nombre}': ")
        try:
            cuentas.validar_clave(clave)
        except cuentas.ErrorCuenta as e:
            print(e)
            continue
        if getpass.getpass("Repítala: ") != clave:
            print("Las contraseñas no coinciden.")
            continue
        return clave


def comando_usuarios(args):
    try:
        if args.accion == "listar":
            nombres = cuentas.nombres()
            print("\n".join(nombres) if nombres else "No hay cuentas.")
        elif args.accion == "agregar":
            cuentas.validar_nombre(args.nombre)
            if cuentas.existe(args.nombre):
                raise cuentas.ErrorCuenta(f"Ya existe la cuenta '{args.nombre}'")
            cuentas.agregar(args.nombre, pedir_clave(args.nombre))
            print(f"Cuenta '{args.nombre}' creada.")
        elif args.accion == "clave":
            if not cuentas.existe(args.nombre):
                raise cuentas.ErrorCuenta(f"No existe la cuenta '{args.nombre}'")
            cuentas.cambiar_clave(args.nombre, pedir_clave(args.nombre))
            print(f"Contraseña de '{args.nombre}' cambiada. Las sesiones "
                  "abiertas con la anterior siguen hasta que venzan.")
        elif args.accion == "quitar":
            cuentas.quitar(args.nombre)
            print(f"Cuenta '{args.nombre}' eliminada. Sus sesiones abiertas "
                  "se cierran en su próxima petición.")
    except cuentas.ErrorCuenta as e:
        sys.exit(f"Error: {e}")


def primera_cuenta():
    """Sin cuentas nadie podría entrar: se crea la primera ahora."""
    print("Todavía no hay cuentas para entrar a la web. Cree la primera.")
    while True:
        nombre = input("Nombre de usuario: ").strip()
        try:
            cuentas.validar_nombre(nombre)
            break
        except cuentas.ErrorCuenta as e:
            print(e)
    cuentas.agregar(nombre, pedir_clave(nombre))
    print(f"Cuenta '{nombre}' creada. Puede agregar más con "
          "'python -m web usuarios agregar NOMBRE'.\n")


def servir(args):
    import uvicorn

    from web import app, certificado

    try:
        if not cuentas.hay_cuentas():
            if not sys.stdin.isatty():
                sys.exit("No hay cuentas. Cree una con "
                         "'python -m web usuarios agregar NOMBRE'.")
            primera_cuenta()
    except cuentas.ErrorCuenta as e:
        sys.exit(f"Error: {e}")

    opciones = {}
    if args.red:
        direccion = args.direccion or "0.0.0.0"
        puerto = args.puerto or config.PUERTO_RED
        ruta_cert, ruta_llave, nuevo = certificado.asegurar(args.cert,
                                                            args.llave_cert)
        opciones = {"ssl_certfile": ruta_cert, "ssl_keyfile": ruta_llave}
        esquema = "https"
        if nuevo:
            print(f"Se generó un certificado autofirmado en {ruta_cert}")
        print("Huella SHA-256 del certificado (compárela con la que muestra "
              "el navegador):")
        print("  " + certificado.huella(ruta_cert))
    else:
        direccion = args.direccion or "127.0.0.1"
        puerto = args.puerto or config.PUERTO_LOCAL
        esquema = "http"
        if direccion not in ("127.0.0.1", "localhost", "::1"):
            sys.exit("Sin --red la web solo escucha en este equipo. Para "
                     "abrirla a la red use --red, que exige HTTPS.")

    if direccion == "0.0.0.0":
        # Escucha en todas las interfaces: se muestran las direcciones con
        # las que otros equipos pueden llegar.
        nombres, direcciones = certificado.direcciones_propias()
        visibles = sorted(nombres - {"localhost"}) + sorted(
            str(d) for d in direcciones
            if d.version == 4 and not d.is_loopback)
    else:
        visibles = [direccion]
    print("Panel web en:")
    for visible in visibles:
        print(f"  {esquema}://{visible}:{puerto}/")
    if args.red:
        print("Las credenciales guardadas solo se ofrecen a quien entra "
              "desde este mismo equipo.")

    uvicorn.run(app.crear(red=args.red), host=direccion, port=puerto,
                log_level="warning", server_header=False, **opciones)


def main():
    parser = argparse.ArgumentParser(
        prog="python -m web", description="Interfaz web del Panel de "
        "Administración")
    parser.add_argument("--red", action="store_true",
                        help="escuchar en la red (exige HTTPS)")
    parser.add_argument("--direccion", help="dirección donde escuchar")
    parser.add_argument("--puerto", type=int, help="puerto donde escuchar")
    parser.add_argument("--cert", help="certificado propio (PEM)")
    parser.add_argument("--llave-cert", help="llave del certificado propio")

    sub = parser.add_subparsers(dest="comando")
    usuarios = sub.add_parser("usuarios", help="administrar las cuentas web")
    acciones = usuarios.add_subparsers(dest="accion", required=True)
    acciones.add_parser("listar")
    for accion in ("agregar", "clave", "quitar"):
        acciones.add_parser(accion).add_argument("nombre")

    args = parser.parse_args()
    if args.comando == "usuarios":
        comando_usuarios(args)
    else:
        servir(args)


if __name__ == "__main__":
    main()
