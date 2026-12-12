"""Lógica del panel, separada de la interfaz web.

Cada módulo sabe qué pedirle al servidor, cómo leer lo que contesta y qué
decidir con eso; las rutas de `web.rutas` solo reciben el pedido de la
página, llaman aquí y devuelven la respuesta.

Lo que depende de quién pregunta entra como parámetro: la función que
ejecuta como root, o la que recibe el avance de una tarea larga. Así la
lógica no sabe nada de HTTP ni de sesiones.
"""
