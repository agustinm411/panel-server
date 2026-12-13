# Hito 8: Bases de datos — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Sección «Bases de datos»: MySQL/MariaDB y PostgreSQL del servidor; iniciar el servicio, contraseña del motor, bases (crear, eliminar, exportar, importar), tablas, estructura, filas por tramos, usuarios del motor y privilegios.

**Architecture:** `nucleo::bd` es puro: detección, SQL de cada motor, lectura de sus respuestas (filas JSON, una por línea), validaciones y textos (porta `motores_bd.py` y `logica/{bases_datos,tablas_bd,filas_bd,privilegios_bd}.py`). `remoto::operaciones::bd` ejecuta por `Remoto`, siempre como root y con el SQL por la entrada estándar; exportar e importar pasan los datos con `correr_binario` y comprimen o descomprimen aquí con gzip. `panel::seccion_bd` es una sola sección con cinco niveles (bases, tablas, estructura, filas, privilegios) y una ruta de migas.

**Tech Stack:** Rust 2024, wxdragon 0.9.25, russh. Dependencia directa nueva: `flate2` (MIT OR Apache-2.0; ya está en `Cargo.lock` como transitiva), solo en `remoto`.

**Spec:** `docs/superpowers/specs/2026-12-12-panel-escritorio-rust-design.md` (Bases de datos; §6 «navegación por niveles con una ruta de migas»). Original: `referencia/original/motores_bd.py`, `logica/bases_datos.py`, `logica/tablas_bd.py`, `logica/filas_bd.py`, `logica/privilegios_bd.py`, `web/rutas/bases_datos.py`, `web/static/js/bases_datos.js`, `web/static/index.html` (vistas `bd*` y diálogos `dialogo-*-bd`, `dialogo-crear-tabla`, `dialogo-columna`).

## Global Constraints

- Única dependencia nueva: `flate2` en `remoto`; `cargo deny check licenses sources` pasa; `bash empaquetar/terceros.sh` al día.
- Todo lo que se pide al motor va como root (`sesion.operar_como_root`); si el usuario no acepta elevar, no se hace nada.
- El SQL viaja siempre por la entrada estándar, nunca en la línea de comandos. La contraseña del root del motor y la de un usuario nuevo viven solo en memoria (`Zeroizing<String>`), nunca en disco, registros ni línea de comandos, y se olvidan al desconectar o perder la conexión.
- El SQL se arma siempre en `nucleo::bd` y cada nombre se vuelve a validar justo antes de ejecutar. Lo que «ya existía» (columna que se modifica, fila que se edita o borra, privilegios actuales) se toma de lo último leído del servidor, no de los controles.
- Todo corre en el servidor por `Remoto`. Localmente solo se escribe el archivo exportado y se lee el archivo a importar, ambos elegidos por el usuario.
- Tiempos: detección 30 s; cada consulta 300 s; exportar e importar, sin límite total (cancelables).
- Límite de filas leídas: 1000; tramo mostrado: 200.
- Teclas de acceso reservadas: ventana a, x, s, c, y, o; `PanelTarea` l, n.
- No correr `cargo fmt` sobre archivos existentes. Sin ganchos de prueba en producción.
- Textos del original, palabra por palabra.

## Review Focus

1. Nombres existentes hostiles (comillas, acento grave, espacios, `;`, saltos de línea) en bases, tablas, columnas y usuarios: siempre citados con `ident`/`literal` del motor; un valor de fila con `'`, `\` o salto de línea se guarda tal cual.
2. Contraseña del motor o de un usuario nuevo con `'`, `\`, `$`, espacios: no aparece en ningún comando; la del motor se entrega por la entrada estándar antes del SQL.
3. Importar un volcado que cambia de base (`USE otra;`, `\connect otra`), vacío, o `.gz` corrupto: se rechaza antes de crear nada, o la base creada se elimina; cancelar a mitad elimina la base creada.
4. Fila que cambió o desapareció en el servidor entre la lectura y la edición: «El servidor no cambió ninguna fila…», se recarga; tabla sin clave primaria: la condición usa todas las columnas (MySQL) o `ctid` (PostgreSQL) y nunca toca más de una fila.
5. Motor detenido, sin systemd, o MySQL que exige contraseña: se ofrece iniciar, se explica, o se pide la contraseña y se repite; cancelar el pedido no deja la sección a medias.

