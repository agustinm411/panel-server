// Gestor de contenedores.
//
// La tabla muestra todos los contenedores, también los detenidos, y cada
// fila se elige con un botón de opción. Los botones se habilitan según el
// estado del elegido: solo se detiene o se entra a uno en marcha, y solo se
// elimina uno detenido.
//
// Arrancar un proyecto (docker compose up -d) puede tardar minutos
// descargando imágenes: corre como tarea del servidor y su salida se ve en
// vivo. Añadir abre el asistente de Compose (compose.js).
//
// Comprobar actualizaciones pregunta a los registros si hay una versión
// nueva de cada imagen, sin descargar nada, y rellena su columna. Actualizar
// imagen descarga (o reconstruye) la del elegido y lo recrea: también es
// una tarea del servidor.

import { consulta, enviar, obtener } from "./api.js";
import * as compose from "./compose.js";
import * as dialogos from "./dialogos.js";
import { mostrarError } from "./errores.js";
import { $, anexarSalida, anunciar } from "./interfaz.js";
import { comoRoot } from "./privilegios.js";
import { guardarComo, elegirArchivo } from "./selector.js";
import { seguirEnPantalla, ultima } from "./seguimiento.js";

const GRUPO = "contenedores";

const estado = {
  motores: [],
  motor: null,
  contenedores: [],
  elegido: null,          // id del contenedor elegido
  ocupado: false,
  seguimiento: null,
  ultimoCompose: null,    // Arrancar proyecto empieza en su carpeta
  borrador: null,         // lo rellenado en el asistente sin guardar
  actualizaciones: {},    // id → {estado, texto, detalle}, al comprobar
  dockerfiles: {},        // nombre → {dockerfile, contexto} usados al reconstruir
};

// Ver programas.js: un seguimiento de otra visita no toca la pantalla.
let visita = 0;

const boton = (clave) => document.querySelector(`[data-contenedor="${clave}"]`);

function elegidoFila() {
  return estado.contenedores.find((c) => c.id === estado.elegido) || null;
}

// --- Entrar y salir de la pantalla -------------------------------------------------

export async function mostrar() {
  visita++;
  try {
    const datos = await obtener("/api/contenedores/motores");
    estado.motores = datos.motores;
  } catch (e) {
    if (e.codigo === "sin_motores") {
      await dialogos.avisar(e.message, "Gestor de contenedores");
    } else {
      await mostrarError(e);
    }
    location.hash = "#/panel";
    return;
  }
  if (!estado.motores.some((m) => m.clave === estado.motor)) estado.motor = estado.motores[0].clave;
  dibujarMotores();

  try {
    const tarea = await ultima(GRUPO);
    if (tarea && tarea.estado === "corriendo") {
      seguirTarea(tarea);
      return;
    }
  } catch { /* sin tareas que retomar */ }
  await cargar();
}

export function salir() {
  visita++;
  if (estado.seguimiento) estado.seguimiento.detener();
  estado.seguimiento = null;
  estado.ocupado = false;
}

function dibujarMotores() {
  const varios = estado.motores.length > 1;
  $("bloque-motor").hidden = !varios;
  $("motor-unico").hidden = varios;
  if (varios) {
    $("motor").replaceChildren(...estado.motores.map((m) => new Option(m.descripcion, m.clave)));
    $("motor").value = estado.motor;
  } else {
    $("motor-unico").textContent = `Motor: ${estado.motores[0].descripcion}`;
  }
}

function motorActual() {
  return estado.motores.find((m) => m.clave === estado.motor);
}

// --- Lista --------------------------------------------------------------------------

async function cargar(aviso = "") {
  const motor = motorActual();
  estado.contenedores = [];
  dibujar();
  if (!motor.gestionable) {
    anunciar(`La gestión de contenedores de ${motor.etiqueta} todavía no está disponible.`);
    return;
  }
  let datos;
  try {
    datos = await comoRoot(() => obtener(`/api/contenedores?${consulta({ motor: motor.clave })}`));
  } catch (e) {
    await mostrarError(e, "No se pudo leer la lista de contenedores");
    return;
  }
  if (datos === null) {
    anunciar("Hacen falta privilegios de root para usar Docker en este servidor.");
    return;
  }
  estado.contenedores = datos.contenedores;
  if (!elegidoFila()) estado.elegido = null;
  dibujar();
  anunciar(aviso || datos.resumen);
}

