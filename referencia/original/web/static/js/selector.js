// Selector de archivos del servidor.
//
// Un diálogo que recorre las carpetas del servidor con la misma API que el
// administrador de archivos. Sirve para elegir un archivo que ya existe
// (`elegirArchivo`), decidir dónde guardar uno nuevo (`guardarComo`), marcar
// varios archivos y carpetas a la vez (`elegirElementos`) o elegir una
// carpeta (`elegirCarpeta`). Pulsar una carpeta entra en ella; pulsar un
// archivo pone su nombre en el campo de abajo, y Aceptar confirma. Al marcar
// varios, cada fila tiene su casilla; al elegir una carpeta, vale la que
// está abierta.

import { consulta, obtener, sesion } from "./api.js";
import * as dialogos from "./dialogos.js";
import { $, anunciar } from "./interfaz.js";
import { conPermiso } from "./privilegios.js";
import { padre, unir as unirRuta } from "./rutas.js";

const estado = {
  modo: "elegir",       // "guardar", "elementos" o "carpeta"
  ruta: "",
  entradas: [],
};

// Lo escrito en el campo puede ser una ruta absoluta.
function unir(carpeta, nombre) {
  return nombre.startsWith("/") ? nombre : unirRuta(carpeta, nombre);
}

async function cargar(ruta) {
  $("ds-error").textContent = "";
  let datos;
  try {
    datos = await conPermiso((root) => obtener(`/api/archivos?${consulta({
      ruta, root: root || Boolean(sesion.conexion && sesion.conexion.root),
    })}`));
  } catch (e) {
    $("ds-error").textContent = e.message;
    $("ds-ruta").value = estado.ruta;
    return false;
  }
  if (datos === null) {
    $("ds-ruta").value = estado.ruta;
    return false;
  }
  estado.ruta = datos.ruta;
  estado.entradas = datos.entradas;
  $("ds-ruta").value = datos.ruta;
  dibujar();
  const n = datos.entradas.length;
  anunciar(`${n} elemento${n === 1 ? "" : "s"} en ${datos.ruta}`);
  return true;
}

function boton(texto, etiqueta, alPulsar) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "nombre";
  b.textContent = texto;
  if (etiqueta) b.setAttribute("aria-label", etiqueta);
  b.addEventListener("click", alPulsar);
  return b;
}

function fila(celdas, casilla = null) {
  const tr = document.createElement("tr");
  celdas.forEach((contenido, i) => {
    const celda = document.createElement(i === 0 ? "th" : "td");
    if (i === 0) {
      celda.scope = "row";
      if (casilla) celda.append(casilla, " ");
    }
    celda.append(contenido);
    tr.append(celda);
  });
  return tr;
}

function casillaPara(entrada) {
  const casilla = document.createElement("input");
  casilla.type = "checkbox";
  casilla.value = entrada.nombre;
  casilla.setAttribute("aria-label", `Marcar ${entrada.nombre}`);
  return casilla;
}

function dibujar() {
  const filas = [];
  if (estado.ruta !== "/") {
    filas.push(fila([boton("..", "Carpeta contenedora (..)", () => entrar(padre(estado.ruta))),
                     "Carpeta contenedora", "", ""]));
  }
  const marcando = estado.modo === "elementos";
  for (const e of estado.entradas) {
    let nombre;
    if (e.navegable) {
      nombre = boton(e.nombre, null, () => entrar(unir(estado.ruta, e.nombre)));
    } else if (marcando || estado.modo === "carpeta") {
      // Un archivo no se abre: se marca con su casilla, o no cuenta.
      nombre = document.createTextNode(e.nombre);
    } else {
      nombre = boton(e.nombre, null, () => {
        $("ds-nombre").value = e.nombre;
        $("ds-nombre").focus();
        anunciar(`Elegido ${e.nombre}. Pulse Aceptar.`);
      });
    }
    filas.push(fila([nombre, e.tipo_texto, e.tamano_texto, e.fecha],
                    marcando ? casillaPara(e) : null));
  }
  $("ds-cuerpo").replaceChildren(...filas);
  $("ds-leyenda").textContent = `Contenido de ${estado.ruta}`;
}

