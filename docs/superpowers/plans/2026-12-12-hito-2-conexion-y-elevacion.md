# Hito 2: conexión, comandos, sudo y credenciales — Plan de implementación

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Que el programa se conecte por SSH a un servidor real, ejecute comandos (normales, en vivo, binarios y con sudo), eleve privilegios, guarde credenciales y recuerde la llave del servidor, con la pantalla de conexión y el flujo de elevación accesibles.

**Architecture:** `nucleo` gana el armado puro de comandos (sudo, `docker exec`, corte de líneas) y la validación y los textos de la conexión. `remoto` gana `Conexion`, que envuelve a `russh` (asíncrono) detrás de una interfaz bloqueante: cada llamada corre en el hilo de trabajo de quien llama, igual que en el original. `panel` cambia de «prototipo» a programa: abre en la pantalla de conexión y, al conectar, muestra la ventana con secciones; las secciones del prototipo quedan detrás de `--prototipo`.

**Tech Stack:** Rust 1.97; `russh` 0.66 (sin `aws-lc-rs`, con `ring`), `tokio` 1, `keyring` 4 (macOS y Linux), `windows-sys` 0.61 (DPAPI), `zeroize` 1, `base64` 0.23, `serde` 1.

**Spec:** `docs/superpowers/specs/2026-12-12-panel-escritorio-rust-design.md` (apartados 4, 5 «Conexión» y «Elevación», «Lo que cambia al pasar a escritorio», 6 y 9).

Segundo de diez planes. El original que se porta aquí: `command.py`, `logica/conexion.py`, `credenciales.py`, `web/sesiones.py` (clase `Conexion`), `web/rutas/conexion.py`, y de la página `index.html` (vista `conectar`, `dialogo-clave`), `js/app.js` (`alConectar`, `alElegirPerfil`, `alEliminarPerfil`, `alDesconectar`, `mostrarPanel`, `alElevar`) y `js/privilegios.js`.

## Global Constraints

- Licencias admitidas: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0 y la wxWindows Library Licence. Ninguna otra sin consultarlo. `cargo deny check licenses` tiene que seguir pasando; `russh` se usa con `default-features = false` porque `aws-lc-rs` trae la licencia OpenSSL.
- Todo comando corre en el servidor, nunca en la máquina local. Un único punto de ejecución remota: `Conexion::correr` y sus variantes.
- Solo se autentica con lo indicado: nunca el agente SSH ni las llaves de `~/.ssh`.
- Keepalive de 30 s. Tiempo máximo de conexión y de autenticación: 20 s. Tiempo por omisión de un comando: 30 s.
- La contraseña de sudo y las contraseñas de conexión viven solo en memoria, en `zeroize::Zeroizing<String>`, y se olvidan al desconectar o al perderse la conexión. Nunca se escribe una contraseña en claro en el disco ni en un registro.
- Los comandos armados y los textos al usuario son los del original, byte a byte.
- Accesibilidad (del hito 1, corregido): solo controles nativos; el rótulo (`StaticText`) se crea justo antes que su control; lo que no tiene rótulo a la vista lleva `set_accessibility_label`; toda acción está en la barra de menús con su atajo; las teclas de acceso no se repiten dentro de una pantalla (`ROTULOS` + comprobación en la autoprueba); los cambios de estado se anuncian con `Anunciador`; los diálogos van por `dialogos::*`; el trabajo de red va por `hilo::en_fondo` y nunca en el hilo de la interfaz.
- Márgenes y separaciones solo desde `panel::estilo`.
- Los commits no llevan ningún identificador de modelo.

## Review Focus

1. Servidor que acepta la conexión TCP y no contesta nunca (cortafuegos, puerto equivocado): a los 20 s tiene que decir «El servidor no respondió a tiempo», no quedarse colgado. → Tarea 3.
2. La conexión se cae en mitad de un comando: el error es «Se perdió la conexión…», la elevación se olvida y la ventana lo dice sin colgarse. → Tareas 4, 5 y 8.
3. Contraseña de sudo equivocada: `sudo -S` no puede quedarse esperando otra contraseña ni dejar la sesión como elevada. → Tarea 5.
4. Salida que no es UTF-8 o que corta un carácter entre dos bloques de lectura: no se rompe ni se pierde texto. → Tareas 1 y 4.
5. Archivo de credenciales dañado, de otra versión o con una contraseña cifrada por otra cuenta: el programa abre igual y el resto del perfil sirve. → Tarea 6.

## Estructura de archivos

```
crates/nucleo/src/comando.rs        envolver_sudo, destino (docker exec), contenedor perdido, CorteLineas
crates/nucleo/src/conexion.rs       DatosConexion, validar, nombre del perfil, textos de fallo
crates/remoto/src/error.rs          ErrorRemoto, ErrorConexion
crates/remoto/src/hosts.rs          llaves de servidor recordadas (TOFU)
crates/remoto/src/conexion.rs       Conexion: conectar, estado, elevación, contenedor
crates/remoto/src/ejecucion.rs      correr, correr_en_vivo, correr_binario sobre un canal russh
crates/remoto/src/credenciales.rs   perfiles guardados: archivo + Almacen
crates/remoto/src/almacen/          windows.rs (DPAPI), llavero.rs (keyring), mod.rs (trait + elección)
crates/remoto/src/datos.rs          carpeta de datos del programa por sistema
crates/remoto/tests/servidor/mod.rs servidor SSH de prueba dentro del proceso (solo Unix)
crates/remoto/tests/conexion.rs     pruebas de extremo a extremo contra ese servidor
crates/panel/src/pantalla_conexion.rs   formulario «Conectar a un servidor»
crates/panel/src/sesion.rs          estado de la conexión en la interfaz, elevación, pérdida
crates/panel/src/seccion_conexion.rs    sección «Conexión» (lo que el original muestra en el panel)
crates/panel/src/ventana.rs         dos vistas (conectar / principal), menú Conexión, barra de estado
docs/pruebas/hito-2-conexion.md     guía de prueba para el dueño
```

---

### Task 1: `nucleo::comando` — armado de comandos y corte de líneas

**Files:**
- Create: `crates/nucleo/src/comando.rs`
- Modify: `crates/nucleo/src/lib.rs`, `crates/nucleo/src/resultado.rs`

**Interfaces:**
- Consumes: `nucleo::shell::citar`.
- Produces:
  - `ResultadoComando::mensaje(&self) -> String` — `stdout` si no está vacío, si no `stderr`, sin espacios en los extremos.
  - `pub fn envolver_sudo(comando: &str, clave: Option<&str>, entrada: Option<&str>) -> (String, Option<String>)`
  - `pub struct Contenedor { pub id: String, pub nombre: String, pub imagen: String, pub docker: String, pub sudo: bool, pub clave: Option<String>, pub usuario: String }` con `descripcion(&self) -> String` (`«nombre» (imagen)`).
  - `pub fn destino(contenedor: Option<&Contenedor>, comando: &str, entrada: Option<&str>, como_root: bool) -> (String, Option<String>)`
  - `pub fn mensaje_contenedor_perdido(contenedor: &Contenedor) -> String`
  - `pub fn contenedor_perdido(resultado: &ResultadoComando) -> bool`
  - `pub struct CorteLineas` con `nuevo(recordadas: usize)`, `agregar(&mut self, bloque: &[u8]) -> Vec<String>`, `terminar(&mut self) -> Option<String>`, `ultimas(&self) -> String`.
  - `pub const CONEXION_PERDIDA: &str`, `pub const TIEMPO_COMANDO: u64 = 30`, `pub const BLOQUE_LECTURA: usize = 32768`.

- [ ] **Step 1: Tests que fallan** (`comando.rs`, módulo `tests`)

