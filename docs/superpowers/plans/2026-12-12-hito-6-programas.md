# Hito 6: Programas — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** La sección «Administrador de programas»: lista de paquetes (instalados y del repositorio) con búsqueda y filtro, detalles, e instalar, desinstalar y purgar con simulación previa, aviso de paquetes críticos y salida en vivo.

**Architecture:** `nucleo::paquetes` porta `paquetes.py` (detección del gestor, comandos y lectura de apt, dnf, yum y pacman). `nucleo::programas` porta `logica/programas.py` (filtro, textos, confirmación, lectura de la simulación). `remoto::operaciones::programas` ejecuta por `Remoto`: cargar la lista, detalle, simular y operar en vivo. `panel::seccion_programas` guarda la lista en memoria, muestra las coincidencias de a 200 y corre la carga y las operaciones como tareas del grupo `paquetes` en el `PanelTarea`.

**Tech Stack:** Rust 2024, wxdragon 0.9.25. Sin dependencias nuevas.

**Spec:** `docs/superpowers/specs/2026-12-12-panel-escritorio-rust-design.md` (§ secciones, «Programas»). Original: `referencia/original/paquetes.py`, `logica/programas.py`, `web/rutas/programas.py`, `web/static/js/programas.js`, `web/static/index.html` (sección programas).

## Global Constraints

- Licencias permitidas: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0. `cargo deny check licenses sources` debe pasar. Ninguna dependencia nueva.
- Todo corre en el servidor por `Remoto`; nada se ejecuta localmente. Los nombres de paquete van citados con `nucleo::shell::citar`.
- La interfaz manda un nombre y una acción, nunca un comando: el comando lo arma `nucleo`.
- Los comandos y textos del original se copian tal cual, salvo lo que diga un `Ruling`.
- Tiempos (segundos): detección 30, listas 300, detalle 60, operación 1800.
- Se desarrolla y se prueba solo en Linux. No ejecutar `cargo fmt` sobre archivos existentes. Clippy limpio.
- Accesibilidad: cada control con rótulo; teclas de acceso sin repetir (reservadas: a, x, s, c, y, o, l, n); cada cambio de estado se anuncia; el foco nunca queda en un control deshabilitado. No se anuncia cada línea de salida.
- En esta máquina de pruebas solo se instalan o quitan paquetes pequeños e inocuos (p. ej. `hello`); nunca uno crítico.

## Review Focus

1. Nombre de paquete hostil devuelto por el servidor (empieza con `-`, o lleva espacios, comillas o `;`): nunca llega a un comando sin citar; los que empiezan con `-` o llevan espacios o caracteres de control no entran en la lista.
2. El repositorio no se puede leer (sin red o sin caché): se muestran los instalados con el aviso «No se pudo leer el repositorio: …»; se pueden desinstalar.
3. La simulación falla o no informa ningún paquete: no se ejecuta nada y se muestra lo que respondió el gestor.
4. Desinstalar arrastra un paquete crítico que no es el elegido (p. ej. quitar una biblioteca se lleva `openssh-server`, o `libc6:i386`): la confirmación lleva el aviso «ATENCIÓN» con los críticos.
5. Se pierde la conexión o falla el gestor a mitad de una operación: se informa, la lista se descarta y se vuelve a leer al reconectar o enseguida; los botones no quedan bloqueados.

---

### Task 1: nucleo — gestores de paquetes

**Files:** Create `crates/nucleo/src/paquetes.rs`, `crates/nucleo/src/paquetes/tests.rs`; Modify `crates/nucleo/src/lib.rs`.

