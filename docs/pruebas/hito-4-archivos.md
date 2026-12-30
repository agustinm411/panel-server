# Prueba del hito 4: archivos y editor

Desde este hito, al conectar hay una sección más, «Archivos»: el
administrador de archivos del servidor, con su editor de texto. Además, el
diálogo «Montar» de los discos tiene el botón «Examinar…». Hace falta un
servidor Linux con SSH y un usuario con `sudo`; conviene una carpeta de
prueba que se pueda llenar y borrar.

Esta prueba se hace al final del desarrollo, junto con las de los demás
hitos. El programa se descarga igual que en el hito 1
(`docs/pruebas/hito-1-accesibilidad.md`, «Cómo obtener el programa»).

## Qué hay en la sección

**La lista**

- «Ruta» (Alt+U): se escribe una carpeta y con Intro (o el botón «Ir») se
  abre.
- La tabla «Contenido de …» (Alt+E): nombre, tipo, tamaño, permisos,
  propietario, grupo y fecha. La primera fila, «..», es la carpeta
  contenedora. El tamaño de las carpetas dice «Calculando…» hasta que
  llega. Se eligen varias filas con Mayúsculas o Control, como en
  cualquier lista.
- Intro sobre una carpeta entra en ella; sobre un archivo, lo abre en el
  editor. Retroceso sube un nivel. Control+C copia, Control+X corta,
  Control+V pega en la carpeta abierta, F2 renombra, Supr elimina.
- Botones, entre la ruta y la tabla: Subir nivel (Alt+V), Actualizar
  (Alt+Z, F5), Subir archivos… (Alt+B, Control+U), Descargar… (Alt+D,
  Control+D), Pegar (Alt+G), Renombrar… (Alt+M, F2), Eliminar (Alt+I,
  Supr) y Permisos… (Alt+R).
- Subir carpeta… (Control+Mayúsculas+U), Copiar, Cortar, Propietario…,
  Comprimir… y Descomprimir… no tienen botón: están en el menú «Acciones»
  y en el contextual. Los dos menús separan las acciones en grupos.
- Menú contextual: con el foco en la tabla, la tecla Aplicaciones (o
  Mayúsculas+F10, o el botón derecho del ratón) abre un menú con las
  mismas acciones del menú «Acciones», cada una con su tecla. Lo elegido
  actúa sobre las filas elegidas; Escape lo cierra y el foco sigue en la
  tabla.
  Todos están también en el menú «Acciones».
- Debajo, solo mientras hay una transferencia, su panel: título, avance,
  «Salida de la operación» (Alt+L) y «Cancelar» (Alt+N). Si sale bien se
  oculta solo; si falla o se cancela queda hasta pulsar «Cerrar panel».

**El editor**

- Reemplaza a la lista mientras hay un archivo abierto: «Ruta: …», el
  cuadro «Contenido de NOMBRE» (Alt+T), «Guardar» (Alt+G, Control+S) y
  «Cerrar» (Alt+E). Escape no cierra.
- Abre archivos de texto UTF-8 de hasta 2 MiB. Conserva los saltos de
  línea de Windows y la marca de orden de bytes.
- Con un archivo abierto, el menú «Acciones» tiene solo las del editor:
  «Guardar archivo» (Control+S), «Ir al texto (Alt+T)» y «Cerrar archivo
  (Alt+E)». Al cerrarlo vuelven las de la lista.

## Qué probar, con cada lector

Anotar en cada punto: bien, o qué se oyó y qué se esperaba.

1. **Entrar.** Al entrar a «Archivos» se anuncia «N elementos en
   /home/USUARIO». Recorrer la tabla con las flechas: cada fila se lee
   con sus columnas.
2. **Navegar.** Intro en una carpeta: se anuncia el recuento de la nueva.
   Retroceso: se vuelve y queda elegida la carpeta de la que se salió.
   Escribir una ruta que no existe: un diálogo dice el error y la ruta
   vuelve a ser la que se ve.
3. **Sin permiso.** Abrir `/root`: se pregunta «¿Desea reintentarlo con
   privilegios de root?». Con «Cancelar» no cambia nada; con «Usar root»
   pide la contraseña de sudo y la lista.
4. **Copiar, cortar y pegar.** Elegir dos archivos, Control+C («2
   elementos copiados…»), entrar a otra carpeta, Control+V («Copiando…» y
   el resultado). Lo mismo con Control+X.
   **Renombrar.** F2 sobre un archivo o una carpeta: se pide «Nuevo
   nombre:» con el actual escrito. Al aceptar se anuncia «Se renombró 'A'
   a 'B'» y queda elegido con su nombre nuevo. Con un nombre que ya existe,
   vacío o con «/», se dice por qué no y se vuelve a preguntar. Con dos
   elementos elegidos, un diálogo pide elegir uno solo.
