"""Punto de entrada del ejecutable (PanelAdmin.exe).

Acepta los mismos argumentos que `python -m web`. Al arrancar el servidor
abre el navegador en cuanto el puerto responde, y si el programa termina con
un error deja la consola abierta para que se pueda leer el mensaje.
"""

import socket
import sys
import threading
import time
import webbrowser

from web import __main__ as principal
from web import config


def _valor(opcion):
    if opcion in sys.argv:
        i = sys.argv.index(opcion)
        if i + 1 < len(sys.argv):
            return sys.argv[i + 1]
    return None


def _abrir_navegador_al_escuchar():
    red = "--red" in sys.argv
    puerto = int(_valor("--puerto") or
                 (config.PUERTO_RED if red else config.PUERTO_LOCAL))
    url = f"{'https' if red else 'http'}://" \
          f"{'localhost' if red else '127.0.0.1'}:{puerto}/"

    def esperar():
        # Mientras se crea la primera cuenta el servidor aún no escucha;
        # se espera lo que haga falta.
        while True:
            try:
                with socket.create_connection(("127.0.0.1", puerto), 0.5):
                    break
            except OSError:
                time.sleep(0.3)
        webbrowser.open(url)

    threading.Thread(target=esperar, daemon=True).start()


def main():
    if "usuarios" not in sys.argv[1:] and not ({"-h", "--help"}
                                               & set(sys.argv[1:])):
        _abrir_navegador_al_escuchar()
    try:
        principal.main()
    except SystemExit as salida:
        if salida.code not in (None, 0) and sys.stdin and sys.stdin.isatty():
            if not isinstance(salida.code, int):
                print(salida.code, file=sys.stderr)
            input("\nPulse Enter para cerrar...")
            sys.exit(1)
        raise
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
