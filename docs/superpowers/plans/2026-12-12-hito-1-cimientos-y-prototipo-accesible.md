# Hito 1: cimientos y prototipo accesible — Plan de implementación

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Dejar el workspace de Rust, la CI en los tres sistemas, el control de licencias y una ventana de prototipo con los controles que usará toda la aplicación, para que el dueño confirme con NVDA, JAWS, VoiceOver y Orca que wxWidgets cumple antes de construir el resto.

**Architecture:** Workspace de Cargo con tres crates: `nucleo` (sin red ni interfaz), `remoto` (conexión y tareas) y `panel` (ejecutable con `wxdragon`). Este hito crea los tres con sus primeras piezas reales (citado de shell, listado de carpetas, tareas en segundo plano) y una interfaz de prototipo que las usa con datos de ejemplo, sin SSH.

**Tech Stack:** Rust 1.97 (edición 2024), `wxdragon` 0.9.25, `serde_json`, `cargo-deny`, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-12-panel-escritorio-rust-design.md`

Este es el primero de varios planes. El diseño tiene diez hitos independientes; cada uno lleva su propio plan, escrito cuando el anterior esté aprobado. Los hitos 2 en adelante dependen del resultado de este.

## Global Constraints

- Licencias admitidas en dependencias: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, y la wxWindows Library Licence de wxWidgets. Ninguna otra sin consultarlo. Prohibidas GPL, AGPL y LGPL.
- Solo controles nativos de wxWidgets. Ningún control dibujado a mano. Para tablas se usa `ListCtrl` en modo reporte, nunca `DataViewCtrl` (en Windows es genérico y los lectores de pantalla lo leen mal).
- Cada control tiene etiqueta visible asociada o nombre accesible. La etiqueta se asocia creando el `StaticText` justo antes que el control (los tres sistemas toman el nombre del hermano anterior). Un control sin etiqueta a la vista recibe el nombre con `set_accessibility_label`; `set_name` no sirve: es un identificador interno de wxWidgets que los lectores no leen.
- Toda acción se alcanza con teclado y figura en la barra de menús con su atajo.
- Los cambios de estado se anuncian sin mover el foco, siempre a través de `anuncio::anunciar`.
- Nada depende solo del color, la posición o la sangría.
- Textos de la interfaz en español, copiados del original cuando existan.
- El original (`referencia/original/`) es la especificación de comportamiento: mismos comandos, mismos parseos, mismos textos. Se reimplementa, no se translitera; si un fragmento parece venir de un proyecto conocido, se reescribe desde la documentación de la herramienta.
- Márgenes y separaciones solo desde `panel::estilo`.
- Nombre del programa: «Panel de Administración»; ejecutable `panel-admin`.
- Plataformas: Windows 10+ x64; macOS 11+ universal con firma ad-hoc; Linux x86_64 con GTK 3.
- Los commits no llevan ningún identificador de modelo.

## Review Focus

1. Nombre de archivo con tabulador o salto de línea en un listado: debe verse entero y no partir el registro. → Tarea 2.
2. Listado de decenas de miles de entradas: la tabla no se congela ni tarda en abrir. → Tarea 6.
3. Tarea que emite más de 5.000 líneas: se descartan las más viejas y la numeración sigue siendo correcta. → Tarea 3.
4. Ráfaga de anuncios (una línea de salida por milisegundo): el lector de pantalla no se satura; se anuncia el estado, no cada línea. → Tareas 4 y 7.
5. Cerrar la ventana con una tarea corriendo: pide confirmación nombrando la tarea. → Tarea 7.

## Estructura de archivos

```
Cargo.toml                      workspace
deny.toml                       licencias admitidas
LICENSE                         aviso propietario (reemplaza la GPL v2)
README.md                       qué es, cómo compilar
referencia/original/            el cliente-ssh original, sin __pycache__
crates/nucleo/src/lib.rs
crates/nucleo/src/resultado.rs  ResultadoComando
crates/nucleo/src/shell.rs      citar (equivalente a shlex.quote)
crates/nucleo/src/listado.rs    port de logica/listado.py
crates/remoto/src/lib.rs
crates/remoto/src/cancelacion.rs
crates/remoto/src/tareas.rs     port de web/tareas.py
crates/panel/src/main.rs
crates/panel/src/estilo.rs      márgenes y tamaños
crates/panel/src/anuncio.rs     anunciar + anuncio/{windows,macos,linux}.rs
crates/panel/src/hilo.rs        trabajo en fondo que vuelve a la interfaz
crates/panel/src/dialogos.rs    mensaje, confirmación, entrada, clave
crates/panel/src/ventana.rs     marco, menús, lista de secciones, estado
crates/panel/src/panel_tarea.rs panel de operación en curso
crates/panel/src/prototipo/     tabla.rs, formulario.rs, tarea.rs
.github/workflows/ci.yml
docs/pruebas/hito-1-accesibilidad.md
```

---

### Task 1: Workspace, licencia y referencia

**Files:**
- Create: `Cargo.toml`, `deny.toml`, `README.md`, `.gitignore`, `crates/{nucleo,remoto,panel}/Cargo.toml`, `crates/nucleo/src/lib.rs`, `crates/remoto/src/lib.rs`, `crates/panel/src/main.rs`
- Create: `referencia/original/**` (copia del zip sin `__pycache__` ni `.pyc`)
- Modify: `LICENSE`

**Interfaces:**
- Produces: crates `nucleo`, `remoto` (depende de `nucleo`), `panel` (binario `panel-admin`, depende de ambos). `[workspace.package]` con `edition = "2024"`, `license = "LicenseRef-Propietaria"`, `publish = false`.

- [ ] **Step 1:** Crear el workspace con los tres crates vacíos; `panel/src/main.rs` solo imprime la versión.
- [ ] **Step 2:** Copiar el original a `referencia/original/` excluyendo `__pycache__/` y `*.pyc`. Agregar `referencia/original/LEEME.md`: «Código original, solo como especificación. Se elimina al terminar el port.»
- [ ] **Step 3:** Reemplazar `LICENSE` por: «Copyright (c) 2026. Todos los derechos reservados. Software propietario. No se permite copiar, modificar ni distribuir este programa ni su código sin autorización escrita del titular.» El README dice que el texto legal definitivo lo pone el titular.
- [ ] **Step 4:** Escribir `deny.toml` con `[licenses] allow` igual a la lista de Global Constraints y `[bans] multiple-versions = "warn"`. Los crates del workspace se exceptúan con `[licenses.private] ignore = true`.
- [ ] **Step 5:** Verificar.

Run: `cargo build --workspace && cargo install cargo-deny --locked && cargo deny check licenses`
Expected: compila; `licenses ok`.

- [ ] **Step 6:** Commit: `Workspace de Rust, licencia propietaria y código de referencia`.

### Task 2: `nucleo`: resultado, citado de shell y listado

**Files:**
- Create: `crates/nucleo/src/resultado.rs`, `crates/nucleo/src/shell.rs`, `crates/nucleo/src/listado.rs`
- Modify: `crates/nucleo/src/lib.rs`
- Referencia: `referencia/original/logica/listado.py`, `referencia/original/tests/test_listado.py`, `command.CommandResult` en `referencia/original/command.py`

**Interfaces:**
- Produces:
  - `pub struct ResultadoComando { pub stdout: String, pub stderr: String, pub estado: i32 }` con `pub fn ok(&self) -> bool` (`estado == 0`) y `pub fn nuevo(stdout: &str, stderr: &str, estado: i32) -> Self`.
  - `pub fn shell::citar(texto: &str) -> String`
  - `listado::FORMATO_FIND`, `listado::LISTAR_SIN_PRINTF`, `listado::LIMITE_TAMANO: u32 = 60`
  - `pub struct Entrada { pub nombre: String, pub tipo: String, pub destino: String, pub modo: u32, pub permisos: String, pub usuario: String, pub grupo: String, pub tamano: String, pub fecha: String }`
  - `pub fn comando_listar(ruta: &str) -> String`, `pub fn parsear(crudo: &str) -> Vec<Entrada>`, `pub fn es_navegable(e: &Entrada) -> bool`, `pub fn descripcion_tipo(e: &Entrada) -> &'static str`, `pub fn tamano_legible(bytes: &str) -> String`, `pub fn comando_tamano(ruta: &str) -> String`, `pub fn falta_permiso(r: &ResultadoComando) -> bool`
  - `pub struct Tamano { pub bytes: Option<u64>, pub texto: String, pub parcial: bool, pub agotado: bool, pub motivo: String }`, `pub fn leer_tamano(r: &ResultadoComando) -> Tamano`

- [ ] **Step 1: Tests de `citar`** (mismas reglas que `shlex.quote` de Python):

```rust
assert_eq!(citar(""), "''");
assert_eq!(citar("abc_@%+=:,./-9"), "abc_@%+=:,./-9");
assert_eq!(citar("a b"), "'a b'");
assert_eq!(citar("it's"), "'it'\"'\"'s'");
assert_eq!(citar("ñ"), "'ñ'");
assert_eq!(citar("a\nb"), "'a\nb'");
```

- [ ] **Step 2:** Run `cargo test -p nucleo shell` → FAIL (no existe). Implementar `citar`. Run → PASS.
- [ ] **Step 3: Tests de `leer_tamano`**, portados uno a uno de `test_listado.py` con los mismos nombres y valores (`"b\n300005\t/srv/app\n"` → `bytes == Some(300005)`, `texto == "293.0 KB"`, `motivo == ""`; parcial → `"≥ 4.0 KB"`; `k` → `12 * 1024` y motivo contiene `"disco"`; estados 124 y 143 → `agotado`, `texto == "—"`; error de du → `bytes == None`, motivo contiene `"No such file"`).
- [ ] **Step 4: Tests de `parsear` y compañía:**

```rust
// carpetas primero, luego por nombre sin distinguir mayúsculas
let crudo = "f\tf\t644\t-rw-r--r--\troot\troot\t12\t2026-01-02 03:04\tzeta\0\
             d\td\t755\tdrwxr-xr-x\troot\troot\t4096\t2026-01-02 03:04\tBeta\0\
             f\tf\t600\t-rw-------\tana\tana\t5\t2026-01-02 03:04\talfa\0";
let e = parsear(crudo);
assert_eq!(e.iter().map(|x| x.nombre.as_str()).collect::<Vec<_>>(), ["Beta", "alfa", "zeta"]);
assert_eq!(e[0].modo, 0o755);
// Review Focus 1: tabulador y salto de línea dentro del nombre
let raro = "f\tf\t644\t-rw-r--r--\tu\tg\t1\t2026-01-02 03:04\ta\tb\nc\0";
assert_eq!(parsear(raro)[0].nombre, "a\tb\nc");
// registro incompleto se descarta; modo no octal vale 0
assert!(parsear("f\tf\t644\0").is_empty());
assert_eq!(tamano_legible("512"), "512 B");
assert_eq!(tamano_legible("1536"), "1.5 KB");
assert_eq!(tamano_legible("x"), "x");
assert!(comando_listar("/a b").starts_with("cd '/a b' && pwd && "));
```

  Más: `es_navegable` (carpeta; enlace con destino `d`; no archivo), `descripcion_tipo` (los cuatro textos del original), `falta_permiso` con «Permiso denegado» en stderr.
- [ ] **Step 5:** Run `cargo test -p nucleo` → FAIL. Implementar `listado.rs` siguiendo `listado.py`: constantes y textos idénticos carácter por carácter. Run → PASS.
- [ ] **Step 6:** Commit: `nucleo: citado de shell y listado de carpetas`.

### Task 3: `remoto`: cancelación y tareas en segundo plano

**Files:**
- Create: `crates/remoto/src/cancelacion.rs`, `crates/remoto/src/tareas.rs`
- Modify: `crates/remoto/src/lib.rs`, `crates/remoto/Cargo.toml` (agrega `serde_json`)
- Referencia: `referencia/original/web/tareas.py`, `command.Cancelacion` en `referencia/original/command.py`

**Interfaces:**
- Produces:
  - `pub struct Cancelacion` (clonable, compartida): `pub fn nueva() -> Self`, `pub fn cancelar(&self)`, `pub fn cancelada(&self) -> bool`.
  - `pub enum ErrorTarea { Cancelada(String), ConexionPerdida(String), Otro(String) }`
  - `pub enum Estado { Corriendo, Terminada, Fallida, Cancelada }`
  - `pub const MAXIMO_LINEAS: usize = 5000;`
  - `pub struct Progreso { pub porcentaje: Option<f64>, pub detalle: String }`
  - `pub struct Tarea` (se comparte como `Arc<Tarea>`): `id() -> u64`, `grupo() -> &str`, `titulo() -> &str`, `estado() -> Estado`, `cancelable() -> bool` (solo mientras corre), `agregar(&self, linea: &str)`, `fijar_progreso(&self, p: Progreso)`, `progreso() -> Option<Progreso>`, `lineas_desde(&self, desde: usize) -> (Vec<String>, usize)`, `resultado() -> Option<serde_json::Value>`, `error() -> Option<String>`, `conexion_perdida() -> bool`, `segundos() -> u64`, `cancelar(&self)`, `cancelacion() -> Option<Cancelacion>`.
  - `pub struct Tareas`: `nuevas(avisar: impl Fn(u64) + Send + Sync + 'static) -> Self`; `lanzar(&self, grupo: &str, titulo: &str, cancelable: bool, trabajo: impl FnOnce(&Tarea) -> Result<serde_json::Value, ErrorTarea> + Send + 'static) -> Result<Arc<Tarea>, TareaOcupada>`; `obtener(id) -> Option<Arc<Tarea>>`; `del_grupo(grupo) -> Option<Arc<Tarea>>`; `hay_en_curso() -> bool`; `en_curso() -> Vec<Arc<Tarea>>`; `exigir_libre(grupo) -> Result<(), TareaOcupada>`.
  - `pub struct TareaOcupada { pub titulo: String }`, con `Display` = `"Hay una operación en curso: {titulo}"`.
  - `avisar(id)` se llama desde el hilo de la tarea en cada línea nueva, cambio de progreso y al terminar. Las terminadas se conservan 3600 s.

- [ ] **Step 1: Tests** (con hilos reales y canales para sincronizar):

```rust
// termina y guarda el resultado
// falla con Otro("x")  -> Estado::Fallida, error()==Some("x"), !conexion_perdida()
// ConexionPerdida      -> Fallida y conexion_perdida()
// Cancelada("c")       -> Estado::Cancelada
// segundo lanzar en el mismo grupo mientras corre -> Err(TareaOcupada), mensaje exacto
// otro grupo a la vez  -> Ok
// cancelar() en tarea cancelable -> cancelacion().unwrap().cancelada()
// cancelar() en tarea no cancelable -> no hace nada y no entra en pánico
// cancelable() es false cuando ya terminó
// Review Focus 3:
for i in 0..5003 { t.agregar(&format!("l{i}")); }
let (l, sig) = t.lineas_desde(0);
assert_eq!((l.len(), sig), (5000, 5003));
assert_eq!(l[0], "l3");
let (l, sig) = t.lineas_desde(5001);
assert_eq!((l, sig), (vec!["l5001".to_string(), "l5002".to_string()], 5003));
assert!(t.lineas_desde(9999).0.is_empty());
// avisar se llamó al menos una vez por línea y una al terminar
// un pánico dentro de `trabajo` deja la tarea Fallida, no colgada
```

- [ ] **Step 2:** Run `cargo test -p remoto` → FAIL. Implementar. Run → PASS.
- [ ] **Step 3:** Commit: `remoto: tareas en segundo plano con salida en vivo`.

### Task 4: `panel`: estilo, anuncios y trabajo en fondo

**Files:**
- Create: `crates/panel/src/estilo.rs`, `crates/panel/src/anuncio.rs`, `crates/panel/src/anuncio/{windows,macos,linux}.rs`, `crates/panel/src/hilo.rs`
- Modify: `crates/panel/Cargo.toml` (`wxdragon = "0.9.25"` con `default-features = false`, más las features que hagan falta; `windows-sys` y `objc2` solo en su plataforma)

**Interfaces:**
- Produces:
  - `estilo::MARGEN: i32 = 12`, `estilo::SEPARACION: i32 = 8`, `estilo::ANCHO_LISTA_SECCIONES: i32 = 200`, `estilo::TAMANO_INICIAL: (i32, i32) = (1000, 680)`, `estilo::TAMANO_MINIMO: (i32, i32) = (720, 480)`.
  - `anuncio::Anunciador`: `nuevo(marco: &Frame, barra: &StatusBar) -> Self` (clonable); `anunciar(&self, texto: &str)` escribe el texto en el campo 0 de la barra de estado y lo entrega al lector de pantalla sin mover el foco; `anunciar_urgente(&self, texto: &str)` interrumpe lo que se esté leyendo (errores).
  - `anuncio::Limitador`: `nuevo(intervalo: Duration) -> Self`; `debe_anunciar(&mut self, ahora: Instant, texto: &str) -> bool` — false si el texto es vacío, igual al último, o no pasó el intervalo.
  - `hilo::en_fondo<T: Send + 'static>(trabajo: impl FnOnce() -> T + Send + 'static, al_volver: impl FnOnce(T) + 'static)`: corre `trabajo` en un hilo y `al_volver` en el hilo de la interfaz (`wxdragon::call_after`).

Técnica de anuncio por sistema (decidida):
- Windows: `UiaRaiseNotificationEvent` sobre el proveedor de la ventana (`windows-sys`), procesamiento `ImportantMostRecent` para `anunciar` e `ImportantAll` para `anunciar_urgente`. NVDA y JAWS lo leen.
- macOS: `NSAccessibilityPostNotificationWithUserInfo` con `NSAccessibilityAnnouncementRequestedNotification` y prioridad media o alta (`objc2`).
- Linux: señal `announcement` de ATK sobre el objeto accesible de la ventana (ATK 2.46+); si no está, `notification`.
- Si la llamada nativa falla, no hay error: queda el texto en la barra de estado.

- [ ] **Step 1: Tests de `Limitador`:**

```rust
let t0 = Instant::now();
let mut l = Limitador::nuevo(Duration::from_secs(3));
assert!(l.debe_anunciar(t0, "10 %"));
assert!(!l.debe_anunciar(t0 + Duration::from_secs(1), "11 %"));   // Review Focus 4
assert!(l.debe_anunciar(t0 + Duration::from_secs(3), "40 %"));
assert!(!l.debe_anunciar(t0 + Duration::from_secs(9), "40 %"));   // repetido
assert!(!l.debe_anunciar(t0 + Duration::from_secs(9), ""));
```

- [ ] **Step 2:** Run `cargo test -p panel` → FAIL. Implementar `Limitador`. Run → PASS.
- [ ] **Step 3:** Instalar las dependencias de compilación de Linux (`apt-get update && apt-get install -y libclang-dev pkg-config libgtk-3-dev libpng-dev libjpeg-dev libgl1-mesa-dev libglu1-mesa-dev libxkbcommon-dev libexpat1-dev libtiff-dev`) e implementar `estilo`, `Anunciador` y `en_fondo`.
- [ ] **Step 4:** Run `cargo build -p panel && cargo deny check licenses` → compila; `licenses ok`. Si `wxdragon` no compila en este entorno, parar y avisar: es un bloqueo del hito.
- [ ] **Step 5:** Commit: `panel: estilo, anuncios al lector de pantalla y trabajo en fondo`.

### Task 5: Ventana principal y diálogos

**Files:**
- Create: `crates/panel/src/ventana.rs`, `crates/panel/src/dialogos.rs`
- Modify: `crates/panel/src/main.rs`

**Interfaces:**
- Consumes: `estilo::*`, `Anunciador`.
- Produces:
  - `dialogos::mensaje(padre, titulo, texto)`, `dialogos::error(padre, titulo, texto)`, `dialogos::confirmar(padre, titulo, texto, etiqueta_si: &str) -> bool` (el botón por omisión es Cancelar), `dialogos::pedir_texto(padre, titulo, etiqueta, inicial) -> Option<String>`, `dialogos::pedir_clave(padre, titulo, etiqueta) -> Option<String>`, `dialogos::texto_largo(padre, titulo, encabezado, texto)` (cuadro multilínea de solo lectura, para vistas previas).
  - `ventana::Seccion { pub nombre: &'static str, pub crear: fn(&Panel, &Contexto) -> Panel, pub acciones: fn() -> Vec<Accion> }`
  - `ventana::Accion { pub id: i32, pub etiqueta: &'static str, pub atajo: Option<&'static str>, pub ejecutar: Rc<dyn Fn()> }`
  - `ventana::Contexto { pub marco: Frame, pub anunciador: Anunciador, pub tareas: Arc<Tareas> }`
  - `ventana::abrir(secciones: Vec<Seccion>)`

Comportamiento:
- Marco con título «Panel de Administración», tamaño inicial y mínimo de `estilo`. Divisor: a la izquierda un `ListBox` con nombre accesible «Secciones»; a la derecha el panel de la sección.
- Elegir una sección (flechas en la lista, o Ctrl+1…Ctrl+9) muestra su panel, cambia el título a «{sección} — Panel de Administración» y anuncia el nombre de la sección. El foco no se mueve de la lista hasta pulsar Tab o Enter.
- F6 alterna el foco entre la lista de secciones y el panel.
- Menús: «Archivo» (Salir, Ctrl+Q), «Sección» (una entrada por sección con su Ctrl+número), «Acciones» (las de la sección activa, reconstruido al cambiar), «Ayuda» (Acerca de).
- Barra de estado con un campo.
- Diálogos: Escape cancela, Enter acepta, el foco inicial va al primer campo (o a Cancelar en las confirmaciones).

- [ ] **Step 1:** Implementar `dialogos.rs` con `MessageDialog`, `TextEntryDialog` y un `Dialog` propio para `texto_largo`.
- [ ] **Step 2:** Implementar `ventana.rs`.
- [ ] **Step 3:** `main.rs` abre la ventana con una sección vacía «Inicio».
- [ ] **Step 4:** Verificar en Linux.

Run: `xvfb-run -a cargo run -p panel -- --autoprueba`
Expected: con `--autoprueba` el programa abre la ventana, recorre todas las secciones, imprime `autoprueba ok` y sale con código 0. (El modo `--autoprueba` se agrega en este paso y queda en el programa.)

- [ ] **Step 5:** Commit: `panel: ventana principal, menús y diálogos`.

### Task 6: Prototipo: tabla y formulario

**Files:**
- Create: `crates/panel/src/prototipo/mod.rs`, `crates/panel/src/prototipo/tabla.rs`, `crates/panel/src/prototipo/formulario.rs`
- Modify: `crates/panel/src/main.rs`

**Interfaces:**
- Consumes: `nucleo::listado::{parsear, Entrada, descripcion_tipo, tamano_legible}`, `ventana::{Seccion, Accion, Contexto}`, `dialogos::*`.
- Produces: `prototipo::secciones() -> Vec<Seccion>` con «Tabla», «Formulario» y «Tarea» (esta última en la Tarea 7).

Sección «Tabla» (ensaya el administrador de archivos):
- Campo «Ruta» con botón «Ir» y un `ListCtrl` en modo reporte **virtual**, nombre accesible «Contenido de la carpeta», columnas Nombre, Tipo, Tamaño, Permisos, Propietario, Grupo, Modificado.
- Datos: un listado de ejemplo generado en memoria con el formato de `FORMATO_FIND` y pasado por `parsear`. Un selector «Cantidad de entradas» con 20 y 50.000 (Review Focus 2).
- La columna Tipo usa `descripcion_tipo`: el tipo se dice con palabras, no con un icono.
- Acciones (menú y botones): Actualizar (F5), Eliminar (Supr) con `confirmar` usando el texto del original para un elemento, Propiedades (Alt+Enter) con `texto_largo`. Selección múltiple con Mayús y Ctrl.
- Al cargar anuncia «{n} elementos».

Sección «Formulario» (ensaya los formularios de toda la aplicación):
- Texto con etiqueta, contraseña, `Choice`, `ComboBox` editable, `CheckBox`, grupo de `RadioButton`, `SpinCtrl`, texto multilínea, y un `Notebook` de dos pestañas con un campo en cada una.
- Botón «Validar»: si «Nombre» está vacío, pone el foco en ese campo y anuncia con `anunciar_urgente` «Falta el nombre». Si no, `mensaje` con los valores.
- Todos los rótulos llevan tecla de acceso (`&`).

- [ ] **Step 1:** Test en `tabla.rs` del generador de datos de ejemplo: `generar(50_000)` pasado por `parsear` da 50.000 entradas en menos de 1 s, e incluye un nombre con tabulador.
- [ ] **Step 2:** Run `cargo test -p panel prototipo` → FAIL. Implementar generador y las dos secciones. Run → PASS.
- [ ] **Step 3:** Run `xvfb-run -a cargo run -p panel -- --autoprueba` → `autoprueba ok`. La autoprueba carga las 50.000 entradas en la tabla y falla si tarda más de 2 s.
- [ ] **Step 4:** Commit: `prototipo: tabla virtual y formulario`.

### Task 7: Prototipo: tarea en curso y cierre

**Files:**
- Create: `crates/panel/src/panel_tarea.rs`, `crates/panel/src/prototipo/tarea.rs`
- Modify: `crates/panel/src/ventana.rs`, `crates/panel/src/prototipo/mod.rs`

**Interfaces:**
- Consumes: `remoto::tareas::{Tareas, Tarea, Estado, Progreso, ErrorTarea}`, `Anunciador`, `Limitador`.
- Produces:
  - `panel_tarea::PanelTarea`: `nuevo(padre: &Panel, ctx: &Contexto) -> Self`; `seguir(&self, tarea: Arc<Tarea>)`; `refrescar(&self)`.
  - `panel_tarea::texto_avance(p: &Progreso, segundos: u64) -> String` y `panel_tarea::texto_final(estado: Estado, titulo: &str, error: Option<&str>) -> String`.

Comportamiento:
- `PanelTarea`: título de la operación, texto de avance, `Gauge`, salida en un cuadro multilínea de solo lectura con nombre accesible «Salida de la operación», botón «Cancelar» habilitado solo si la tarea es cancelable y corre.
- El aviso de `Tareas` llega desde otro hilo: se pasa al hilo de la interfaz y se agrupa, de modo que el panel se refresque como mucho cada 100 ms y añada solo las líneas nuevas (`lineas_desde`).
- Anuncios: al empezar «{título}: en curso»; el avance pasa por un `Limitador` de 5 s; al terminar, `texto_final`. Nunca se anuncia cada línea de salida.
- `texto_final`: Terminada → «{título}: terminada»; Fallida → «{título}: falló. {error}»; Cancelada → «{título}: cancelada».
- Sección «Tarea»: botones «Iniciar tarea de ejemplo» (60 pasos, uno cada 250 ms, una línea y un progreso por paso, cancelable), «Iniciar tarea rápida» (20.000 líneas sin pausa) e «Iniciar tarea que falla».
- Al salir de la sección la tarea sigue; al volver, el panel retoma la del grupo con `Tareas::del_grupo`.
- Cerrar la ventana con tareas corriendo: `confirmar` con «Hay una operación en curso: {título}. Si cierra el programa se interrumpe. ¿Cerrar de todos modos?», botón «Cerrar». Con Cancelar, la ventana no se cierra.

- [ ] **Step 1: Tests:**

```rust
assert_eq!(texto_final(Estado::Terminada, "Copia", None), "Copia: terminada");
assert_eq!(texto_final(Estado::Fallida, "Copia", Some("sin espacio")), "Copia: falló. sin espacio");
assert_eq!(texto_final(Estado::Cancelada, "Copia", None), "Copia: cancelada");
assert_eq!(texto_avance(&Progreso { porcentaje: Some(41.6), detalle: "paso 25 de 60".into() }, 7),
           "42 % — paso 25 de 60 — 7 s");
assert_eq!(texto_avance(&Progreso { porcentaje: None, detalle: "".into() }, 65), "1 min 5 s");
```

- [ ] **Step 2:** Run `cargo test -p panel panel_tarea` → FAIL. Implementar. Run → PASS.
- [ ] **Step 3:** Ampliar `--autoprueba`: lanza la tarea rápida, espera a que termine y falla si el cuadro de salida no acaba en la línea 20.000 o si la interfaz estuvo más de 500 ms sin atender eventos; luego intenta cerrar con una tarea corriendo y comprueba que se pidió confirmación (Review Focus 5; en autoprueba la confirmación se responde sola y queda registrada).
- [ ] **Step 4:** Run `xvfb-run -a cargo run -p panel -- --autoprueba` → `autoprueba ok`.
- [ ] **Step 5:** Commit: `prototipo: panel de tarea y confirmación al cerrar`.

### Task 8: CI en los tres sistemas

**Files:**
- Create: `.github/workflows/ci.yml`, `acerca/TERCEROS.md` (generado)

**Interfaces:**
- Produces: artefactos `panel-admin-windows-x64` (`.exe`), `panel-admin-macos-universal` (`.app` comprimido, firmado ad-hoc con `codesign -s -`), `panel-admin-linux-x64`.

- [ ] **Step 1:** Workflow con disparo en `push` y `pull_request`, y tres trabajos: `windows-latest` (MSVC), `macos-latest` (compila `aarch64-apple-darwin` y `x86_64-apple-darwin` y une con `lipo`), `ubuntu-22.04` (instala las dependencias de la Tarea 4, paso 3). Cada uno: `cargo test --workspace`, `cargo build --release -p panel`, subir artefacto. En Linux además `cargo deny check licenses`, `cargo clippy --workspace -- -D warnings` y la autoprueba con `xvfb-run`.
- [ ] **Step 2:** Generar `acerca/TERCEROS.md` con `cargo-about` (plantilla con nombre, versión y texto de licencia de cada dependencia, más la de wxWidgets) y un paso de CI que falle si está desactualizado. «Ayuda → Acerca de» muestra su ruta.
- [ ] **Step 3:** Push y comprobar.

Run: `gh api repos/agustinm411/unatend/actions/runs?per_page=1`
Expected: la ejecución del último commit termina con `conclusion: success` en los tres trabajos. Si un sistema falla al compilar wxdragon, se corrige aquí; no se desactiva el trabajo.

- [ ] **Step 4:** Commit: `CI: compilación, pruebas y licencias en Windows, macOS y Linux`.

### Task 9: Guía de prueba para el dueño

**Files:**
- Create: `docs/pruebas/hito-1-accesibilidad.md`
- Modify: `README.md`

- [ ] **Step 1:** Escribir la guía: cómo descargar el ejecutable de cada sistema desde la ejecución de CI, cómo abrirlo (en macOS, clic derecho → Abrir la primera vez), y una lista de comprobación que se repite para NVDA, JAWS, VoiceOver y Orca:

  1. Al abrir se anuncia el título de la ventana y el foco está en «Secciones».
  2. Las flechas recorren las secciones y se anuncia cada nombre; el título cambia.
  3. F6 pasa al panel y vuelve.
  4. La barra de menús se abre con Alt (o Ctrl+F2 en macOS) y lee cada acción con su atajo.
  5. Tabla: se anuncia «20 elementos»; cada fila se lee con sus columnas; los encabezados se leen; la selección múltiple se anuncia; con 50.000 entradas responde igual.
  6. Supr abre la confirmación, se lee entera, el foco está en Cancelar, Escape la cierra y el foco vuelve a la fila.
  7. Formulario: cada control se anuncia con su etiqueta y su tipo; las teclas de acceso funcionan; las pestañas se cambian con Ctrl+Tab; «Validar» con el nombre vacío anuncia «Falta el nombre» y deja el foco en el campo.
  8. Tarea: se anuncia el inicio, el avance cada pocos segundos sin saturar, y el final; la salida se puede leer línea por línea; Cancelar funciona; la tarea rápida no cuelga el lector.
  9. Cerrar con una tarea corriendo pide confirmación.
  10. Vista: con tema claro y oscuro todo se lee; con la letra del sistema al 150 % nada se corta.

  Para cada punto: funciona / funciona con molestias (describir) / no funciona.
- [ ] **Step 2:** README: qué es el proyecto, cómo compilar en cada sistema, enlace a la guía.
- [ ] **Step 3:** Commit y push: `Guía de prueba de accesibilidad del hito 1`.

## Cierre del hito

El hito termina cuando la CI está en verde en los tres sistemas y el dueño devuelve la lista de comprobación. Con su resultado se decide: seguir con el plan del hito 2 (`remoto`: conexión, comandos, sudo, credenciales; pantallas de conexión y elevación), cambiar algún control, o volver al diseño.
