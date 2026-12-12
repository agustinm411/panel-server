# Hito 4: Archivos y editor — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** El administrador de archivos del servidor (navegar, subir, descargar, copiar, cortar, pegar, eliminar, permisos, propietario, tamaño de carpetas), el editor de texto y el selector de archivos remoto.

**Architecture:** `nucleo` arma comandos, valida y redacta (port de `logica/archivos`, `logica/permisos`, `edicion`). `remoto` añade SFTP detrás de un trait (`Sftp`: el de verdad con `russh-sftp`, y uno hecho con comandos para contenedores y para leer como root), las transferencias (`transferencia`) y las operaciones (`operaciones::archivos`, `operaciones::editor`). `panel` añade la sección «Archivos» (tabla `ListCtrl` virtual con selección múltiple, como la del prototipo ya probado), el editor como segunda vista de la sección y el diálogo selector.

**Tech Stack:** Rust 2024, wxdragon 0.9.25, russh 0.66, `russh-sftp` 4 (Apache-2.0, ya aprobada en el diseño).

**Spec:** `docs/superpowers/specs/2026-12-12-panel-escritorio-rust-design.md`. Original: `referencia/original/logica/{archivos,permisos,listado}.py`, `edicion.py`, `transferencia.py`, `sftp_contenedor.py`, `web/rutas/archivos.py`, `web/static/js/{archivos,editor,selector,privilegios,rutas}.js`, `tests/test_transferencia.py`.

## Global Constraints

- Licencias permitidas: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0. `cargo deny check licenses sources` debe pasar. Única dependencia nueva: `russh-sftp`.
- Todo corre en el servidor remoto por `Remoto`/`Conexion`; nada se ejecuta localmente. Lo único local: leer los archivos que se suben y escribir los que se bajan, en las carpetas que el usuario eligió con el diálogo del sistema.
- Contraseñas solo en memoria; nunca en disco ni en registros.
- Todas las rutas van citadas (`nucleo::shell::citar`) y después de `--`. Los textos y comandos del original se copian tal cual.
- Las transferencias usan la identidad del usuario conectado; como root solo se lee (descarga) y se guarda desde el editor, igual que el original.
- Editor: hasta 2 MiB (`2 * 1024 * 1024`), solo UTF-8 sin NUL; se conservan BOM y CRLF.
- Tiempos: comprobación de permisos 25 s (corta) y 120 s (larga), más 30 s de margen; sin datos en una transferencia, 120 s.
- No ejecutar `cargo fmt` sobre archivos existentes. Clippy limpio, también `--target x86_64-pc-windows-gnu` para `nucleo` y `remoto`.
- Accesibilidad: cada control con rótulo y tecla de acceso sin repetir; cada cambio de estado se anuncia; el foco nunca queda en un control deshabilitado.

## Review Focus

1. Nombres con espacios, comillas, saltos de línea o guion inicial: ninguna orden los interpreta (citados y tras `--`).
2. Descarga de un nombre que el disco local no admite (`a:b` en Windows) o peligroso (`..`): se omite con su motivo; nunca se escribe fuera de la carpeta elegida.
3. Descarga sobre algo que ya existe en la carpeta local: se pregunta antes de reemplazar.
4. Guardar un archivo que cambió o se borró en el servidor: se pregunta; CRLF y BOM vuelven como estaban; como root conserva dueño y permisos (`cat >`).
5. Conexión perdida o cancelación a mitad de una transferencia: la tarea termina, se dice que pudo quedar contenido a medias y la lista se vuelve a leer.

---

### Task 1: nucleo — rutas, comandos de archivos, permisos y texto del editor

**Files:** Create `crates/nucleo/src/rutas.rs`, `crates/nucleo/src/permisos.rs`, `crates/nucleo/src/edicion.rs`; Modify `crates/nucleo/src/archivos.rs`, `crates/nucleo/src/lib.rs`.

