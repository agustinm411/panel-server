// Servidor: administración de discos.
//
// La tabla elige una fila con un botón de opción nativo, como en usuarios.
// Qué se puede hacer con cada fila (y por qué no) lo dice el servidor
// (logica/discos.py): la página activa los botones según eso y muestra el
// motivo debajo. Los comandos los arma siempre el servidor; la página solo
// manda el dispositivo y las opciones elegidas.

import { enviar, obtener } from "./api.js";
import * as dialogos from "./dialogos.js";
import { mostrarError } from "./errores.js";
import { $, anexarSalida, anunciar } from "./interfaz.js";
import { comoRoot } from "./privilegios.js";
import { seguirEnPantalla, ultima } from "./seguimiento.js";
import { elegirCarpeta } from "./selector.js";

const boton = (accion) => document.querySelector(`[data-disco="${accion}"]`);

const GRUPO = "discos";

const NOMBRES_ACCION = {
  ampliar: "ampliar", montar: "montar", desmontar: "desmontar", formatear: "formatear",
};

// Largo máximo de la etiqueta en cada sistema (el servidor lo vuelve a
// comprobar: esto es solo para avisar antes).
const LARGO_ETIQUETA = { ext4: 16, xfs: 12, btrfs: 255, vfat: 11 };

const TIPOS = {
  disk: "Disco", part: "Partición", lvm: "Volumen LVM", crypt: "Cifrado",
  raid1: "RAID 1", raid0: "RAID 0", raid5: "RAID 5", raid10: "RAID 10",
};

const estado = {
  filas: [],
  elegido: null,
  enContenedor: false,
  ocupado: false,
  seguimiento: null,
};

// Cada carga lleva un número: la respuesta de una vieja se descarta.
let pedido = 0;
// Cambia al salir de la pantalla: lo que llegue después ya no se muestra.
let visita = 0;
// Ampliaciones y formateos cuyo resultado ya se le mostró al usuario.
const vistas = new Set();

export function iniciar() {
  boton("actualizar").addEventListener("click", () => cargar());
  boton("reconocer").addEventListener("click", reconocer);
  boton("ampliar").addEventListener("click", ampliar);
  boton("montar").addEventListener("click", montar);
  boton("desmontar").addEventListener("click", desmontar);
  boton("formatear").addEventListener("click", formatear);
  $("dmo-examinar").addEventListener("click", examinar);
  $("dfo-fs").addEventListener("change", notaEtiqueta);
  $("dfo-confirmar").addEventListener("input", habilitarFormatear);
}

export async function mostrar() {
  visita++;
  const mia = visita;
  if (!(await cargar())) return;
  if (estado.enContenedor) return;
  try {
    const tarea = await ultima(GRUPO);
    if (mia !== visita || !tarea) return;
    if (tarea.estado === "corriendo") {
      await seguirTarea(tarea);
    } else if (!vistas.has(tarea.id) && tarea.resultado) {
      // Terminó mientras se estaba en otra pantalla: se cuenta cómo fue.
      vistas.add(tarea.id);
      await dialogos.mostrarTexto(
        tarea.titulo,
        `Terminó mientras estaba en otra pantalla. ${tarea.resultado.encabezado}`,
        tarea.lineas.join("\n"));
    }
  } catch (e) {
    await mostrarError(e);
  }
}

// Al salir se deja de seguir la ampliación o el formateo: sigue en el
// servidor.
export function salir() {
  visita++;
  if (estado.seguimiento) estado.seguimiento.detener();
  estado.seguimiento = null;
  estado.ocupado = false;
}

// Lo mostrado es de la conexión anterior: no vale para otra.
export function olvidar() {
  salir();
  pedido++;
  estado.filas = [];
  estado.elegido = null;
  estado.enContenedor = false;
  $("cuerpo-discos").replaceChildren();
  $("dsc-aviso").hidden = true;
  $("dsc-panel").hidden = true;
  $("dsc-salida").value = "";
  $("dsc-detalle").textContent = "";
}

// --- Lista ---------------------------------------------------------------------

async function cargar() {
  const numero = ++pedido;
  $("cuerpo-discos").setAttribute("aria-busy", "true");
  anunciar("Leyendo los discos…");
  let datos;
  try {
    datos = await obtener("/api/servidor/discos");
  } catch (e) {
    if (numero === pedido) {
      $("cuerpo-discos").removeAttribute("aria-busy");
      await mostrarError(e, "No se pudo leer la lista de discos");
    }
    return false;
  }
  if (numero !== pedido) return false;
  $("cuerpo-discos").removeAttribute("aria-busy");
  const aviso = $("dsc-aviso");
  aviso.textContent = datos.aviso || "";
  aviso.hidden = !datos.aviso;
  estado.enContenedor = Boolean(datos.aviso);
  dibujar(datos.filas);
  anunciar(estado.enContenedor ? datos.aviso
                               : `${datos.filas.length} discos y particiones.`);
  return true;
}

