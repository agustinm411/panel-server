// Administrador de archivos.
//
// La lista es una tabla: cada fila tiene una casilla nativa para
// seleccionarla y el nombre como botón para abrirla (entrar a la carpeta o
// editar el archivo). Así el lector de pantalla anuncia el estado de cada
// casilla y la cabecera de cada columna sin nada fabricado a mano.

import { consulta, descargar as bajar, enviar, obtener, sesion, subirConAvance } from "./api.js";
import { desdeArchivos } from "./compresion.js";
import * as dialogos from "./dialogos.js";
import { mostrarError } from "./errores.js";
import { sugerenciasPara } from "./formulario.js";
import { $, anunciar } from "./interfaz.js";
import { comoRoot, conPermiso } from "./privilegios.js";
import { padre, unir } from "./rutas.js";

const REQUIEREN_SELECCION = ["descargar", "comprimir", "copiar", "cortar",
                             "eliminar", "permisos", "propietario"];

// Por tanda de subida: el servidor limita cuántos archivos acepta en una
// sola petición, y tandas más chicas dan un avance más fiel.
const ARCHIVOS_POR_TANDA = 100;
const BYTES_POR_TANDA = 64 * 1024 * 1024;

const estado = {
  ruta: "",
  entradas: [],
  marcadas: new Set(),
  portapapeles: null,     // {rutas, cortar}
  cancelar: null,         // corta la subida en curso
  tamanos: new Map(),     // nombre de carpeta -> lo que respondió /tamano
  medicion: 0,            // sube con cada listado: descarta mediciones viejas
};

// Cuántas carpetas se miden a la vez: cada una es un `du` en el servidor.
const MEDICIONES_EN_PARALELO = 4;

// --- Textos ---------------------------------------------------------------------

function plural(cantidad) {
  return cantidad === 1 ? "" : "s";
}

function elementos(cantidad, participio) {
  const s = plural(cantidad);
  return `${cantidad} elemento${s} ${participio}${s}`;
}

function mensajeSupresion(entradas) {
  let mensaje;
  if (entradas.length > 1) {
    mensaje = "¿Confirma la supresión de múltiples archivos?";
  } else if (entradas[0].tipo === "d") {
    mensaje = `¿Confirma la supresión de la carpeta '${entradas[0].nombre}'?`;
  } else {
    mensaje = `¿Confirma la supresión del archivo '${entradas[0].nombre}'?`;
  }
  if (entradas.some((e) => e.tipo === "d")) {
    mensaje += "\n\nSe eliminará también todo su contenido.";
  }
  return mensaje;
}

function descripcion(entradas) {
  return entradas.length === 1
    ? `Elemento: ${entradas[0].nombre}`
    : `${entradas.length} elementos seleccionados`;
}

function seleccion() {
  return estado.entradas.filter((e) => estado.marcadas.has(e.nombre));
}

function rutasDe(entradas) {
  return entradas.map((e) => unir(estado.ruta, e.nombre));
}

const esRoot = () => Boolean(sesion.conexion && sesion.conexion.root);

// --- Listado -----------------------------------------------------------------

export async function cargar(ruta, { enfocar = "primera" } = {}) {
  let datos;
  try {
    datos = await conPermiso((root) =>
      obtener(`/api/archivos?${consulta({ ruta, root: root || esRoot() })}`));
  } catch (e) {
    $("campo-ruta").value = estado.ruta;
    await mostrarError(e, "No se pudo abrir la carpeta");
    return false;
  }
  if (datos === null) {
    $("campo-ruta").value = estado.ruta;
    return false;
  }

  const cambio = datos.ruta !== estado.ruta;
  const enfocado = recordarFoco();
  estado.ruta = datos.ruta;
  estado.entradas = datos.entradas;
  if (cambio) estado.marcadas.clear();
  // Lo que ya no existe deja de estar seleccionado.
  const nombres = new Set(datos.entradas.map((e) => e.nombre));
  for (const nombre of [...estado.marcadas]) {
    if (!nombres.has(nombre)) estado.marcadas.delete(nombre);
  }
  try {
    sessionStorage.setItem("ruta-archivos", estado.ruta);
  } catch { /* sin almacenamiento, al recargar se vuelve a la carpeta personal */ }

  $("campo-ruta").value = estado.ruta;
  estado.tamanos.clear();
  dibujar();
  medirCarpetas(datos.como_root);

  if (enfocar === "primera" && cambio) {
    const primero = $("cuerpo-archivos").querySelector("button");
    if (primero) primero.focus();
  } else if (enfocado) {
    restaurarFoco(enfocado);
  }

  const n = datos.entradas.length;
  const aviso = datos.aviso ? `  Avisos: ${datos.aviso}` : "";
  anunciar(`${n} elemento${plural(n)} en ${estado.ruta}${aviso}`);
  return true;
}

