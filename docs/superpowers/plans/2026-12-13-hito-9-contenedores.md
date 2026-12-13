# Hito 9: Contenedores y Compose — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Sección «Contenedores»: listar, detener, reiniciar y eliminar contenedores de Docker, entrar y salir de uno, arrancar un proyecto Compose, asistente de Compose completo y comprobar y aplicar actualizaciones de imagen.

**Architecture:** La lógica pura va en `nucleo` (`contenedores`, `compose::{esquema, yaml, formulario}`), lo que necesita JSON o red en `remoto` (`actualizacion`, `docker_hub`, `operaciones::contenedores`) y la interfaz en `panel` (`seccion_contenedores`, `formulario_compose`, `dialogos_contenedores`). Los formularios del asistente se generan a partir de las tablas del esquema: un control por tipo de campo.

**Tech Stack:** Rust 2024, wxdragon 0.9.25, russh, serde_json, ureq 3 + rustls (ring) + verificador de la plataforma.

**Spec:** `docs/superpowers/specs/2026-12-12-panel-escritorio-rust-design.md` (apartados 4, 5 «Contenedores», 6). Original: `referencia/original/logica/contenedores.py`, `compose_esquema.py`, `compose_yaml.py`, `logica/compose_formulario.py`, `logica/actualizacion.py`, `docker_hub.py`, `web/rutas/contenedores.py`, `web/static/js/{contenedores,compose}.js`.

## Global Constraints

- Licencias permitidas (`deny.toml`): MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0. `cargo deny check licenses sources` tiene que pasar.
- Todo se ejecuta en el servidor por `Remoto` (`correr`, `correr_en_vivo`…). Única acción local nueva: las consultas HTTPS a Docker Hub y a la lista de imágenes oficiales (como el original), con agente de usuario genérico y sin datos del usuario.
- Rutas y argumentos citados con `nucleo::shell::citar`, tras `--` donde la herramienta lo admite. Nada de contraseñas en líneas de comando ni en disco.
- Docker se maneja desde el servidor aunque se haya entrado a un contenedor: sus comandos van por `correr_en_servidor`; dentro de un contenedor la sección no gestiona («Está trabajando dentro de un contenedor. Salga de él desde el panel para gestionar los contenedores.»).
- Textos y mensajes: los del original, literales.
- Tiempos: detección 30 s, lista 60 s, detener/reiniciar/eliminar/escribir/validar 60 s, arrancar 1800 s; inspección 60 s, registros 300 s, leer 60 s, compose 120 s, descarga 1800 s, recrear 300 s.
- Accesibilidad (apartado 6): todo control con rótulo, foco gestionado, anuncios por `Contexto::anunciador`, sin atajos que choquen (ventana: a, x, s, c, y, o; PanelTarea: l, n).
- No se usa `cargo fmt` sobre archivos existentes. Sin ganchos de prueba en el código de producción.

## Review Focus

1. Nombres hostiles (contenedor, imagen, ruta con espacios, comillas, `$()`): nunca llegan sin citar a una línea de comando — pruebas en T1, T5 y T6.
2. Docker Hub inalcanzable, lento o con respuesta inválida: el asistente y la comprobación siguen funcionando con un aviso, sin bloquear la interfaz — pruebas en T4 y T6.
3. Recrear un contenedor que no arranca con la imagen nueva: se vuelve al anterior y se dice (códigos 10, 11, 12) — pruebas en T5 y T6.
4. Valores de YAML ambiguos (`22:22`, `yes`, `010`, claves reservadas): salen entre comillas — pruebas en T2.
5. Operación en curso (arranque o actualización): no se lanza otra, ni se cambia de motor, ni se pierde el foco — pruebas en T7.

---

### Task 1: `nucleo::contenedores`

**Files:** Create `crates/nucleo/src/contenedores.rs` (+ `contenedores/tests.rs`); Modify `crates/nucleo/src/lib.rs`.