function dibujar(filas) {
  estado.filas = filas;
  if (!filas.some((f) => f.id === estado.elegido)) estado.elegido = null;

  const cuerpo = $("cuerpo-discos");
  cuerpo.replaceChildren(...filas.map((fila, indice) => {
    const tr = document.createElement("tr");
    const id = `elegir-disco-${indice}`;

    const celdaMarca = document.createElement("td");
    const radio = document.createElement("input");
    radio.type = "radio";
    radio.name = "elegir-disco";
    radio.id = id;
    radio.value = fila.id;
    radio.checked = fila.id === estado.elegido;
    radio.setAttribute("aria-label", `Elegir ${fila.ruta}`);
    radio.addEventListener("change", () => {
      estado.elegido = fila.id;
      actualizarDisponibilidad(true);
    });
    celdaMarca.appendChild(radio);
    tr.appendChild(celdaMarca);

    // El dispositivo es la etiqueta del botón de opción. Una partición dice
    // de qué disco es: la sangría sola no la oye el lector de pantalla.
    const nombre = document.createElement("th");
    nombre.scope = "row";
    if (fila.nivel) nombre.className = `nivel-${Math.min(fila.nivel, 3)}`;
    const etiqueta = document.createElement("label");
    etiqueta.htmlFor = id;
    etiqueta.textContent = fila.ruta;
    nombre.appendChild(etiqueta);
    if (fila.padre) {
      const de = document.createElement("span");
      de.className = "solo-lector";
      de.textContent = `, de /dev/${fila.padre}`;
      nombre.appendChild(de);
    }
    tr.appendChild(nombre);

    const sinDato = "—";
    const columnas = [
      TIPOS[fila.tipo] || fila.tipo,
      fila.tamano_texto,
      fila.fs || sinDato,
      fila.punto ? fila.punto + (fila.en_fstab ? " (al arrancar)" : "") : sinDato,
      fila.uso || sinDato,
      fila.libre_texto || sinDato,
      fila.etiqueta || sinDato,
    ];
    for (const valor of columnas) {
      const celda = document.createElement("td");
      celda.textContent = valor;
      tr.appendChild(celda);
    }
    return tr;
  }));
  actualizarDisponibilidad(false);
}

function elegida() {
  return estado.filas.find((f) => f.id === estado.elegido) || null;
}

// Activa los botones según la fila elegida y explica debajo por qué no se
// puede lo que no se puede. `contar` lo anuncia (al cambiar de fila).
function actualizarDisponibilidad(contar) {
  const fila = elegida();
  const libre = !estado.ocupado && !estado.enContenedor;
  boton("actualizar").disabled = estado.ocupado;
  boton("reconocer").disabled = !libre;
  for (const accion of Object.keys(NOMBRES_ACCION)) {
    boton(accion).disabled = !(libre && fila && !fila.acciones[accion]);
  }

  let detalle = "";
  if (estado.enContenedor) {
    detalle = "";
  } else if (!fila) {
    detalle = "Elija un disco o una partición de la tabla.";
  } else {
    const motivos = Object.entries(NOMBRES_ACCION)
      .filter(([accion]) => fila.acciones[accion])
      .map(([accion, verbo]) => `No se puede ${verbo}: ${fila.acciones[accion]}`);
    detalle = motivos.length ? `${fila.ruta}. ${motivos.join(" ")}`
                             : `${fila.ruta}.`;
  }
  $("dsc-detalle").textContent = detalle;
  if (contar && detalle) anunciar(detalle);
}

// --- Salida ----------------------------------------------------------------------

function mostrarSalida(titulo, texto, resumen) {
  $("dsc-panel").hidden = false;
  $("dsc-t-tarea").textContent = titulo;
  $("dsc-estado").textContent = resumen;
  $("dsc-salida").value = texto || "";
}

function ocupar(si) {
  estado.ocupado = si;
  actualizarDisponibilidad(false);
}

