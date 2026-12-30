# Prueba de accesibilidad del hito 1

Esta prueba decide si la interfaz hecha con wxWidgets sirve para toda la
aplicación. El programa de este hito es un prototipo: no se conecta a ningún
servidor y sus datos son de ejemplo.

## Cómo obtener el programa

1. Abrir el repositorio en GitHub, pestaña «Actions».
2. Elegir la ejecución más reciente de «CI» que esté en verde.
3. Al final de la página, en «Artifacts», descargar el de su sistema:
   - `panel-admin-windows-x64`: descomprimir y ejecutar `panel-admin.exe`.
     Windows puede avisar que el editor es desconocido: «Más información» y
     «Ejecutar de todas formas».
   - `panel-admin-macos-universal`: descomprimir las dos veces. La
     aplicación no está firmada por un desarrollador registrado, así que la
     primera vez macOS la bloquea:
     - macOS 15 o posterior: intentar abrirla, cerrar el aviso, ir a
       Ajustes del Sistema → Privacidad y seguridad y, abajo, pulsar «Abrir
       igualmente».
     - macOS 14 o anterior: clic derecho (o Control+clic) sobre la
       aplicación y «Abrir»; con VoiceOver, VO+Mayús+M y «Abrir».
   - `panel-admin-linux-x64`: `chmod +x panel-admin` y `./panel-admin`.
     Necesita GTK 3. Está compilado en Ubuntu 22.04 y funciona en Ubuntu,
     Debian y derivadas; en otras distribuciones puede faltar alguna
     biblioteca (por ejemplo `libjpeg.so.8`). Para Orca conviene Ubuntu
     24.04 o posterior: los anuncios sin mover el foco necesitan una
     versión reciente de las bibliotecas de accesibilidad.

   Cada descarga trae además `TERCEROS.md`, con los avisos de licencia de
   las bibliotecas usadas.

## Qué hay en la ventana

- Arriba, las pestañas de las secciones: Tabla, Formulario y Tarea.
- Debajo, el contenido de la sección elegida.
- Encima de todo, la barra de menús: Archivo, Sección, Acciones y Ayuda.
- Abajo, la barra de estado, que repite por escrito lo que se anuncia.

Teclas generales: Ctrl+Tab y Ctrl+Mayús+Tab pasan a la sección siguiente
y a la anterior; sobre las pestañas, también las flechas. F6 pasa de las
pestañas al contenido y vuelve; Enter o Tab sobre las pestañas también pasan
al contenido. Ctrl+1, Ctrl+2 y Ctrl+3 eligen sección; Ctrl+Q sale. En
macOS, Cmd en lugar de Ctrl; ahí Ctrl+Tab no cambia de sección (Cmd+Tab
es del sistema): usar Cmd+número o las flechas sobre las pestañas.

F1 (o «Atajos de teclado», en el menú «Ayuda») muestra las teclas de la
sección que se está viendo y las de toda la ventana, una por línea. Escape
la cierra y el foco vuelve a donde estaba.

En macOS, Tab solo se detiene en botones y casillas si está activada la
«Navegación por teclado» (Ajustes del Sistema → Teclado). Sin ella, F6 en la
sección «Tarea» lleva al cuadro de salida y no al primer botón; con
VoiceOver los botones se alcanzan igual con VO+flechas.

## Lista de comprobación

Repetir con cada lector: NVDA y JAWS en Windows, VoiceOver en macOS, Orca en
Linux. Para cada punto anotar: **funciona**, **funciona con molestias**
(describir) o **no funciona**.

1. **Inicio.** Al abrir se anuncia el título «Tabla — Panel de
   Administración» y el foco está en la pestaña «Tabla».
2. **Secciones.** Las flechas sobre las pestañas recorren las secciones. Se
   anuncia el nombre y la posición de cada una y el título de la ventana
   cambia. Desde cualquier control, Ctrl+Tab y Ctrl+Mayús+Tab hacen lo
   mismo y dan la vuelta al llegar al final.
3. **F6, Enter y Tab.** F6 pasa al contenido de la sección y vuelve a las
   pestañas. Enter o Tab sobre las pestañas pasan al contenido. Con el foco
   en el contenido, Ctrl+2 cambia de sección y el foco queda en el primer
   control de la nueva.
4. **Menús.** La barra se abre con Alt (en macOS, Ctrl+F2 o VO+M). Cada
   acción se lee con su atajo. El menú «Acciones» cambia según la sección.
