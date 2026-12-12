// Bases de datos: bases, tablas, estructura, filas y privilegios.
//
// Son pantallas con su propia dirección (#/bd, #/bd/tablas, #/bd/estructura,
// #/bd/filas y #/bd/privilegios), así que el botón Atrás del navegador
// funciona, y cada una tiene arriba la ruta de navegación para saber dónde
// se está y volver.
//
// Todo lo que se le pide al motor va como root. Si MySQL exige la
// contraseña de su root, la API responde `clave_motor` y aquí se pregunta
// (ver conMotor).
//
// Exportar e importar una base corren como tareas del servidor (grupo "bd"):
// el avance se ve en el panel de la pantalla de bases, y si se sale de ella
// la tarea sigue y se retoma al volver.

import { consulta, descargar, enviar, obtener, subirConAvance } from "./api.js";
import * as dialogos from "./dialogos.js";
import { mostrarError } from "./errores.js";
import { sugerenciasPara } from "./formulario.js";
import { $, alAvanzar, anunciar, mostrarAvance, mostrarVista } from "./interfaz.js";
import { comoRoot } from "./privilegios.js";
import { cancelarUltima, seguirEnPantalla, ultima } from "./seguimiento.js";

const TRAMO_FILAS = 200;
const PANEL = "bd";

const estado = {
  motores: [],
  motor: null,           // clave del motor elegido
  bases: [],
  base: null,            // la elegida en la lista de bases
  bd: null,              // la base que se está viendo
  tablas: [],
  tablaElegida: null,    // índice en la lista de tablas
  tabla: null,           // {esquema, nombre, etiqueta} de la que se está viendo
  columnas: [],
  columnaElegida: null,
  lectura: null,         // filas: el número de la lectura en el servidor
  totalFilas: 0,
  filasMostradas: 0,
  filaElegida: null,
  usuarios: [],
  usuario: null,         // índice en la lista de usuarios
  originales: new Set(),
  nuevasColumnas: [],    // las del diálogo de crear tabla
  nuevaElegida: null,
  ocupado: false,        // exportando o importando
  seguimiento: null,
  subida: null,          // la subida del archivo que se importa, mientras dura
  importacion: null,     // {archivo, nombre} que se aceptó en el diálogo
  nombrePropuesto: "",
};

const GRUPO = "bd";
// Tareas cuyo final ya se contó, para no repetirlo al volver a la pantalla.
const vistas = new Set();
// Cambia al salir de la pantalla: lo que llegue de una visita anterior se ignora.
let visita = 0;

const motorActual = () => estado.motores.find((m) => m.clave === estado.motor);

// --- Ayudas ---------------------------------------------------------------------

// Ejecuta `hacer()`: eleva si hace falta y, si el motor pide la contraseña
// de su root, la pregunta y repite. Devuelve null si el usuario desistió.
async function conMotor(hacer) {
  for (;;) {
    try {
      return await comoRoot(hacer);
    } catch (e) {
      if (e.codigo !== "clave_motor") throw e;
      const clave = await dialogos.pedirClave(e.datos.titulo, e.message);
      if (clave === null) {
        anunciar(`No se pudo acceder a ${motorActual()?.nombre || "la base de datos"}.`);
        return null;
      }
      await enviar("/api/bd/clave", { motor: e.datos.motor, clave });
    }
  }
}

function ir(vista, parametros) {
  location.hash = `#/${vista}?${consulta(parametros)}`;
}

function migas(seccion, items) {
  const lista = document.querySelector(`[data-vista="${seccion}"] .migas ol`);
  lista.replaceChildren(...items.map((item, i) => {
    const li = document.createElement("li");
    if (i === items.length - 1) {
      const actual = document.createElement("span");
      actual.setAttribute("aria-current", "page");
      actual.textContent = item.texto;
      li.append(actual);
    } else {
      const enlace = document.createElement("a");
      enlace.href = item.hash;
      enlace.textContent = item.texto;
      li.append(enlace);
    }
    return li;
  }));
}

const hashBases = () => `#/bd?${consulta({ motor: estado.motor })}`;
const hashTablas = () => `#/bd/tablas?${consulta({ motor: estado.motor, bd: estado.bd })}`;
const paramsTabla = () => ({ motor: estado.motor, bd: estado.bd,
                             esquema: estado.tabla.esquema, tabla: estado.tabla.nombre });

function migasHasta(seccion, extra = []) {
  const items = [{ texto: "Panel", hash: "#/panel" }, { texto: "Bases de datos", hash: hashBases() }];
  if (estado.bd) items.push({ texto: estado.bd, hash: hashTablas() });
  migas(seccion, [...items, ...extra]);
}

// Una tabla con un botón de opción por fila, como las del resto del panel.
function dibujarTabla(cuerpo, grupo, filas, { elegido, alElegir, etiqueta, vacio, teclas }) {
  const trs = filas.map((celdas, i) => {
    const tr = document.createElement("tr");
    const id = `${grupo}-${i}`;
    const td = document.createElement("td");
    const radio = document.createElement("input");
    radio.type = "radio";
    radio.name = grupo;
    radio.id = id;
    radio.value = String(i);
    radio.checked = i === elegido;
    radio.setAttribute("aria-label", etiqueta(celdas, i));
    radio.addEventListener("change", () => alElegir(i));
    if (teclas) radio.addEventListener("keydown", teclas);
    td.append(radio);
    tr.append(td);
    celdas.forEach((texto, c) => {
      const celda = document.createElement(c === 0 ? "th" : "td");
      if (c === 0) {
        celda.scope = "row";
        const label = document.createElement("label");
        label.htmlFor = id;
        label.textContent = texto;
        celda.append(label);
      } else {
        celda.textContent = texto;
      }
      tr.append(celda);
    });
    return tr;
  });
  if (!trs.length) {
    const tr = document.createElement("tr");
    const td = document.createElement("td");
    td.colSpan = 8;
    td.className = "vacio";
    td.textContent = vacio;
    tr.append(td);
    trs.push(tr);
  }
  cuerpo.replaceChildren(...trs);
}

function enfocarElegido(cuerpo) {
  (cuerpo.querySelector("input:checked") || cuerpo.querySelector("input"))?.focus();
}

// Muestra un error de validación en el diálogo, con el foco en su campo.
function errorEnDialogo(e, idError, campos) {
  if (e.codigo === "validacion" || e.codigo === "bd") {
    $(idError).textContent = e.message;
    const campo = campos[e.datos.campo];
    if (campo) $(campo).focus();
    return true;
  }
  return false;
}

// --- Entrada a la sección -------------------------------------------------------

async function asegurarMotores() {
  if (estado.motores.length) return true;
  try {
    estado.motores = (await obtener("/api/bd/motores")).motores;
  } catch (e) {
    if (e.codigo === "sin_motores") await dialogos.avisar(e.message, "Bases de datos");
    else await mostrarError(e);
    location.hash = "#/panel";
    return false;
  }
  return true;
}

