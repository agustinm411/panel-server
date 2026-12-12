# Panel de Administración: versión de escritorio en Rust

Fecha: 2026-12-12. Estado: aprobado por el dueño el 2026-12-12.

Convención: lo marcado **(decidido)** lo dijo el dueño del proyecto; lo
marcado **(propuesta)** es una decisión de quien escribió este documento y
se puede corregir.

## 1. Qué es y por qué

El original (`cliente-ssh`, Python + FastAPI + página web, ~21.000 líneas)
es un panel para administrar servidores Linux por SSH: todo se ejecuta en el
servidor remoto con comandos, y SFTP mueve archivos. Está hecho para usarse
con lector de pantalla y solo con teclado.

Se rehace en Rust con estas condiciones:

- **(decidido)** Interfaz de escritorio, no web.
- **(decidido)** Windows, Linux y macOS.
- **(decidido)** Conserva todas las características del original.
- **(decidido)** La accesibilidad es parte central, no un añadido. También
  la usan personas que ven: tiene que verse bien.
- **(decidido)** Software propietario. Solo se usan librerías cuya licencia
  permite sin duda distribuir un programa cerrado.

## 2. Metas, no-metas y anti-metas

Metas:

- Paridad funcional con el original en todas sus secciones (apartado 5).
- Los mismos comandos remotos, los mismos parseos, las mismas validaciones y
  los mismos textos en español. El original es la especificación de
  comportamiento: ante la duda, manda lo que hace su código.
- Todo se puede hacer solo con teclado y con lector de pantalla (NVDA y JAWS
  en Windows, VoiceOver en macOS, Orca en Linux).
- Aspecto nativo y cuidado en cada sistema, con tema claro y oscuro y
  respetando el tamaño de letra del sistema.

No-metas:

- Lo que el original tiene solo por ser web **(propuesta)**: cuentas para
  entrar a la web y su subcomando `usuarios`, modo `--red`, HTTPS y
  certificado autofirmado, cookies, vencimiento de sesión por inactividad,
  protección contra DNS rebinding, cabeceras de seguridad, y el empaquetado
  de descargas en zip para el navegador.
- Instaladores, firma de código y actualización automática.
- Otros idiomas además del español.
- Funciones nuevas que el original no tiene.

Anti-metas (lo haría fallar aunque funcione):

- Controles dibujados a mano que el lector de pantalla no entienda.
- Una acción que solo se alcance con el ratón.
- Una dependencia con licencia GPL, LGPL enlazada estáticamente, AGPL, o de
  licencia dudosa.
- Que el programa ejecute algo en la máquina local que en el original corría
  en el servidor, o al revés.

## 3. Formas de construirlo

1. **wxWidgets mediante `wxdragon` — elegida.** Controles nativos de cada
   sistema (Win32, Cocoa, GTK), que es lo que mejor leen los lectores de
   pantalla y lo que da aspecto nativo. `wxdragon` 0.9.25 es MIT/Apache y la
   licencia de wxWidgets permite expresamente binarios cerrados. Trae los
   controles necesarios (listas virtuales, DataView, árbol, cuadernos,
   diálogos estándar, `accessible`). Contras: el binding es joven y compilar
   pide toolchain de C++ con CMake.
2. **egui + AccessKit.** Rust puro y compilación simple, pero los controles
   son dibujados y tablas, listas largas y edición de texto se leen peor.
   Descartada porque la accesibilidad es central.
3. **Interfaz nativa por plataforma.** Triple trabajo y GTK es LGPL.
   Descartada.
4. **Ventana con webview (Tauri).** Reusaría la página actual, pero sigue
   siendo interfaz web. Descartada por pedido expreso.

El dueño confirmó que la accesibilidad es prioritaria y que el diseño visual
importa; eso lleva a la opción 1.

## 4. Arquitectura

Un workspace de Cargo con tres crates **(propuesta)**:

- `nucleo`: sin red ni interfaz. Arma comandos, lee respuestas, valida y
  redacta textos. Es el port de los módulos de la raíz del original
  (`compresores`, `paquetes`, `motores_bd`, `compose_esquema`,
  `compose_yaml`, `correo_esquema`, `formatos_correo`, `certificados`,
  `edicion`) y de `logica/` en lo que no toca la red. Aquí van los tests.
- `remoto`: la conexión. SSH y SFTP, ejecución de comandos (normal, en vivo
  por líneas, binaria, con sudo), trabajo dentro de un contenedor
  (`docker exec`), SFTP imitado dentro de un contenedor, transferencias,
  tareas en segundo plano, credenciales guardadas, consultas a Docker Hub.
  Port de `command`, `transferencia`, `sftp_contenedor`, `credenciales`,
  `docker_hub`, `logica/conexion`, `web/sesiones.Conexion` y `web/tareas`.
