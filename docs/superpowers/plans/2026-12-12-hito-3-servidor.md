# Hito 3: Servidor (información del sistema y discos) — Plan de implementación

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Que el programa muestre la información del sistema del servidor y administre sus discos (reconocer cambios, ampliar, montar con fstab, desmontar, formatear con confirmación reforzada), igual que el original y de forma accesible.

**Architecture:** `nucleo` gana `servidor` y `discos`: comandos, lectura de salidas y planes, puros y con los tests del original portados. `remoto` gana el rasgo `Remoto` (lo mínimo de `Conexion` que usan las operaciones, para poder probarlas con un doble) y `operaciones::{servidor, discos}`, que portan `web/rutas/servidor.py` y `web/rutas/discos.py`. `panel` gana dos secciones, «Información del sistema» y «Administración de discos», que usan `Sesion::en_fondo`, `Sesion::como_root`, `Tareas` y `PanelTarea`.

**Tech Stack:** Rust 1.97, sin dependencias nuevas (los parseos se escriben a mano: no se agrega `regex`).

**Spec:** `docs/superpowers/specs/2026-12-12-panel-escritorio-rust-design.md` (apartado 5 «Servidor», 6 y 7).

Tercero de diez planes. El original que se porta: `logica/servidor.py`, `logica/discos.py`, `web/rutas/servidor.py`, `web/rutas/discos.py`, `web/static/js/servidor.js`, `web/static/js/discos.js`, los diálogos `dialogo-montar`, `dialogo-desmontar` y `dialogo-formatear` de `index.html`, y `tests/test_servidor.py` y `tests/test_discos.py`.

## Global Constraints

- Licencias: sin dependencias nuevas. `cargo deny check licenses` sigue pasando.
- Todo comando corre en el servidor, por `Conexion::correr` y variantes; nunca en la máquina local.
- Los comandos armados y los textos al usuario son los del original, byte a byte (constantes `COMANDO`, `RECONOCER`, `ESCRIBIR_FSTAB`, mensajes de `motivo_*`, `plan_*`, `validar_*` y de las rutas).
- Antes de montar, desmontar, ampliar o formatear se vuelve a leer el estado de los discos; lo que la interfaz tenga solo indica qué dispositivo se eligió. Al formatear, además, tiene que coincidir con lo que la interfaz mostró (`comprobar_visto`) y la confirmación escrita tiene que ser el nombre del dispositivo.
- Tiempos: lectura 30 s, reconocer 60 s, ampliar y formatear 3600 s.
- Accesibilidad (hitos 1 y 2): solo controles nativos; rótulo (`StaticText`) creado justo antes de su control; toda acción en el menú «Acciones»; teclas de acceso sin repetir (`ROTULOS` + autoprueba); cambios de estado por `Anunciador`; diálogos por `dialogos::*`; nada depende solo de la sangría o el color; trabajo de red siempre en fondo.
- Márgenes y separaciones solo desde `panel::estilo`.
- No se corre `cargo fmt` sobre archivos existentes.

## Review Focus

1. `lsblk` ausente, viejo o que falla (busybox, contenedor mínimo): la lista dice «No se pudo leer la lista de discos (lsblk).» con el detalle, y no una tabla vacía. → Tareas 2 y 4.
2. El disco cambió entre la lista y la confirmación del formateo (otro disco tomó el nombre, se formateó por otro lado): no se toca. → Tareas 3 y 4.
3. Nombres, etiquetas y puntos de montaje con espacios o caracteres raros (`\x20` de `lsblk -P`, `\040` de fstab, UTF-8): se leen bien y nunca llegan sin comillas a un comando. → Tareas 2 y 3.
4. `/etc/fstab` sin salto de línea final, con comentarios o con líneas de otros discos: agregar y quitar no tocan lo demás. → Tarea 3.
5. La conexión se cae o la sesión entra a un contenedor con la sección abierta: se avisa, las acciones se deshabilitan y nada queda colgado. → Tareas 5 y 6.

## Estructura de archivos