export async function mostrar(nombre, parametros) {
  if (!(await asegurarMotores())) return;
  const pedido = parametros.get("motor");
  estado.motor = estado.motores.some((m) => m.clave === pedido) ? pedido
    : (estado.motor || estado.motores[0].clave);
  if (parametros.get("bd") !== null) estado.bd = parametros.get("bd");
  if (parametros.get("tabla") !== null) {
    estado.tabla = { esquema: parametros.get("esquema"), nombre: parametros.get("tabla"),
                     etiqueta: parametros.get("tabla") };
  }

  switch (nombre) {
    case "bd/tablas": return mostrarTablas();
    case "bd/estructura": return mostrarEstructura();
    case "bd/filas": return mostrarFilas();
    case "bd/privilegios": return mostrarPrivilegios();
    default: return mostrarBases();
  }
}

// --- Bases de datos ------------------------------------------------------------------

async function mostrarBases() {
  estado.bd = null;
  mostrarVista("bd", "Bases de datos");
  migas("bd", [{ texto: "Panel", hash: "#/panel" }, { texto: "Bases de datos", hash: "" }]);
  $("bd-motor").replaceChildren(...estado.motores.map((m) => new Option(m.etiqueta, m.clave)));
  $("bd-motor").value = estado.motor;
  if (!estado.ocupado) $("bd-panel").hidden = true;
  await elegirMotor();
  await retomar();
}

async function elegirMotor() {
  const motor = motorActual();
  estado.bases = [];
  dibujarBases();
  if (!motor.activo) {
    if (!(await dialogos.confirmar(
      `El servicio de ${motor.nombre} está detenido. Para trabajar con sus bases de datos `
      + "hay que iniciarlo.\n\n¿Desea iniciarlo ahora?", "Servicio detenido"))) {
      anunciar(`El servicio de ${motor.nombre} está detenido.`);
      return;
    }
    anunciar(`Iniciando el servicio de ${motor.nombre}…`);
    try {
      const datos = await conMotor(() => enviar("/api/bd/iniciar", { motor: motor.clave }));
      if (datos === null) return;
      Object.assign(motor, datos.motor);
      $("bd-motor").selectedOptions[0].textContent = motor.etiqueta;
      await cargarBases(null, datos.mensaje);
    } catch (e) {
      await mostrarError(e, `No se pudo iniciar el servicio de ${motor.nombre}`);
    }
    return;
  }
  await cargarBases();
}

async function cargarBases(seleccionar = null, aviso = "") {
  let datos;
  try {
    datos = await conMotor(() => obtener(`/api/bd/bases?${consulta({ motor: estado.motor })}`));
  } catch (e) {
    await mostrarError(e, "No se pudieron leer las bases de datos");
    return;
  }
  if (datos === null) return;
  estado.bases = datos.bases;
  const indice = estado.bases.findIndex((b) => b.nombre === (seleccionar ?? estado.base));
  estado.base = indice >= 0 ? estado.bases[indice].nombre : null;
  dibujarBases();
  anunciar((aviso ? `${aviso} ` : "") + datos.resumen);
}

function dibujarBases() {
  const elegido = estado.bases.findIndex((b) => b.nombre === estado.base);
  dibujarTabla($("bd-cuerpo-bases"), "elegir-base",
               estado.bases.map((b) => [b.nombre, b.codificacion, b.intercalacion]), {
                 elegido,
                 alElegir: (i) => { estado.base = estado.bases[i].nombre; disponibilidadBases(); },
                 etiqueta: (c) => `Elegir ${c[0]}`,
                 vacio: "No hay bases de datos.",
                 teclas: (e) => { if (e.key === "Enter") { e.preventDefault(); abrirBase(); } },
               });
  disponibilidadBases();
}

function disponibilidadBases() {
  const hay = estado.base !== null;
  document.querySelector('[data-bd="abrir"]').disabled = !hay;
  document.querySelector('[data-bd="eliminar"]').disabled = !hay || estado.ocupado;
  document.querySelector('[data-bd="exportar"]').disabled = !hay || estado.ocupado;
  document.querySelector('[data-bd="importar"]').disabled = estado.ocupado;
  $("bd-cancelar").disabled = !estado.ocupado;
}

function exigirBase(titulo) {
  if (!estado.base) dialogos.avisar("Seleccione una base de datos de la lista.", titulo);
  return estado.base;
}

function abrirBase() {
  const bd = exigirBase("Abrir base de datos");
  if (bd) ir("bd/tablas", { motor: estado.motor, bd });
}

let esperaSqlBase = null;

function vistaSqlBase() {
  clearTimeout(esperaSqlBase);
  esperaSqlBase = setTimeout(async () => {
    try {
      const datos = await enviar("/api/bd/bases", {
        motor: estado.motor, nombre: $("dcb-nombre").value, codificacion: $("dcb-codificacion").value,
      });
      $("dcb-sql").value = datos.sql;
    } catch { /* la vista previa es solo informativa */ }
  }, 200);
}

async function crearBase() {
  let datos;
  try {
    anunciar("Consultando las codificaciones disponibles…");
    datos = await conMotor(() => obtener(`/api/bd/codificaciones?${consulta({ motor: estado.motor })}`));
  } catch (e) {
    await mostrarError(e);
    return;
  }
  if (datos === null) return;
  anunciar("");
  $("dcb-codificacion").replaceChildren(...datos.codificaciones.map((c) => new Option(c.etiqueta, c.valor)));
  $("dcb-codificacion").value = datos.predeterminada;
  $("dcb-nombre").value = "";
  $("dcb-error").textContent = "";
  vistaSqlBase();
  const respuesta = await dialogos.abrir($("dialogo-crear-bd"), () => $("dcb-nombre").focus());
  if (respuesta === "hecho") await cargarBases(creada.nombre, creada.mensaje);
}

let creada = null;

async function aceptarCrearBase(evento) {
  if (!evento.submitter || evento.submitter.value !== "si") return;
  evento.preventDefault();
  $("dcb-error").textContent = "";
  try {
    const datos = await conMotor(() => enviar("/api/bd/bases", {
      motor: estado.motor, nombre: $("dcb-nombre").value,
      codificacion: $("dcb-codificacion").value, ejecutar: true,
    }));
    if (datos === null) return;
    creada = datos;
    $("dialogo-crear-bd").close("hecho");
  } catch (e) {
    if (!errorEnDialogo(e, "dcb-error", { nombre: "dcb-nombre" })) await mostrarError(e);
  }
}

async function eliminarBase() {
  const bd = exigirBase("Eliminar base de datos");
  if (!bd) return;
  if (!(await dialogos.confirmar(
    `¿Está seguro de que desea eliminar la base de datos «${bd}»?\n\n`
    + "Se borrarán todas sus tablas y datos. Esta acción no se puede deshacer.",
    "Eliminar base de datos"))) return;
  try {
    const datos = await conMotor(() => enviar("/api/bd/bases/eliminar", { motor: estado.motor, bd }));
    if (datos === null) return;
    estado.base = null;
    await cargarBases(null, datos.mensaje);
  } catch (e) {
    await mostrarError(e, "Eliminar base de datos");
  }
}