- `panel`: el ejecutable, con la interfaz en `wxdragon`. Reemplaza a
  `web/rutas/*` y a `web/static/*`: lo que en el original se repartía entre
  la ruta HTTP y el JavaScript de la página queda aquí, llamando a `nucleo`
  y `remoto`.

Reglas que se conservan del original:

- Un único punto de ejecución remota (`Conexion::correr` y sus variantes).
  Ninguna sección sabe si trabaja en el servidor o dentro de un contenedor.
- La interfaz nunca arma un comando ni SQL: manda valores y `nucleo` arma.
- Antes de operar se vuelve a leer el estado del servidor; lo que muestra la
  pantalla solo indica qué se eligió.
- Si una operación necesita root y la sesión no está elevada, se pide la
  contraseña de sudo, se eleva y se repite. La contraseña vive solo en
  memoria y se olvida al desconectar o al perderse la conexión.
- La caché (lista de paquetes, motores de BD…) es de la conexión y muere con
  ella.

Hilos: la interfaz corre en el hilo principal y nunca espera a la red. Cada
petición remota va a un hilo de trabajo y su resultado vuelve al hilo de la
interfaz. Las operaciones largas son **tareas**, como en el original: un
grupo admite una sola tarea a la vez, guardan hasta 5.000 líneas de salida,
informan avance, algunas se cancelan, y siguen corriendo aunque se cambie de
pantalla; al volver se retoma lo que haya. Ya no hay sondeo: la tarea avisa
a la interfaz.

### Librerías (todas de licencia permisiva) **(propuesta)**

| Para | Crate | Licencia |
|---|---|---|
| Interfaz | `wxdragon` (wxWidgets) | MIT/Apache; wxWindows Library Licence |
| SSH y SFTP | `russh`, `russh-sftp` | Apache-2.0 |
| Asíncrono para russh | `tokio` | MIT |
| JSON | `serde`, `serde_json` | MIT/Apache |
| HTTPS a Docker Hub | `ureq` + `rustls` | MIT/Apache/ISC |
| Almacén de secretos (macOS, Linux) | `keyring` | MIT/Apache |
| DPAPI (Windows) | `windows-sys` | MIT/Apache |

El constructor puede sumar otras solo si son MIT, Apache-2.0, BSD, ISC, Zlib
o equivalentes. `cargo-deny` lo verifica en CI y se genera un archivo con los
avisos de terceros para distribuir junto al programa. El YAML de Compose se
sigue escribiendo con el generador propio del original.

## 5. Características a conservar

Cada punto remite al código del original, que es la especificación.

- **Conexión**: servidor, puerto, usuario; contraseña o llave privada
  (Ed25519, ECDSA, RSA) con frase de paso; sin usar el agente ni `~/.ssh`;
  keepalive de 30 s; tiempo máximo de conexión de 20 s. Perfiles guardados
  identificados por `usuario@servidor[:puerto]`, con guardar, elegir y
  eliminar.
- **Elevación de privilegios** con sudo, con o sin contraseña.
- **Usuarios y grupos**: listas, alta, modificación y baja, con vista previa
  del comando (`logica/usuarios`, `logica/formularios_cuentas`).
- **Programas**: apt, dnf, yum y pacman; lista con búsqueda y filtro,
  detalles, instalar, desinstalar, purgar, simulación previa, paquetes
  críticos, salida en vivo (`paquetes`, `logica/programas`).
- **Archivos**: navegar, subir archivos y carpetas, descargar, copiar,
  cortar, pegar, eliminar, permisos, propietario, tamaño de carpetas,
  comprobación previa de permisos, reintento como root, editor de texto
  (hasta 2 MiB) con detección de cambios ajenos al guardar, y los atajos del
  original (`logica/archivos`, `logica/listado`, `logica/permisos`,
  `edicion`, `transferencia`).
- **Bases de datos**: MySQL/MariaDB y PostgreSQL; iniciar el servicio,
  contraseña del motor, bases (crear, eliminar, exportar, importar), tablas,
  estructura y columnas, filas (ver por tramos, agregar, editar, eliminar),
  usuarios del motor y privilegios (`motores_bd`, `logica/bases_datos`,
  `tablas_bd`, `filas_bd`, `privilegios_bd`).
- **Correo**: configuración de Postfix y Dovecot por pestañas, relays,
  vista previa de cambios, aplicar con restauración si falla, certificados
  con certbot (HTTP y proveedores DNS), renovación por cron
  (`correo_esquema`, `formatos_correo`, `certificados`, `logica/correo`,
  `logica/certificados`).
