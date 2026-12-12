// Seguimiento de una operación larga del servidor (ver web/tareas.py).
//
// La página pregunta cada segundo cómo va la tarea y recibe solo las líneas
// nuevas de su salida. Si se deja de mirar (se cambia de pantalla), se deja
// de preguntar, pero la tarea sigue en el servidor y se puede retomar.

import { enviar, obtener } from "./api.js";
import { mostrarError } from "./errores.js";
import { anunciar } from "./interfaz.js";

const INTERVALO = 1000;

// Sigue la tarea hasta que termine. `alLinea(lineas)` recibe cada tanda de
// líneas nuevas y `alEstado(tarea)` la descripción entera en cada vuelta
// (trae el avance de las tareas que lo informan). Devuelve la descripción
// final de la tarea, o null si se dejó de seguir con `detener()`.
export function seguir(tarea, { alLinea, alEstado } = {}) {
  let detenido = false;
  let desde = 0;

  const promesa = (async () => {
    let actual = tarea;
    for (;;) {
      if (actual.lineas && actual.lineas.length && alLinea) alLinea(actual.lineas);
      if (alEstado) alEstado(actual);
      desde = actual.siguiente ?? desde;
      if (actual.estado !== "corriendo") return actual;
      await new Promise((r) => setTimeout(r, INTERVALO));
      if (detenido) return null;
      actual = await obtener(`/api/tareas/${encodeURIComponent(tarea.id)}?desde=${desde}`);
      if (detenido) return null;
    }
  })();

  return { promesa, detener: () => { detenido = true; } };
}

// La tarea más reciente de un grupo (para retomarla al volver), o null.
export async function ultima(grupo) {
  const datos = await obtener(`/api/tareas?grupo=${encodeURIComponent(grupo)}`);
  return datos.tarea;
}

// Lo que hace cada pantalla al seguir una tarea: deja de seguir la anterior
// (queda en `estado.seguimiento`), muestra el error si la consulta falla y,
// al terminar, libera la pantalla con `ocupar(false)`. Devuelve la tarea
// terminada, o null si no queda nada que hacer: se salió de la pantalla
// (`vigente()` es falso), otro seguimiento tomó su lugar o hubo un error.
export async function seguirEnPantalla(tarea, estado, { vigente, ocupar, alLinea, alEstado }) {
  if (estado.seguimiento) estado.seguimiento.detener();
  const seguimiento = seguir(tarea, { alLinea, alEstado });
  estado.seguimiento = seguimiento;

  let final;
  try {
    final = await seguimiento.promesa;
  } catch (e) {
    if (!vigente()) return null;
    ocupar(false);
    await mostrarError(e);
    return null;
  }
  if (final === null || !vigente() || estado.seguimiento !== seguimiento) return null;
  estado.seguimiento = null;
  ocupar(false);
  return final;
}

// Pide cancelar la tarea en curso del grupo, si la hay.
export async function cancelarUltima(grupo) {
  const tarea = await ultima(grupo).catch(() => null);
  if (!tarea || tarea.estado !== "corriendo") return;
  anunciar("Cancelando…");
  try {
    await enviar(`/api/tareas/${encodeURIComponent(tarea.id)}/cancelar`);
  } catch (e) {
    await mostrarError(e);
  }
}