---

### Task 1: Base común de los motores (`nucleo::bd`)

**Files:** Create `crates/nucleo/src/bd.rs` (raíz: `pub mod json; pub mod motor; pub mod mysql; pub mod postgres; pub mod bases; pub mod tablas; pub mod filas; pub mod privilegios;` — cada uno se agrega en su tarea), `crates/nucleo/src/bd/json.rs`, `crates/nucleo/src/bd/motor.rs`, con `tests.rs` propios. Modify `crates/nucleo/src/lib.rs`.

**Interfaces — Produces:**
- `json::Dato { Nulo, Texto(String), Numero(String), Logico(bool), Otro(String) }` con `texto() -> Option<String>` (como `str()` de Python sobre el valor; `Nulo` → `None`; `Logico` → `True`/`False` no se usa: da `true`/`false`… ver ruling si el original depende) y `entero() -> i64`; `json::fila(linea: &str) -> Result<Vec<Dato>, ()>`: una matriz JSON de una línea, tolerante con caracteres de control dentro de las cadenas, con `\uXXXX` y pares sustitutos.
- `motor`: `SIN_PRED, PRED_VALOR, PRED_NULO, PRED_EXPR`; `LIMITE_FILAS = 1000`; `SIN_SERVICIO`; `ErrorBd { Acceso, Otro(String) }`; `Tabla { esquema, nombre, filas: i64 }`; `Columna { nombre, tipo, nulo, clave, auto, pred_modo: Pred, pred_valor: String, extra: String }` (`Pred { Ninguno, Valor, Nulo, Expresion }`; `Columna::vacia()`); `Fila { id: Option<String>, valores: Vec<Option<String>> }`; `validar_nombre(nombre, que, maximo) -> Option<String>`; `validar_fragmento(texto, que) -> Option<String>`; `cmd_deteccion() -> String`; `Clase { MySql, PostgreSql }`; `Motor { clase, cliente, activo, nombre, version }` con `detectar(salida) -> Vec<Motor>`, `clave() -> &'static str`, `etiqueta()`, y los métodos comunes del original (`tabla_sql`, `etiqueta_tabla`, `valor_sql`, `sql_eliminar_base`, `tabla_nueva`, `sql_eliminar_tabla`, `sql_predeterminado`, `texto_predeterminado`, `sql_crear_tabla`, `sql_agregar_columna`, `sql_eliminar_columna`, `cambio_columna`, `orden_clave`, `sql_insertar`, `condicion_fila`, `sql_actualizar`, `sql_eliminar_fila`, `validar_usuario`, `validar_host`) que despachan por `clase` a `mysql`/`postgres` para lo propio (`ident`, `literal`, `definicion_columna`, …). Hasta la Task 2/3 lo propio de cada motor queda detrás de `match` con `mysql::`/`postgres::` — por eso las Tasks 1–3 comparten un solo commit final si hace falta para compilar; los tests de cada tarea se escriben y fallan primero.
- `Comando { texto: String, entrada: String }` (lo que se corre y lo que va por la entrada estándar).

- [ ] **Step 1: pruebas que fallan** (`cargo test -p nucleo bd::`): `json`: cadenas con escapes, `á`, par sustituto, tabulador crudo dentro de cadena, números, `null`, `true`, matriz vacía, basura → `Err`. `motor`: `validar_nombre("", "La tabla", 64)` → `"La tabla necesita un nombre."`; 65 caracteres → `"El nombre no puede tener más de 64 caracteres."`; `"1a"` y `"añ"` → `"Nombre no válido. Debe empezar…"`; `validar_fragmento("a;b", "El tipo")` → `"El tipo no puede contener «;», saltos de línea ni comentarios."`, vacío → `"El tipo no puede quedar vacío."`; `detectar("mysql|/usr/bin/mariadb|si|mariadbd  Ver 10.11.6-MariaDB\npostgresql||no|postgres (PostgreSQL) 16.2\nbasura")` → dos motores, etiquetas `"MariaDB 10.11.6 (en ejecución)"` y `"PostgreSQL 16.2 (detenido)"`, cliente por defecto `psql`; `cmd_deteccion()` empieza con `sh -c '` y contiene `corre mariadbd mysqld && act=si`.
- [ ] **Step 2–4:** verlas fallar, implementar, verlas pasar. **Step 5:** commit «Bases de datos: base común de los motores».