// --- Tamaño de las carpetas ----------------------------------------------------

// Medir una carpeta es recorrerla entera con `du`, así que no va en el
// listado: se pide después, de a unas pocas, y cada celda se completa cuando
// llega su valor. Si mientras tanto se vuelve a listar, lo pendiente se
// abandona y lo que llegue tarde se descarta.
async function medirCarpetas(comoRoot) {
  const medicion = ++estado.medicion;
  const ruta = estado.ruta;
  const pendientes = estado.entradas.filter((e) => e.tipo === "d").map((e) => e.nombre);

  async function trabajador() {
    while (pendientes.length && medicion === estado.medicion) {
      const nombre = pendientes.shift();
      let tamano;
      try {
        tamano = await obtener(`/api/archivos/tamano?${consulta({
          ruta: unir(ruta, nombre), root: comoRoot })}`);
      } catch (e) {
        tamano = { texto: "—", motivo: e.message || "No se pudo medir" };
      }
      if (medicion !== estado.medicion) return;
      estado.tamanos.set(nombre, tamano);
      const fila = [...$("cuerpo-archivos").rows].find((f) => f.dataset.nombre === nombre);
      if (fila) mostrarTamano(fila.cells[3], tamano);
    }
  }

  await Promise.all(Array.from({ length: MEDICIONES_EN_PARALELO }, trabajador));
}

function mostrarTamano(celda, tamano) {
  if (!tamano) {
    celda.textContent = "Calculando…";
    celda.title = "";
    return;
  }
  celda.textContent = tamano.texto;
  celda.title = tamano.motivo || "";
  // El title no lo leen todos los lectores de pantalla.
  if (tamano.motivo) {
    const aviso = document.createElement("span");
    aviso.className = "solo-lector";
    aviso.textContent = ` (${tamano.motivo})`;
    celda.appendChild(aviso);
  }
}

function recordarFoco() {
  const activo = document.activeElement;
  const fila = activo && activo.closest("#cuerpo-archivos tr");
  if (!fila) return null;
  return { nombre: fila.dataset.nombre, casilla: activo.type === "checkbox" };
}

function restaurarFoco({ nombre, casilla }) {
  const fila = [...$("cuerpo-archivos").rows].find((f) => f.dataset.nombre === nombre);
  const destino = fila && fila.querySelector(casilla ? "input" : "button");
  (destino || $("tabla-archivos").querySelector("button") || $("t-archivos")).focus();
}

function celda(fila, texto, etiqueta = "td") {
  const c = document.createElement(etiqueta);
  c.textContent = texto;
  fila.appendChild(c);
  return c;
}

