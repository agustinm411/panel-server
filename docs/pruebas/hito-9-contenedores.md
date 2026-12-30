# Prueba del hito 9: contenedores y Compose

Desde este hito, al conectar hay una sección más, «Contenedores», al final
de la lista. Hace falta un servidor Linux con SSH y Docker (con el plugin
Compose para los proyectos), y un usuario con sudo o que pueda usar Docker.

Esta prueba se hace al final del desarrollo, junto con las de los demás
hitos. El programa se descarga igual que en el hito 1
(`docs/pruebas/hito-1-accesibilidad.md`, «Cómo obtener el programa»).

Para saber las versiones de una imagen y si hay una más nueva, el programa
consulta Docker Hub y la lista de imágenes oficiales desde el equipo en el
que corre (no desde el servidor), y solo envía nombres de imágenes. Sin
salida a Internet todo funciona igual, con un aviso.

## Qué hay en la sección

- Arriba, el motor detectado; si hay más de uno, la lista «Motor» (Alt+M).
- Botones: «Añadir contenedor…» (Alt+I), «Eliminar contenedor» (Alt+T;
  Supr), «Detener contenedor» (Alt+D), «Reiniciar contenedor» (Alt+R),
  «Arrancar proyecto…» (Alt+P), «Entrar a este contenedor» (Alt+E),
  «Actualizar imagen…» (Alt+G), «Comprobar actualizaciones» (Alt+B) y
  «Actualizar» (Alt+U; F5). Se habilitan según el contenedor elegido: solo
  se detiene o se entra a uno en marcha y solo se elimina uno detenido.
- La lista «Contenedores del servidor» (Alt+V): nombre, imagen, estado,
  actualización, puertos e ID. Debajo, cuántos hay y lo que se sabe de la
  actualización del elegido.
- El panel de la operación, con la salida en vivo de arrancar un proyecto
  o actualizar una imagen. Al terminar queda a la vista hasta pulsar
  «Cerrar panel» (Alt+N).
- La barra de estado nombra el contenedor solo mientras se está en uno.
- En «Conexión», el botón «Salir del contenedor» (Alt+I).

## Pasos

1. Entrar a «Contenedores». Se anuncia cuántos contenedores hay. Si el
   usuario no puede usar Docker, se pide la contraseña de sudo. Con el
   servicio de Docker detenido, la sección dice cómo iniciarlo, sin abrir
   un diálogo.
2. Elegir uno en marcha: «Eliminar» queda deshabilitado. «Detener
   contenedor»: pregunta, y al terminar se anuncia y la lista se actualiza.
   Con el detenido elegido, «Reiniciar» lo pone en marcha otra vez.
3. «Entrar a este contenedor»: se anuncia que se está dentro; la barra de
   estado lo dice, y Archivos, Información y las demás secciones muestran
   lo del contenedor. De vuelta en «Contenedores» se explica que hay que
   salir para gestionarlos. En «Conexión», «Salir del contenedor».
4. «Añadir contenedor…» abre el asistente «Nuevo proyecto Compose», con
   pestañas (Ctrl+AvPág y Ctrl+RePág cambian de pestaña): Proyecto,
   Servicios, Redes, Volúmenes, Configs, Secretos y Vista previa.
   - En «Proyecto», escribir el nombre.
   - En «Servicios», «Añadir servicio…»: se abre el formulario del
     servicio, con su nombre y sus propias pestañas. Escribir la imagen;
     al dejar de escribir se buscan sus versiones y se propone una. En las
     listas (puertos, volúmenes, variables…) hay «Añadir…», «Editar…»
     (Intro), «Duplicar…» y «Quitar» (Supr).
   - «Aceptar» sin nombre: se dice qué falta y el foco va a ese campo.
   - «Vista previa» muestra el archivo tal como va a quedar.
   - «Guardar…»: si falta algo se explica. Si no, se elige dónde guardar
     `compose.yaml`, se ofrece una carpeta con el nombre del proyecto, se
     valida con Docker Compose y se ofrece arrancarlo.
   - Cancelar el asistente no pierde lo rellenado: al volver a «Añadir
     contenedor…» se pregunta si seguir con ello.
5. «Arrancar proyecto…»: elegir un `compose.yaml` del servidor. La salida
   de `docker compose up -d` se ve en el panel; al terminar se anuncia y
   la lista muestra los contenedores nuevos. Si el servidor niega el
   permiso, se ofrece repetirlo como root.
6. «Comprobar actualizaciones»: la columna «Actualización» dice de cada
   contenedor si está al día, si hay actualización, o por qué no se sabe.
7. Con un contenedor elegido, «Actualizar imagen…»: el diálogo dice cómo
   se creó y su estado, deja elegir la versión (o reconstruir desde un
   Dockerfile del servidor, con «Examinar…»), y explica cuánto estará
   parado. «Actualizar»: la salida se ve en vivo; si el contenedor nuevo
   no arranca se vuelve al anterior y se dice. Al terminar se ofrece
   eliminar la imagen anterior.
8. Con una operación en curso, los demás botones quedan deshabilitados y
   no se puede cambiar de motor.

## Qué observar con el lector de pantalla

- Que cada campo del asistente se lea con su rótulo, también dentro de
  los grupos («Construcción», «Prueba de salud»…) y en las pestañas
  anidadas del servicio.
- Que las listas con casillas (capacidades, perfiles…) digan si cada
  opción está marcada.
- Que se anuncien «Buscando versiones…» y el aviso que llegue después.
- Que al rechazarse un formulario el foco quede en el campo señalado.
- Que el diálogo «Actualizar la imagen» lea la descripción y el estado al
  abrirse, y que al marcar «Reconstruir…» los campos que aparecen se
  alcancen con Tab.
- Que la salida de la operación se pueda leer sin que el cursor salte.
