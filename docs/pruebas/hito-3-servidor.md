# Prueba del hito 3: información del sistema y discos

Desde este hito, al conectar hay dos secciones más: «Información del
sistema» y «Administración de discos». Hace falta un servidor Linux con
SSH y un usuario con `sudo`. Para las operaciones de discos conviene una
máquina de prueba con un disco extra que se pueda borrar.

Esta prueba se hace al final del desarrollo, junto con las de los demás
hitos. El programa se descarga igual que en el hito 1
(`docs/pruebas/hito-1-accesibilidad.md`, «Cómo obtener el programa»).

## Qué hay en cada sección

**Información del sistema**

- Un cuadro de solo lectura, «Información del sistema» (Alt+I), con el
  sistema operativo, la actividad, el procesador, la memoria RAM, la swap y
  el disco raíz. Se recorre con las flechas, línea por línea.
- «Actualizar» (Alt+U, o F5). También está en el menú «Acciones».
- Se lee sola al entrar a la sección.

**Administración de discos**

- Botones: Actualizar (Alt+U, F5), Reconocer cambios (Alt+R), Ampliar
  (Alt+P), Montar (Alt+M), Desmontar (Alt+D), Formatear (Alt+F). Todos
  están también en el menú «Acciones».
- La tabla «Discos y particiones» (Alt+I): dispositivo, tipo, tamaño,
  sistema de archivos, dónde está montado, uso, espacio libre detrás y
  etiqueta. Una partición dice de qué disco es («/dev/sda1, de /dev/sda»).
- Debajo de la tabla, un texto que dice qué no se puede hacer con la fila
  elegida y por qué. Se anuncia al cambiar de fila.
- El panel de la operación: título, resumen, «Salida de la operación»
  (Alt+L) con lo que respondió el servidor.

## Qué probar, con cada lector

Anotar en cada punto: bien, o qué se oyó y qué se esperaba.

1. **Información del sistema.** Entrar a la sección: se anuncia
   «Obteniendo la información del sistema…» y luego «Información del
   sistema actualizada.». Leer el cuadro línea por línea. Pulsar F5 con
   el foco en el cuadro: el foco no se mueve.
2. **Tabla de discos.** Entrar: se anuncia «Leyendo los discos…» y luego
   cuántos hay. Recorrer la tabla con las flechas: cada fila se lee con
   sus columnas y, al elegirla, se anuncia qué no se puede hacer y por qué.
   Los botones que no corresponden a la fila quedan deshabilitados.
3. **Menú «Acciones».** Pedir desde el menú una acción que no corresponde
   a la fila (por ejemplo, Desmontar algo que no está montado): no pasa
   nada y se anuncia el motivo.
4. **Reconocer cambios.** Pide la contraseña de sudo si hace falta. Al
   terminar dice qué cambió, o que no cambió nada, en un mensaje y en el
   panel de la operación.
5. **Montar.** Sobre una partición con sistema de archivos y sin montar.
   El diálogo dice qué dispositivo es; el campo de la carpeta ya trae una
   propuesta; las dos casillas se leen con su estado. Probar una carpeta
   inválida (`/etc/algo`, `/mnt/mis datos`): se explica y el diálogo se
   vuelve a abrir con lo escrito. Con una carpeta válida se muestran los
   comandos que se van a ejecutar; «Cancelar» es el botón por omisión.
6. **Desmontar.** Pregunta antes; «Cancelar» es el botón por omisión. Si
   el dispositivo figura en `/etc/fstab` hay una casilla para quitarlo.
   Con una terminal parada dentro de la carpeta: dice que está en uso y
   qué programas la usan.
7. **Ampliar.** En una máquina virtual, agrandar el disco desde la consola
   del proveedor, pulsar «Reconocer cambios», elegir la partición y
   «Ampliar». Se muestran los comandos; al aceptar, la salida va
   apareciendo en el panel y al terminar se anuncia cómo salió y se abre
   un diálogo con la salida completa.
8. **Formatear.** Solo sobre un disco de prueba. El diálogo avisa que se
   borra todo. «Continuar» no se habilita hasta escribir el nombre del
   dispositivo (por ejemplo `sdb`). Al cambiar el sistema de archivos
   cambia el límite de la etiqueta que dice el rótulo. Luego se muestran
   los comandos y, al aceptar, corre como en «Ampliar».
9. **Lo que no se deja.** Formatear o desmontar el disco del sistema, o
   algo montado: el botón queda deshabilitado y el detalle dice por qué.
10. **Conexión perdida.** Con la sección de discos abierta, cortar la red
    del servidor: se anuncia, los botones se deshabilitan y el detalle dice
    que se perdió la conexión.

11. **`/etc/fstab` sin salto de línea final.** En una máquina virtual,
    dejar el archivo sin el salto final (`printf '%s' "$(cat /etc/fstab)"
    > /etc/fstab`, como root). La tabla se sigue leyendo bien y los
    botones siguen disponibles. Montar algo con «al arrancar»: la línea
    nueva queda en su propio renglón.
12. **Quitar una línea del medio de `/etc/fstab`.** Desmontar, con la
    casilla marcada, algo cuya línea no sea la última. Revisar el archivo:
    las demás líneas quedan iguales, termina en salto de línea y hay una
    copia con fecha al lado.

Montar, desmontar, ampliar y formatear se probaron contra un servidor
simulado, no contra discos de verdad: los puntos 5 a 8, 11 y 12 hay que
hacerlos en una máquina virtual que se pueda perder.

## Lo que todavía no está

- En «Montar» no hay botón «Examinar…»: el selector de carpetas del
  servidor llega con el hito 4 (Archivos).
- Dentro de un contenedor la información es la del contenedor y los discos
  no se administran: se podrá probar cuando exista el hito 9.
