# Hito 5: Usuarios y grupos — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** La sección «Administración de usuarios y grupos»: las dos listas, y alta, modificación y baja de usuarios y de grupos, con vista previa del comando.

**Architecture:** `nucleo` porta `logica/formularios_cuentas` (formularios declarativos que arman y validan el comando) y `logica/usuarios` (lectura de passwd/group, avisos, comandos de baja). `remoto::operaciones::usuarios` lee del servidor, vuelve a leer y a validar al aplicar, y ejecuta como root; la contraseña va por la entrada de `chpasswd`. `panel` añade la sección (dos tablas y siete acciones) y el diálogo del formulario, que arma la vista previa con `nucleo`, sin ir al servidor.

**Tech Stack:** Rust 2024, wxdragon 0.9.25. Sin dependencias nuevas.

**Spec:** `docs/superpowers/specs/2026-12-12-panel-escritorio-rust-design.md` (§ secciones, «Usuarios y grupos»). Original: `referencia/original/logica/{usuarios,formularios_cuentas}.py`, `web/rutas/usuarios.py`, `web/static/js/usuarios.js`.

## Global Constraints

- Licencias permitidas: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0. `cargo deny check licenses sources` debe pasar. Ninguna dependencia nueva.
- Todo corre en el servidor por `Remoto`/`Conexion`; nada se ejecuta localmente.
- Contraseñas solo en memoria (`zeroize::Zeroizing<String>`), nunca en la línea de comandos, en disco ni en registros: van por la entrada estándar de `chpasswd`.
- La interfaz manda valores, nunca un comando: el comando lo arma `nucleo`. Al aplicar una modificación, los valores «de antes» se vuelven a leer del servidor.
- Los textos y comandos del original se copian tal cual, salvo lo que diga un `Ruling`.
- Se desarrolla y se prueba solo en Linux. No ejecutar `cargo fmt` sobre archivos existentes. Clippy limpio.
- Accesibilidad: cada control con rótulo; teclas de acceso sin repetir; cada cambio de estado se anuncia; el foco nunca queda en un control deshabilitado.

## Review Focus

1. Contraseña con salto de línea (pegada): `chpasswd` leería una segunda línea y cambiaría otra cuenta. Se rechaza con «La contraseña no puede tener saltos de línea».
2. Cuenta existente cuyo nombre no cumple la regla de nombres nuevos (`Debian-exim`, `usuario.apellido`): se puede modificar y eliminar; la regla solo vale para nombres que se crean o se cambian.
3. `getent` devuelve la misma cuenta dos veces (archivos y LDAP), líneas incompletas o entradas `+::::::`: una fila por nombre, sin filas rotas.
4. La cuenta o el grupo desapareció entre abrir el formulario y aplicar: «El usuario 'X' ya no existe», sin ejecutar nada, y la lista se vuelve a leer.
5. `useradd` sale bien pero `chpasswd` falla (o `groupadd` bien y `gpasswd` mal): se dice que la cuenta quedó creada y qué faltó; no se ofrece repetir el alta.

---

### Task 1: listado — carpetas con salto de línea en el nombre

Pendiente del hito 4: la ruta real que imprime `pwd` se cortaba en el primer salto de línea.

**Files:** Modify `crates/nucleo/src/listado.rs`, `crates/remoto/src/operaciones/archivos.rs`, `crates/remoto/src/operaciones/archivos/tests.rs`.

**Interfaces — Produces:** `listado::comando_listar` imprime `pwd && printf '\0' && …`; `listado::separar_ruta(stdout: &str) -> Option<(&str, &str)>` parte en el primer `"\n\0"` y devuelve (ruta, registros).

- [ ] Tests (RED): `separar_ruta("/a\nb\n\0f\t…")` → `("/a\nb", "f\t…")`; `separar_ruta("sin nada")` → `None`; el comando contiene `pwd && printf '\\0' && if find`; en `remoto`, `listar` de una carpeta `"/tmp/a\nb"` devuelve esa ruta entera.
- [ ] Implementar; actualizar los tests existentes que fijan la salida del doble.
- [ ] `cargo test -p nucleo -p remoto --lib` verde. Commit `Archivos: carpetas con salto de línea en el nombre`.