### Task 2: MySQL/MariaDB (`nucleo::bd::mysql`)

**Files:** Create `crates/nucleo/src/bd/mysql.rs` (+`mysql/tests.rs`).

**Interfaces — Produces** (todo `pub(crate)` salvo lo que usa `remoto`, a través de `Motor`): constantes de clase (`MAX_NOMBRE 64`, `MAX_USUARIO`, `USA_HOST true`, `TIPOS`, `TIPO_ID`, `PRIVILEGIOS`, `NOTA_PRIVILEGIOS`, `CMD_INICIAR`, `FIN_CAMBIO_FILA`); `leer_version` (MariaDB frente a MySQL); `preparar(motor, sql, bd, con_clave: bool) -> Comando` (con contraseña: `IFS= read -r MYSQL_PWD; export MYSQL_PWD; exec …`, la contraseña es la primera línea de la entrada y la pone `remoto`); `error(codigo_salida, stderr) -> ErrorBd` (1045 y 1698 → `Acceso`; 2002 y 2003 → `SIN_SERVICIO` + mensaje); `ident`, `literal`, `es_binaria`, `valor_sql`; `sql_listar_bases` + `leer_bases(filas) -> Vec<Base>` (`Base { nombre, codificacion, intercalacion }`); `sql_codificaciones` + `leer_codificaciones -> (Vec<(valor, etiqueta)>, predeterminada)`; `sql_crear_base`; `sql_listar_tablas` + `leer_tablas`; `sql_columnas` + `leer_columna`, `leer_predeterminado`; `definicion_columna`; `sql_modificar_columna -> Option<String>`; `sql_renombrar_tabla`; `expr_lectura`, `sql_leer_filas`, `fila_desde`; `condicion_sin_clave`; `sql_insertar_vacia`; `contar(filas) -> i64`; `validar_usuario`, `validar_host`, `cuenta`; `sql_listar_usuarios` + `leer_usuarios -> Vec<Usuario>` (`Usuario { nombre, host: Option<String>, etiqueta }`); `sql_crear_usuario`; `escapar_comodines`; `sql_leer_privilegios` + `leer_privilegios`; `sql_aplicar_privilegios(bd, usuario, actuales, agregar, quitar) -> Vec<String>`; `cmd_exportar(bd, solo_estructura, con_clave) -> Comando`; `cmd_importar(bd, con_clave) -> Comando`; `cambia_de_base(linea: &[u8]) -> bool`.

- [ ] **Step 1: pruebas que fallan**, una por método del original con sus valores exactos (se copian del original al escribirlas): `ident` duplica el acento grave; `literal` escapa `\`, `'`, salto de línea y NUL como el original; `preparar` sin y con contraseña (el texto del comando no contiene la contraseña); `error` para 1045, 1698, 2002 y otro; `sql_crear_base`; `leer_columna` con `auto_increment`, `DEFAULT NULL`, `CURRENT_TIMESTAMP` y literal; `definicion_columna`; `sql_modificar_columna` sin cambios → `None`; `sql_leer_filas` pide `LIMITE_FILAS + 1` y lee las binarias en hexadecimal; `condicion_sin_clave` con NULL (`IS NULL`) y `LIMIT 1`; `contar`; `validar_usuario`/`validar_host`; `sql_aplicar_privilegios` (conceder, revocar, `ALL`); `cmd_exportar` con y sin `--no-data`; `cambia_de_base(b"USE `otra`;")`, `b"use x"`, `b"  USE"`, `b"-- USE x"` → según el original.
- [ ] **Step 2–4.** **Step 5:** commit «Bases de datos: MySQL y MariaDB».

### Task 3: PostgreSQL (`nucleo::bd::postgres`)

**Files:** Create `crates/nucleo/src/bd/postgres.rs` (+`postgres/tests.rs`).