```rust
#[test]
fn sudo_envuelve_en_sh_y_pasa_la_clave_primero() {
    assert_eq!(
        envolver_sudo("id -un", Some("s3creta"), None),
        ("sudo -S -p '' -- /bin/sh -c 'id -un'".to_string(), Some("s3creta\n".to_string()))
    );
    assert_eq!(
        envolver_sudo("chpasswd", Some("x"), Some("ana:clave\n")),
        ("sudo -S -p '' -- /bin/sh -c chpasswd".to_string(), Some("x\nana:clave\n".to_string()))
    );
    // Sin clave y sin entrada no se manda nada.
    assert_eq!(envolver_sudo("true", None, None).1, None);
    assert_eq!(envolver_sudo("true", Some(""), Some("")).1, None);
}

fn contenedor(sudo: bool, clave: Option<&str>) -> Contenedor {
    Contenedor {
        id: "abc123".into(), nombre: "web".into(), imagen: "nginx:1.27".into(),
        docker: "/usr/bin/docker".into(), sudo, clave: clave.map(String::from), usuario: String::new(),
    }
}

#[test]
fn fuera_de_un_contenedor_no_cambia_nada() {
    assert_eq!(destino(None, "ls -la", Some("x"), true), ("ls -la".to_string(), Some("x".to_string())));
}

#[test]
fn dentro_va_por_docker_exec() {
    let c = contenedor(false, None);
    assert_eq!(destino(Some(&c), "ls -la", None, false).0, "/usr/bin/docker exec -i abc123 sh -c 'ls -la'");
    assert_eq!(destino(Some(&c), "ls -la", None, true).0, "/usr/bin/docker exec -i -u 0 abc123 sh -c 'ls -la'");
}

#[test]
fn si_docker_necesita_sudo_la_clave_va_antes_que_los_datos() {
    let c = contenedor(true, Some("s3creta"));
    assert_eq!(
        destino(Some(&c), "cat", Some("hola"), false),
        ("sudo -k -S -p '' -- /usr/bin/docker exec -i abc123 sh -c cat".to_string(), Some("s3creta\nhola".to_string()))
    );
    assert_eq!(destino(Some(&contenedor(true, None)), "true", None, false).1, None);
}

#[test]
fn reconoce_cuando_docker_dice_que_el_contenedor_ya_no_esta() {
    let perdido = ResultadoComando::nuevo("", "Error response from daemon: Container abc is not running", 1);
    assert!(contenedor_perdido(&perdido));
    for frase in ["No such container: x", "container x is paused", "Container x is restarting"] {
        assert!(contenedor_perdido(&ResultadoComando::nuevo("", &format!("Error response from daemon: {frase}"), 1)));
    }
    // Si terminó bien, o el error es otro, no.
    assert!(!contenedor_perdido(&ResultadoComando::nuevo("is not running", "", 0)));
    assert!(!contenedor_perdido(&ResultadoComando::nuevo("", "ls: is not running", 2)));
    assert_eq!(
        mensaje_contenedor_perdido(&contenedor(false, None)),
        "El contenedor «web» (nginx:1.27) ya no está en marcha. Pulse «Salir del contenedor» en el panel \
         para volver a trabajar en el servidor."
    );
}

#[test]
fn corta_por_salto_de_linea_y_por_retorno_de_carro() {
    let mut corte = CorteLineas::nuevo(40);
    assert_eq!(corte.agregar(b"uno\ndos\r\ntres\r 50%\r100%"), vec!["uno", "dos", "tres", " 50%"]);
    assert_eq!(corte.agregar(b" listo\n"), vec!["100% listo"]);
    assert_eq!(corte.terminar(), None);
    assert_eq!(corte.agregar(b"sin fin"), Vec::<String>::new());
    assert_eq!(corte.terminar(), Some("sin fin".to_string()));
}

#[test]
fn un_caracter_partido_entre_dos_bloques_no_se_rompe() {
    // Review Focus 4. «ñ» son dos bytes: 0xC3 0xB1.
    let mut corte = CorteLineas::nuevo(40);
    assert_eq!(corte.agregar(b"a\xC3"), Vec::<String>::new());
    assert_eq!(corte.agregar(b"\xB1o\n"), vec!["año"]);
    // Bytes que no son UTF-8 se reemplazan, no se pierden las líneas.
    assert_eq!(corte.agregar(b"mal\xFF\n"), vec!["mal\u{FFFD}"]);
}

#[test]
fn recuerda_solo_las_ultimas() {
    let mut corte = CorteLineas::nuevo(2);
    corte.agregar(b"a\nb\nc\n");
    assert_eq!(corte.ultimas(), "b\nc");
}
```

Y en `resultado.rs`: `mensaje()` devuelve `"hola"` para `nuevo(" hola\n", "err", 0)` y `"err"` para `nuevo("", " err ", 1)`.

- [ ] **Step 2:** `cargo test -p nucleo comando` → FALLA (no existen).
- [ ] **Step 3: Implementar.** `envolver_sudo` y `destino` son `_envolver_sudo` y `_destino` de `command.py` (el contenedor perdido lo comprueba `remoto`, no `destino`). `contenedor_perdido`: estado distinto de 0, y `stderr + stdout` en minúsculas contiene `error response from daemon` y alguna de `is not running`, `no such container`, `is paused`, `is restarting`. `CorteLineas` guarda los bytes pendientes de la última línea sin terminar y decodifica cada línea completa con `String::from_utf8_lossy`; `\r\n`, `\n` y `\r` terminan línea (un `\r` al final del bloque seguido de `\n` al principio del siguiente cuenta una sola vez).
- [ ] **Step 4:** `cargo test -p nucleo` → PASA.
- [ ] **Step 5:** Commit: `nucleo: armado de comandos con sudo y docker exec, corte de líneas`.

---

### Task 2: `nucleo::conexion` — datos, validación y textos

**Files:**
- Create: `crates/nucleo/src/conexion.rs`
- Modify: `crates/nucleo/src/lib.rs`

**Interfaces:**
- Produces:
  - `pub const PUERTO_POR_DEFECTO: u16 = 22;`
  - `pub enum Autenticacion { Clave, Llave }`
  - `pub struct DatosConexion { pub servidor: String, pub puerto: u32, pub usuario: String, pub autenticacion: Autenticacion, pub clave: String, pub ruta_llave: String, pub frase: String }`
  - `pub enum CampoConexion { Servidor, Puerto, Usuario, Clave, Llave }`
  - `pub fn validar(datos: &DatosConexion, hay_clave_guardada: bool) -> Result<(), (CampoConexion, &'static str)>`
  - `pub fn nombre_perfil(usuario: &str, servidor: &str, puerto: u16) -> String`
  - `pub enum FalloConexion { Autenticacion, ServidorDesconocido, Rechazada, SinRespuesta, SinRuta, Otro(String) }`
  - `pub fn mensaje_fallo(fallo: &FalloConexion, servidor: &str, puerto: u16, con_llave: bool) -> String`
  - `pub const LLAVE_PROTEGIDA`, `LLAVE_FRASE_INCORRECTA`, `LLAVE_NO_RECONOCIDA: &str`
  - `pub const ELEVACION_FALLIDA: &str`

- [ ] **Step 1: Tests que fallan**