function dibujar() {
  const cuerpo = $("cuerpo-archivos");
  cuerpo.replaceChildren();
  $("leyenda-tabla").textContent = `Contenido de ${estado.ruta}`;

  if (estado.ruta !== "/") {
    const fila = document.createElement("tr");
    fila.dataset.nombre = "..";
    celda(fila, "");
    const nombre = celda(fila, "", "th");
    nombre.scope = "row";
    const boton = document.createElement("button");
    boton.type = "button";
    boton.className = "nombre";
    boton.textContent = "..";
    boton.setAttribute("aria-label", "Carpeta contenedora (..)");
    boton.addEventListener("click", subirNivel);
    nombre.appendChild(boton);
    celda(fila, "Carpeta contenedora");
    for (let i = 0; i < 5; i++) celda(fila, "");
    cuerpo.appendChild(fila);
  }

  for (const entrada of estado.entradas) {
    const fila = document.createElement("tr");
    fila.dataset.nombre = entrada.nombre;
    const marcada = estado.marcadas.has(entrada.nombre);
    fila.classList.toggle("marcada", marcada);

    const celdaMarca = celda(fila, "");
    const casilla = document.createElement("input");
    casilla.type = "checkbox";
    casilla.checked = marcada;
    casilla.setAttribute("aria-label", `Seleccionar ${entrada.nombre}`);
    casilla.addEventListener("change", () => {
      if (casilla.checked) estado.marcadas.add(entrada.nombre);
      else estado.marcadas.delete(entrada.nombre);
      fila.classList.toggle("marcada", casilla.checked);
      actualizarDisponibilidad();
    });
    celdaMarca.appendChild(casilla);

    const nombre = celda(fila, "", "th");
    nombre.scope = "row";
    const boton = document.createElement("button");
    boton.type = "button";
    boton.className = "nombre";
    boton.textContent = entrada.nombre;
    boton.addEventListener("click", () => abrirEntrada(entrada));
    nombre.appendChild(boton);

    celda(fila, entrada.tipo_texto);
    const celdaTamano = celda(fila, entrada.tamano_texto);
    if (entrada.tipo === "d") mostrarTamano(celdaTamano, estado.tamanos.get(entrada.nombre));
    celda(fila, entrada.permisos);
    celda(fila, entrada.usuario);
    celda(fila, entrada.grupo);
    celda(fila, entrada.fecha);
    cuerpo.appendChild(fila);
  }

  if (!estado.entradas.length) {
    const fila = document.createElement("tr");
    const vacio = celda(fila, "La carpeta está vacía.");
    vacio.colSpan = 8;
    vacio.className = "vacio";
    cuerpo.appendChild(fila);
  }
  actualizarDisponibilidad();
}

function actualizarDisponibilidad() {
  const hay = estado.marcadas.size > 0;
  for (const clave of REQUIEREN_SELECCION) boton(clave).disabled = !hay;
  boton("pegar").disabled = !estado.portapapeles;
  boton("subir_nivel").disabled = !estado.ruta || estado.ruta === "/";

  const todo = $("marcar-todo");
  const total = estado.entradas.length;
  todo.checked = total > 0 && estado.marcadas.size === total;
  todo.indeterminate = hay && estado.marcadas.size < total;
  todo.disabled = total === 0;
}

function boton(clave) {
  return document.querySelector(`[data-accion="${clave}"]`);
}

function marcarTodo() {
  const todo = $("marcar-todo").checked;
  estado.marcadas = new Set(todo ? estado.entradas.map((e) => e.nombre) : []);
  for (const fila of $("cuerpo-archivos").rows) {
    const casilla = fila.querySelector("input");
    if (!casilla) continue;
    casilla.checked = todo;
    fila.classList.toggle("marcada", todo);
  }
  actualizarDisponibilidad();
  anunciar(todo ? `${estado.marcadas.size} elementos seleccionados` : "Ninguno seleccionado");
}

// --- Navegación ------------------------------------------------------------

function abrirEntrada(entrada) {
  const ruta = unir(estado.ruta, entrada.nombre);
  if (entrada.navegable) {
    cargar(ruta);
  } else {
    abrirEnEditor(ruta);
  }
}

function abrirEnEditor(ruta) {
  try {
    sessionStorage.setItem("ruta-editor", ruta);
  } catch { /* el editor también la recibe por la dirección */ }
  location.hash = `#/editor?${consulta({ ruta })}`;
}

function subirNivel() {
  if (estado.ruta && estado.ruta !== "/") cargar(padre(estado.ruta));
}

function exigirSeleccion(accion) {
  const elegidas = seleccion();
  if (!elegidas.length) {
    dialogos.avisar("Seleccione al menos un archivo o carpeta", accion);
  }
  return elegidas;
}

// --- Subida ------------------------------------------------------------------

function tandas(archivos) {
  const lista = [];
  let actual = [];
  let bytes = 0;
  for (const item of archivos) {
    if (actual.length && (actual.length >= ARCHIVOS_POR_TANDA
                          || bytes + item.archivo.size > BYTES_POR_TANDA)) {
      lista.push(actual);
      actual = [];
      bytes = 0;
    }
    actual.push(item);
    bytes += item.archivo.size;
  }
  if (actual.length) lista.push(actual);
  return lista;
}