### Task 2: nucleo — formularios de cuentas

**Files:** Create `crates/nucleo/src/formularios_cuentas.rs`, `crates/nucleo/src/formularios_cuentas/tests.rs`; Modify `crates/nucleo/src/lib.rs`.

**Interfaces — Produces:**
```rust
pub type Valores = BTreeMap<String, String>;
pub struct Campo { pub etiqueta: &'static str, pub clave: &'static str, pub parametro: Option<&'static str> }
pub struct Bandera { pub bandera: &'static str, pub etiqueta: &'static str, pub conflicto: Option<&'static str> }
pub struct Formulario { pub titulo, pub comando, pub clave_nombre: &'static str, pub campos: &'static [Campo],
    pub banderas: &'static [Bandera], pub banderas_iniciales: &'static [&'static str],
    pub solo_lectura: &'static [&'static str], pub numericos: &'static [(&'static str, &'static str)],
    pub mensaje_requerido: &'static str, pub mensaje_invalido: &'static str }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo { UsuarioNuevo, UsuarioModificar, GrupoNuevo, GrupoModificar }
impl Tipo { pub fn formulario(self) -> &'static Formulario; pub fn de_usuario(self) -> bool; pub fn modifica(self) -> bool }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Datos { pub tipo: Tipo, pub valores: Valores, pub banderas: Vec<String>, pub primario: String,
    pub secundarios: Vec<String>, pub miembros: Vec<String> }
pub const INVALIDO_USUARIO: &str; pub const INVALIDO_GRUPO: &str; pub const CLAVE_CON_SALTO: &str;
pub fn nombre_valido(nombre: &str) -> bool;                       // ^[a-z_][a-z0-9_-]*\$?$
pub fn normalizar_banderas(f: &Formulario, marcadas: &[String]) -> Vec<&'static str>;
pub fn bloqueadas(f: &Formulario, marcadas: &[String]) -> Vec<&'static str>;  // las que tienen su incompatible marcada
pub fn limpiar(f: &Formulario, valores: &Valores) -> Valores;
pub fn partes(f: &Formulario, valores: &Valores, inicial: &Valores, marcadas: &[String], extra: &[String]) -> Vec<String>;
pub fn comando(f: &Formulario, valores: &Valores, inicial: &Valores, marcadas: &[String], extra: &[String]) -> String;
pub fn separar(texto: &str) -> Vec<String>;
pub fn partes_grupos(primario: &str, secundarios: &[String], inicial: &Valores) -> Vec<String>;
pub fn nombre_final(valores: &Valores, clave_nombre: &str) -> String;
pub fn armar(datos: &Datos, inicial: &Valores, clave: &str, repetida: &str) -> (String, Option<String>);
pub fn sin_parametros(datos: &Datos, inicial: &Valores) -> bool;  // nada que pedirle a usermod/groupmod
```
Tablas de campos, banderas, títulos y mensajes: las cuatro del original, tal cual (etiquetas sin tecla de acceso; las pone el panel). `armar` hace lo que `armar` de `web/rutas/usuarios.py` con `validar_usuario`/`validar_grupo`.

Diferencias con el original (rulings del plan):
- El nombre del campo de solo lectura (cuenta o grupo que se modifica) solo debe no estar vacío y no empezar por `-`; `nombre_valido` vale para altas y para «Nuevo nombre» (Review Focus 2).
- Tras «Las contraseñas no coinciden»: si la contraseña tiene `\n` o `\r`, `CLAVE_CON_SALTO` = «La contraseña no puede tener saltos de línea» (Review Focus 1).
- Numérico = solo dígitos ASCII.

