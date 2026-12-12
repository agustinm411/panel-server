// Compresión de archivos.
//
// Los parámetros de cada formato los declara el servidor (compresores.py) y
// aquí se arman sus controles. El comando lo
// arma siempre el servidor; en la vista previa la contraseña se ve tapada
// con asteriscos.
//
// La operación puede tardar horas: corre como tarea del servidor, se puede
// cancelar y, si se sale de la pantalla, sigue corriendo y se retoma al
// volver. El avance llega como porcentaje y detalle ("45 % — 1,2 GiB de
// 2,7 GiB — quedan unos 3 min"); el lector de pantalla lo anuncia de a
// cuartos, y el detalle completo está siempre a la vista en el panel.

import { consulta, enviar, obtener } from "./api.js";
import * as dialogos from "./dialogos.js";
import { mostrarError } from "./errores.js";
import { $, alAvanzar, anunciar, mostrarAvance } from "./interfaz.js";
import { comoRoot } from "./privilegios.js";
import { padre } from "./rutas.js";
import { elegirArchivo, elegirCarpeta, elegirElementos, guardarComo } from "./selector.js";
import { cancelarUltima, seguirEnPantalla, ultima } from "./seguimiento.js";

const GRUPO = "compresion";
const PANEL = "cp";

const estado = {
  entorno: null,          // {comprimir: {formatos, preferido}, descomprimir: {...}}
  modo: "comprimir",
  formato: null,
  parametros: [],
  cifrado: false,
  elementos: [],
  elegido: null,
  destinoAuto: "",
  guardarComo: null,
  ultimaCarpeta: ".",
  ocupado: false,
  seguimiento: null,
  operacion: null,        // la última que se lanzó, para reintentarla como root
  pedido: null,           // lo que manda el administrador de archivos
};

// Ver programas.js: un seguimiento de otra visita no toca la pantalla.
let visita = 0;
const vistas = new Set();

const comprimiendo = () => estado.modo === "comprimir";

// El administrador de archivos abre esta pantalla con lo que tenía elegido.
export function desdeArchivos(rutas, carpeta) {
  estado.pedido = { rutas, carpeta };
}

// --- Entrar y salir de la pantalla ------------------------------------------------

export async function mostrar() {
  visita++;
  if (!estado.entorno) {
    try {
      estado.entorno = await obtener("/api/compresion/entorno");
    } catch (e) {
      if (e.codigo === "sin_motores") await dialogos.avisar(e.message, "Compresión de archivos");
      else await mostrarError(e);
      location.hash = "#/panel";
      return;
    }
    await cambiarModo("comprimir", false);
  }

  if (estado.pedido) {
    const { rutas, carpeta } = estado.pedido;
    estado.pedido = null;
    if (!estado.ocupado) {
      if (!comprimiendo()) await cambiarModo("comprimir", false);
      estado.elementos = [...rutas];
      estado.ultimaCarpeta = carpeta;
      estado.destinoAuto = "";
      $("cp-destino").value = "";
      dibujarElementos();
    }
  }

  try {
    const tarea = await ultima(GRUPO);
    if (tarea && tarea.estado === "corriendo") {
      seguirTarea(tarea);
      return;
    }
    if (tarea && !vistas.has(tarea.id)) {
      // Terminó mientras se estaba en otra pantalla: se cuenta cómo fue.
      vistas.add(tarea.id);
      mostrarAvance(PANEL, tarea);
      await terminada(tarea, true);
    }
  } catch { /* sin tareas que retomar */ }
}

export function salir() {
  visita++;
  if (estado.seguimiento) estado.seguimiento.detener();
  estado.seguimiento = null;
  enMarcha(false);
}

// --- Modo y formato --------------------------------------------------------------

async function cambiarModo(modo, anunciarlo = true) {
  estado.modo = modo;
  document.querySelector(`input[name="cp-modo"][value="${modo}"]`).checked = true;
  estado.elementos = [];
  estado.elegido = null;
  estado.destinoAuto = "";
  $("cp-destino").value = "";
  $("cp-t-elementos").textContent = comprimiendo() ? "Elementos a comprimir" : "Archivo a descomprimir";
  $("cp-agregar").textContent = comprimiendo() ? "Agregar…" : "Elegir el archivo…";
  $("cp-etiqueta-destino").textContent = comprimiendo() ? "Archivo de salida" : "Carpeta de destino";
  $("cp-ejecutar").textContent = comprimiendo() ? "Comprimir" : "Descomprimir";

  const { formatos, preferido } = estado.entorno[modo];
  $("cp-formato").replaceChildren(...formatos.map((f) => new Option(f.etiqueta, String(f.id))));
  estado.formato = preferido;
  $("cp-formato").value = preferido === null ? "" : String(preferido);
  dibujarElementos(false);
  await cargarParametros();
  if (anunciarlo) anunciar(comprimiendo() ? "Modo comprimir." : "Modo descomprimir.");
}