```rust
fn datos() -> DatosConexion {
    DatosConexion {
        servidor: "srv".into(), puerto: 22, usuario: "ana".into(), autenticacion: Autenticacion::Clave,
        clave: "x".into(), ruta_llave: String::new(), frase: String::new(),
    }
}

#[test]
fn valida_en_el_orden_del_formulario() {
    assert_eq!(validar(&datos(), false), Ok(()));
    let sin = |cambio: fn(&mut DatosConexion)| { let mut d = datos(); cambio(&mut d); validar(&d, false) };
    assert_eq!(sin(|d| d.servidor = "  ".into()), Err((CampoConexion::Servidor, "Servidor y usuario son obligatorios")));
    assert_eq!(sin(|d| d.usuario.clear()), Err((CampoConexion::Usuario, "Servidor y usuario son obligatorios")));
    assert_eq!(sin(|d| d.puerto = 0), Err((CampoConexion::Puerto, "El puerto debe estar entre 1 y 65535")));
    assert_eq!(sin(|d| d.puerto = 65536), Err((CampoConexion::Puerto, "El puerto debe estar entre 1 y 65535")));
    assert_eq!(sin(|d| d.clave.clear()), Err((CampoConexion::Clave, "Contraseña requerida")));
    assert_eq!(
        sin(|d| { d.autenticacion = Autenticacion::Llave; d.ruta_llave = " ".into() }),
        Err((CampoConexion::Llave, "Seleccione el archivo de la llave SSH"))
    );
}

#[test]
fn con_clave_guardada_se_puede_dejar_vacia() {
    let mut d = datos();
    d.clave.clear();
    assert_eq!(validar(&d, true), Ok(()));
}

#[test]
fn el_nombre_del_perfil_omite_el_puerto_22() {
    assert_eq!(nombre_perfil("ana", "srv", 22), "ana@srv");
    assert_eq!(nombre_perfil("ana", "srv", 2222), "ana@srv:2222");
}

#[test]
fn los_fallos_se_dicen_como_en_el_original() {
    let m = |f, llave| mensaje_fallo(&f, "srv", 2222, llave);
    assert_eq!(m(FalloConexion::Autenticacion, false), "Usuario o contraseña incorrectos");
    assert_eq!(m(FalloConexion::Autenticacion, true), "El servidor no aceptó la llave para ese usuario");
    assert_eq!(m(FalloConexion::ServidorDesconocido, false), "No se encontró el servidor 'srv'");
    assert_eq!(m(FalloConexion::Rechazada, false), "El servidor rechazó la conexión en el puerto 2222");
    assert_eq!(m(FalloConexion::SinRespuesta, false), "El servidor no respondió a tiempo");
    assert_eq!(m(FalloConexion::SinRuta, false), "No se pudo conectar a srv en el puerto 2222");
    assert_eq!(m(FalloConexion::Otro("eof".into()), false), "No se pudo conectar: eof");
}
```

Textos fijos (copiar tal cual): `LLAVE_PROTEGIDA = "La llave está protegida: escriba su frase de paso"`; `LLAVE_FRASE_INCORRECTA = "No se pudo abrir la llave: la frase de paso no es correcta o el archivo no es una llave privada"`; `LLAVE_NO_RECONOCIDA = "El archivo no es una llave privada SSH reconocible"`; `ELEVACION_FALLIDA = "No se pudieron obtener privilegios de root. Verifique la contraseña y que el usuario esté autorizado en sudoers."`.

- [ ] **Step 2:** `cargo test -p nucleo conexion` → FALLA.
- [ ] **Step 3: Implementar.** El orden de `validar` es el del test. El servidor y el usuario se miran sin espacios en los extremos.
- [ ] **Step 4:** `cargo test -p nucleo` → PASA.
- [ ] **Step 5:** Commit: `nucleo: datos, validación y textos de la conexión`.

---

### Task 3: `remoto` — abrir la conexión y recordar la llave del servidor

**Files:**
- Create: `crates/remoto/src/error.rs`, `crates/remoto/src/datos.rs`, `crates/remoto/src/hosts.rs`, `crates/remoto/src/conexion.rs`, `crates/remoto/tests/servidor/mod.rs`, `crates/remoto/tests/conexion.rs`
- Modify: `crates/remoto/Cargo.toml`, `crates/remoto/src/lib.rs`, `Cargo.toml` (dependencias del workspace), `deny.toml` solo si `cargo deny` lo pide y la licencia está en la lista admitida.

Dependencias de `remoto`: `russh = { version = "0.66", default-features = false, features = ["ring", "flate2", "cipher-aes-cbc", "cipher-aes-ctr", "cipher-aes-gcm", "kex-dh", "kex-ecdh", "key-ecdsa", "key-rsa", "key-encryption", "hash-sha1"] }`, `tokio = { version = "1", features = ["rt-multi-thread", "net", "time", "sync", "io-util", "macros"] }`, `zeroize = "1"`, `serde = { version = "1", features = ["derive"] }`. De prueba: `tempfile = "3"`.

**Interfaces:**
- Consumes: `nucleo::conexion::{DatosConexion, Autenticacion, FalloConexion, mensaje_fallo, LLAVE_*}`.
- Produces:
  - `remoto::datos::carpeta() -> PathBuf` — Windows: `%APPDATA%\cliente-ssh` (la del original); macOS: `~/Library/Application Support/panel-admin`; Linux: `$XDG_CONFIG_HOME/panel-admin` o `~/.config/panel-admin`. Si la variable `PANEL_ADMIN_DATOS` está definida, manda (para pruebas).
  - `remoto::error::ErrorConexion { Fallo(FalloConexion), Llave(&'static str), LlaveDeServidorCambiada { anterior: String, nueva: String }, Interno(String) }` con `mensaje(&self, servidor: &str, puerto: u16, con_llave: bool) -> String`.
  - `remoto::hosts::Hosts` con `abrir(ruta: PathBuf) -> Hosts`, `huella(&self, servidor: &str, puerto: u16) -> Option<String>`, `recordar(&self, servidor: &str, puerto: u16, huella: &str) -> io::Result<()>`. Archivo `hosts_conocidos.json` en `datos::carpeta()`: `{"version":1,"hosts":{"srv:22":"SHA256:…"}}`, escrito a un temporal y renombrado.
  - `remoto::conexion::Conexion` (se comparte con `Arc`) con:
    - `Conexion::conectar(datos: &DatosConexion, hosts: &Hosts, aceptar_huella: Option<&str>) -> Result<Arc<Conexion>, ErrorConexion>` — bloqueante.
    - `descripcion(&self) -> &str` (`nombre_perfil`), `usuario_remoto(&self) -> &str`, `activa(&self) -> bool`, `cerrar(&self)`.
  - Servidor de prueba (`tests/servidor/mod.rs`, `#![cfg(unix)]`): `Servidor::iniciar(opciones: Opciones) -> Servidor` con `puerto()`, `cortar()` (cierra todas las conexiones) y `Opciones { clave: Option<String>, llave_publica: Option<String>, mudo: bool, semilla_llave: u8 }`. Acepta `exec` y lo corre con `sh -c` local, reenviando entrada, salida, errores y código de salida. Con `mudo`, acepta el TCP y no manda nada. Usa la parte de servidor de `russh`.