function dibujar() {
  const filas = estado.contenedores.map((c, i) => {
    const fila = document.createElement("tr");
    const id = `elegir-contenedor-${i}`;
    const celdaMarca = document.createElement("td");
    const radio = document.createElement("input");
    radio.type = "radio";
    radio.name = "elegir-contenedor";
    radio.id = id;
    radio.value = c.id;
    radio.checked = c.id === estado.elegido;
    radio.setAttribute("aria-label", `Elegir ${c.nombre}`);
    radio.addEventListener("change", () => {
      estado.elegido = c.id;
      actualizarDisponibilidad();
    });
    celdaMarca.append(radio);
    fila.append(celdaMarca);

    const nombre = document.createElement("th");
    nombre.scope = "row";
    const etiqueta = document.createElement("label");
    etiqueta.htmlFor = id;
    etiqueta.textContent = c.nombre;
    nombre.append(etiqueta);
    fila.append(nombre);

    const actualizacion = estado.actualizaciones[c.id];
    for (const valor of [c.imagen, c.estado, actualizacion ? actualizacion.texto : "", c.puertos, c.id]) {
      const celda = document.createElement("td");
      celda.textContent = valor;
      fila.append(celda);
    }
    if (actualizacion) fila.children[4].title = actualizacion.detalle;
    return fila;
  });
  if (!filas.length) {
    const fila = document.createElement("tr");
    const celda = document.createElement("td");
    celda.colSpan = 7;
    celda.className = "vacio";
    celda.textContent = "No hay contenedores.";
    fila.append(celda);
    filas.push(fila);
  }
  $("cuerpo-contenedores").replaceChildren(...filas);
  actualizarDisponibilidad();
}

function actualizarDisponibilidad() {
  const fila = elegidoFila();
  const motor = motorActual();
  const libre = Boolean(motor && motor.gestionable) && !estado.ocupado;
  const conFila = libre && fila !== null;
  boton("detener").disabled = !(conFila && fila.en_marcha);
  boton("entrar").disabled = !(conFila && fila.en_marcha);
  boton("reiniciar").disabled = !conFila;
  boton("eliminar").disabled = !(conFila && !fila.en_marcha);
  boton("anadir").disabled = !libre;
  boton("arrancar").disabled = !libre;
  boton("actualizar-imagen").disabled = !conFila;
  boton("comprobar").disabled = !libre || !estado.contenedores.length;
  boton("actualizar").disabled = estado.ocupado;
}

// --- Detener, reiniciar, eliminar -------------------------------------------------------

async function operar(operacion) {
  const fila = elegidoFila();
  if (!fila || estado.ocupado) return;
  const nombre = `«${fila.nombre}» (${fila.imagen})`;
  const preguntas = {
    detener: [`¿Detener el contenedor ${nombre}?`, "Detener contenedor"],
    reiniciar: [fila.en_marcha
      ? `¿Reiniciar el contenedor ${nombre}?`
      // docker restart sobre uno detenido simplemente lo arranca.
      : `El contenedor ${nombre} está detenido. ¿Ponerlo en marcha?`, "Reiniciar contenedor"],
    eliminar: [`¿Eliminar el contenedor ${nombre}?\n\nEsta acción no se puede deshacer.`,
               "Eliminar contenedor"],
  };
  const [pregunta, titulo] = preguntas[operacion];
  if (!(await dialogos.confirmar(pregunta, titulo))) return;

  const gerundio = { detener: "Deteniendo", reiniciar: "Reiniciando", eliminar: "Eliminando" }[operacion];
  anunciar(`${gerundio} el contenedor «${fila.nombre}»…`);
  estado.ocupado = true;
  actualizarDisponibilidad();
  try {
    const datos = await comoRoot(() => enviar(`/api/contenedores/${operacion}`,
                                              { motor: estado.motor, id: fila.id }));
    estado.ocupado = false;
    // La lista se recarga también si falla: el estado pudo cambiar igual.
    await cargar(datos ? datos.mensaje : "");
  } catch (e) {
    estado.ocupado = false;
    await mostrarError(e, titulo);
    await cargar();
  }
}