- **Compresión**: comprimir y descomprimir en el servidor con todos los
  formatos y parámetros del original, detección de herramientas, aviso de
  memoria, avance con porcentaje y tiempo restante, cancelación
  (`compresores`, `logica/compresion`).
- **Contenedores**: Docker y Podman; listar, detener, reiniciar, eliminar,
  entrar y salir de un contenedor (todas las secciones pasan a trabajar
  dentro), arrancar un proyecto, asistente de Compose completo con
  sugerencias de imágenes oficiales y etiquetas, comprobar y aplicar
  actualizaciones de imagen, eliminar la imagen anterior
  (`logica/contenedores`, `compose_esquema`, `compose_yaml`,
  `logica/compose_formulario`, `logica/actualizacion`, `docker_hub`).
- **Servidor**: información del sistema y administración de discos
  (reconocer cambios, ampliar, montar con fstab, desmontar, formatear con
  confirmación reforzada) (`logica/servidor`, `logica/discos`).

### Lo que cambia al pasar a escritorio **(propuesta)**

- Los perfiles guardados se ofrecen siempre; ya no hay distinción entre
  navegador local y remoto.
- La llave privada siempre se elige como archivo del disco local.
- Subir, descargar, exportar e importar usan los diálogos de archivos del
  sistema. Varias descargas o una carpeta van directo a la carpeta elegida,
  sin zip.
- **Contraseñas guardadas**: en Windows se conserva DPAPI y el mismo archivo
  del original, de modo que los perfiles ya guardados siguen sirviendo. En
  macOS va al Llavero y en Linux a Secret Service. Si el sistema no tiene
  almacén, el perfil se guarda sin contraseña, como hace el original cuando
  DPAPI no está.
- **Llave del servidor**: el original acepta cualquier llave de host sin
  avisar. Aquí se recuerda la huella la primera vez y, si cambia, se avisa y
  se pregunta antes de conectar. Es la única adición de comportamiento, por
  seguridad.

## 6. Interfaz

Una ventana principal **(propuesta)**:

```
+---------------------------------------------------------------+
| Archivo  Conexión  Sección  Acciones  Ayuda                    |
+----------------+----------------------------------------------+
| Usuarios       |  Administrador de archivos                   |
| Programas      |  Ruta: [/var/www____________________] [Ir]   |
| Archivos     < |  +----------------------------------------+  |
| Bases de datos |  | Nombre     Tamaño  Permisos  Dueño ...  |  |
| Correo         |  | ..                                      |  |
| Compresión     |  | html/              drwxr-xr-x root      |  |
| Contenedores   |  +----------------------------------------+  |
| Servidor       |  [Subir…] [Descargar] [Copiar] [Pegar] ...   |
+----------------+----------------------------------------------+
| root@servidor · contenedor: ninguno · Listo                    |
+---------------------------------------------------------------+
```

- Al abrir se muestra la pantalla de conexión; al conectar, la ventana con
  la lista de secciones a la izquierda y la sección elegida a la derecha.
- La barra de menús repite todas las acciones de la sección activa con sus
  atajos. Es la forma más cómoda de descubrirlas con lector de pantalla y da
  a quien ve un lugar donde encontrarlo todo.
- Los atajos del original se conservan (F5, Supr, Ctrl+C/X/V, Ctrl+U,
  Ctrl+Mayús+U, Ctrl+D, Ctrl+S, Insert, Retroceso para subir un nivel).
- Bases de datos conserva su navegación por niveles (motor → base → tabla →
  estructura, filas o privilegios) con una ruta de migas.
- Las operaciones largas muestran su panel de tarea con la salida en un
  cuadro de solo lectura, el avance y Cancelar.

Reglas de accesibilidad (obligatorias):

- Solo controles nativos. Cada control tiene etiqueta o nombre accesible.
- Orden de tabulación lógico; al cambiar de pantalla el foco va al primer
  control útil y el título de la ventana dice dónde se está.
- Los cambios de estado («Conectado», avance de una tarea, errores) se
  anuncian sin mover el foco. La técnica concreta puede variar por sistema
  y se valida en el primer hito.
- Los diálogos atrapan el foco, Escape cancela y Enter acepta.
- Las confirmaciones de operaciones destructivas dicen exactamente qué se va
  a hacer, con el mismo texto del original.
- Nada depende solo del color, la posición o la sangría.

Reglas visuales:

- Colores, fuentes y controles del sistema; tema claro y oscuro.
- Márgenes y separaciones uniformes, definidos una sola vez.
- Las ventanas se redimensionan y recuerdan tamaño y posición.

## 7. Pruebas y entrega

- `nucleo` lleva tests unitarios. Se portan los cinco archivos de tests del
  original y se agregan para cada parseo y armado de comando.