**Interfaces — Produces:**
- `Motor { clave, etiqueta, binario, version }`, `Motor::descripcion()`, `Motor::gestionable()`; `SIN_MOTORES`, `COMANDO_DETECCION`, `leer_motores(&str) -> Vec<Motor>`.
- `Fila { nombre, imagen, estado, puertos, id }`, `Fila::en_marcha()`, `cmd_listar(&Motor)`, `leer_lista(&str) -> Vec<Fila>`, `resumen(usize) -> String`.
- `Operacion { Detener, Reiniciar, Eliminar }` con `comando(&Motor, id)`, `permitida(&Fila)`, textos (pregunta, título, gerundio, participio, infinitivo).
- `cmd_sugerencias`, `leer_sugerencias -> Sugerencias { imagenes, redes, volumenes }`; `ruta_en_carpeta_propia(ruta, proyecto) -> Option<String>`; `cmd_escribir(ruta, sobrescribir)`, `YA_EXISTE = 3`; `cmd_validar`, `cmd_arrancar`, `cmd_probar_shell`, `sin_shell`, `sin_permiso`, `sin_permiso_compose`, `falta_compose`, `sin_permiso_archivo`, `error_motor(que, &ResultadoComando) -> String`; `partir_imagen(&str) -> (String, String)`.

- [ ] Pruebas primero: una por función, con los textos del original y nombres hostiles citados (`cmd_detener` con `a'b; $(id)`).
- [ ] Implementar portando `logica/contenedores.py` y `docker_hub.partir_imagen`.
- [ ] `cargo test -p nucleo contenedores` → pasa. Commit.

### Task 2: `nucleo::compose::{esquema, yaml}`

**Files:** Create `crates/nucleo/src/compose.rs`, `compose/esquema.rs`, `compose/yaml.rs`, `compose/tests_yaml.rs`, `compose/tests_esquema.rs`.

**Interfaces — Produces:**
- `Valor { Mapa(Vec<(String, Valor)>), Lista(Vec<Valor>), Texto(String), Entero(i64), Decimal(f64), Logico(bool) }` con `obtener(&str)`, `es_vacio()`.
- `Campo { clave: Option<&'static str>, etiqueta, requerido, validar: Option<fn(&str) -> Option<String>>, tipo: Tipo }`, `Tipo { Texto, Entero{minimo,maximo}, Decimal{minimo}, Duracion, Tamano, Opcion{opciones,fuente,editable,entero,octal}, SiNo, Tri, Multiple{opciones,fuente}, ListaTexto{sugerencias,fuente}, Mapa{claves,etiqueta_clave,etiqueta_valor,validar_clave,validar_valor}, Grupo(Vec<Campo>), ListaObjetos{campos,columnas,elemento,dispositivo: bool}, MapaObjetos{campo_nombre: Box<Campo>,campos,columnas,elemento}, Pestanas(Vec<(&'static str, Vec<Campo>)>), PruebaSalud, Imagen }`; `Fuente` (enum de las fuentes del original).
- `proyecto() -> &'static Campo` (el esquema entero, construido una vez con `OnceLock`); validaciones `nombre_proyecto`, `nombre_servicio`, `nombre_variable`, `mac`, `ruta_absoluta`, `ip`, `ipv4`, `ipv6`, `cidr`, `puerto`, `puerto_o_rango`, `expose`.
- `yaml::a_yaml(&Valor) -> String`, `yaml::validar(&Valor) -> Vec<String>`.

- [ ] Pruebas de YAML: cadenas siempre entre comillas dobles (`"22:22"`, `"yes"`, `"010"`), claves reservadas y raras entre comillas, mapas y listas vacíos (`{}`, `[]`), lista de mapas con el guion en la primera línea, escapes de comillas, barra invertida y saltos; `validar` con cada mensaje del original.
- [ ] Pruebas del esquema: 10 pestañas de servicio y 6 de proyecto con sus títulos, validaciones con sus mensajes (IPv4/IPv6/CIDR escritos a mano con `std::net`).
- [ ] Implementar. `cargo test -p nucleo compose` → pasa. Commit.

### Task 3: `nucleo::compose::formulario`

**Files:** Create `crates/nucleo/src/compose/formulario.rs`, `compose/tests_formulario.rs`.

**Interfaces — Produces:**
- `Crudo { Vacio, Texto(String), Logico(bool), Marcadas(Vec<String>), Mapa(BTreeMap<String, Crudo>), Elementos(Vec<Crudo>) }` (número+unidad, prueba e imagen son `Mapa` con las claves del original).
- `SIN_ESPECIFICAR`, `POR_DEFECTO`, `etiqueta_de(&Campo)`, `texto_celda(Option<&Valor>)`, `describir(&Campo) -> Descripcion { campos: Vec<Campo>, columnas: Vec<String>, elemento: String }`, `titulos_columnas`, `convertir_campo`, `convertir_formulario(&[Campo], &Crudo) -> Valor`, `ErrorCampo { mensaje, ruta: Vec<String>, parte: Option<&'static str> }` (la ruta son claves, no números), `validar_formulario`, `validar_elemento(coleccion, crudo, otros) -> Result<Valor, ErrorCampo>`, `celdas`, `nombre_elemento`, `partir_comando(&str) -> Result<Vec<String>, ()>` (el `shlex.split` de POSIX).

