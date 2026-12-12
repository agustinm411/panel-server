// Servidor: información del sistema.
//
// Los textos (etiquetas, tamaños, porcentajes) los arma el servidor
// (logica/servidor.py); la página solo los pone en secciones con una lista
// de definiciones, que el lector de pantalla recorre como pares.

import { obtener } from "./api.js";
import { mostrarError } from "./errores.js";
import { $, anunciar } from "./interfaz.js";

// Cada pedido lleva un número: si llega la respuesta de uno viejo (se pulsó
// Actualizar dos veces, o se cambió de conexión), se descarta.
let pedido = 0;

export function iniciar() {
  $("srv-actualizar").addEventListener("click", () => cargar());
}

export async function mostrar() {
  await cargar();
}

// Lo mostrado es de la conexión anterior: no vale para otra.
export function olvidar() {
  pedido += 1;
  $("srv-datos").replaceChildren();
  $("srv-aviso").hidden = true;
}

async function cargar() {
  const numero = ++pedido;
  const boton = $("srv-actualizar");
  boton.disabled = true;
  $("srv-datos").setAttribute("aria-busy", "true");
  anunciar("Obteniendo la información del sistema…");
  let datos;
  try {
    datos = await obtener("/api/servidor/info");
  } catch (e) {
    if (numero === pedido) {
      boton.disabled = false;
      $("srv-datos").removeAttribute("aria-busy");
      await mostrarError(e, "No se pudo obtener la información del sistema");
    }
    return;
  }
  if (numero !== pedido) return;
  boton.disabled = false;
  $("srv-datos").removeAttribute("aria-busy");

  const aviso = $("srv-aviso");
  aviso.textContent = datos.aviso || "";
  aviso.hidden = !datos.aviso;
  $("srv-datos").replaceChildren(...datos.secciones.map(dibujarSeccion));
  anunciar("Información del sistema actualizada.");
}

function dibujarSeccion(seccion, indice) {
  const bloque = document.createElement("section");
  bloque.className = "bloque";
  const titulo = document.createElement("h2");
  titulo.id = `srv-t-${indice}`;
  titulo.textContent = seccion.titulo;
  bloque.setAttribute("aria-labelledby", titulo.id);

  const lista = document.createElement("dl");
  lista.className = "datos";
  for (const { etiqueta, valor } of seccion.datos) {
    const termino = document.createElement("dt");
    termino.textContent = etiqueta;
    const definicion = document.createElement("dd");
    definicion.textContent = valor;
    lista.append(termino, definicion);
  }
  bloque.append(titulo, lista);
  return bloque;
}
