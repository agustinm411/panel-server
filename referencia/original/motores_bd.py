"""Motores de bases de datos del servidor remoto: detección y SQL de cada uno.

Como `paquetes` para el administrador de programas, este módulo no sabe nada
de paramiko ni de la web: arma el comando y el SQL de cada operación y lee lo
que el servidor contesta. Quien lo ejecuta es `web.rutas.bases_datos`.

Todo corre como root en el servidor, con el cliente de línea de comandos de
cada motor conectado por el socket local:

    MySQL / MariaDB   mysql (o mariadb) como root. En Debian y Ubuntu root
                      entra por el socket sin contraseña; si el servidor la
                      pide, se le pregunta al usuario.
    PostgreSQL        psql como el usuario del sistema postgres.

Los mismos comandos sirven dentro de un contenedor (ver
`command.entrar_contenedor`), donde faltan cosas que un servidor sí tiene:
pgrep, systemd y sudo. Por eso lo que depende de ellas tiene alternativa.

El SQL viaja siempre por la entrada estándar y nunca en la línea de comandos.
Así no hay que pelearse con las comillas del shell, y lo que se escribe (una
contraseña, el contenido de una fila) no queda a la vista en la lista de
procesos del servidor.

Las consultas devuelven una fila JSON por línea (JSON_ARRAY en MySQL,
json_build_array en PostgreSQL). Es la única forma de leer la salida sin
ambigüedades: un valor puede tener tabuladores, saltos de línea o decir
"NULL", y en JSON todo eso llega escapado y distinguible.
"""

import json
import re
import shlex
from dataclasses import dataclass

# Modos del valor predeterminado de una columna.
SIN_PRED = "ninguno"
PRED_VALOR = "valor"
PRED_NULO = "nulo"
PRED_EXPR = "expresion"

# Nombres nuevos de bases, tablas y columnas. Los que ya existen en el
# servidor pueden ser cualquier cosa y se citan al usarlos; lo que se crea
# desde aquí se limita a lo que funciona igual en los dos motores.
NOMBRE_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")

# Filas que se traen de una tabla. Una tabla de millones de filas no cabe en
# una lista, y tampoco tiene sentido recorrerla fila por fila.
LIMITE_FILAS = 1000

SIN_SERVICIO = ("No se pudo conectar con el motor de base de datos. "
                "Compruebe que el servicio está en ejecución.\n\n")


class ErrorBD(Exception):
    """El motor rechazó la operación; el mensaje es el del propio motor."""


class ErrorAcceso(ErrorBD):
    """El motor no dejó entrar a root: hace falta su contraseña."""


@dataclass
class Tabla:
    esquema: str      # la base de datos en MySQL, el esquema en PostgreSQL
    nombre: str
    filas: int = 0    # estimación del motor, no un recuento exacto


def validar_nombre(nombre, que, maximo):
    """Texto del error, o None si el nombre sirve."""
    if not nombre:
        return que + " necesita un nombre."
    if len(nombre) > maximo:
        return "El nombre no puede tener más de " + str(maximo) + " caracteres."
    if not NOMBRE_RE.match(nombre):
        return ("Nombre no válido. Debe empezar con una letra o un guion bajo "
                "y contener solo letras sin tilde, dígitos y guiones bajos.")
    return None


def validar_fragmento(texto, que):
    """Tipos y expresiones van tal cual en el SQL.

    No es una barrera de seguridad (quien los escribe ya administra el motor
    como root), sino una forma de que un error de tipeo no acabe ejecutando
    una segunda sentencia.
    """
    if not texto:
        return que + " no puede quedar vacío."
    if ";" in texto or "\n" in texto or "--" in texto or "/*" in texto:
        return que + " no puede contener «;», saltos de línea ni comentarios."
    return None


# --- Detección -----------------------------------------------------------

# `corre nombre...`: éxito si hay un proceso con alguno de esos nombres. Las
# imágenes de contenedor casi nunca traen pgrep; /proc/*/comm existe siempre.
_CORRE = r'''
corre() {
  for n in "$@"; do
    pgrep -x "$n" >/dev/null 2>&1 && return 0
    grep -qsx "$n" /proc/[0-9]*/comm 2>/dev/null && return 0
  done
  return 1
}
'''

# Sin systemd no hay forma de iniciar el servicio desde aquí: dentro de un
# contenedor el motor es el propio proceso principal, y se arranca con el
# contenedor.
_SIN_SYSTEMD = r'''
if ! command -v systemctl >/dev/null 2>&1; then
  echo "Este sistema no tiene systemd (por ejemplo, dentro de un contenedor), así que el servicio no se puede iniciar desde aquí. Si es un contenedor, reinícielo desde el gestor de contenedores." >&2
  exit 1
fi
'''

# Una sola ida y vuelta. Por cada motor instalado sale una línea:
#     clave|cliente|si o no (en ejecución)|salida de --version
# Los servidores viven en sbin, que no siempre está en el PATH de un usuario
# normal, y PostgreSQL deja los suyos en un directorio por versión.
_SCRIPT_DETECCION = _CORRE + r'''
export PATH="$PATH:/usr/sbin:/sbin:/usr/local/sbin:/usr/local/mysql/bin"
srv=$(command -v mariadbd || command -v mysqld)
if [ -n "$srv" ]; then
  cli=$(command -v mariadb || command -v mysql)
  ver=$("$srv" --version 2>/dev/null | head -n 1)
  act=no
  corre mariadbd mysqld && act=si
  echo "mysql|$cli|$act|$ver"
fi
srv=$(ls -d /usr/lib/postgresql/*/bin/postgres /usr/pgsql-*/bin/postgres 2>/dev/null | sort -V | tail -n 1)
[ -n "$srv" ] || srv=$(command -v postgres)
if [ -n "$srv" ]; then
  cli=$(command -v psql || ls -d /usr/pgsql-*/bin/psql 2>/dev/null | sort -V | tail -n 1)
  ver=$("$srv" --version 2>/dev/null | head -n 1)
  act=no
  corre postgres postmaster && act=si
  echo "postgresql|$cli|$act|$ver"
fi
true
'''

CMD_DETECCION = "sh -c " + shlex.quote(_SCRIPT_DETECCION)


def detectar(salida):
    """Los motores instalados, a partir de la salida de CMD_DETECCION."""
    motores = []
    for linea in salida.splitlines():
        partes = linea.split("|", 3)
        if len(partes) != 4:
            continue
        clave, cliente, activo, version = (p.strip() for p in partes)
        clase = MOTORES.get(clave)
        if clase is not None:
            motores.append(clase(cliente or clase.CLIENTE, activo == "si",
                                 version))
    return motores


# --- Base común ----------------------------------------------------------