async function elegirFormato(id) {
  estado.formato = id;
  $("cp-formato").value = String(id);
  await cargarParametros();
}

// Cada formato tiene sus propios parámetros: se rehacen los controles.
async function cargarParametros() {
  const contenedor = $("cp-parametros");
  // Si el foco estaba en un control que se va a destruir, pasa al formato:
  // si no, el lector de pantalla se queda sin nada que anunciar.
  const recuperarFoco = contenedor.contains(document.activeElement);
  estado.parametros = [];
  estado.cifrado = false;
  contenedor.replaceChildren();
  if (estado.formato === null) {
    actualizarVista();
    return;
  }
  let datos;
  try {
    datos = await obtener(`/api/compresion/parametros?${consulta({ modo: estado.modo, formato: estado.formato })}`);
  } catch (e) {
    await mostrarError(e);
    return;
  }
  estado.parametros = datos.parametros;
  estado.cifrado = datos.cifrado;

  const controles = datos.parametros.map((p, i) => controlParametro(p, i));
  if (datos.cifrado) controles.push(bloqueCifrado(datos.aviso_clave));
  if (!controles.length) {
    const nota = document.createElement("p");
    nota.className = "nota";
    nota.textContent = "Este formato no tiene parámetros.";
    controles.push(nota);
  }
  contenedor.replaceChildren(...controles);
  if (recuperarFoco) $("cp-formato").focus();
  actualizarVista();
}

function ayudaPara(control, texto, id) {
  if (!texto) return null;
  const ayuda = document.createElement("p");
  ayuda.className = "nota";
  ayuda.id = `${id}-ayuda`;
  ayuda.textContent = texto;
  control.setAttribute("aria-describedby", ayuda.id);
  return ayuda;
}

function controlParametro(p, i) {
  const id = `cp-param-${i}`;
  const bloque = document.createElement("div");
  bloque.className = "parametro";
  let control;
  if (p.tipo === "casilla") {
    control = document.createElement("input");
    control.type = "checkbox";
    control.id = id;
    control.checked = Boolean(p.predeterminado);
    const etiqueta = document.createElement("label");
    etiqueta.className = "opcion";
    etiqueta.append(control, ` ${p.etiqueta}`);
    bloque.append(etiqueta);
  } else {
    const etiqueta = document.createElement("label");
    etiqueta.htmlFor = id;
    etiqueta.textContent = p.etiqueta;
    if (p.tipo === "eleccion") {
      control = document.createElement("select");
      p.opciones.forEach((texto, n) => control.append(new Option(texto, String(n))));
      control.value = String(p.indice ?? 0);
    } else if (p.tipo === "entero") {
      control = document.createElement("input");
      control.type = "number";
      control.min = p.minimo;
      control.max = p.maximo;
      control.value = p.predeterminado ?? p.minimo;
    } else {
      control = document.createElement("input");
      control.spellcheck = false;
      control.autocomplete = "off";
      control.value = p.predeterminado ?? "";
    }
    control.id = id;
    bloque.append(etiqueta, control);
  }
  control.dataset.clave = p.clave;
  control.dataset.tipo = p.tipo;
  const ayuda = ayudaPara(control, p.ayuda, id);
  if (ayuda) bloque.append(ayuda);
  return bloque;
}

function bloqueCifrado(aviso) {
  const bloque = document.createElement("fieldset");
  const leyenda = document.createElement("legend");
  leyenda.textContent = "Contraseña";
  const casilla = document.createElement("input");
  casilla.type = "checkbox";
  casilla.id = "cp-cifrar";
  const etiqueta = document.createElement("label");
  etiqueta.className = "opcion";
  etiqueta.append(casilla, comprimiendo() ? " Proteger con contraseña"
                                          : " El archivo está protegido con contraseña");
  bloque.append(leyenda, etiqueta);

  const campos = [["cp-clave", "Contraseña"]];
  if (comprimiendo()) campos.push(["cp-repetida", "Repetir la contraseña"]);
  for (const [id, texto] of campos) {
    const fila = document.createElement("div");
    fila.className = "parametro";
    const l = document.createElement("label");
    l.htmlFor = id;
    l.textContent = texto;
    const campo = document.createElement("input");
    campo.type = "password";
    campo.id = id;
    campo.autocomplete = "new-password";
    campo.disabled = true;
    fila.append(l, campo);
    bloque.append(fila);
  }
  const nota = document.createElement("p");
  nota.className = "nota";
  nota.textContent = aviso;
  bloque.append(nota);
  casilla.addEventListener("change", () => {
    for (const [id] of campos) $(id).disabled = !casilla.checked;
    if (casilla.checked) $("cp-clave").focus();
  });
  return bloque;
}