**Interfaces — Produces:** lo mismo que la Task 2 para PostgreSQL (`USA_HOST false`, `MAX_NOMBRE 63`), más `como_postgres(programa, previo) -> String` (corre como el usuario `postgres` con `runuser`/`su`, como el original) y `psql(bd, opciones)`.

- [ ] **Step 1: pruebas que fallan**, con los valores del original: `ident` duplica comillas dobles; `literal` (`E'…'` cuando hay barra invertida, como el original); `como_postgres`; `preparar`; `error` (conexión rechazada → `SIN_SERVICIO`); `etiqueta_tabla` (esquema distinto de `public` → `esquema.tabla`); `sql_crear_base` con codificación y `TEMPLATE template0`; `leer_columna` (identidad, `nextval`, predeterminado con `::tipo`); `sql_modificar_columna` (cada cambio su `ALTER`: renombrar, tipo con `USING`, nulo, predeterminado, identidad) y sin cambios → `None`; `sql_leer_filas` con `ctid`; `condicion_sin_clave` usa `ctid`; `contar` con `RETURNING`; privilegios (`GRANT … ON DATABASE`, tablas, secuencias y predeterminados, como el original); `cmd_exportar`/`cmd_importar`; `cambia_de_base(b"\\connect otra")`.
- [ ] **Step 2–4.** **Step 5:** commit «Bases de datos: PostgreSQL».

### Task 4: Validaciones y textos (`nucleo::bd::{bases,tablas,filas,privilegios}`)

**Files:** Create `crates/nucleo/src/bd/bases.rs`, `tablas.rs`, `filas.rs`, `privilegios.rs` (+ tests).

**Interfaces — Produces** (nombres y textos del original):
- `bases`: `TIEMPO_DETECCION = 30`, `SIN_MOTORES`, `con_aviso`, `pedido_clave(&Motor) -> String`, `titulo_clave(&Motor)` (`"Contraseña de {nombre}"`), `nombres_bases`, `resumen_bases`, `validar_base_nueva(&Motor, nombre, existentes) -> Option<String>`, `pregunta_eliminar(nombre)`, `ARCHIVO_VACIO`, `GZIP_MAGICO`, `texto_tamano(u64)`, `nombre_exportacion(bd, comprimido, fecha) -> String`, `nombre_propuesto(archivo, &Motor) -> String`, `mensaje_exportada(bd, nombre, tamano)`, `mensaje_importada(bd)`, `mensaje_fallo_importar(error, eliminada)`, `CAMBIA_DE_BASE` (texto del rechazo).
- `tablas`: `fila_columna(&Motor, &Columna) -> [String; 6]`, `nombres_columnas`, `nombres_tablas`, `resumen_tablas`, `resumen_columnas`, `validar_tabla_nueva -> Option<(String, Campo)>`, `sql_crear_tabla(&Motor, bd, nombre, &[Columna])`, `validar_renombre(&Motor, actual, nuevo) -> (bool, Option<String>)`, `tabla_renombrada`, `usa_valor`, `armar_columna(original, …) -> Columna`, `validar_columna(&Motor, &Columna, original, existentes, modificar) -> Option<(String, Campo)>` (`Campo { Nombre, Tipo, Valor, Modo }`), `encabezado_modificar`, `encabezado_eliminar_columna`; `Plan { titulo, encabezado, sql, aviso, seleccionar: Option<String> }` y `plan_estructura(&Motor, &Tabla, &[Columna], Cambio) -> Result<Option<Plan>, (String, Option<Campo>)>` con `Cambio { Agregar(Columna), Modificar { original: String, nueva: Columna }, Eliminar(String), Renombrar(String) }` (la lógica de `/estructura` de `web/rutas/bases_datos.py`; `Ok(None)` = sin cambios).
- `filas`: `LARGO_VISIBLE = 200`, `MODOS`, `NOTA_BINARIAS`, `SIN_FILAS_AFECTADAS`, `texto_visible(&Option<String>) -> String`, `es_largo`, `hay_binarias`, `modos(&Columna, editando) -> Vec<Modo>`, `modo_inicial`, `Modo { Calculada, Valor, Nulo, Predeterminado }` con `etiqueta()`, `Campo { nombre, tipo, valor, largo, modos, modo }`, `campos(&Motor, &[Columna], Option<&Fila>) -> Vec<Campo>`, `valores(&[Columna], &[(Modo, String)], Option<&Fila>) -> BTreeMap<String, Option<String>>` (al editar, solo lo que cambió), `descripcion_fila`, `pregunta_eliminar`, `resumen`.
- `privilegios`: `AYUDA_HOST`, `HOSTS_SUGERIDOS`, `nombres`, `originales`, `cambios(marcados, originales) -> (Vec<String>, Vec<String>)`, `pregunta_aplicar`, `resumen`, `etiqueta_usuario`, `validar_usuario_nuevo -> Option<(String, CampoUsuario)>`.