- [ ] Tests (RED), con los valores del original:
  - `nombre_valido`: `ana`, `_x`, `a-b_1`, `maquina$` sí; ``, `Ana`, `1a`, `a b`, `a$b`, `-a`, `ñ` no.
  - `normalizar_banderas(USUARIO_NUEVO, [-M, -m])` → `[]`… (las dos se anulan: cada una quita a la otra, como el original); `[-U, -m, -r]` → `[-m, -r, -U]` (orden del formulario); `bloqueadas(USUARIO_NUEVO, [-m])` → `[-M]`.
  - alta: valores `{username: " ana ", uid: "1500", home: "/home/a b", comment: "Ana 'la' jefa"}`, banderas `[-m]`, primario `users`, secundarios `[sudo, adm]` → comando `useradd -m -u 1500 -d '/home/a b' -c 'Ana '"'"'la'"'"' jefa' -g users -G adm,sudo ana`, sin error.
  - alta sin nombre → «El nombre de usuario es obligatorio»; nombre `Ana` → `INVALIDO_USUARIO`; uid `12a` → «El UID debe ser un número entero»; claves distintas → «Las contraseñas no coinciden»; clave `a\nroot:x` → `CLAVE_CON_SALTO`; `-U` con primario → el mensaje del original.
  - modificación: inicial `{username: ana, newname: "", uid: 1500, group: users, groups: "adm,sudo", home: /home/ana, shell: /bin/bash, comment: "", expire: ""}`; sin cambios y sin clave → «No hay ningún cambio que aplicar» y `sin_parametros` verdadero; solo clave → sin error, `sin_parametros` verdadero; cambiar shell → `usermod -s /bin/zsh ana`; quitar todos los secundarios → `usermod -G '' ana`; secundarios en otro orden → sin cambio; `-a` sin cambio de grupos, `-a` sin secundarios y `-m` sin `-d` → sus tres mensajes; `newname` `Mal` → `INVALIDO_USUARIO`; `newname` `eva` → `usermod -l eva ana` y `nombre_final` = `eva`; cuenta `Debian-exim` cambiando shell → sin error, `usermod -s /bin/false Debian-exim`; cuenta `-x` → `INVALIDO_USUARIO`.
  - grupos: alta `{groupname: web, gid: 2000}` + `[-r]` → `groupadd -r -g 2000 web`; sin nombre → «El nombre del grupo es obligatorio»; gid `x` → «El GID debe ser un número entero»; `Web` → `INVALIDO_GRUPO`; modificación sin cambios → «No hay ningún cambio que aplicar»; solo miembros distintos → sin error y `sin_parametros` verdadero; `newname` → `groupmod -n nuevo web`.
  - `separar("a, b,,c ")` → `[a, b, c]`.
- [ ] Implementar. `cargo test -p nucleo --lib formularios_cuentas` verde.
- [ ] Commit `Hito 5: formularios de cuentas`.

### Task 3: nucleo — usuarios y grupos

**Files:** Create `crates/nucleo/src/usuarios.rs`, `crates/nucleo/src/usuarios/tests.rs`; Modify `crates/nucleo/src/lib.rs`.