const MOTIVO_ILEGIBLE = "el navegador no pudo leerlo (está en uso por otro "
                        + "programa, cambió desde que se eligió la carpeta, "
                        + "o no está descargado de la nube)";

function motivoDe(error) {
  return error && error.name === "NotFoundError" ? "ya no existe" : MOTIVO_ILEGIBLE;
}

// Al elegir una carpeta el navegador toma todos sus archivos sin comprobar
// que pueda leerlos; si al mandar la tanda falla uno, corta la petición
// entera sin avisar cuál. Leer el principio de cada archivo justo antes lo
// detecta a tiempo, y así solo se omite ese.
async function motivoIlegible(archivo) {
  try {
    await archivo.slice(0, 1).arrayBuffer();
    return null;
  } catch (e) {
    return motivoDe(e);
  }
}

// Si una petición se corta sin respuesta, puede ser el servidor o un
// archivo que el navegador no pudo leer. Que el servidor conteste a algo
// pequeño distingue los dos casos.
async function servidorResponde() {
  try {
    await obtener("/api/estado");
    return true;
  } catch (e) {
    return e.codigo !== "red";
  }
}

function primerNivel(relativas) {
  return [...new Set(relativas.map((r) => r.split("/")[0]))];
}

class Subida {
  constructor(destino, items, carpetas, omitidos) {
    this.destino = destino;
    this.items = items;
    this.carpetas = carpetas;        // rutas relativas, para crearlas aunque estén vacías
    this.omitidos = omitidos;        // "ruta: motivo" de lo que no se pudo subir
    this.total = items.reduce((suma, i) => suma + i.archivo.size, 0) || 1;
    this.hechos = 0;
    this.ultimoAnuncio = -1;
  }

  avisar(cargados) {
    const porcentaje = Math.min(100, Math.floor(((this.hechos + cargados) / this.total) * 100));
    $("barra-progreso").value = porcentaje;
    $("texto-progreso").textContent = `Subiendo a ${this.destino}: ${porcentaje}%`;
    // Se anuncia de a cuartos: más seguido sería una letanía.
    const cuarto = Math.floor(porcentaje / 25);
    if (cuarto !== this.ultimoAnuncio && porcentaje < 100) {
      this.ultimoAnuncio = cuarto;
      anunciar(`${porcentaje}%`);
    }
  }

  omitir(item, motivo) {
    this.omitidos.push(`${item.relativa}: ${motivo}`);
    this.hechos += item.archivo.size;
  }

  // Una petición con esos archivos (y las carpetas, la primera vez).
  async mandar(tanda) {
    const formulario = new FormData();
    formulario.append("destino", this.destino);
    for (const carpeta of this.carpetas) formulario.append("carpetas", carpeta);
    for (const { archivo, relativa } of tanda) {
      formulario.append("archivos", archivo, archivo.name);
      formulario.append("rutas", relativa);
    }
    const { promesa, cancelar } = subirConAvance(
      "/api/archivos/subir", formulario,
      (cargados, totalTanda) => this.avisar(Math.min(cargados, totalTanda)));
    estado.cancelar = cancelar;
    await promesa;
    this.carpetas = [];
    this.hechos += tanda.reduce((suma, i) => suma + i.archivo.size, 0);
  }

  async mandarTanda(tanda) {
    const legibles = [];
    for (const item of tanda) {
      const motivo = await motivoIlegible(item.archivo);
      if (motivo === null) legibles.push(item);
      else this.omitir(item, motivo);
    }
    if (!legibles.length && !this.carpetas.length) return;
    try {
      await this.mandar(legibles);
    } catch (e) {
      if (e.codigo !== "red") throw e;
      if (legibles.length > 1) {
        // Algún archivo cambió entre la comprobación y el envío: se busca
        // cuál mandándolos de a uno, y la subida sigue con los demás.
        for (const item of legibles) await this.mandarTanda([item]);
        return;
      }
      if (legibles.length === 1 && await servidorResponde()) {
        this.omitir(legibles[0], MOTIVO_ILEGIBLE);
        return;
      }
      throw e;
    }
  }