// --- Entrar a un contenedor -----------------------------------------------------------

async function entrar() {
  const fila = elegidoFila();
  if (!fila || !fila.en_marcha || estado.ocupado) return;
  anunciar(`Comprobando el contenedor «${fila.nombre}»…`);
  let datos;
  try {
    datos = await comoRoot(() => enviar("/api/contenedores/entrar",
                                        { motor: estado.motor, id: fila.id }));
  } catch (e) {
    if (e.codigo === "sin_shell") {
      anunciar(`No se puede entrar a «${fila.nombre}».`);
      await dialogos.avisar(e.message, "Entrar a este contenedor");
    } else {
      await mostrarError(e, "Entrar a este contenedor");
    }
    return;
  }
  if (datos === null) return;
  // app.js actualiza la sesión, olvida lo que cada pantalla sabía del
  // servidor y vuelve al panel.
  document.dispatchEvent(new CustomEvent("destino-cambiado", { detail: { mensaje: datos.mensaje } }));
}

// --- Arrancar un proyecto --------------------------------------------------------------

function carpetaDe(ruta) {
  const corte = ruta.lastIndexOf("/");
  return corte <= 0 ? "/" : ruta.slice(0, corte);
}

async function elegirYArrancar() {
  const ruta = await elegirArchivo({
    titulo: "Elegir el archivo Compose del proyecto",
    ruta: estado.ultimoCompose ? carpetaDe(estado.ultimoCompose) : ".",
  });
  if (!ruta) return;
  if (!(await dialogos.confirmar(
    `¿Arrancar el proyecto definido en ${ruta}?\n\n`
    + "Si faltan imágenes se descargarán, y eso puede tardar varios minutos.",
    "Arrancar proyecto"))) return;
  await arrancar(ruta, false);
}

async function arrancar(ruta, root) {
  let datos;
  try {
    datos = await comoRoot(() => enviar("/api/contenedores/arrancar",
                                        { motor: estado.motor, ruta, root }));
  } catch (e) {
    await mostrarError(e, "Arrancar proyecto");
    return;
  }
  if (datos === null) return;
  await seguirTarea(datos.tarea);
}

async function seguirTarea(tarea) {
  const mia = visita;
  const salida = $("ct-salida");
  $("ct-panel-tarea").hidden = false;
  $("ct-t-tarea").textContent = tarea.titulo;
  $("ct-estado-tarea").textContent = "En curso…";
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

  const resultado = final.resultado || {};
  if (resultado.actualizado && estado.elegido) delete estado.actualizaciones[estado.elegido];
  if (final.estado !== "terminada") {
    $("ct-estado-tarea").textContent = `${final.titulo}: falló.`;
    await mostrarError({ message: final.error, codigo: final.codigo_error }, final.titulo);
    await cargar();
    return;
  }
  $("ct-estado-tarea").textContent = resultado.estado;
  if (resultado.ok) {
    await cargar(resultado.estado);
    if (resultado.imagen_anterior) await ofrecerBorrarImagen(resultado.imagen_anterior);
    return;
  }
  anunciar(resultado.estado);
  if (resultado.falta_permiso) {
    // El usuario no puede leer el archivo o usar Docker: se ofrece sudo.
    if (await dialogos.confirmar(
      `${resultado.estado}\n\nEl servidor negó el permiso. ¿Desea reintentarlo con privilegios de root?`,
      "Permiso denegado")) {
      if (resultado.repetir) await lanzarActualizacion({ ...resultado.repetir, root: true });
      else await arrancar(resultado.ruta, true);
      return;
    }
  } else {
    await dialogos.mostrarTexto(final.titulo, resultado.estado, salida.value.trim());
  }
  // Puede haber arrancado una parte de los servicios.
  await cargar();
}

