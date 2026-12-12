# Hito 7: Compresión — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Sección «Compresión»: comprimir y descomprimir en el servidor con todos los formatos y parámetros del original, con detección de herramientas, aviso de memoria, avance con porcentaje y tiempo restante, y cancelación.

**Architecture:** `nucleo::compresion` es puro: detección, catálogo de formatos, parámetros, comandos, medición del avance y textos (porta `referencia/original/compresores.py` y la parte pura de `logica/compresion.py`). `remoto::operaciones::compresion` ejecuta: detectar, reconocer, preparar (permisos, destino, memoria) y ejecutar como tarea cancelable. `panel::seccion_compresion` arma los controles a partir de los `Parametro` y sigue la tarea con `PanelTarea`.

**Tech Stack:** Rust 2024, wxdragon 0.9.25, russh. Sin dependencias nuevas (los patrones del original se leen a mano, sin `regex`).

**Spec:** `docs/superpowers/specs/2026-12-12-panel-escritorio-rust-design.md` (Compresión). Original: `referencia/original/compresores.py`, `logica/compresion.py`, `web/rutas/compresion.py`, `web/static/js/compresion.js`.

## Global Constraints

- Sin dependencias nuevas; `cargo deny check licenses sources` pasa.
- Las contraseñas de archivo viven solo en memoria (`Zeroizing<String>`), nunca en disco, registros ni **línea de comandos**: se entregan por la entrada estándar del comando.
- Todo corre en el servidor por `Remoto`; rutas y argumentos citados con `nucleo::shell::citar` y después de `--` donde la herramienta lo admite.
- Primero con la identidad del usuario conectado; como root solo si el usuario lo acepta tras la comprobación de permisos o tras un «permiso denegado».
- Tiempos: detección 60 s; medición del total 900 s; sin salida 4 h (14400 s).
- Teclas de acceso reservadas: ventana a, x, s, c, y, o; `PanelTarea` l, n.
- No correr `cargo fmt` sobre archivos existentes. Sin ganchos de prueba en producción.
- Textos del original, palabra por palabra, salvo donde un fallo dice otra cosa.

## Review Focus

1. Contraseña con comillas, espacios, `$` o salto de línea: nunca aparece en el comando ni en la vista previa; un salto de línea se rechaza al validar.
2. Nombres hostiles (empiezan con `-`, con espacios, comillas, saltos de línea): citados; en `zip` van con `./` delante.
3. Código de salida 1 de tar/7-Zip/rar: «terminó con avisos», no fallo; los avisos se muestran aunque haya miles de líneas de avance.
4. Cancelar a mitad: la tarea queda cancelada, no se muestra como fallo ni se ofrece reintentar como root.
5. Servidor sin motores, o formato que deja de estar disponible: mensaje `SIN_MOTORES`, nada se ejecuta.

---

### Task 1: Entorno, tamaños y parámetros (`nucleo::compresion`)

**Files:**
- Create: `crates/nucleo/src/compresion.rs` (mod raíz: `pub mod entorno; pub mod parametros; pub mod compresores; pub mod formatos; pub mod avance; pub mod operacion;` — los tres últimos se agregan en sus tareas), `crates/nucleo/src/compresion/entorno.rs`, `crates/nucleo/src/compresion/parametros.rs`, y sus `tests` (`entorno/tests.rs`, `parametros/tests.rs`).
- Modify: `crates/nucleo/src/lib.rs` (`pub mod compresion;`).