**Interfaces — Produces:**
- `rutas::unir(carpeta, nombre) -> String`, `rutas::padre(ruta) -> String` («/» si es la raíz), `rutas::nombre(ruta) -> &str` (basename sin barras finales).
- `archivos::{cmd_pegar(&[String], destino, cortar), error_pegar(cortar), aviso_pegado(n, cortar, destino), cmd_eliminar(&[String]), modo_valido(&str) -> bool, cmd_permisos(modo, recursivo, &[String]), especificacion_propietario(usuario, grupo) -> Option<String>, cmd_propietario(especificacion, recursivo, &[String]), cmd_nombres(base), leer_nombres(stdout) -> Vec<String>` (ordenados)`, mensaje_fallo(&ResultadoComando, Option<&str>) -> String, validar_rutas(&[String]) -> Result<(), String>, partes_relativas(&str) -> Result<Vec<String>, String>, texto_modo(u32) -> String` («0644  (rw-r--r--)»)`, cmd_es_carpeta(destino)` (el `if [ -d … ]` de `exigir_carpeta`)`}`.
- `permisos::{Tipo` (Leer, LeerArbol, EscribirEn, Escribir, QuitarArbol, Mover, Hacia, Propio, PropioArbol; `Tipo::clave() -> &str`)`, LIMITE_LARGA = 120, LIMITE_CORTA = 25, MAXIMO = 10, SCRIPT` (idéntico al original)`, comando(&[(Tipo, String)], limite) -> String, Resultado { problemas: Vec<(String, String)>, agotado }, Resultado::ok(), Resultado::texto(), leer(salida) -> Resultado, para_pegar, para_eliminar, para_cambiar_modo, para_descargar, para_subir, para_guardar, para_comprimir, para_descomprimir, destino_de}`.
- `edicion::{MAXIMO_EDITABLE: u64, Firma { fecha: u64, tamano: u64 }, Texto { texto, crlf, bom }, leer(&[u8]) -> Result<Texto, String>` (mensajes «El archivo no es de texto…» y «El archivo no está en UTF-8…» del original)`, armar(texto, crlf, bom) -> Vec<u8>, conflicto(abierta: Option<Firma>, actual: Option<Firma>) -> Option<&'static str>` («fue eliminado» / «fue modificado»)`, pregunta_conflicto(ruta, suceso), pregunta_root(ruta), CMD_TEMPORAL, cmd_volcar(temporal, remoto), GRANDE` («El archivo es demasiado grande para editarlo aquí. Descárguelo.»)`}`.

- [ ] Tests primero (RED): comandos exactos (`cp -a -- 'a b' /dst`, `mv -- …`, `rm -rf -- …`, `chmod -R 0755 -- …`, `chown usuario:grupo -- …`, `:grupo`), `modo_valido` (3–4 cifras octales), `partes_relativas` rechaza `..`, vacío y NUL y acepta `a\\b/c`, `texto_modo(0o644)`, `permisos::comando` empieza por `sh -c '` y termina con ` sh 10 25 leer_arbol /a escribir_en /dst`, `leer` sin repetidos y con `agotado`, `texto()` con «- y N más» y la nota de agotado, `para_pegar` cortar/copiar, `edicion::leer` (BOM, CRLF, NUL, no UTF-8), `armar` ida y vuelta, `conflicto`.
- [ ] Implementar; `cargo test -p nucleo --lib` verde; clippy.
- [ ] Commit `Hito 4: lógica de archivos, permisos y edición`.

### Task 2: remoto — SFTP

**Files:** Create `crates/remoto/src/sftp.rs`, `crates/remoto/src/sftp/real.rs`, `crates/remoto/src/sftp/comandos.rs`; Modify `crates/remoto/Cargo.toml`, `crates/remoto/src/lib.rs`, `crates/remoto/src/conexion.rs`, `crates/remoto/src/operaciones/{mod,doble}.rs`, `crates/remoto/tests/servidor/mod.rs`, `deny.toml`/`about.toml` si hiciera falta.

