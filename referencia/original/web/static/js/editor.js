// Editor de archivos de texto del servidor.
//
// Es un <textarea> común: el control que mejor funciona con lectores de
// pantalla. Al guardar se manda el texto junto con la firma (fecha y tamaño)
// que tenía el archivo al abrirlo; si en el servidor cambió desde entonces,
// se pregunta antes de pisarlo.

import { consulta, enviar, obtener, sesion } from "./api.js";
import * as dialogos from "./dialogos.js";
import { mostrarError } from "./errores.js";
import { $, anunciar, mostrarVista } from "./interfaz.js";
import { comoRoot } from "./privilegios.js";

const estado = {
  archivo: null,      // {ruta, nombre, firma, crlf, bom}
  guardado: "",       // texto tal como está en el servidor
  comoRoot: false,    // se aceptó guardar como root: no se vuelve a preguntar
  guardando: false,
};

const esRoot = () => Boolean(sesion.conexion && sesion.conexion.root);

export function hayCambios() {
  return estado.archivo !== null && $("texto-editor").value !== estado.guardado;
}

function volverAArchivos() {
  location.hash = "#/archivos";
}

export async function mostrar(ruta) {
  if (!ruta) {
    volverAArchivos();
    return;
  }
  mostrarVista("editor", `Editar ${ruta.split("/").pop()}`);
  $("editor-ruta").textContent = `Ruta: ${ruta}`;
  const texto = $("texto-editor");
  texto.value = "";
  texto.disabled = true;
  estado.archivo = null;
  anunciar("Abriendo el archivo…");

  let datos;
  try {
    datos = await obtener(`/api/archivos/contenido?${consulta({ ruta })}`);
  } catch (e) {
    anunciar("");
    if (["binario", "codificacion", "grande"].includes(e.codigo)) {
      await dialogos.avisar(e.message, "Abrir archivo");
    } else {
      await mostrarError(e, "Abrir archivo");
    }
    volverAArchivos();
    return;
  }

  estado.archivo = datos;
  estado.guardado = datos.texto;
  estado.comoRoot = false;
  texto.value = datos.texto;
  texto.disabled = false;
  $("etiqueta-editor").textContent = `Contenido de ${datos.nombre}`;
  texto.setSelectionRange(0, 0);
  texto.focus();
  anunciar(`Se abrió '${datos.nombre}'. Control+S guarda en el servidor.`);
}

async function intentarGuardar(extra) {
  const { ruta, firma, crlf, bom } = estado.archivo;
  return enviar("/api/archivos/guardar", {
    ruta, firma, crlf, bom, texto: $("texto-editor").value,
    root: estado.comoRoot, ...extra,
  });
}

export async function guardar() {
  if (!estado.archivo || estado.guardando) return false;
  estado.guardando = true;
  const texto = $("texto-editor").value;
  const nombre = estado.archivo.nombre;
  anunciar("Guardando…");
  try {
    let forzar = false;
    for (;;) {
      try {
        const datos = await comoRoot(() => intentarGuardar({ forzar }));
        if (datos === null) {
          anunciar(`No se guardó '${nombre}' en el servidor.`);
          return false;
        }
        estado.archivo.firma = datos.firma;
        estado.guardado = texto;
        anunciar(datos.mensaje);
        return true;
      } catch (e) {
        if (e.codigo === "conflicto") {
          if (!(await dialogos.confirmar(e.message, "Conflicto al guardar"))) {
            anunciar(`No se guardó '${nombre}' en el servidor. Los cambios `
                     + "siguen en el editor.");
            return false;
          }
          forzar = true;
        } else if (e.codigo === "falta_permiso" && !estado.comoRoot) {
          // Con la sesión ya elevada no hace falta preguntar.
          if (!esRoot() && !(await dialogos.confirmar(e.message, "Permiso denegado"))) {
            anunciar(`No se guardó '${nombre}' en el servidor: falta permiso `
                     + "de escritura.");
            return false;
          }
          estado.comoRoot = true;
        } else {
          await mostrarError(e, "Guardar");
          anunciar(`No se pudo guardar '${nombre}'. Los cambios siguen en el editor.`);
          return false;
        }
      }
    }
  } finally {
    estado.guardando = false;
  }
}

// Antes de salir del editor. true si se puede salir.
export async function puedeSalir() {
  if (!hayCambios()) return true;
  return dialogos.confirmar(
    `'${estado.archivo.nombre}' tiene cambios sin guardar.\n\n`
    + "Si sale, esos cambios se pierden. ¿Desea salir igual?",
    "Cambios sin guardar");
}

export function cerrado() {
  estado.archivo = null;
  estado.guardado = "";
  $("texto-editor").value = "";
}

export function iniciar() {
  $("form-editor").addEventListener("submit", (e) => {
    e.preventDefault();
    guardar();
  });
  $("cerrar-editor").addEventListener("click", volverAArchivos);
  $("texto-editor").addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "s") {
      e.preventDefault();
      guardar();
    }
  });
  // Cerrar la pestaña o recargar con cambios: el navegador pregunta.
  window.addEventListener("beforeunload", (e) => {
    if (hayCambios()) e.preventDefault();
  });
}
