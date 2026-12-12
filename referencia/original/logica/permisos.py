"""Comprobación de permisos antes de empezar una operación.

Si falta un permiso, el servidor lo dice cuando el comando llega al archivo
que no puede tocar: en una compresión de una hora, al final. Por eso, antes
de lanzar la operación, se recorre lo que va a usar y se mira si la cuenta
con que va a correr puede hacerlo.

La comprobación corre en el servidor, con la misma identidad que la
operación: `test -r`, `find -readable` y compañía preguntan al sistema
(`access`), así que cuentan los grupos y las ACL, que leyendo los bits
`rwx` desde aquí se perderían.

No es infalible (un archivo puede cambiar de permisos mientras la operación
corre, o haber un sistema de solo lectura), así que la detección al final
sigue estando. Y en un árbol enorme recorrerlo todo puede tardar: hay un
tiempo límite, y si se agota la operación sigue sin la comprobación
completa en lugar de quedar bloqueada.
"""

import posixpath
import shlex
from dataclasses import dataclass, field

import command

# Qué se comprueba de cada ruta. Cada comprobación es (tipo, ruta).
LEER = "leer"                   # se puede leer el archivo
LEER_ARBOL = "leer_arbol"       # se puede leer todo lo que hay dentro
ESCRIBIR_EN = "escribir_en"     # se puede crear algo dentro de la carpeta
ESCRIBIR = "escribir"           # se puede escribir la ruta (exista o no)
QUITAR_ARBOL = "quitar_arbol"   # se puede borrar la ruta con lo que tenga
MOVER = "mover"                 # se puede mover la ruta a la de HACIA
HACIA = "hacia"                 # el destino de los MOVER que siguen
PROPIO = "propio"               # la ruta es del usuario (para chmod)
PROPIO_ARBOL = "propio_arbol"   # todo lo de dentro es del usuario

# Para operaciones largas (comprimir, descargar) vale la pena esperar más;
# para un `rm` o un `cp`, que corren en la misma petición, no.
LIMITE_LARGA = 120
LIMITE_CORTA = 25

# Cuántas rutas se informan como mucho: las primeras ya dicen qué pasa.
MAXIMO = 10

# El script recibe las comprobaciones como argumentos: tipo, ruta, tipo,
# ruta... Así las rutas nunca se interpretan como código.
#
# `find -readable` es de GNU; donde no está (busybox, en muchos
# contenedores) se hace lo mismo archivo por archivo con `test`. Los
# enlaces simbólicos se saltan: tar y rm trabajan sobre el enlace, no
# sobre a dónde apunta, y uno roto no es un problema de permisos.
_SCRIPT = r"""
M=$1; L=$2; shift 2
T=
if timeout 1 true 2>/dev/null; then T="timeout $L"; fi
G=
if find / -maxdepth 0 -readable -writable -executable >/dev/null 2>&1; then G=1; fi
U=$(id -u)
D=.

aviso() { printf '%s\t%s\n' "$1" "$2"; }

avisos() {
  head -n "$M" | while IFS= read -r l; do
    if [ "$l" = "//agotado//" ]; then echo agotado; else aviso "$1" "$l"; fi
  done
}

arbol() {
  if [ -n "$G" ]; then
    if [ "$2" = leer ]; then
      $T find "$1" ! -type l \( -type d \( ! -readable -o ! -executable \) -o ! -type d ! -readable \) -print 2>/dev/null
    else
      $T find "$1" -type d \( ! -readable -o ! -writable -o ! -executable \) -print 2>/dev/null
    fi
  else
    $T find "$1" ! -type l -exec sh -c '
      for f; do
        if [ -d "$f" ]; then
          if [ "$0" = leer ]; then [ -r "$f" ] && [ -x "$f" ] || echo "$f"
          else [ -r "$f" ] && [ -w "$f" ] && [ -x "$f" ] || echo "$f"; fi
        elif [ "$0" = leer ] && [ ! -r "$f" ]; then echo "$f"; fi
      done' "$2" {} + 2>/dev/null
  fi
  [ $? -eq 124 ] && echo "//agotado//"
}

existente() {
  d=$1
  while [ ! -e "$d" ] && [ ! -L "$d" ]; do
    p=$(dirname -- "$d"); [ "$p" = "$d" ] && break; d=$p
  done
  printf '%s' "$d"
}

escribir_en() {
  d=$(existente "$1")
  [ -d "$d" ] && [ -w "$d" ] && [ -x "$d" ] || aviso escritura "$d"
}

duenio() { stat -c %u -- "$1" 2>/dev/null; }

quitar() {
  p=$(dirname -- "$1")
  if ! { [ -w "$p" ] && [ -x "$p" ]; }; then aviso quitar "$1"
  elif [ -k "$p" ] && [ "$(duenio "$1")" != "$U" ] && [ "$(duenio "$p")" != "$U" ]; then
    aviso quitar "$1"
  fi
}

while [ $# -ge 2 ]; do
  t=$1; r=$2; shift 2
  [ -e "$r" ] || [ -L "$r" ] || case $t in escribir|escribir_en|hacia) ;; *) continue ;; esac
  case $t in
    leer) [ -r "$r" ] || aviso lectura "$r" ;;
    leer_arbol)
      if [ -d "$r" ] && [ ! -L "$r" ]; then arbol "$r" leer | avisos lectura
      elif [ ! -r "$r" ]; then aviso lectura "$r"; fi ;;
    escribir_en) escribir_en "$r" ;;
    escribir)
      if [ -e "$r" ]; then [ -w "$r" ] || aviso escritura "$r"
      else escribir_en "$(dirname -- "$r")"; fi ;;
    quitar_arbol)
      quitar "$r"
      if [ -d "$r" ] && [ ! -L "$r" ]; then arbol "$r" vaciar | avisos quitar; fi ;;
    hacia) D=$r ;;
    mover)
      quitar "$r"
      if [ -d "$r" ] && [ ! -L "$r" ]; then
        # Una carpeta que cambia de carpeta reescribe su "..".
        [ -w "$r" ] || aviso escritura "$r"
        # Entre sistemas de archivos, mv copia y después borra.
        if [ "$(stat -c %d -- "$r" 2>/dev/null)" != "$(stat -c %d -- "$(existente "$D")" 2>/dev/null)" ]; then
          arbol "$r" leer | avisos lectura
          arbol "$r" vaciar | avisos quitar
        fi
      fi ;;
    propio) [ "$(duenio "$r")" = "$U" ] || aviso propietario "$r" ;;
    propio_arbol)
      if [ -d "$r" ] && [ ! -L "$r" ]; then
        { $T find "$r" ! -type l ! -user "$U" -print 2>/dev/null
          [ $? -eq 124 ] && echo "//agotado//"; } | avisos propietario
      else [ "$(duenio "$r")" = "$U" ] || aviso propietario "$r"; fi ;;
  esac
done
"""