// --- Exportar e importar ---------------------------------------------------------

const elegidoEn = (nombre) => document.querySelector(`input[name="${nombre}"]:checked`).value;

async function exportarBase() {
  const bd = exigirBase("Exportar base de datos");
  if (!bd) return;
  $("deb-texto").textContent = `Se exportará «${bd}» como un volcado SQL. El navegador lo guarda `
    + "en su carpeta de descargas.";
  const respuesta = await dialogos.abrir($("dialogo-exportar-bd"),
                                         () => document.querySelector('input[name="deb-formato"]:checked').focus());
  if (respuesta !== "si") return;
  let datos;
  try {
    datos = await conMotor(() => enviar("/api/bd/exportar", {
      motor: estado.motor, bd,
      comprimir: elegidoEn("deb-formato") === "gz",
      solo_estructura: elegidoEn("deb-contenido") === "estructura",
    }));
  } catch (e) {
    await mostrarError(e, "Exportar base de datos");
    return;
  }
  if (datos !== null) await seguirTarea(datos.tarea);
}

async function importarBase() {
  $("dib-archivo").value = "";
  $("dib-nombre").value = "";
  $("dib-error").textContent = "";
  estado.nombrePropuesto = "";
  estado.importacion = null;
  const respuesta = await dialogos.abrir($("dialogo-importar-bd"), () => $("dib-archivo").focus());
  if (respuesta === "hecho" && estado.importacion) await subirImportacion(estado.importacion);
}

// Al elegir el archivo se propone un nombre para la base, salvo que ya se
// haya escrito otro a mano.
async function proponerNombre() {
  const archivo = $("dib-archivo").files[0];
  const actual = $("dib-nombre").value;
  if (!archivo || (actual && actual !== estado.nombrePropuesto)) return;
  try {
    const datos = await enviar("/api/bd/importar/comprobar",
                               { motor: estado.motor, nombre: "", archivo: archivo.name });
    if ($("dib-nombre").value === actual) {
      $("dib-nombre").value = datos.propuesto;
      estado.nombrePropuesto = datos.propuesto;
    }
  } catch { /* la propuesta es solo una ayuda */ }
}

async function aceptarImportar(evento) {
  if (!evento.submitter || evento.submitter.value !== "si") return;
  evento.preventDefault();
  $("dib-error").textContent = "";
  const archivo = $("dib-archivo").files[0];
  if (!archivo) {
    $("dib-error").textContent = "Elija el archivo que hay que importar.";
    $("dib-archivo").focus();
    return;
  }
  const nombre = $("dib-nombre").value.trim();
  try {
    // Antes de subir el archivo, que puede ser grande: un nombre que no
    // sirve o la contraseña del motor se resuelven aquí.
    const datos = await conMotor(() => enviar("/api/bd/importar/comprobar", { motor: estado.motor, nombre }));
    if (datos === null) return;
  } catch (e) {
    if (!errorEnDialogo(e, "dib-error", { nombre: "dib-nombre" })) await mostrarError(e);
    return;
  }
  estado.importacion = { archivo, nombre };
  $("dialogo-importar-bd").close("hecho");
}

async function subirImportacion({ archivo, nombre }) {
  const formulario = new FormData();
  formulario.append("motor", estado.motor);
  formulario.append("nombre", nombre);
  formulario.append("archivo", archivo);

  const titulo = `Subir ${archivo.name}`;
  enMarcha(true);
  mostrarAvance(PANEL, { titulo, progreso: { porcentaje: 0, detalle: "Subiendo el archivo…" } });
  anunciar(`${titulo}: en curso. El avance se ve en el panel de la operación.`);
  estado.subida = subirConAvance("/api/bd/importar", formulario, (hechos, total) => {
    const porcentaje = Math.floor((hechos * 100) / total);
    mostrarAvance(PANEL, { titulo, progreso: { porcentaje, detalle: `Subiendo el archivo… ${porcentaje} %` } });
  });

  let datos;
  try {
    datos = await estado.subida.promesa;
  } catch (e) {
    enMarcha(false);
    if (e.codigo === "cancelada") {
      $("bd-detalle").textContent = "La subida se canceló. No se importó nada.";
      anunciar("La subida se canceló. No se importó nada.");
    } else {
      $("bd-panel").hidden = true;
      await mostrarError(e, "Importar base de datos");
    }
    return;
  } finally {
    estado.subida = null;
  }
  await seguirTarea(datos.tarea);
}

function enMarcha(activo) {
  estado.ocupado = activo;
  disponibilidadBases();
}

async function retomar() {
  if (estado.ocupado) return;
  try {
    const tarea = await ultima(GRUPO);
    if (tarea && tarea.estado === "corriendo") {
      seguirTarea(tarea);
    } else if (tarea && !vistas.has(tarea.id)) {
      // Terminó mientras se estaba en otra pantalla: se cuenta cómo fue.
      mostrarAvance(PANEL, tarea);
      await terminada(tarea, true);
    }
  } catch { /* sin tareas que retomar */ }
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
    $("bd-detalle").textContent = tarea.error;
    anunciar(tarea.error);
    return;
  }
  if (tarea.estado === "fallida") {
    $("bd-detalle").textContent = "La operación falló.";
    await mostrarError({ message: prefijo + tarea.error, codigo: tarea.codigo_error }, tarea.titulo);
    return;
  }
  const r = tarea.resultado || {};
  if (r.tipo === "exportar") {
    // La descarga preparada vence a los pocos minutos: si terminó con la
    // pantalla cerrada, se pregunta en vez de bajarla sin aviso.
    if (retomada && !(await dialogos.confirmar(`${prefijo}La exportación terminó. ¿Desea descargar `
                                               + `${r.nombre} ahora?`, tarea.titulo))) return;
    descargar(r.token, r.nombre);
    $("bd-detalle").textContent = r.mensaje;
    anunciar(r.mensaje);
    return;
  }
  $("bd-detalle").textContent = r.mensaje;
  await cargarBases(r.nombre, r.mensaje);
  await dialogos.avisar(prefijo + r.mensaje, "Importar base de datos");
}

async function cancelar() {
  if (estado.subida) {
    estado.subida.cancelar();
    return;
  }
  await cancelarUltima(GRUPO);
}

// Al salir de la pantalla se deja de seguir la operación; sigue en el
// servidor y se retoma al volver. La subida sí sigue en esta página.
export function salir() {
  visita++;
  if (estado.seguimiento) estado.seguimiento.detener();
  estado.seguimiento = null;
  if (!estado.subida) enMarcha(false);
}

// --- Tablas de una base -----------------------------------------------------------------

async function mostrarTablas() {
  mostrarVista("bd-tablas", `Base de datos «${estado.bd}»`);
  migasHasta("bd-tablas");
  await cargarTablas(estado.tabla ? estado.tabla.nombre : null);
}