// Una operación corta: la pide, muestra la salida y vuelve a dibujar la
// tabla con lo que manda el servidor. Si falla, la salida que haya llegado
// también se muestra.
async function operar(titulo, pedir) {
  ocupar(true);
  anunciar(`${titulo}…`);
  let datos;
  try {
    datos = await comoRoot(pedir);
  } catch (e) {
    ocupar(false);
    if (e.datos && e.datos.salida) mostrarSalida(titulo, e.datos.salida, "Falló.");
    await mostrarError(e, titulo);
    return null;
  }
  ocupar(false);
  if (datos === null) return null;          // no quiso elevar
  mostrarSalida(titulo, datos.salida, datos.mensaje);
  dibujar(datos.filas);
  anunciar(datos.mensaje);
  return datos;
}

// Muestra los comandos que se van a ejecutar y pregunta. true si se acepta.
async function confirmarVistaPrevia(vista) {
  const avisos = vista.avisos.length ? `${vista.avisos.join(" ")} ` : "";
  return dialogos.mostrarTexto(
    vista.titulo,
    `${avisos}Se ejecutará lo siguiente como root. ¿Continuar?`,
    vista.comandos.join("\n"),
    { confirmar: true });
}

// --- Reconocer cambios -----------------------------------------------------------

async function reconocer() {
  const datos = await operar("Reconocer cambios",
                             () => enviar("/api/servidor/discos/reconocer"));
  if (datos) await dialogos.avisar(datos.mensaje, "Reconocer cambios");
}

// --- Ampliar -----------------------------------------------------------------------

async function ampliar() {
  const fila = elegida();
  if (!fila) return;
  const cuerpo = { dispositivo: fila.id };
  let vista;
  try {
    vista = await enviar("/api/servidor/discos/ampliar/vista-previa", cuerpo);
  } catch (e) {
    await mostrarError(e, `Ampliar ${fila.ruta}`);
    return;
  }
  if (!(await confirmarVistaPrevia(vista))) return;

  let respuesta;
  try {
    respuesta = await comoRoot(() => enviar("/api/servidor/discos/ampliar", cuerpo));
  } catch (e) {
    if (e.codigo === "ocupado" && e.datos.tarea) {
      await seguirTarea(e.datos.tarea);
      return;
    }
    await mostrarError(e, `Ampliar ${fila.ruta}`);
    return;
  }
  if (respuesta === null) return;
  await seguirTarea(respuesta.tarea);
}

async function seguirTarea(tarea) {
  const mia = visita;
  const salida = $("dsc-salida");
  mostrarSalida(tarea.titulo, "", "En curso…");
  ocupar(true);
  anunciar(`${tarea.titulo}: en curso. La salida del servidor se ve en el panel de la operación.`);

  const final = await seguirEnPantalla(tarea, estado, {
    vigente: () => mia === visita,
    ocupar,
    alLinea: (lineas) => anexarSalida(salida, lineas),
  });
  if (!final) return;
  vistas.add(final.id);

  if (final.estado !== "terminada") {
    $("dsc-estado").textContent = `${final.titulo}: falló.`;
    anunciar(`${final.titulo}: falló.`);
    await mostrarError({ message: final.error, codigo: final.codigo_error }, final.titulo);
    return;
  }
  const resultado = final.resultado || {};
  $("dsc-estado").textContent = resultado.estado;
  anunciar(resultado.estado);
  await dialogos.mostrarTexto(final.titulo, resultado.encabezado, salida.value.trim());
  // El tamaño cambió (o puede haber quedado a medias): se vuelve a leer.
  if (mia === visita) await cargar();
}

// --- Montar ------------------------------------------------------------------------

async function examinar() {
  const actual = $("dmo-punto").value.trim();
  const ruta = await elegirCarpeta({ titulo: "Carpeta donde montar", ruta: actual || "/mnt" });
  if (ruta) $("dmo-punto").value = ruta;
  $("dmo-punto").focus();
}

async function montar() {
  const fila = elegida();
  if (!fila) return;
  $("dmo-titulo").textContent = `Montar ${fila.ruta}`;
  $("dmo-texto").textContent = `${fila.ruta}: ${fila.fs}, ${fila.tamano_texto}`
    + (fila.etiqueta ? `, etiqueta «${fila.etiqueta}»` : "") + ".";
  const campo = $("dmo-punto");
  campo.value = `/mnt/${fila.etiqueta && /^[A-Za-z0-9._-]+$/.test(fila.etiqueta) ? fila.etiqueta : fila.nombre}`;
  $("dmo-lectura").checked = false;
  $("dmo-arranque").checked = Boolean(fila.uuid);
  $("dmo-arranque").disabled = !fila.uuid;

  // El diálogo se vuelve a abrir si lo escrito no sirve, con el mensaje.
  for (;;) {
    const respuesta = await dialogos.abrir($("dialogo-montar"), () => { campo.focus(); campo.select(); });
    if (respuesta !== "si") return;
    const cuerpo = {
      dispositivo: fila.id,
      punto: campo.value.trim(),
      solo_lectura: $("dmo-lectura").checked,
      al_arrancar: $("dmo-arranque").checked,
    };
    let vista;
    try {
      vista = await enviar("/api/servidor/discos/montar/vista-previa", cuerpo);
    } catch (e) {
      await mostrarError(e, `Montar ${fila.ruta}`);
      if (e.codigo === "validacion") continue;
      return;
    }
    if (!(await confirmarVistaPrevia(vista))) return;
    await operar(`Montar ${fila.ruta}`,
                 () => enviar("/api/servidor/discos/montar", cuerpo));
    return;
  }
}