- [ ] **Step 1: pruebas que fallan**, una por función con los textos exactos del original (singular y plural de cada resumen; `texto_tamano` en B, KB/MB como el original; `nombre_exportacion("tienda", true, "2026-12-13")`; `nombre_propuesto` para `copia-2024.sql.gz` y un nombre que empieza con dígito; `validar_columna` para clave + nulo, auto sin tipo entero si el original lo exige, predeterminado vacío; `valores` al agregar omite las calculadas y al editar devuelve solo los cambios; `texto_visible` recorta a 200; `cambios` ordenados; `validar_usuario_nuevo`: contraseñas distintas, usuario repetido con el mismo host).
- [ ] **Step 2–4.** **Step 5:** commit «Bases de datos: validaciones y textos».

### Task 5: Operaciones (`remoto::operaciones::bd`)

**Files:** Create `crates/remoto/src/operaciones/bd.rs` (+`bd/tests.rs`, con `Doble`), `crates/remoto/tests/real_bd.rs` **no** se sube (prueba manual contra motores reales del entorno). Modify `crates/remoto/src/operaciones/mod.rs`, `crates/remoto/Cargo.toml` (`flate2`), `Cargo.toml` del workspace, `deny.toml` si hace falta.

**Interfaces — Produces:**
- `Acceso { motor: Motor, clave: Option<Zeroizing<String>> }` (lo que la sección guarda por motor).
- `ErrorMotor { Clave, Bd(String), Operacion(ErrorOperacion) }` (`Clave` = el motor pide la contraseña de su root).
- `detectar(&dyn Remoto) -> Result<Vec<Motor>, ErrorOperacion>` (sin root, 30 s).
- `consultar(&dyn Remoto, &Acceso, sql, bd: Option<&str>) -> Result<Vec<Vec<Dato>>, ErrorMotor>` (root, 300 s; la contraseña, si hay, es la primera línea de la entrada; respuesta que no es JSON → `Bd("Respuesta inesperada del servidor:\n\n" + línea)`).
- `iniciar(&dyn Remoto, &Motor) -> Result<(), ErrorMotor>`; `bases`, `codificaciones`, `crear_base(…, nombre, codificacion)` (revalida contra las existentes), `eliminar_base`; `tablas`, `tabla_de(…) -> Tabla` («La tabla «x» ya no existe.»), `crear_tabla`, `eliminar_tabla`; `columnas`; `plan_estructura(…, Cambio) -> Result<Option<Plan>, …>` y `aplicar_estructura(…, Cambio)` (vuelve a leer y a armar el mismo SQL); `leer_filas -> Lectura { tabla, columnas, filas, hay_mas }`; `agregar_fila`, `editar_fila -> Cambio { SinCambios, Ninguna, Hecho }`, `eliminar_fila`; `usuarios`, `privilegios(…, bd, &Usuario) -> BTreeSet<String>`, `plan_privilegios`, `aplicar_privilegios`, `crear_usuario(…, nombre, host, clave: &Zeroizing<String>, confirmacion)`.
- `exportar(&dyn Remoto, &Acceso, bd, solo_estructura, comprimir, destino: &Path, cancelacion, al_avanzar: &mut dyn FnMut(u64)) -> Result<u64, ErrorMotor>`: escribe en `destino` (gzip nivel 6 si `comprimir`); si falla o se cancela, borra el archivo.
- `importar(&dyn Remoto, &Acceso, origen: &Path, nombre, cancelacion, al_avanzar: &mut dyn FnMut(Etapa, u8)) -> Result<(), ErrorMotor>` con `Etapa { Revisando, Creando, Importando }`: archivo vacío → `ARCHIVO_VACIO`; revisa cambio de base línea a línea (descomprimiendo si empieza con `GZIP_MAGICO`); crea la base con la codificación predeterminada; manda el volcado; si falla o se cancela elimina la base creada y lo dice (`mensaje_fallo_importar`, «La importación se canceló. La base de datos que se había creado se eliminó.»); conexión perdida: no intenta eliminar.