async function entrar(ruta) {
  if (await cargar(ruta)) {
    const primero = $("ds-cuerpo").querySelector("button, input");
    (primero || $("ds-ruta")).focus();
  }
}

// Lo elegido, comprobado: la ruta (o las rutas al marcar varios), o null.
function rutaElegida() {
  if (estado.modo === "carpeta") return estado.ruta;
  if (estado.modo === "elementos") {
    const marcadas = [...$("ds-cuerpo").querySelectorAll("input:checked")]
      .map((c) => unir(estado.ruta, c.value));
    if (!marcadas.length) {
      $("ds-error").textContent = "Marque al menos un archivo o carpeta de la lista.";
      ($("ds-cuerpo").querySelector("input") || $("ds-ruta")).focus();
      return null;
    }
    return marcadas;
  }
  const nombre = $("ds-nombre").value.trim();
  const error = $("ds-error");
  if (!nombre) {
    error.textContent = estado.modo === "guardar"
      ? "Escriba el nombre del archivo." : "Elija un archivo de la lista.";
    $("ds-nombre").focus();
    return null;
  }
  const entrada = estado.entradas.find((e) => e.nombre === nombre);
  if (entrada && entrada.navegable) {
    error.textContent = `«${nombre}» es una carpeta.`;
    $("ds-nombre").focus();
    return null;
  }
  if (estado.modo === "elegir" && !nombre.includes("/") && !entrada) {
    error.textContent = `No existe «${nombre}» en ${estado.ruta}.`;
    $("ds-nombre").focus();
    return null;
  }
  return unir(estado.ruta, nombre);
}

let resultado = null;

async function abrirSelector({ modo, titulo, ruta = ".", nombre = "" }) {
  estado.modo = modo;
  resultado = null;
  $("ds-titulo").textContent = titulo;
  $("ds-etiqueta-nombre").textContent = modo === "guardar" ? "Nombre del archivo" : "Archivo elegido";
  $("ds-bloque-nombre").hidden = modo === "elementos" || modo === "carpeta";
  $("ds-ayuda").textContent = {
    elementos: "Marque lo que quiere elegir con la casilla de cada fila. Pulse una carpeta para entrar en ella.",
    carpeta: "Se elige la carpeta que está abierta. Pulse una carpeta para entrar en ella.",
  }[modo] || "";
  $("ds-nombre").value = nombre;
  $("ds-error").textContent = "";
  $("ds-cuerpo").replaceChildren();
  const dialogo = $("dialogo-selector");
  await dialogos.abrir(dialogo, async () => {
    if (!(await cargar(ruta)) && ruta !== ".") await cargar(".");
    $("ds-ruta").focus();
  });
  return resultado;
}

export function elegirArchivo({ titulo, ruta }) {
  return abrirSelector({ modo: "elegir", titulo, ruta });
}

export function guardarComo({ titulo, ruta, nombre }) {
  return abrirSelector({ modo: "guardar", titulo, ruta, nombre });
}

// Devuelve la lista de rutas marcadas, o null.
export function elegirElementos({ titulo, ruta }) {
  return abrirSelector({ modo: "elementos", titulo, ruta });
}

export function elegirCarpeta({ titulo, ruta }) {
  return abrirSelector({ modo: "carpeta", titulo, ruta });
}

export function iniciar() {
  $("ds-ir").addEventListener("click", () => entrar($("ds-ruta").value.trim() || "."));
  // Intro en la ruta va a esa carpeta; no acepta el diálogo.
  $("ds-ruta").addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      entrar($("ds-ruta").value.trim() || ".");
    }
  });
  $("form-selector").addEventListener("submit", (evento) => {
    if (!evento.submitter || evento.submitter.value !== "si") {
      // Intro en el campo del nombre llega sin botón: cuenta como Aceptar.
      if (evento.submitter) return;
    }
    const ruta = rutaElegida();
    if (!ruta) {
      evento.preventDefault();
      return;
    }
    resultado = ruta;
  });
}