- [ ] **Step 1: Servidor de prueba y tests que fallan** (`tests/conexion.rs`, todo `#[cfg(unix)]`; cada test usa `tempfile::tempdir()` para `Hosts`)

  - `conecta_con_clave`: servidor con clave `"s3creta"`; `conectar` devuelve `Ok`; `descripcion()` es `"ana@127.0.0.1:PUERTO"`; `activa()`.
  - `clave_equivocada`: `Err(ErrorConexion::Fallo(FalloConexion::Autenticacion))`.
  - `conecta_con_llave_ed25519_con_y_sin_frase`: llaves generadas en el test con `russh::keys` y escritas en el directorio temporal; con frase equivocada → `Err(Llave(LLAVE_FRASE_INCORRECTA))`; sin frase siendo necesaria → `Err(Llave(LLAVE_PROTEGIDA))`; un archivo de texto cualquiera → `Err(Llave(LLAVE_NO_RECONOCIDA))`.
  - `puerto_cerrado`: puerto libre tomado y soltado → `Fallo(Rechazada)`.
  - `servidor_desconocido`: `"no-existe.invalid"` → `Fallo(ServidorDesconocido)`.
  - `servidor_mudo_no_cuelga` (Review Focus 1): con `mudo`, y el tiempo de conexión bajado a 1 s por `Conexion::conectar_con_tiempo(.., Duration)` (la pública usa 20 s), devuelve `Fallo(SinRespuesta)` en menos de 3 s.
  - `la_primera_vez_recuerda_la_llave_y_si_cambia_pregunta`: primera conexión `Ok` y `hosts.huella(..)` queda en `Some("SHA256:…")`; segundo servidor en el mismo puerto con otra `semilla_llave` → `Err(LlaveDeServidorCambiada { anterior, nueva })` con las dos huellas distintas y sin tocar el archivo; repetir con `aceptar_huella: Some(&nueva)` → `Ok` y el archivo queda con la nueva.
  - `no_recuerda_la_llave_si_la_autenticacion_falla`: clave equivocada contra un servidor nuevo → `hosts.huella(..)` sigue en `None`.

- [ ] **Step 2:** `cargo test -p remoto --test conexion` → FALLA (no compila: falta `Conexion`).
- [ ] **Step 3: Implementar.**
  - `Conexion` es dueña de un `tokio::runtime::Runtime` de dos hilos y del `russh::client::Handle`; los métodos públicos hacen `block_on`. Nunca se llaman desde el hilo de la interfaz.
  - Configuración del cliente: `keepalive_interval = 30 s`, `inactivity_timeout = None`. La conexión TCP, el intercambio de llaves y la autenticación van juntos dentro de un `tokio::time::timeout` de 20 s.
  - Llave del servidor (`check_server_key` del `Handler`): huella SHA-256 en el formato de OpenSSH. Si no hay ninguna recordada, se acepta y se recuerda **después** de autenticar bien. Si hay una y coincide, se acepta. Si no coincide y `aceptar_huella` no es esa misma, se rechaza y `conectar` devuelve `LlaveDeServidorCambiada`.
  - Llave privada: se lee el archivo (máximo 64 KiB; más grande → `Llave(LLAVE_NO_RECONOCIDA)`) y se decodifica con `russh::keys::decode_secret_key(texto, frase)`. La distinción entre los tres textos sigue a `leer_llave` del original: cifrada y sin frase → `LLAVE_PROTEGIDA`; con frase y no abre → `LLAVE_FRASE_INCORRECTA`; el resto → `LLAVE_NO_RECONOCIDA`. Para RSA se negocia el mejor hash que anuncie el servidor (`best_supported_rsa_hash`).
  - Traducción de fallos a `FalloConexion`: `io::ErrorKind::ConnectionRefused` → `Rechazada`; fallo de resolución de nombre → `ServidorDesconocido`; `TimedOut` o el `timeout` de 20 s → `SinRespuesta`; `HostUnreachable`/`NetworkUnreachable` → `SinRuta`; autenticación no aceptada → `Autenticacion`; lo demás → `Otro(texto)`.
  - `activa()`: el `Handle` no está cerrado.
- [ ] **Step 4:** `cargo test -p remoto` → PASA. `cargo deny check licenses` → `licenses ok`. `cargo clippy --workspace --all-targets -- -D warnings` → limpio.
- [ ] **Step 5:** Commit: `remoto: conexión SSH con contraseña o llave y llave del servidor recordada`.

---

### Task 4: `remoto::ejecucion` — correr comandos

**Files:**
- Create: `crates/remoto/src/ejecucion.rs`
- Modify: `crates/remoto/src/conexion.rs`, `crates/remoto/src/cancelacion.rs`, `crates/remoto/src/error.rs`, `crates/remoto/src/tareas.rs`, `crates/remoto/tests/conexion.rs`

**Interfaces:**
- Consumes: `nucleo::comando::{CorteLineas, CONEXION_PERDIDA, TIEMPO_COMANDO, BLOQUE_LECTURA}`, `nucleo::ResultadoComando`, `Conexion` de la Tarea 3.
- Produces:
  - `remoto::error::ErrorRemoto { SinSesion, ConexionPerdida, Cancelada, ContenedorPerdido(String), NecesitaRoot, Otro(String) }` con `Display`: `SinSesion` → `No hay una sesión SSH activa`; `ConexionPerdida` → `CONEXION_PERDIDA`; `Cancelada` → `La operación se canceló`; `ContenedorPerdido(m)` → `m`; `NecesitaRoot` → `Se necesitan privilegios de root`; `Otro(m)` → `m`. `impl From<ErrorRemoto> for ErrorTarea` (`Cancelada` → `Cancelada`, `ConexionPerdida` → `ConexionPerdida`, resto → `Otro`).
  - `Cancelacion` gana `pub(crate) async fn esperar(&self)` (termina cuando se cancela, aunque ya estuviera cancelada). La interfaz pública no cambia.
  - En `Conexion` (crudas, sin sudo ni contenedor; las usa la Tarea 5):
    - `pub(crate) fn ejecutar(&self, comando: &str, entrada: Option<&str>, tiempo: Option<u64>) -> Result<ResultadoComando, ErrorRemoto>`
    - `pub(crate) fn ejecutar_en_vivo(&self, comando: &str, entrada: Option<&str>, tiempo: Option<u64>, recordadas: usize, cancelacion: Option<&Cancelacion>, al_llegar: &mut dyn FnMut(&str)) -> Result<ResultadoComando, ErrorRemoto>`
    - `pub(crate) fn ejecutar_binario(&self, comando: &str, previo: Option<&str>, entrada: Option<&mut dyn std::io::Read>, salida: Option<&mut dyn std::io::Write>, tiempo: Option<u64>, cancelacion: Option<&Cancelacion>, al_avanzar: &mut dyn FnMut(u64)) -> Result<ResultadoComando, ErrorRemoto>`

- [ ] **Step 1: Tests que fallan** (en `tests/conexion.rs`, a través de envoltorios `#[doc(hidden)] pub` o de las variantes públicas de la Tarea 5 si ya existen; aquí se prueban con un `pub fn` de prueba `Conexion::prueba_ejecutar*` bajo `#[cfg(any(test, feature = "pruebas"))]`, con la feature `pruebas` activada en `[dev-dependencies]`)

  - `devuelve_salida_errores_y_estado`: `printf hola; printf mal >&2; exit 3` → `stdout == "hola"`, `stderr == "mal"`, `estado == 3`.
  - `la_entrada_llega_al_comando`: `cat` con entrada `"línea ñ\n"` → `stdout` igual.
  - `salida_que_no_es_utf8_no_rompe` (Review Focus 4): `printf 'a\377b'` → `stdout == "a\u{FFFD}b"`.
  - `supera_el_tiempo`: `sleep 5` con `tiempo: Some(1)` → `Err(Otro("El comando superó el tiempo límite de 1s"))` en menos de 3 s.
  - `en_vivo_entrega_las_lineas_a_medida_que_llegan`: `printf 'a\n'; sleep 1; printf 'b\rc\n'; printf 'err\n' >&2` → `al_llegar` recibe `a` antes de que el comando termine (se mide el instante), y en total `a`, `b`, `c`, `err` (errores mezclados); el resultado trae las últimas líneas en `stdout` y `stderr` vacío.
  - `en_vivo_sin_senales_de_vida`: `sleep 5` con `tiempo: Some(1)` → `Err(Otro("El comando estuvo 1s sin dar señales de vida"))`.
  - `cancelar_corta_el_comando`: `sleep 30` en vivo; otro hilo cancela a los 200 ms → `Err(Cancelada)` en menos de 2 s. Cancelar antes de empezar también da `Cancelada`.
  - `binario_ida_y_vuelta`: `cat` con una `entrada` de 1 MiB de bytes al azar (incluidos `0x00` y `0xFF`) y una `salida` en memoria → la salida es idéntica; `al_avanzar` es no decreciente y termina en 2 MiB; `stderr` trae lo que el comando escribió por error.
  - `binario_con_comando_que_no_lee_la_entrada`: `head -c 10 >/dev/null; echo fin >&2; exit 4` con 8 MiB de entrada → no falla con error de conexión: devuelve `estado == 4` y `stderr == "fin\n"`.
  - `si_se_corta_la_conexion_lo_dice` (Review Focus 2): `sleep 30`; el servidor de prueba hace `cortar()` a los 200 ms → `Err(ConexionPerdida)`; después `activa()` es `false` y otro `ejecutar` da `Err(ConexionPerdida)` sin esperar.
  - `varios_comandos_a_la_vez`: 8 hilos corren `echo N` sobre la misma `Conexion` y cada uno recibe lo suyo.