**Interfaces — Produces:**
- `entorno`: `KIB, MIB, GIB: u64`; `BINARIOS: [&str; 21]` (orden del original); `cmd_deteccion() -> String` (`sh -c` + script citado, idéntico al original); `Herramienta { clave, ruta, version }` con `numero_version() -> Vec<u64>`; `Entorno { herramientas: BTreeMap<String, Herramienta>, cpus: u64, memoria_total: u64, memoria_disponible: u64, capacidades: BTreeSet<String> }` (Default: cpus 1) con `tiene(&[&str]) -> bool`, `alguna(&[&'static str]) -> Option<&'static str>`, `version(clave) -> Vec<u64>`, `zstd_mt()`, `xz_mt()`, `dd_progreso()`, `memoria_util() -> u64`; `detectar(salida: &str) -> Entorno`; `tamano_legible(u64) -> String`, `sufijo(u64) -> String`, `sufijo_corto(u64) -> String`, `potencias(min, max) -> Vec<u64>`.
- `parametros`: `Tipo { Eleccion, Entero, Casilla, Texto }`; `Valor { Nada, Entero(u64), Texto(String), Si(bool) }`; `Parametro { clave: &'static str, etiqueta: String, tipo: Tipo, opciones: Vec<(String, Valor)>, predeterminado: Valor, minimo: u64, maximo: u64, ayuda: String }`; `Valores` (`BTreeMap<&'static str, Valor>` con `entero(clave) -> Option<u64>`, `entero_o(clave, respaldo) -> u64`, `si(clave, respaldo) -> bool`, `texto(clave) -> &str`); `Crudo { Indice(Option<usize>), Numero(String), Marcada(bool), Texto(String) }`; `valores_desde(&[Parametro], &BTreeMap<&'static str, Crudo>, cifrar: Option<bool>) -> Valores`; `indice_opcion(&Parametro) -> usize`; constructores `nivel(min, max, pred, notas: &[(u64, &str)])`, `hilos(&Entorno)`, `diccionario(min, max)`, `diccionario_con(min, max, etiqueta, ayuda)`, `volumen()`, `solido()`.

- [ ] **Step 1: pruebas que fallan** (`cargo test -p nucleo compresion::`):
  - `detecta_herramientas_cpus_memoria_y_capacidades`: salida `bin|tar|/usr/bin/tar|tar (GNU tar) 1.34\nbin|zstd|/usr/bin/zstd|*** Zstandard CLI (64-bit) v1.5.5, by Yann Collet *** multi-threaded\nbin|xz|/usr/bin/xz|xz (XZ Utils) 5.4.5\ncpus|8\nmem|16000000000|9000000000\ncap|tar-gnu\ncap|dd-progreso\nbasura` → `tiene(&["tar","zstd"])`, `!tiene(&["rar"])`, `cpus == 8`, `memoria_util() == 9000000000`, `zstd_mt()`, `xz_mt()`, `dd_progreso()`, `version("xz") == [5,4,5]`.
  - `sin_datos_queda_un_entorno_vacio`: `detectar("")` → cpus 1, memoria 0, sin herramientas; `cpus|0` → 1; `cpus|x` → 1.
  - `una_version_con_barras_no_rompe_el_campo`: `bin|gzip|/bin/gzip|a|b` → versión `a|b`.
  - `tamanos`: `tamano_legible(0)=="0 B"`, `(1536)=="1.5 KiB"`, `(64*MIB)=="64 MiB"`, `(5*GIB*1024)` → `"5 TiB"`; `sufijo(64*MIB)=="64MiB"`, `sufijo(GIB)=="1GiB"`, `sufijo(256*KIB)=="256KiB"`; `sufijo_corto(64*MIB)=="64m"`, `(GIB)=="1g"`, `(256*KIB)=="256k"`; `potencias(64*KIB, 512*KIB).len()==4`.
  - `el_script_de_deteccion_nombra_todos_los_binarios`: `cmd_deteccion()` empieza con `sh -c '` y contiene `for b in tar gzip pigz bzip2 pbzip2 lbzip2 xz zstd lz4 lzop lzip plzip brotli 7zz 7z 7za zip unzip rar unrar dd; do`.
  - `niveles_con_notas`: `nivel(1, 9, 6, &[])` → 9 opciones; la 1 `"1 - la más rápida"`, la 6 `"6 - predeterminado"`, la 9 `"9 - la más alta"`, la 5 `"5"`; `indice_opcion == 5`.
  - `hilos_y_diccionario`: `hilos` con 8 cpus → Entero, pred 8, min 1, max 8, ayuda `"El servidor tiene 8 vCPU disponibles."`; `diccionario(64*KIB, 256*KIB)` → opciones `["El del nivel de compresión elegido","64 KiB","128 KiB","256 KiB"]`, pred `Nada`.
  - `valores_desde_los_controles`: elección con índice fuera de rango → `Nada`; entero `"99"` con max 8 → 8, `"x"` → predeterminado; casilla; texto recortado; `cifrar: Some(true)` → `si("cifrar", false)`.