// --- Desmontar ---------------------------------------------------------------------

async function desmontar() {
  const fila = elegida();
  if (!fila) return;
  $("dde-titulo").textContent = `Desmontar ${fila.ruta}`;
  $("dde-texto").textContent = `¿Desmontar ${fila.ruta} de ${fila.punto}? `
    + "Los programas que lo estén usando tienen que estar cerrados.";
  $("dde-fstab").checked = false;
  $("dde-opcion-fstab").hidden = !fila.en_fstab;
  const respuesta = await dialogos.abrir($("dialogo-desmontar"),
                                         () => document.querySelector("#form-desmontar button[value=no]").focus());
  if (respuesta !== "si") return;
  await operar(`Desmontar ${fila.ruta}`,
               () => enviar("/api/servidor/discos/desmontar", {
                 dispositivo: fila.id,
                 quitar_fstab: fila.en_fstab && $("dde-fstab").checked,
               }));
}

// --- Formatear ---------------------------------------------------------------------

// El dispositivo que se está por formatear: el campo de confirmación tiene
// que coincidir con su nombre.
let aFormatear = null;

function notaEtiqueta() {
  const fs = $("dfo-fs").value;
  $("dfo-nota-etiqueta").textContent = `Hasta ${LARGO_ETIQUETA[fs]} letras sin acentos, `
    + "números y . _ -" + (fs === "vfat" ? ", en mayúsculas." : ".");
}

function habilitarFormatear() {
  $("dfo-si").disabled = !aFormatear || $("dfo-confirmar").value.trim() !== aFormatear.id;
}

async function formatear() {
  const fila = elegida();
  if (!fila) return;
  aFormatear = fila;
  $("dfo-titulo").textContent = `Formatear ${fila.ruta}`;
  const actual = fila.fs ? `tiene ${fila.fs}` : "no tiene formato";
  $("dfo-texto").textContent = `${fila.ruta}: ${fila.tamano_texto}, ${actual}`
    + (fila.etiqueta ? `, etiqueta «${fila.etiqueta}»` : "") + ".";
  $("dfo-etiqueta-confirmar").textContent = `Para confirmar, escriba ${fila.id}`;
  $("dfo-fs").value = "ext4";
  $("dfo-etiqueta").value = fila.etiqueta && /^[A-Za-z0-9._-]{1,16}$/.test(fila.etiqueta) ? fila.etiqueta : "";
  $("dfo-confirmar").value = "";
  notaEtiqueta();
  habilitarFormatear();

  // Como en montar: si lo elegido no sirve, el diálogo vuelve a abrirse.
  for (;;) {
    const respuesta = await dialogos.abrir($("dialogo-formatear"), () => $("dfo-fs").focus());
    if (respuesta !== "si") break;
    const cuerpo = {
      dispositivo: fila.id,
      fs: $("dfo-fs").value,
      etiqueta: $("dfo-etiqueta").value.trim(),
      confirmacion: $("dfo-confirmar").value.trim(),
      visto: { fs: fila.fs, uuid: fila.uuid, tamano: fila.tamano },
    };
    let vista;
    try {
      vista = await enviar("/api/servidor/discos/formatear/vista-previa", cuerpo);
    } catch (e) {
      await mostrarError(e, `Formatear ${fila.ruta}`);
      if (e.codigo === "validacion") continue;
      break;
    }
    if (!(await confirmarVistaPrevia(vista))) break;

    let respuestaTarea;
    try {
      respuestaTarea = await comoRoot(() => enviar("/api/servidor/discos/formatear", cuerpo));
    } catch (e) {
      if (e.codigo === "ocupado" && e.datos.tarea) {
        aFormatear = null;
        await seguirTarea(e.datos.tarea);
        return;
      }
      await mostrarError(e, `Formatear ${fila.ruta}`);
      break;
    }
    if (respuestaTarea === null) break;
    aFormatear = null;
    await seguirTarea(respuestaTarea.tarea);
    return;
  }
  aFormatear = null;
}
