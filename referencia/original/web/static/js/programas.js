// Administrador de programas.
//
// La lista completa queda en el servidor; aquí se piden los paquetes que
// coinciden con la búsqueda, de a 200. Cargar la lista, instalar,
// desinstalar y purgar son operaciones largas: corren como tareas del
// servidor y su salida se ve en vivo en el panel "Operación".

import { consulta, enviar, obtener } from "./api.js";
import * as dialogos from "./dialogos.js";
import { mostrarError } from "./errores.js";
import { $, anexarSalida, anunciar } from "./interfaz.js";
import { comoRoot } from "./privilegios.js";
import { seguirEnPantalla, ultima } from "./seguimiento.js";

const GRUPO = "paquetes";
const TRAMO = 200;
// Milisegundos entre que se elige un paquete y se piden sus detalles:
// recorrer la tabla con las flechas no lanza una consulta por fila.
const RETARDO_DETALLE = 400;

const estado = {
  filas: [],
  desde: 0,
  elegido: null,
  acciones: { instalar: false, desinstalar: false, purgar: false },
  ocupado: false,
  seguimiento: null,
  esperaDetalle: null,
  pedidoDetalle: 0,
};

const boton = (clave) => document.querySelector(`[data-paquete="${clave}"]`);

// Cambia cada vez que se entra o se sale de la pantalla. Un seguimiento que
// arrancó en otra visita lo compara al despertar y, si ya no es el mismo, no
// toca nada: la visita actual lleva su propio seguimiento.
let visita = 0;

// Operaciones cuyo resultado ya se le mostró al usuario.
const vistas = new Set();

// --- Entrar y salir de la pantalla -----------------------------------------

export async function mostrar() {
  visita++;
  try {
    const tarea = await ultima(GRUPO);
    if (tarea && tarea.estado === "corriendo") {
      // Había una operación en marcha: se retoma y, al terminar, se sigue.
      await seguirTarea(tarea);
      return;
    }
    if (tarea && !vistas.has(tarea.id) && tarea.resultado && tarea.resultado.encabezado) {
      // Terminó mientras se estaba en otra pantalla: se cuenta cómo fue.
      // Se usa el mismo diálogo que cuando se la sigue en vivo.
      vistas.add(tarea.id);
      anunciar(`Última operación: ${tarea.resultado.estado}`);
      await dialogos.mostrarTexto(
        tarea.titulo,
        `Terminó mientras estaba en otra pantalla. ${tarea.resultado.encabezado}`,
        tarea.lineas.join("\n"));
    }
  } catch (e) {
    await mostrarError(e);
    return;
  }
  await cargarLista(false);
}

export function salir() {
  visita++;
  if (estado.seguimiento) estado.seguimiento.detener();
  estado.seguimiento = null;
  // Si la operación sigue, al volver se retoma y se vuelve a marcar ocupado.
  estado.ocupado = false;
  clearTimeout(estado.esperaDetalle);
}

// --- Lista -------------------------------------------------------------------

async function cargarLista(recargar) {
  let datos;
  try {
    datos = await enviar("/api/programas/cargar", { recargar });
  } catch (e) {
    if (e.codigo === "ocupado" && e.datos.tarea) {
      await seguirTarea(e.datos.tarea);
      return;
    }
    await mostrarError(e);
    return;
  }
  if (datos.listo) {
    await buscar();
  } else {
    await seguirTarea(datos.tarea);
  }
}

async function buscar({ mas = false } = {}) {
  const desde = mas ? estado.filas.length : 0;
  let datos;
  try {
    datos = await obtener(`/api/programas?${consulta({
      texto: $("texto-busqueda").value, modo: $("modo-busqueda").value,
      desde, cantidad: TRAMO,
    })}`);
  } catch (e) {
    if (e.codigo === "sin_lista") {
      await cargarLista(false);
      return;
    }
    await mostrarError(e);
    return;
  }

  $("programas-gestor").textContent = `Gestor: ${datos.gestor}. ${datos.resumen_lista}`;
  $("col-origen").textContent = datos.etiqueta_origen;
  estado.filas = mas ? estado.filas.concat(datos.filas) : datos.filas;
  const mostrados = estado.filas.length;
  $("leyenda-paquetes").textContent = datos.hay_mas
    ? `${datos.resumen}. Se muestran los primeros ${mostrados}.`
    : datos.resumen;

  const nuevas = datos.filas.map((registro, i) => filaPaquete(registro, desde + i));
  if (mas) $("cuerpo-paquetes").append(...nuevas);
  else $("cuerpo-paquetes").replaceChildren(...nuevas);
  $("mostrar-mas").hidden = !datos.hay_mas;

  if (!estado.filas.some((r) => r.nombre === estado.elegido)) elegir(null);
  // El paquete elegido sigue en la lista, pero su estado pudo cambiar (se
  // acaba de instalar, por ejemplo): se vuelven a pedir sus detalles.
  else if (!mas) elegir(estado.elegido);
  if (mas && nuevas.length) nuevas[0].querySelector("input").focus();
  anunciar(mas ? `Se agregaron ${nuevas.length} paquetes. ${$("leyenda-paquetes").textContent}`
               : $("leyenda-paquetes").textContent);
}

