# Prueba del hito 8: bases de datos

Desde este hito, al conectar hay una sección más, «Bases de datos», al
final de la lista. Hace falta un servidor Linux con SSH y MySQL, MariaDB o
PostgreSQL instalado, y un usuario con sudo: todo lo que se le pide al
motor va como root.

Esta prueba se hace al final del desarrollo, junto con las de los demás
hitos. El programa se descarga igual que en el hito 1
(`docs/pruebas/hito-1-accesibilidad.md`, «Cómo obtener el programa»).

## Qué hay en la sección

La sección tiene cinco niveles y se ve uno por vez. Arriba está la ruta:
botones para volver a «Bases de datos» y a la base abierta, y el título
del nivel. El menú «Acciones» tiene las del nivel que se ve. En las
listas, Retroceso sube un nivel y F5 actualiza.

- **Bases**: «Motor de base de datos» (Alt+M), la lista (Alt+B) y «Crear
  base de datos…» (Alt+R), «Abrir» (Alt+I; Intro), «Eliminar» (Alt+E;
  Supr), «Exportar…» (Alt+P), «Importar…» (Alt+T), «Actualizar» (Alt+U).
  Debajo, al exportar o importar, el panel de la operación, con
  «Cancelar».
- **Tablas** de una base (Alt+T): «Crear tabla…» (Alt+R), «Estructura»
  (Alt+E), «Ver y editar filas» (Alt+V; Intro), «Eliminar tabla» (Alt+M;
  Supr), «Privilegios de la base…» (Alt+P).
- **Estructura** de una tabla: columnas (Alt+M), «Agregar columna…»
  (Alt+G; Insert), «Modificar columna…» (Alt+D; Intro), «Eliminar columna»
  (Alt+E; Supr), «Renombrar tabla…» (Alt+R). Antes de cada cambio se
  muestra el SQL que se va a ejecutar.
- **Filas**: la lista (Alt+F) muestra de a 200; «Mostrar más» (Alt+M)
  agrega el tramo que sigue. «Agregar fila…» (Alt+G; Insert), «Editar
  fila…» (Alt+E; Intro), «Eliminar fila» (Alt+I; Supr). En el diálogo de
  una fila, cada columna tiene su cuadro y una lista «Usar para …» (valor
  escrito, NULL, predeterminado); escribir elige «Valor escrito».
- **Privilegios** sobre la base: «Usuarios del motor» (Alt+U), casillas
  de «Privilegios» (Alt+P), «Crear usuario…» (Alt+R), «Marcar todos»
  (Alt+M), «Desmarcar todos» (Alt+D), «Aplicar cambios» (Alt+B),
  «Actualizar» (Alt+Z).

## Pasos

1. Entrar a la sección: se buscan los motores. Si el servicio está
   detenido, la pantalla lo dice y ofrece «Iniciar servicio» (Alt+V), sin
   abrir un diálogo; hasta entonces solo se puede «Actualizar». Si hace
   falta la contraseña de sudo, el mismo botón dice «Ver bases de datos» y
   la pide al pulsarlo. Si el motor pide la contraseña de su
   root, se la pide una vez; queda en memoria hasta desconectar.
2. Crear una base: el SQL se ve mientras se escribe el nombre. Un nombre
   inválido o repetido se rechaza y el foco vuelve al campo.
3. Abrirla, crear una tabla con dos o tres columnas, abrir «Estructura» y
   agregar, modificar y eliminar una columna, y renombrar la tabla.
4. En «Filas», agregar filas con comillas, saltos de línea y NULL; editar
   una y eliminar otra. La lista conserva la posición.
5. En «Privilegios», crear un usuario, marcar casillas y aplicar: se
   pregunta qué se otorga y qué se quita. Con cambios sin aplicar,
   cambiar de usuario o salir pregunta si descartarlos.
6. Exportar la base (comprimida y sin comprimir; solo estructura) a una
   carpeta de este equipo, y cancelar una exportación grande: no queda
   archivo a medias con el nombre final.
7. Importar el archivo exportado en una base nueva. Un archivo que cambia
   de base (`USE`, `\connect`) se rechaza antes de crear nada; si la
   importación falla o se cancela, la base nueva se elimina.
8. Eliminar la tabla y la base: se pide confirmación.

## Qué observar con el lector de pantalla

- Cada cambio de nivel se anuncia con su título, y el foco queda en la
  lista del nivel.
- Los botones de la ruta se leen con el nombre del nivel al que llevan.
- La lista de casillas de privilegios dice el estado de cada una.
- El diálogo de una fila con muchas columnas se desplaza siguiendo al
  foco.
- El avance de exportar e importar se lee en el panel de la operación.