- [ ] **Step 2:** `cargo test -p remoto --test conexion` → FALLAN los nuevos.
- [ ] **Step 3: Implementar.** Un canal de sesión por comando. `tiempo` es el máximo sin recibir nada del canal (como el `timeout` de paramiko), no la duración total; `None` espera sin límite. La lectura se hace con `tokio::select!` entre el próximo mensaje del canal, el tiempo y `cancelacion.esperar()`; al cancelar se cierra el canal. `ejecutar` junta salida y errores por separado y decodifica al final con `from_utf8_lossy`. `ejecutar_en_vivo` mezcla salida y errores en un `CorteLineas`. `ejecutar_binario` manda `previo`, luego `entrada` en bloques de `BLOQUE_LECTURA`, y si el envío falla porque el comando cerró su entrada espera hasta 5 s el código de salida antes de darlo por error (como el original). Todo fallo con la conexión ya inactiva es `ConexionPerdida`; cancelación pedida gana sobre cualquier otro error.
- [ ] **Step 4:** `cargo test -p remoto` → PASA, tres veces seguidas (hay tiempos de por medio).
- [ ] **Step 5:** Commit: `remoto: ejecución de comandos normal, en vivo y binaria`.

---

### Task 5: `Conexion` — punto único de ejecución, sudo y contenedor

**Files:**
- Modify: `crates/remoto/src/conexion.rs`, `crates/remoto/tests/conexion.rs`, `crates/remoto/tests/servidor/mod.rs`

**Interfaces:**
- Consumes: `nucleo::comando::{envolver_sudo, destino, contenedor_perdido, mensaje_contenedor_perdido, Contenedor}`, las crudas de la Tarea 4.
- Produces (públicas, lo que usarán todas las secciones):
  - `pub struct Opciones<'a> { pub como_root: bool, pub entrada: Option<&'a str>, pub tiempo: Option<u64> }` con `Default` (`tiempo: Some(TIEMPO_COMANDO)`).
  - `correr(&self, comando: &str, opciones: Opciones) -> Result<ResultadoComando, ErrorRemoto>`
  - `correr_en_vivo(&self, comando: &str, opciones: Opciones, cancelacion: Option<&Cancelacion>, al_llegar: &mut dyn FnMut(&str)) -> Result<ResultadoComando, ErrorRemoto>` — recuerda 400 líneas sin root y 40 con root, como el original.
  - `correr_binario(&self, comando: &str, opciones: Opciones, entrada: Option<&mut dyn Read>, salida: Option<&mut dyn Write>, cancelacion: Option<&Cancelacion>, al_avanzar: &mut dyn FnMut(u64)) -> Result<ResultadoComando, ErrorRemoto>` — `opciones.tiempo` por omisión `None`.
  - `correr_en_servidor(&self, comando: &str, opciones: Opciones) -> Result<ResultadoComando, ErrorRemoto>`
  - `es_root(&self) -> bool`, `exigir_root(&self) -> Result<(), ErrorRemoto>`, `sudo_sin_clave(&self) -> Result<bool, ErrorRemoto>`, `elevar(&self, clave: Option<&str>) -> Result<bool, ErrorRemoto>`, `olvidar_elevacion(&self)`.
  - `contenedor(&self) -> Option<Contenedor>`, `entrar_contenedor(&self, contenedor: Contenedor)`, `salir_contenedor(&self)`, `contenedor_perdido(&self) -> bool`.
  - `cache(&self) -> std::sync::MutexGuard<'_, HashMap<String, serde_json::Value>>`.
- El servidor de prueba gana `Opciones.sudo: Option<String>`: si está, pone delante del `PATH` del `sh` un `sudo` de mentira (guion de shell en un directorio temporal) que entiende `-n -v`, `-k`, `-S -p '' -- …`: lee una línea de la entrada, la compara con la clave, y si coincide corre el resto con `PANEL_FALSO_ROOT=1` y con un `id` de mentira que contesta `root` a `id -un`; si no coincide escribe `Sorry, try again.` por error y sale con 1 sin leer más.

- [ ] **Step 1: Tests que fallan**

  - `sin_elevar_lo_de_root_pide_elevar`: `correr("true", Opciones { como_root: true, ..Default::default() })` → `Err(NecesitaRoot)`; `exigir_root()` → `Err(NecesitaRoot)`.
  - `eleva_con_la_clave_correcta`: `sudo_sin_clave()` → `Ok(false)`; `elevar(Some("s3creta"))` → `Ok(true)`; `es_root()`; `correr("echo $PANEL_FALSO_ROOT", como_root)` → `"1\n"`; la `entrada` llega al comando después de la clave (`correr("cat", como_root, entrada "datos")` → `"datos"`).
  - `clave_de_sudo_equivocada` (Review Focus 3): `elevar(Some("mala"))` → `Ok(false)` en menos de 5 s; `es_root()` sigue en `false`.
  - `sudo_sin_clave_eleva_sin_pedirla`: servidor con `sudo: Some("")` que acepta `-n -v` → `sudo_sin_clave()` es `Ok(true)` y `elevar(None)` → `Ok(true)`.
  - `al_perder_la_conexion_olvida_la_elevacion` (Review Focus 2): elevada, `cortar()`, un `correr` da `ConexionPerdida` y luego `es_root()` es `false`.
  - `dentro_de_un_contenedor_todo_va_por_docker_exec`: `entrar_contenedor` con `docker` apuntando a un guion de mentira que imprime sus argumentos → `correr("ls", como_root)` no pide elevar (`es_root()` es `true` dentro) y la salida muestra `exec -i -u 0 abc123 sh -c ls`; `correr_en_servidor("echo fuera", ..)` no pasa por el guion.
  - `si_el_contenedor_se_detuvo_no_se_mandan_mas_comandos`: el guion contesta `Error response from daemon: container abc123 is not running` y sale con 1 → `Err(ContenedorPerdido(texto))` con el texto de `mensaje_contenedor_perdido`; `contenedor_perdido()` queda en `true`; el siguiente `correr` da el mismo error sin llegar al servidor (el guion cuenta sus llamadas en un archivo); `salir_contenedor()` lo arregla.
  - `la_cache_es_de_la_conexion`: lo guardado en `cache()` no está en otra `Conexion`.