```
crates/nucleo/src/marcadores.rs          partes(): salida separada por «==MARCA==»
crates/nucleo/src/servidor.rs            comando, lectura y textos de la información del sistema
crates/nucleo/src/discos/mod.rs          constantes, Fila, Lectura, leer(), motivos, diferencias
crates/nucleo/src/discos/lectura.rs      lsblk, particiones, df, herramientas
crates/nucleo/src/discos/fstab.rs        entradas, en_fstab, línea, agregar, quitar, ESCRIBIR_FSTAB
crates/nucleo/src/discos/planes.rs       ampliar, guion, montar, desmontar, formatear
crates/remoto/src/operaciones/mod.rs     rasgo Remoto, ErrorOperacion, doble de prueba
crates/remoto/src/operaciones/servidor.rs  info()
crates/remoto/src/operaciones/discos.rs  listar, reconocer, montar, desmontar, ampliar, formatear
crates/panel/src/seccion_info.rs         sección «Información del sistema»
crates/panel/src/seccion_discos.rs       sección «Administración de discos»
crates/panel/src/dialogos_discos.rs      diálogos Montar, Desmontar y Formatear
docs/pruebas/hito-3-servidor.md          guía de prueba para el dueño
```

---

### Task 1: `nucleo::marcadores` y `nucleo::servidor`

**Files:**
- Create: `crates/nucleo/src/marcadores.rs`, `crates/nucleo/src/servidor.rs`
- Modify: `crates/nucleo/src/lib.rs`, `crates/nucleo/src/listado.rs`

**Interfaces:**
- Produces:
  - `marcadores::partes(salida: &str) -> HashMap<String, String>` (como `discos.partes`: sin recortar, líneas unidas con `\n`).
  - `listado::tamano_bytes(bytes: u64) -> String` (lo mismo que `tamano_legible` para un número).
  - `servidor::{COMANDO, TIEMPO, NO_DISPONIBLE}`, `servidor::aviso_contenedor(nombre: &str) -> String`.
  - `servidor::Info { sistema, actividad, procesador, ram, swap, disco }` con los campos del original (`Option` donde el original pone `None`), `servidor::interpretar(salida: &str) -> Info`.
  - `servidor::Bloque { titulo: &'static str, datos: Vec<(&'static str, String)> }`, `servidor::secciones(info: &Info) -> Vec<Bloque>`.
  - `servidor::duracion(segundos: Option<u64>) -> String`.
  - `servidor::texto(bloques: &[Bloque]) -> String`: cada bloque como `TÍTULO\n` + una línea `Etiqueta: valor` por dato, bloques separados por una línea en blanco (lo que muestra la sección).

- [ ] **Step 1:** Tests que fallan: portar los 5 tests de `tests/test_servidor.py` con sus mismas entradas y valores, más: `duracion` (0 s → `0 minutos`; 90061 s → `1 día, 1 hora y 1 minuto`; `None` → `No disponible`), swap con total 0 → `Sin memoria swap configurada`, `partes` con texto antes del primer marcador y con `====` (no es marcador), y `texto` de dos bloques.
- [ ] **Step 2:** `cargo test -p nucleo servidor marcadores` → FALLA (no existen).
- [ ] **Step 3:** Implementar. `{:.0}` de Rust redondea al par como Python en los porcentajes; `tamano_legible(&str)` pasa a llamar a `tamano_bytes` cuando el texto es un entero.
- [ ] **Step 4:** `cargo test -p nucleo` → pasa. Clippy limpio.
- [ ] **Step 5:** Commit: `nucleo: información del sistema`.

### Task 2: `nucleo::discos`: lectura, filas y motivos

**Files:**
- Create: `crates/nucleo/src/discos/mod.rs`, `crates/nucleo/src/discos/lectura.rs`, `crates/nucleo/src/discos/fstab.rs`
- Modify: `crates/nucleo/src/lib.rs`