  async correr() {
    for (const tanda of tandas(this.items)) await this.mandarTanda(tanda);
    // Sin archivos legibles las carpetas todavía no se mandaron.
    if (this.carpetas.length) await this.mandar([]);
  }
}

async function subir(items, exito, { carpetas = [], omitidos = [] } = {}) {
  if (!items.length && !carpetas.length) return;
  const destino = estado.ruta;
  // Antes de mandar nada: si no se puede escribir, subirlo sería en vano.
  try {
    await enviar("/api/archivos/comprobar-subida", {
      destino,
      nombres: primerNivel([...items.map((i) => i.relativa), ...carpetas]),
    });
  } catch (e) {
    await mostrarError(e, "Subir al servidor");
    return;
  }

  const progreso = $("progreso");
  progreso.hidden = false;
  $("barra-progreso").value = 0;
  $("texto-progreso").textContent = `Subiendo a ${destino}…`;
  anunciar(`Subiendo a ${destino}…`);
  $("cancelar-progreso").focus();

  const subida = new Subida(destino, items, carpetas, omitidos);
  let completa = false;
  try {
    await subida.correr();
    completa = true;
  } catch (e) {
    if (e.codigo === "cancelada") {
      await dialogos.avisar("Transferencia cancelada. Puede haber quedado "
                            + "contenido a medio copiar.", "Subir al servidor");
    } else {
      await mostrarError(e, "Subir al servidor");
    }
  } finally {
    estado.cancelar = null;
    progreso.hidden = true;
  }

  // Se refresca en los dos casos: una subida interrumpida deja contenido a
  // medias que conviene ver.
  await cargar(destino, { enfocar: "ninguno" });
  boton("subir_archivos").focus();
  const cuantos = subida.omitidos.length;
  if (!completa) {
    anunciar("La subida quedó incompleta.");
  } else if (cuantos) {
    anunciar(`${exito}. Se omitió ${cuantos} archivo${plural(cuantos)}.`);
  } else {
    anunciar(exito);
  }
  if (cuantos) {
    await dialogos.mostrarTexto("Subir al servidor",
      "Estos archivos no se subieron:", subida.omitidos.join("\n"));
  }
}

function alElegirArchivos(entrada) {
  const archivos = [...entrada.files];
  entrada.value = "";
  const items = archivos.map((archivo) => ({ archivo, relativa: archivo.name }));
  subir(items, elementos(items.length, "subido") + ` a ${estado.ruta}`);
}

function exitoCarpeta(carpeta, cantidad) {
  return `Carpeta '${carpeta}' subida a ${estado.ruta} `
         + `(${cantidad} archivo${plural(cantidad)})`;
}

// Con el selector clásico (<input webkitdirectory>) el navegador solo
// entrega archivos: una subcarpeta vacía no aparece. Es lo que queda en
// los navegadores sin showDirectoryPicker.
function alElegirCarpeta(entrada) {
  const archivos = [...entrada.files];
  entrada.value = "";
  if (!archivos.length) {
    dialogos.avisar("La carpeta elegida está vacía: no hay nada que subir.",
                    "Subir carpeta");
    return;
  }
  const items = archivos.map((archivo) => ({
    archivo, relativa: archivo.webkitRelativePath || archivo.name,
  }));
  const carpeta = items[0].relativa.split("/")[0];
  subir(items, exitoCarpeta(carpeta, items.length));
}

// Recorre la carpeta elegida con showDirectoryPicker. Devuelve también las
// carpetas (todas, con la raíz), para que las vacías se creen igual.
async function recorrerCarpeta(directorio, prefijo, items, carpetas, omitidos) {
  carpetas.push(prefijo);
  for await (const [nombre, entrada] of directorio.entries()) {
    const relativa = `${prefijo}/${nombre}`;
    if (entrada.kind === "directory") {
      await recorrerCarpeta(entrada, relativa, items, carpetas, omitidos);
      continue;
    }
    try {
      items.push({ archivo: await entrada.getFile(), relativa });
    } catch (e) {
      omitidos.push(`${relativa}: ${motivoDe(e)}`);
    }
  }
}