- [ ] **Step 1: pruebas que fallan con `Doble`** (`cargo test -p remoto bd::`): `consultar_manda_el_sql_por_la_entrada_y_como_root`; `la_clave_del_motor_va_primero_en_la_entrada_y_no_en_el_comando`; `error_1045_pide_la_clave`; `respuesta_que_no_es_json_es_un_error`; `crear_base_revalida_contra_las_existentes`; `editar_fila_sin_cambios_no_consulta`; `editar_fila_que_ya_no_esta_dice_ninguna`; `aplicar_estructura_relee_las_columnas`; `exportar_comprimido_escribe_gzip_y_cuenta_bytes`; `exportar_fallido_borra_el_archivo`; `importar_rechaza_un_volcado_que_cambia_de_base_sin_crear_nada`; `importar_fallido_elimina_la_base_creada`; `importar_cancelado_elimina_la_base_y_lo_dice`; `importar_gz_descomprime`; `importar_archivo_vacio`.
- [ ] **Step 2–4.**
- [ ] **Step 5: prueba real.** Instalar `mariadb-server` y `postgresql` en el entorno de desarrollo, arrancarlos y, con una prueba temporal contra el sshd local (no se sube), recorrer: detectar; crear base; crear tabla con clave autoincremental; agregar, modificar y eliminar columna; renombrar tabla; agregar, editar y eliminar filas con valores hostiles (`'`, `\`, salto de línea, NULL, binario); tabla sin clave; crear usuario con contraseña hostil; conceder y revocar privilegios; exportar (gz y plano), importar en base nueva y comparar; importar un volcado con `USE`; cancelar una importación grande; MariaDB con contraseña de root. Corregir lo que falle con su test RED→GREEN.
- [ ] **Step 6:** commit «Bases de datos: operaciones».

### Task 6: Sección, niveles, bases (`panel::seccion_bd`)

**Files:** Create `crates/panel/src/seccion_bd.rs` (+`seccion_bd/tests.rs`), `crates/panel/src/seccion_bd/bases.rs`, `crates/panel/src/dialogos_bd.rs`. Modify `crates/panel/src/main.rs`, `ventana.rs` (registrar la sección después de Archivos, como en el boceto de la spec).

**Interfaces — Produces:**
- `seccion_bd::NOMBRE = "Bases de datos"`, `GRUPO = "bd"`; `Nivel { Bases, Tablas, Estructura, Filas, Privilegios }`; `Estado` compartido (`Rc<RefCell<…>>`): `accesos: Vec<Acceso>`, `motor: usize`, `bd: Option<String>`, `tabla: Option<Tabla>`; `Navegacion::ir(Nivel)`, `subir()` (Retroceso), `migas(&Estado, Nivel) -> Vec<(String, Option<Nivel>)>` (pura: `Bases de datos › {bd} › Estructura de {tabla}` / `Filas de {tabla}` / `Privilegios`; el último sin destino), `titulo(&Estado, Nivel) -> String` (`Base de datos «x»`, `Estructura de «t»`, `Filas de «t»`, `Privilegios sobre «x»`).
- `con_motor(contexto, estado, trabajo, al_terminar)`: corre en fondo como root; ante `ErrorMotor::Clave` pide la contraseña (`dialogos::pedir_clave(titulo_clave, pedido_clave)`), la guarda en el `Acceso` y repite; si se cancela anuncia `No se pudo acceder a {motor}.`; cancelar la elevación no hace nada.
- Las migas son una fila de botones (niveles superiores) más una etiqueta con el nivel actual; cada nivel es un panel que se muestra u oculta; al cambiar de nivel el foco va a su lista y se anuncia el título. Las acciones de la sección (`SeccionCreada::acciones`) cambian con el nivel.
- Nivel Bases: «&Motor de base de datos:» (Choice), lista (Nombre, Codificación, Intercalación), acciones «Crear base de datos…», «Abrir base de datos» (Enter), «Eliminar base de datos» (Supr), «Exportar base de datos…», «Importar base de datos…», «Actualizar» (F5); `PanelTarea` para exportar e importar; motor detenido → pregunta «Servicio detenido» e inicia; sin motores → aviso `SIN_MOTORES` al mostrar.
- `dialogos_bd::crear_base` (Nombre, Codificación, «SQL que se ejecutará:» en vivo; el error de validación se muestra y devuelve el foco al campo), `dialogos_bd::exportar` (Formato del archivo: «SQL comprimido (.sql.gz)» / «SQL sin comprimir (.sql)»; Contenido: «Estructura y datos» / «Solo la estructura (tablas vacías)»; luego diálogo de guardar del sistema con `nombre_exportacion`), `dialogos_bd::importar` (nota del original, «Archivo» con «Examinar…» del sistema, «Nombre de la base de datos nueva» propuesto con `nombre_propuesto` mientras no se haya escrito otro).
- Exportar e importar son tareas del grupo `bd`, cancelables; avance: `"{tamaño} exportados"`, `"Revisando el archivo… N %"`, `"Creando la base de datos…"`, `"Importando… N %"`; al terminar: mensaje del original, recarga y selecciona la base importada.

- [ ] **Step 1: pruebas que fallan** (`cargo test -p panel seccion_bd`): `migas_por_nivel`, `titulos_por_nivel`, `subir_desde_cada_nivel` (Estructura/Filas/Privilegios → Tablas → Bases → nada), `acciones_por_nivel` (etiquetas del original), `detalle_de_avance_por_etapa`.
- [ ] **Step 2–4.** Autoprueba: paso que muestra la sección con datos de ejemplo en cada nivel.
- [ ] **Step 5:** prueba a mano en el entorno (Xvfb) contra los motores reales: entrar, pedir contraseña, crear, exportar, importar, cancelar, eliminar.
- [ ] **Step 6:** commit «Sección de bases de datos: bases».

### Task 7: Tablas y estructura

**Files:** Create `crates/panel/src/seccion_bd/tablas.rs`, `seccion_bd/estructura.rs`; Modify `dialogos_bd.rs`.

**Interfaces — Produces:**
- Nivel Tablas: lista (Tabla, Filas (estimación)); acciones «Crear tabla…», «Estructura», «Ver y editar filas» (Enter), «Eliminar tabla» (Supr), «Privilegios de la base…», «Actualizar» (F5); sin selección → `Seleccione una tabla de la lista.`
- Nivel Estructura: lista (Nombre, Tipo, Nulo, Clave, Predeterminado, Extra); acciones «Agregar columna…» (Insert), «Modificar columna…» (Enter), «Eliminar columna» (Supr), «Renombrar tabla…», «Actualizar» (F5). Cada cambio muestra antes el SQL (`dialogos::texto_largo` con confirmación: título, encabezado y SQL del `Plan`) y, al aceptar, llama a `aplicar_estructura`; al renombrar se actualizan migas y título.
- `dialogos_bd::columna(padre, &Motor, original: Option<&Columna>, modificar, validar: impl Fn(&Columna) -> Result<(), (String, Option<Campo>)>) -> Option<Columna>`: Nombre, Tipo (ComboBox con `TIPOS`), Valor predeterminado (Ninguno / Valor escrito / NULL / Expresión SQL (por ejemplo CURRENT_TIMESTAMP)), Valor o expresión, «Permitir valores nulos (NULL)», «Clave primaria», «Autoincremental»; reglas del original (`reglas_columna`, pura: clave ⇒ sin nulo; auto ⇒ sin predeterminado; auto en PostgreSQL ⇒ sin nulo; clave deshabilitada al modificar).
- `dialogos_bd::crear_tabla`: «Nombre de la tabla», lista de columnas con «Agregar columna…», «Modificar…», «Quitar», «Subir», «Bajar» (anuncia `{nombre}: posición N de M.`), «SQL que se ejecutará:» en vivo, botón «Crear tabla».

- [ ] **Step 1: pruebas que fallan**: `reglas_columna` (cuatro combinaciones), `mover_columna` (bordes), `texto_posicion`.
- [ ] **Step 2–5** (incluye prueba a mano). **Step 6:** commit «Sección de bases de datos: tablas y estructura».

### Task 8: Filas

**Files:** Create `crates/panel/src/seccion_bd/filas.rs`; Modify `dialogos_bd.rs`.

**Interfaces — Produces:**
- Nivel Filas: nota de binarias si corresponde, leyenda con `filas::resumen`, lista con una columna por columna de la tabla (texto con `texto_visible`), 200 filas y «Mostrar &más» (anuncia `Se agregaron N filas. Se muestran X de Y.`); acciones «Agregar fila…» (Insert), «Editar fila…» (Enter), «Eliminar fila» (Supr), «Actualizar» (F5). La fila se nombra por su posición en la última `Lectura`, que guarda la sección.
- `dialogos_bd::fila(padre, titulo, &[Campo]) -> Option<Vec<(Modo, String)>>`: por columna, etiqueta `{nombre} ({tipo})`, campo (multilínea si `largo`), y Choice «Usar para {nombre}» con los modos; escribir en el campo elige «Valor escrito»; calculada sola ⇒ campo de solo lectura; formulario desplazable que sigue el foco (como Compresión); botones «Guardar» y «Cancelar».
- Tras el cambio: `SinCambios` → anuncia «No se cambió ningún valor.»; `Ninguna` → aviso `SIN_FILAS_AFECTADAS` y recarga; hecho → recarga conservando la selección («Fila agregada.», «Fila modificada.», «Fila eliminada.»; al eliminar, selección en la anterior).

- [ ] **Step 1: pruebas que fallan**: `tramo(total, mostradas) -> (desde, hasta, hay_mas)`, `seleccion_tras_eliminar`, `tramos_para_seleccion` (para volver a mostrar la fila elegida).
- [ ] **Step 2–5.** **Step 6:** commit «Sección de bases de datos: filas».

### Task 9: Privilegios, documentación y cierre

**Files:** Create `crates/panel/src/seccion_bd/privilegios.rs`, `docs/pruebas/hito-8-bases-de-datos.md`; Modify `dialogos_bd.rs`, `README.md` («Hito 8 de 10»).

**Interfaces — Produces:**
- Nivel Privilegios: «&Usuarios del motor:» (ListBox), «Crear usuario…», grupo `Privilegios sobre «bd»` con una casilla por privilegio (`{nombre} - {descripción}`), nota del motor, «Marcar todos», «Desmarcar todos», «Aplicar cambios». Cambiar de usuario, crear usuario, subir de nivel o salir de la sección con cambios sin aplicar pregunta «Cambios sin aplicar» (`puede_salir`). Aplicar: `plan_privilegios` → pregunta del original → `aplicar_privilegios` → «Privilegios actualizados.»
- `dialogos_bd::usuario(padre, &Motor) -> Option<(nombre, host, Zeroizing clave, Zeroizing confirmacion)>`: título `Crear usuario de {motor}`, «Nombre de usuario», «Equipo desde el que se conecta» (ComboBox con `HOSTS_SUGERIDOS`, valor `localhost`, ayuda `AYUDA_HOST`; solo si `USA_HOST`), «Contraseña», «Confirmar contraseña»; error de validación con foco en su campo.

- [ ] **Step 1: pruebas que fallan**: `hay_pendientes(marcados, originales)`, `pregunta_descartar(etiqueta)`.
- [ ] **Step 2–5.** **Step 6:** guía de pruebas del dueño; `cargo test --workspace`, `cargo clippy --workspace --all-targets`, `cargo deny check licenses sources`, `bash empaquetar/terceros.sh`, autoprueba en los dos modos. **Step 7:** commit «Sección de bases de datos: privilegios» y push.