- [ ] **Step 2:** `cargo test -p remoto --test conexion` → FALLAN los nuevos.
- [ ] **Step 3: Implementar**, siguiendo `web/sesiones.Conexion` y `execute_sudo*` / `execute_en_servidor` / `verify_root` de `command.py`: con `como_root` y sin elevar → `NecesitaRoot`; fuera de un contenedor, `envolver_sudo` con la clave guardada; dentro, `destino(.., como_root)`. `elevar` corre `id -un` con sudo y exige estado 0 y salida `root`. `sudo_sin_clave` es `sudo -n -v`. La clave de sudo se guarda en `Zeroizing<String>`. Toda variante que devuelva `ConexionPerdida` llama antes a `olvidar_elevacion`. `cerrar` olvida la elevación y cierra.
- [ ] **Step 4:** `cargo test -p remoto` → PASA.
- [ ] **Step 5:** Commit: `remoto: punto único de ejecución con sudo, elevación y contenedor`.

---

### Task 6: credenciales guardadas

**Files:**
- Create: `crates/remoto/src/credenciales.rs`, `crates/remoto/src/almacen/mod.rs`, `crates/remoto/src/almacen/windows.rs`, `crates/remoto/src/almacen/llavero.rs`
- Modify: `crates/remoto/Cargo.toml`, `crates/remoto/src/lib.rs`

Dependencias: `base64 = "0.23"`; `[target.'cfg(windows)'.dependencies] windows-sys = { version = "0.61", features = ["Win32_Foundation", "Win32_Security_Cryptography"] }`; `[target.'cfg(not(windows))'.dependencies] keyring = "4"`.

**Interfaces:**
- Produces:
  - `pub struct Perfil { pub servidor: String, pub puerto: u16, pub usuario: String, pub autenticacion: Autenticacion, pub llave: String, pub clave: Zeroizing<String>, pub ilegible: bool }` con `nombre(&self) -> String`.
  - `pub trait Almacen: Send + Sync { fn disponible(&self) -> bool; fn guardar(&self, perfil: &str, clave: &str) -> Result<String, String>; fn leer(&self, perfil: &str, secreto: &str) -> Result<Option<String>, String>; fn borrar(&self, perfil: &str); }` — `guardar` devuelve lo que va en el campo `secreto` del archivo.
  - `pub fn almacen_del_sistema() -> Box<dyn Almacen>` — Windows: DPAPI (`secreto` = blob en base64, descripción `Credenciales de cliente-ssh`, `CRYPTPROTECT_UI_FORBIDDEN`), igual que el original para que sus perfiles sigan sirviendo. macOS y Linux: `keyring`, servicio `Panel de Administración`, cuenta = nombre del perfil, y `secreto` = `"llavero"`.
  - `pub struct Credenciales` con `nuevas(ruta: PathBuf, almacen: Box<dyn Almacen>)`, `del_sistema() -> Credenciales` (`datos::carpeta()/credenciales.json`), `cargar(&self) -> Vec<Perfil>`, `guardar(&self, perfil: Perfil) -> Result<Option<&'static str>, String>`, `eliminar(&self, nombre: &str) -> Result<bool, String>`.
  - `pub const AVISO_SIN_ALMACEN: &str = "Este sistema no tiene un almacén de contraseñas disponible, así que la contraseña no se guardó. El resto de los datos sí.";`
  - `pub const AVISO_ILEGIBLE: &str = "No se pudo recuperar la contraseña guardada: viene de otra cuenta o de otro equipo. Escríbala de nuevo.";`

- [ ] **Step 1: Tests que fallan** (unitarios, con un `Almacen` de mentira en memoria que se puede poner en «no disponible» o en «falla al leer»)

  - `guarda_y_vuelve_a_leer`: guardar un perfil con clave → `cargar()` lo devuelve con la misma clave e `ilegible == false`; el archivo en disco **no contiene** la clave en claro (se busca la cadena).
  - `el_archivo_tiene_el_formato_del_original`: el JSON escrito tiene exactamente las claves `version` (1) y `perfiles`, y cada perfil `servidor`, `puerto`, `usuario`, `autenticacion` (`"password"` o `"key"`), `llave`, `secreto`; con sangría de 2 espacios y sin escapar los caracteres que no son ASCII.
  - `lee_un_archivo_del_original`: un `credenciales.json` de ejemplo escrito por el Python (dos perfiles, uno con `puerto` como texto `"2222"`, otro sin `puerto`) → puertos 2222 y 22, ordenados por nombre.
  - `guardar_el_mismo_nombre_reemplaza`: dos `guardar` de `ana@srv` dejan un solo perfil; los perfiles quedan ordenados por nombre.
  - `eliminar_borra_tambien_el_secreto`: `eliminar("ana@srv")` → `Ok(true)` y el almacén recibió `borrar`; un nombre inexistente → `Ok(false)`.
  - `sin_almacen_se_guarda_sin_clave`: almacén no disponible → `guardar` devuelve `Ok(Some(AVISO_SIN_ALMACEN))`, `secreto` vacío, y `cargar()` trae la clave vacía. Con llave no hay aviso.
  - `archivo_danado_o_ajeno_no_rompe` (Review Focus 5): archivo con basura, con un JSON que es una lista, con `perfiles` que mezcla objetos y números → `cargar()` devuelve lo que se pueda (lista vacía en los dos primeros) sin pánico; un secreto que el almacén no puede leer → ese perfil viene con `ilegible == true` y clave vacía, los demás intactos.
  - `si_falla_a_mitad_el_archivo_anterior_queda`: con la carpeta de destino de solo lectura, `guardar` devuelve `Err` y el archivo anterior sigue igual.
  - Solo Windows (`#[cfg(windows)]`): `dpapi_ida_y_vuelta` (`leer(guardar("x"))` devuelve `"x"`) y `dpapi_rechaza_un_blob_alterado`.

- [ ] **Step 2:** `cargo test -p remoto credenciales` → FALLA.
- [ ] **Step 3: Implementar**, siguiendo `credenciales.py`: escritura a `credenciales.json.tmp` y renombrado. En el llavero, si el servicio no responde (Linux sin Secret Service), `disponible()` es `false`: se comprueba una vez, al crear el almacén, con una lectura de prueba.
- [ ] **Step 4:** `cargo test -p remoto` → PASA. `cargo deny check licenses` → `licenses ok`. `cargo check -p remoto --target x86_64-pc-windows-gnu` y `--target aarch64-apple-darwin` → sin errores.
- [ ] **Step 5:** Commit: `remoto: credenciales guardadas con DPAPI o el llavero del sistema`.

---

### Task 7: pantalla «Conectar a un servidor»

**Files:**
- Create: `crates/panel/src/pantalla_conexion.rs`
- Modify: `crates/panel/src/main.rs`, `crates/panel/src/ventana.rs`, `crates/panel/src/dialogos.rs`, `crates/panel/Cargo.toml`

**Interfaces:**
- Consumes: `nucleo::conexion::*`, `remoto::conexion::Conexion`, `remoto::hosts::Hosts`, `remoto::credenciales::{Credenciales, Perfil, AVISO_*}`, `hilo::en_fondo`, `Anunciador`, `dialogos`.
- Produces:
  - `dialogos::elegir_archivo(padre: &dyn WxWidget, titulo: &str) -> Option<String>` (diálogo de archivos del sistema; automatizado devuelve `None`).
  - `pantalla_conexion::crear(padre: &Panel, contexto: &Contexto, al_conectar: Rc<dyn Fn(Arc<Conexion>)>) -> PantallaConexion` con `panel`, `foco`, `rotulos`, `acciones`, `al_mostrar` y `pruebas`, con la misma forma que `SeccionCreada`.
  - La ventana tiene dos vistas en el mismo marco: «conectar» (esta pantalla, sin lista de secciones) y «principal». `ventana::abrir` empieza en «conectar» salvo con `--prototipo`.