**Interfaces:**
- Consumes: `marcadores::partes`, `listado::tamano_bytes`, `shell::citar`.
- Produces:
  - Constantes del original con el mismo valor: `TIEMPO`, `TIEMPO_RECONOCER`, `TIEMPO_AMPLIAR`, `COMANDO`, `RECONOCER`, `HERRAMIENTAS`, `fstab::ESCRIBIR_FSTAB`.
  - `aviso_contenedor(nombre: &str) -> String`.
  - `Fila { id, nombre, ruta, tipo, padre, nivel: usize, tamano: u64, tamano_texto, fs, punto, etiqueta, uuid, solo_lectura: bool, particion: Option<u64>, uso: String, libre: u64, libre_texto, hijos: usize, en_fstab: bool, acciones: Acciones }` (los textos son `String`).
  - `Acciones { ampliar, montar, desmontar, formatear: Option<String> }` (el motivo por el que no se puede) y `Accion { Ampliar, Montar, Desmontar, Formatear }` con `Acciones::motivo(&self, Accion) -> Option<&str>`.
  - `Lectura { filas: Vec<Fila>, fstab: String, herramientas: BTreeSet<String>, lsblk_falla: bool, lsblk: String }`, `leer(salida: &str) -> Lectura`.
  - `buscar<'a>(lectura: &'a Lectura, id: &str) -> Result<&'a Fila, String>`, `exigir(fila: &Fila, accion: Accion) -> Result<(), String>`.
  - `diferencias(antes: &[Fila], despues: &[Fila]) -> Vec<String>`.
  - `es_del_sistema(punto: &str) -> bool`.
  - `fstab::{entradas(texto) -> Vec<(String, String)>, origenes(fila) -> BTreeSet<String>, en_fstab(texto, fila) -> bool, linea(uuid, punto, fs, solo_lectura) -> String, agregar(texto, linea) -> String, quitar(texto, fila, punto) -> (String, Vec<String>)}`.
  - Para la tabla: `nombre_tipo(tipo: &str) -> &str` (los `TIPOS` de `discos.js`; lo desconocido queda igual) y `Fila::celdas(&self) -> [String; 8]` en el orden Dispositivo, Tipo, Tamaño, Sistema de archivos, Montado en, Uso, Libre detrás, Etiqueta; lo vacío es `—`; el punto lleva ` (al arrancar)` si `en_fstab`; el dispositivo de una fila con padre es `RUTA, de /dev/PADRE` (lo que el original da solo al lector, aquí a la vista: nada depende de la sangría).
  - `detalle(fila: Option<&Fila>) -> String`: el texto de `actualizarDisponibilidad` (`Elija un disco o una partición de la tabla.`, `RUTA.` o `RUTA. No se puede VERBO: MOTIVO …`).

- [ ] **Step 1:** Tests que fallan: portar de `tests/test_discos.py` todos los tests de lectura, filas, motivos, fstab (leer, agregar, quitar) y diferencias, con sus mismas entradas. Añadir los del Review Focus 1, 3 y 4: salida sin `==LSBLK==` o con un error de lsblk → `lsblk_falla`; valor con `\x20` y con UTF-8 escapado byte a byte; punto de fstab con `\040`; fstab sin salto final al agregar; quitar deja comentarios y líneas ajenas idénticas. Y `celdas` y `detalle`.
- [ ] **Step 2:** `cargo test -p nucleo discos` → FALLA.
- [ ] **Step 3:** Implementar. `PAR` se lee a mano: clave de mayúsculas y `:`, `="`, valor hasta la comilla sin escapar (`\"` y `\\` cuentan como escapados y quedan tal cual, como en la expresión regular). `decodificar` trabaja en bytes y termina con `String::from_utf8_lossy`. `normpath` de POSIX se escribe a mano (colapsa `//`, quita `.` y resuelve `..`).
- [ ] **Step 4:** `cargo test -p nucleo` → pasa. Clippy limpio.
- [ ] **Step 5:** Commit: `nucleo: lectura de discos, filas y fstab`.

### Task 3: `nucleo::discos::planes`

**Files:**
- Create: `crates/nucleo/src/discos/planes.rs`
- Modify: `crates/nucleo/src/discos/mod.rs`