class Motor:
    clave = ""
    CLIENTE = ""
    MAX_NOMBRE = 64
    MAX_USUARIO = 32
    USA_HOST = False          # MySQL identifica al usuario por nombre y equipo
    TIPOS = []                # sugerencias para el tipo de una columna
    TIPO_ID = ""              # tipo de la columna id que se propone
    PRIVILEGIOS = []          # (privilegio, descripción)
    NOTA_PRIVILEGIOS = ""
    CMD_INICIAR = ""

    def __init__(self, cliente, activo, linea_version):
        self.cliente = cliente
        self.activo = activo
        self.nombre = ""
        self.version = ""
        self.leer_version(linea_version)
        # Contraseña del usuario administrador del motor, solo si el motor
        # la pidió. Vive lo que dura la conexión.
        self.clave_acceso = None

    @property
    def etiqueta(self):
        texto = self.nombre + (" " + self.version if self.version else "")
        return texto + (" (en ejecución)" if self.activo else " (detenido)")

    def leer_version(self, linea):
        m = re.search(r"(\d+(?:\.\d+)+)", linea)
        self.version = m.group(1) if m else ""

    # --- Ejecución --------------------------------------------------------

    def consultar(self, correr, sql, bd=None):
        """Manda `sql` al motor y devuelve las filas JSON que conteste.

        `correr(comando, entrada)` ejecuta como root en el servidor y devuelve
        un command.CommandResult; lo pone quien llama.
        """
        cmd, entrada = self.preparar(sql, bd)
        resultado = correr(cmd, entrada)
        if not resultado.ok:
            raise self.error(resultado)

        filas = []
        for linea in resultado.stdout.splitlines():
            linea = linea.strip()
            if not linea:
                continue
            try:
                filas.append(json.loads(linea, strict=False))
            except ValueError:
                raise ErrorBD("Respuesta inesperada del servidor:\n\n" + linea)
        return filas

    def preparar(self, sql, bd):
        raise NotImplementedError

    def error(self, resultado):
        raise NotImplementedError

    # --- Exportar e importar ----------------------------------------------

    # Sentencias que, en un volcado, cambian de base de datos. Al importar a
    # una base nueva no se puede dejar que el archivo escriba en otra. Se
    # buscan al principio de cada línea del archivo, que se lee en bytes.
    CAMBIO_BASE = re.compile(rb"(?!)")

    def cmd_exportar(self, bd, solo_estructura):
        """(comando, entrada): el volcado en SQL plano sale por stdout."""
        raise NotImplementedError

    def cmd_importar(self, bd):
        """(comando, entrada previa): el SQL se manda por stdin a continuación."""
        raise NotImplementedError

    def cambia_de_base(self, linea):
        return self.CAMBIO_BASE.match(linea) is not None

    # --- Citas ------------------------------------------------------------

    def ident(self, nombre):
        raise NotImplementedError

    def literal(self, texto):
        raise NotImplementedError

    def tabla_sql(self, tabla):
        return self.ident(tabla.esquema) + "." + self.ident(tabla.nombre)

    def etiqueta_tabla(self, tabla):
        return tabla.nombre

    def valor_sql(self, columna, valor):
        return "NULL" if valor is None else self.literal(valor)

    # --- Bases de datos ---------------------------------------------------

    def sql_eliminar_base(self, nombre):
        return "DROP DATABASE " + self.ident(nombre) + ";"

    # --- Tablas -----------------------------------------------------------

    def tabla_nueva(self, bd, nombre):
        return Tabla(bd, nombre)

    def sql_eliminar_tabla(self, tabla):
        return "DROP TABLE " + self.tabla_sql(tabla) + ";"


    def sql_predeterminado(self, columna):
        modo = columna.get("pred_modo", SIN_PRED)
        if modo == PRED_VALOR:
            return self.literal(columna.get("pred_valor", ""))
        if modo == PRED_NULO:
            return "NULL"
        if modo == PRED_EXPR:
            return columna.get("pred_valor", "")
        return None

    @staticmethod
    def texto_predeterminado(columna):
        """Cómo se muestra el valor predeterminado en las listas."""
        modo = columna.get("pred_modo", SIN_PRED)
        if modo == PRED_VALOR:
            return "'" + columna.get("pred_valor", "") + "'"
        if modo == PRED_NULO:
            return "NULL"
        if modo == PRED_EXPR:
            return columna.get("pred_valor", "")
        return ""

    def sql_crear_tabla(self, tabla, columnas):
        lineas = [self.definicion_columna(c) for c in columnas]
        claves = [self.ident(c["nombre"]) for c in columnas if c["clave"]]
        if claves:
            lineas.append("PRIMARY KEY (" + ", ".join(claves) + ")")
        return ("CREATE TABLE " + self.tabla_sql(tabla) + " (\n    " +
                ",\n    ".join(lineas) + "\n);")

    def sql_agregar_columna(self, tabla, columna):
        sql = ("ALTER TABLE " + self.tabla_sql(tabla) + " ADD COLUMN " +
               self.definicion_columna(columna))
        if columna["clave"]:
            sql += ", ADD PRIMARY KEY (" + self.ident(columna["nombre"]) + ")"
        return sql + ";"

    def sql_eliminar_columna(self, tabla, columna):
        return ("ALTER TABLE " + self.tabla_sql(tabla) + " DROP COLUMN " +
                self.ident(columna["nombre"]) + ";")

    @staticmethod
    def cambio_columna(original, nueva):
        """Qué cambió entre dos definiciones de columna."""
        claves = ("nombre", "tipo", "nulo", "pred_modo", "pred_valor", "auto")
        return {k for k in claves if original.get(k) != nueva.get(k)}

    # --- Filas ------------------------------------------------------------

    def leer_filas(self, correr, bd, tabla, columnas):
        """(filas, hay_mas). Cada fila: {"id": ..., "valores": [...]}."""
        filas = self.consultar(correr,
                               self.sql_leer_filas(tabla, columnas), bd)
        hay_mas = len(filas) > LIMITE_FILAS
        return [self.fila_desde(f) for f in filas[:LIMITE_FILAS]], hay_mas

    def orden_clave(self, columnas):
        claves = [self.ident(c["nombre"]) for c in columnas if c["clave"]]
        return " ORDER BY " + ", ".join(claves) if claves else ""

    def sql_insertar(self, tabla, columnas, valores):
        """`valores`: nombre de columna -> texto o None (NULL).

        Las columnas que no aparecen toman su valor predeterminado.
        """
        usadas = [c for c in columnas if c["nombre"] in valores]
        if not usadas:
            return self.sql_insertar_vacia(tabla)
        return ("INSERT INTO " + self.tabla_sql(tabla) + " (" +
                ", ".join(self.ident(c["nombre"]) for c in usadas) +
                ") VALUES (" +
                ", ".join(self.valor_sql(c, valores[c["nombre"]])
                          for c in usadas) + ");")

    def condicion_fila(self, columnas, fila):
        """El WHERE que señala la fila: por su clave primaria si la hay."""
        claves = [(i, c) for i, c in enumerate(columnas) if c["clave"]]
        if claves:
            return " AND ".join(
                self.ident(c["nombre"]) + " = " +
                self.valor_sql(c, fila["valores"][i]) for i, c in claves)
        return self.condicion_sin_clave(columnas, fila)

    def sql_actualizar(self, tabla, columnas, fila, cambios):
        return ("UPDATE " + self.tabla_sql(tabla) + " SET " +
                self.asignaciones(columnas, cambios) +
                " WHERE " + self.condicion_fila(columnas, fila) +
                self.FIN_CAMBIO_FILA)

    def sql_eliminar_fila(self, tabla, columnas, fila):
        return ("DELETE FROM " + self.tabla_sql(tabla) +
                " WHERE " + self.condicion_fila(columnas, fila) +
                self.FIN_CAMBIO_FILA)

    def asignaciones(self, columnas, cambios):
        return ", ".join(
            self.ident(c["nombre"]) + " = " +
            self.valor_sql(c, cambios[c["nombre"]])
            for c in columnas if c["nombre"] in cambios)

    # --- Usuarios ---------------------------------------------------------

    def validar_usuario(self, nombre):
        return validar_nombre(nombre, "El usuario", self.MAX_USUARIO)

    def validar_host(self, host):
        return None