async function cargarTablas(seleccionar = null, aviso = "") {
  let datos;
  try {
    datos = await conMotor(() => obtener(`/api/bd/tablas?${consulta({ motor: estado.motor, bd: estado.bd })}`));
  } catch (e) {
    await mostrarError(e, "No se pudieron leer las tablas");
    return;
  }
  if (datos === null) return;
  estado.tablas = datos.tablas;
  const indice = estado.tablas.findIndex((t) => t.nombre === seleccionar);
  estado.tablaElegida = indice >= 0 ? indice : null;
  dibujarTabla($("bd-cuerpo-tablas"), "elegir-tabla",
               estado.tablas.map((t) => [t.etiqueta, String(t.filas)]), {
                 elegido: estado.tablaElegida,
                 alElegir: (i) => { estado.tablaElegida = i; disponibilidadTablas(); },
                 etiqueta: (c) => `Elegir ${c[0]}`,
                 vacio: "La base de datos no tiene tablas.",
                 teclas: (e) => { if (e.key === "Enter") { e.preventDefault(); abrirTabla("bd/filas"); } },
               });
  disponibilidadTablas();
  anunciar((aviso ? `${aviso} ` : "") + datos.resumen);
}

function disponibilidadTablas() {
  const hay = estado.tablaElegida !== null;
  for (const clave of ["estructura", "filas", "eliminar"]) {
    document.querySelector(`[data-bdt="${clave}"]`).disabled = !hay;
  }
}

function tablaElegida(titulo) {
  if (estado.tablaElegida === null) {
    dialogos.avisar("Seleccione una tabla de la lista.", titulo);
    return null;
  }
  return estado.tablas[estado.tablaElegida];
}

function abrirTabla(vista) {
  const tabla = tablaElegida(vista === "bd/filas" ? "Ver y editar filas" : "Modificar estructura");
  if (!tabla) return;
  estado.tabla = tabla;
  ir(vista, { motor: estado.motor, bd: estado.bd, esquema: tabla.esquema, tabla: tabla.nombre });
}

async function eliminarTabla() {
  const tabla = tablaElegida("Eliminar tabla");
  if (!tabla) return;
  if (!(await dialogos.confirmar(
    `¿Está seguro de que desea eliminar la tabla «${tabla.etiqueta}»?\n\n`
    + "Se borrarán todas sus filas. Esta acción no se puede deshacer.", "Eliminar tabla"))) return;
  try {
    const datos = await conMotor(() => enviar("/api/bd/tablas/eliminar", {
      motor: estado.motor, bd: estado.bd, esquema: tabla.esquema, tabla: tabla.nombre,
    }));
    if (datos === null) return;
    await cargarTablas(null, datos.mensaje);
  } catch (e) {
    await mostrarError(e, "Eliminar tabla");
  }
}

// --- Columna: el diálogo de agregar o modificar ------------------------------------------

const PRED_VALOR = "valor";
const PRED_EXPR = "expresion";

// Mantiene las combinaciones que el motor acepta.
function reglasColumna() {
  const motor = motorActual();
  const auto = $("dcol-auto").checked;
  const sinNulo = $("dcol-clave").checked || (auto && motor.auto_sin_nulo);
  if (sinNulo) $("dcol-nulo").checked = false;
  $("dcol-nulo").disabled = sinNulo;
  // Lo autoincremental ya genera su propio valor.
  if (auto) $("dcol-modo").value = "ninguno";
  $("dcol-modo").disabled = auto;
  $("dcol-valor").disabled = auto || ![PRED_VALOR, PRED_EXPR].includes($("dcol-modo").value);
}

function leerColumna() {
  return {
    nombre: $("dcol-nombre").value, tipo: $("dcol-tipo").value,
    nulo: $("dcol-nulo").checked, clave: $("dcol-clave").checked, auto: $("dcol-auto").checked,
    pred_modo: $("dcol-modo").value, pred_valor: $("dcol-valor").value,
  };
}

let columnaPendiente = null;   // {validar, resultado}

// Abre el diálogo. `validar(columna)` la manda al servidor y devuelve lo que
// haga falta guardar; si lanza un error de validación, el diálogo sigue
// abierto con el mensaje y el foco en el campo culpable.
async function pedirColumna({ original = null, modificar = false, validar }) {
  const c = original || { nombre: "", tipo: "", nulo: true, clave: false, auto: false,
                          pred_modo: "ninguno", pred_valor: "" };
  $("dcol-titulo").textContent = modificar ? "Modificar columna" : "Agregar columna";
  $("dcol-error").textContent = "";
  sugerenciasPara($("dcol-tipo"), motorActual().tipos);
  $("dcol-nombre").value = c.nombre;
  $("dcol-tipo").value = c.tipo;
  $("dcol-modo").value = c.pred_modo;
  $("dcol-valor").value = c.pred_valor || "";
  $("dcol-nulo").checked = c.nulo;
  $("dcol-clave").checked = c.clave;
  $("dcol-auto").checked = c.auto;
  // La clave primaria se decide al crear la columna.
  $("dcol-clave").disabled = modificar;
  reglasColumna();
  columnaPendiente = { validar, resultado: null };
  const respuesta = await dialogos.abrir($("dialogo-columna"), () => $("dcol-nombre").focus());
  return respuesta === "hecho" ? columnaPendiente.resultado : null;
}

async function aceptarColumna(evento) {
  if (!evento.submitter || evento.submitter.value !== "si") return;
  evento.preventDefault();
  $("dcol-error").textContent = "";
  try {
    const resultado = await columnaPendiente.validar(leerColumna());
    if (resultado === null) return;
    columnaPendiente.resultado = resultado;
    $("dialogo-columna").close("hecho");
  } catch (e) {
    if (!errorEnDialogo(e, "dcol-error", { nombre: "dcol-nombre", tipo: "dcol-tipo",
                                          valor: "dcol-valor", modo: "dcol-modo" })) {
      await mostrarError(e);
    }
  }
}

// --- Crear tabla ---------------------------------------------------------------------------

function dibujarNuevasColumnas(elegir = null) {
  estado.nuevaElegida = elegir;
  dibujarTabla($("dct-cuerpo"), "elegir-nueva-columna", estado.nuevasColumnas.map((c) => c.fila), {
    elegido: elegir,
    alElegir: (i) => { estado.nuevaElegida = i; },
    etiqueta: (c) => `Elegir ${c[0]}`,
    vacio: "Todavía no hay columnas.",
  });
  if (elegir !== null) enfocarElegido($("dct-cuerpo"));
  vistaSqlTabla();
}

let esperaSqlTabla = null;

function vistaSqlTabla() {
  clearTimeout(esperaSqlTabla);
  esperaSqlTabla = setTimeout(async () => {
    try {
      const datos = await enviar("/api/bd/tablas", {
        motor: estado.motor, bd: estado.bd, nombre: $("dct-nombre").value,
        columnas: estado.nuevasColumnas.map((c) => c.columna),
      });
      $("dct-sql").value = datos.sql;
    } catch { /* la vista previa es solo informativa */ }
  }, 200);
}