5. **Eliminar.** Supr sobre uno o varios: la confirmación dice el nombre
   o cuántos son, y que no se puede deshacer (el botón por omisión es
   Cancelar). Al terminar se anuncia cuántos se eliminaron.
6. **Sin selección.** Con solo «..» elegido, «Copiar»: un diálogo dice
   «Seleccione al menos un archivo o carpeta».
7. **Permisos.** Sobre un archivo: doce casillas (lectura, escritura,
   ejecución para dueño, grupo y otros, más las tres especiales), cada una
   con su tecla de acceso; el campo del modo se actualiza al marcar. Sobre
   una carpeta aparece «Aplicar también al contenido de las carpetas».
8. **Propietario.** Dos cuadros combinados con los usuarios y los grupos
   del servidor; siempre va como root (pide la contraseña si hace falta).
9. **Subir.** Control+U, elegir dos archivos de este equipo: se anuncia el
   avance cada pocos segundos y al final «Se subieron…»; la lista se
   vuelve a leer. Si alguno ya existe en el servidor, se pregunta antes de
   reemplazarlo. Control+Mayúsculas+U con una carpeta que tenga
   subcarpetas, una de ellas vacía: en el servidor queda igual.
10. **Descargar.** Elegir un archivo y una carpeta, Control+D, elegir una
    carpeta de este equipo. Si ya existe algo con ese nombre, se pregunta.
    Si algo no se pudo bajar (un enlace roto, un nombre que este sistema
    no admite), al final un diálogo lista lo omitido y por qué.
11. **Cancelar.** Durante una transferencia larga, «Cancelar» (Alt+N): se
    anuncia «Transferencia cancelada. Puede haber quedado contenido a
    medio copiar.» y la lista se vuelve a leer.
12. **Editor.** Intro sobre un archivo de texto: «Abriendo el archivo…» y
    «Se abrió 'NOMBRE'. Control+S guarda en el servidor.», con el cursor al
    principio. Escribir y Control+S: «Guardando…» y «Se guardó 'NOMBRE' en
    el servidor.». Abrir el menú «Acciones»: están las tres acciones del
    editor y cada una hace lo suyo. Tras «Cerrar archivo», el menú vuelve a
    tener las de la lista.
13. **Archivo que no es texto.** Intro sobre una imagen o un binario: un
    diálogo dice que no es de texto y se sigue en la lista. Lo mismo con
    uno de más de 2 MiB.
14. **Conflicto.** Con un archivo abierto, cambiarlo en el servidor desde
    otra terminal y guardar: se pregunta si se pisa. Con «Cancelar» se
    anuncia que los cambios siguen en el editor.
15. **Archivo de root.** Abrir uno que el usuario puede leer y no
    escribir (por ejemplo una copia de `/etc/hosts` en una carpeta de
    prueba), cambiarlo y guardar: se pregunta si se guarda como root; los
    guardados siguientes ya no preguntan. El dueño y los permisos del
    archivo quedan como estaban.
16. **Cambios sin guardar.** Con cambios sin guardar: «Cerrar», pasar a
    otra sección, «Desconectar» y cerrar la ventana preguntan «'NOMBRE'
    tiene cambios sin guardar…». Con «Cancelar» se sigue en el editor y la
    pestaña «Archivos» sigue elegida. Con «Guardar» se guarda y después se
    hace lo pedido; si no se puede guardar, se sigue en el editor. Mientras
    hay cambios, el rótulo del texto dice «(sin guardar)».
17. **Volver al editor.** Con un archivo abierto y sin cambios, pasar a
    otra sección y volver: el editor sigue ahí y F6 lleva el foco al texto.
18. **Examinar… en Montar.** En «Discos», «Montar» sobre
    una partición con formato y sin montar: «Examinar…» (Alt+X) abre
    «Elegir la carpeta donde montar». Se navega igual que en la sección
    (Intro entra en una carpeta, Intro en «Ruta» va a lo escrito);
    «Aceptar» pone la carpeta abierta en el campo. Escape cancela solo el
    selector.

## Para quien ve

- La tabla y los seis botones no se superponen al achicar la ventana: los
  botones pasan al renglón siguiente.
- El editor usa una letra de ancho fijo y no parte las líneas largas.
- El diálogo «Examinar…» se puede agrandar.

## Lo que todavía no está

- «Comprimir» y «Extraer» llegan con el hito 7.
- Un archivo que solo root puede leer no se abre en el editor: hay que
  descargarlo (la descarga sí ofrece usar root).
- La descarga no muestra porcentaje: dice cuánto lleva y qué archivo va.
