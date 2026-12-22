# Gestor de paquetes: cambio de nombre y actualizaciones

**Para qué:** ver desde el panel qué paquetes y qué kernel se pueden
actualizar, e instalarlo sin ir a la consola.

**Qué se hace**

- «Administrador de programas» pasa a llamarse «Gestor de paquetes» en toda
  la interfaz. `referencia/original` y los planes viejos no se tocan.
- «Buscar actualizaciones» (botón y menú «Acciones»): tarea como root que
  solo consulta. Si hay algo, un único diálogo lo muestra, con el kernel
  aparte, y pregunta si se actualiza todo: «Sí» o «No». Si no hay nada, se
  informa con un mensaje y un botón «Aceptar».
- El programa nunca reinicia el servidor: avisa si hace falta.

**Qué no se hace:** actualizar paquetes sueltos (en Arch rompe el sistema),
limpiar paquetes sobrantes ni cambiar de versión de la distribución.

**Enfoques**

1. Buscar y ofrecer la instalación en el mismo resultado. **Elegido.**
2. Solo buscar: obliga a terminar en la consola.
3. Un filtro «Actualizables» en la tabla: invita a actualizar por partes.

**Reglas**

- apt: `update` y simulación de `dist-upgrade` (`upgrade` no trae kernels
  nuevos). Al actualizar se conserva la configuración modificada.
- dnf y yum: `check-update` (100 es «hay») y `--assumeno upgrade`, que dice
  qué se agrega y qué se quita.
- pacman: base de datos temporal; un `-Sy` suelto dejaría el sistema a
  medio actualizar. No informa de antemano qué reemplaza: se avisa.
- Si un repositorio falla se avisa. Si el gestor no puede calcular la
  operación, se muestra por qué y no se ofrece actualizar.
- Dentro de un contenedor no se habla del kernel: es el del servidor.
