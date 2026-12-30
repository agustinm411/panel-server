# Prueba del hito 5: usuarios y grupos

Desde este hito, al conectar hay una sección más, «Usuarios», con
las cuentas y los grupos. Hace falta un servidor Linux con SSH y un usuario con
`sudo`. Conviene usar cuentas y grupos de prueba (por ejemplo `prueba5`),
que se crean y se borran durante la prueba.

Esta prueba se hace al final del desarrollo, junto con las de los demás
hitos. El programa se descarga igual que en el hito 1
(`docs/pruebas/hito-1-accesibilidad.md`, «Cómo obtener el programa»).

## Qué hay en la sección

- Botones de usuarios: «Actualizar» (Alt+U, F5), «Agregar usuario» (Alt+G),
  «Modificar usuario» (Alt+M), «Eliminar usuario» (Alt+E).
- Tabla «Usuarios del servidor» (Alt+V): usuario, UID, GID, directorio y
  shell.
- Botones de grupos: «Agregar grupo» (Alt+R), «Modificar grupo» (Alt+F),
  «Eliminar grupo» (Alt+I).
- Tabla «Grupos del servidor» (Alt+D): grupo, GID y miembros.
- En las dos tablas, Intro modifica la fila elegida y Supr la elimina.
  Todo está también en el menú «Acciones».

**El formulario** (alta y modificación)

- Un campo por dato. En una modificación el nombre actual es de solo
  lectura y hay un campo «Nuevo nombre».
- Usuarios: «Contraseña» y «Repetir contraseña»; «Grupo primario» (lista
  desplegable; en el alta, la primera opción es «El que elija el sistema»);
  «Filtrar grupos secundarios» y la lista con casillas «Grupos
  secundarios». Grupos: «Filtrar miembros» y la lista con casillas
  «Miembros».
- En las listas con casillas, las flechas recorren y la barra espaciadora
  marca o desmarca; se anuncia «NOMBRE, marcado» o «NOMBRE, sin marcar».
  El filtro deja a la vista lo que coincide y lo que ya está marcado.
- Las casillas de opciones dicen entre paréntesis la opción del comando.
  Al marcar una, su incompatible se desmarca y se anuncia; las dos siguen
  al alcance del teclado. Bloquear la cuenta y cambiarle la contraseña a
  la vez no se permite.
- «Comando que se ejecutará» (Alt+J): se rehace con cada cambio. La
  contraseña nunca aparece ahí: va aparte, por la entrada de `chpasswd`.
- «Aceptar» (Alt+A, Intro) y «Cancelar» (Escape). Si algo no vale, el error
  se escribe encima de los botones, se anuncia y el formulario sigue
  abierto.

## Pasos

1. Entrar a la sección. Se anuncia «Leyendo usuarios y grupos…» y luego
   «N usuarios y M grupos.». Las dos tablas se recorren con las flechas.
2. «Agregar usuario». Aceptar sin escribir nada: «El nombre de usuario es
   obligatorio». Escribir `Mal`: el error habla del nombre inválido.
3. Escribir `prueba5`, un shell (`/bin/bash`), una contraseña y su
   repetición distinta: «Las contraseñas no coinciden». Corregirla.
4. En «Filtrar grupos secundarios» escribir parte del nombre de un grupo;
   Intro ahí no acepta el formulario. Pasar a la lista y marcar un grupo
   con la barra espaciadora. El comando muestra `-G grupo`.
5. Marcar «No crear el directorio personal (-M)»: «Crear el directorio
   personal (-m)» queda desmarcada y se anuncia. Volver a dejarlo como
   estaba.
6. Aceptar. Si la sesión no tiene privilegios, se pide la contraseña de
   sudo. Al terminar se anuncia «Usuario 'prueba5' creado correctamente» y
   aparece en la tabla. En el servidor, `id prueba5` muestra el grupo
   marcado y se puede entrar con la contraseña.
7. «Agregar usuario» otra vez con `prueba5`: se muestra el error de
   `useradd` y el formulario vuelve a abrirse con lo escrito. Cancelar.
8. Elegir `prueba5` en la tabla y pulsar Intro. El formulario trae sus
   datos. Aceptar sin cambiar nada: «No hay ningún cambio que aplicar».
9. Cambiar el shell y escribir un «Nuevo nombre» (`prueba5b`) y una
   contraseña nueva. El comando muestra `usermod -l prueba5b -s … prueba5`.
   Aceptar: «Usuario 'prueba5' modificado correctamente»; la contraseña
   nueva vale para `prueba5b`.
10. Modificar otra vez escribiendo solo una contraseña nueva: se acepta y
    no se ejecuta `usermod`.
11. Marcar «Mover el contenido del directorio personal (-m)» sin cambiar
    el directorio: el error explica que hace falta cambiarlo.
12. «Agregar grupo»: nombre `grupo5`, marcar dos miembros (con el filtro).
    Aceptar: «Grupo 'grupo5' creado correctamente»; la columna «Miembros»
    los muestra.
13. Modificar `grupo5`: quitar un miembro y ponerle «Nuevo nombre». Tras
    aceptar, la tabla muestra el nombre nuevo y un solo miembro.
14. Elegir el grupo y pulsar Supr. La pregunta nombra a sus miembros; el
    botón por omisión es «Cancelar». Elegir «Eliminar»: «Grupo '…'
    eliminado correctamente».
15. Intentar eliminar el grupo primario de una cuenta: la pregunta avisa
    «ATENCIÓN: es el grupo primario de: …» y, si se sigue, se muestra el
    error de `groupdel`.
16. Elegir `prueba5b` y pulsar Supr. El diálogo pregunta y ofrece la
    casilla «Eliminar también la carpeta personal (…)». «Cancelar» no
    elimina nada. Repetir, marcar la casilla y elegir «Eliminar»: la cuenta
    y su carpeta desaparecen.
17. Eliminar la cuenta con la que se está conectado o una con UID 0: la
    pregunta lleva el aviso «ATENCIÓN: …». Cancelar.
18. «Modificar usuario» sin fila elegida: «Seleccione un usuario de la
    lista».

## Con lector de pantalla

- Cada campo del formulario se anuncia con su rótulo; el de solo lectura se
  anuncia como tal.
- La lista con casillas dice el nombre y si está marcado, al recorrerla y
  al marcar. Si el lector dice el estado dos veces al marcar, anotarlo.
- El error del formulario se oye al pulsar «Aceptar» sin salir del
  diálogo.
- El campo «Comando que se ejecutará» se puede leer entero con las
  flechas.