- [ ] **Step 2:** verlas fallar. **Step 3:** implementar. **Step 4:** verlas pasar. **Step 5:** commit «Compresión: entorno y parámetros».

### Task 2: Compresores y formatos: parámetros y comandos

**Files:** Create `crates/nucleo/src/compresion/compresores.rs` (+`tests.rs`), `crates/nucleo/src/compresion/formatos.rs` (+`tests.rs`).

**Interfaces — Consumes:** Task 1. **Produces:**
- `compresores::Compresor { Sin, Gzip, Bzip2, Xz, Zstd, Lz4, Lzop, Lzip, Brotli }` (`TODOS: [Compresor; 9]`) con `nombre()`, `extension()`, `binario(&Entorno) -> Option<&'static str>`, `disponible`, `etiqueta`, `bandera_hilos`, `parametros`, `parametros_extraer`, `filtro(&Valores, &Entorno) -> String`, `filtro_extraer`, `comando_suelto(valores, entorno, origen, destino, por_tuberia) -> String`, `memoria_estimada(&Valores, &Entorno) -> u64` — valores, banderas, notas y fórmulas del original.
- `formatos::Formato { Tar(Compresor), Flujo(Compresor), SieteZ, Zip, Rar }`; `catalogo() -> Vec<Formato>` (orden del original); métodos: `extensiones() -> Vec<&'static str>`, `extension()`, `etiqueta(&Entorno)`, `disponible`, `disponible_extraer`, `cifrado(&Entorno, comprimiendo: bool) -> bool`, `parametros`, `parametros_extraer`, `memoria_estimada`, `codigos_aviso() -> &'static [i32]` (`[1]`), `validar(&Valores, hay_clave: bool) -> Option<String>`, `comando(&Entorno, base, nombres: &[String], destino, &Valores, cifrado: bool) -> String`, `comando_extraer(&Entorno, archivo, destino, &Valores, cifrado: bool) -> String`; `formatos_comprimir(&Entorno)`, `formatos_descomprimir(&Entorno)`, `preferido(&[Formato]) -> Option<usize>`, `hay_motores(&Entorno)`, `reconocer(nombre, Option<&Entorno>) -> Option<Formato>`, `comando_identificar(ruta)`, `reconocer_por_tipo(salida, &Entorno) -> Option<Formato>`, `carpeta_comun(&[String]) -> String`, `nombres_relativos(&[String], base) -> Vec<String>`, `nombre_propuesto`, `carpeta_propuesta(archivo) -> String`, `comando_existe(ruta) -> String`.

**Cambio respecto del original (contraseñas):** ningún comando lleva la contraseña.
- 7-Zip al comprimir con cifrado: `-p` solo (más `-mhe=on` en 7z, `-mem=AES256` en zip); 7-Zip pide la contraseña y la lee de la entrada estándar. Al extraer no lleva `-p`: si el archivo está cifrado la pide y la lee de la entrada.
- zip: con cifrado se usa siempre 7-Zip. `cifrado(entorno, true)` es falso para Zip si no hay 7-Zip; `cifrado(entorno, false)` (extraer) es falso si no hay 7-Zip (unzip no lee la contraseña de la entrada).
- rar al comprimir con cifrado: `-hp` solo. Al extraer: con contraseña no lleva `-p…`; sin contraseña lleva `-p-` (como el original).