- [ ] Pruebas: conversión de cada tipo (octal `0440` → 288, `count` «all» texto y «2» entero, duración sin unidad usa la de defecto, SiNo falso no escribe nada, Tri), imagen con versión duplicada, prueba de salud con comillas sin cerrar, requeridos, límites de entero, nombre repetido «Ya hay un servicio llamado «web».», dispositivos `a:b:rw`, proyecto completo → YAML esperado.
- [ ] Implementar. `cargo test -p nucleo compose` → pasa. Commit.

### Task 4: `remoto::docker_hub` y la dependencia HTTPS

**Files:** Create `crates/remoto/src/docker_hub.rs` (+ `docker_hub/tests.rs`); Modify `crates/remoto/Cargo.toml`, `crates/remoto/src/lib.rs`, `deny.toml`, `about.toml` si hace falta.

**Interfaces — Produces:**
- `Hub::nuevo() -> Hub` (URL reales), `Hub::con_bases(oficiales, etiquetas)` para pruebas; `imagenes_oficiales(&self) -> Result<Vec<String>, String>`, `repositorio_hub(nombre) -> Option<String>`, `etiquetas(&self, nombre) -> Result<Vec<String>, String>` («latest» primero, sin ruido), `digests(&self, repo, etiqueta) -> Result<Vec<String>, String>`; cachés: oficiales para siempre, etiquetas 1 h, digests 5 min; tiempo máximo 15 s; agente «cliente-ssh».

- [ ] Pruebas con un servidor HTTP local de un hilo (`TcpListener`): lista de oficiales, etiquetas ordenadas y filtradas, caché (segunda llamada sin petición), error 404 y JSON inválido → `Err`, `repositorio_hub` (`nginx` → `library/nginx`, `ghcr.io/x/y` → `None`).
- [ ] Implementar con `ureq` (`rustls-no-provider` + `platform-verifier`, proveedor `ring`).
- [ ] `cargo deny check licenses sources` → ok; `cargo test -p remoto docker_hub` → pasa. Commit.

### Task 5: `remoto::actualizacion` (lógica de actualizar imágenes)

**Files:** Create `crates/remoto/src/actualizacion.rs`, `actualizacion/yaml.rs`, `actualizacion/recrear.rs`, `actualizacion/tests.rs`.

**Interfaces — Produces:** el port función por función de `logica/actualizacion.py` sobre `serde_json::Value`: `Referencia`, `referencia`, `clave_ref`, `fuente`, comandos de inspección, `indexar_imagenes`, `analizar -> Analisis`, estados (`Estado { clave, texto, detalle }`), `cmd_consultar_registros`/`leer_registros`, `Origen`, comandos de compose, `buscar_imagen`/`cambiar_imagen`/`archivo_editable`, `argumentos_crear -> Result<(Vec<String>, Vec<String>), NoRecreable>`, `cmd_recrear`, `cmd_descargar`, `cmd_construir`, `huella`, `cmd_eliminar_imagen`, `describir_imagen`; códigos `REC_SIN_DETENER = 10`, `REC_RESTAURADO = 11`, `REC_SIN_RESTAURAR = 12`.

- [ ] Pruebas: referencias (`nginx`, `nginx:1.27`, `ghcr.io/a/b@sha256:…`, puerto en el registro), estados con sus textos, edición de la línea `image:` (comillas, comentario al final, ancla → no editable), `argumentos_crear` con un `docker inspect` de ejemplo (puertos, volúmenes, entorno, reinicio, redes, etiquetas, `--rm` → no recreable), guion de recrear con nombres citados.
- [ ] Implementar. `cargo test -p remoto actualizacion` → pasa. Commit.

### Task 6: `remoto::operaciones::contenedores`

**Files:** Create `crates/remoto/src/operaciones/contenedores.rs`, `contenedores/{compose,actualizar,tests}.rs`; Modify `operaciones/mod.rs`.