**Interfaces — Consumes:** `formularios_cuentas::Valores`. **Produces:**
```rust
pub struct Usuario { pub nombre, pub uid, pub gid, pub comentario, pub home, pub shell: String }   // celdas() -> [String; 5]
pub struct Grupo { pub nombre: String, pub gid: String, pub miembros: Vec<String> }                // celdas() -> [String; 3]
pub const COLUMNAS_USUARIOS: [&str; 5] = ["Usuario", "UID", "GID", "Directorio", "Shell"];
pub const COLUMNAS_GRUPOS: [&str; 3] = ["Grupo", "GID", "Miembros"];
#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Clase { Usuario, Grupo }
pub fn comando_leer(base: &str) -> String;            // getent {base} 2>/dev/null || cat /etc/{base}
pub fn leer_usuarios(texto: &str) -> Vec<Usuario>;    // < 7 campos o nombre vacío o que empieza por + o -: se salta; repetidos: queda el primero
pub fn leer_grupos(texto: &str) -> Vec<Grupo>;        // < 4 campos: se salta; ídem
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cuentas { pub usuarios: Vec<Usuario>, pub grupos: Vec<Grupo> }
impl Cuentas {
    pub fn usuario(&self, nombre: &str) -> Option<&Usuario>; pub fn grupo(&self, nombre: &str) -> Option<&Grupo>;
    pub fn nombres_usuarios(&self) -> Vec<String>; pub fn nombres_grupos(&self) -> Vec<String>;
    pub fn nombre_grupo(&self, gid: &str) -> String;           // el GID tal cual si no aparece
    pub fn secundarios(&self, usuario: &str) -> Vec<String>;
    pub fn primario_de(&self, gid: &str) -> Vec<String>;
    pub fn valores_usuario(&self, nombre: &str) -> Option<Valores>;   // user_form_values
    pub fn valores_grupo(&self, nombre: &str) -> Option<Valores>;     // group_form_values
    pub fn aviso_eliminar_usuario(&self, nombre: &str, conectado: Option<&str>) -> Option<String>;
    pub fn aviso_eliminar_grupo(&self, nombre: &str) -> Option<String>;
}
pub fn no_existe(clase: Clase, nombre: &str) -> String;       // «El usuario 'X' ya no existe» / «El grupo 'X' ya no existe»
pub fn comando_eliminar_usuario(nombre: &str, borrar_home: bool) -> String;  // userdel [-r] -- nombre
pub fn comando_eliminar_grupo(nombre: &str) -> String;                       // groupdel -- nombre
pub fn comando_miembros(grupo: &str, miembros: &[String]) -> String;         // gpasswd -M a,b grupo
pub fn entrada_clave(nombre: &str, clave: &str) -> String;                   // "nombre:clave\n"
pub fn texto_cantidad(usuarios: usize, grupos: usize) -> String;             // «N usuarios y M grupos.»
pub fn mensaje_fallo(resultado: &ResultadoComando, herramienta: &str) -> String;  // mensaje o «{herramienta} devolvió el código N»
```
Los textos de los avisos, los del original. (`mensaje_fallo` ya existe en `nucleo::archivos` con `Option<&str>`: se reutiliza si la firma sirve; no se duplica.)

- [ ] Tests (RED): lectura de un passwd y un group de ejemplo (con una línea corta, una `+::::::`, una repetida y un campo GECOS con comas); `valores_usuario("ana")` con grupo primario por nombre y secundarios `adm,sudo`; `nombre_grupo("999")` = `999`; avisos: cuenta normal, UID 0 («…\n\nATENCIÓN: es una cuenta con UID 0 (root).»), la conectada, `None` si no existe; grupo con miembros y primario de alguien (texto completo del original); comandos `userdel -r -- ana`, `userdel -- ana`, `groupdel -- web`, `gpasswd -M ana,eva web`; `entrada_clave`; `texto_cantidad(3, 2)`.
- [ ] Implementar. `cargo test -p nucleo --lib` verde; clippy.
- [ ] Commit `Hito 5: lectura de usuarios y grupos`.

### Task 4: remoto — operaciones de usuarios

**Files:** Create `crates/remoto/src/operaciones/usuarios.rs`, `crates/remoto/src/operaciones/usuarios/tests.rs`; Modify `crates/remoto/src/operaciones/mod.rs` (módulo y variante `ErrorOperacion::NoExiste(String)`), y donde un `match` exhaustivo lo pida.