async function columnaNueva(original) {
  const indice = original ? estado.nuevaElegida : null;
  const otras = estado.nuevasColumnas.filter((_, i) => i !== indice).map((c) => c.columna.nombre);
  return pedirColumna({
    original: original ? original.columna : null,
    validar: (columna) => conMotor(() => enviar("/api/bd/columna/validar",
                                                { motor: estado.motor, columna, existentes: otras })),
  });
}

const ACCIONES_NUEVA = {
  agregar: async () => {
    const r = await columnaNueva(null);
    if (!r) return;
    estado.nuevasColumnas.push(r);
    dibujarNuevasColumnas(estado.nuevasColumnas.length - 1);
  },
  modificar: async () => {
    if (!exigirNueva()) return;
    const r = await columnaNueva(estado.nuevasColumnas[estado.nuevaElegida]);
    if (!r) return;
    estado.nuevasColumnas[estado.nuevaElegida] = r;
    dibujarNuevasColumnas(estado.nuevaElegida);
  },
  quitar: () => {
    if (!exigirNueva()) return;
    estado.nuevasColumnas.splice(estado.nuevaElegida, 1);
    const resto = estado.nuevasColumnas.length;
    dibujarNuevasColumnas(resto ? Math.min(estado.nuevaElegida, resto - 1) : null);
    if (!resto) document.querySelector('[data-dct="agregar"]').focus();
  },
  subir: () => mover(-1),
  bajar: () => mover(1),
};

function exigirNueva() {
  if (estado.nuevaElegida === null) {
    dialogos.avisar("Seleccione una columna de la lista.", "Columnas");
    return false;
  }
  return true;
}

function mover(paso) {
  if (!exigirNueva()) return;
  const i = estado.nuevaElegida;
  const destino = i + paso;
  if (destino < 0 || destino >= estado.nuevasColumnas.length) return;
  const lista = estado.nuevasColumnas;
  [lista[i], lista[destino]] = [lista[destino], lista[i]];
  dibujarNuevasColumnas(destino);
  anunciar(`${lista[destino].columna.nombre}: posición ${destino + 1} de ${lista.length}.`);
}

let tablaCreada = null;

async function crearTabla() {
  estado.nuevasColumnas = [];
  $("dct-nombre").value = "";
  $("dct-error").textContent = "";
  dibujarNuevasColumnas(null);
  const respuesta = await dialogos.abrir($("dialogo-crear-tabla"), () => $("dct-nombre").focus());
  if (respuesta === "hecho") await cargarTablas(tablaCreada.nombre, tablaCreada.mensaje);
}

async function aceptarCrearTabla(evento) {
  if (!evento.submitter || evento.submitter.value !== "si") return;
  evento.preventDefault();
  $("dct-error").textContent = "";
  try {
    const datos = await conMotor(() => enviar("/api/bd/tablas", {
      motor: estado.motor, bd: estado.bd, nombre: $("dct-nombre").value,
      columnas: estado.nuevasColumnas.map((c) => c.columna), ejecutar: true,
    }));
    if (datos === null) return;
    tablaCreada = datos;
    $("dialogo-crear-tabla").close("hecho");
  } catch (e) {
    if (!errorEnDialogo(e, "dct-error", { nombre: "dct-nombre" })) await mostrarError(e);
  }
}

// --- Estructura -------------------------------------------------------------------------------

async function mostrarEstructura() {
  mostrarVista("bd-estructura", `Estructura de «${estado.tabla.etiqueta}»`);
  migasHasta("bd-estructura", [{ texto: `Estructura de ${estado.tabla.etiqueta}`, hash: "" }]);
  await cargarColumnas();
}

async function cargarColumnas(seleccionar = null, aviso = "") {
  let datos;
  try {
    datos = await conMotor(() => obtener(`/api/bd/columnas?${consulta(paramsTabla())}`));
  } catch (e) {
    await mostrarError(e, "No se pudieron leer las columnas");
    return;
  }
  if (datos === null) return;
  estado.tabla = datos.tabla;
  estado.columnas = datos.columnas;
  const indice = estado.columnas.findIndex((c) => c.nombre === seleccionar);
  estado.columnaElegida = indice >= 0 ? indice : null;
  dibujarTabla($("bd-cuerpo-columnas"), "elegir-columna", datos.filas, {
    elegido: estado.columnaElegida,
    alElegir: (i) => { estado.columnaElegida = i; disponibilidadColumnas(); },
    etiqueta: (c) => `Elegir ${c[0]}`,
    vacio: "La tabla no tiene columnas.",
  });
  disponibilidadColumnas();
  anunciar((aviso ? `${aviso} ` : "") + datos.resumen);
}

function disponibilidadColumnas() {
  const hay = estado.columnaElegida !== null;
  document.querySelector('[data-bde="modificar"]').disabled = !hay;
  document.querySelector('[data-bde="eliminar"]').disabled = !hay;
}

function columnaElegida(titulo) {
  if (estado.columnaElegida === null) {
    dialogos.avisar("Seleccione una columna de la lista.", titulo);
    return null;
  }
  return estado.columnas[estado.columnaElegida];
}

// Muestra el SQL y, si se acepta, lo ejecuta: cada cambio de estructura se
// ve antes de hacerse.
async function confirmarYEjecutar(pedido, plan) {
  if (plan.sin_cambios) {
    if (plan.mensaje) anunciar(plan.mensaje);
    return;
  }
  if (!(await dialogos.mostrarTexto(plan.titulo, plan.encabezado, plan.sql, { confirmar: true }))) return;
  try {
    const datos = await conMotor(() => enviar("/api/bd/estructura", { ...pedido, ejecutar: true }));
    if (datos === null) return;
    if (datos.tabla) {
      // Se renombró: la dirección y la ruta de navegación cambian.
      estado.tabla = datos.tabla;
      history.replaceState(null, "", `#/bd/estructura?${consulta(paramsTabla())}`);
      mostrarVista("bd-estructura", `Estructura de «${estado.tabla.etiqueta}»`);
      migasHasta("bd-estructura", [{ texto: `Estructura de ${estado.tabla.etiqueta}`, hash: "" }]);
    }
    await cargarColumnas(datos.seleccionar, datos.mensaje);
  } catch (e) {
    await mostrarError(e, plan.titulo);
    await cargarColumnas();
  }
}

async function cambioColumna(accion, original) {
  const base = { ...paramsTabla(), accion, original: original ? original.nombre : "" };
  let pedido = null;
  const plan = await pedirColumna({
    original, modificar: accion === "modificar",
    validar: async (columna) => {
      pedido = { ...base, columna };
      return conMotor(() => enviar("/api/bd/estructura", pedido));
    },
  });
  if (plan) await confirmarYEjecutar(pedido, plan);
}

