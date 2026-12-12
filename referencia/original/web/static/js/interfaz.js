// Lo común a todas las pantallas: cambiar de vista, anunciar y la cabecera.

import { sesion } from "./api.js";

export const $ = (id) => document.getElementById(id);

const TITULO = "Panel de Administración";

// Anuncia un texto en la línea de estado, que es una región viva: el
// lector de pantalla lo lee sin que el foco se mueva.
export function anunciar(texto) {
  const estado = $("estado");
  // Vaciar primero hace que un texto repetido se vuelva a leer. La pausa es
  // con setTimeout y no con requestAnimationFrame, que no corre mientras la
  // pestaña está en segundo plano y dejaría el aviso sin mostrar.
  clearTimeout(pendiente);
  estado.textContent = "";
  pendiente = setTimeout(() => { estado.textContent = texto || ""; }, 50);
}

let pendiente = null;

let vistaActual = null;

export function vista() {
  return vistaActual;
}

// Muestra una sección y lleva el foco a su título, para que el lector de
// pantalla anuncie en qué pantalla se está.
export function mostrarVista(nombre, titulo) {
  for (const seccion of document.querySelectorAll("[data-vista]")) {
    seccion.hidden = seccion.dataset.vista !== nombre;
  }
  const seccion = document.querySelector(`[data-vista="${nombre}"]`);
  const encabezado = seccion.querySelector("h1");
  if (titulo) encabezado.textContent = titulo;
  document.title = encabezado.textContent === TITULO
    ? TITULO : `${encabezado.textContent} — ${TITULO}`;
  if (vistaActual !== nombre || titulo) {
    encabezado.focus();
  }
  vistaActual = nombre;
}

export function actualizarCabecera() {
  const cuenta = $("cuenta");
  cuenta.hidden = !sesion.usuario;
  if (!sesion.usuario) return;

  const c = sesion.conexion;
  let texto = `Usuario web: ${sesion.usuario}.`;
  if (c && c.activa) {
    texto += ` Conectado a ${c.descripcion}`;
    if (c.contenedor) texto += `, dentro del contenedor ${c.contenedor}`;
    if (c.contenedor_perdido) texto += " (el contenedor ya no está en marcha)";
    texto += c.root ? ", con privilegios de root." : ".";
  } else if (c) {
    texto += " La conexión SSH se perdió.";
  } else {
    texto += " Sin conexión SSH.";
  }
  $("resumen-sesion").textContent = texto;
  $("boton-desconectar").hidden = !c;
}

// --- Paneles de las operaciones largas ----------------------------------------

// Lo que se conserva en el cuadro de salida de una operación. Más que eso
// haría lento cada agregado (el cuadro se vuelve a medir entero) y no aporta:
// lo que explica un fallo está al final.
const MAXIMO_SALIDA = 1_000_000;

// Agrega líneas al cuadro de salida y lo deja mostrando la última.
export function anexarSalida(salida, lineas) {
  let texto = salida.value + lineas.join("\n") + "\n";
  if (texto.length > MAXIMO_SALIDA) {
    texto = texto.slice(texto.indexOf("\n", texto.length - MAXIMO_SALIDA) + 1);
  }
  salida.value = texto;
  salida.scrollTop = salida.scrollHeight;
}

// El panel de avance de una operación (`prefijo`-panel, -barra, -detalle...).
// Sin porcentaje la barra queda indeterminada: es preferible a inventar un
// número que no significa nada (exportar, por ejemplo, no sabe de antemano
// cuánto va a ocupar el volcado; el detalle dice cuánto lleva).
export function mostrarAvance(prefijo, tarea) {
  $(`${prefijo}-panel`).hidden = false;
  $(`${prefijo}-t-avance`).textContent = tarea.titulo;
  $(`${prefijo}-etiqueta-barra`).textContent = `Avance de: ${tarea.titulo}`;
  const progreso = tarea.progreso || {};
  const barra = $(`${prefijo}-barra`);
  if (progreso.porcentaje === null || progreso.porcentaje === undefined) barra.removeAttribute("value");
  else barra.value = progreso.porcentaje;
  $(`${prefijo}-detalle`).textContent = progreso.detalle || "";
  const ultima = $(`${prefijo}-ultima`);
  if (ultima) ultima.textContent = progreso.ultima || "";
}

// Para `seguir`: muestra el avance en el panel y lo anuncia de a cuartos
// (más seguido sería una letanía). No hace nada si ya no es `vigente()`.
export function alAvanzar(prefijo, vigente) {
  let cuarto = -1;
  return (actual) => {
    if (!vigente()) return;
    mostrarAvance(prefijo, actual);
    const porcentaje = actual.progreso && actual.progreso.porcentaje;
    if (typeof porcentaje === "number" && porcentaje < 100 && Math.floor(porcentaje / 25) !== cuarto) {
      cuarto = Math.floor(porcentaje / 25);
      if (cuarto > 0) anunciar(actual.progreso.detalle);
    }
  };
}
