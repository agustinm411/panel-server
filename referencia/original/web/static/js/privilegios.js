// Elevación de privilegios y reintento como root.
//
// Las órdenes van primero con la identidad del usuario conectado; si el
// servidor niega el permiso, se ofrece reintentarlas como root. Si para eso
// la sesión todavía no está elevada, se pide la contraseña de sudo (cuando
// hace falta) y se sigue.

import { enviar, obtener, sesion } from "./api.js";
import * as dialogos from "./dialogos.js";
import { actualizarCabecera, anunciar } from "./interfaz.js";

// Obtiene privilegios de root. true si quedaron disponibles.
export async function elevar() {
  const estado = await obtener("/api/root");
  if (estado.root) return true;

  let clave = "";
  if (estado.necesita_clave) {
    clave = await dialogos.pedirClave(
      "Elevación de privilegios",
      `Contraseña de sudo para ${estado.usuario || "el usuario remoto"}:`);
    if (clave === null) return false;
  }
  anunciar("Verificando privilegios…");
  try {
    await enviar("/api/elevar", { clave });
  } catch (e) {
    anunciar("");
    await dialogos.error(e.message);
    return false;
  }
  if (sesion.conexion) sesion.conexion.root = true;
  actualizarCabecera();
  anunciar("Sesión con privilegios de root.");
  return true;
}

// Ejecuta `hacer()`; si el servidor pide elevar, eleva y lo repite.
// Devuelve null si el usuario no quiso o no pudo elevar.
export async function comoRoot(hacer) {
  try {
    return await hacer();
  } catch (e) {
    if (e.codigo !== "necesita_root") throw e;
    if (!(await elevar())) return null;
    return hacer();
  }
}

// Ejecuta `hacer(root)` como el usuario conectado; si falta permiso,
// ofrece repetirlo como root. Devuelve null si el usuario no aceptó.
export async function conPermiso(hacer) {
  try {
    return await comoRoot(() => hacer(false));
  } catch (e) {
    if (e.codigo !== "falta_permiso") throw e;
    const pregunta = e.datos.pregunta ? `\n\n${e.datos.pregunta}` : "";
    if (!(await dialogos.confirmar(e.message + pregunta, "Permiso denegado"))) {
      return null;
    }
    return comoRoot(() => hacer(true));
  }
}