- `remoto` se prueba contra un servidor SSH de prueba local donde se pueda.
- La interfaz se prueba a mano. En el entorno de desarrollo solo se puede
  ejecutar la versión de Linux; **Windows y macOS, y los lectores de
  pantalla, los prueba el dueño**.
- GitHub Actions compila y prueba en los tres sistemas y deja los
  ejecutables como artefactos para esas pruebas.
- Entrega: un ejecutable por sistema (en macOS, un `.app`).

## 8. Orden de trabajo **(propuesta)**

1. Esqueleto del workspace, CI en los tres sistemas, control de licencias, y
   una ventana mínima con lista, tabla, diálogo y anuncio de estado. Sirve
   para que el dueño confirme con sus lectores de pantalla que wxdragon
   cumple antes de invertir en el resto. Si no cumple, se vuelve a este
   documento.
2. `remoto`: conexión, comandos, sudo, tareas, credenciales. Pantalla de
   conexión y elevación.
3. Servidor: información y discos.
4. Archivos y editor.
5. Usuarios y grupos.
6. Programas.
7. Compresión.
8. Bases de datos.
9. Contenedores y Compose.
10. Correo y certificados.

Cada sección se entrega completa (núcleo, tests e interfaz) antes de pasar a
la siguiente.

## 9. Otras decisiones **(propuesta)**

- **Código original en el repositorio**: se guarda en `referencia/original/`
  mientras dure el port, porque es la especificación y el entorno de trabajo
  no conserva archivos entre sesiones. Se quita al terminar.
- **Licencia del repositorio**: el `LICENSE` actual es GPL v2 y contradice
  el código cerrado. Se reemplaza por un aviso de software propietario; el
  texto legal definitivo lo pone el dueño.
- **Nombre**: el programa se sigue llamando «Panel de Administración» y el
  ejecutable `panel-admin`.
- **Datos del programa**: en la carpeta de configuración de cada sistema
  (`%APPDATA%` en Windows, como el original).
- **Cerrar con una tarea en curso**: en el original las tareas sobreviven a
  cerrar la pestaña; aquí cerrar el programa corta la conexión. Si hay una
  tarea corriendo, al cerrar se avisa cuál es y se pide confirmación. No hay
  ejecución en segundo plano ni icono de bandeja.
- **Plataformas de los ejecutables**: Windows 10 o posterior en x64; macOS 11
  o posterior, binario universal (Intel y Apple Silicon) con firma ad-hoc;
  Linux x86_64 con GTK 3, en X11 y Wayland.
- **Mientras se valida el hito 1**: `nucleo` y `remoto` no dependen de la
  interfaz y avanzan en paralelo. `panel` no crece hasta tener el visto
  bueno. Si un solo sistema falla en un control concreto, se busca un
  control alternativo para ese caso; si falla de forma general, se vuelve a
  este documento.

## 10. Origen del código y licencias

**(decidido)** El original fue generado en gran parte por IA siguiendo
instrucciones del dueño. Si alguna parte resulta estar bajo GPL u otra
licencia que impida el código cerrado, esa función se rehace desde cero.

Revisión hecha el 2026-12-12 sobre todo el original:

- No hay avisos de copyright ni de licencia, ni cabeceras SPDX, ni
  atribuciones a terceros en ningún archivo.
- No hay librerías de terceros copiadas dentro del proyecto: el JavaScript
  y el CSS son propios, sin archivos minificados ni carpetas de proveedores.
- Dependencias de Python: `paramiko` es LGPL-2.1; `cryptography`, `fastapi`,
  `uvicorn` y `python-multipart` son permisivas. Ninguna pasa a la versión
  en Rust, así que la LGPL de `paramiko` no la alcanza.

Límite de esta revisión: confirma que no hay código de terceros
identificable, no puede demostrar que ningún fragmento generado se parezca a
uno ajeno. Por eso el port es una reimplementación del comportamiento en
otro lenguaje y no una copia. Regla durante el trabajo: si un fragmento
parece venir de un proyecto conocido, se reescribe a partir de la
documentación de la herramienta que maneja (por ejemplo, el manual de
`postconf` o de `lsblk`) y no del original.

**(decidido)** Lectores de pantalla con los que prueba el dueño y que tienen
que funcionar: NVDA, JAWS, VoiceOver y Orca.

## 11. Queda a criterio de quien construya

- La estructura interna de módulos de cada crate.
- Qué control de wxWidgets usar para cada lista o formulario, mientras
  cumpla las reglas del apartado 6.
- Cómo se generan los formularios declarativos (Compose, correo, cuentas) a
  partir de sus tablas de campos.
- Cómo se comunica cada hilo de trabajo con la interfaz.