Controles, en orden de tabulación, con los rótulos del original (`index.html`, vista `conectar`) y una tecla de acceso distinta cada uno: `Credenciales guardadas` (lista desplegable, primera opción `(ninguna)`) y botón `Eliminar`; `Servidor`; `Puerto SSH` (número, 1 a 65535, inicial 22); `Nombre de usuario`; grupo `Autenticación` con las opciones `Contraseña` y `Llave SSH`; `Contraseña` (campo de contraseña); `Archivo de llave SSH` (texto) con botón `Examinar…`; `Frase de paso de la llave (si tiene)` (contraseña); casilla `Recordar estas credenciales`; botón `Conectar`, que es el botón por omisión (Enter en cualquier campo conecta). Los campos de la forma de autenticación que no está elegida se ocultan, no se deshabilitan. Título de la ventana: `Conectar a un servidor — Panel de Administración`.

Comportamiento (de `app.js`: `alElegirPerfil`, `alEliminarPerfil`, `alConectar`):
- Elegir un perfil llena servidor, puerto, usuario, forma de autenticación y ruta de la llave, vacía la contraseña y marca «Recordar». Si el perfil tiene contraseña guardada, bajo el campo aparece `Si la deja vacía, se usa la contraseña guardada.`; si es `ilegible`, se anuncia `AVISO_ILEGIBLE`.
- «Eliminar» sin perfil elegido: anuncia `Elija unas credenciales guardadas para eliminarlas` y enfoca la lista. Con perfil: confirma `¿Confirma la supresión de las credenciales 'NOMBRE'?` (título `Eliminar credenciales`, botón `Eliminar`); al aceptar, recarga la lista, enfoca la lista y anuncia `Credenciales 'NOMBRE' eliminadas`.
- «Conectar»: `validar`; si falla, anuncio urgente del texto y foco al campo culpable. Si pasa: deshabilita el botón, anuncia `Conectando…`, y en `hilo::en_fondo` llama a `Conexion::conectar`. Si la contraseña está vacía y el perfil elegido tiene una guardada, se usa esa.
  - Error: se habilita el botón, anuncio urgente de `ErrorConexion::mensaje(..)` y foco al campo que corresponde (contraseña o frase si falló la autenticación o la llave; servidor en los demás).
  - `LlaveDeServidorCambiada`: confirmación con título `La identidad del servidor cambió`, botón `Conectar de todos modos` y este texto: `La llave del servidor SERVIDOR no es la que se recordaba. Puede ser un cambio legítimo (se reinstaló el servidor) o que alguien esté interceptando la conexión.\n\nHuella recordada: ANTERIOR\nHuella recibida: NUEVA\n\n¿Conectar de todos modos y recordar la nueva?`. Si acepta, se reintenta con `aceptar_huella`.
  - Éxito: vacía contraseña y frase; si «Recordar» está marcada, guarda el perfil (la contraseña, solo ahora que se probó); llama a `al_conectar`; anuncia `Conectado a DESCRIPCION.`; si `guardar` devolvió un aviso o falló (`La conexión se estableció, pero no se pudieron guardar las credenciales: MOTIVO`), lo muestra con `dialogos::mensaje` y título `Credenciales`.
- Menú «Acciones» de esta vista: `Conectar` (Ctrl+Enter), `Eliminar credenciales guardadas`, `Examinar llave…`.

- [ ] **Step 1: Autopruebas que fallan** (`pruebas` de la pantalla; la autoprueba ahora recorre primero esta vista)
  - Los rótulos están delante de sus controles (`get_prev_sibling`, como en el formulario del prototipo) y no hay teclas de acceso repetidas.
  - Con servidor vacío, «Conectar» anuncia `Servidor y usuario son obligatorios` y el foco queda en `Servidor`; con puerto 0, `El puerto debe estar entre 1 y 65535` y foco en el puerto; sin contraseña, `Contraseña requerida` y foco en la contraseña.
  - Elegir «Llave SSH» oculta la contraseña y muestra el archivo y la frase; volver a «Contraseña» hace lo contrario.
  - Conectar a `127.0.0.1` en un puerto cerrado (tomado y soltado en la prueba): se anuncia `Conectando…`, el botón queda deshabilitado mientras tanto, y al terminar se anuncia `El servidor rechazó la conexión en el puerto N`, el botón vuelve a estar habilitado y el foco está en `Servidor`. La interfaz no pasa más de 500 ms sin atender eventos.
  - Con `PANEL_ADMIN_DATOS` apuntando a una carpeta temporal con un `credenciales.json` de dos perfiles: la lista los ofrece; elegir uno llena los campos; eliminar uno pide la confirmación con el texto exacto y lo quita.
- [ ] **Step 2:** `cargo build -p panel && xvfb-run -a target/debug/panel-admin --autoprueba` → FALLA en la primera de estas.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4:** `xvfb-run -a target/debug/panel-admin --autoprueba` → `autoprueba ok`. `cargo test --workspace` y clippy → limpios. Captura de pantalla de la vista (con `--seccion` no hace falta: es la vista inicial) revisada: sin controles cortados a 720×480.
- [ ] **Step 5:** Commit: `panel: pantalla de conexión`.

---

### Task 8: ventana conectada, elevación, desconexión y pérdida de conexión

**Files:**
- Create: `crates/panel/src/sesion.rs`, `crates/panel/src/seccion_conexion.rs`
- Modify: `crates/panel/src/ventana.rs`, `crates/panel/src/main.rs`, `crates/panel/src/prototipo/mod.rs`

**Interfaces:**
- Consumes: `Conexion` (Tareas 3 a 5), `nucleo::conexion::ELEVACION_FALLIDA`, `pantalla_conexion`, `hilo`, `dialogos`, `Anunciador`, `Tareas`.
- Produces (lo que usarán las secciones de los hitos 3 a 10):
  - `Contexto` gana `sesion: Sesion`.
  - `Sesion` (se copia; todas las copias comparten estado) con:
    - `conexion(&self) -> Option<Arc<Conexion>>`
    - `en_fondo<T: Send + 'static>(&self, trabajo: impl FnOnce(&Conexion) -> Result<T, ErrorRemoto> + Send + 'static, al_volver: impl FnOnce(Result<T, ErrorRemoto>) + 'static)` — corre con la conexión actual; si no hay, entrega `Err(SinSesion)`; si el resultado es `ConexionPerdida`, antes de entregar marca la sesión como perdida.
    - `elevar(&self, al_terminar: impl FnOnce(bool) + 'static)` — el `elevar()` de `privilegios.js`.
    - `como_root<T: Send + 'static>(&self, trabajo: impl Fn(&Conexion) -> Result<T, ErrorRemoto> + Send + Sync + 'static, al_volver: impl FnOnce(Option<Result<T, ErrorRemoto>>) + 'static)` — el `comoRoot()` de `privilegios.js`: corre; si da `NecesitaRoot`, eleva y repite; `None` si no se quiso o no se pudo elevar.
    - `mostrar_error(&self, titulo: &str, error: &ErrorRemoto)` — diálogo de error; para `ConexionPerdida` y `Cancelada` no abre diálogo: anuncia.
    - `al_cambiar(&self, oyente: impl Fn() + 'static)` — se llama al conectar, desconectar, elevar, perder la conexión y entrar o salir de un contenedor.
  - `ventana::Seccion` no cambia. Las secciones reales se crean al conectar y se destruyen al desconectar (su estado es de la conexión). Por ahora hay una: «Conexión».
  - `main`: `--prototipo` abre las secciones del prototipo sin pasar por la conexión (para repetir la prueba de accesibilidad del hito 1); `--autoprueba` recorre la vista de conexión; `--prototipo --autoprueba`, las secciones del prototipo.

