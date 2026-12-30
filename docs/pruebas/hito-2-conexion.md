# Prueba del hito 2: conexión y elevación

Desde este hito el programa se conecta a un servidor de verdad. Hace falta
un servidor Linux con SSH al que se pueda entrar con contraseña y con llave,
y un usuario con `sudo`.

Esta prueba se hace al final del desarrollo, junto con las de los demás
hitos. El programa se descarga igual que en el hito 1
(`docs/pruebas/hito-1-accesibilidad.md`, «Cómo obtener el programa»).

`panel-admin --prototipo` abre las secciones de ensayo del hito 1, sin
conexión.

## Qué hay en la ventana

- Al abrir: la pantalla «Conectar a un servidor». Campos: Credenciales
  guardadas (Alt+G), Eliminar (Alt+I), Servidor (Alt+V), Puerto SSH
  (Alt+P), Nombre de usuario (Alt+U), Contraseña / Llave SSH (Alt+T,
  Alt+L), Contraseña (Alt+R) o Archivo de llave (Alt+H), Examinar (Alt+M),
  Frase de paso (Alt+F), Recordar estas credenciales (Alt+D) y Conectar
  (Alt+E, o Ctrl+Enter desde cualquier campo).
- Al conectar: las pestañas de las secciones y, debajo, el contenido de la
  elegida. F6 pasa de las pestañas al contenido y vuelve; Ctrl+Tab y
  Ctrl+Mayús+Tab cambian de sección desde cualquier control.
- Menú «Conexión»: Solicitar elevación de privilegios (Ctrl+L) y
  Desconectar (Ctrl+Mayús+D).
- Barra de estado: servidor conectado, contenedor y último anuncio.

## Qué probar, con cada lector

Anotar en cada punto: bien, o qué se oyó y qué se esperaba.

1. **Pantalla de conexión.** Recorrerla con Tab. Cada campo se lee con su
   rótulo y su tipo. Al cambiar entre «Contraseña» y «Llave SSH» aparecen
   los campos que corresponden y el lector no se pierde.
2. **Errores.** Pulsar Conectar con todo vacío; con un servidor que no
   existe; con un puerto cerrado; con la contraseña mal. Cada error se
   anuncia, queda escrito encima de «Conectar» con lo que conviene revisar
   y el foco va al campo que hay que corregir. Al volver a intentarlo, el
   texto desaparece.
3. **Conectar.** Con contraseña. Con llave Ed25519, ECDSA y RSA, con y sin
   frase de paso. Una llave con frase y la frase vacía o equivocada tiene
   que decirlo.
4. **Recordar.** Marcar «Recordar estas credenciales» y conectar. Cerrar y
   abrir: el perfil está en «Credenciales guardadas», se elige y conecta sin
   escribir la contraseña. Eliminar el perfil. En Windows, un perfil
   guardado por la versión web tiene que seguir sirviendo.
5. **Llave del servidor.** La primera vez que se conecta a un servidor se
   anuncia «Servidor nuevo: compruebe su huella en «Conexión»», y esa
   sección la muestra. Después, en el servidor, borrar las llaves de `/etc/ssh`
   (`ssh_host_*`), ejecutar `ssh-keygen -A` y reiniciar `sshd`. Al conectar,
   el programa avisa que la llave cambió y pregunta antes de seguir.
6. **Elevar** (Ctrl+L). Contraseña buena: dice «Privilegios de root
   obtenidos correctamente», la barra de estado agrega «(root)» y la acción
   queda deshabilitada. Contraseña mala: dice que no se pudo y la sesión no
   queda elevada. Probar también un usuario sin sudo y uno con `NOPASSWD`
   (no pide contraseña).
7. **Desconectar** (Ctrl+Mayús+D): vuelve a la pantalla de conexión, con el
   foco en Servidor, y dice «Desconectado correctamente».
8. **Conexión perdida.** Con la sesión abierta, apagar la red o reiniciar
   `sshd`. En unos segundos se anuncia «Se perdió la conexión con el
   servidor. Desconéctese y vuelva a conectarse.», sin colgarse y sin una
   catarata de diálogos.
9. **macOS y Linux.** La contraseña recordada queda en el Llavero (macOS) o
   en el servicio de secretos (GNOME Keyring, KWallet), bajo «Panel de
   Administración». Ver qué pasa si el sistema pide permiso para leerla, y
   en un Linux sin servicio de secretos: tiene que avisar que la contraseña
   no se guarda y seguir funcionando.

10. **La ventana.** Cambiarla de tamaño y de lugar, cerrar y abrir: vuelve
    igual. También maximizada. Si estaba en un monitor que ya no está, abre
    centrada con el tamaño de siempre.

## Lo que no se pudo comprobar durante el desarrollo

- El llavero real de macOS y de Linux.
- DPAPI con un archivo de credenciales de la versión web.
- Cada tipo de llave contra un `sshd` real (se probó contra un servidor de
  prueba dentro del propio programa de pruebas).
- En Linux sin catálogo de traducciones de wxWidgets, los botones estándar
  de los diálogos salen en inglés («OK», «Cancel»).