**Interfaces — Produces:**
```rust
pub struct Atributos { pub modo: u32, pub tamano: u64, pub fecha: u64, pub nombre: String }
impl Atributos { pub fn es_carpeta(&self) -> bool; pub fn es_enlace(&self) -> bool }
pub enum ErrorSftp { SinPermiso(String), NoExiste(String), Cancelada, ConexionPerdida, Otro(String) }
pub trait Sftp {
    fn stat(&self, ruta: &str) -> Result<Atributos, ErrorSftp>;            // sigue enlaces
    fn normalizar(&self, ruta: &str) -> Result<String, ErrorSftp>;
    fn listar(&self, ruta: &str) -> Result<Vec<Atributos>, ErrorSftp>;     // enlaces como enlaces
    fn crear_carpeta(&self, ruta: &str) -> Result<(), ErrorSftp>;
    fn quitar(&self, ruta: &str) -> Result<(), ErrorSftp>;
    fn subir(&self, origen: &mut dyn Read, remoto: &str, cancelacion: Option<&Cancelacion>, al_avanzar: &mut dyn FnMut(u64)) -> Result<(), ErrorSftp>;
    fn bajar(&self, remoto: &str, destino: &mut dyn Write, cancelacion: Option<&Cancelacion>, al_avanzar: &mut dyn FnMut(u64)) -> Result<(), ErrorSftp>;
}
pub struct PorComandos<'a> { pub fn nuevo(r: &'a dyn Remoto, como_root: bool) }   // port de SftpContenedor
impl Conexion { pub fn abrir_sftp(&self) -> Result<Box<dyn Sftp + '_>, ErrorSftp> }  // real; PorComandos dentro de un contenedor
```
- `Remoto` gana `es_root() -> bool` y `correr_binario(comando, como_root, entrada: Option<&mut dyn Read>, salida: Option<&mut dyn Write>, cancelacion, al_avanzar)`; el `Doble` los imita (`.con_datos(comienzo, bytes)` para lo que devuelve, y guarda lo recibido en `Pedido::recibido`).
- `PorComandos`: `stat -L -c '%f %s %Y' -- R`, `readlink -f -- R`, `cd -- R && {LISTAR}`, `mkdir -- R`, `rm -f -- R`, `cat > R`, `cat -- R`; errores por el texto («permission denied» → SinPermiso; «no such file»/«can't stat» → NoExiste). Tiempo 120 s.
- Real: canal `sftp` de russh + `russh_sftp::client::SftpSession`; bloques de 32 KiB; cada espera con límite de 120 s; canal cerrado o sesión inactiva → `ConexionPerdida`; `cancelacion` se mira entre bloques.

- [ ] Tests RED: `PorComandos` con el doble (comandos exactos, lectura de `81a4 1024 1700000000`, listado con NUL, errores); e2e (`crates/remoto/tests/sftp.rs`, unix) contra el servidor de prueba, que atiende el subsistema `sftp` lanzando `sftp-server` (`/usr/lib/openssh/sftp-server`, `/usr/libexec/sftp-server`, `/usr/libexec/openssh/sftp-server`; si no hay ninguno la prueba avisa y termina): subir y bajar 200 KiB idénticos con avance, stat, listar con enlace, crear carpeta, quitar, `NoExiste`, `SinPermiso` (archivo 000), cancelación.
- [ ] Implementar; `cargo test -p remoto` verde; `cargo deny check licenses sources` si está instalado (si no, revisar a mano las licencias del árbol nuevo con `cargo tree` y `cargo metadata`).
- [ ] Commit `Hito 4: SFTP`.

### Task 3: remoto — transferencias

**Files:** Create `crates/remoto/src/transferencia.rs`, `crates/remoto/src/transferencia/tests.rs` (port de `tests/test_transferencia.py` con un `Sftp` en memoria).

**Interfaces — Produces:**
```rust
pub struct Progreso<'a> { pub fn nuevo(total: u64, informar: &'a mut dyn FnMut(u64, u64, &str)), empezar(nombre), avisar(parcial), terminar(tamano) }
pub fn crear_carpeta(sftp, remoto) -> Result<(), ErrorSftp>      // no falla si ya es carpeta; «R existe y no es una carpeta»
pub fn asegurar_carpeta(sftp, destino, partes: &[String], creadas: &mut HashSet<String>) -> Result<String, ErrorSftp>
pub struct PlanSubida { pub archivos: Vec<(PathBuf, Vec<String>, u64)>, pub carpetas: Vec<Vec<String>>, pub omitidos: Vec<String>, pub total: u64 }
pub fn plan_de_archivos(&[PathBuf]) -> PlanSubida                // archivos sueltos
pub fn plan_de_carpeta(&Path) -> PlanSubida                      // recorre; carpetas vacías incluidas; ilegibles a `omitidos`; no sigue enlaces a carpetas en bucle
pub fn subir(sftp, plan: &PlanSubida, destino, cancelacion, progreso) -> Result<Vec<String>, ErrorSftp>   // devuelve omitidos (archivo local que dejó de leerse)
pub fn medir(sftp, rutas) -> u64                                 // suma de tamaños para el avance; 0 si no se puede
pub fn nombre_local_seguro(nombre) -> Result<(), String>         // «.», «..», vacío, con separador o NUL; en Windows además <>:"|?* y reservados
pub fn descargar(sftp, rutas, carpeta_local: &Path, cancelacion, progreso) -> Result<Vec<String>, ErrorSftp>  // omitidos «ruta: motivo»
```
`descargar` sigue los enlaces como el original, omite los rotos («el enlace no lleva a nada») y los bucles («el enlace forma un bucle»), y los nombres que el disco local no admite («el nombre no sirve en este equipo»).

- [ ] Tests RED (los del original más: nombre inseguro omitido, carpeta vacía subida, cancelación a mitad, archivo local ilegible omitido).
- [ ] Implementar; suite verde; clippy.
- [ ] Commit `Hito 4: transferencias`.

### Task 4: remoto — operaciones de archivos y del editor

**Files:** Create `crates/remoto/src/operaciones/archivos.rs` (+ `archivos/tests.rs`), `crates/remoto/src/operaciones/editor.rs` (+ tests); Modify `operaciones/mod.rs`.

**Interfaces — Produces:**
- `ErrorOperacion` gana `FaltaPermiso { mensaje: String, pregunta: String }`, `Conflicto(String)` y `From<ErrorSftp>` vía `error_sftp(r, error, titulo)` (conexión inactiva → `Remoto(ConexionPerdida)`; `SinPermiso` → `Fallo` «{titulo}: no tiene permiso. Las transferencias usan la identidad del usuario conectado, sin privilegios de root.»; otro → `Fallo` «{titulo}: {detalle}»; `Cancelada` → `Remoto(Cancelada)` si existe, o variante propia).
- `archivos::{Listado { ruta, entradas, aviso, como_root }, listar(r, ruta, como_root), tamano(r, ruta, como_root) -> Tamano, nombres(r) -> (Vec<String>, Vec<String>), pegar(r, origenes, destino, cortar, como_root) -> String, eliminar(r, rutas, como_root) -> String, permisos(r, rutas, modo, recursivo, como_root) -> String, propietario(r, rutas, usuario, grupo, recursivo) -> String, comprobar_subida(r, destino, nombres), Transferida { mensaje, omitidos }, subir(r, sftp, plan, destino, exito, cancelacion, informar) -> Transferida, comprobar_descarga(r, rutas) -> Result<bool, ErrorOperacion>` (true = hay que leer como root; `FaltaPermiso` si no se es root)`, descargar(r, sftp, rutas, carpeta, cancelacion, informar) -> Transferida}`. Mensajes y preguntas, los del original (`falta_permiso` «¿Desea reintentarlo con privilegios de root?» tras fallar el comando; «¿Desea hacerlo con privilegios de root?» en la comprobación previa; «¿Desea descargarlo con privilegios de root?»).
- `editor::{Abierto { ruta, nombre, texto, firma: Option<Firma>, crlf, bom }, abrir(r, sftp, ruta), Guardar { ruta, texto, firma, crlf, bom, forzar, como_root }, guardar(r, sftp, &Guardar) -> Result<(String, Option<Firma>), ErrorOperacion>}`: comprueba permisos (`FaltaPermiso` con `pregunta_root`), conflicto (`Conflicto`), sube directo o por temporal + `cat` como root (el temporal se quita siempre), y devuelve «Se guardó 'N' en el servidor.» con la firma nueva.
- La descarga como root usa `PorComandos::nuevo(r, true)` con el mismo `transferencia::descargar` (decisión del plan: sin `tar`; más lento con miles de archivos pequeños).

- [ ] Tests RED con `Doble` y el `Sftp` en memoria: listar (ruta real, aviso, sin salto → Fallo), reintento (`FaltaPermiso` solo si no era root), pegar/eliminar/permisos/propietario (comandos, mensajes, modo inválido, sin propietario ni grupo), `comprobar_subida` (no es carpeta, ya no existe, sin permiso), `abrir` (carpeta, grande, binario, no UTF-8, CRLF/BOM), `guardar` (conflicto, forzar, sin permiso → pregunta, como root: mktemp, subir, `cat`, quitar temporal también si falla).
- [ ] Implementar; suite verde; clippy (también windows-gnu).
- [ ] Commit `Hito 4: operaciones de archivos y editor`.

### Task 5: panel — sección «Archivos»

**Files:** Create `crates/panel/src/seccion_archivos.rs`, `crates/panel/src/dialogos_archivos.rs`; Modify `main.rs`, `ventana.rs` (cuarta sección del programa, después de «Información del sistema»… orden: Conexión, Archivos, Información del sistema, Administración de discos), `sesion.rs`.

**Diseño:**
- Arriba: «&Ruta:» + campo + «&Ir». Tabla `ListCtrl` virtual, selección múltiple, columnas Nombre, Tipo, Tamaño, Permisos, Propietario, Grupo, Modificado. Primera fila «..» («Carpeta contenedora») salvo en «/». Carpeta vacía: texto bajo la tabla «La carpeta está vacía.». Debajo, texto de estado (cantidad, avisos).
- Botones (y menú «Acciones»): Subir nivel (Retroceso), Subir archivos… (Ctrl+U), Subir carpeta… (Ctrl+Mayús+U), Descargar… (Ctrl+D), Copiar (Ctrl+C), Cortar (Ctrl+X), Pegar (Ctrl+V), Eliminar (Supr), Permisos…, Propietario…, Actualizar (F5). Retroceso, Supr y Ctrl+C/X/V son teclas locales de la tabla (en el campo de ruta editan texto). Intro o doble clic abre: carpeta → entra; archivo → editor (Task 7; hasta entonces, mensaje). «Comprimir» llega con el hito 7.
- `Sesion::con_permiso(trabajo: Fn(&Conexion, bool) -> Result<T, ErrorOperacion>, al_volver: FnOnce(Option<Result<T, ErrorOperacion>>))`: corre con `como_root = es_root`; ante `FaltaPermiso` pregunta (título «Permiso denegado», mensaje + pregunta) y repite como root con `operar_como_root`; `None` si no se quiso o no se pudo elevar.
- Tamaño de carpetas: tras listar, hasta 4 mediciones a la vez; la celda dice «Calculando…» y luego el tamaño (con el motivo entre paréntesis si lo hay); un listado nuevo descarta las pendientes (`Vigencia`).
- Al listar: anuncia «N elemento(s) en RUTA» + «  Avisos: …»; si cambió la carpeta, selección y foco en la primera fila; si no, conserva lo seleccionado que siga existiendo.
- Copiar/Cortar: recuerda rutas; anuncia «N elementos copiados. Abra la carpeta de destino y elija Pegar.». Pegar: tras cortar, olvida el portapapeles. Eliminar: confirma con `mensaje_supresion`. Permisos: diálogo con 12 casillas (especiales, propietario, grupo, otros), texto «0644  (rw-r--r--)» que se actualiza, «Aplicar a todo el contenido» (solo si hay carpetas). Propietario: dos campos con lista desplegable de sugerencias (`ComboBox`), validación «Indique un propietario, un grupo, o ambos», siempre como root.
- Tras cada operación (bien o mal) se vuelve a listar sin mover el foco, y se anuncia el mensaje.
- Funciones puras con test: `fila_de(entrada, tamano)`, `texto_listado(n, ruta, aviso)`, `habilitado(boton, situacion)`, `seleccion_tras_listar`, `bits ↔ modo`.
- Autoprueba sin conexión: rótulos sin teclas repetidas, botones deshabilitados sin conexión, diálogo de permisos calcula el texto.

- [ ] Tests RED → implementar → `cargo test -p panel`, autoprueba ×2 modos, prueba a mano contra sshd local (listar, entrar, copiar/pegar, eliminar, permisos, propietario con sudo, reintento como root en `/root`).
- [ ] Commit `Hito 4: sección Archivos`.

### Task 6: panel — subir y descargar

**Files:** Modify `seccion_archivos.rs`, `dialogos.rs` (`elegir_archivos` múltiple, `elegir_carpeta`), `panel_tarea.rs` si hace falta.

- Subir archivos: diálogo del sistema (múltiple) → `comprobar_subida` → tarea «Subir a RUTA» (grupo `archivos`, cancelable) con avance en bytes en el `PanelTarea` → al terminar, lista de nuevo, anuncia «N elementos subidos a RUTA» (o «Carpeta 'X' subida a RUTA (N archivos)»), y si hubo omitidos los muestra («Estos archivos no se subieron:»). Cancelada: «Transferencia cancelada. Puede haber quedado contenido a medio copiar.». Carpeta vacía: «La carpeta elegida está vacía: no hay nada que subir.» solo si no tiene ni subcarpetas.
- Descargar: elegir carpeta local → si algún nombre de primer nivel ya existe allí, preguntar «Ya existe … en CARPETA. ¿Desea reemplazarlo?» → `comprobar_descarga` (con `con_permiso`) → tarea «Descargar a CARPETA» → anuncia «N elementos descargados a CARPETA»; omitidos: «Se omitieron estos elementos:».
- El avance se anuncia de a cuartos (25 %, 50 %, 75 %).
- [ ] Tests RED (textos, cuartos, existentes) → implementar → prueba a mano (subir carpeta con subcarpeta vacía, descargar carpeta con enlace roto, cancelar, descarga como root de `/root/…` si sudo).
- [ ] Commit `Hito 4: subir y descargar`.

### Task 7: panel — editor

**Files:** Create `crates/panel/src/editor.rs`; Modify `seccion_archivos.rs`, `ventana.rs`.

- La sección tiene dos vistas: la lista y el editor. Editor: «Ruta: …», rótulo «&Contenido de N:», cuadro de texto multilínea (fuente de ancho fijo, sin ajuste de línea), «&Guardar» (Ctrl+S) y «&Cerrar» (Escape no cierra). Al abrir: «Abriendo el archivo…», luego foco al principio del texto y «Se abrió 'N'. Control+S guarda en el servidor.». Errores de binario, codificación o tamaño: aviso y vuelta a la lista.
- Guardar: bucle del original (conflicto → confirmar «Conflicto al guardar»; falta permiso → confirmar «Permiso denegado» salvo sesión ya elevada, y desde entonces como root sin preguntar; anuncios «Guardando…», «No se guardó…», el mensaje del servidor).
- Salir con cambios (Cerrar, cambiar de sección, desconectar, cerrar la ventana): «'N' tiene cambios sin guardar.\n\nSi sale, esos cambios se pierden. ¿Desea salir igual?» (título «Cambios sin guardar»). `SeccionCreada` gana `puede_salir: Option<Rc<dyn Fn() -> bool>>`, que la ventana consulta en esos cuatro casos.
- [ ] Tests RED (hay_cambios, textos; autoprueba: abrir vista editor con texto de ejemplo, modificar, `puede_salir` pregunta) → implementar → prueba a mano (editar, guardar, conflicto con `touch`, archivo de root).
- [ ] Commit `Hito 4: editor`.

### Task 8: panel — selector remoto y «Examinar…» en Montar

**Files:** Create `crates/panel/src/selector.rs`; Modify `dialogos_discos.rs`, `seccion_discos.rs`.

- `selector::{Modo { Elegir, Guardar, Elementos, Carpeta }, Elegido { Ruta(String), Rutas(Vec<String>) }, abrir(contexto, modo, titulo, ruta, nombre) -> Option<Elegido>}`; diálogo modal con ruta + «Ir», tabla (Nombre, Tipo, Tamaño, Modificado; selección múltiple solo en `Elementos`), campo «Nombre del archivo»/«Archivo elegido» (oculto en `Elementos` y `Carpeta`), ayuda del original, error en línea anunciado. El listado corre en segundo plano con el diálogo abierto (reintento como root igual que la sección).
- `ruta_elegida(modo, ruta, entradas, nombre, marcadas) -> Result<Elegido, String>` pura, con los mensajes del original.
- Montar: botón «E&xaminar…» junto a la carpeta, abre el selector en modo `Carpeta`.
- [ ] Tests RED (`ruta_elegida` en los cuatro modos) → implementar → autoprueba y prueba a mano.
- [ ] Commit `Hito 4: selector de archivos del servidor`.

### Task 9: guía de pruebas, README y CI

- [ ] `docs/pruebas/hito-4-archivos.md` (qué probar con lector de pantalla y en una máquina de prueba), README «Hito 4 de 10», quitar de la guía del hito 3 la nota de «Examinar…».
- [ ] `cargo test --workspace`, clippy, autoprueba; push; CI verde en los tres sistemas.
- [ ] Commit `Hito 4: guía de pruebas`.
