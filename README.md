# Panel de Administración

Aplicación de escritorio para administrar servidores Linux por SSH, para
Windows, macOS y Linux. Está hecha para usarse con lector de pantalla y solo
con teclado, además de con la vista.

Software propietario. El archivo `LICENSE` es un aviso provisional: el texto
legal definitivo lo pone el titular.

## Estructura

- `crates/nucleo`: lógica sin red ni interfaz.
- `crates/remoto`: conexión, comandos y tareas en segundo plano.
- `crates/panel`: el ejecutable `panel-admin`.
- `referencia/original`: la aplicación original, solo como especificación.
- `docs/superpowers`: diseño y planes.