**Interfaces:**
- Consumes: Tarea 2.
- Produces:
  - `Paso { descripcion: String, comando: String, tambien: Vec<i32> }`.
  - `faltantes(necesarias: &[&str], herramientas: &BTreeSet<String>) -> Option<String>`.
  - `plan_ampliar(fila, herramientas) -> Result<(Vec<Paso>, Vec<String>), String>`.
  - `guion(pasos: &[Paso]) -> String`.
  - `validar_punto(texto: &str) -> Result<String, String>`, `comprobar_punto(punto: &str) -> String`.
  - `PlanMontar { comandos: Vec<String>, avisos: Vec<String>, linea: Option<String> }`, `plan_montar(fila, punto, solo_lectura, al_arrancar, lectura, estado: &str) -> Result<PlanMontar, String>`.
  - `comando_desmontar(fila) -> Result<String, String>`, `comando_ocupado(punto) -> String`, `ocupado(resultado: &ResultadoComando) -> bool`.
  - `FORMATOS: [(fs, programa, opciones, opción de etiqueta, largo); 4]`, `largo_etiqueta(fs) -> Option<usize>`, `validar_etiqueta(fs, texto) -> Result<String, String>`.
  - `Visto { fs: String, uuid: String, tamano: u64 }`, `Visto::de(fila)`, `comprobar_visto(fila, visto) -> Result<(), String>`.
  - `PlanFormatear { pasos: Vec<Paso>, avisos: Vec<String>, fstab: Option<String>, quitadas: Vec<String> }`, `plan_formatear(fila, fs, etiqueta, confirmacion, visto, lectura) -> Result<PlanFormatear, String>`.
  - Para los diálogos: `punto_sugerido(fila) -> String` (`/mnt/ETIQUETA` si la etiqueta es `[A-Za-z0-9._-]+`, si no `/mnt/NOMBRE`), `etiqueta_sugerida(fila) -> String` (la etiqueta si es `[A-Za-z0-9._-]{1,16}`), `nota_etiqueta(fs) -> String` (`Hasta N letras sin acentos, números y . _ -` + `, en mayúsculas.` en vfat o `.`).

- [ ] **Step 1:** Tests que fallan: portar el resto de `tests/test_discos.py` (ampliar, guion, validar punto, montar, desmontar, ocupado, etiqueta, visto, formatear). Añadir Review Focus 2 (`comprobar_visto` con fs, uuid o tamaño distinto → `RUTA cambió desde que se leyó la lista. Actualice la lista y vuelva a elegirlo.`; confirmación con otro nombre) y 3 (punto y etiqueta con espacios, comillas o `..` rechazados; ruta con caracteres raros citada en cada comando).
- [ ] **Step 2:** `cargo test -p nucleo discos::planes` → FALLA.
- [ ] **Step 3:** Implementar. Las comillas son las de `shell::citar` (equivale a `shlex.quote`).
- [ ] **Step 4:** `cargo test -p nucleo` → pasa. Clippy limpio.
- [ ] **Step 5:** Commit: `nucleo: planes de ampliar, montar, desmontar y formatear`.

### Task 4: `remoto::operaciones`

**Files:**
- Create: `crates/remoto/src/operaciones/mod.rs`, `crates/remoto/src/operaciones/servidor.rs`, `crates/remoto/src/operaciones/discos.rs`
- Modify: `crates/remoto/src/lib.rs`, `crates/remoto/src/conexion.rs` (solo `impl Remoto for Conexion` y, si hace falta, `nombre_contenedor()`)