5. **Tabla.**
   - Al entrar se anuncia «20 elementos».
   - Cada fila se lee con sus columnas, y se pueden leer los encabezados.
   - Mayús+flechas y Ctrl+Espacio seleccionan varias filas y se anuncia.
   - En «Cantidad de entradas» elegir 50.000: carga al instante y moverse
     por la tabla sigue siendo fluido.
   - Hay una fila cuyo nombre contiene un tabulador: se lee entera.
   - F5 vuelve a cargar y se anuncia la cantidad de elementos.
6. **Confirmación.** Con una fila elegida, Supr abre la confirmación. Se lee
   el texto completo, el foco está en «Cancelar», Escape la cierra y el foco
   vuelve a la fila.
7. **Propiedades y renombrar.**
   - Alt+Enter abre un cuadro con texto de varias líneas que se puede
     recorrer línea por línea. Escape lo cierra.
   - F2 abre «Renombrar»: se lee la etiqueta «Nombre nuevo», el campo trae
     el nombre actual, Enter acepta y se anuncia «Renombrado a…»; Escape
     cancela. En los dos casos el foco vuelve a la fila.
8. **Formulario.**
   - Con Tab, cada control se anuncia con su etiqueta y su tipo: cuadro de
     texto, contraseña, lista desplegable, cuadro combinado, casilla, botones
     de opción, número, texto de varias líneas.
   - Las teclas de acceso (Alt+letra subrayada) llevan a su control.
   - Las pestañas del formulario («General», «Avanzado») se cambian con
     Ctrl+AvPág y Ctrl+RePág, o con las flechas sobre la pestaña. Ctrl+Tab
     con el foco dentro de ellas no cambia de sección.
   - «Validar» con el nombre vacío anuncia «Falta el nombre» y deja el foco
     en el campo «Nombre».
   - «Validar» con el nombre escrito muestra un mensaje con los valores.
     También se alcanza con Ctrl+Enter.
   - «Solicitar elevación de privilegios…» (Ctrl+L) abre un cuadro que pide
     la contraseña de sudo: se lee la etiqueta, el lector indica que es un
     campo de contraseña y no lee lo que se escribe. Al aceptar se anuncia
     «Privilegios de administrador obtenidos». Cualquier texto sirve; no se
     envía a ningún lado.
9. **Tarea.**
   - «Iniciar tarea de ejemplo»: se anuncia el inicio, luego el avance cada
     pocos segundos sin saturar, y al final «terminada». Dura 15 segundos.
   - Mientras corre, «Cancelar» (o Ctrl+Mayús+C, o el menú Acciones) la
     detiene y se anuncia «cancelada». Si el foco estaba en el botón
     «Cancelar», pasa al cuadro de salida.
   - El panel de la operación aparece al empezar la tarea. Al terminar, el
     botón pasa a decir «Cerrar panel» (Alt+N): lo oculta y el foco vuelve
     a la sección.
   - Mientras corre, recorrer la salida con las flechas: el cursor no salta
     al final cada vez que llega una línea.
   - El cuadro «Salida de la operación» se puede leer línea por línea.
   - «Iniciar tarea rápida» escribe 20.000 líneas: el programa y el lector
     siguen respondiendo.
   - «Iniciar tarea que falla»: se anuncia el error.
   - Con una tarea corriendo, cambiar de sección y volver: sigue ahí.
10. **Cerrar con una tarea corriendo.** Pide confirmación y nombra la tarea.
11. **Vista.** Con tema claro y con tema oscuro todo se lee. Con el tamaño de
    letra del sistema al 150 % nada se corta ni se superpone. La ventana se
    puede achicar y agrandar sin que se pierdan controles.

## Qué mirar con más atención

Los **anuncios sin mover el foco** (puntos 2, 5, 7, 8 y 9) usan un mecanismo
distinto en cada sistema y no se pudieron probar con un lector real durante
el desarrollo. Si en algún lector no se oyen, el texto igual aparece en la
barra de estado; anotarlo, porque hay técnicas alternativas.

La **tabla** (punto 5) es un control propio de Windows en ese sistema, pero
en macOS y Linux la dibuja wxWidgets. Con VoiceOver y con Orca conviene
probarla con detalle: lectura de filas, columnas, encabezados y selección.
Si no se lee bien, se cambia por otro control antes de seguir.

Las **etiquetas** (punto 8): cada campo debe anunciarse con el nombre del
rótulo que tiene a su izquierda, no con el del campo anterior o siguiente.

## Cómo informar el resultado

Una línea por punto y por lector, por ejemplo:

```
NVDA 5: funciona con molestias — los encabezados no se leen al cambiar de columna
VoiceOver 9: no funciona — no se anuncia el avance
```