const ACCIONES_ESTRUCTURA = {
  agregar: () => cambioColumna("agregar", null),
  modificar: () => {
    const columna = columnaElegida("Modificar columna");
    if (columna) cambioColumna("modificar", columna);
  },
  eliminar: async () => {
    const columna = columnaElegida("Eliminar columna");
    if (!columna) return;
    const pedido = { ...paramsTabla(), accion: "eliminar", original: columna.nombre };
    try {
      const plan = await conMotor(() => enviar("/api/bd/estructura", pedido));
      if (plan) await confirmarYEjecutar(pedido, plan);
    } catch (e) {
      await mostrarError(e, "Eliminar columna");
    }
  },
  renombrar: async () => {
    const nuevo = await dialogos.pedirTexto("Renombrar tabla",
                                            `Nuevo nombre para la tabla «${estado.tabla.etiqueta}»:`,
                                            estado.tabla.nombre);
    if (nuevo === null) return;
    const pedido = { ...paramsTabla(), accion: "renombrar", nuevo_nombre: nuevo };
    try {
      const plan = await conMotor(() => enviar("/api/bd/estructura", pedido));
      if (plan) await confirmarYEjecutar(pedido, plan);
    } catch (e) {
      if (e.codigo === "validacion") await dialogos.avisar(e.message, "Renombrar tabla");
      else await mostrarError(e, "Renombrar tabla");
    }
  },
  actualizar: () => cargarColumnas(estado.columnas[estado.columnaElegida]?.nombre ?? null),
};

// --- Filas ----------------------------------------------------------------------------------------

async function mostrarFilas() {
  mostrarVista("bd-filas", `Filas de «${estado.tabla.etiqueta}»`);
  migasHasta("bd-filas", [{ texto: `Filas de ${estado.tabla.etiqueta}`, hash: "" }]);
  await cargarFilas();
}

async function cargarFilas(seleccion = null, aviso = "") {
  let datos;
  try {
    datos = await conMotor(() => obtener(`/api/bd/filas?${consulta(paramsTabla())}`));
  } catch (e) {
    await mostrarError(e, "No se pudieron leer las filas");
    return;
  }
  if (datos === null) return;
  estado.tabla = datos.tabla;
  estado.lectura = datos.lectura;
  estado.totalFilas = datos.total;
  estado.filasMostradas = 0;
  estado.columnas = datos.columnas;
  estado.filaElegida = null;
  $("bd-nota-binarias").hidden = !datos.nota_binarias;
  $("bd-nota-binarias").textContent = datos.nota_binarias;

  const cabecera = document.createElement("th");
  cabecera.scope = "col";
  cabecera.className = "col-marca";
  cabecera.innerHTML = '<span class="solo-lector">Elegir</span>';
  $("bd-cabecera-filas").replaceChildren(cabecera, ...datos.columnas.map((c) => {
    const th = document.createElement("th");
    th.scope = "col";
    th.textContent = c.nombre;
    th.title = c.tipo;
    return th;
  }));
  $("bd-cuerpo-filas").replaceChildren();
  $("bd-leyenda-filas").textContent = datos.resumen;
  // Se traen tantos tramos como haga falta para volver a mostrar la fila
  // que estaba elegida.
  const hasta = seleccion === null ? TRAMO_FILAS
    : Math.max(TRAMO_FILAS, Math.ceil((seleccion + 1) / TRAMO_FILAS) * TRAMO_FILAS);
  await masFilas(hasta, false);
  if (seleccion !== null && seleccion < estado.filasMostradas) {
    estado.filaElegida = seleccion;
    const radio = $("bd-cuerpo-filas").querySelector(`input[value="${seleccion}"]`);
    if (radio) { radio.checked = true; radio.focus(); }
  }
  disponibilidadFilas();
  anunciar((aviso ? `${aviso} ` : "") + datos.resumen);
}

async function masFilas(cantidad = TRAMO_FILAS, enfocar = true) {
  let datos;
  try {
    datos = await obtener(`/api/bd/filas/tramo?${consulta({
      lectura: estado.lectura, desde: estado.filasMostradas, cantidad,
    })}`);
  } catch (e) {
    await mostrarError(e);
    return;
  }
  const desde = estado.filasMostradas;
  const cuerpo = $("bd-cuerpo-filas");
  const temporal = document.createElement("tbody");
  dibujarTabla(temporal, "elegir-fila", datos.filas, {
    elegido: null,
    alElegir: (i) => { estado.filaElegida = desde + i; disponibilidadFilas(); },
    etiqueta: (celdas, i) => `Elegir fila ${desde + i + 1}: ${celdas[0] ?? ""}`,
    vacio: "La tabla está vacía.",
    teclas: teclasFila,
  });
  // Los valores de los botones de opción son la posición en la lectura.
  temporal.querySelectorAll("input").forEach((radio, i) => {
    radio.value = String(desde + i);
    radio.id = `elegir-fila-${desde + i}`;
    radio.closest("tr").querySelector("label").htmlFor = radio.id;
  });
  if (desde === 0) cuerpo.replaceChildren(...temporal.children);
  else cuerpo.append(...temporal.children);
  estado.filasMostradas = desde + datos.filas.length;
  $("bd-mas-filas").hidden = !datos.hay_mas;
  if (enfocar && datos.filas.length) {
    cuerpo.querySelector(`input[value="${desde}"]`)?.focus();
    anunciar(`Se agregaron ${datos.filas.length} filas. Se muestran ${estado.filasMostradas} de ${estado.totalFilas}.`);
  }
}

function teclasFila(evento) {
  if (evento.key === "Delete") { evento.preventDefault(); ACCIONES_FILAS.eliminar(); }
  if (evento.key === "Insert") { evento.preventDefault(); ACCIONES_FILAS.agregar(); }
  if (evento.key === "Enter") { evento.preventDefault(); ACCIONES_FILAS.editar(); }
}

function disponibilidadFilas() {
  const hay = estado.filaElegida !== null;
  document.querySelector('[data-bdf="editar"]').disabled = !hay;
  document.querySelector('[data-bdf="eliminar"]').disabled = !hay;
  document.querySelector('[data-bdf="agregar"]').disabled = !estado.columnas.length;
}

function filaElegida(titulo) {
  if (estado.filaElegida === null) {
    dialogos.avisar("Seleccione una fila de la lista.", titulo);
    return null;
  }
  return estado.filaElegida;
}

const CALCULADA = "__calculada";