**Interfaces — Consumes:** Tasks 2 y 3. **Produces:**
```rust
pub const TIEMPO: u64 = 30;          // lecturas, altas, chpasswd, gpasswd
pub const TIEMPO_LARGO: u64 = 300;   // usermod (puede mover la carpeta) y userdel -r
#[derive(Clone)] pub struct Solicitud { pub datos: Datos, pub clave: Zeroizing<String>, pub repetida: Zeroizing<String> }
// Debug a mano: no muestra las contraseñas.
pub fn listar(r: &dyn Remoto) -> Result<Cuentas, ErrorOperacion>;
pub struct Inicial { pub valores: Valores, pub disponibles: Vec<String> }   // grupos (para un usuario) o usuarios (para un grupo)
pub fn inicial(r: &dyn Remoto, clase: Clase, nombre: &str) -> Result<Inicial, ErrorOperacion>;   // NoExiste
#[derive(Debug, Clone, PartialEq, Eq)] pub enum Fin { Hecho(String), Parcial(String) }
pub fn aplicar(r: &dyn Remoto, solicitud: &Solicitud) -> Result<Fin, ErrorOperacion>;
pub struct Aviso { pub mensaje: String, pub home: Option<String> }
pub fn aviso_eliminar(r: &dyn Remoto, clase: Clase, nombre: &str, conectado: Option<&str>) -> Result<Aviso, ErrorOperacion>;
pub fn eliminar(r: &dyn Remoto, clase: Clase, nombre: &str, borrar_home: bool) -> Result<String, ErrorOperacion>;
```
Reglas:
- `listar`: dos lecturas sin root; si una falla, `Fallo` con stderr o «No se pudo leer passwd (código N)».
- `aplicar` y `eliminar`: `r.exigir_root()?` lo primero; luego `listar`; en modificación y baja, si no existe → `NoExiste(no_existe(..))`; en modificación el nombre se toma del servidor y `inicial` son sus valores; `armar` → error = `Validacion`. Comando principal como root; si falla → `Fallo { mensaje: mensaje_fallo(.., herramienta), salida: "" }`. Si `sin_parametros`, no se corre `usermod`/`groupmod`.
- Segundo paso (contraseña con `entrada_clave` por la entrada de `chpasswd`, al nombre final; miembros con `comando_miembros`, ordenados, solo si hay —alta— o si cambiaron —modificación—). Si falla: tras un primer paso hecho → `Ok(Fin::Parcial(..))` con «El usuario 'X' se creó, pero no se pudo asignar la contraseña: …», «El usuario 'X' se modificó, pero no se pudo cambiar la contraseña: …», «El grupo 'X' se creó, pero no se pudieron asignar los miembros: …», «El grupo 'X' se modificó, pero no se pudieron cambiar los miembros: …»; sin primer paso → `Fallo` («No se pudo cambiar la contraseña: …» / «No se pudieron cambiar los miembros: …»).
- Éxito: los mensajes del original («Usuario 'X' creado correctamente», «…modificado correctamente», «…eliminado correctamente», y con «Grupo»).
- `aviso_eliminar`: `home` solo para usuarios.

- [ ] Tests (RED) con `Doble`: `listar` arma `Cuentas`; lectura fallida; alta con clave → pedidos como root `useradd …` y `chpasswd` con `entrada == Some("ana:secreta\n")` y la clave ausente de todos los comandos; sin root → `Err(Remoto(NecesitaRoot))` sin pedidos como root; validación → `Validacion` sin pedidos como root; `useradd` falla sin texto → `Fallo` «useradd devolvió el código 9»; `chpasswd` falla → `Fin::Parcial` (Review Focus 5); modificar cuenta que no está → `NoExiste("El usuario 'ana' ya no existe")` sin pedidos como root (Review Focus 4); modificar solo la clave → no hay `usermod`, sí `chpasswd`; renombrar con clave → `chpasswd` recibe `eva:…`; la página dice `inicial` falso y vale el del servidor (se manda shell igual al del servidor → «No hay ningún cambio que aplicar»); grupo: alta con miembros → `groupadd` y `gpasswd -M ana,eva web`; modificar solo miembros → solo `gpasswd`; bajas: `userdel -r -- ana` con `TIEMPO_LARGO`, `groupdel -- web`, y `NoExiste`; `aviso_eliminar` con `home`; `format!("{solicitud:?}")` no contiene la clave.
- [ ] Implementar. `cargo test -p remoto --lib` verde; clippy.
- [ ] Commit `Hito 5: operaciones de usuarios y grupos`.

### Task 5: panel — diálogo del formulario

**Files:** Create `crates/panel/src/dialogos_cuentas.rs`, `crates/panel/src/dialogos_cuentas/tests.rs`; Modify `crates/panel/src/main.rs`.