// --- Comprobar y actualizar imágenes ----------------------------------------------------

async function comprobar() {
  if (estado.ocupado) return;
  anunciar("Comprobando si hay versiones nuevas de las imágenes…");
  estado.ocupado = true;
  actualizarDisponibilidad();
  let datos;
  try {
    datos = await comoRoot(() => obtener(`/api/contenedores/comprobar?${consulta({ motor: estado.motor })}`));
  } catch (e) {
    estado.ocupado = false;
    actualizarDisponibilidad();
    await mostrarError(e, "Comprobar actualizaciones");
    return;
  }
  estado.ocupado = false;
  if (datos === null) {
    actualizarDisponibilidad();
    return;
  }
  estado.actualizaciones = datos.estados;
  dibujar();
  anunciar(datos.resumen);
}

async function actualizarImagen() {
  const fila = elegidoFila();
  if (!fila || estado.ocupado) return;
  anunciar(`Consultando el contenedor «${fila.nombre}» y su imagen…`);
  let info;
  try {
    info = await comoRoot(() => obtener(`/api/contenedores/actualizacion?${consulta({ motor: estado.motor, id: fila.id })}`));
  } catch (e) {
    await mostrarError(e, "Actualizar imagen");
    return;
  }
  if (info === null) return;
  estado.actualizaciones[fila.id] = info.estado;
  dibujar();

  const eleccion = await pedirActualizacion(info);
  if (!eleccion) {
    anunciar(`No se actualizó «${fila.nombre}».`);
    return;
  }
  await lanzarActualizacion({ motor: estado.motor, id: fila.id, ...eleccion });
}

// El diálogo de actualizar: lo que se sabe del contenedor que muestra.
let infoActualizacion = null;

// Reconstruir pide el Dockerfile; la versión no cambia, la pone la etiqueta.
function reflejarConstruir() {
  const info = infoActualizacion;
  if (!info) return;
  const construir = info.puede_construir ? $("dac-construir").checked : info.construir;
  $("dac-bloque-dockerfile").hidden = !(construir && info.puede_construir);
  $("dac-bloque-version").hidden = construir || !info.cambiar_version;
  $("dac-motivo").hidden = !info.motivo_version || (info.puede_construir && !construir);
}

// Rellena el diálogo con lo que se sabe del contenedor. Devuelve lo
// elegido, o null si se canceló. Se vuelve a abrir si falta algo.
async function pedirActualizacion(info) {
  $("dac-titulo").textContent = `Actualizar la imagen de «${info.nombre}»`;
  $("dac-error").textContent = "";
  $("dac-descripcion").textContent = info.descripcion;
  $("dac-estado").textContent = `${info.estado.texto}. ${info.estado.detalle}`;

  $("dac-bloque-version").hidden = !info.cambiar_version;
  $("dac-version").value = info.etiqueta;
  $("dac-versiones").replaceChildren(...info.versiones.map((v) => new Option(v)));
  $("dac-nota-version").textContent = info.origen === "compose"
    ? `Si cambia la versión, se edita la línea image: de ${info.archivo} (antes se guarda una copia .bak).`
    : "Deje la misma versión para traer lo último publicado con esa etiqueta.";
  $("dac-motivo").textContent = info.motivo_version;
  $("dac-opcion-construir").hidden = !info.puede_construir;
  $("dac-construir").checked = info.construir;
  infoActualizacion = info;
  reflejarConstruir();
  // Cada contenedor recuerda su Dockerfile: el de otro construiría otra imagen.
  const guardado = estado.dockerfiles[info.nombre] || {};
  $("dac-dockerfile").value = guardado.dockerfile || "";
  $("dac-contexto").value = guardado.contexto || "";
  $("dac-forzar").checked = false;
  $("dac-parada").textContent = info.origen === "compose"
    ? "Docker Compose recreará el servicio: estará parado unos segundos. Los volúmenes se conservan."
    : info.en_marcha
      ? "El contenedor se detiene y se crea otro igual con la imagen nueva: estará parado unos segundos. Los volúmenes se conservan y, si el nuevo no arranca, se vuelve al anterior."
      : "El contenedor está detenido: se crea otro igual con la imagen nueva, también detenido.";
  $("dac-avisos").replaceChildren(...info.avisos.map((a) => {
    const item = document.createElement("li");
    item.textContent = a;
    return item;
  }));
  $("dac-bloque-avisos").hidden = !info.avisos.length;

  const visible = (id) => !$(id).closest("[hidden]");
  const primero = ["dac-dockerfile", "dac-version", "dac-construir", "dac-forzar"].find(visible);
  for (;;) {
    const respuesta = await dialogos.abrir($("dialogo-actualizar-ct"), () => $(primero).focus());
    if (respuesta !== "si") return null;
    const construir = info.puede_construir ? $("dac-construir").checked : null;
    const conVersion = visible("dac-version");
    const conDockerfile = visible("dac-dockerfile");
    const eleccion = {
      version: conVersion ? $("dac-version").value.trim() : "",
      dockerfile: conDockerfile ? $("dac-dockerfile").value.trim() : "",
      contexto: conDockerfile ? $("dac-contexto").value.trim() : "",
      forzar: $("dac-forzar").checked,
      construir,
    };
    if (conDockerfile && !eleccion.dockerfile) {
      $("dac-error").textContent = "Elija el Dockerfile con el que se construye la imagen.";
      continue;
    }
    if (conDockerfile) {
      estado.dockerfiles[info.nombre] = { dockerfile: eleccion.dockerfile, contexto: eleccion.contexto };
    }
    if (conVersion && !eleccion.version) {
      $("dac-error").textContent = "Escriba la versión, o deje la actual.";
      continue;
    }
    return eleccion;
  }
}