function filaPaquete(registro, indice) {
  const fila = document.createElement("tr");
  const id = `elegir-paquete-${indice}`;

  const celdaMarca = document.createElement("td");
  const radio = document.createElement("input");
  radio.type = "radio";
  radio.name = "elegir-paquete";
  radio.id = id;
  radio.value = registro.nombre;
  radio.checked = registro.nombre === estado.elegido;
  radio.setAttribute("aria-label", `Elegir ${registro.nombre}`);
  radio.addEventListener("change", () => elegir(registro.nombre));
  celdaMarca.appendChild(radio);
  fila.appendChild(celdaMarca);

  const nombre = document.createElement("th");
  nombre.scope = "row";
  const etiqueta = document.createElement("label");
  etiqueta.htmlFor = id;
  etiqueta.textContent = registro.nombre;
  nombre.appendChild(etiqueta);
  fila.appendChild(nombre);

  for (const valor of [registro.version, registro.estado, registro.origen]) {
    const celda = document.createElement("td");
    celda.textContent = valor;
    fila.appendChild(celda);
  }
  return fila;
}

// --- Selección y detalles ------------------------------------------------------

function elegir(nombre) {
  estado.elegido = nombre;
  estado.acciones = { instalar: false, desinstalar: false, purgar: false };
  actualizarDisponibilidad();
  clearTimeout(estado.esperaDetalle);
  $("t-detalles").textContent = nombre ? `Detalles de ${nombre}` : "Detalles";
  $("texto-detalles").value = nombre ? "Cargando…" : "";
  if (!nombre) return;
  estado.esperaDetalle = setTimeout(() => cargarDetalle(nombre), RETARDO_DETALLE);
}

async function cargarDetalle(nombre) {
  const numero = ++estado.pedidoDetalle;
  let datos;
  try {
    datos = await obtener(`/api/programas/detalle?${consulta({ nombre })}`);
  } catch (e) {
    if (numero === estado.pedidoDetalle) $("texto-detalles").value = e.message;
    return;
  }
  // Si mientras tanto se eligió otro paquete, esta respuesta ya no sirve.
  if (numero !== estado.pedidoDetalle || estado.elegido !== nombre) return;
  $("texto-detalles").value = datos.texto;
  estado.acciones = datos.acciones;
  actualizarDisponibilidad();
}

function actualizarDisponibilidad() {
  const libre = !estado.ocupado;
  boton("instalar").disabled = !(libre && estado.acciones.instalar);
  boton("desinstalar").disabled = !(libre && estado.acciones.desinstalar);
  boton("purgar").disabled = !(libre && estado.acciones.purgar);
  boton("actualizar").disabled = !libre;
}

// --- Tareas --------------------------------------------------------------------

async function seguirTarea(tarea) {
  const mia = visita;
  const panel = $("panel-tarea");
  const salida = $("salida-tarea");
  panel.hidden = false;
  $("t-tarea").textContent = tarea.titulo;
  $("estado-tarea").textContent = "En curso…";
  salida.value = "";
  estado.ocupado = true;
  actualizarDisponibilidad();
  anunciar(`${tarea.titulo}: en curso. La salida del servidor se ve en el panel de la operación.`);

  const final = await seguirEnPantalla(tarea, estado, {
    vigente: () => mia === visita,
    ocupar: (si) => { estado.ocupado = si; actualizarDisponibilidad(); },
    alLinea: (lineas) => anexarSalida(salida, lineas),
  });
  if (!final) return;
  await terminada(final, mia);
}