**Interfaces — Consumes:** `Tipo`, `Datos`, `Valores`, `armar`, `bloqueadas`, `Solicitud`. **Produces:**
```rust
pub fn pedir(padre: &dyn WxWidget, anunciador: &Anunciador, tipo: Tipo, inicial: &Valores, disponibles: &[String],
             previo: Option<&Solicitud>) -> Option<Solicitud>;
pub fn pedir_eliminar_usuario(padre: &dyn WxWidget, mensaje: &str, home: &str) -> Option<bool>;   // Some(borrar la carpeta)
// puras, con tests:
pub fn rotulo_campo(tipo: Tipo, clave: &str) -> &'static str;
pub fn rotulo_bandera(bandera: &Bandera) -> String;                 // «Crear el directorio personal (-m)»
pub fn visibles(opciones: &[String], marcadas: &BTreeSet<String>, filtro: &str) -> Vec<String>;
pub fn rotulos(tipo: Tipo) -> Vec<&'static str>;                    // todos los del diálogo, para el test de teclas
```
Diseño del diálogo (dos columnas; el orden de tabulación es el de esta lista):
1. Un campo por cada uno del formulario (solo lectura el que corresponde): «&Nombre de usuario:» / «&Usuario:», «&Nuevo nombre:», «U&ID:», «&Directorio personal:», «&Shell:», «Co&mentario:», «&Expiración (AAAA-MM-DD):»; grupos: «&Nombre del grupo:» / «&Grupo:», «&Nuevo nombre:», «G&ID:».
2. Usuarios: «C&ontraseña:» (o «C&ontraseña nueva:») y «&Repetir contraseña:», con estilo de contraseña.
3. Usuarios: «Grupo &primario:» (`Choice`; en el alta, primero «El que elija el sistema»); «&Filtrar grupos secundarios:» y «Grupos secundarios (&marcar)…» → rótulos finales: «&Filtrar grupos secundarios:», «&Grupos secundarios:» (`CheckListBox`). Grupos: «&Filtrar miembros:», «&Miembros:».
4. Una casilla por bandera (`rotulo_bandera`, sin tecla de acceso). Marcar una desmarca y deshabilita su incompatible (`bloqueadas`).
5. «Comando que se e&jecutará:» (solo lectura), rehecho con `armar` en cada cambio. La contraseña no interviene.
6. Texto de error (vacío al abrir), «&Aceptar» (por omisión, sin `ID_OK`) y «Cancelar».
- Aceptar: `armar` con las contraseñas; si hay error se escribe, se anuncia y el diálogo sigue abierto; si no, se cierra y devuelve la `Solicitud`.
- El filtro deja a la vista lo que coincide (sin distinguir mayúsculas) y lo marcado. Intro en el filtro no acepta el formulario.
- En la autoprueba (`dialogos::automatico(titulo, nombre)`) no se muestra y devuelve `None`.
- `pedir_eliminar_usuario`: el mensaje, casilla «&Eliminar también la carpeta personal ({home})», botones «Eliminar» y «Cancelar» (por omisión). Ruling: sustituye a la segunda pregunta del original, donde «No» seguía adelante con la baja.

- [ ] Tests (RED): `visibles` (filtro vacío → todas; `"ad"` → `adm` y las marcadas; mayúsculas); `rotulo_bandera`; `rotulos(tipo)` sin teclas repetidas para los cuatro tipos (`ventana::teclas_repetidas`); cada campo de cada formulario tiene rótulo.
- [ ] Implementar. `cargo test -p panel` verde; clippy.
- [ ] Commit `Hito 5: diálogo de cuentas`.

### Task 6: panel — sección «Administración de usuarios y grupos»

**Files:** Create `crates/panel/src/seccion_usuarios.rs`, `crates/panel/src/seccion_usuarios/tests.rs`; Modify `crates/panel/src/main.rs`, `crates/panel/src/ventana.rs` (registro, después de discos), y `sesion.rs` solo si `mostrar_fallo` necesita la variante nueva.