**Interfaces:**
- Consumes: `Conexion` (hito 2), `nucleo::{servidor, discos}`.
- Produces:
  - `trait Remoto` con: `correr(&self, comando: &str, como_root: bool, entrada: Option<&str>, tiempo: u64) -> Result<ResultadoComando, ErrorRemoto>`; `correr_en_vivo(&self, comando: &str, como_root: bool, tiempo: u64, al_llegar: &mut dyn FnMut(&str)) -> Result<ResultadoComando, ErrorRemoto>`; `exigir_root(&self) -> Result<(), ErrorRemoto>`; `nombre_contenedor(&self) -> Option<String>`. `impl Remoto for Conexion`.
  - `ErrorOperacion { Remoto(ErrorRemoto), Validacion(String), EnContenedor(String), Fallo { mensaje: String, salida: String }, Ocupado(String) }` con `Display` y `From<ErrorRemoto>`.
  - `operaciones::servidor::Informe { aviso: Option<String>, bloques: Vec<Bloque> }`, `info(r: &dyn Remoto) -> Result<Informe, ErrorOperacion>` (salida vacía → `El servidor no devolvió información del sistema.` + mensaje).
  - `operaciones::discos`:
    - `Lista { aviso: Option<String>, filas: Vec<Fila> }`, `listar(r) -> Result<Lista, ErrorOperacion>` (dentro de un contenedor: aviso y sin filas).
    - `Hecho { mensaje: String, salida: String, filas: Vec<Fila> }`.
    - `reconocer(r) -> Result<Hecho, ErrorOperacion>`.
    - `VistaPrevia { titulo: String, comandos: Vec<String>, avisos: Vec<String> }`.
    - `DatosMontar { dispositivo: String, punto: String, solo_lectura: bool, al_arrancar: bool }`, `vista_previa_montar(r, &DatosMontar)`, `montar(r, &DatosMontar) -> Result<Hecho, ErrorOperacion>`.
    - `desmontar(r, dispositivo: &str, quitar_fstab: bool) -> Result<Hecho, ErrorOperacion>`.
    - `vista_previa_ampliar(r, dispositivo)`, `Trabajo { titulo: String, .. }`, `preparar_ampliar(r, dispositivo) -> Result<Trabajo, ErrorOperacion>` (lee, valida y exige root), `Trabajo::correr(self, r, al_llegar: &mut dyn FnMut(&str)) -> Result<Final, ErrorRemoto>`, `Final { ok: bool, estado: String, encabezado: String }`.
    - `DatosFormatear { dispositivo, fs, etiqueta, confirmacion: String, visto: Visto }`, `vista_previa_formatear(r, &DatosFormatear)`, `preparar_formatear(r, &DatosFormatear) -> Result<Trabajo, ErrorOperacion>`; su `correr` quita primero de fstab y, si eso falla, no formatea.
  - Textos, orden de pasos y mensajes: los de `web/rutas/discos.py`, byte a byte. El «ocupado» del grupo de tareas lo comprueba la interfaz con `Tareas::exigir_libre("discos")`.

- [ ] **Step 1:** Tests que fallan, con un doble de `Remoto` (`#[cfg(test)]`: lista de respuestas por comando en orden, registra lo pedido con `como_root` y entrada): `info` vacía y con contenedor; `listar` con lsblk roto (Review Focus 1) y en contenedor; `reconocer` con y sin cambios; `montar` feliz, con fstab que falla (`Pero no se pudo agregar a /etc/fstab…`), con `mount` que falla (`Fallo` con la salida acumulada) y con punto inválido (`Validacion`); `desmontar` ocupado (mensaje con procesos), con y sin línea en fstab; `preparar_formatear` con disco cambiado (Review Focus 2) y `Trabajo::correr` que no formatea si falla el fstab; todo lo que cambia algo se pide con `como_root = true` y la lectura sin root; sin root disponible → `Remoto(NecesitaRoot)` antes de ejecutar nada que cambie.
- [ ] **Step 2:** `cargo test -p remoto operaciones` → FALLA.
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** `cargo test -p remoto` → pasa (incluye las 32 de extremo a extremo). Clippy limpio; `cargo clippy -p remoto --target x86_64-pc-windows-gnu --all-targets` limpio.
- [ ] **Step 5:** Commit: `remoto: operaciones de servidor y discos`.

### Task 5: sección «Información del sistema»

**Files:**
- Create: `crates/panel/src/seccion_info.rs`
- Modify: `crates/panel/src/ventana.rs` (lista de secciones; autoprueba), `crates/panel/src/main.rs`

**Interfaces:**
- Consumes: `Sesion::en_fondo`, `Sesion::mostrar_error`, `Sesion::al_cambiar`, `operaciones::servidor::info`, `nucleo::servidor::texto`, `hilo::Vigencia`.
- Produces: `seccion_info::{NOMBRE = "Información del sistema", ROTULOS, crear}`. En `ventana`: las secciones del programa pasan a ser Conexión, Información del sistema y (Tarea 6) Administración de discos; la autoprueba del programa crea las secciones sin conexión, las recorre como hace con las del prototipo (teclas de acceso, título, foco), corre sus `pruebas` y las destruye.

Comportamiento (de `servidor.js`):
- Un cuadro de texto de solo lectura y varias líneas, rótulo `&Información del sistema:`, con el texto de `nucleo::servidor::texto`; si hay aviso de contenedor va primero, seguido de una línea en blanco. Botón `Act&ualizar` (acción «Actualizar», F5).
- Al mostrarse la sección y al pulsar Actualizar: anuncia `Obteniendo la información del sistema…`, deshabilita el botón, pide en fondo; al volver, habilita, pone el texto (sin mover el foco) y anuncia `Información del sistema actualizada.`. Solo vale la respuesta del último pedido (`Vigencia`). Error: `Sesion::mostrar_error` con título `No se pudo obtener la información del sistema`.
- Al cambiar la sesión (entrar o salir de un contenedor) lo mostrado se vuelve a pedir si la sección está a la vista; si no, se pide al mostrarla.