function crudos() {
  const valores = {};
  for (const control of $("cp-parametros").querySelectorAll("[data-clave]")) {
    const tipo = control.dataset.tipo;
    valores[control.dataset.clave] = tipo === "casilla" ? control.checked
      : tipo === "eleccion" || tipo === "entero" ? Number(control.value)
        : control.value;
  }
  return valores;
}

function datosOperacion() {
  const cifrar = Boolean($("cp-cifrar") && $("cp-cifrar").checked);
  return {
    modo: estado.modo,
    formato: estado.formato,
    elementos: estado.elementos,
    destino: $("cp-destino").value,
    crudos: crudos(),
    cifrar,
    clave: cifrar ? $("cp-clave").value : "",
    repetida: cifrar && $("cp-repetida") ? $("cp-repetida").value : null,
  };
}

// --- Vista previa ---------------------------------------------------------------------

let esperaVista = null;
let pedidoVista = 0;

function actualizarVista() {
  clearTimeout(esperaVista);
  esperaVista = setTimeout(pedirVista, 250);
  disponibilidad();
}

async function pedirVista() {
  if (estado.formato === null) {
    $("cp-comando").value = "";
    $("cp-memoria").textContent = "";
    return;
  }
  const numero = ++pedidoVista;
  let datos;
  try {
    datos = await enviar("/api/compresion/vista", datosOperacion());
  } catch {
    return;      // la vista previa es solo informativa
  }
  if (numero !== pedidoVista) return;
  estado.guardarComo = datos.guardar_como;
  // Se propone un destino mientras el usuario no haya escrito uno: lo que
  // escribió no se toca.
  const actual = $("cp-destino").value.trim();
  if (datos.destino_propuesto && (!actual || actual === estado.destinoAuto)
      && actual !== datos.destino_propuesto) {
    estado.destinoAuto = datos.destino_propuesto;
    $("cp-destino").value = datos.destino_propuesto;
    pedirVista();     // el comando depende del destino
    return;
  }
  $("cp-comando").value = datos.comando;
  $("cp-memoria").textContent = datos.memoria;
}

// --- Elementos ------------------------------------------------------------------------

function dibujarElementos(vista = true) {
  const cuerpo = $("cp-cuerpo");
  const filas = estado.elementos.map((ruta, i) => {
    const tr = document.createElement("tr");
    const id = `cp-elemento-${i}`;
    const td = document.createElement("td");
    const radio = document.createElement("input");
    radio.type = "radio";
    radio.name = "cp-elemento";
    radio.id = id;
    radio.checked = i === estado.elegido;
    const nombre = ruta.replace(/\/+$/, "").split("/").pop() || ruta;
    radio.setAttribute("aria-label", `Elegir ${nombre}`);
    radio.addEventListener("change", () => { estado.elegido = i; disponibilidad(); });
    radio.addEventListener("keydown", (e) => {
      if (e.key === "Delete") { e.preventDefault(); quitar(); }
    });
    td.append(radio);
    const th = document.createElement("th");
    th.scope = "row";
    const etiqueta = document.createElement("label");
    etiqueta.htmlFor = id;
    etiqueta.textContent = nombre;
    th.append(etiqueta);
    const celdaRuta = document.createElement("td");
    celdaRuta.textContent = ruta;
    tr.append(td, th, celdaRuta);
    return tr;
  });
  if (!filas.length) {
    const tr = document.createElement("tr");
    const td = document.createElement("td");
    td.colSpan = 3;
    td.className = "vacio";
    td.textContent = comprimiendo() ? "Todavía no hay nada elegido para comprimir."
                                    : "Todavía no se eligió el archivo.";
    tr.append(td);
    filas.push(tr);
  }
  cuerpo.replaceChildren(...filas);
  $("cp-leyenda-elementos").textContent = $("cp-t-elementos").textContent;
  if (vista) actualizarVista();
  else disponibilidad();
}

