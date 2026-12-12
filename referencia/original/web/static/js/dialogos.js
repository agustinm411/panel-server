// Diálogos modales: avisos, preguntas, contraseñas y textos largos.
//
// Son <dialog> nativos abiertos con showModal(): el navegador encierra el
// foco dentro, Escape los cancela y el lector de pantalla los anuncia como
// diálogo. Al cerrarse, el foco vuelve a donde estaba antes de abrirlos.

import { $ } from "./interfaz.js";

export function abrir(dialogo, alAbrir) {
  const previo = document.activeElement;
  return new Promise((resolver) => {
    dialogo.returnValue = "";
    // El cierre se detecta mirando el atributo `open` y no con el evento
    // close: Chrome entrega ese evento recién al volver a dibujar la página,
    // y con la pestaña en segundo plano (o la ventana minimizada) no dibuja,
    // así que el diálogo quedaba cerrado sin que nadie se enterara.
    const observador = new MutationObserver(() => {
      if (dialogo.open) return;
      observador.disconnect();
      if (previo && previo.isConnected && typeof previo.focus === "function") {
        previo.focus();
      }
      resolver(dialogo.returnValue);
    });
    observador.observe(dialogo, { attributes: true, attributeFilter: ["open"] });
    dialogo.showModal();
    if (alAbrir) alAbrir();
  });
}

function mostrarMensaje(titulo, texto, { conCancelar, aceptar, cancelar, rol }) {
  const dialogo = $("dialogo-mensaje");
  $("dm-titulo").textContent = titulo;
  $("dm-texto").textContent = texto;
  $("dm-si").textContent = aceptar;
  $("dm-no").textContent = cancelar;
  $("dm-no").hidden = !conCancelar;
  dialogo.setAttribute("role", rol);
  // En una pregunta el foco arranca en la respuesta prudente: un Intro de
  // más no borra ni ejecuta nada.
  return abrir(dialogo, () => (conCancelar ? $("dm-no") : $("dm-si")).focus());
}

export async function avisar(texto, titulo = "Aviso") {
  await mostrarMensaje(titulo, texto, {
    conCancelar: false, aceptar: "Aceptar", cancelar: "", rol: "alertdialog",
  });
}

export async function error(texto, titulo = "Error") {
  await avisar(texto, titulo);
}

export async function confirmar(texto, titulo = "Confirmar") {
  const respuesta = await mostrarMensaje(titulo, texto, {
    conCancelar: true, aceptar: "Sí", cancelar: "No", rol: "alertdialog",
  });
  return respuesta === "si";
}

export async function pedirClave(titulo, etiqueta) {
  const dialogo = $("dialogo-clave");
  const campo = $("dc-clave");
  $("dc-titulo").textContent = titulo;
  $("dc-etiqueta").textContent = etiqueta;
  campo.value = "";
  const respuesta = await abrir(dialogo, () => campo.focus());
  const clave = campo.value;
  campo.value = "";
  return respuesta === "si" ? clave : null;
}

// Un texto largo para leer (la salida de una operación, la lista de
// paquetes afectados), con Aceptar o, si `confirmar`, Sí y No. El texto
// va en un cuadro de solo lectura: el lector de pantalla lo recorre línea
// por línea.
export async function mostrarTexto(titulo, encabezado, texto, { confirmar: pregunta = false } = {}) {
  $("dt-titulo").textContent = titulo;
  $("dt-encabezado").textContent = encabezado;
  $("dt-texto").value = texto;
  $("dt-si").textContent = pregunta ? "Sí" : "Aceptar";
  $("dt-no").textContent = "No";
  $("dt-no").hidden = !pregunta;
  const respuesta = await abrir($("dialogo-texto"),
                                () => (pregunta ? $("dt-no") : $("dt-texto")).focus());
  return respuesta === "si";
}

// Pide un texto de una línea (un nombre nuevo, por ejemplo). Devuelve el
// texto sin espacios alrededor, o null si se canceló.
export async function pedirTexto(titulo, etiqueta, valor = "") {
  const campo = $("de-campo");
  $("de-titulo").textContent = titulo;
  $("de-etiqueta").textContent = etiqueta;
  campo.value = valor;
  const respuesta = await abrir($("dialogo-entrada"), () => { campo.focus(); campo.select(); });
  return respuesta === "si" ? campo.value.trim() : null;
}
