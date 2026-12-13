//! Lo común a los motores: detección, citas y el SQL que comparten.

use std::collections::{BTreeMap, BTreeSet};

use super::json::{self, Dato};
use super::{mysql, postgres};
use crate::shell::citar;

/// Filas que se traen de una tabla. Una tabla de millones de filas no cabe
/// en una lista, y tampoco tiene sentido recorrerla fila por fila.
pub const LIMITE_FILAS: usize = 1000;

pub const SIN_SERVICIO: &str =
    "No se pudo conectar con el motor de base de datos. Compruebe que el servicio está en ejecución.\n\n";

/// El motor rechazó la operación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorBd {
    /// El motor no dejó entrar a root: hace falta su contraseña.
    Acceso,
    /// El mensaje es el del propio motor.
    Otro(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tabla {
    /// La base de datos en MySQL, el esquema en PostgreSQL.
    pub esquema: String,
    pub nombre: String,
    /// Estimación del motor, no un recuento exacto.
    pub filas: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base {
    pub nombre: String,
    pub codificacion: String,
    pub intercalacion: String,
}

/// Modo del valor predeterminado de una columna.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pred {
    Ninguno,
    Valor,
    Nulo,
    Expresion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Columna {
    pub nombre: String,
    pub tipo: String,
    /// El tipo sin tamaño ni adornos, como lo nombra el motor.
    pub tipo_base: String,
    pub nulo: bool,
    pub clave: bool,
    pub auto: bool,
    pub pred_modo: Pred,
    pub pred_valor: String,
    /// MySQL: lo que sigue a ON UPDATE, que hay que conservar al modificar.
    pub en_actualizar: Option<String>,
    /// La calcula el motor: no se le puede dar un valor.
    pub solo_lectura: bool,
    /// Lo que el motor dice de la columna; `None` en una que todavía no
    /// existe en el servidor.
    pub extra: Option<String>,
}

impl Columna {
    pub fn vacia() -> Self {
        Self {
            nombre: String::new(),
            tipo: String::new(),
            tipo_base: String::new(),
            nulo: true,
            clave: false,
            auto: false,
            pred_modo: Pred::Ninguno,
            pred_valor: String::new(),
            en_actualizar: None,
            solo_lectura: false,
            extra: None,
        }
    }
}

/// Una fila leída. `id` identifica la fila física cuando el motor lo da
/// (el `ctid` de PostgreSQL).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fila {
    pub id: Option<String>,
    pub valores: Vec<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usuario {
    pub nombre: String,
    /// MySQL identifica al usuario por nombre y equipo.
    pub host: Option<String>,
    pub etiqueta: String,
}

/// Privilegio y, en MySQL, las formas del nombre de la base bajo las que
/// figura. En el orden en que el motor los devolvió.
pub type Privilegios = Vec<(String, Vec<String>)>;

/// Lo que se corre y lo que va por su entrada estándar. Si el motor pide
/// contraseña, quien ejecuta la pone como primera línea de la entrada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comando {
    pub texto: String,
    pub entrada: String,
}

/// Qué cambió entre dos definiciones de columna.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cambios {
    pub nombre: bool,
    pub tipo: bool,
    pub nulo: bool,
    pub pred: bool,
    pub auto: bool,
}

impl Cambios {
    pub fn alguno(&self) -> bool {
        self.nombre || self.tipo || self.nulo || self.pred || self.auto
    }
}

