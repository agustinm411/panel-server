# Prueba del hito 10: correo y certificados

Desde este hito, al conectar hay una sección más, «Correo», entre «Bases de
datos» y «Contenedores». Hace falta un servidor Linux con SSH, Postfix y
Dovecot instalados (en Debian y Ubuntu: `postfix`, `dovecot-imapd` y
`dovecot-lmtpd`), y un usuario con sudo: todo lo del correo se hace como
root.

Esta prueba se hace al final del desarrollo, junto con las de los demás
hitos. El programa se descarga igual que en el hito 1
(`docs/pruebas/hito-1-accesibilidad.md`, «Cómo obtener el programa»).

Conviene probar en un servidor de ensayo: la sección cambia la
configuración de verdad. Antes de escribir, el programa deja una copia de
cada archivo a su lado (termina en `.bak-panel-` y la fecha).

## Qué hay en la sección

- Arriba, un texto con las versiones de Postfix y Dovecot. Si falta alguno
  de los dos, o no se consiguió root, ahí se dice por qué no hay formulario.
- Las pestañas del formulario: «General», «Servicios y puertos»,
  «Certificados», «TLS», «Relay de salida», «Autenticación», «Buzones y
  entrega» y «Protocolos de Dovecot». Se cambia de pestaña con Ctrl+AvPág y Ctrl+RePág, o con las
  flechas estando sobre las pestañas.
- Cada campo tiene su rótulo y, si la tiene, una ayuda debajo, que el
  lector de pantalla dice como descripción. Hay campos que solo aparecen
  según lo elegido en otro (por ejemplo, los del relay según «¿Cómo sale el
  correo?», o los del certificado según «¿Cómo se obtiene y renueva el
  certificado?»).
- Los textos que explican lo detectado (el uso del puerto 80, el
  certificado en uso) son cuadros de solo lectura: se llega con Tab y se
  leen con las flechas.
- Botones «Revisar y aplicar…» (Alt+R) y «Volver a leer» (Alt+V; F5).
- El panel de la operación, con la salida en vivo de aplicar o de pedir el
  certificado. Se ve mientras hay una operación.

Nada se guarda hasta pulsar «Revisar y aplicar…» y aceptar. Lo escrito se
conserva al pasar a otra sección; se pierde al desconectar, al entrar o
salir de un contenedor y con «Volver a leer».

## Pasos

1. Entrar a «Correo». Si hace falta la contraseña de sudo, el texto de
   arriba lo dice y «Ver configuración» (Alt+V) la pide. Después se
   anuncia «Postfix …, Dovecot …. Los cambios no se guardan hasta pulsar
   «Revisar y aplicar…».». Si se cancela la contraseña, el texto de arriba
   vuelve a decirlo y el botón lo reintenta. Leída la configuración, el
   botón pasa a llamarse «Volver a leer».
2. Recorrer las pestañas con Tab: cada control se anuncia con su rótulo y
   su valor. Las contraseñas guardadas no se muestran: el rótulo dice
   «(guardada)» y, si se deja vacío, se conserva.
3. En «General», poner un nombre de servidor no válido (por ejemplo
   `mi servidor`) y pulsar «Revisar y aplicar…»: aparece «Revise la
   configuración» con la lista de problemas y, al cerrarlo, el foco queda
   en el primer campo con error (cambiando de pestaña si hace falta).
4. Corregirlo y cambiar algo más (por ejemplo, el tamaño máximo de
   mensaje). «Revisar y aplicar…»: se abre la vista previa, con cada
   archivo y lo que cambia. Con «Cancelar» no se toca nada.
5. Repetir y aceptar con «Aplicar»: el foco pasa a la salida de la
   operación, se ven las copias de seguridad y cada paso, y al terminar un
   mensaje dice dónde quedaron las copias y si se recargaron los servicios.
   El formulario se vuelve a leer del servidor.
6. «Revisar y aplicar…» otra vez sin cambiar nada: «No hay nada que
   cambiar: la configuración del servidor ya es esa.».
7. En «Relay de salida», elegir «Por un relay, todo el correo»: aparece la
   tabla «Relays». «Añadir relay…» abre un diálogo; con servidor, usuario y
   contraseña, «Aceptar» lo agrega a la tabla y el foco vuelve a ella.
   «Editar…» y «Quitar» actúan sobre el relay elegido. En la vista previa
   la contraseña no aparece nunca: el archivo `sasl_passwd` se muestra sin
   su contenido.
8. Con «Por varios relays», cada relay lleva además a qué correo se aplica
   (remitentes o dominios de destino).
9. En «Certificados», elegir cada forma de obtener el certificado y
   comprobar que aparecen sus campos: certbot por HTTP, por el proxy
   inverso, por DNS (con los datos del proveedor, que son secretos), Nginx
   Proxy Manager o un certificado propio.
10. Con un dominio que apunte al servidor, «Obtener certificado ahora»:
    pide confirmación, y la operación se puede cancelar con «Cancelar»
    (Alt+N). Al terminar, lo elegido en el formulario se conserva: todavía
    hay que aplicarlo.
11. Mientras corre una operación, pasar a otra sección y volver: se retoma
    el seguimiento. Si terminó mientras tanto, al volver se muestra
    «Terminó mientras estaba en otra pantalla. …» con la salida completa.
12. Para ver la restauración: en el servidor, dejar un archivo no válido en
    Dovecot (`echo 'esto no es {' > /etc/dovecot/conf.d/99-prueba.conf`)
    después de abrir la vista previa y antes de aceptar. Al aplicar, la
    validación falla, se anuncia el error con lo que dijo `doveconf` y los
    archivos vuelven a como estaban. Borrar después ese archivo.
13. Entrar a un contenedor que tenga Postfix y Dovecot (sección
    «Contenedores») y volver a «Correo»: el texto de arriba dice «Dentro
    del contenedor …», y el uso del puerto 80 y la renovación del
    certificado se refieren al servidor.

## Qué anotar

- Si las pestañas se anuncian con su nombre y su posición.
- Si al aparecer o desaparecer campos el orden de Tab sigue siendo el de la
  pantalla, y si el lector dice la ayuda de cada campo.
- Si los cuadros de solo lectura con lo detectado se leen bien.
- Si la tabla de relays dice sus columnas y el diálogo del relay se lee
  entero.
- Si la vista previa se puede leer línea por línea.
- Si los avisos («Calculando los cambios…», el final de la operación) se
  oyen sin interrumpir lo que se estaba leyendo.
- Con servidores de verdad: Postfix y Dovecot de otras distribuciones y
  versiones (Dovecot 2.4), certbot con cada método y proveedor DNS, y Nginx
  Proxy Manager.