// El formulario de una fila: un campo por columna y al lado qué usar.
async function dialogoFila(titulo, campos) {
  const idTitulo = "dfila-titulo";
  const dialogo = document.createElement("dialog");
  dialogo.className = "ancho";
  dialogo.setAttribute("aria-labelledby", idTitulo);
  const formulario = document.createElement("form");
  formulario.method = "dialog";
  formulario.noValidate = true;
  const h2 = document.createElement("h2");
  h2.id = idTitulo;
  h2.textContent = titulo;
  formulario.append(h2);

  const controles = campos.map((campo, i) => {
    const fila = document.createElement("div");
    fila.className = "fila-bd";
    const id = `dfila-campo-${i}`;
    const etiqueta = document.createElement("label");
    etiqueta.htmlFor = id;
    etiqueta.textContent = `${campo.nombre} (${campo.tipo})`;
    const texto = document.createElement(campo.largo ? "textarea" : "input");
    texto.id = id;
    texto.spellcheck = false;
    texto.autocomplete = "off";
    if (campo.largo) texto.rows = 3;
    texto.value = campo.valor ?? "";
    const selector = document.createElement("select");
    selector.setAttribute("aria-label", `Usar para ${campo.nombre}`);
    for (const modo of campo.modos) {
      selector.append(new Option(modo.etiqueta, modo.clave ?? CALCULADA));
    }
    selector.value = campo.modo ?? CALCULADA;
    if (campo.modos.length === 1 && campo.modos[0].clave === null) texto.readOnly = true;
    // Escribir en un campo es elegir el valor escrito.
    texto.addEventListener("input", () => {
      if ([...selector.options].some((o) => o.value === "valor")) selector.value = "valor";
    });
    fila.append(etiqueta, texto, selector);
    formulario.append(fila);
    return { texto, selector };
  });

  const acciones = document.createElement("div");
  acciones.className = "acciones";
  const aceptar = document.createElement("button");
  aceptar.value = "si";
  aceptar.className = "principal";
  aceptar.textContent = "Guardar";
  const cancelar = document.createElement("button");
  cancelar.value = "no";
  cancelar.formNoValidate = true;
  cancelar.textContent = "Cancelar";
  acciones.append(aceptar, cancelar);
  formulario.append(acciones);
  dialogo.append(formulario);
  document.body.append(dialogo);

  const respuesta = await dialogos.abrir(dialogo, () => controles[0]?.texto.focus());
  const entradas = controles.map(({ texto, selector }) => [
    selector.value === CALCULADA ? null : selector.value, texto.value,
  ]);
  dialogo.remove();
  return respuesta === "si" ? entradas : null;
}

async function trasCambioFila(datos, seleccion) {
  if (datos.sin_cambios) {
    anunciar(datos.mensaje);
    return;
  }
  if (datos.ninguna) {
    await dialogos.avisar(datos.mensaje, "Filas");
    await cargarFilas(seleccion);
    return;
  }
  await cargarFilas(seleccion, datos.mensaje);
}

const ACCIONES_FILAS = {
  agregar: async () => {
    try {
      const { campos } = await obtener(`/api/bd/filas/formulario?${consulta({ lectura: estado.lectura })}`);
      const entradas = await dialogoFila("Agregar fila", campos);
      if (!entradas) return;
      const datos = await conMotor(() => enviar("/api/bd/filas/agregar",
                                                { lectura: estado.lectura, entradas }));
      if (datos) await trasCambioFila(datos, estado.filaElegida);
    } catch (e) {
      await mostrarError(e, "Agregar fila");
      if (e.codigo === "sin_lectura") await cargarFilas();
    }
  },
  editar: async () => {
    const indice = filaElegida("Editar fila");
    if (indice === null) return;
    try {
      const { campos } = await obtener(`/api/bd/filas/formulario?${consulta({ lectura: estado.lectura, indice })}`);
      const entradas = await dialogoFila("Editar fila", campos);
      if (!entradas) return;
      const datos = await conMotor(() => enviar("/api/bd/filas/editar",
                                                { lectura: estado.lectura, indice, entradas }));
      if (datos) await trasCambioFila(datos, indice);
    } catch (e) {
      await mostrarError(e, "Editar fila");
      if (e.codigo === "sin_lectura") await cargarFilas();
    }
  },
  eliminar: async () => {
    const indice = filaElegida("Eliminar fila");
    if (indice === null) return;
    try {
      const { mensaje } = await obtener(`/api/bd/filas/pregunta-eliminar?${consulta({ lectura: estado.lectura, indice })}`);
      if (!(await dialogos.confirmar(mensaje, "Eliminar fila"))) return;
      const datos = await conMotor(() => enviar("/api/bd/filas/eliminar", { lectura: estado.lectura, indice }));
      if (datos) await trasCambioFila(datos, Math.max(0, indice - 1));
    } catch (e) {
      await mostrarError(e, "Eliminar fila");
      if (e.codigo === "sin_lectura") await cargarFilas();
    }
  },
  actualizar: () => cargarFilas(estado.filaElegida),
};

// --- Privilegios ---------------------------------------------------------------------------------

let datosUsuarios = null;

async function mostrarPrivilegios() {
  mostrarVista("bd-privilegios", `Privilegios sobre «${estado.bd}»`);
  migasHasta("bd-privilegios", [{ texto: "Privilegios", hash: "" }]);
  $("bd-leyenda-privilegios").textContent = `Privilegios sobre «${estado.bd}»`;
  await cargarUsuarios();
}

async function cargarUsuarios(seleccionar = null, aviso = "") {
  try {
    datosUsuarios = await conMotor(() => obtener(`/api/bd/usuarios?${consulta({ motor: estado.motor })}`));
  } catch (e) {
    await mostrarError(e, "No se pudieron leer los usuarios");
    return;
  }
  if (datosUsuarios === null) return;
  estado.usuarios = datosUsuarios.usuarios;
  $("bd-usuarios").replaceChildren(...estado.usuarios.map((u, i) => new Option(u.etiqueta, String(i))));
  $("bd-lista-privilegios").replaceChildren(...datosUsuarios.privilegios.map((p) => {
    const etiqueta = document.createElement("label");
    etiqueta.className = "opcion";
    const casilla = document.createElement("input");
    casilla.type = "checkbox";
    casilla.value = p.nombre;
    etiqueta.append(casilla, ` ${p.nombre} - ${p.descripcion}`);
    return etiqueta;
  }));
  $("bd-nota-privilegios").textContent = datosUsuarios.nota;
  estado.usuario = null;
  estado.originales = new Set();

  const indice = seleccionar
    ? estado.usuarios.findIndex((u) => u.nombre === seleccionar.nombre && u.host === seleccionar.host)
    : -1;
  if (indice >= 0) {
    $("bd-usuarios").value = String(indice);
    await elegirUsuario(indice, aviso);
    return;
  }
  $("bd-usuarios").selectedIndex = -1;
  disponibilidadPrivilegios();
  anunciar((aviso ? `${aviso} ` : "")
           + (estado.usuarios.length ? "Elija un usuario para ver y cambiar sus privilegios."
             : "No hay usuarios."));
}

function casillasPrivilegios() {
  return [...$("bd-lista-privilegios").querySelectorAll("input")];
}

function marcados() {
  return new Set(casillasPrivilegios().filter((c) => c.checked).map((c) => c.value));
}

function hayPendientes() {
  if (estado.usuario === null) return false;
  const ahora = marcados();
  return ahora.size !== estado.originales.size || [...ahora].some((p) => !estado.originales.has(p));
}

async function descartarPendientes() {
  if (!hayPendientes()) return true;
  return dialogos.confirmar(
    `Hay cambios en los privilegios de ${estado.usuarios[estado.usuario].etiqueta} que no se `
    + "aplicaron. ¿Desea descartarlos?", "Cambios sin aplicar");
}

export async function puedeSalir() {
  return descartarPendientes();
}

