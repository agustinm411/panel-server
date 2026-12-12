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
   - `panel-admin-macos-universal`: descomprimir las dos veces. La primera
     vez, abrir con clic derecho (o Control+clic) sobre la aplicación y
     «Abrir»; con VoiceOver, VO+Mayús+M y «Abrir».
   - `panel-admin-linux-x64`: `chmod +x panel-admin` y `./panel-admin`.
     Necesita GTK 3, que traen las distribuciones de escritorio.

## Qué hay en la ventana

- A la izquierda, la lista «Secciones»: Tabla, Formulario y Tarea.
- A la derecha, la sección elegida.
- Arriba, la barra de menús: Archivo, Sección, Acciones y Ayuda.
- Abajo, la barra de estado, que repite por escrito lo que se anuncia.

Teclas generales: F6 pasa de la lista de secciones al contenido y vuelve;
Ctrl+1, Ctrl+2 y Ctrl+3 eligen sección; Ctrl+Q sale. En macOS, Cmd en lugar
de Ctrl.

## Lista de comprobación

Repetir con cada lector: NVDA y JAWS en Windows, VoiceOver en macOS, Orca en
Linux. Para cada punto anotar: **funciona**, **funciona con molestias**
(describir) o **no funciona**.

1. **Inicio.** Al abrir se anuncia el título «Tabla — Panel de
   Administración» y el foco está en la lista «Secciones».
2. **Secciones.** Las flechas recorren las secciones. Se anuncia el nombre de
   cada una y el título de la ventana cambia.
3. **F6.** Pasa al contenido de la sección y vuelve a la lista.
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
   - Las pestañas se cambian con Ctrl+Tab o con las flechas sobre la pestaña.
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
   - Mientras corre, «Cancelar» la detiene y se anuncia «cancelada».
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

## Cómo informar el resultado

Una línea por punto y por lector, por ejemplo:

```
NVDA 5: funciona con molestias — los encabezados no se leen al cambiar de columna
VoiceOver 9: no funciona — no se anuncia el avance
```