- [ ] **Step 1:** Tests y autoprueba que fallan: unitario de `texto_mostrado(aviso, bloques)`; paso de autoprueba de la sección: sin conexión, Actualizar deja el botón habilitado otra vez, no deja el cuadro con datos viejos y el error que se anota es el de «sin sesión» con el título de arriba.
- [ ] **Step 2:** `cargo test -p panel` y `--autoprueba` → FALLAN.
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** `cargo test --workspace`, clippy, `--autoprueba` y `--prototipo --autoprueba` tres veces → limpios.
- [ ] **Step 5:** Commit: `panel: sección Información del sistema`.

### Task 6: sección «Administración de discos»

**Files:**
- Create: `crates/panel/src/seccion_discos.rs`, `crates/panel/src/dialogos_discos.rs`
- Modify: `crates/panel/src/ventana.rs`, `crates/panel/src/main.rs`, `crates/panel/src/dialogos.rs` (`confirmar_texto`)

**Interfaces:**
- Consumes: Tareas 2 a 5; `Sesion::como_root`, `Contexto::tareas`, `PanelTarea`, `dialogos`.
- Produces: `seccion_discos::{NOMBRE = "Administración de discos", ROTULOS, crear}`; `dialogos::confirmar_texto(padre, titulo, encabezado, texto, etiqueta_si) -> bool` (como `texto_largo` con botones `etiqueta_si` y `Cancelar`; por omisión Cancelar; automatizable como `confirmar`); `dialogos_discos::{pedir_montar(padre, fila) -> Option<DatosMontar>, pedir_desmontar(padre, fila) -> Option<bool>, pedir_formatear(padre, fila) -> Option<DatosFormatear>}`.

Comportamiento (de `discos.js` e `index.html`):
- Arriba, el aviso de contenedor si lo hay. Botones `Act&ualizar` (F5), `&Reconocer cambios`, `Am&pliar`, `&Montar`, `&Desmontar`, `&Formatear`; todos también en «Acciones».
- Tabla (`ListCtrl` en modo reporte, selección única, rótulo `D&iscos y particiones:`) con las columnas de `Fila::celdas`. Debajo, un texto con `nucleo::discos::detalle`, que además se anuncia al cambiar de fila.
- Habilitación como `actualizarDisponibilidad`: Actualizar salvo ocupado; Reconocer si no hay operación en curso ni contenedor; las cuatro acciones además exigen fila elegida sin motivo en contra.
- Al mostrarse y al actualizar: anuncia `Leyendo los discos…`; al volver, `N discos y particiones.` o el aviso de contenedor; conserva la fila elegida si sigue estando. Error: título `No se pudo leer la lista de discos`.
- Operaciones cortas (`operar`): anuncia `TÍTULO…`, corre con `como_root`; al volver muestra en «Última operación» (rótulo `Úl&tima operación:` sobre un texto de estado, y `&Salida del servidor:` sobre un cuadro de solo lectura) el mensaje y la salida, redibuja la tabla y anuncia el mensaje. Si falla con salida, la muestra con `Falló.` y luego el error.
- Reconocer cambios: `operar("Reconocer cambios")` y después un mensaje con el resultado.
- Vista previa (`confirmarVistaPrevia`): `confirmar_texto(titulo, AVISOS + "Se ejecutará lo siguiente como root. ¿Continuar?", comandos uno por línea, "Continuar")`.
- Montar: diálogo `Montar RUTA` con el texto `RUTA: FS, TAMAÑO[, etiqueta «E»].`, campo `&Carpeta donde montar:` (valor `punto_sugerido`, nota `Si la carpeta no existe, se crea.`), casillas `&Solo lectura` y `&Montar al arrancar (agregar a /etc/fstab)` (marcada si hay UUID; deshabilitada si no), botones `Continuar` y `Cancelar`. Si la vista previa da `Validacion`, se muestra el error y el diálogo se vuelve a abrir con lo escrito. Luego vista previa y `operar("Montar RUTA")`. Sin botón «Examinar…»: el selector de carpetas remotas llega con el hito 4.
- Desmontar: confirmación `Desmontar RUTA` con `¿Desmontar RUTA de PUNTO? Los programas que lo estén usando tienen que estar cerrados.`, casilla `&Quitar también de /etc/fstab (no se volverá a montar al arrancar)` solo si `en_fstab`, botones `Desmontar` y `Cancelar` (por omisión Cancelar). Luego `operar("Desmontar RUTA")`.
- Formatear: diálogo `Formatear RUTA` con `RUTA: TAMAÑO, tiene FS|no tiene formato[, etiqueta «E»].`, el aviso `Se borrará todo lo que tiene el dispositivo. No se puede deshacer.`, lista `&Sistema de archivos:` (`ext4 (el habitual en Linux)`, `xfs`, `btrfs`, `vfat (FAT32, se lee también en Windows)`), `&Etiqueta (opcional):` con `nota_etiqueta` que cambia con el sistema, `&Para confirmar, escriba ID:` y `Continuar` deshabilitado hasta que coincida. Mismo reintento ante `Validacion`. Luego vista previa.
- Ampliar y formatear son tareas del grupo `discos` (no cancelables): `exigir_libre`, `preparar_*` en fondo con `como_root`, `Tareas::lanzar` con `Trabajo::correr` y `tarea.agregar`; `PanelTarea::seguir`; anuncia `TÍTULO: en curso. La salida del servidor se ve en el panel de la operación.`. Al terminar: anuncia el estado, muestra `texto_largo(titulo, encabezado, salida)` y vuelve a leer la lista. Si la tarea falla: `TÍTULO: falló.` y el error. Mientras corre, los botones siguen la regla de «ocupado».
- Conexión perdida o contenedor (Review Focus 5): con la sesión inactiva o dentro de un contenedor, las acciones se deshabilitan y el detalle lo dice.