# --- MySQL / MariaDB -----------------------------------------------------

class MySQL(Motor):
    clave = "mysql"
    CLIENTE = "mysql"
    MAX_NOMBRE = 64
    MAX_USUARIO = 32
    USA_HOST = True
    TIPO_ID = "INT"

    BASES_SISTEMA = ("mysql", "information_schema", "performance_schema",
                     "sys")
    CUENTAS_INTERNAS = ("mysql.sys", "mysql.session", "mysql.infoschema",
                        "mariadb.sys")

    TIPOS = ["INT", "INT UNSIGNED", "BIGINT", "SMALLINT", "TINYINT",
             "DECIMAL(10,2)", "FLOAT", "DOUBLE", "BOOLEAN",
             "VARCHAR(255)", "CHAR(10)", "TEXT", "MEDIUMTEXT", "LONGTEXT",
             "DATE", "DATETIME", "TIMESTAMP", "TIME", "YEAR",
             "JSON", "BLOB", "VARBINARY(255)"]

    # Tipos que no son texto. Se leen y se escriben en hexadecimal (0x...),
    # porque su contenido no tiene por qué ser texto válido.
    BINARIOS = {"binary", "varbinary", "tinyblob", "blob", "mediumblob",
                "longblob", "bit", "geometry", "point", "linestring",
                "polygon", "multipoint", "multilinestring", "multipolygon",
                "geometrycollection", "geomcollection"}

    PRIVILEGIOS = [
        ("SELECT", "leer datos"),
        ("INSERT", "agregar filas"),
        ("UPDATE", "modificar filas"),
        ("DELETE", "eliminar filas"),
        ("CREATE", "crear tablas"),
        ("DROP", "eliminar tablas"),
        ("ALTER", "modificar la estructura de las tablas"),
        ("INDEX", "crear y eliminar índices"),
        ("REFERENCES", "crear claves foráneas"),
        ("CREATE TEMPORARY TABLES", "crear tablas temporales"),
        ("LOCK TABLES", "bloquear tablas"),
        ("CREATE VIEW", "crear vistas"),
        ("SHOW VIEW", "ver la definición de las vistas"),
        ("CREATE ROUTINE", "crear procedimientos y funciones"),
        ("ALTER ROUTINE", "modificar procedimientos y funciones"),
        ("EXECUTE", "ejecutar procedimientos y funciones"),
        ("EVENT", "programar eventos"),
        ("TRIGGER", "crear disparadores"),
    ]
    NOTA_PRIVILEGIOS = ("Los privilegios se otorgan sobre todas las tablas de "
                        "la base de datos.")

    CMD_INICIAR = _CORRE + r'''
corre mariadbd mysqld && exit 0
''' + _SIN_SYSTEMD + r'''
for s in mariadb mysql mysqld; do
  systemctl start "$s" 2>/dev/null && break
done
for i in 1 2 3 4 5 6 7 8 9 10; do
  corre mariadbd mysqld && exit 0
  sleep 1
done
echo "No se pudo iniciar el servicio. Revise systemctl status mariadb (o mysql)." >&2
exit 1
'''

    HOST_RE = re.compile(r"^[A-Za-z0-9_.%:-]+$")
    USUARIO_RE = re.compile(r"^[A-Za-z0-9_.-]+$")

    def leer_version(self, linea):
        self.es_mariadb = "mariadb" in linea.lower()
        self.nombre = "MariaDB" if self.es_mariadb else "MySQL"
        m = (re.search(r"Ver\s+(\d+(?:\.\d+)+)", linea) or
             re.search(r"(\d+(?:\.\d+)+)", linea))
        self.version = m.group(1) if m else ""

    def preparar(self, sql, bd):
        cmd = (shlex.quote(self.cliente) + " --batch --raw --skip-column-names"
               " --default-character-set=utf8mb4")
        if bd:
            sql = "USE " + self.ident(bd) + ";\n" + sql
        if self.clave_acceso is None:
            return cmd, sql
        # La contraseña llega como primera línea de la entrada y pasa al
        # cliente por el entorno, no por la línea de comandos.
        return ("IFS= read -r MYSQL_PWD; export MYSQL_PWD; exec " + cmd +
                " --user=root", self.clave_acceso + "\n" + sql)

    def error(self, resultado):
        texto = resultado.stderr.strip() or resultado.stdout.strip()
        # El cliente dice «ERROR 1045 (28000): ...»; mysqldump, «Got error:
        # 1045: ...».
        m = (re.search(r"ERROR (\d+)[^:]*: (.*)", texto, re.S) or
             re.search(r"Got error: (\d+): (.*)", texto, re.S))
        if m is None:
            return ErrorBD(texto or "El cliente terminó con el código " +
                           str(resultado.exit_status) + ".")
        codigo, mensaje = m.group(1), m.group(2).strip()
        if codigo in ("1045", "1698"):
            return ErrorAcceso(mensaje)
        if codigo in ("2002", "2003"):
            return ErrorBD(SIN_SERVICIO + mensaje)
        return ErrorBD(mensaje)

    def ident(self, nombre):
        return "`" + nombre.replace("`", "``") + "`"

    # --- Exportar e importar ----------------------------------------------

    # En MySQL, SCHEMA es sinónimo de DATABASE. mysqldump con --databases o
    # --all-databases escribe CREATE DATABASE y USE; \u y connect son los
    # comandos del cliente que hacen lo mismo.
    CAMBIO_BASE = re.compile(
        rb"\s*(USE\b|CREATE\s+(DATABASE|SCHEMA)\b|DROP\s+(DATABASE|SCHEMA)\b"
        rb"|\\u\b|connect\b)", re.I)

    def con_clave(self, programa, argumentos):
        """Como en `preparar`: la contraseña, si la hay, va por la entrada."""
        if self.clave_acceso is None:
            return "exec " + programa + " " + argumentos, None
        return ("IFS= read -r MYSQL_PWD; export MYSQL_PWD; exec " + programa +
                " --user=root " + argumentos, self.clave_acceso + "\n")

    def cmd_exportar(self, bd, solo_estructura):
        # La herramienta de volcado está junto al cliente. MariaDB la llama
        # mariadb-dump y deja mysqldump como nombre viejo, con un aviso.
        # Sin --databases el volcado no lleva CREATE DATABASE ni USE, así
        # que se puede cargar en una base con otro nombre.
        buscar = (
            'd=$(dirname ' + shlex.quote(self.cliente) + ')\n'
            'D=""\n'
            'for n in mariadb-dump mysqldump; do\n'
            '  if [ -x "$d/$n" ]; then D="$d/$n"; break; fi\n'
            '  D=$(command -v "$n") && break\n'
            'done\n'
            'if [ -z "$D" ]; then\n'
            '  echo "No se encontró mysqldump en el servidor." >&2; exit 127\n'
            'fi\n')
        cmd, entrada = self.con_clave(
            '"$D"', "--single-transaction --routines --triggers --events "
            "--default-character-set=utf8mb4" +
            (" --no-data" if solo_estructura else "") + " " + shlex.quote(bd))
        return "sh -c " + shlex.quote(buscar + cmd), entrada

    def cmd_importar(self, bd):
        # Sin --batch ni --force: el cliente se detiene en el primer error,
        # igual que al cargar un volcado a mano.
        return self.con_clave(shlex.quote(self.cliente),
                              "--default-character-set=utf8mb4 --database=" +
                              shlex.quote(bd))

    def literal(self, texto):
        # Comillas dobladas en vez de \' : funciona igual con el modo
        # NO_BACKSLASH_ESCAPES activado, y ahí no hay forma de cerrar la
        # cadena antes de tiempo.
        return "'" + texto.replace("\\", "\\\\").replace("'", "''") + "'"

    def es_binaria(self, columna):
        return columna.get("tipo_base", "") in self.BINARIOS

    def valor_sql(self, columna, valor):
        if (valor is not None and self.es_binaria(columna) and
                re.fullmatch(r"0x[0-9A-Fa-f]*", valor)):
            return valor if len(valor) > 2 else "''"
        return super().valor_sql(columna, valor)

    # --- Bases de datos ---------------------------------------------------

    def listar_bases(self, correr):
        excluir = ", ".join(self.literal(b) for b in self.BASES_SISTEMA)
        filas = self.consultar(correr, (
            "SELECT JSON_ARRAY(SCHEMA_NAME, DEFAULT_CHARACTER_SET_NAME, "
            "DEFAULT_COLLATION_NAME) FROM information_schema.SCHEMATA "
            "WHERE SCHEMA_NAME NOT IN (" + excluir + ") "
            "ORDER BY SCHEMA_NAME;"))
        return [{"nombre": f[0], "codificacion": f[1] or "",
                 "intercalacion": f[2] or ""} for f in filas]

    def listar_codificaciones(self, correr):
        """([(valor, etiqueta)], valor predeterminado)."""
        filas = self.consultar(correr, (
            "SELECT JSON_ARRAY(CHARACTER_SET_NAME, DESCRIPTION) "
            "FROM information_schema.CHARACTER_SETS "
            "ORDER BY CHARACTER_SET_NAME;"))
        opciones = [(f[0], f[0] + " - " + (f[1] or "")) for f in filas]
        return opciones, "utf8mb4"

    def sql_crear_base(self, nombre, codificacion):
        return ("CREATE DATABASE " + self.ident(nombre) +
                " CHARACTER SET " + codificacion + ";")

    # --- Tablas -----------------------------------------------------------

    def listar_tablas(self, correr, bd):
        filas = self.consultar(correr, (
            "SELECT JSON_ARRAY(TABLE_SCHEMA, TABLE_NAME, IFNULL(TABLE_ROWS, 0)) "
            "FROM information_schema.TABLES "
            "WHERE TABLE_SCHEMA = " + self.literal(bd) +
            " AND TABLE_TYPE = 'BASE TABLE' ORDER BY TABLE_NAME;"))
        return [Tabla(f[0], f[1], int(f[2] or 0)) for f in filas]

    def columnas(self, correr, bd, tabla):
        filas = self.consultar(correr, (
            "SELECT JSON_ARRAY(COLUMN_NAME, COLUMN_TYPE, DATA_TYPE, "
            "IS_NULLABLE = 'YES', COLUMN_KEY = 'PRI', COLUMN_DEFAULT, EXTRA) "
            "FROM information_schema.COLUMNS "
            "WHERE TABLE_SCHEMA = " + self.literal(tabla.esquema) +
            " AND TABLE_NAME = " + self.literal(tabla.nombre) +
            " ORDER BY ORDINAL_POSITION;"))
        return [self.leer_columna(f) for f in filas]

    def leer_columna(self, fila):
        nombre, tipo, base, nulo, clave, pred, extra = fila
        extra = extra or ""
        modo, valor = self.leer_predeterminado(pred, extra)
        # El ALTER TABLE ... CHANGE de MySQL reemplaza la definición entera:
        # lo que no se repita se pierde. Esto es lo que hay que conservar.
        en_actualizar = re.search(r"on update (\S+)", extra, re.I)
        return {
            "nombre": nombre, "tipo": tipo, "tipo_base": (base or "").lower(),
            "nulo": bool(nulo), "clave": bool(clave),
            "auto": "auto_increment" in extra.lower(),
            "pred_modo": modo, "pred_valor": valor,
            "en_actualizar": en_actualizar.group(1) if en_actualizar else None,
            "solo_lectura": bool(re.search(r"\b(VIRTUAL|STORED|PERSISTENT)\b",
                                           extra, re.I)),
            "extra": extra,
        }

    def leer_predeterminado(self, pred, extra):
        """(modo, valor) a partir de COLUMN_DEFAULT.

        MySQL y MariaDB lo informan distinto: MariaDB cita los textos y
        escribe NULL; MySQL da el valor pelado y marca las expresiones con
        DEFAULT_GENERATED en EXTRA.
        """
        if pred is None:
            return SIN_PRED, ""
        if self.es_mariadb:
            if pred == "NULL":
                return PRED_NULO, ""
            if len(pred) >= 2 and pred[0] == "'" and pred[-1] == "'":
                return PRED_VALOR, pred[1:-1].replace("''", "'")
            return PRED_EXPR, pred
        if "DEFAULT_GENERATED" in extra.upper():
            if pred.upper().startswith("CURRENT_TIMESTAMP"):
                return PRED_EXPR, pred
            return PRED_EXPR, "(" + pred + ")"
        return PRED_VALOR, pred

    def definicion_columna(self, columna):
        partes = [self.ident(columna["nombre"]), columna["tipo"],
                  "NULL" if columna["nulo"] else "NOT NULL"]
        pred = self.sql_predeterminado(columna)
        if pred is not None:
            partes.append("DEFAULT " + pred)
        if columna.get("en_actualizar"):
            partes.append("ON UPDATE " + columna["en_actualizar"])
        if columna["auto"]:
            partes.append("AUTO_INCREMENT")
        return " ".join(partes)

    def sql_modificar_columna(self, tabla, original, nueva):
        if not self.cambio_columna(original, nueva):
            return None
        return ("ALTER TABLE " + self.tabla_sql(tabla) + " CHANGE COLUMN " +
                self.ident(original["nombre"]) + " " +
                self.definicion_columna(nueva) + ";")

    def sql_renombrar_tabla(self, tabla, nuevo):
        return ("RENAME TABLE " + self.tabla_sql(tabla) + " TO " +
                self.tabla_sql(Tabla(tabla.esquema, nuevo)) + ";")

    # --- Filas ------------------------------------------------------------

    def expr_lectura(self, columna):
        """Cada valor se lee como texto, igual que se va a escribir después."""
        ident = self.ident(columna["nombre"])
        if self.es_binaria(columna):
            return "CONCAT('0x', HEX(" + ident + "))"
        return "CAST(" + ident + " AS CHAR)"

    def sql_leer_filas(self, tabla, columnas):
        return ("SELECT JSON_ARRAY(" +
                ", ".join(self.expr_lectura(c) for c in columnas) +
                ") FROM " + self.tabla_sql(tabla) +
                self.orden_clave(columnas) +
                " LIMIT " + str(LIMITE_FILAS + 1) + ";")

    @staticmethod
    def fila_desde(fila):
        return {"id": None, "valores": list(fila)}

    def condicion_sin_clave(self, columnas, fila):
        # Sin clave primaria no hay otra forma de señalar la fila que por su
        # contenido completo. Se compara el texto leído con el mismo texto,
        # así un FLOAT o una fecha no fallan por redondeos o formatos.
        return " AND ".join(
            self.expr_lectura(c) + " <=> " +
            ("NULL" if fila["valores"][i] is None
             else self.literal(fila["valores"][i]))
            for i, c in enumerate(columnas))

    def sql_insertar_vacia(self, tabla):
        return "INSERT INTO " + self.tabla_sql(tabla) + " () VALUES ();"

    # Tras un UPDATE o DELETE de una fila: cuántas cambiaron (ver `contar`).
    FIN_CAMBIO_FILA = " LIMIT 1;\nSELECT ROW_COUNT();"

    @staticmethod
    def contar(filas):
        """Filas afectadas, según lo que devolvió SELECT ROW_COUNT()."""
        return int(filas[-1]) if filas else 0

    # --- Usuarios y privilegios -------------------------------------------

    def validar_usuario(self, nombre):
        if not nombre:
            return "El usuario necesita un nombre."
        if len(nombre) > self.MAX_USUARIO:
            return ("El nombre no puede tener más de " +
                    str(self.MAX_USUARIO) + " caracteres.")
        if not self.USUARIO_RE.match(nombre):
            return ("Nombre no válido. Use solo letras sin tilde, dígitos, "
                    "puntos, guiones y guiones bajos.")
        return None

    def validar_host(self, host):
        if not host:
            return "Indique desde qué equipo se conecta el usuario."
        if not self.HOST_RE.match(host):
            return ("Equipo no válido. Escriba un nombre, una dirección IP, "
                    "localhost o % para cualquier equipo.")
        return None

    def cuenta(self, usuario):
        return self.literal(usuario["nombre"]) + "@" + self.literal(usuario["host"])

    def listar_usuarios(self, correr):
        internas = ", ".join(self.literal(c) for c in self.CUENTAS_INTERNAS)
        filas = self.consultar(correr, (
            "SELECT JSON_ARRAY(User, Host) FROM mysql.user "
            "WHERE User NOT IN (" + internas + ") AND User <> '' "
            "AND Host <> '' ORDER BY User, Host;"))
        return [{"nombre": f[0], "host": f[1],
                 "etiqueta": f[0] + "@" + f[1]} for f in filas]

    def sql_crear_usuario(self, nombre, host, clave):
        return ("CREATE USER " + self.literal(nombre) + "@" +
                self.literal(host) + " IDENTIFIED BY " +
                self.literal(clave) + ";")

    @staticmethod
    def escapar_comodines(bd):
        # En GRANT, _ y % del nombre de la base son comodines: `mi_base`.*
        # también valdría para "miXbase". Escapados, se refieren solo a ella.
        return bd.replace("_", "\\_").replace("%", "\\%")

    def leer_privilegios(self, correr, bd, usuario):
        """Privilegio -> formas del nombre de la base bajo las que figura."""
        grantee = "'" + usuario["nombre"] + "'@'" + usuario["host"] + "'"
        filas = self.consultar(correr, (
            "SELECT JSON_ARRAY(PRIVILEGE_TYPE, TABLE_SCHEMA) "
            "FROM information_schema.SCHEMA_PRIVILEGES "
            "WHERE GRANTEE = " + self.literal(grantee) +
            " AND TABLE_SCHEMA IN (" + self.literal(bd) + ", " +
            self.literal(self.escapar_comodines(bd)) + ");"))
        actuales = {}
        for privilegio, esquema in filas:
            actuales.setdefault(privilegio, []).append(esquema)
        return actuales

    def aplicar_privilegios(self, correr, bd, usuario, actuales,
                            agregar, quitar):
        orden = [p for p, _ in self.PRIVILEGIOS]
        cuenta = self.cuenta(usuario)
        sentencias = []

        if agregar:
            sentencias.append(
                "GRANT " + ", ".join(p for p in orden if p in agregar) +
                " ON " + self.ident(self.escapar_comodines(bd)) + ".* TO " +
                cuenta + ";")

        # Se revoca bajo el mismo nombre con que se otorgó: si lo otorgó
        # otra herramienta sin escapar los comodines, hay que quitarlo así.
        por_esquema = {}
        for privilegio in orden:
            if privilegio in quitar:
                for esquema in actuales.get(privilegio, []):
                    por_esquema.setdefault(esquema, []).append(privilegio)
        for esquema, privilegios in por_esquema.items():
            sentencias.append(
                "REVOKE " + ", ".join(privilegios) + " ON " +
                self.ident(esquema) + ".* FROM " + cuenta + ";")

        if sentencias:
            self.consultar(correr, "\n".join(sentencias))