async function elegirCarpeta() {
  if (typeof window.showDirectoryPicker !== "function" || !window.isSecureContext) {
    $("entrada-carpeta").click();
    return;
  }
  let raiz;
  try {
    raiz = await window.showDirectoryPicker({ mode: "read" });
  } catch (e) {
    // Cerrar el selector sin elegir es lo normal; cualquier otro fallo
    // (por ejemplo, una carpeta que el navegador no deja abrir) se dice.
    if (e && e.name !== "AbortError") {
      await dialogos.avisar(`No se pudo abrir la carpeta: ${e.message}`, "Subir carpeta");
    }
    return;
  }
  anunciar(`Leyendo la carpeta '${raiz.name}'…`);
  const items = [];
  const carpetas = [];
  const omitidos = [];
  try {
    await recorrerCarpeta(raiz, raiz.name, items, carpetas, omitidos);
  } catch (e) {
    await dialogos.avisar(`No se pudo leer la carpeta '${raiz.name}': ${e.message}`,
                          "Subir carpeta");
    return;
  }
  await subir(items, exitoCarpeta(raiz.name, items.length), { carpetas, omitidos });
}

// --- Descarga --------------------------------------------------------------

async function descargar() {
  const elegidas = exigirSeleccion("Descargar");
  if (!elegidas.length) return;
  anunciar("Preparando la descarga…");
  let datos;
  try {
    // Va primero por SFTP, que es más rápido; root solo si falta permiso
    // (si la sesión ya está elevada, el servidor lo hace sin preguntar).
    datos = await conPermiso((root) => enviar("/api/archivos/preparar-descarga",
                                              { rutas: rutasDe(elegidas), root }));
  } catch (e) {
    await mostrarError(e, "Descargar del servidor");
    return;
  }
  if (datos === null) {
    anunciar("");
    return;
  }
  bajar(datos.token, datos.nombre);
  anunciar(`Descargando ${datos.nombre}. El navegador lo guarda en su carpeta de descargas.`);
  if (datos.omitidos?.length) {
    await dialogos.mostrarTexto("Descargar del servidor",
      "Se omitieron estos enlaces simbólicos, que no se pueden seguir:",
      datos.omitidos.join("\n"));
  }
}

// --- Comprimir ---------------------------------------------------------------

// Abre la pantalla de compresión con lo que está seleccionado.
function comprimir() {
  const elegidas = exigirSeleccion("Comprimir");
  if (!elegidas.length) return;
  desdeArchivos(rutasDe(elegidas), estado.ruta);
  location.hash = "#/compresion";
}

// --- Copiar, cortar y pegar --------------------------------------------------

function recordar(cortar) {
  const elegidas = exigirSeleccion(cortar ? "Cortar" : "Copiar");
  if (!elegidas.length) return;
  estado.portapapeles = { rutas: rutasDe(elegidas), cortar };
  actualizarDisponibilidad();
  anunciar(elementos(elegidas.length, cortar ? "cortado" : "copiado")
           + ". Abra la carpeta de destino y elija Pegar.");
}

async function pegar() {
  if (!estado.portapapeles) return;
  const { rutas, cortar } = estado.portapapeles;
  const destino = estado.ruta;
  let datos;
  try {
    datos = await conPermiso((root) => enviar("/api/archivos/pegar", {
      origenes: rutas, destino, cortar, root: root || esRoot(),
    }));
  } catch (e) {
    await mostrarError(e, cortar ? "No se pudieron mover los elementos"
                                 : "No se pudieron copiar los elementos");
    await cargar(destino, { enfocar: "ninguno" });
    return;
  }
  if (datos === null) return;
  // Lo cortado ya no está en su lugar de origen: pegarlo otra vez fallaría.
  if (cortar) estado.portapapeles = null;
  await cargar(destino, { enfocar: "ninguno" });
  anunciar(datos.mensaje);
}

// --- Eliminar --------------------------------------------------------------