- [ ] **Step 1:** Tests y autoprueba que fallan: unitarios de la habilitación (`puede(accion, fila, ocupado, en_contenedor)`), del encabezado de la vista previa, de los textos de los tres diálogos (funciones puras `texto_montar`, `texto_desmontar`, `texto_formatear`) y de `confirmacion_valida(escrito, id)`. Autoprueba: sin conexión, la tabla queda vacía, las cuatro acciones deshabilitadas, el detalle dice `Elija un disco o una partición de la tabla.`; con filas de ejemplo cargadas por la prueba (un disco con dos particiones), elegir una fila habilita lo que corresponde, anuncia el detalle y `Fila::celdas` llega a las columnas.
- [ ] **Step 2:** `cargo test -p panel` y `--autoprueba` → FALLAN.
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** `cargo test --workspace`, clippy, `--autoprueba` y `--prototipo --autoprueba` tres veces → limpios. Prueba a mano contra un `sshd` local: información del sistema, lista de discos (o su error si aquí no hay `lsblk`), y con un archivo de imagen en un dispositivo de bucle si el entorno lo permite: montar, desmontar, formatear. Lo que no se pueda probar aquí se dice en el informe.
- [ ] **Step 5:** Commit: `panel: sección Administración de discos`.

### Task 7: guía de prueba, README y CI

**Files:**
- Create: `docs/pruebas/hito-3-servidor.md`
- Modify: `README.md`

- [ ] **Step 1:** Guía para el dueño: qué hay en cada sección, teclas, y qué probar con cada lector (lectura de la información línea por línea; tabla de discos y anuncio del detalle; cada diálogo; una ampliación y un formateo sobre un disco de prueba; dentro de un contenedor cuando exista el hito 9).
- [ ] **Step 2:** README: «Hito 3 de 10» y enlace a la guía.
- [ ] **Step 3:** Commit y push: `Hito 3: guía de prueba`. Comprobar que la CI termina en verde en los tres sistemas; si un sistema falla, se corrige aquí.

## Cierre del hito

Termina con la CI en verde. La prueba con lectores de pantalla queda para el final del desarrollo, por pedido del dueño. Sigue el hito 4 (Archivos y editor), que añade el selector de carpetas remotas que aquí falta en «Montar».