fn nombre_valido(nombre: &str) -> bool {
    let mut letras = nombre.chars();
    letras.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && letras.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Nombres nuevos de bases, tablas y columnas. Los que ya existen en el
/// servidor pueden ser cualquier cosa y se citan al usarlos; lo que se crea
/// desde aquí se limita a lo que funciona igual en los dos motores.
/// Texto del error, o `None` si el nombre sirve.
pub fn validar_nombre(nombre: &str, que: &str, maximo: usize) -> Option<String> {
    if nombre.is_empty() {
        return Some(format!("{que} necesita un nombre."));
    }
    if nombre.chars().count() > maximo {
        return Some(format!("El nombre no puede tener más de {maximo} caracteres."));
    }
    if !nombre_valido(nombre) {
        return Some(
            "Nombre no válido. Debe empezar con una letra o un guion bajo y contener solo letras sin tilde, dígitos y \
             guiones bajos."
                .to_owned(),
        );
    }
    None
}

/// Tipos y expresiones van tal cual en el SQL. No es una barrera de
/// seguridad (quien los escribe ya administra el motor como root), sino una
/// forma de que un error de tipeo no acabe ejecutando una segunda sentencia.
pub fn validar_fragmento(texto: &str, que: &str) -> Option<String> {
    if texto.is_empty() {
        return Some(format!("{que} no puede quedar vacío."));
    }
    if texto.contains(';') || texto.contains('\n') || texto.contains("--") || texto.contains("/*") {
        return Some(format!("{que} no puede contener «;», saltos de línea ni comentarios."));
    }
    None
}

// `corre nombre...`: éxito si hay un proceso con alguno de esos nombres. Las
// imágenes de contenedor casi nunca traen pgrep; /proc/*/comm existe siempre.
pub(super) const CORRE: &str = r#"
corre() {
  for n in "$@"; do
    pgrep -x "$n" >/dev/null 2>&1 && return 0
    grep -qsx "$n" /proc/[0-9]*/comm 2>/dev/null && return 0
  done
  return 1
}
"#;

// Sin systemd no hay forma de iniciar el servicio desde aquí: dentro de un
// contenedor el motor es el propio proceso principal, y se arranca con el
// contenedor.
pub(super) const SIN_SYSTEMD: &str = r#"
if ! command -v systemctl >/dev/null 2>&1; then
  echo "Este sistema no tiene systemd (por ejemplo, dentro de un contenedor), así que el servicio no se puede iniciar desde aquí. Si es un contenedor, reinícielo desde el gestor de contenedores." >&2
  exit 1
fi
"#;

// Una sola ida y vuelta. Por cada motor instalado sale una línea:
//     clave|cliente|si o no (en ejecución)|salida de --version
// Los servidores viven en sbin, que no siempre está en el PATH de un usuario
// normal, y PostgreSQL deja los suyos en un directorio por versión.
const SCRIPT_DETECCION: &str = r#"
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
"#;

pub fn cmd_deteccion() -> String {
    format!("sh -c {}", citar(&format!("{CORRE}{SCRIPT_DETECCION}")))
}

/// El primer número con puntos (`10.11.6`) de `texto`.
pub(super) fn numero_con_puntos(texto: &str) -> Option<&str> {
    let bytes = texto.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let inicio = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let mut fin = i;
        while fin + 1 < bytes.len() && bytes[fin] == b'.' && bytes[fin + 1].is_ascii_digit() {
            fin += 1;
            while fin < bytes.len() && bytes[fin].is_ascii_digit() {
                fin += 1;
            }
        }
        if fin > i {
            return Some(&texto[inicio..fin]);
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clase {
    MySql,
    PostgreSql,
}

/// Un motor instalado en el servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Motor {
    pub clase: Clase,
    /// El cliente de línea de comandos, con su ruta si se la encontró.
    pub cliente: String,
    pub activo: bool,
    pub nombre: String,
    pub version: String,
    pub es_mariadb: bool,
}

/// Las filas que contestó el motor.
pub type Filas = [Vec<Dato>];

pub(super) fn dato(fila: &[Dato], indice: usize) -> &Dato {
    fila.get(indice).unwrap_or(&Dato::Nulo)
}

impl Motor {
    /// Los motores instalados, a partir de la salida de `cmd_deteccion`.
    pub fn detectar(salida: &str) -> Vec<Motor> {
        let mut motores = Vec::new();
        for linea in salida.lines() {
            let partes: Vec<&str> = linea.splitn(4, '|').map(str::trim).collect();
            let [clave, cliente, activo, version] = partes[..] else {
                continue;
            };
            let clase = match clave {
                "mysql" => Clase::MySql,
                "postgresql" => Clase::PostgreSql,
                _ => continue,
            };
            let es_mariadb = clase == Clase::MySql && version.to_lowercase().contains("mariadb");
            let (nombre, numero) = match clase {
                Clase::MySql => (if es_mariadb { "MariaDB" } else { "MySQL" }, mysql::version(version)),
                Clase::PostgreSql => ("PostgreSQL", numero_con_puntos(version)),
            };
            let por_defecto = match clase {
                Clase::MySql => "mysql",
                Clase::PostgreSql => "psql",
            };
            motores.push(Motor {
                clase,
                cliente: if cliente.is_empty() { por_defecto } else { cliente }.to_owned(),
                activo: activo == "si",
                nombre: nombre.to_owned(),
                version: numero.unwrap_or_default().to_owned(),
                es_mariadb,
            });
        }
        motores
    }

    pub fn clave(&self) -> &'static str {
        match self.clase {
            Clase::MySql => "mysql",
            Clase::PostgreSql => "postgresql",
        }
    }

    pub fn etiqueta(&self) -> String {
        let version = if self.version.is_empty() { String::new() } else { format!(" {}", self.version) };
        format!("{}{version}{}", self.nombre, if self.activo { " (en ejecución)" } else { " (detenido)" })
    }

    fn mysql(&self) -> bool {
        self.clase == Clase::MySql
    }

    // --- Lo propio de cada motor ---------------------------------------

    pub fn max_nombre(&self) -> usize {
        if self.mysql() { 64 } else { 63 }
    }

    pub fn max_usuario(&self) -> usize {
        if self.mysql() { 32 } else { 63 }
    }

    /// MySQL identifica al usuario por nombre y equipo.
    pub fn usa_host(&self) -> bool {
        self.mysql()
    }

    /// En PostgreSQL una columna identidad tampoco admite NULL.
    pub fn auto_sin_nulo(&self) -> bool {
        !self.mysql()
    }

    /// Sugerencias para el tipo de una columna.
    pub fn tipos(&self) -> &'static [&'static str] {
        if self.mysql() { mysql::TIPOS } else { postgres::TIPOS }
    }

    /// Tipo de la columna id que se propone.
    pub fn tipo_id(&self) -> &'static str {
        if self.mysql() { "INT" } else { "integer" }
    }

    /// (privilegio, descripción).
    pub fn privilegios(&self) -> &'static [(&'static str, &'static str)] {
        if self.mysql() { mysql::PRIVILEGIOS } else { postgres::PRIVILEGIOS }
    }

    pub fn nota_privilegios(&self) -> &'static str {
        if self.mysql() { mysql::NOTA_PRIVILEGIOS } else { postgres::NOTA_PRIVILEGIOS }
    }

    /// El script que inicia el servicio.
    pub fn cmd_iniciar(&self) -> String {
        if self.mysql() { mysql::cmd_iniciar() } else { postgres::cmd_iniciar() }
    }

    /// Cómo mandar `sql` al motor.
    pub fn preparar(&self, sql: &str, bd: Option<&str>, con_clave: bool) -> Comando {
        if self.mysql() { mysql::preparar(self, sql, bd, con_clave) } else { postgres::preparar(self, sql, bd) }
    }

    /// El error de un comando que terminó mal.
    pub fn error(&self, codigo: i32, salida: &str, errores: &str) -> ErrorBd {
        let texto = if errores.trim().is_empty() { salida.trim() } else { errores.trim() };
        if self.mysql() { mysql::error(codigo, texto) } else { postgres::error(codigo, texto) }
    }

    /// Las filas JSON de lo que contestó el motor, una por línea.
    pub fn leer(&self, salida: &str) -> Result<Vec<Vec<Dato>>, ErrorBd> {
        let mut filas = Vec::new();
        for linea in salida.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let fila = json::fila(linea).ok_or_else(|| ErrorBd::Otro(format!("Respuesta inesperada del servidor:\n\n{linea}")))?;
            filas.push(fila);
        }
        Ok(filas)
    }

    /// El comando cuyo resultado es el volcado en SQL plano.
    pub fn cmd_exportar(&self, bd: &str, solo_estructura: bool, con_clave: bool) -> Comando {
        let texto = if self.mysql() {
            mysql::cmd_exportar(self, bd, solo_estructura, con_clave)
        } else {
            postgres::cmd_exportar(self, bd, solo_estructura)
        };
        Comando { texto, entrada: String::new() }
    }

    /// El comando al que se le manda el volcado por la entrada.
    pub fn cmd_importar(&self, bd: &str, con_clave: bool) -> Comando {
        let texto = if self.mysql() { mysql::cmd_importar(self, bd, con_clave) } else { postgres::cmd_importar(self, bd) };
        Comando { texto, entrada: String::new() }
    }

    /// Si una línea de un volcado cambia de base de datos. Al importar a
    /// una base nueva no se puede dejar que el archivo escriba en otra.
    pub fn cambia_de_base(&self, linea: &[u8]) -> bool {
        if self.mysql() { mysql::cambia_de_base(linea) } else { postgres::cambia_de_base(linea) }
    }

    /// Para revisar un volcado línea por línea, en orden.
    pub fn revisor(&self) -> Revisor<'_> {
        Revisor { motor: self, en_copy: false }
    }

    pub fn ident(&self, nombre: &str) -> String {
        if self.mysql() { format!("`{}`", nombre.replace('`', "``")) } else { format!("\"{}\"", nombre.replace('"', "\"\"")) }
    }

    pub fn literal(&self, texto: &str) -> String {
        if self.mysql() {
            // Comillas dobladas en vez de \' : con el modo
            // NO_BACKSLASH_ESCAPES tampoco hay forma de cerrar la cadena
            // antes de tiempo. La barra doblada cuenta con que `preparar`
            // quita ese modo de la sesión.
            format!("'{}'", texto.replace('\\', "\\\\").replace('\'', "''"))
        } else {
            // Con standard_conforming_strings activado (se fuerza en
            // preparar) la barra invertida no es especial.
            format!("'{}'", texto.replace('\'', "''"))
        }
    }

    pub fn etiqueta_tabla(&self, tabla: &Tabla) -> String {
        if self.mysql() || tabla.esquema == "public" { tabla.nombre.clone() } else { format!("{}.{}", tabla.esquema, tabla.nombre) }
    }

    pub fn es_binaria(&self, columna: &Columna) -> bool {
        self.mysql() && mysql::BINARIOS.contains(&columna.tipo_base.as_str())
    }

    pub fn valor_sql(&self, columna: &Columna, valor: Option<&str>) -> String {
        match valor {
            None => "NULL".to_owned(),
            Some(valor) if self.es_binaria(columna) && mysql::es_hexadecimal(valor) => {
                if valor.len() > 2 { valor.to_owned() } else { "''".to_owned() }
            }
            Some(valor) => self.literal(valor),
        }
    }

    /// La base que hay que elegir para consultar su catálogo: PostgreSQL
    /// solo ve el de la base a la que se conecta.
    pub fn en_base<'a>(&self, bd: &'a str) -> Option<&'a str> {
        (!self.mysql()).then_some(bd)
    }

    pub fn sql_listar_bases(&self) -> String {
        if self.mysql() { mysql::sql_listar_bases(self) } else { postgres::SQL_LISTAR_BASES.to_owned() }
    }

    pub fn leer_bases(&self, filas: &Filas) -> Vec<Base> {
        filas
            .iter()
            .map(|f| Base {
                nombre: dato(f, 0).texto_o_vacio(),
                codificacion: dato(f, 1).texto_o_vacio(),
                intercalacion: dato(f, 2).texto_o_vacio(),
            })
            .collect()
    }

    /// La consulta de las codificaciones, si hay que preguntárselas al motor.
    pub fn sql_codificaciones(&self) -> Option<String> {
        self.mysql().then(|| mysql::SQL_CODIFICACIONES.to_owned())
    }

    /// ([(valor, etiqueta)], valor predeterminado).
    pub fn leer_codificaciones(&self, filas: &Filas) -> (Vec<(String, String)>, &'static str) {
        if self.mysql() {
            let opciones = filas
                .iter()
                .map(|f| {
                    let nombre = dato(f, 0).texto_o_vacio();
                    let etiqueta = format!("{nombre} - {}", dato(f, 1).texto_o_vacio());
                    (nombre, etiqueta)
                })
                .collect();
            (opciones, "utf8mb4")
        } else {
            (postgres::CODIFICACIONES.iter().map(|(v, e)| (v.to_string(), e.to_string())).collect(), "UTF8")
        }
    }

    pub fn sql_crear_base(&self, nombre: &str, codificacion: &str) -> String {
        if self.mysql() {
            format!("CREATE DATABASE {} CHARACTER SET {codificacion};", self.ident(nombre))
        } else {
            postgres::sql_crear_base(self, nombre, codificacion)
        }
    }

    pub fn sql_eliminar_base(&self, nombre: &str) -> String {
        format!("DROP DATABASE {};", self.ident(nombre))
    }

    // --- Tablas ----------------------------------------------------------

    pub fn tabla_sql(&self, tabla: &Tabla) -> String {
        format!("{}.{}", self.ident(&tabla.esquema), self.ident(&tabla.nombre))
    }

    pub fn tabla_nueva(&self, bd: &str, nombre: &str) -> Tabla {
        Tabla { esquema: if self.mysql() { bd } else { "public" }.to_owned(), nombre: nombre.to_owned(), filas: 0 }
    }

    pub fn sql_listar_tablas(&self, bd: &str) -> String {
        if self.mysql() { mysql::sql_listar_tablas(self, bd) } else { postgres::sql_listar_tablas() }
    }

    pub fn leer_tablas(&self, filas: &Filas) -> Vec<Tabla> {
        filas
            .iter()
            .map(|f| Tabla { esquema: dato(f, 0).texto_o_vacio(), nombre: dato(f, 1).texto_o_vacio(), filas: dato(f, 2).entero() })
            .collect()
    }

    pub fn sql_eliminar_tabla(&self, tabla: &Tabla) -> String {
        format!("DROP TABLE {};", self.tabla_sql(tabla))
    }

    pub fn sql_renombrar_tabla(&self, tabla: &Tabla, nuevo: &str) -> String {
        if self.mysql() {
            let destino = Tabla { nombre: nuevo.to_owned(), ..tabla.clone() };
            format!("RENAME TABLE {} TO {};", self.tabla_sql(tabla), self.tabla_sql(&destino))
        } else {
            format!("ALTER TABLE {} RENAME TO {};", self.tabla_sql(tabla), self.ident(nuevo))
        }
    }

    // --- Columnas --------------------------------------------------------

    pub fn sql_columnas(&self, tabla: &Tabla) -> String {
        if self.mysql() { mysql::sql_columnas(self, tabla) } else { postgres::sql_columnas(self, tabla) }
    }

    pub fn leer_columnas(&self, filas: &Filas) -> Vec<Columna> {
        filas.iter().map(|f| if self.mysql() { mysql::leer_columna(self, f) } else { postgres::leer_columna(f) }).collect()
    }

    pub fn sql_predeterminado(&self, columna: &Columna) -> Option<String> {
        match columna.pred_modo {
            Pred::Ninguno => None,
            Pred::Valor => Some(self.literal(&columna.pred_valor)),
            Pred::Nulo => Some("NULL".to_owned()),
            Pred::Expresion => Some(columna.pred_valor.clone()),
        }
    }

    /// Cómo se muestra el valor predeterminado en las listas.
    pub fn texto_predeterminado(columna: &Columna) -> String {
        match columna.pred_modo {
            Pred::Ninguno => String::new(),
            Pred::Valor => format!("'{}'", columna.pred_valor),
            Pred::Nulo => "NULL".to_owned(),
            Pred::Expresion => columna.pred_valor.clone(),
        }
    }

    pub fn definicion_columna(&self, columna: &Columna) -> String {
        if self.mysql() { mysql::definicion_columna(self, columna) } else { postgres::definicion_columna(self, columna) }
    }

    pub fn sql_crear_tabla(&self, tabla: &Tabla, columnas: &[Columna]) -> String {
        let mut lineas: Vec<String> = columnas.iter().map(|c| self.definicion_columna(c)).collect();
        let claves: Vec<String> = columnas.iter().filter(|c| c.clave).map(|c| self.ident(&c.nombre)).collect();
        if !claves.is_empty() {
            lineas.push(format!("PRIMARY KEY ({})", claves.join(", ")));
        }
        format!("CREATE TABLE {} (\n    {}\n);", self.tabla_sql(tabla), lineas.join(",\n    "))
    }

    pub fn sql_agregar_columna(&self, tabla: &Tabla, columna: &Columna) -> String {
        let mut sql = format!("ALTER TABLE {} ADD COLUMN {}", self.tabla_sql(tabla), self.definicion_columna(columna));
        if columna.clave {
            sql.push_str(&format!(", ADD PRIMARY KEY ({})", self.ident(&columna.nombre)));
        }
        sql + ";"
    }

    pub fn sql_eliminar_columna(&self, tabla: &Tabla, columna: &Columna) -> String {
        format!("ALTER TABLE {} DROP COLUMN {};", self.tabla_sql(tabla), self.ident(&columna.nombre))
    }

    pub fn cambio_columna(original: &Columna, nueva: &Columna) -> Cambios {
        Cambios {
            nombre: original.nombre != nueva.nombre,
            tipo: original.tipo != nueva.tipo,
            nulo: original.nulo != nueva.nulo,
            pred: original.pred_modo != nueva.pred_modo || original.pred_valor != nueva.pred_valor,
            auto: original.auto != nueva.auto,
        }
    }

    /// El SQL que lleva `original` a `nueva`, o `None` si no cambia nada.
    pub fn sql_modificar_columna(&self, tabla: &Tabla, original: &Columna, nueva: &Columna) -> Option<String> {
        let cambios = Self::cambio_columna(original, nueva);
        if !cambios.alguno() {
            return None;
        }
        Some(if self.mysql() {
            format!(
                "ALTER TABLE {} CHANGE COLUMN {} {};",
                self.tabla_sql(tabla),
                self.ident(&original.nombre),
                self.definicion_columna(nueva)
            )
        } else {
            postgres::sql_modificar_columna(self, tabla, original, nueva, cambios)
        })
    }

    // --- Filas -----------------------------------------------------------

    pub fn sql_leer_filas(&self, tabla: &Tabla, columnas: &[Columna]) -> String {
        let valores: Vec<String> = if self.mysql() {
            columnas.iter().map(|c| mysql::expr_lectura(self, c)).collect()
        } else {
            // Todo se lee como texto: es exactamente la forma en que
            // PostgreSQL lo vuelve a aceptar. ctid identifica la fila
            // física cuando la tabla no tiene clave.
            std::iter::once("ctid::text".to_owned()).chain(columnas.iter().map(|c| format!("{}::text", self.ident(&c.nombre)))).collect()
        };
        let funcion = if self.mysql() { "JSON_ARRAY" } else { "json_build_array" };
        format!(
            "SELECT {funcion}({}) FROM {}{} LIMIT {};",
            valores.join(", "),
            self.tabla_sql(tabla),
            self.orden_clave(columnas),
            LIMITE_FILAS + 1
        )
    }

    /// (filas, hay más de las que se trajeron).
    pub fn leer_filas(&self, filas: &Filas) -> (Vec<Fila>, bool) {
        let hay_mas = filas.len() > LIMITE_FILAS;
        let leidas = filas
            .iter()
            .take(LIMITE_FILAS)
            .map(|f| {
                let textos = |desde: usize| f.iter().skip(desde).map(Dato::texto).collect();
                if self.mysql() { Fila { id: None, valores: textos(0) } } else { Fila { id: dato(f, 0).texto(), valores: textos(1) } }
            })
            .collect();
        (leidas, hay_mas)
    }

    pub fn orden_clave(&self, columnas: &[Columna]) -> String {
        let claves: Vec<String> = columnas.iter().filter(|c| c.clave).map(|c| self.ident(&c.nombre)).collect();
        if claves.is_empty() { String::new() } else { format!(" ORDER BY {}", claves.join(", ")) }
    }

    /// `valores`: nombre de columna → texto o `None` (NULL). Las columnas
    /// que no aparecen toman su valor predeterminado.
    pub fn sql_insertar(&self, tabla: &Tabla, columnas: &[Columna], valores: &BTreeMap<String, Option<String>>) -> String {
        let usadas: Vec<&Columna> = columnas.iter().filter(|c| valores.contains_key(&c.nombre)).collect();
        if usadas.is_empty() {
            let vacia = if self.mysql() { "() VALUES ()" } else { "DEFAULT VALUES" };
            return format!("INSERT INTO {} {vacia};", self.tabla_sql(tabla));
        }
        let nombres: Vec<String> = usadas.iter().map(|c| self.ident(&c.nombre)).collect();
        let datos: Vec<String> = usadas.iter().map(|c| self.valor_sql(c, valores[&c.nombre].as_deref())).collect();
        format!("INSERT INTO {} ({}) VALUES ({});", self.tabla_sql(tabla), nombres.join(", "), datos.join(", "))
    }

    /// El WHERE que señala la fila: por su clave primaria si la hay.
    pub fn condicion_fila(&self, columnas: &[Columna], fila: &Fila) -> String {
        let valor = |i: usize| fila.valores.get(i).and_then(|v| v.as_deref());
        let claves: Vec<String> = columnas
            .iter()
            .enumerate()
            .filter(|(_, c)| c.clave)
            .map(|(i, c)| format!("{} = {}", self.ident(&c.nombre), self.valor_sql(c, valor(i))))
            .collect();
        if !claves.is_empty() {
            return claves.join(" AND ");
        }
        if self.mysql() {
            // Sin clave primaria no hay otra forma de señalar la fila que
            // por su contenido completo. Se compara el texto leído con el
            // mismo texto, así un FLOAT o una fecha no fallan por redondeos
            // o formatos.
            let partes: Vec<String> = columnas
                .iter()
                .enumerate()
                .map(|(i, c)| format!("{} <=> {}", mysql::expr_lectura(self, c), valor(i).map_or("NULL".to_owned(), |v| self.literal(v))))
                .collect();
            partes.join(" AND ")
        } else {
            format!("ctid = {}", self.literal(fila.id.as_deref().unwrap_or_default()))
        }
    }

    /// Tras un UPDATE o DELETE de una fila: cuántas cambiaron (ver `contar`).
    fn fin_cambio_fila(&self) -> &'static str {
        if self.mysql() { " LIMIT 1;\nSELECT ROW_COUNT();" } else { " RETURNING 1;" }
    }

    pub fn sql_actualizar(&self, tabla: &Tabla, columnas: &[Columna], fila: &Fila, cambios: &BTreeMap<String, Option<String>>) -> String {
        let asignaciones: Vec<String> = columnas
            .iter()
            .filter(|c| cambios.contains_key(&c.nombre))
            .map(|c| format!("{} = {}", self.ident(&c.nombre), self.valor_sql(c, cambios[&c.nombre].as_deref())))
            .collect();
        format!(
            "UPDATE {} SET {} WHERE {}{}",
            self.tabla_sql(tabla),
            asignaciones.join(", "),
            self.condicion_fila(columnas, fila),
            self.fin_cambio_fila()
        )
    }

    pub fn sql_eliminar_fila(&self, tabla: &Tabla, columnas: &[Columna], fila: &Fila) -> String {
        format!("DELETE FROM {} WHERE {}{}", self.tabla_sql(tabla), self.condicion_fila(columnas, fila), self.fin_cambio_fila())
    }

    /// Filas afectadas por un cambio de fila, según lo que contestó el motor.
    pub fn contar(&self, filas: &Filas) -> i64 {
        if self.mysql() {
            // Lo que devolvió SELECT ROW_COUNT().
            filas.last().map_or(0, |f| dato(f, 0).entero())
        } else {
            // RETURNING 1 devuelve una línea por cada una.
            filas.len() as i64
        }
    }

    // --- Usuarios y privilegios -----------------------------------------

    pub fn validar_usuario(&self, nombre: &str) -> Option<String> {
        if self.mysql() { mysql::validar_usuario(nombre) } else { validar_nombre(nombre, "El usuario", self.max_usuario()) }
    }

    pub fn validar_host(&self, host: &str) -> Option<String> {
        if self.mysql() { mysql::validar_host(host) } else { None }
    }

    pub fn sql_listar_usuarios(&self) -> String {
        if self.mysql() { mysql::sql_listar_usuarios(self) } else { postgres::SQL_LISTAR_USUARIOS.to_owned() }
    }

    pub fn leer_usuarios(&self, filas: &Filas) -> Vec<Usuario> {
        filas
            .iter()
            .map(|f| {
                let nombre = dato(f, 0).texto_o_vacio();
                if self.mysql() {
                    let host = dato(f, 1).texto_o_vacio();
                    Usuario { etiqueta: format!("{nombre}@{host}"), nombre, host: Some(host) }
                } else {
                    let sufijo = if dato(f, 1).cierto() { "" } else { " (rol sin inicio de sesión)" };
                    Usuario { etiqueta: format!("{nombre}{sufijo}"), nombre, host: None }
                }
            })
            .collect()
    }

    pub fn sql_crear_usuario(&self, nombre: &str, host: Option<&str>, clave: &str) -> String {
        if self.mysql() {
            format!(
                "CREATE USER {}@{} IDENTIFIED BY {};",
                self.literal(nombre),
                self.literal(host.unwrap_or_default()),
                self.literal(clave)
            )
        } else {
            format!("CREATE ROLE {} LOGIN PASSWORD {};", self.ident(nombre), self.literal(clave))
        }
    }

    pub fn sql_leer_privilegios(&self, bd: &str, usuario: &Usuario) -> String {
        if self.mysql() { mysql::sql_leer_privilegios(self, bd, usuario) } else { postgres::sql_leer_privilegios(self, usuario) }
    }

    /// Solo cuentan los concedidos explícitamente.
    pub fn leer_privilegios(&self, filas: &Filas) -> Privilegios {
        let mut actuales: Privilegios = Vec::new();
        for fila in filas {
            let privilegio = dato(fila, 0).texto_o_vacio();
            let posicion = actuales.iter().position(|(p, _)| *p == privilegio).unwrap_or_else(|| {
                actuales.push((privilegio, Vec::new()));
                actuales.len() - 1
            });
            if self.mysql() {
                actuales[posicion].1.push(dato(fila, 1).texto_o_vacio());
            }
        }
        actuales
    }

    /// La consulta de los esquemas de la base, si para aplicar privilegios
    /// hay que conocerlos.
    pub fn sql_esquemas(&self) -> Option<String> {
        (!self.mysql()).then(postgres::sql_esquemas)
    }

    /// El SQL que concede `agregar` y revoca `quitar`, o `None` si no hay
    /// nada que hacer. `esquemas` es lo que contestó `sql_esquemas`.
    pub fn sql_aplicar_privilegios(
        &self,
        bd: &str,
        usuario: &Usuario,
        actuales: &Privilegios,
        agregar: &BTreeSet<String>,
        quitar: &BTreeSet<String>,
        esquemas: &[String],
    ) -> Option<String> {
        if self.mysql() {
            mysql::sql_aplicar_privilegios(self, bd, usuario, actuales, agregar, quitar)
        } else {
            postgres::sql_aplicar_privilegios(self, bd, usuario, actuales, agregar, quitar, esquemas)
        }
    }
}

