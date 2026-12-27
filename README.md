# Panel de Administración

Aplicación de escritorio para administrar servidores Linux por SSH, para
Windows, macOS y Linux. Está hecha para usarse con lector de pantalla y solo
con teclado, además de con la vista.

Licencia: GPL 2 o posterior (GNU General Public License, versión 2 o, a
elección de quien lo use, cualquier versión posterior; `GPL-2.0-or-later`).
El texto está en `LICENSE`. Los binarios incluyen dependencias con licencia
Apache-2.0, que no es compatible con la versión 2 sola: quien los
redistribuya lo hace acogiéndose a la versión 3, una de las posteriores que
la licencia permite.

## Estado

Hito 10 de 10: el programa se conecta por SSH (contraseña o llave), recuerda
credenciales y la llave del servidor, eleva privilegios con sudo y avisa si
se pierde la conexión; muestra la información del sistema, administra los
discos (reconocer cambios, ampliar, montar, desmontar, formatear) y los
archivos del servidor (navegar, subir, descargar, copiar, mover, renombrar,
eliminar, permisos, propietario) con un editor de texto, y administra los usuarios y
grupos (alta, modificación y baja, con vista previa del comando) y los
programas (apt, dnf, yum y pacman: buscar, instalar, desinstalar, purgar y
actualizar, kernel incluido, con simulación previa y salida en vivo), y
comprime y descomprime en el servidor (tar con gzip, bzip2, xz, zstd y otros, 7z, zip y rar, con
contraseña donde el formato la admite, avance y cancelación), y administra
las bases de datos MySQL, MariaDB y PostgreSQL del servidor (bases, tablas,
estructura, filas, usuarios y privilegios, exportar e importar), y
administra los contenedores de Docker (detener, reiniciar, eliminar, entrar
a uno, arrancar un proyecto Compose, crear uno con un asistente, y comprobar
y aplicar actualizaciones de imagen), y configura el correo (Postfix y
Dovecot por pestañas, relays de salida y certificados TLS con certbot, Nginx
Proxy Manager o propios, con vista previa de los cambios, copia de seguridad
y restauración si la configuración nueva no es válida). Están todas las
secciones del programa original. Guías de prueba:
`docs/pruebas/hito-2-conexion.md`, `docs/pruebas/hito-3-servidor.md`,
`docs/pruebas/hito-4-archivos.md`, `docs/pruebas/hito-5-usuarios.md`,
`docs/pruebas/hito-6-programas.md`, `docs/pruebas/hito-7-compresion.md`,
`docs/pruebas/hito-8-bases-de-datos.md`,
`docs/pruebas/hito-9-contenedores.md` y `docs/pruebas/hito-10-correo.md`.

## Estructura

- `crates/nucleo`: lógica sin red ni interfaz.
- `crates/remoto`: conexión, comandos y tareas en segundo plano.
- `crates/panel`: el ejecutable `panel-admin`.
- `referencia/original`: la aplicación original, solo como especificación.
- `docs/superpowers`: diseño y planes.

## Compilar

Hace falta Rust 1.97 o posterior. La primera compilación tarda bastante
porque construye wxWidgets.

- **Windows:** Visual Studio Build Tools (C++) y CMake.
- **macOS:** las herramientas de línea de comandos de Xcode y CMake. Para la
  aplicación universal firmada, compilar los dos destinos y ejecutar
  `empaquetar/macos.sh`, como hace `.github/workflows/ci.yml`.
- **Linux (Debian o Ubuntu):**

  ```bash
  sudo apt-get install -y cmake libclang-dev pkg-config libgtk-3-dev libpng-dev libjpeg-dev libgl1-mesa-dev libglu1-mesa-dev libxkbcommon-dev libexpat1-dev libtiff-dev
  ```

En los tres:

```bash
cargo build --release -p panel
```

El ejecutable queda en `target/release/panel-admin`.

## Comprobaciones

```bash
cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo deny check licenses
```

`panel-admin --autoprueba` recorre la interfaz sola y termina con
`autoprueba ok`.

`panel-admin --prototipo` abre las secciones de ensayo del hito 1, sin
conexión; `--prototipo --autoprueba` las recorre.

Al cambiar dependencias hay que regenerar los avisos de terceros con
`bash empaquetar/terceros.sh` (requiere `cargo-about`).

## Estado

Hito 1 de 10: cimientos y prototipo de interfaz, sin conexión a servidores.
La prueba con lectores de pantalla está en
[`docs/pruebas/hito-1-accesibilidad.md`](docs/pruebas/hito-1-accesibilidad.md).