- [ ] **Step 1: pruebas que fallan** (valores exactos; `e8()` = entorno con tar GNU, gzip, pigz, bzip2, xz 5.4, zstd multi-thread, 7z, zip, unzip, unrar, dd-progreso, 8 cpus, 16 GiB; `e_min()` = tar + gzip):
  - `gzip_prefiere_pigz`: `Gzip.binario(e8) == Some("pigz")`, etiqueta `"gzip (pigz, multihilo)"`, parámetros `[nivel, hilos, rsyncable]` con la opción extra `"11 - zopfli, extremadamente lento"`; en `e_min`: `[nivel, rsyncable]`, etiqueta `"gzip"`.
  - `filtros`: Gzip nivel 9 hilos 4 rsyncable en e8 → `"pigz -9 -p4 --rsyncable"`; Xz nivel 9 extremo dicc 64 MiB hilos 2 límite 1 GiB → `"xz --lzma2=preset=9e,dict=64MiB --threads=2 --memlimit-compress=1GiB"`; Xz nivel 6 → `"xz -6 --threads=1"`; Zstd nivel 22 hilos 8 ventana 128 MiB adapt → `"zstd --ultra -22 -T8 --long=27 --adapt"`; Brotli nivel 11 ventana 30 → `"brotli -q11 --large_window=30"`, ventana 22 → `--lgwin=22`; Lz4 nivel 9 bloque 7 favor → `"lz4 -9 -B7 --favor-decSpeed"`; `Sin.filtro == ""`.
  - `memoria_estimada`: Bzip2 nivel 9 hilos 2 → `13680000`; Xz nivel 9 hilos 1 → `(64*MIB) * 21 / 2`; 7z nivel 5 hilos 8 → `16*MIB*11*8`; Rar sin diccionario hilos 2 → `32*MIB*4*2`.
  - `catalogo_y_disponibilidad`: `catalogo().len() == 20`; en `e_min`, comprimir = `[Tar(Sin), Tar(Gzip)]` y descomprimir agrega `Flujo(Gzip)`; en e8 `Rar` está solo en descomprimir y su etiqueta es `"rar (.rar, solo para descomprimir)"`; `preferido` de e8 → el de `.tar.gz`.
  - `tar_comprimir`: `Tar(Gzip).comando(e8, "/home/ana", ["docs", "-raro"], "/tmp/x.tar.gz", nivel 6 hilos 8 seguir_errores)` == `cd /home/ana && tar --create --verbose --checkpoint=500 '--checkpoint-action=echo=avance %{r}T' --ignore-failed-read --use-compress-program 'pigz -6 -p8' --file /tmp/x.tar.gz -- docs -raro` (con el formato real de `citar`).
  - `tar_extraer`: con dd → `mkdir -p /d && cd /d && dd if=/a.tar.gz bs=1M status=progress | tar --extract --verbose --use-compress-program 'pigz -p8' --keep-old-files --file -`; sin dd-progreso → `--file /a.tar.gz` sin `dd`.
  - `flujo_extraer`: `/v/log.gz` a `/d` sin sobrescribir, con dd → `mkdir -p /d && { set -C; dd if=/v/log.gz bs=1M status=progress | pigz -d -c -p8 > /d/log; }`; nombre sin la extensión → `log.sin_comprimir`.
  - `siete_zeta`: comprimir con cifrado → contiene ` -p -mhe=on ` y no hay nada después de `-p` pegado; opciones `-t7z -mx=5 -mmt=8 -m0=LZMA2 -ms=on`, `-bb1 -bsp1 -y -- destino nombres`; volumen `100m` → `-v100m`. Extraer: `mkdir -p /d && 7z x -mmt=8 -aoa -bb1 -bsp1 -y -o/d -- /a.7z`, sin `-p` aunque `cifrado` sea verdadero.
  - `zip`: sin cifrado con `zip` → `cd /b && zip --recurse-paths -6 /tmp/x.zip ./docs ./-raro`; método bzip2 → `-Z bzip2`; con cifrado → usa 7z: `-tzip … -p -mem=AES256`; sin `zip` → 7z y parámetros sin diccionario/sólido/palabras/método; extraer con unzip → `unzip -o /a.zip -d /d`, `-n` si no sobrescribe; `Zip.cifrado(e_solo_zip, true) == false`.
  - `rar`: comprimir cifrado → `-hp` solo; extraer sin clave → `unrar x -o+ -y -p- -- /a.rar /d/`; con clave no hay `-p`.
  - `la_contrasena_nunca_esta_en_el_comando`: para cada formato con cifrado, el comando con `cifrado = true` no cambia con ninguna contraseña (la firma no la recibe) y `validar` rechaza volumen `"10x"` con `"El tamaño de volumen no es válido. Escriba un número con k, m o g al final, por ejemplo 100m."`.
  - `reconocer`: `"X.TAR.GZ"` → `Tar(Gzip)`; `"a.tgz"` → `Tar(Gzip)`; `"a.gz"` → `Flujo(Gzip)`; `"a.rar"` con e_min → `None`; `reconocer_por_tipo("application/gzip\ntar|si", e8)` → `Tar(Gzip)`; `"application/zip\ntar|no"` → `Zip`; `"text/plain\ntar|no"` → `None`.
  - `nombres`: `carpeta_comun(["/home/ana/a", "/home/ana/b/c"]) == "/home/ana"`; `["/a", "/b"]` → `"/"`; `nombres_relativos` con base `/` quita la barra; `nombre_propuesto(["/home/ana/docs/"], Tar(Gzip))` → `"docs.tar.gz"`; varios → nombre de la carpeta común o `"archivos"`; `carpeta_propuesta("/x/a.tar.gz") == "/x/a"`; `"/x/.zip"` → `"/x/extraido"`.