// --- Lectura de líneas de un volcado ---------------------------------------

/// El blanco de `\s` cuando se lee en bytes.
fn es_blanco(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// Revisa un volcado línea por línea buscando cambios de base. Lleva la
/// cuenta de si está dentro de los datos de un `COPY ... FROM stdin` de
/// PostgreSQL, que no son sentencias aunque lo parezcan.
pub struct Revisor<'a> {
    motor: &'a Motor,
    en_copy: bool,
}

impl Revisor<'_> {
    /// Si la línea siguiente del volcado cambia de base de datos.
    pub fn cambia(&mut self, linea: &[u8]) -> bool {
        if self.motor.mysql() {
            return self.motor.cambia_de_base(linea);
        }
        let texto = linea.trim_ascii_end();
        if self.en_copy {
            self.en_copy = texto != b"\\.";
            return false;
        }
        self.en_copy = postgres::empieza_copy(texto);
        self.motor.cambia_de_base(linea)
    }
}

pub(super) fn saltar_blancos(linea: &[u8], desde: usize) -> usize {
    let mut i = desde;
    while linea.get(i).is_some_and(|b| es_blanco(*b)) {
        i += 1;
    }
    i
}

/// Si en `desde` está `palabra` (sin distinguir mayúsculas) y termina ahí
/// (lo que sigue no es letra, dígito ni guion bajo), dónde termina.
pub(super) fn palabra(linea: &[u8], desde: usize, palabra: &str) -> Option<usize> {
    let fin = desde + palabra.len();
    let tramo = linea.get(desde..fin)?;
    if !tramo.eq_ignore_ascii_case(palabra.as_bytes()) {
        return None;
    }
    let sigue = linea.get(fin).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
    (!sigue).then_some(fin)
}

/// `primera`, uno o más blancos y alguna de `segundas`.
pub(super) fn dos_palabras(linea: &[u8], desde: usize, primera: &str, segundas: &[&str]) -> bool {
    let Some(fin) = palabra(linea, desde, primera) else {
        return false;
    };
    let sigue = saltar_blancos(linea, fin);
    sigue > fin && segundas.iter().any(|s| palabra(linea, sigue, s).is_some())
}

#[cfg(test)]
pub(crate) mod tests;