# --- PostgreSQL ----------------------------------------------------------

# Esquemas que son del usuario y no del sistema, sobre el alias n de
# pg_namespace.
_ESQUEMAS_USUARIO = (r"n.nspname NOT IN ('pg_catalog', 'information_schema') "
                     r"AND n.nspname NOT LIKE 'pg\_%'")


class PostgreSQL(Motor):
    clave = "postgresql"
    CLIENTE = "psql"
    MAX_NOMBRE = 63
    MAX_USUARIO = 63
    TIPO_ID = "integer"

    TIPOS = ["integer", "bigint", "smallint", "numeric(10,2)", "real",
             "double precision", "boolean", "varchar(255)", "char(10)",
             "text", "date", "timestamp", "timestamptz", "time",
             "json", "jsonb", "uuid", "bytea"]

    CODIFICACIONES = [
        ("UTF8", "UTF8 - Unicode"),
        ("LATIN1", "LATIN1 - Europa occidental (ISO 8859-1)"),
        ("LATIN9", "LATIN9 - Europa occidental con euro (ISO 8859-15)"),
        ("WIN1252", "WIN1252 - Windows, Europa occidental"),
        ("LATIN2", "LATIN2 - Europa central (ISO 8859-2)"),
        ("SQL_ASCII", "SQL_ASCII - sin codificación declarada"),
    ]

    PRIVILEGIOS_BASE = ("CONNECT", "CREATE", "TEMPORARY")
    PRIVILEGIOS = [
        ("CONNECT", "conectarse a la base de datos"),
        ("CREATE", "crear esquemas"),
        ("TEMPORARY", "crear tablas temporales"),
        ("SELECT", "leer datos de las tablas"),
        ("INSERT", "agregar filas"),
        ("UPDATE", "modificar filas"),
        ("DELETE", "eliminar filas"),
        ("TRUNCATE", "vaciar tablas"),
        ("REFERENCES", "crear claves foráneas"),
        ("TRIGGER", "crear disparadores"),
    ]
    NOTA_PRIVILEGIOS = (
        "Los privilegios de tablas se aplican a todas las tablas de la base, "
        "también a las que se creen después, y aparecen marcados solo si el "
        "usuario los tiene sobre todas. Cualquier usuario puede conectarse "
        "mientras CONNECT siga concedido a PUBLIC, aunque aquí figure "
        "desmarcado.")

    CMD_INICIAR = _CORRE + r'''
corre postgres postmaster && exit 0
''' + _SIN_SYSTEMD + r'''
systemctl start postgresql 2>/dev/null
for s in $(systemctl list-unit-files 'postgresql*.service' --no-legend 2>/dev/null | awk '{print $1}' | grep -v '@'); do
  systemctl start "$s" 2>/dev/null
done
for i in 1 2 3 4 5 6 7 8 9 10; do
  corre postgres postmaster && exit 0
  sleep 1
done
echo "No se pudo iniciar el servicio. Revise systemctl status postgresql." >&2
exit 1
'''

    def leer_version(self, linea):
        self.nombre = "PostgreSQL"
        super().leer_version(linea)

    def como_postgres(self, programa, previo=""):
        """El comando que ejecuta `programa` como el usuario postgres.

        `programa` es una línea de shell que puede usar $U, el superusuario
        del motor. `previo` corre antes, todavía como root; lo que defina hay
        que exportarlo, porque la rama de su lo vuelve a leer del entorno.
        """
        # Se entra como el superusuario postgres, que es como PostgreSQL deja
        # administrar el servidor sin contraseña. `cd /` evita el aviso de que
        # postgres no puede entrar en el directorio de root.
        #
        # Para cambiar de usuario se usa sudo, como en cualquier servidor. Un
        # contenedor no suele tenerlo, pero sí alguna de las otras: runuser
        # (Debian), gosu (imagen oficial de postgres) o su-exec (Alpine); su
        # queda como último recurso.
        #
        # La imagen oficial permite cambiar el superusuario con POSTGRES_USER;
        # docker exec trae las variables del contenedor, así que se respeta.
        # En un servidor no existe y queda en postgres, como siempre.
        return ('cd / || exit 1\n'
                'U="${POSTGRES_USER:-postgres}"; export U\n' + previo +
                'if command -v sudo >/dev/null 2>&1; then '
                'exec sudo -u postgres -- ' + programa + '\n'
                'elif command -v runuser >/dev/null 2>&1; then '
                'exec runuser -u postgres -- ' + programa + '\n'
                'elif command -v gosu >/dev/null 2>&1; then '
                'exec gosu postgres ' + programa + '\n'
                'elif command -v su-exec >/dev/null 2>&1; then '
                'exec su-exec postgres ' + programa + '\n'
                'else exec su -s /bin/sh postgres -c ' +
                shlex.quote('exec ' + programa) + '\n'
                'fi')

    def psql(self, bd, opciones):
        return (shlex.quote(self.cliente) + " -X -q " + opciones +
                " -v ON_ERROR_STOP=1 -d " + shlex.quote(bd or "postgres") +
                ' -U "$U"')

    def preparar(self, sql, bd):
        cmd = self.como_postgres(self.psql(bd, "-A -t"))
        return cmd, ("SET client_encoding = 'UTF8';\n"
                     "SET standard_conforming_strings = on;\n" + sql)

    def error(self, resultado):
        texto = resultado.stderr.strip() or resultado.stdout.strip()
        texto = re.sub(r"psql:<stdin>:\d+: ", "", texto)
        if not texto:
            return ErrorBD("El cliente terminó con el código " +
                           str(resultado.exit_status) + ".")
        if ("could not connect" in texto or "connection to server" in texto
                or "No such file or directory" in texto):
            return ErrorBD(SIN_SERVICIO + texto)
        return ErrorBD(texto)

    def ident(self, nombre):
        return '"' + nombre.replace('"', '""') + '"'

    # --- Exportar e importar ----------------------------------------------

    # Un esquema es parte de la base, así que CREATE SCHEMA es normal; lo
    # que cambia de base es \connect (o \c), que escribe pg_dumpall.
    CAMBIO_BASE = re.compile(
        rb"\s*(CREATE\s+DATABASE\b|DROP\s+DATABASE\b|\\c(onnect)?\b)", re.I)

    def cmd_exportar(self, bd, solo_estructura):
        # pg_dump está junto a psql. Sin dueños ni privilegios: los roles de
        # este servidor no tienen por qué existir donde se cargue el volcado.
        previo = ('d=$(dirname ' + shlex.quote(self.cliente) + ')\n'
                  'if [ -x "$d/pg_dump" ]; then P="$d/pg_dump"; '
                  'else P=$(command -v pg_dump); fi\n'
                  'if [ -z "$P" ]; then\n'
                  '  echo "No se encontró pg_dump en el servidor." >&2; '
                  'exit 127\n'
                  'fi\n'
                  'export P\n')
        dump = ('"$P" --no-owner --no-privileges --encoding=UTF8' +
                (" --schema-only" if solo_estructura else "") +
                " -d " + shlex.quote(bd) + ' -U "$U"')
        return self.como_postgres(dump, previo), None

    def cmd_importar(self, bd):
        # Lo que devuelvan las consultas del volcado (pg_dump escribe algunos
        # SELECT) va a /dev/null: esa salida no se lee mientras se manda el
        # archivo, y si se acumulara, el canal se trabaría.
        return self.como_postgres(self.psql(bd, "-o /dev/null")), None

    def literal(self, texto):
        # Con standard_conforming_strings activado (se fuerza en preparar) la
        # barra invertida no es especial y basta con doblar las comillas.
        return "'" + texto.replace("'", "''") + "'"

    def etiqueta_tabla(self, tabla):
        if tabla.esquema == "public":
            return tabla.nombre
        return tabla.esquema + "." + tabla.nombre

    # --- Bases de datos ---------------------------------------------------

    def listar_bases(self, correr):
        filas = self.consultar(correr, (
            "SELECT json_build_array(datname, pg_encoding_to_char(encoding), "
            "datcollate) FROM pg_database "
            "WHERE NOT datistemplate AND datname <> 'postgres' "
            "ORDER BY datname;"))
        return [{"nombre": f[0], "codificacion": f[1] or "",
                 "intercalacion": f[2] or ""} for f in filas]

    def listar_codificaciones(self, correr):
        return list(self.CODIFICACIONES), "UTF8"

    def sql_crear_base(self, nombre, codificacion):
        # template1 lleva la codificación del clúster; template0 acepta otra.
        # Y una codificación que no sea UTF8 no casa con una configuración
        # regional UTF-8, así que para esas se usa la regional C, que sirve
        # con cualquiera.
        sql = ("CREATE DATABASE " + self.ident(nombre) + " WITH ENCODING " +
               self.literal(codificacion) + " TEMPLATE template0")
        if codificacion != "UTF8":
            sql += " LC_COLLATE 'C' LC_CTYPE 'C'"
        return sql + ";"

    # --- Tablas -----------------------------------------------------------

    def tabla_nueva(self, bd, nombre):
        return Tabla("public", nombre)

    def listar_tablas(self, correr, bd):
        filas = self.consultar(correr, (
            "SELECT json_build_array(n.nspname, c.relname, "
            "GREATEST(c.reltuples, 0)::bigint) "
            "FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace "
            "WHERE c.relkind IN ('r', 'p') AND " + _ESQUEMAS_USUARIO +
            " ORDER BY n.nspname <> 'public', n.nspname, c.relname;"), bd)
        return [Tabla(f[0], f[1], int(f[2] or 0)) for f in filas]

    def columnas(self, correr, bd, tabla):
        filas = self.consultar(correr, (
            "SELECT json_build_array(a.attname, "
            "format_type(a.atttypid, a.atttypmod), t.typname, "
            "NOT a.attnotnull, COALESCE(a.attnum = ANY (i.indkey), false), "
            "pg_get_expr(d.adbin, d.adrelid), a.attidentity::text) "
            "FROM pg_attribute a "
            "JOIN pg_type t ON t.oid = a.atttypid "
            "LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid "
            "AND d.adnum = a.attnum "
            "LEFT JOIN pg_index i ON i.indrelid = a.attrelid AND i.indisprimary "
            "WHERE a.attrelid = " + self.literal(self.tabla_sql(tabla)) +
            "::regclass AND a.attnum > 0 AND NOT a.attisdropped "
            "ORDER BY a.attnum;"), bd)
        return [self.leer_columna(f) for f in filas]

    @staticmethod
    def leer_columna(fila):
        nombre, tipo, base, nulo, clave, pred, identidad = fila
        auto = identidad in ("a", "d")
        if auto:
            extra = "identidad"
        elif pred and pred.startswith("nextval("):
            extra = "serial"
        else:
            extra = ""
        # pg_get_expr devuelve el valor ya escrito en SQL ('abc'::text, 0,
        # now()...): se trata como expresión y vuelve al servidor idéntico.
        return {
            "nombre": nombre, "tipo": tipo, "tipo_base": base or "",
            "nulo": bool(nulo), "clave": bool(clave), "auto": auto,
            "pred_modo": PRED_EXPR if pred is not None else SIN_PRED,
            "pred_valor": pred or "", "en_actualizar": None,
            "solo_lectura": False, "extra": extra,
        }

    def definicion_columna(self, columna):
        partes = [self.ident(columna["nombre"]), columna["tipo"]]
        if columna["auto"]:
            partes.append("GENERATED BY DEFAULT AS IDENTITY")
        if not columna["nulo"]:
            partes.append("NOT NULL")
        pred = self.sql_predeterminado(columna)
        if pred is not None and not columna["auto"]:
            partes.append("DEFAULT " + pred)
        return " ".join(partes)

    def sql_modificar_columna(self, tabla, original, nueva):
        cambios = self.cambio_columna(original, nueva)
        if not cambios:
            return None

        alter = ("ALTER TABLE " + self.tabla_sql(tabla) + " ALTER COLUMN " +
                 self.ident(original["nombre"]) + " ")
        sentencias = []

        # El orden importa: una identidad no convive con un valor
        # predeterminado ni con NULL, y el cambio de nombre va al final
        # porque todo lo anterior usa el nombre viejo.
        if original["auto"] and not nueva["auto"]:
            sentencias.append(alter + "DROP IDENTITY IF EXISTS;")
        if "tipo" in cambios:
            sentencias.append(alter + "TYPE " + nueva["tipo"] + " USING " +
                              self.ident(original["nombre"]) + "::" +
                              nueva["tipo"] + ";")
        if cambios & {"pred_modo", "pred_valor"}:
            pred = self.sql_predeterminado(nueva)
            sentencias.append(alter + ("DROP DEFAULT;" if pred is None
                                       else "SET DEFAULT " + pred + ";"))
        if "nulo" in cambios:
            sentencias.append(alter + ("DROP NOT NULL;" if nueva["nulo"]
                                       else "SET NOT NULL;"))
        if nueva["auto"] and not original["auto"]:
            sentencias.append(alter + "ADD GENERATED BY DEFAULT AS IDENTITY;")
        if "nombre" in cambios:
            sentencias.append(
                "ALTER TABLE " + self.tabla_sql(tabla) + " RENAME COLUMN " +
                self.ident(original["nombre"]) + " TO " +
                self.ident(nueva["nombre"]) + ";")

        # En PostgreSQL la estructura también es transaccional: si un paso
        # falla, no queda la columna a medio cambiar.
        return "BEGIN;\n" + "\n".join(sentencias) + "\nCOMMIT;"

    def sql_renombrar_tabla(self, tabla, nuevo):
        return ("ALTER TABLE " + self.tabla_sql(tabla) + " RENAME TO " +
                self.ident(nuevo) + ";")

    # --- Filas ------------------------------------------------------------

    def sql_leer_filas(self, tabla, columnas):
        # Todo se lee como texto: es exactamente la forma en que PostgreSQL lo
        # vuelve a aceptar (fechas, números exactos, arrays, bytea).
        # ctid identifica la fila física cuando la tabla no tiene clave.
        valores = ["ctid::text"] + [self.ident(c["nombre"]) + "::text"
                                    for c in columnas]
        return ("SELECT json_build_array(" + ", ".join(valores) +
                ") FROM " + self.tabla_sql(tabla) +
                self.orden_clave(columnas) +
                " LIMIT " + str(LIMITE_FILAS + 1) + ";")

    @staticmethod
    def fila_desde(fila):
        return {"id": fila[0], "valores": list(fila[1:])}

    def condicion_sin_clave(self, columnas, fila):
        return "ctid = " + self.literal(fila["id"])

    def sql_insertar_vacia(self, tabla):
        return "INSERT INTO " + self.tabla_sql(tabla) + " DEFAULT VALUES;"

    FIN_CAMBIO_FILA = " RETURNING 1;"

    @staticmethod
    def contar(filas):
        """Filas afectadas: RETURNING 1 devuelve una línea por cada una."""
        return len(filas)

    # --- Usuarios y privilegios -------------------------------------------

    def listar_usuarios(self, correr):
        filas = self.consultar(correr, (
            "SELECT json_build_array(rolname, rolcanlogin) FROM pg_roles "
            "WHERE rolname !~ '^pg_' ORDER BY rolname;"))
        return [{"nombre": f[0], "host": None,
                 "etiqueta": f[0] + ("" if f[1] else
                                     " (rol sin inicio de sesión)")}
                for f in filas]

    def sql_crear_usuario(self, nombre, host, clave):
        return ("CREATE ROLE " + self.ident(nombre) + " LOGIN PASSWORD " +
                self.literal(clave) + ";")

    def leer_privilegios(self, correr, bd, usuario):
        """Privilegio -> None. Solo cuentan los concedidos explícitamente."""
        rol = ("(SELECT oid FROM pg_roles WHERE rolname = " +
               self.literal(usuario["nombre"]) + ")")
        tablas = ("SELECT c.oid, c.relacl FROM pg_class c "
                  "JOIN pg_namespace n ON n.oid = c.relnamespace "
                  "WHERE c.relkind IN ('r', 'p') AND " + _ESQUEMAS_USUARIO)
        filas = self.consultar(correr, (
            "WITH t AS (" + tablas + ") "
            "SELECT json_build_array(a.privilege_type) "
            "FROM pg_database d, aclexplode(d.datacl) a "
            "WHERE d.datname = current_database() AND a.grantee = " + rol +
            " UNION ALL "
            "SELECT json_build_array(a.privilege_type) "
            "FROM t, aclexplode(t.relacl) a WHERE a.grantee = " + rol +
            " GROUP BY a.privilege_type "
            "HAVING count(DISTINCT t.oid) = (SELECT count(*) FROM t);"), bd)
        return {f[0]: None for f in filas}

    def aplicar_privilegios(self, correr, bd, usuario, actuales,
                            agregar, quitar):
        esquemas = [f[0] for f in self.consultar(correr, (
            "SELECT json_build_array(n.nspname) FROM pg_namespace n "
            "WHERE " + _ESQUEMAS_USUARIO + " ORDER BY n.nspname;"), bd)]

        orden = [p for p, _ in self.PRIVILEGIOS]
        rol = self.ident(usuario["nombre"])
        base = self.ident(bd)
        lista_esquemas = ", ".join(self.ident(e) for e in esquemas)

        def de(conjunto, nivel_base):
            return [p for p in orden if p in conjunto and
                    (p in self.PRIVILEGIOS_BASE) == nivel_base]

        sentencias = []
        if de(agregar, True):
            sentencias.append("GRANT " + ", ".join(de(agregar, True)) +
                              " ON DATABASE " + base + " TO " + rol + ";")
        if de(quitar, True):
            sentencias.append("REVOKE " + ", ".join(de(quitar, True)) +
                              " ON DATABASE " + base + " FROM " + rol + ";")

        if esquemas:
            dar = ", ".join(de(agregar, False))
            sacar = ", ".join(de(quitar, False))
            if dar:
                sentencias += [
                    "GRANT USAGE ON SCHEMA " + lista_esquemas + " TO " + rol + ";",
                    "GRANT " + dar + " ON ALL TABLES IN SCHEMA " +
                    lista_esquemas + " TO " + rol + ";",
                    "ALTER DEFAULT PRIVILEGES IN SCHEMA " + lista_esquemas +
                    " GRANT " + dar + " ON TABLES TO " + rol + ";",
                ]
            if sacar:
                sentencias += [
                    "REVOKE " + sacar + " ON ALL TABLES IN SCHEMA " +
                    lista_esquemas + " FROM " + rol + ";",
                    "ALTER DEFAULT PRIVILEGES IN SCHEMA " + lista_esquemas +
                    " REVOKE " + sacar + " ON TABLES FROM " + rol + ";",
                ]
            # Insertar en una tabla con columna serial o de identidad
            # necesita usar su secuencia.
            finales = (set(actuales) | set(agregar)) - set(quitar)
            if finales & {"INSERT", "UPDATE"} and agregar & {"INSERT", "UPDATE"}:
                sentencias.append(
                    "GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA " +
                    lista_esquemas + " TO " + rol + ";")

        if sentencias:
            self.consultar(correr, "BEGIN;\n" + "\n".join(sentencias) +
                           "\nCOMMIT;", bd)


MOTORES = {MySQL.clave: MySQL, PostgreSQL.clave: PostgreSQL}