async function elegirUsuario(indice, aviso = "") {
  estado.usuario = indice;
  const usuario = estado.usuarios[indice];
  casillasPrivilegios().forEach((c) => { c.checked = false; });
  let datos;
  try {
    datos = await conMotor(() => obtener(`/api/bd/privilegios?${consulta({
      motor: estado.motor, bd: estado.bd, nombre: usuario.nombre, host: usuario.host || "",
    })}`));
  } catch (e) {
    await mostrarError(e);
    return;
  }
  if (datos === null || estado.usuario !== indice) return;
  estado.originales = new Set(datos.privilegios);
  casillasPrivilegios().forEach((c) => { c.checked = estado.originales.has(c.value); });
  disponibilidadPrivilegios();
  anunciar((aviso ? `${aviso} ` : "") + datos.resumen);
}

async function alCambiarUsuario() {
  const nuevo = Number($("bd-usuarios").value);
  if (nuevo === estado.usuario) return;
  if (!(await descartarPendientes())) {
    $("bd-usuarios").value = estado.usuario === null ? "" : String(estado.usuario);
    return;
  }
  await elegirUsuario(nuevo);
}

function disponibilidadPrivilegios() {
  const hay = estado.usuario !== null;
  $("bd-grupo-privilegios").disabled = !hay;
  for (const clave of ["todos", "ninguno", "aplicar"]) {
    document.querySelector(`[data-bdp="${clave}"]`).disabled = !hay;
  }
}

async function aplicarPrivilegios() {
  if (estado.usuario === null) return;
  const usuario = estado.usuarios[estado.usuario];
  const pedido = { motor: estado.motor, bd: estado.bd, nombre: usuario.nombre,
                   host: usuario.host || "", marcados: [...marcados()] };
  try {
    const plan = await conMotor(() => enviar("/api/bd/privilegios", pedido));
    if (plan === null) return;
    if (plan.sin_cambios) {
      anunciar(plan.mensaje);
      return;
    }
    if (!(await dialogos.confirmar(plan.pregunta, "Aplicar privilegios"))) return;
    const datos = await conMotor(() => enviar("/api/bd/privilegios", { ...pedido, ejecutar: true }));
    if (datos) await elegirUsuario(estado.usuario, datos.mensaje);
  } catch (e) {
    await mostrarError(e, "Aplicar privilegios");
  }
}

let usuarioCreado = null;

async function crearUsuario() {
  if (!(await descartarPendientes())) return;
  const motor = motorActual();
  $("dub-titulo").textContent = `Crear usuario de ${motor.nombre}`;
  $("dub-error").textContent = "";
  for (const id of ["dub-nombre", "dub-clave", "dub-confirmacion"]) $(id).value = "";
  $("dub-bloque-host").hidden = !datosUsuarios.usa_host;
  $("dub-host").value = "localhost";
  sugerenciasPara($("dub-host"), datosUsuarios.hosts);
  $("dub-ayuda-host").textContent = datosUsuarios.ayuda_host;
  const respuesta = await dialogos.abrir($("dialogo-usuario-bd"), () => $("dub-nombre").focus());
  if (respuesta === "hecho") {
    await cargarUsuarios({ nombre: usuarioCreado.nombre, host: usuarioCreado.host }, usuarioCreado.mensaje);
  }
}

async function aceptarUsuario(evento) {
  if (!evento.submitter || evento.submitter.value !== "si") return;
  evento.preventDefault();
  $("dub-error").textContent = "";
  try {
    const datos = await conMotor(() => enviar("/api/bd/usuarios", {
      motor: estado.motor, nombre: $("dub-nombre").value,
      host: datosUsuarios.usa_host ? $("dub-host").value : null,
      clave: $("dub-clave").value, confirmacion: $("dub-confirmacion").value,
    }));
    if (datos === null) return;
    usuarioCreado = datos;
    $("dialogo-usuario-bd").close("hecho");
  } catch (e) {
    if (!errorEnDialogo(e, "dub-error", { nombre: "dub-nombre", host: "dub-host",
                                         clave: "dub-clave", confirmacion: "dub-confirmacion" })) {
      await mostrarError(e);
    }
  }
}

// --- Arranque --------------------------------------------------------------------------------------

function enlazar(atributo, acciones) {
  for (const boton of document.querySelectorAll(`[${atributo}]`)) {
    const clave = boton.getAttribute(atributo);
    if (acciones[clave]) boton.addEventListener("click", acciones[clave]);
  }
}

export function iniciar() {
  enlazar("data-bd", {
    crear: crearBase, abrir: abrirBase, eliminar: eliminarBase,
    exportar: exportarBase, importar: importarBase,
    actualizar: () => cargarBases(),
  });
  $("form-importar-bd").addEventListener("submit", aceptarImportar);
  $("dib-archivo").addEventListener("change", proponerNombre);
  $("bd-cancelar").addEventListener("click", cancelar);
  $("bd-motor").addEventListener("change", () => {
    estado.motor = $("bd-motor").value;
    estado.base = null;
    history.replaceState(null, "", hashBases());
    elegirMotor();
  });
  $("form-crear-bd").addEventListener("submit", aceptarCrearBase);
  $("dcb-nombre").addEventListener("input", vistaSqlBase);
  $("dcb-codificacion").addEventListener("change", vistaSqlBase);

  enlazar("data-bdt", {
    crear: crearTabla,
    estructura: () => abrirTabla("bd/estructura"),
    filas: () => abrirTabla("bd/filas"),
    eliminar: eliminarTabla,
    privilegios: () => ir("bd/privilegios", { motor: estado.motor, bd: estado.bd }),
    actualizar: () => cargarTablas(estado.tablas[estado.tablaElegida]?.nombre ?? null),
  });
  enlazar("data-dct", ACCIONES_NUEVA);
  $("form-crear-tabla").addEventListener("submit", aceptarCrearTabla);
  $("dct-nombre").addEventListener("input", vistaSqlTabla);

  $("form-columna").addEventListener("submit", aceptarColumna);
  $("form-columna").addEventListener("change", reglasColumna);

  enlazar("data-bde", ACCIONES_ESTRUCTURA);
  enlazar("data-bdf", ACCIONES_FILAS);
  $("bd-mas-filas").addEventListener("click", () => masFilas());

  $("bd-usuarios").addEventListener("change", alCambiarUsuario);
  $("bd-crear-usuario").addEventListener("click", crearUsuario);
  $("form-usuario-bd").addEventListener("submit", aceptarUsuario);
  enlazar("data-bdp", {
    todos: () => { casillasPrivilegios().forEach((c) => { c.checked = true; }); anunciar("Todos los privilegios marcados."); },
    ninguno: () => { casillasPrivilegios().forEach((c) => { c.checked = false; }); anunciar("Todos los privilegios desmarcados."); },
    aplicar: aplicarPrivilegios,
  });
}

export function olvidar() {
  estado.motores = [];
  estado.motor = null;
  estado.bases = [];
  estado.base = null;
  estado.bd = null;
  estado.tabla = null;
  estado.lectura = null;
  estado.usuario = null;
  estado.originales = new Set();
}