_QUE = {
    "lectura": "leer",
    "escritura": "escribir en",
    "quitar": "quitar o mover",
    "propietario": "cambiar (no es suyo)",
}


@dataclass
class Resultado:
    problemas: list = field(default_factory=list)   # [(código, ruta)]
    agotado: bool = False

    @property
    def ok(self):
        return not self.problemas

    def texto(self):
        """Las rutas problemáticas, una por línea."""
        lineas = [f"- {_QUE.get(codigo, codigo)}: {ruta}"
                  for codigo, ruta in self.problemas[:MAXIMO]]
        resto = len(self.problemas) - MAXIMO
        if resto > 0:
            lineas.append(f"- y {resto} más")
        if self.agotado:
            lineas.append("(Había demasiado para revisarlo todo: puede haber "
                          "más.)")
        return "No tiene permiso para:\n" + "\n".join(lineas)


def comando(comprobaciones, limite=LIMITE_CORTA):
    argumentos = [str(MAXIMO), str(limite)]
    for tipo, ruta in comprobaciones:
        argumentos += [tipo, ruta]
    return ("sh -c " + shlex.quote(_SCRIPT) + " sh "
            + " ".join(shlex.quote(a) for a in argumentos))


def leer(salida):
    resultado = Resultado()
    vistos = set()
    for linea in salida.splitlines():
        if linea == "agotado":
            resultado.agotado = True
            continue
        codigo, tab, ruta = linea.partition("\t")
        if tab and (codigo, ruta) not in vistos:
            vistos.add((codigo, ruta))
            resultado.problemas.append((codigo, ruta))
    return resultado


def comprobar(correr, comprobaciones, limite=LIMITE_CORTA):
    """Lo que falta para hacer la operación sin root.

    `correr(cmd, como_root)` es el de la conexión (`Conexion.correr`).
    Si el servidor no responde a tiempo, devuelve un resultado sin problemas
    y `agotado`: no comprobar no puede impedir trabajar.
    """
    if not comprobaciones:
        return Resultado()
    try:
        salida = correr(comando(comprobaciones, limite), False,
                        timeout=limite + 30)
    except (command.ConnectionLost, command.ContenedorPerdido,
            command.OperacionCancelada):
        raise
    except command.SSHSessionError:
        return Resultado(agotado=True)
    return leer(salida.stdout)


# --- Lo que necesita cada operación ---------------------------------------

def para_comprimir(elementos, destino):
    return ([(LEER_ARBOL, e) for e in elementos]
            + [(ESCRIBIR_EN, posixpath.dirname(destino) or "/"),
               (ESCRIBIR, destino)])


def para_descomprimir(archivo, carpeta):
    return [(LEER, archivo), (ESCRIBIR_EN, carpeta)]


def destino_de(origen, destino):
    return posixpath.join(destino, posixpath.basename(origen.rstrip("/")))


def para_pegar(origenes, destino, cortar):
    if cortar:
        return ([(ESCRIBIR_EN, destino), (HACIA, destino)]
                + [(MOVER, o) for o in origenes])
    return ([(ESCRIBIR_EN, destino)]
            + [(LEER_ARBOL, o) for o in origenes]
            + [(ESCRIBIR, destino_de(o, destino)) for o in origenes])


def para_eliminar(rutas):
    return [(QUITAR_ARBOL, r) for r in rutas]


def para_cambiar_modo(rutas, recursivo):
    return [(PROPIO_ARBOL if recursivo else PROPIO, r) for r in rutas]


def para_descargar(rutas):
    return [(LEER_ARBOL, r) for r in rutas]


def para_subir(destino, nombres):
    return ([(ESCRIBIR_EN, destino)]
            + [(ESCRIBIR, posixpath.join(destino, n)) for n in nombres])


def para_guardar(ruta):
    return [(ESCRIBIR, ruta)]