- [ ] **Step 2–4:** rojo, implementar, verde. **Step 5:** commit «Compresión: formatos y comandos».

### Task 3: Avance y operación (`avance.rs`, `operacion.rs`)

**Files:** Create `crates/nucleo/src/compresion/avance.rs` (+tests), `crates/nucleo/src/compresion/operacion.rs` (+tests).

**Produces:**
- `avance`: `Tipo { Porcentaje, Bytes, Entradas }`; `Medicion { tipo, patron: Patron, comando_total: String, unidad: &'static str }`; `Patron { Porcentaje, Tar, Dd, Entrada }` con `leer(linea) -> Option<u64>` (equivalentes a mano de `(\d{1,3})\s*%`, `avance\D*(\d+)`, `(\d+)\s+bytes`, `^\s+\S+:\s+\S`; Entrada devuelve `Some(1)`); `Formato::medicion(&Entorno, base, nombres) -> Option<Medicion>` y `medicion_extraer(&Entorno, archivo) -> Option<Medicion>` (impl en `avance.rs`); `leer_total(stdout) -> u64`; `parece_problema(linea)`, `es_diagnostico(linea)`; `Seguidor::nuevo(Option<Medicion>, total) `, `recibir(&mut self, linea, transcurrido: f64) -> Option<(Option<u8>, String)>` (como mucho un aviso cada 0,3 s), `problemas() -> String` (máx. 50), `detalle(transcurrido) -> String`, `restante`.
- `operacion`: `SIN_MOTORES`, `Datos { comprimiendo, formato: Formato, elementos: Vec<String>, destino: String, valores: Valores, cifrar: bool }`; `comando(&Entorno, &Datos) -> String` (`""` si falta algo); `destino_propuesto`, `partes_guardar_como`, `texto_memoria`, `aviso_memoria`, `validar(&Datos, clave: &str, repetida: Option<&str>) -> Option<String>`, `mensaje_exito`, `titulo(&Datos) -> String` (`"Comprimir en …"` / `"Descomprimir en …"`), `Desenlace { Exito, ConAvisos, SinPermiso, Fallo }`, `desenlace(ok, codigo: Option<i32>, formato, como_root, problemas: &str) -> Desenlace`, `entrada_clave(&Datos, clave: &str) -> Option<String>` (la contraseña dos veces, una por renglón, al comprimir; una al extraer; `None` sin cifrado).

- [ ] **Step 1: pruebas que fallan:**
  - `patrones`: Porcentaje `" 45% 12 + a.txt"` → 45, `"100 %"` → 100, `"sin nada"` → None; Tar `"tar: avance 5120000T"`… el original imprime `avance 5120000T` → 5120000; Dd `"1048576 bytes (1.0 MB, 1.0 MiB) copied"` → 1048576; Entrada `"  adding: a.txt (deflated 5%)"` → Some, `"Archive:  x.zip"` → None.
  - `seguidor_por_bytes`: total 1000, líneas `avance 500` en t=0,4 → `(Some(50), "50 % — 500 B de 1000 B")`; línea menor no retrocede; a t=10 con 50 % → detalle termina en `"queda menos de un minuto"`; 1 % a t=100 → `"quedan unas 2 h 45 min"`.
  - `seguidor_limita_los_avisos`: dos líneas con 0,1 s de diferencia → la segunda devuelve `None`.
  - `seguidor_sin_medicion`: `"3 líneas de avance"`, `"1 línea de avance"`.
  - `seguidor_junta_problemas`: `"tar: ./x: Cannot open: Permission denied"` queda; `"tar: avance 500T"` y `"./docs/a.txt"` no; con 60 problemas guarda 50.
  - `entradas_no_pasan_del_total`: 12 entradas contra total 10 → `"100 % — 10 de 10 archivos"`.
  - `validar`: destino terminado en `/` al comprimir → `"El destino tiene que ser un archivo, no una carpeta."`; cifrar sin clave → `"Escriba la contraseña."`; claves distintas → texto del original; clave con salto de línea → `"La contraseña no puede tener saltos de línea."`.
  - `memoria`: Xz nivel 9 con 8 hilos y 1 GiB disponible → `aviso_memoria` Some con `"¿Desea ejecutarla igual?"`; `texto_memoria` empieza `"Memoria estimada para comprimir: "`; descomprimiendo → `""`/None.
  - `desenlace`: ok → Exito; código 1 → ConAvisos; código 2 con `"Permission denied"` y no root → SinPermiso; igual como root → Fallo; código 2 → Fallo.
  - `la_clave_va_por_la_entrada`: comprimiendo → `"s3 'c\ns3 'c\n"`; extrayendo → `"s3 'c\n"`; sin cifrar → None; y `comando(...)` no contiene `s3`.