**Interfaces — Consumes:** Tasks 3–5. **Produces:** `seccion_usuarios::{NOMBRE = "Administración de usuarios y grupos", ROTULOS, crear(padre, contexto) -> SeccionCreada}`; puras: `Boton { Actualizar, Agregar(Clase), Modificar(Clase), Eliminar(Clase) }`, `titulo(Boton) -> &'static str` («Agregar usuario»…), `sin_eleccion(Clase) -> &'static str` («Seleccione un usuario de la lista» / «Seleccione un grupo de la lista»), `reabrir(&ErrorOperacion) -> bool` (solo `Validacion` y `Fallo`), `OCUPADO = "Hay una operación de usuarios en curso."`.

Comportamiento:
- Rótulos: «Act&ualizar», «A&gregar usuario», «&Modificar usuario», «&Eliminar usuario», «Usuarios del ser&vidor:», «Agregar g&rupo», «Modi&ficar grupo», «Elim&inar grupo», «Grupos &del servidor:». Dos `ListCtrl` de selección única con las columnas de `nucleo::usuarios`.
- Al mostrar y con F5: `listar`; anuncia «Leyendo usuarios y grupos…» y luego `texto_cantidad`. La fila elegida de cada tabla sigue elegida por nombre.
- Agregar: `pedir` con los nombres de la lista cargada. Modificar: sin elección → `dialogos::mensaje(titulo, sin_eleccion)`; con ella, `inicial` del servidor y `pedir`. Aplicar con `operar_como_root(aplicar)`: `Hecho` → relee y anuncia el mensaje; `Parcial` → relee y muestra el texto como error; error con `reabrir` → lo muestra y vuelve a abrir el diálogo con lo escrito; otro error → lo muestra y, si es `NoExiste`, relee.
- Eliminar: `aviso_eliminar` (con el usuario conectado, o `None` dentro de un contenedor); usuario → `pedir_eliminar_usuario`; grupo → `dialogos::confirmar(.., "Eliminar")`; luego `operar_como_root(eliminar)`.
- En las tablas, Intro modifica y Supr elimina (`teclas::al_pulsar`).
- Mientras hay una operación en curso, los pedidos nuevos se rechazan anunciando `OCUPADO`.
- Menú «Acciones»: las siete, «Actualizar» con F5.
- Al entrar o salir de un contenedor, si la sección está a la vista, se relee.
- Autoprueba: tablas vacías sin conexión; con un ejemplo cargado, las celdas coinciden con `celdas()`; «Modificar usuario» sin elección anota (`"Modificar usuario"`, `"Seleccione un usuario de la lista"`).

- [ ] Tests (RED): `titulo`, `sin_eleccion`, `reabrir` (Validacion y Fallo sí; NoExiste, Remoto y FaltaPermiso no), teclas de acceso sin choques con `ventana::ROTULOS_PROGRAMA`.
- [ ] Implementar y registrar. `cargo test --workspace` verde; clippy; autoprueba ok en los dos modos (`Xvfb :78`, `--autoprueba` y `--prototipo --autoprueba`).
- [ ] Prueba manual contra el sshd local (cuentas `prueba5…` creadas y borradas por la propia prueba): alta con contraseña y grupos, modificación (shell, grupos, renombrar), solo contraseña, error de validación en el diálogo, fallo de `useradd` (nombre repetido) con reapertura, alta y modificación de grupo con miembros, bajas con y sin carpeta.
- [ ] Commit `Hito 5: sección de usuarios y grupos`.

### Task 7: guía de pruebas y cierre

**Files:** Create `docs/pruebas/hito-5-usuarios.md`; Modify `README.md` («Hito 5 de 10»), `acerca/TERCEROS.md` solo si `bash empaquetar/terceros.sh` lo cambia.

- [ ] Guía con los pasos para el dueño (lector de pantalla incluido: lista con casillas, filtro, vista previa del comando, error dentro del diálogo).
- [ ] `cargo test --workspace`, `cargo clippy --workspace --all-targets`, `cargo deny check licenses sources`, autoprueba. Commit `Hito 5: guía de pruebas` y push.