async function eliminar() {
  const elegidas = exigirSeleccion("Eliminar");
  if (!elegidas.length) return;
  if (!(await dialogos.confirmar(mensajeSupresion(elegidas), "Eliminar"))) return;
  let datos;
  try {
    datos = await conPermiso((root) => enviar("/api/archivos/eliminar", {
      rutas: rutasDe(elegidas), root: root || esRoot(),
    }));
  } catch (e) {
    await cargar(estado.ruta, { enfocar: "ninguno" });
    await mostrarError(e, "No se pudieron eliminar los elementos");
    return;
  }
  if (datos === null) return;
  await cargar(estado.ruta, { enfocar: "ninguno" });
  anunciar(datos.mensaje);
}

// --- Permisos ----------------------------------------------------------------

const SIMBOLOS = [[256, "r"], [128, "w"], [64, "x"], [32, "r"], [16, "w"],
                  [8, "x"], [4, "r"], [2, "w"], [1, "x"]];

function casillasPermisos() {
  return [...$("form-permisos").querySelectorAll("[data-bit]")];
}

function modoMarcado() {
  return casillasPermisos().reduce(
    (suma, c) => suma + (c.checked ? Number(c.dataset.bit) : 0), 0);
}

function mostrarModo() {
  const modo = modoMarcado();
  const octal = modo.toString(8).padStart(4, "0");
  const rwx = SIMBOLOS.map(([bit, letra]) => (modo & bit ? letra : "-")).join("");
  $("dp-modo").value = `${octal}  (${rwx})`;
  return octal;
}

async function permisos() {
  const elegidas = exigirSeleccion("Cambiar permisos");
  if (!elegidas.length) return;
  const modo = elegidas[0].modo;
  for (const casilla of casillasPermisos()) {
    casilla.checked = Boolean(modo & Number(casilla.dataset.bit));
  }
  const recursivo = $("dp-recursivo");
  recursivo.checked = false;
  recursivo.disabled = !elegidas.some((e) => e.tipo === "d");
  $("dp-descripcion").textContent = descripcion(elegidas);
  mostrarModo();

  const respuesta = await dialogos.abrir($("dialogo-permisos"),
                                         () => casillasPermisos()[0].focus());
  if (respuesta !== "si") return;
  const octal = mostrarModo();
  const cuerpo = { rutas: rutasDe(elegidas), modo: octal,
                   recursivo: !recursivo.disabled && recursivo.checked };
  await aplicar(() => conPermiso((root) => enviar("/api/archivos/permisos",
                                                  { ...cuerpo, root: root || esRoot() })),
                "No se pudieron cambiar los permisos");
}

// --- Propietario ---------------------------------------------------------------

async function propietario() {
  const elegidas = exigirSeleccion("Cambiar propietario");
  if (!elegidas.length) return;
  try {
    const nombres = await obtener("/api/archivos/nombres");
    sugerenciasPara($("do-usuario"), nombres.usuarios);
    sugerenciasPara($("do-grupo"), nombres.grupos);
  } catch {
    // Sin sugerencias igual se puede escribir el nombre o el número.
    sugerenciasPara($("do-usuario"), []);
    sugerenciasPara($("do-grupo"), []);
  }
  $("do-usuario").value = elegidas[0].usuario;
  $("do-grupo").value = elegidas[0].grupo;
  $("do-error").textContent = "";
  const recursivo = $("do-recursivo");
  recursivo.checked = false;
  recursivo.disabled = !elegidas.some((e) => e.tipo === "d");
  $("do-descripcion").textContent = descripcion(elegidas);

  const respuesta = await dialogos.abrir($("dialogo-propietario"),
                                         () => $("do-usuario").focus());
  if (respuesta !== "si") return;
  const cuerpo = {
    rutas: rutasDe(elegidas),
    usuario: $("do-usuario").value.trim(),
    grupo: $("do-grupo").value.trim(),
    recursivo: !recursivo.disabled && recursivo.checked,
  };
  // chown siempre necesita root: se va directo a elevar si hace falta.
  await aplicar(() => comoRoot(() => enviar("/api/archivos/propietario", cuerpo)),
                "No se pudo cambiar el propietario");
}