- [ ] **Step 2–4.** **Step 5:** commit «Compresión: avance y operación».

### Task 4: Operaciones remotas

**Files:** Modify `crates/remoto/src/operaciones/mod.rs` (método nuevo del trait + `pub mod compresion;`), `doble.rs`; Create `crates/remoto/src/operaciones/compresion.rs` (+tests).

**Produces:**
- `Remoto::correr_seguido(&self, comando, como_root, entrada: Option<&str>, tiempo: u64, cancelacion: Option<&Cancelacion>, al_llegar: &mut dyn FnMut(&str)) -> Result<ResultadoComando, ErrorRemoto>`; en `Conexion` llama a `Conexion::correr_en_vivo` con `Opciones { como_root, entrada, tiempo }`; el `Doble` guarda la entrada recibida (`entradas() -> Vec<Option<String>>`) y entrega stdout y stderr por renglones.
- `compresion::detectar(r) -> Result<Entorno, ErrorOperacion>`; `reconocer(r, &Entorno, archivo) -> Result<Reconocido, ErrorOperacion>` (`Reconocido { formato: Option<usize>, mensaje: String }`, índices sobre `formatos_descomprimir`); `Previa { permiso: Option<String>, permiso_incompleto: bool, memoria: Option<String>, existe: Option<String> }`; `preparar(r, &Entorno, &Datos, root: bool) -> Result<Previa, ErrorOperacion>`; `Fin { desenlace: Desenlace, exito: String, problemas: String, codigo: Option<i32> }` (serde); `ejecutar(r, &Entorno, &Datos, clave: Option<&str>, root: bool, cancelacion: Option<&Cancelacion>, al_avanzar: &mut dyn FnMut(Option<u8>, &str)) -> Result<Fin, ErrorOperacion>`.

- [ ] **Step 1: pruebas que fallan** (con `Doble`):
  - `detecta_el_entorno_con_un_solo_comando`.
  - `reconoce_por_nombre_sin_preguntar_al_servidor` y `reconoce_por_contenido` (mensaje `"Formato reconocido por el contenido del archivo: tar + gzip (.tar.gz)"`), `no_reconocido` (mensaje del original).
  - `preparar_pregunta_por_el_destino_que_existe` (`"Ya hay algo en '/tmp/x.tar.gz'.\n\n¿Desea reemplazarlo?"`), `preparar_avisa_permiso` (termina en `"¿Desea ejecutarla con privilegios de root?"`), `como_root_no_comprueba_permisos`.
  - `ejecutar_mide_el_total_y_sigue_el_avance`: total `1000`, salida `avance 500` → `al_avanzar(Some(50), …)`; `Fin.desenlace == Exito`, `exito == "Se creó '/tmp/x.tar.gz'."`.
  - `la_contrasena_va_por_la_entrada_y_no_en_el_comando`: 7z cifrado → `doble.entradas()` del último comando == `Some("clave\nclave\n")` y ningún `pedido` contiene `clave`.
  - `codigo_uno_es_con_avisos` y `permiso_denegado_ofrece_root` (SinPermiso con los problemas juntados).
  - `cancelada_devuelve_el_error_de_cancelacion` (el doble devuelve `ErrorRemoto::Cancelado`).
- [ ] **Step 2–4.** **Step 5:** commit «Compresión: operaciones remotas».