**Interfaces — Produces:**
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado { Instalado, Disponible, SoloConfig }
impl Estado { pub fn texto(self) -> &'static str }   // «Instalado», «Disponible», «Solo configuración»
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paquete { pub nombre: String, pub version: String, pub estado: Estado, pub origen: String }
impl Paquete { pub fn celdas(&self) -> [String; 4] }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gestor { Apt, Dnf, Yum, Pacman }
impl Gestor {
    pub fn etiqueta(self) -> &'static str;          // «apt (Debian y derivados)», …
    pub fn etiqueta_origen(self) -> &'static str;   // «Arquitectura» (apt) o «Repositorio»
    pub fn soporta_purga(self) -> bool;             // false en Dnf y Yum
    pub fn aviso_purga(self) -> &'static str;
    pub fn cmds_instalados(self) -> Vec<String>;
    pub fn cmds_disponibles(self) -> Vec<String>;
    pub fn leer_instalados(self, salida: &str) -> Vec<Paquete>;
    pub fn leer_disponibles(self, salida: &str) -> Vec<Paquete>;
    pub fn cmd_detalle(self, nombre: &str) -> String;
    pub fn leer_detalle(self, salida: &str) -> Vec<(String, String)>;   // sin los campos de ruido
    pub fn cmd_instalar(self, nombre: &str) -> String;
    pub fn cmd_desinstalar(self, nombre: &str, purgar: bool) -> String;
    pub fn cmd_simular(self, nombre: &str, purgar: bool) -> Option<String>;   // None en Dnf y Yum
    pub fn leer_simulacion(self, salida: &str) -> Vec<String>;
}
pub const CMD_DETECCION: &str;
pub fn detectar(salida: &str) -> Option<Gestor>;
pub fn es_critico(nombre: &str) -> bool;
pub fn nombre_valido(nombre: &str) -> bool;   // no vacío, no empieza con '-', sin espacios ni caracteres de control
pub fn combinar(instalados: Vec<Paquete>, disponibles: Vec<Paquete>) -> Vec<Paquete>;
pub fn leer_campos(salida: &str) -> Vec<(String, String)>;
```
Tablas (`FAMILIAS`, `CRITICOS`, `PREFIJOS_CRITICOS`, campos de ruido, formatos) y comandos: copia exacta de `paquetes.py`. `leer_instalados`/`leer_disponibles`/`leer_simulacion` descartan los nombres que no pasan `nombre_valido` (Review Focus 1). `combinar` ordena por nombre en minúsculas; lo instalado manda y hereda el origen del repositorio si no trae.

- [ ] Tests (RED), uno por comportamiento:
  - `detectar`: `ID=ubuntu` + `apt-get` → Apt; `ID=rocky` con `dnf` → Dnf; `ID=centos` con solo `yum` → Yum; `ID=desconocida`, `ID_LIKE="arch"` + `pacman` → Pacman; ID desconocido y solo `pacman` en binarios → Pacman; `ID=debian` sin `apt-get` pero con `dnf` → Dnf; nada → None; valores con comillas.
  - `es_critico`: `openssh-server`, `libc6:i386`, `linux-image-6.1.0-amd64`, `kernel-core` sí; `hello`, `libcurl4` no.
  - `nombre_valido`: `hello`, `libc6:i386`, `g++` sí; ``, `-rf`, `a b`, `a\tb` no.
  - Apt: `cmds_instalados()[0]` = `LC_ALL=C dpkg-query -W -f='${db:Status-Abbrev}\t${binary:Package}\t${Version}\t${Architecture}\n'`; `leer_instalados("ii \thello\t2.10\tamd64\nrc \tviejo\t1.0\tamd64\niU \tmedio\t1\tamd64\ncorta\n")` → hello Instalado 2.10 amd64; viejo SoloConfig versión vacía; `leer_disponibles("a\n\n-x\nb\n")` → a, b; `cmd_detalle("hello")` = `LC_ALL=C apt-cache show --no-all-versions hello 2>/dev/null || LC_ALL=C dpkg-query -s hello`; `cmd_instalar("g++")` = `DEBIAN_FRONTEND=noninteractive LC_ALL=C apt-get install -y -q g++`; `cmd_desinstalar("x", true)` usa `purge`; `cmd_simular("x", false)` = `Some("LC_ALL=C apt-get -s remove x")`; `leer_simulacion("Reading…\nRemv hello [2.10]\nPurg otro\nInst no\n")` → hello, otro. Un nombre con comilla sale citado (`'a'\''b'`).
  - Dnf: `cmds_disponibles()` tres alternativas con `--cacheonly` primero; `leer_disponibles` de línea con tabuladores y de `bash.x86_64  5.1-2  baseos` (y descarta `Available Packages`); `leer_instalados("bash\t5.1-2\tx86_64\n")`; `cmd_simular` → None; `soporta_purga` false; `cmd_desinstalar(.., true)` = `LC_ALL=C dnf remove -y x`. Yum: binario `yum`, dos alternativas `list available`.
  - Pacman: `leer_instalados("bash 5.2-1\n")`; `leer_disponibles("core bash 5.2-1 [installed]\nextra hello 2.12-1\n")` → Instalado/Disponible con origen; `cmd_desinstalar("x", true)` = `LC_ALL=C pacman -Rns --noconfirm x`; `cmd_simular("x", false)` = `LC_ALL=C pacman -R --print --print-format '%n' x`.
  - `combinar`: instalado sin origen hereda el del repositorio; una entrada por nombre; orden sin distinguir mayúsculas.
  - `leer_campos`: continuación sangrada se une con espacio; ` .` de apt abre párrafo; continuación de dnf `             : texto`; línea sin campo se pega al anterior. `Gestor::Apt.leer_detalle` quita `MD5sum` y `Filename`.
- [ ] Ver fallar; implementar; `cargo test -p nucleo paquetes` verde.
- [ ] Commit `Programas: gestores de paquetes`.

### Task 2: nucleo — lógica de la lista y de las operaciones

**Files:** Create `crates/nucleo/src/programas.rs`, `crates/nucleo/src/programas/tests.rs`; Modify `crates/nucleo/src/lib.rs`.

**Interfaces — Consumes:** Task 1. **Produces:**
```rust
pub const SIN_GESTOR: &str;      // texto del original
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo { Todos, Instalados, Disponibles }
impl Modo { pub const TODOS: [Modo; 3]; pub fn texto(self) -> &'static str }   // «Todos», «Instalados», «Disponibles»
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accion { Instalar, Desinstalar, Purgar }
impl Accion { pub fn titulo(self) -> &'static str }   // «Instalar», «Desinstalar», «Purgar configuración»
pub fn resumen_listado(paquetes: &[Paquete], aviso: &str) -> String;   // «N paquetes en total, M instalados.» + aviso
pub fn filtrar<'a>(paquetes: &'a [Paquete], texto: &str, modo: Modo) -> Vec<&'a Paquete>;
pub fn resumen_visibles(cantidad: usize) -> String;   // «1 paquete encontrado» / «N paquetes encontrados»
pub fn leyenda(cantidad: usize, mostrados: usize) -> String;   // resumen + «. Se muestran los primeros M.» si M < N
pub fn texto_detalle(gestor: Gestor, resultado: &ResultadoComando) -> String;
pub fn posible(accion: Accion, estado: Estado) -> bool;
pub fn no_aplica(accion: Accion, nombre: &str) -> String;   // ««x» ya está instalado.» / ««x» no está instalado.»
pub fn mensaje_confirmacion(nombre: &str, purgar: bool, afectados: Option<&[String]>) -> String;
pub const CONFIRMA_INSTALAR: fn(&str) -> String;   // «¿Confirma la instalación de «x»?\n\nSe instalarán también las dependencias que haga falta.»
pub enum Simulacion { Seguir(Vec<String>), Bloqueada { estado: String, encabezado: String } }
pub fn interpretar_simulacion(gestor: Gestor, nombre: &str, resultado: &ResultadoComando) -> Simulacion;
pub fn titulo_operacion(accion: Accion, nombre: &str) -> String;       // «Instalación de x» / «Desinstalar - x» / «Purgar configuración - x»
pub fn descripcion_operacion(accion: Accion, nombre: &str) -> String;  // «Instalando «x». Esto puede tardar varios minutos...» / «Desinstalar «x»...»
pub fn encabezado_operacion(resultado: &ResultadoComando) -> String;
pub fn estado_operacion(titulo: &str, ok: bool) -> String;
pub fn texto_resultado(resultado: &ResultadoComando) -> String;
```
(`CONFIRMA_INSTALAR` es una función normal `confirma_instalar(nombre)`.) Textos: copia de `logica/programas.py` y `programas.js`.

- [ ] Tests (RED): filtro por texto sin distinguir mayúsculas y por modo (SoloConfig cuenta como instalado); `resumen_listado` con y sin aviso; `leyenda(1,1)`, `leyenda(950,200)`; `posible` para las 9 combinaciones (Instalar solo Disponible; Desinstalar solo Instalado; Purgar Instalado y SoloConfig); `mensaje_confirmacion("hello", false, None)` exacto; con afectados `["hello","openssh-server","libc6:i386"]` contiene «afecta a 3 paquetes:» y «ATENCIÓN: entre ellos hay paquetes del sistema (openssh-server, libc6:i386)» (Review Focus 4); crítico el propio paquete sin afectados; más de 5 críticos se cortan en 5; `interpretar_simulacion` con resultado fallido → Bloqueada «No se pudo comprobar la operación sobre «x»»; con salida sin `Remv` → Bloqueada «El gestor no informó ningún cambio para «x»» (Review Focus 3); con `Remv` → Seguir; `texto_detalle` sin salida usa el mensaje del resultado o «El servidor no devolvió información sobre este paquete.»; `texto_resultado` une stdout y stderr, o «El gestor terminó sin devolver ningún mensaje.»; `encabezado_operacion` con código.
- [ ] Ver fallar; implementar; `cargo test -p nucleo programas` verde.
- [ ] Commit `Programas: lógica de la lista y de las operaciones`.

### Task 3: remoto — operaciones de programas

**Files:** Create `crates/remoto/src/operaciones/programas.rs`, `crates/remoto/src/operaciones/programas/tests.rs`; Modify `crates/remoto/src/operaciones/mod.rs`.

**Interfaces — Consumes:** Tasks 1–2; `Remoto`, `ErrorOperacion`, `doble::{Doble, bien, mal}`. **Produces:**
```rust
#[derive(Debug, Clone)]
pub struct Lista { pub gestor: Gestor, pub paquetes: Vec<Paquete>, pub aviso: String }
impl Lista { pub fn buscar(&self, nombre: &str) -> Option<&Paquete>; pub fn resumen(&self) -> String }
pub fn cargar(r: &dyn Remoto, decir: &mut dyn FnMut(&str)) -> Result<Lista, ErrorOperacion>;
pub fn detalle(r: &dyn Remoto, gestor: Gestor, nombre: &str) -> Result<String, ErrorOperacion>;
pub enum Previa { Confirmar { mensaje: String, afectados: Option<Vec<String>> },
                  Bloqueada { estado: String, encabezado: String, texto: String } }
pub fn simular(r: &dyn Remoto, lista: &Lista, nombre: &str, purgar: bool) -> Result<Previa, ErrorOperacion>;
pub struct Fin { pub ok: bool, pub estado: String, pub encabezado: String }
pub fn operar(r: &dyn Remoto, lista: &Lista, accion: Accion, nombre: &str, al_llegar: &mut dyn FnMut(&str)) -> Result<Fin, ErrorOperacion>;
```
- `cargar`: dice «Identificando el gestor de paquetes del servidor...»; sin gestor → `ErrorOperacion::fallo(SIN_GESTOR)`; dice «Gestor: {etiqueta}. Leyendo la lista de paquetes instalados y del repositorio...»; instalados con la primera alternativa que salga bien y con salida (si ninguna: error con el mensaje de la última); disponibles igual, pero su fallo no remoto queda en `aviso` = «  No se pudo leer el repositorio: {motivo}» (Review Focus 2); un `ErrorRemoto` (conexión) se propaga siempre; dice el resumen.
- `simular` y `operar` comprueban primero: paquete en la lista (si no, `Validacion` «No se encontró el paquete «x» en la lista. Actualícela.»), purga soportada (si no, `Validacion(aviso_purga)`), `posible` (si no, `Validacion(no_aplica)`); luego `exigir_root`. `simular` sin comando de simulación → `Confirmar { afectados: None }` sin ejecutar nada. `operar` corre con `correr_en_vivo` como root; `al_llegar` recibe primero la descripción.
- Nada se ejecuta como root salvo `cmd_simular` y el comando de la operación.

- [ ] Tests (RED) con `Doble`: `cargar` apt completa (combina, resumen, tres mensajes); sin gestor; repositorio falla → lista de instalados + aviso; dnf: la primera alternativa vacía pasa a la segunda; `detalle` devuelve «Campo: valor» por línea; `simular` de un paquete que no está → Validacion y ningún comando; purgar con dnf → Validacion(aviso); desinstalar un Disponible → Validacion; apt con `Remv hello` → Confirmar con afectados, comando como root; simulación vacía → Bloqueada con el texto del gestor; sin root (`sin_root`) → `FaltaPermiso` y nada ejecutado; `operar` instalar: comando exacto como root, líneas reenviadas, `Fin.ok`; `operar` que falla (código 100) → `Fin { ok: false, encabezado «La operación falló (código 100)…» }`; instalar un Instalado → Validacion.
- [ ] Ver fallar; implementar; `cargo test -p remoto --lib programas` verde.
- [ ] Commit `Programas: operaciones remotas`.

### Task 4: panel — sección «Administrador de programas»

**Files:** Create `crates/panel/src/seccion_programas.rs`, `crates/panel/src/seccion_programas/tests.rs`; Modify `crates/panel/src/main.rs`, `crates/panel/src/ventana.rs` (registrar después de usuarios).

**Interfaces — Consumes:** Tasks 1–3; `PanelTarea`, `Contexto`, `Sesion`, `dialogos`, `hilo::Vigencia`, patrón de `seccion_discos` (`lanzar`, `seguir`, `revisar_tarea`, `al_terminar`).

Diseño:
- `NOMBRE = "Administrador de programas"`, `GRUPO = "paquetes"`, `TRAMO = 200`, `RETARDO = 400` ms.
- De arriba abajo: texto «Gestor: {etiqueta}. {resumen}» (vacío sin lista); «&Buscar:» + cuadro de texto; «&Mostrar:» + `Choice` (Todos, Instalados, Disponibles); botones «&Instalar», «&Desinstalar», «&Purgar configuración», «Act&ualizar lista»; rótulo de la tabla (la leyenda: «Paque&tes: {leyenda}») + `ListCtrl` de una sola selección con columnas Nombre, Versión, Estado, Origen; botón «Mostrar más paqu&etes» (oculto si no hay más); «Info&rmación del paquete:» + cuadro de solo lectura; `PanelTarea`.
- La lista completa vive en la sección (`Rc<Lista>`); el filtro es en memoria y se aplica al escribir. El anuncio de la leyenda y la consulta de detalles esperan `RETARDO` desde el último cambio (un `Timer` cada uno); Enter en «Buscar» anuncia enseguida y no hace nada más.
- Elegir una fila: habilita las acciones según `posible`, pone «Cargando…» y pide el detalle tras el retardo; solo vale la última respuesta (`Vigencia`). El error del detalle se escribe en el cuadro, sin diálogo.
- «Mostrar más»: agrega `TRAMO` filas, enfoca la primera nueva y anuncia «Se agregaron N paquetes. {leyenda}».
- Cargar la lista (al mostrar la sección sin lista, «Actualizar lista», F5, y tras cada operación) es una tarea no cancelable «Cargando la lista de paquetes»; al terminar bien: guarda la lista, redibuja conservando el paquete elegido si sigue, anuncia la leyenda; si falla: diálogo de error.
- Instalar: confirmación con `confirma_instalar`; `operar_como_root` no hace falta: se pide elevación con `sesion.operar_como_root(|c| exigir_root…)` como en discos (`lanzar`), y la tarea corre `operaciones::programas::operar`.
- Desinstalar/Purgar: si el gestor no soporta purga → `dialogos::mensaje(aviso_purga)`. Anuncia «Comprobando qué implica la operación sobre «x»…»; `simular` como root; `Bloqueada` → anuncia el estado y `texto_largo`; `Confirmar` sin afectados → `confirmar`; con afectados → `confirmar_texto(mensaje, afectados unidos por líneas)`; rechazo → anuncia «Operación cancelada».
- Fin de una operación (aunque se esté en otra sección, como en discos): anuncia el estado, `texto_largo(título, encabezado, salida)`, descarta la lista y la vuelve a cargar. Tarea fallida: «{título}: falló.» y diálogo (conexión perdida por `mostrar_error`); la lista se descarta igual (Review Focus 5).
- Mientras hay una tarea del grupo: los cuatro botones deshabilitados; si el foco estaba en uno, pasa a la tabla. Al volver a la sección con una tarea corriendo, se retoma.
- Cambio de sesión (desconexión o entrar/salir de un contenedor): se olvida la lista y se vacían tabla y detalles; si la sección está a la vista y hay conexión, se vuelve a cargar.
- Acciones del menú: Actualizar lista (F5), Instalar, Desinstalar, Purgar configuración. Supr en la tabla = Desinstalar.
- Funciones puras para probar: `ROTULOS`, `texto_gestor(lista)`, `rotulo_tabla(leyenda)`, `disponibles(estado: Option<Estado>, ocupado: bool) -> [bool; 4]` (instalar, desinstalar, purgar, actualizar), `tramo(total, mostrados) -> usize`.

- [ ] Tests (RED): `ROTULOS` sin teclas repetidas entre sí, con `ventana::ROTULOS_PROGRAMA` ni con `panel_tarea::ROTULOS` (usar `ventana::teclas_repetidas`); `disponibles(None, false)` = `[false,false,false,true]`; `Some(Disponible)` → instalar; `Some(Instalado)` → desinstalar y purgar; `Some(SoloConfig)` → solo purgar; ocupado → todo false; `tramo(950, 0)` = 200, `tramo(950, 800)` = 150, `tramo(10, 10)` = 0; `texto_gestor`; `rotulo_tabla`.
- [ ] Ver fallar; implementar la sección; paso de autoprueba (sin conexión: tabla vacía, acciones sobre paquete deshabilitadas, «Mostrar más» oculto).
- [ ] `cargo test --workspace`, clippy sin avisos, autoprueba en los dos modos → «autoprueba ok».
- [ ] Prueba manual con Xvfb y el sshd local (apt): la lista carga; buscar `hello`; filtro Disponibles; detalles; instalar `hello` (elevación, salida en vivo, diálogo final, lista releída con `hello` Instalado); desinstalar (simulación con lista de afectados); purgar; cancelar la confirmación; «Mostrar más».
- [ ] Commit `Programas: sección del panel`.

### Task 5: guía de pruebas y cierre

**Files:** Create `docs/pruebas/hito-6-programas.md`; Modify `README.md` («Hito 6 de 10», enlace a la guía).

- [ ] Guía: qué probar a mano con lector de pantalla (búsqueda, filtro, tabla, detalles, instalar, desinstalar con simulación, purga en dnf, paquete crítico, salida en vivo, cambio de sección durante una operación).
- [ ] `cargo deny check licenses sources` → ok; `bash empaquetar/terceros.sh` sin cambios en `acerca/TERCEROS.md`.
- [ ] `cargo test --workspace` verde. Commit `Hito 6: guía de pruebas`.