async function terminada(tarea, mia) {
  vistas.add(tarea.id);
  if (tarea.estado !== "terminada") {
    $("estado-tarea").textContent = `${tarea.titulo}: falló.`;
    anunciar(`${tarea.titulo}: falló.`);
    await mostrarError({ message: tarea.error, codigo: tarea.codigo_error }, tarea.titulo);
    return;
  }

  const resultado = tarea.resultado || {};
  if (resultado.encabezado) {
    // Una instalación o desinstalación: se cuenta cómo fue, con la salida
    // completa, y la lista se vuelve a leer porque cambió (aunque haya
    // fallado: puede haber quedado a medias).
    $("estado-tarea").textContent = resultado.estado;
    anunciar(resultado.estado);
    await dialogos.mostrarTexto(tarea.titulo, resultado.encabezado,
                                $("salida-tarea").value.trim());
    if (mia === visita) await cargarLista(true);
    return;
  }
  // La carga de la lista.
  $("estado-tarea").textContent = resultado.resumen || "Lista cargada.";
  await buscar();
}

// --- Operaciones ---------------------------------------------------------------

function exigirElegido(titulo) {
  if (!estado.elegido) dialogos.avisar("Seleccione un paquete de la lista", titulo);
  return estado.elegido;
}

async function operar(accion, nombre) {
  const datos = await comoRoot(() => enviar("/api/programas/operar", { accion, nombre }));
  if (datos === null) return;
  await seguirTarea(datos.tarea);
}

async function instalar() {
  const nombre = exigirElegido("Instalar");
  if (!nombre) return;
  if (!(await dialogos.confirmar(
    `¿Confirma la instalación de «${nombre}»?\n\n`
    + "Se instalarán también las dependencias que haga falta.", "Instalar"))) return;
  try {
    await operar("instalar", nombre);
  } catch (e) {
    await mostrarError(e, "Instalar");
  }
}

async function quitar(purgar) {
  const titulo = purgar ? "Purgar configuración" : "Desinstalar";
  const nombre = exigirElegido(titulo);
  if (!nombre) return;
  try {
    anunciar(`Comprobando qué implica la operación sobre «${nombre}»…`);
    // La simulación dice qué se lleva por delante la operación antes de
    // ejecutarla: quitar un paquete puede arrastrar todo lo que dependa de él.
    const simulacion = await comoRoot(() => enviar("/api/programas/simular", { nombre, purgar }));
    if (simulacion === null) return;
    if (simulacion.bloqueado) {
      anunciar(simulacion.estado);
      await dialogos.mostrarTexto(titulo, simulacion.encabezado, simulacion.texto);
      return;
    }
    const acepta = simulacion.afectados === null
      ? await dialogos.confirmar(simulacion.mensaje, titulo)
      : await dialogos.mostrarTexto(titulo, simulacion.mensaje,
                                    simulacion.afectados.join("\n"), { confirmar: true });
    if (!acepta) {
      anunciar("Operación cancelada");
      return;
    }
    await operar(purgar ? "purgar" : "desinstalar", nombre);
  } catch (e) {
    if (e.codigo === "sin_purga") await dialogos.avisar(e.message, titulo);
    else await mostrarError(e, titulo);
  }
}

// --- Arranque --------------------------------------------------------------------

let esperaBusqueda = null;

export function iniciar() {
  $("form-busqueda").addEventListener("submit", (e) => {
    e.preventDefault();
    clearTimeout(esperaBusqueda);
    buscar();
  });
  // Filtrar mientras se escribe: el filtro es en memoria del servidor, así
  // que es rápido.
  $("texto-busqueda").addEventListener("input", () => {
    clearTimeout(esperaBusqueda);
    esperaBusqueda = setTimeout(() => buscar(), 400);
  });
  $("modo-busqueda").addEventListener("change", () => buscar());
  $("mostrar-mas").addEventListener("click", () => buscar({ mas: true }));
  boton("instalar").addEventListener("click", instalar);
  boton("desinstalar").addEventListener("click", () => quitar(false));
  boton("purgar").addEventListener("click", () => quitar(true));
  boton("actualizar").addEventListener("click", () => cargarLista(true));
  actualizarDisponibilidad();
}

export function olvidar() {
  salir();
  estado.filas = [];
  estado.elegido = null;
  $("cuerpo-paquetes").replaceChildren();
  $("panel-tarea").hidden = true;
  $("texto-detalles").value = "";
}
