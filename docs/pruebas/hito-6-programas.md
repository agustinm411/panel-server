# Prueba del hito 6: programas

Desde este hito, al conectar hay una sección más, «Gestor de
paquetes». Hace falta un servidor Linux con SSH, un usuario con `sudo` y
uno de estos gestores: apt, dnf, yum o pacman. Conviene probar con un
paquete pequeño e inocuo (por ejemplo `hello`).

Esta prueba se hace al final del desarrollo, junto con las de los demás
hitos. El programa se descarga igual que en el hito 1
(`docs/pruebas/hito-1-accesibilidad.md`, «Cómo obtener el programa»).

## Qué hay en la sección

- Arriba, el gestor reconocido y cuántos paquetes hay.
- «Buscar» (Alt+B): filtra mientras se escribe; un momento después de
  dejar de escribir (o con Intro) se anuncia cuántos paquetes hay.
- «Mostrar» (Alt+M): Todos, Instalados o Disponibles.
- Botones «Instalar» (Alt+I), «Desinstalar» (Alt+D), «Purgar
  configuración» (Alt+P) y «Actualizar lista» (Alt+U, F5). Están siempre
  habilitados: si la acción no corresponde al paquete elegido, se dice por
  qué. Todo está también en el menú «Acciones». En la tabla, Supr
  desinstala.
- «Buscar actualizaciones» (Alt+Z): busca versiones nuevas de los paquetes
  y del kernel, sin instalar nada.
- Tabla «Paquetes» (Alt+T): nombre, versión, estado y origen (en apt, la
  arquitectura; en los demás, el repositorio), también de lo que no está
  instalado. Se muestran de a 200;
  «Mostrar más paquetes» (Alt+E) agrega otros 200 y deja el foco en el
  primero de los nuevos.
- «Información del paquete» (Alt+R): los datos del paquete elegido. Se
  piden cuando la selección se queda quieta. No están a la vista
  mientras corre una operación.
- El panel de la operación: la salida del gestor en vivo (Alt+L). Se ve
  mientras hay una operación; si falla, queda hasta pulsar «Cerrar panel».

## Pasos

1. Entrar a la sección. Se anuncia que se está cargando la lista y, al
   terminar, el gestor, cuántos paquetes hay y cuántos se encontraron.
2. Escribir `hello` en «Buscar». Esperar el anuncio «N paquetes
   encontrados». Ir a la tabla y elegir `hello`: «Información del paquete»
   muestra sus datos.
3. «Instalar». Aceptar la confirmación; si la sesión no tiene privilegios
   se pide la contraseña de sudo. La salida se ve en el panel; al terminar
   se anuncia el resultado, se abre un cuadro con la salida completa y la
   lista se vuelve a leer: `hello` figura «Instalado» y sigue elegido.
4. «Instalar» otra vez sobre `hello`: se dice «ya está instalado».
5. «Desinstalar»: se anuncia la comprobación y se muestra qué paquetes se
   llevaría la operación. Cancelar: se anuncia «Operación cancelada» y no
   cambia nada. Repetir y aceptar.
6. En apt, un paquete con configuración queda «Solo configuración» al
   desinstalarlo: «Purgar configuración» lo termina de quitar. En dnf y
   yum, «Purgar configuración» explica que RPM no tiene esa operación.
7. Elegir un paquete del sistema (por ejemplo `openssh-server`) y pedir
   «Desinstalar»: la confirmación lleva el aviso «ATENCIÓN». **Cancelar.**
8. Vaciar la búsqueda y usar «Mostrar más paquetes» un par de veces.
9. Empezar una instalación y cambiar de sección: la operación sigue; el
   resultado se muestra al terminar, y al volver la lista está al día.
10. Sin red en el servidor (si se puede probar): la lista muestra los
    instalados y avisa «No se pudo leer el repositorio».
11. «Buscar actualizaciones»: si hace falta se pide la contraseña de sudo.
    Si hay actualizaciones, un diálogo pregunta si se desea actualizar todo
    y muestra el kernel en uso, el nuevo si lo hay, y cada paquete con su
    versión actual y la nueva. «No» (o Escape) no cambia nada.
12. Repetir y contestar «Sí» (en un servidor de prueba): la salida se ve en
    vivo y al terminar la lista se vuelve a leer. Si vino un kernel, se
    avisa que hay que reiniciar; el programa no reinicia. Buscar otra vez:
    «No hay actualizaciones disponibles», con el botón «Aceptar».
13. Con un repositorio que no responda: el resultado lo avisa.
14. Dentro de un contenedor: el resultado no habla del kernel.

## Qué observar con el lector de pantalla

- Que cada control diga su nombre y que la tabla lea nombre, versión,
  estado y origen.
- Que al escribir en «Buscar» no se anuncie cada letra, sino el total al
  hacer una pausa.
- Que la salida del gestor no se lea línea por línea sola, pero se pueda
  recorrer en el cuadro «Salida de la operación».
- Que las confirmaciones y el cuadro del resultado se lean al abrirse.
