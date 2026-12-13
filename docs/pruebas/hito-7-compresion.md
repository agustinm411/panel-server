# Prueba del hito 7: compresión

Desde este hito, al conectar hay una sección más, «Compresión», y en
«Archivos» el menú «Acciones» tiene «Comprimir…» y «Descomprimir…». Hace
falta un servidor Linux con SSH y alguna herramienta de compresión (tar con
gzip, xz o zstd, 7-Zip, zip y unzip, rar o unrar).

Esta prueba se hace al final del desarrollo, junto con las de los demás
hitos. El programa se descarga igual que en el hito 1
(`docs/pruebas/hito-1-accesibilidad.md`, «Cómo obtener el programa»).

## Qué hay en la sección

- «Operación» (Alt+P): Comprimir o Descomprimir. Al cambiarla se empieza
  de cero y se anuncia el modo.
- «Formato» (Alt+F): solo los formatos que el servidor puede usar.
- «Elementos a comprimir» o «Archivo a descomprimir» (Alt+E), con
  «Agregar…» o «Elegir el archivo…» (Alt+G), «Quitar» (Alt+Q; en la lista,
  Supr) y «Limpiar» (Alt+M).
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
- «Ejecutar» (Alt+J) y el panel de la operación, con «Cancelar» (Alt+N).

Si el formulario no cabe en la ventana, se desplaza solo hasta el control
que tiene el foco.

## Pasos

1. Entrar a la sección: se anuncia cuántos formatos hay. En un servidor
   sin herramientas, un cuadro explica qué instalar.
2. «Agregar…»: elegir dos o tres archivos y carpetas. Se anuncia cuántos
   elementos hay y aparece el destino propuesto.
3. Cambiar el formato y el nivel: la vista previa cambia.
4. «Ejecutar». El avance se anuncia cada tanto; al terminar, un cuadro
   dice «La operación terminó correctamente» y dónde quedó el archivo.
5. «Ejecutar» otra vez: se pregunta si se reemplaza lo que ya hay.
6. Elegir 7-Zip, marcar «Proteger con contraseña» y escribir dos
   contraseñas distintas: se avisa y no se ejecuta. Con las dos iguales,
   comprimir. Los campos de contraseña quedan vacíos al terminar.
7. Pasar a «Descomprimir», elegir ese archivo: el formato se reconoce
   solo. Marcar «El archivo tiene contraseña», escribirla y ejecutar. Con
   una contraseña equivocada, el cuadro muestra lo que dijo la herramienta.
8. Comprimir algo grande y «Cancelar»: se anuncia la cancelación, no se
   ofrece reintentar y en el servidor no queda ningún proceso trabajando.
   El archivo a medio hacer queda en el destino: hay que borrarlo.
9. Comprimir algo que el usuario no puede leer (por ejemplo `/etc/shadow`):
   antes de empezar se pregunta si se ejecuta como root.
10. En «Archivos», elegir una carpeta y «Acciones», «Comprimir…»: se pasa
    a «Compresión» con el elemento y el destino puestos. Con un archivo
    comprimido, «Descomprimir…» deja listo el modo de extracción.
11. Empezar una compresión larga y cambiar de sección: sigue; al volver
    se retoma el avance.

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
- Desde «Archivos», «Comprimir…» sobre una carpeta y «Ejecutar».

No se pudo probar aquí: zstd, lz4, pigz, rar y unrar (no están
instalados), ni versiones viejas de p7zip. Queda para la prueba final
comprobar que rar y un p7zip antiguo reciben la contraseña por su entrada.