async function agregar() {
  if (comprimiendo()) {
    const nuevas = await elegirElementos({ titulo: "Elegir lo que se va a comprimir",
                                           ruta: estado.ultimaCarpeta });
    if (!nuevas) return;
    estado.ultimaCarpeta = padre(nuevas[0]);
    for (const ruta of nuevas) {
      if (!estado.elementos.includes(ruta)) estado.elementos.push(ruta);
    }
    dibujarElementos();
    anunciar(`${estado.elementos.length} elemento${estado.elementos.length === 1 ? "" : "s"} para comprimir.`);
    return;
  }
  const archivo = await elegirArchivo({ titulo: "Elegir el archivo comprimido", ruta: estado.ultimaCarpeta });
  if (!archivo) return;
  estado.ultimaCarpeta = padre(archivo);
  estado.elementos = [archivo];
  estado.destinoAuto = "";
  $("cp-destino").value = "";
  dibujarElementos(false);
  // El formato se reconoce por el nombre y, si no, por el contenido.
  try {
    const datos = await enviar("/api/compresion/reconocer", { archivo });
    if (datos.formato === null) {
      await dialogos.avisar(datos.mensaje, "Descomprimir");
    } else {
      if (datos.formato !== estado.formato) await elegirFormato(datos.formato);
      if (datos.mensaje) anunciar(datos.mensaje);
    }
  } catch (e) {
    await mostrarError(e);
  }
  actualizarVista();
}

function quitar() {
  if (estado.elegido === null) {
    dialogos.avisar("Elija en la lista el elemento que quiere quitar", "Quitar");
    return;
  }
  estado.elementos.splice(estado.elegido, 1);
  estado.elegido = estado.elementos.length ? Math.min(estado.elegido, estado.elementos.length - 1) : null;
  dibujarElementos();
  const radio = $("cp-cuerpo").querySelector("input:checked") || $("cp-cuerpo").querySelector("input");
  (radio || $("cp-agregar")).focus();
}

function limpiar() {
  estado.elementos = [];
  estado.elegido = null;
  dibujarElementos();
  $("cp-agregar").focus();
  anunciar("Se quitaron todos los elementos.");
}

async function examinar() {
  let destino;
  if (comprimiendo()) {
    const partes = estado.guardarComo || { carpeta: estado.ultimaCarpeta, nombre: "" };
    destino = await guardarComo({ titulo: "Dónde guardar el archivo comprimido",
                                  ruta: partes.carpeta, nombre: partes.nombre });
  } else {
    destino = await elegirCarpeta({ titulo: "Dónde extraer el contenido",
                                    ruta: $("cp-destino").value.trim() || estado.ultimaCarpeta });
  }
  if (!destino) return;
  estado.destinoAuto = "";
  $("cp-destino").value = destino;
  actualizarVista();
}

function disponibilidad() {
  const hay = estado.elementos.length > 0;
  $("cp-quitar").disabled = !hay || estado.elegido === null || estado.ocupado;
  $("cp-limpiar").disabled = !hay || estado.ocupado;
  $("cp-agregar").disabled = estado.ocupado;
  $("cp-ejecutar").disabled = !hay || estado.formato === null || estado.ocupado;
  $("cp-cancelar").disabled = !estado.ocupado;
  for (const radio of document.querySelectorAll('input[name="cp-modo"]')) radio.disabled = estado.ocupado;
  $("cp-formato").disabled = estado.ocupado;
}

// --- Ejecución ----------------------------------------------------------------------

async function ejecutar() {
  if (estado.ocupado) return;
  if (!estado.elementos.length || estado.formato === null) {
    await dialogos.avisar("Elija primero sobre qué hay que trabajar", "Compresión de archivos");
    return;
  }
  const operacion = datosOperacion();
  let comprobacion;
  try {
    comprobacion = await enviar("/api/compresion/preparar", operacion);
  } catch (e) {
    if (e.codigo === "validacion") {
      await dialogos.avisar(e.message, "Compresión de archivos");
      if (e.datos.campo === "destino") $("cp-destino").focus();
    } else {
      await mostrarError(e);
    }
    return;
  }
  // Lo que no se puede leer o escribir se sabe ahora, no al cabo de horas.
  const root = Boolean(comprobacion.permiso);
  if (root && !(await dialogos.confirmar(comprobacion.permiso, "Permiso denegado"))) return;
  if (comprobacion.permiso_incompleto) {
    anunciar("Había demasiados archivos para revisar todos los permisos antes de empezar.");
  }
  if (comprobacion.memoria && !(await dialogos.confirmar(comprobacion.memoria, "Memoria insuficiente"))) return;
  if (comprobacion.existe && !(await dialogos.confirmar(comprobacion.existe, "El destino ya existe"))) return;
  await lanzar(operacion, root);
}