**Interfaces — Consumes:** T1–T5, `Remoto`, `Doble`. **Produces:**
- `motores(r) -> Result<Vec<Motor>, ErrorOperacion>` (error `SinMotores`), `Docker { motor, sudo: Cell<bool> }` con `correr(r, argumentos, tiempo)` que repite como root si falta permiso.
- `listar`, `operar(operacion, id) -> String`, `entrar(r, fila) -> Result<Contenedor, …>` / mensajes de entrar y salir, `sugerencias`, `versiones(hub, sugerencias, nombre) -> Versiones { versiones, aviso }`, `guardar_compose(ruta, yaml, sobrescribir) -> Guardado { YaExiste | Hecho }`, `validar_compose -> Validacion { valido, sin_compose, mensaje }`, `arrancar(ruta, root, al_llegar) -> Arranque { ok, estado, falta_permiso }`, `comprobar(hub) -> (BTreeMap<String, Estado>, String)`, `info_actualizacion(id) -> InfoActualizacion`, `actualizar(peticion, al_llegar) -> Actualizado`, `eliminar_imagen`.

- [ ] Pruebas con `Doble`: cada flujo con sus mensajes; repetición con sudo; «Ese contenedor ya no existe. Actualice la lista.»; contenedor sin `sh`; YA_EXISTE; validación sin compose; arranque sin permiso; actualización `run` con restauración (11) y sin restaurar (12); actualización compose con restauración del `.bak`; dentro de un contenedor → `EnContenedor`.
- [ ] Implementar portando `web/rutas/contenedores.py`. `cargo test -p remoto contenedores` → pasa. Commit.

### Task 7: Sección «Contenedores» (lista y acciones)

**Files:** Create `crates/panel/src/seccion_contenedores.rs` (+ `seccion_contenedores/tests.rs`); Modify `main.rs`, `ventana.rs`, `sesion.rs` (salir del contenedor, si falta).

- Motor (rótulo o lista si hay varios), lista con columnas Nombre, Imagen, Estado, Actualización, Puertos, ID; botones en el orden del original; `PanelTarea` para arrancar y actualizar (grupo «contenedores»); disponibilidad como `actualizarDisponibilidad`; confirmaciones y anuncios del original; entrar cambia el destino de la sesión y avisa; «Salir del contenedor» en la sección de conexión.
- [ ] Pruebas puras: `disponibilidad(motor, ocupado, fila) -> Botones`, textos de preguntas, fila de la lista; pasos de autoprueba con la sección sin conexión.
- [ ] Implementar; probar a mano con Docker falso o real si se puede instalar. Commit.

### Task 8: Asistente de Compose

**Files:** Create `crates/panel/src/formulario_compose.rs`, `formulario_compose/{controles,coleccion,tests}.rs`, `crates/panel/src/asistente_compose.rs`.

- Un control por tipo (texto, número+unidad, lista/combinado, casilla, tres estados, casillas múltiples, prueba, imagen con versiones en segundo plano, grupo, pestañas, colección con Añadir/Editar/Duplicar/Quitar y diálogo por elemento); `leer() -> Crudo`, `poner(&Crudo)`, `enfocar(ruta, parte)`; pestaña «Vista previa»; borrador retomable; guardar (carpeta propia, reemplazar, validar, ofrecer arrancar).
- [ ] Pruebas puras: fuentes del contexto, nombre de la copia al duplicar (`web-copia`, `web-copia2`), estado completo ↔ crudo; autoprueba que abre el asistente, añade un servicio y comprueba la vista previa.
- [ ] Implementar. Commit.

### Task 9: Actualizar imagen

**Files:** Create `crates/panel/src/dialogos_contenedores.rs` (+ tests); Modify `seccion_contenedores.rs`.

- Diálogo con descripción, estado, versión (combinado), reconstruir + Dockerfile + contexto + Examinar, forzar, nota de parada, avisos; tarea con salida en vivo; reintento como root; ofrecer eliminar la imagen anterior; «Comprobar actualizaciones» rellena la columna.
- [ ] Pruebas puras: visibilidad de bloques según la información, notas, validación («Elija el Dockerfile…», «Escriba la versión, o deje la actual.»).
- [ ] Implementar. Commit.

### Task 10: Guía de prueba, README y comprobaciones

- [ ] `docs/pruebas/hito-9-contenedores.md`; README «Hito 9 de 10».
- [ ] `cargo test --workspace`, `cargo clippy --workspace --all-targets` (0 avisos), `cargo deny check licenses sources`, autoprueba (`--autoprueba` y `--prototipo --autoprueba`). Commit y push.
