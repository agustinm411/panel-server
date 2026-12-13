# Prueba del hito 7: compresión

Se comprime y se descomprime desde «Archivos»: con lo elegido en la tabla,
«Comprimir…» o «Descomprimir…» del menú «Acciones» (o del menú contextual,
con la tecla Aplicaciones) abre un diálogo con el formulario. Hace falta un
servidor Linux con SSH y alguna herramienta de compresión (tar con gzip, xz
o zstd, 7-Zip, zip y unzip, rar o unrar).

Esta prueba se hace al final del desarrollo, junto con las de los demás
hitos. El programa se descarga igual que en el hito 1
(`docs/pruebas/hito-1-accesibilidad.md`, «Cómo obtener el programa»).

## Qué hay en el diálogo

Se abre después de averiguar qué herramientas tiene el servidor (se
anuncia «Buscando las herramientas de compresión del servidor…»). Su
título es «Comprimir» o «Descomprimir».

- «Formato» (Alt+F): solo los formatos que el servidor puede usar. Al
  descomprimir, se reconoce solo.
- «Elementos a comprimir» (Alt+E): lo que estaba elegido en Archivos, con
  «Agregar…» (Alt+G) para sumar elementos de cualquier carpeta, «Quitar»
  (Alt+Q; en la lista, Supr) y «Limpiar» (Alt+M). Al descomprimir es
  «Archivo a descomprimir», con «Elegir el archivo…» (Alt+G) para cambiarlo.
- «Destino» (Alt+D) y «Examinar…» (Alt+R). El destino se propone solo
  mientras no se escriba otro.
- «Parámetros del formato»: cambian con el formato (nivel, hilos,
  diccionario, volúmenes…). La ayuda de cada uno se ve debajo mientras
  tiene el foco, y el lector de pantalla la recibe como descripción.
- «Proteger con contraseña» o «El archivo tiene contraseña» (Alt+T),
  «Contraseña del archivo» (Alt+H) y «Repetir la contraseña» (Alt+I): solo
  en los formatos que la admiten (7z, zip con 7-Zip, rar).
- «Vista previa del comando» (Alt+V): el comando que se va a ejecutar. La
  contraseña no aparece nunca: la herramienta la recibe por su entrada.
  Debajo, la memoria que va a necesitar la compresión.
- «Ejecutar» (Alt+J) y «Cancelar» (Escape).

Si el formulario no cabe en el diálogo, se desplaza solo hasta el control
que tiene el foco.

Al ejecutar, el diálogo se cierra y la operación corre en el panel de
operaciones de Archivos, el mismo de las subidas y descargas, con su
avance y «Cancelar» (Alt+N). Mientras corre no se puede empezar otra
operación de Archivos. Al terminar se actualiza la carpeta.

## Pasos

1. En Archivos, elegir dos o tres archivos y carpetas y «Comprimir…». Se
   abre el diálogo con esos elementos y el destino propuesto. En un
   servidor sin herramientas, un cuadro explica qué instalar.
2. «Agregar…»: sumar un elemento de otra carpeta. «Quitar» saca el
   elegido. Se anuncia cuántos elementos hay.
3. Cambiar el formato y el nivel: la vista previa cambia.
4. «Ejecutar». El diálogo se cierra, el avance se anuncia cada tanto y, al
   terminar, un cuadro dice «La operación terminó correctamente» y dónde
   quedó el archivo. El archivo nuevo aparece en la tabla.
5. Comprimir lo mismo otra vez: se pregunta si se reemplaza lo que ya hay.
6. Elegir 7-Zip, marcar «Proteger con contraseña» y escribir dos
   contraseñas distintas: se avisa y el diálogo sigue abierto. Con las dos
   iguales, comprimir.
7. Elegir ese archivo y «Descomprimir…»: el formato se reconoce solo.
   Marcar «El archivo tiene contraseña», escribirla y ejecutar. Con una
   contraseña equivocada, el cuadro muestra lo que dijo la herramienta.
8. Comprimir algo grande y «Cancelar» en el panel de operaciones: se
   anuncia la cancelación, no se ofrece reintentar y en el servidor no
   queda ningún proceso trabajando. El archivo a medio hacer queda en el
   destino: hay que borrarlo.
9. Comprimir algo que el usuario no puede leer (por ejemplo `/etc/shadow`):
   antes de empezar se pregunta si se ejecuta como root.
10. «Descomprimir…» con una carpeta elegida, o con dos archivos: se dice
    que hay que elegir un solo archivo.
11. Empezar una compresión larga y cambiar de sección: sigue; al volver a
    Archivos se retoma el avance.

## Qué observar con el lector de pantalla

- Que cada parámetro diga su nombre y su ayuda.
- Que al cambiar de formato los parámetros nuevos se lean bien al
  recorrerlos con Tab.
- Que el avance no se lea línea por línea, sino cada tanto.
- Que los campos de contraseña se anuncien como tales y no lean lo
  escrito.

## Lo probado durante el desarrollo

Contra un servidor SSH real (Ubuntu, tar 1.35, gzip, bzip2, xz, 7-Zip
23.01, zip y unzip), con nombres con espacios, comillas, `$` y un guion
inicial:

- tar, tar.gz, tar.xz, 7z y zip: comprimir, reconocer el formato y
  extraer; el contenido extraído es idéntico al original.
- 7z y zip con una contraseña con espacios, comillas y `$`: comprimir y
  extraer; con otra contraseña la extracción falla y se dice por qué.
- Destino que ya existe: se pregunta.
- Cancelar una compresión de 400 MB, como usuario y como root: termina
  cancelada en unos segundos y no queda ningún proceso en el servidor.
- `/etc/shadow`: se avisa la falta de permiso antes de empezar; sin root
  termina «sin permiso» y como root se comprime.
- Desde «Archivos», «Comprimir…» sobre una carpeta y «Ejecutar»; después,
  «Descomprimir…» sobre el archivo creado.

No se pudo probar aquí: zstd, lz4, pigz, rar y unrar (no están
instalados), ni versiones viejas de p7zip. Queda para la prueba final
comprobar que rar y un p7zip antiguo reciben la contraseña por su entrada.