async function examinarDockerfile() {
  const actual = $("dac-dockerfile").value.trim();
  const ruta = await elegirArchivo({ titulo: "Elegir el Dockerfile",
                                     ruta: actual ? carpetaDe(actual) : "." });
  if (ruta) $("dac-dockerfile").value = ruta;
  $("dac-dockerfile").focus();
}

async function lanzarActualizacion(peticion) {
  let datos;
  try {
    datos = await comoRoot(() => enviar("/api/contenedores/actualizar", peticion));
  } catch (e) {
    await mostrarError(e, "Actualizar imagen");
    return;
  }
  if (datos === null) return;
  await seguirTarea(datos.tarea);
}

async function ofrecerBorrarImagen(imagen) {
  if (!(await dialogos.confirmar(
    `¿Eliminar la imagen anterior, ${imagen.texto}?\n\n`
    + "El contenedor ya no la usa. Si la usa otro contenedor, Docker no la borrará.",
    "Imagen anterior"))) return;
  try {
    const datos = await comoRoot(() => enviar("/api/contenedores/imagen/eliminar",
                                              { motor: estado.motor, imagen: imagen.id }));
    if (datos) anunciar(datos.mensaje);
  } catch (e) {
    await mostrarError(e, "Eliminar la imagen anterior");
  }
}

// --- Añadir: el asistente de Compose ----------------------------------------------------

async function anadir() {
  if (estado.ocupado) return;
  let borrador = null;
  if (estado.borrador) {
    borrador = await dialogos.confirmar(
      "Hay un proyecto Compose sin guardar de la vez anterior.\n\n¿Desea seguir con él? "
      + "Si elige No, se empieza uno nuevo y el anterior se descarta.",
      "Nuevo proyecto Compose") ? estado.borrador : null;
  }

  anunciar("Consultando las imágenes, redes y volúmenes del servidor…");
  let datos;
  try {
    datos = await comoRoot(() => obtener(`/api/contenedores/compose/asistente?${consulta({ motor: estado.motor })}`));
  } catch (e) {
    await mostrarError(e, "Añadir contenedor");
    return;
  }
  if (datos === null) return;
  anunciar(datos.aviso || "");

  const proyecto = await compose.abrirAsistente({
    esquema: datos.esquema, servidor: datos.servidor, crudo: borrador,
    alCancelar: (lo) => { estado.borrador = lo; },
  });
  if (!proyecto) {
    anunciar("No se guardó el archivo Compose. Lo rellenado se puede retomar con Añadir.");
    return;
  }
  estado.borrador = proyecto;
  await guardarProyecto(proyecto);
}

