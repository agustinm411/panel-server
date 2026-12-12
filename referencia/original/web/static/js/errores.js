// Qué hacer con un error de la API que la pantalla no atendió por sí misma.

import * as dialogos from "./dialogos.js";
import { actualizarCabecera, anunciar } from "./interfaz.js";

export async function mostrarError(e, titulo = "Error") {
  anunciar("");
  switch (e.codigo) {
    case "sin_sesion":
      // La pantalla de entrada ya se muestra sola (ver app.js).
      return;
    case "sin_conexion":
      location.hash = "#/conectar";
      return;
    case "conexion_perdida":
      actualizarCabecera();
      await dialogos.error(e.message, "Conexión perdida");
      return;
    case "cancelada":
      anunciar(e.message);
      return;
    default:
      await dialogos.error(e.message, titulo);
  }
}