### Task 5: Sección «Compresión» del panel

**Files:** Create `crates/panel/src/seccion_compresion.rs` (+`seccion_compresion/tests.rs`); Modify `crates/panel/src/main.rs`, `crates/panel/src/ventana.rs` (registrarla después de programas), `README.md` («Hito 7 de 10»), `docs/pruebas/hito-7-compresion.md`.

**Interfaces — Consumes:** Tasks 1–4, `PanelTarea`, `selector::abrir`, `Sesion`, `dialogos`.

Rótulos (teclas libres): «O&peración:» (Choice: Comprimir, Descomprimir), «&Formato:», «&Elementos a comprimir:» / «Archivo a d&escomprimir:» (ListBox), «A&gregar…» / «Ele&gir el archivo…», «&Quitar», «Li&mpiar», «&Destino:», «Examina&r…», «Parámetros del formato» (los controles se arman de `Parametro`; sin tecla de acceso, etiqueta = `etiqueta` sin los dos puntos finales duplicados; la `ayuda` como texto bajo el control y en su descripción accesible), «Cifrar con con&traseña», «Contraseña del arc&hivo:», «Repet&ir la contraseña:», «&Vista previa del comando:», «E&jecutar». NOMBRE = "Compresión", GRUPO = "compresion".

Funciones puras con prueba: `rotulo_elementos(comprimiendo)`, `rotulo_agregar(comprimiendo)`, `texto_elementos(n)` (`"3 elementos para comprimir."`, singular), `anuncio_modo`, `preguntas(&Previa) -> Vec<(titulo, texto)>` (orden: «Permiso denegado», «Memoria insuficiente», «El destino ya existe»), `texto_final(&Fin) -> (titulo, resumen)` («La operación terminó correctamente.», «La operación terminó con avisos.», «La operación falló.»), `pregunta_root(problemas)` (`"El servidor negó el permiso.\n\n{problemas}\n\n¿Desea reintentar con privilegios de root?"`).

Comportamiento: al mostrarse detecta el entorno (una vez por sesión; se olvida al cambiar de máquina o contenedor); sin motores muestra `SIN_MOTORES` y deshabilita nada: «Ejecutar» responde con ese mensaje. Cambiar operación o formato rearma parámetros y vista previa. Elegir el archivo a descomprimir llama a `reconocer` y elige el formato. El destino se propone mientras el usuario no lo haya escrito. «Ejecutar»: valida → `preparar` en fondo → preguntas → (root: `operar_como_root`) → tarea cancelable; avance por `Tarea::fijar_progreso`; al terminar, diálogo con resultado y problemas; `SinPermiso` ofrece reintentar como root; cancelada no ofrece nada. Las contraseñas se borran de los campos y de memoria al terminar y al desconectar.

- [ ] **Step 1:** pruebas de las funciones puras + paso de autoprueba (arma la sección con un entorno de ejemplo, cambia a descomprimir y vuelve, comprueba rótulos sin teclas repetidas y que la vista previa cambia con el nivel). **Step 2–4.** **Step 5:** commit «Sección de compresión».

### Task 6: Desde Archivos y prueba real

**Files:** Modify `crates/panel/src/seccion_archivos.rs`, `crates/panel/src/ventana.rs` (camino para que una sección pida mostrar otra con datos), `docs/pruebas/hito-7-compresion.md`.

- Acciones «Comprimir…» y «Descomprimir…» en Archivos: llevan la selección a Compresión (modo, elementos y destino propuesto) y cambian de sección.
- [ ] **Step 1:** prueba pura de qué se envía (`pedido_compresion(seleccion, carpeta) -> Option<Pedido>`: sin selección → None; un archivo reconocible con «Descomprimir…»). **Step 2–4.**
- [ ] **Step 5: prueba manual** contra el sshd local (tar.gz, tar.zst si hay, 7z con y sin contraseña, zip, extraer cada uno, cancelar una compresión grande, destino existente, permiso denegado → root). Anotar resultados en `docs/pruebas/hito-7-compresion.md`. Commit «Compresión desde Archivos».

## Cierre

- `cargo test --workspace`, `cargo clippy --workspace --all-targets`, `cargo deny check licenses sources`, `bash empaquetar/terceros.sh` (sin cambios), autoprueba en los dos modos.