Comportamiento:
- **Al conectar**: se muestra la vista principal, el título pasa a `SECCIÓN — Panel de Administración`, el foco va a la lista de secciones y la barra de estado tiene tres campos: `DESCRIPCION` (más ` (root)` si está elevada), `contenedor: ninguno` o `contenedor: NOMBRE`, y el último anuncio.
- **Menú «Conexión»** (entre «Archivo» y «Sección»): `Solicitar elevación de privilegios` (Ctrl+L), deshabilitada si no hay conexión activa, si ya es root o si se está dentro de un contenedor; `Desconectar` (Ctrl+Mayús+D; Ctrl+D queda para «Descargar» en Archivos, como en el original). En la vista de conexión el menú está con sus dos acciones deshabilitadas.
- **Elevar** (`Sesion::elevar`): en fondo, `es_root()` → listo; si no, `sudo_sin_clave()`. Si hace falta clave: `dialogos::pedir_clave` con título `Elevación de privilegios` y etiqueta `Contraseña de sudo para USUARIO:` (o `el usuario remoto` si no se sabe); cancelar → `false`. Anuncia `Verificando privilegios…`; en fondo `elevar(clave)`. Si no se pudo: `dialogos::error` con `ELEVACION_FALLIDA` y `false`. Si se pudo: anuncia `Sesión con privilegios de root.`, avisa a los oyentes y `true`. Pedida desde el menú, además muestra `Privilegios de root obtenidos correctamente` (título `Elevación de privilegios`) y devuelve el foco adonde estaba.
- **Desconectar**: si hay tareas en curso, confirma con el mismo texto que al cerrar la ventana cambiando el final por `¿Desconectar de todos modos?` (botón `Desconectar`). Cancela las tareas cancelables, cierra la conexión en fondo, destruye las secciones, vuelve a la vista de conexión con el foco en `Servidor` y anuncia `Desconectado correctamente`.
- **Conexión perdida**: la primera vez que cualquier operación devuelve `ConexionPerdida`, la sesión queda inactiva, se olvida la elevación, la barra de estado dice `DESCRIPCION (sin conexión)`, se anuncia con urgencia `Se perdió la conexión con el servidor. Desconéctese y vuelva a conectarse.` y «Solicitar elevación» se deshabilita. No se abre un diálogo por cada operación que falle después: se anuncia.
- **Cerrar la ventana** con conexión abierta: la confirmación de tareas del hito 1 se mantiene; después se cierra la conexión.
- **Sección «Conexión»** (lo que el original muestra en la vista `panel`): un texto de solo lectura con `Conectado a DESCRIPCION.`; si está dentro de un contenedor, ` Las acciones se ejecutan dentro del contenedor NOMBRE.`; si el contenedor se perdió, `El contenedor NOMBRE ya no está en marcha. Pulse «Salir del contenedor» para volver a trabajar en el servidor.`; sin conexión, el texto de conexión perdida. Debajo: `Usuario remoto: USUARIO` y `Privilegios: root` o `Privilegios: usuario normal`. Botones `Solicitar elevación de privilegios` y `Desconectar`, que hacen lo mismo que el menú. Se pone al día con `Sesion::al_cambiar`.

- [ ] **Step 1: Tests y autopruebas que fallan.**
  - Unitarios en `sesion.rs` para lo que es puro: `texto_barra(descripcion, root, activa) -> String` (`ana@srv`, `ana@srv (root)`, `ana@srv (sin conexión)`), `texto_contenedor(Option<&str>) -> String`, `texto_destino(..) -> String` con los cuatro casos de arriba, y `etiqueta_clave(usuario: &str) -> String` (`Contraseña de sudo para ana:` / `Contraseña de sudo para el usuario remoto:`).
  - `panel` no puede levantar el servidor de prueba de `remoto`, así que el flujo conectado se prueba con una `Conexion` real solo a mano (Tarea 9). La autoprueba cubre: sin conexión, `Solicitar elevación` y `Desconectar` están deshabilitadas en el menú; `Sesion::en_fondo` sin conexión entrega `Err(SinSesion)`; `mostrar_error` con `ConexionPerdida` no abre diálogo (no hay ninguno anotado) y lo último anunciado es el texto de conexión perdida; `--prototipo --autoprueba` sigue pasando las pruebas del hito 1.
- [ ] **Step 2:** `cargo test -p panel` y la autoprueba → FALLAN.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4:** `cargo test --workspace`, clippy y `xvfb-run -a target/debug/panel-admin --autoprueba` → limpios, tres veces. Prueba a mano en este entorno contra un `sshd` local si se puede instalar (`apt-get install -y openssh-server`, usuario de prueba con sudo): conectar con contraseña, elevar con clave buena y mala, desconectar, matar `sshd` con la sesión abierta y ver el aviso. Lo que no se pueda probar aquí se dice en el informe final.
- [ ] **Step 5:** Commit: `panel: ventana conectada, elevación, desconexión y pérdida de conexión`.

---

### Task 9: CI, avisos de terceros y guía de prueba

**Files:**
- Create: `docs/pruebas/hito-2-conexion.md`
- Modify: `acerca/TERCEROS.md` (regenerado), `.github/workflows/ci.yml`, `README.md`

- [ ] **Step 1:** `bash empaquetar/terceros.sh` y revisar que aparecen `russh`, `tokio`, `ring`, `keyring` y compañía, todas con licencias de la lista admitida.
- [ ] **Step 2:** CI: el paso «Autoprueba de la interfaz» de los tres trabajos pasa a correr dos veces, `--autoprueba` y `--prototipo --autoprueba`. Las pruebas de `tests/conexion.rs` son solo Unix; las de DPAPI corren en el trabajo de Windows con `cargo test --workspace`, sin cambios.
- [ ] **Step 3:** Guía para el dueño (`docs/pruebas/hito-2-conexion.md`), con un servidor Linux suyo y cada lector:
  1. La pantalla de conexión se lee entera: cada campo con su rótulo y su tipo; al cambiar entre «Contraseña» y «Llave SSH» aparecen los campos que corresponden y el lector no se pierde.
  2. Errores de validación y de conexión: se anuncian y el foco queda en el campo.
  3. Conectar con contraseña; con llave Ed25519, ECDSA y RSA, con y sin frase.
  4. «Recordar»: al volver a abrir, el perfil está, se elige y conecta sin escribir la contraseña. En Windows, un perfil guardado por la versión web sigue sirviendo. Eliminar un perfil.
  5. Llave del servidor: cambiarla en el servidor (`ssh-keygen -A` tras borrar las de `/etc/ssh`) y ver que avisa y pregunta.
  6. Elevar con sudo: contraseña buena, contraseña mala, usuario sin sudo, usuario con `NOPASSWD`.
  7. Desconectar; apagar la red con la sesión abierta y ver que avisa sin colgarse.
  8. En macOS y Linux: dónde quedó la contraseña (Llavero / Secret Service) y qué pasa si el sistema pide permiso para leerla.
- [ ] **Step 4:** README: estado «Hito 2 de 10», enlace a la guía, y `--prototipo`.
- [ ] **Step 5:** Commit y push: `Hito 2: avisos de terceros, CI y guía de prueba`. Comprobar con `gh api repos/agustinm411/unatend/actions/runs?per_page=1` que la ejecución termina en verde en los tres sistemas; si un sistema falla, se corrige aquí.

## Cierre del hito

El hito termina con la CI en verde y la guía de prueba devuelta por el dueño. Lo que este plan no puede comprobar solo y queda para esa prueba: el llavero real de macOS y de Linux, DPAPI con un archivo del original, y cada tipo de llave contra un `sshd` real. Sigue el hito 3 (Servidor: información y discos), que es la primera sección que usa `Sesion::en_fondo` y `como_root`.