async function guardarProyecto(proyecto) {
  const crudo = compose.crudoDe(proyecto);
  let ruta = await guardarComo({ titulo: "Guardar el archivo Compose en el servidor",
                                 ruta: ".", nombre: "compose.yaml" });
  if (!ruta) {
    anunciar("No se guardó el archivo Compose. Lo rellenado se puede retomar con Añadir.");
    return;
  }

  // El selector no crea carpetas; se ofrece una para el proyecto.
  try {
    const { dentro } = await obtener(`/api/contenedores/compose/destino?${consulta({ ruta, proyecto: crudo.name })}`);
    if (dentro && await dialogos.confirmar(
      `¿Guardarlo dentro de una carpeta nueva «${crudo.name.trim()}»?\n\nSí: ${dentro}\nNo: ${ruta}`,
      "Carpeta del proyecto")) {
      ruta = dentro;
    }

    anunciar(`Guardando ${ruta}…`);
    let guardado = await comoRoot(() => enviar("/api/contenedores/compose/guardar",
                                               { motor: estado.motor, ruta, crudo }));
    if (guardado === null) return;
    if (guardado.ya_existe) {
      if (!(await dialogos.confirmar(`Ya existe ${ruta}.\n\n¿Reemplazarlo?`, "Guardar archivo Compose"))) {
        anunciar("No se guardó el archivo Compose. Lo rellenado se puede retomar con Añadir.");
        return;
      }
      guardado = await comoRoot(() => enviar("/api/contenedores/compose/guardar",
                                             { motor: estado.motor, ruta, crudo, sobrescribir: true }));
      if (guardado === null) return;
    }
    estado.borrador = null;
    estado.ultimoCompose = ruta;

    anunciar("Validando el archivo con Docker Compose…");
    const validacion = await comoRoot(() => enviar("/api/contenedores/compose/validar",
                                                   { motor: estado.motor, ruta }));
    if (validacion === null) return;
    anunciar(validacion.mensaje);
    if (validacion.valido) {
      if (await dialogos.confirmar("El archivo está guardado y es válido.\n\n¿Arrancar el proyecto ahora?",
                                   "Arrancar proyecto")) {
        await arrancar(ruta, false);
      }
    } else if (!validacion.sin_compose) {
      await dialogos.avisar(validacion.mensaje, "Validación del archivo Compose");
    }
  } catch (e) {
    await mostrarError(e, "Guardar archivo Compose");
  }
}

// --- Arranque ------------------------------------------------------------------------------

const ACCIONES = {
  anadir,
  eliminar: () => operar("eliminar"),
  detener: () => operar("detener"),
  reiniciar: () => operar("reiniciar"),
  arrancar: elegirYArrancar,
  entrar,
  "actualizar-imagen": actualizarImagen,
  comprobar,
  actualizar: () => cargar(),
};

export function iniciar() {
  for (const [clave, accion] of Object.entries(ACCIONES)) {
    boton(clave).addEventListener("click", accion);
  }
  $("dac-examinar").addEventListener("click", examinarDockerfile);
  $("dac-construir").addEventListener("change", reflejarConstruir);
  $("motor").addEventListener("change", () => {
    if (estado.ocupado) {
      // No se cambia de motor con una operación del anterior en marcha.
      $("motor").value = estado.motor;
      return;
    }
    estado.motor = $("motor").value;
    estado.elegido = null;
    estado.actualizaciones = {};
    cargar();
  });
  actualizarDisponibilidad();
}

export function olvidar() {
  salir();
  estado.motores = [];
  estado.contenedores = [];
  estado.elegido = null;
  estado.borrador = null;
  estado.actualizaciones = {};
  estado.dockerfiles = {};
  $("cuerpo-contenedores").replaceChildren();
  $("ct-panel-tarea").hidden = true;
}