async function lanzar(operacion, root) {
  estado.operacion = operacion;
  let datos;
  try {
    datos = await comoRoot(() => enviar("/api/compresion/ejecutar", { ...operacion, root }));
  } catch (e) {
    await mostrarError(e, "Compresión de archivos");
    return;
  }
  if (datos === null) {
    anunciar("Hacen falta privilegios de root para continuar.");
    return;
  }
  await seguirTarea(datos.tarea);
}

function enMarcha(activo) {
  estado.ocupado = activo;
  disponibilidad();
}

async function seguirTarea(tarea) {
  const mia = visita;
  const vigente = () => mia === visita;
  enMarcha(true);
  mostrarAvance(PANEL, tarea);
  anunciar(`${tarea.titulo}: en curso. El avance se ve en el panel de la operación.`);
  const final = await seguirEnPantalla(tarea, estado, {
    vigente, ocupar: enMarcha, alEstado: alAvanzar(PANEL, vigente),
  });
  if (!final) return;
  mostrarAvance(PANEL, final);
  await terminada(final, false);
}

async function terminada(tarea, retomada) {
  vistas.add(tarea.id);
  const prefijo = retomada ? "Terminó mientras estaba en otra pantalla.\n\n" : "";
  if (tarea.estado === "cancelada") {
    const texto = "La operación se canceló. El archivo puede haber quedado a medio escribir.";
    $("cp-detalle").textContent = texto;
    anunciar(texto);
    return;
  }
  if (tarea.estado === "fallida") {
    await mostrarError({ message: tarea.error, codigo: tarea.codigo_error }, tarea.titulo);
    return;
  }
  const r = tarea.resultado || {};
  if (r.desenlace === "exito") {
    anunciar("La operación terminó correctamente.");
    await dialogos.avisar(prefijo + r.exito, "Compresión de archivos");
    return;
  }
  if (r.desenlace === "avisos") {
    anunciar("La operación terminó con avisos.");
    await dialogos.mostrarTexto("Terminó con avisos", prefijo + r.exito + " Pero hubo archivos que "
      + "quedaron afuera o que cambiaron mientras se los leía:", r.problemas);
    return;
  }
  if (r.desenlace === "sin_permiso" && estado.operacion && !retomada) {
    if (await dialogos.confirmar(`El servidor negó el permiso.\n\n${r.problemas}\n\n`
                                 + "¿Desea reintentarlo con privilegios de root?", "Permiso denegado")) {
      await lanzar(estado.operacion, true);
      return;
    }
  }
  anunciar("La operación falló.");
  await dialogos.mostrarTexto("Error", prefijo + "La operación falló. Esto respondió el servidor:",
                              r.problemas || `El comando devolvió el código ${r.codigo}`);
}

function cancelar() {
  return cancelarUltima(GRUPO);
}

// --- Arranque ---------------------------------------------------------------------------

export function iniciar() {
  for (const radio of document.querySelectorAll('input[name="cp-modo"]')) {
    radio.addEventListener("change", () => { if (radio.checked) cambiarModo(radio.value); });
  }
  $("cp-formato").addEventListener("change", async () => {
    await elegirFormato(Number($("cp-formato").value));
    anunciar(`Formato ${$("cp-formato").selectedOptions[0].text}.`);
  });
  $("cp-parametros").addEventListener("input", actualizarVista);
  $("cp-parametros").addEventListener("change", actualizarVista);
  $("cp-destino").addEventListener("input", actualizarVista);
  $("cp-agregar").addEventListener("click", agregar);
  $("cp-quitar").addEventListener("click", quitar);
  $("cp-limpiar").addEventListener("click", limpiar);
  $("cp-examinar").addEventListener("click", examinar);
  $("cp-ejecutar").addEventListener("click", ejecutar);
  $("cp-cancelar").addEventListener("click", cancelar);
  disponibilidad();
}

export function olvidar() {
  salir();
  estado.entorno = null;
  estado.elementos = [];
  estado.operacion = null;
  estado.pedido = null;
  $("cp-panel").hidden = true;
}