function validarPropietario(evento) {
  if (evento.submitter && evento.submitter.value !== "si") return;
  if (!$("do-usuario").value.trim() && !$("do-grupo").value.trim()) {
    evento.preventDefault();
    $("do-error").textContent = "Indique un propietario, un grupo, o ambos";
    $("do-usuario").focus();
  }
}

// --- Resultado de una operación ------------------------------------------------

async function aplicar(hacer, error) {
  let datos;
  try {
    datos = await hacer();
  } catch (e) {
    await cargar(estado.ruta, { enfocar: "ninguno" });
    await mostrarError(e, error);
    return;
  }
  if (datos === null) return;
  await cargar(estado.ruta, { enfocar: "ninguno" });
  anunciar(datos.mensaje);
}

// --- Acciones y atajos ---------------------------------------------------------

const ACCIONES = {
  subir_nivel: subirNivel,
  subir_archivos: () => $("entrada-archivos").click(),
  subir_carpeta: elegirCarpeta,
  descargar,
  comprimir,
  copiar: () => recordar(false),
  cortar: () => recordar(true),
  pegar,
  eliminar,
  permisos,
  propietario,
  actualizar: () => cargar(estado.ruta || ".", { enfocar: "ninguno" }),
};

function atajo(evento) {
  const tecla = evento.key;
  const control = evento.ctrlKey || evento.metaKey;
  if (!control && !evento.altKey) {
    if (tecla === "Backspace") return "subir_nivel";
    if (tecla === "Delete") return "eliminar";
    if (tecla === "F5") return "actualizar";
  }
  if (control && !evento.altKey) {
    switch (tecla.toLowerCase()) {
      case "u": return evento.shiftKey ? "subir_carpeta" : "subir_archivos";
      case "d": return "descargar";
      case "c": return evento.shiftKey ? null : "copiar";
      case "x": return "cortar";
      case "v": return "pegar";
      default: return null;
    }
  }
  return null;
}

function alPulsar(evento) {
  // Solo en la lista y en los botones: en el campo de ruta, Retroceso borra
  // y Control+C copia texto, como en cualquier cuadro de texto.
  if (!evento.target.closest("#tabla-archivos, .botonera")) return;
  const clave = atajo(evento);
  if (!clave) return;
  // Con texto seleccionado en la página, Control+C copia ese texto.
  if (clave === "copiar" && String(getSelection())) return;
  evento.preventDefault();
  const accion = boton(clave);
  if (accion.disabled) {
    if (REQUIEREN_SELECCION.includes(clave)) exigirSeleccion(accion.textContent);
    return;
  }
  ACCIONES[clave]();
}

export function iniciar() {
  for (const [clave, accion] of Object.entries(ACCIONES)) {
    boton(clave).addEventListener("click", accion);
  }
  $("marcar-todo").addEventListener("change", marcarTodo);
  $("entrada-archivos").addEventListener("change", (e) => alElegirArchivos(e.target));
  $("entrada-carpeta").addEventListener("change", (e) => alElegirCarpeta(e.target));
  $("cancelar-progreso").addEventListener("click", () => estado.cancelar && estado.cancelar());
  $("form-ruta").addEventListener("submit", (e) => {
    e.preventDefault();
    const ruta = $("campo-ruta").value.trim();
    if (ruta) cargar(ruta);
  });
  $("form-permisos").addEventListener("change", mostrarModo);
  $("form-propietario").addEventListener("submit", validarPropietario);
  document.querySelector('[data-vista="archivos"]').addEventListener("keydown", alPulsar);
}

// Al entrar a la pantalla: la carpeta en la que se estaba, o la personal.
export async function mostrar() {
  let ruta = estado.ruta;
  if (!ruta) {
    try {
      ruta = sessionStorage.getItem("ruta-archivos") || ".";
    } catch {
      ruta = ".";
    }
  }
  const ok = await cargar(ruta, { enfocar: "ninguno" });
  if (!ok && ruta !== ".") await cargar(".", { enfocar: "ninguno" });
}

export function olvidar() {
  estado.ruta = "";
  estado.entradas = [];
  estado.marcadas.clear();
  estado.portapapeles = null;
  try {
    sessionStorage.removeItem("ruta-archivos");
  } catch { /* nada que olvidar */ }
}

export { abrirEnEditor };
