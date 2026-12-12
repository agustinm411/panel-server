// Arranque de la página y navegación entre pantallas.
//
// Cada pantalla es una sección de index.html; la dirección (#/archivos,
// #/editor...) dice cuál se ve, así que los botones Atrás y Adelante del
// navegador funcionan como se espera.

import { alPerderSesion, enviar, obtener, pedir, sesion } from "./api.js";
import * as archivos from "./archivos.js";
import * as basesDatos from "./bases_datos.js";
import * as compresion from "./compresion.js";
import * as contenedores from "./contenedores.js";
import * as correo from "./correo.js";
import * as dialogos from "./dialogos.js";
import * as editor from "./editor.js";
import { mostrarError } from "./errores.js";
import { $, actualizarCabecera, anunciar, mostrarVista, vista } from "./interfaz.js";
import { elevar } from "./privilegios.js";
import * as programas from "./programas.js";
import * as selector from "./selector.js";
import * as infoServidor from "./servidor.js";
import * as discos from "./discos.js";
import * as usuarios from "./usuarios.js";

let perfiles = [];

// Pantallas que pueden tener cambios sin guardar: antes de dejarlas se les
// pregunta si se puede.
const GUARDIAS = {
  editor: () => editor.puedeSalir(),
  "bd-privilegios": () => basesDatos.puedeSalir(),
};
let hashActual = "";

// --- Navegación ----------------------------------------------------------------

function leerHash() {
  const [nombre, busqueda = ""] = location.hash.replace(/^#\/?/, "").split("?");
  return { nombre: nombre || "panel", parametros: new URLSearchParams(busqueda) };
}

async function navegar() {
  // Con el botón Atrás se puede cambiar de pantalla aunque haya un diálogo
  // abierto: se cierra como si se hubiera cancelado.
  for (const dialogo of document.querySelectorAll("dialog[open]")) dialogo.close();

  // Salir con cambios sin guardar (el editor, los privilegios de una base):
  // se pregunta, y si no se quiere salir se vuelve a la dirección anterior
  // sin recargar nada.
  const guardia = GUARDIAS[vista()];
  if (guardia && location.hash !== hashActual) {
    if (!(await guardia())) {
      history.replaceState(null, "", hashActual);
      return;
    }
    if (vista() === "editor") editor.cerrado();
  }
  hashActual = location.hash;
  const { nombre, parametros } = leerHash();
  // Al salir de programas se deja de seguir la operación (sigue en el
  // servidor y se retoma al volver).
  if (vista() === "programas" && nombre !== "programas") programas.salir();
  if (vista() === "contenedores" && nombre !== "contenedores") contenedores.salir();
  if (vista() === "compresion" && nombre !== "compresion") compresion.salir();
  if (vista() === "correo" && nombre !== "correo") correo.salir();
  if (vista() === "bd" && nombre !== "bd") basesDatos.salir();
  if (vista() === "servidor-discos" && nombre !== "servidor/discos") discos.salir();

  if (!sesion.usuario) {
    mostrarEntrar();
    return;
  }
  const conectado = Boolean(sesion.conexion);

  if (nombre === "conectar" || !conectado) {
    await mostrarConectar();
    return;
  }
  switch (nombre) {
    case "archivos":
      mostrarVista("archivos");
      await archivos.mostrar();
      break;
    case "usuarios":
      mostrarVista("usuarios");
      await usuarios.mostrar();
      break;
    case "programas":
      mostrarVista("programas");
      await programas.mostrar();
      break;
    case "bd":
    case "bd/tablas":
    case "bd/estructura":
    case "bd/filas":
    case "bd/privilegios":
      await basesDatos.mostrar(nombre, parametros);
      break;
    case "correo":
      mostrarVista("correo");
      await correo.mostrar();
      break;
    case "compresion":
      mostrarVista("compresion");
      await compresion.mostrar();
      break;
    case "contenedores":
      if (sesion.conexion.contenedor) {
        // Docker se maneja desde el servidor, no desde dentro de un contenedor.
        ir("#/panel");
        return;
      }
      mostrarVista("contenedores");
      await contenedores.mostrar();
      break;
    case "servidor":
      mostrarVista("servidor");
      break;
    case "servidor/info":
      mostrarVista("servidor-info");
      await infoServidor.mostrar();
      break;
    case "servidor/discos":
      mostrarVista("servidor-discos");
      await discos.mostrar();
      break;
    case "editor": {
      let ruta = parametros.get("ruta");
      if (!ruta) {
        try { ruta = sessionStorage.getItem("ruta-editor"); } catch { ruta = null; }
      }
      await editor.mostrar(ruta);
      break;
    }
    default:
      mostrarPanel();
  }
}

function ir(hash) {
  if (location.hash === hash) navegar();
  else location.hash = hash;
}

// --- Estado de la sesión -------------------------------------------------------

async function cargarEstado() {
  const datos = await obtener("/api/estado");
  sesion.usuario = datos.usuario;
  sesion.csrf = datos.csrf;
  sesion.local = datos.local;
  sesion.conexion = datos.conexion;
  actualizarCabecera();
}

function olvidarSesion() {
  sesion.usuario = null;
  sesion.csrf = "";
  sesion.conexion = null;
  olvidarConexion();
  editor.cerrado();
  actualizarCabecera();
}

// Lo que cada pantalla guardó de la conexión anterior no vale para otra.
function olvidarConexion() {
  archivos.olvidar();
  usuarios.olvidar();
  programas.olvidar();
  contenedores.olvidar();
  basesDatos.olvidar();
  compresion.olvidar();
  correo.olvidar();
  infoServidor.olvidar();
  discos.olvidar();
}

// --- Entrar --------------------------------------------------------------------

function mostrarEntrar(mensaje = "") {
  mostrarVista("entrar");
  $("error-entrar").textContent = mensaje;
  $("entrar-clave").value = "";
  $("entrar-usuario").focus();
}

async function alEntrar(evento) {
  evento.preventDefault();
  const usuario = $("entrar-usuario").value.trim();
  const clave = $("entrar-clave").value;
  const error = $("error-entrar");
  error.textContent = "";
  if (!usuario || !clave) {
    error.textContent = "Escriba el usuario y la contraseña.";
    (usuario ? $("entrar-clave") : $("entrar-usuario")).focus();
    return;
  }
  try {
    await pedir("POST", "/api/entrar", { usuario, clave });
    await cargarEstado();
  } catch (e) {
    error.textContent = e.message;
    $("entrar-clave").value = "";
    $("entrar-clave").focus();
    return;
  }
  $("entrar-clave").value = "";
  anunciar(`Bienvenido, ${sesion.usuario}.`);
  hashActual = "";
  ir(sesion.conexion ? "#/panel" : "#/conectar");
}

async function alSalir() {
  const guardia = GUARDIAS[vista()];
  if (guardia && !(await guardia())) return;
  try {
    await enviar("/api/salir");
  } catch { /* si ya había vencido, el resultado es el mismo */ }
  olvidarSesion();
  history.replaceState(null, "", "#/panel");
  hashActual = location.hash;
  mostrarEntrar();
  anunciar("Sesión cerrada.");
}

// --- Conectar ------------------------------------------------------------------

function metodo() {
  return document.querySelector('input[name="autenticacion"]:checked').value;
}

function perfilElegido() {
  const nombre = $("perfil").value;
  return perfiles.find((p) => p.nombre === nombre) || null;
}

function actualizarMetodo() {
  const conLlave = metodo() === "key";
  const perfil = perfilElegido();
  $("bloque-clave").hidden = conLlave;
  $("bloque-llave").hidden = !conLlave;
  $("bloque-ruta-llave").hidden = !sesion.local;
  $("nota-clave-guardada").hidden = !(perfil && perfil.con_clave && !conLlave);
}

async function mostrarConectar() {
  mostrarVista("conectar");
  $("error-conectar").textContent = "";
  $("bloque-perfiles").hidden = !sesion.local;
  $("bloque-recordar").hidden = !sesion.local;
  $("nota-remoto").hidden = sesion.local;
  if (sesion.local) await cargarPerfiles();
  actualizarMetodo();
}

async function cargarPerfiles(elegir = "") {
  try {
    const datos = await obtener("/api/perfiles");
    perfiles = datos.perfiles;
  } catch (e) {
    perfiles = [];
    if (e.codigo === "sin_sesion") return;
  }
  const lista = $("perfil");
  const ninguna = new Option("(ninguna)", "");
  lista.replaceChildren(ninguna, ...perfiles.map((p) => new Option(p.nombre, p.nombre)));
  lista.value = perfiles.some((p) => p.nombre === elegir) ? elegir : "";
  $("boton-eliminar-perfil").disabled = !perfiles.length;
  $("aviso-perfil").textContent = "";
}

function alElegirPerfil() {
  const perfil = perfilElegido();
  $("aviso-perfil").textContent = "";
  if (!perfil) {
    actualizarMetodo();
    return;
  }
  $("servidor").value = perfil.servidor;
  $("puerto").value = perfil.puerto;
  $("usuario-ssh").value = perfil.usuario;
  document.querySelector(
    `input[name="autenticacion"][value="${perfil.autenticacion === "key" ? "key" : "password"}"]`,
  ).checked = true;
  $("password").value = "";
  $("ruta-llave").value = perfil.llave || "";
  $("recordar").checked = true;
  if (perfil.ilegible) {
    $("aviso-perfil").textContent = "No se pudo descifrar la contraseña guardada: viene "
      + "de otra cuenta de Windows o de otro equipo. Escríbala de nuevo.";
  }
  actualizarMetodo();
}

async function alEliminarPerfil() {
  const perfil = perfilElegido();
  if (!perfil) {
    $("aviso-perfil").textContent = "Elija unas credenciales guardadas para eliminarlas";
    $("perfil").focus();
    return;
  }
  if (!(await dialogos.confirmar(
    `¿Confirma la supresión de las credenciales '${perfil.nombre}'?`,
    "Eliminar credenciales"))) return;
  try {
    await pedir("DELETE", `/api/perfiles/${encodeURIComponent(perfil.nombre)}`);
  } catch (e) {
    await mostrarError(e);
    return;
  }
  await cargarPerfiles();
  $("perfil").focus();
  anunciar(`Credenciales '${perfil.nombre}' eliminadas`);
}

async function alConectar(evento) {
  evento.preventDefault();
  const error = $("error-conectar");
  error.textContent = "";
  const servidor = $("servidor").value.trim();
  const usuario = $("usuario-ssh").value.trim();
  if (!servidor || !usuario) {
    error.textContent = "Servidor y usuario son obligatorios";
    (servidor ? $("usuario-ssh") : $("servidor")).focus();
    return;
  }

  const formulario = new FormData($("form-conectar"));
  if (!$("perfil").value) formulario.delete("perfil");
  const boton = evento.submitter || $("form-conectar").querySelector("[type=submit]");
  boton.disabled = true;
  anunciar("Conectando…");
  let datos;
  try {
    datos = await enviar("/api/conectar", formulario);
  } catch (e) {
    anunciar("");
    error.textContent = e.message;
    error.focus?.();
    boton.disabled = false;
    return;
  }
  boton.disabled = false;
  $("password").value = "";
  $("frase").value = "";
  $("llave").value = "";
  olvidarConexion();
  await cargarEstado();
  hashActual = "";
  ir("#/panel");
  anunciar(`Conectado a ${datos.descripcion}.`);
  if (datos.aviso) await dialogos.avisar(datos.aviso, "Credenciales");
}

async function alDesconectar() {
  const guardia = GUARDIAS[vista()];
  if (guardia && !(await guardia())) return;
  editor.cerrado();
  try {
    await enviar("/api/desconectar");
  } catch (e) {
    if (e.codigo === "sin_sesion") return;
  }
  sesion.conexion = null;
  olvidarConexion();
  actualizarCabecera();
  hashActual = "";
  ir("#/conectar");
  anunciar("Desconectado correctamente");
}

// --- Panel ---------------------------------------------------------------------

function mostrarPanel() {
  mostrarVista("panel");
  const c = sesion.conexion;
  let texto = `Conectado a ${c.descripcion}.`;
  if (c.contenedor) texto += ` Las acciones se ejecutan dentro del contenedor ${c.contenedor}.`;
  if (c.contenedor_perdido) {
    texto = `El contenedor ${c.contenedor} ya no está en marcha. Pulse «Salir del contenedor» `
      + "para volver a trabajar en el servidor.";
  }
  if (!c.activa) texto = c.mensaje;
  $("panel-destino").textContent = texto;
  const dentro = Boolean(c.contenedor);
  $("boton-salir-contenedor").hidden = !dentro;
  $("boton-contenedores").disabled = dentro;
  // Dentro ya se es root cuando hace falta; y sin conexión no hay nada que
  // elevar.
  $("boton-elevar").disabled = !c.activa || c.root || dentro;
}

// Se entró a un contenedor o se salió de él: lo que cada pantalla sabía del
// lugar anterior ya no vale.
async function destinoCambiado(mensaje, enfocar) {
  try {
    await cargarEstado();
  } catch (e) {
    await mostrarError(e);
    return;
  }
  olvidarConexion();
  hashActual = "";
  history.replaceState(null, "", "#/panel");
  await navegar();
  anunciar(mensaje);
  $(enfocar).focus();
}

async function alSalirContenedor() {
  let datos;
  try {
    datos = await enviar("/api/contenedores/salir");
  } catch (e) {
    await mostrarError(e, "Salir del contenedor");
    return;
  }
  await destinoCambiado(datos.mensaje, "boton-contenedores");
}

async function alElevar() {
  try {
    if (await elevar()) {
      await dialogos.avisar("Privilegios de root obtenidos correctamente",
                            "Elevación de privilegios");
    }
  } catch (e) {
    await mostrarError(e);
  }
  mostrarPanel();
  $("boton-elevar").focus();
}

// --- Arranque --------------------------------------------------------------------

function iniciar() {
  $("form-entrar").addEventListener("submit", alEntrar);
  $("form-conectar").addEventListener("submit", alConectar);
  $("perfil").addEventListener("change", alElegirPerfil);
  $("boton-eliminar-perfil").addEventListener("click", alEliminarPerfil);
  for (const radio of document.querySelectorAll('input[name="autenticacion"]')) {
    radio.addEventListener("change", actualizarMetodo);
  }
  $("boton-salir").addEventListener("click", alSalir);
  $("boton-desconectar").addEventListener("click", alDesconectar);
  $("boton-elevar").addEventListener("click", alElevar);
  for (const b of document.querySelectorAll("[data-ir]")) {
    b.addEventListener("click", () => ir(`#/${b.dataset.ir}`));
  }
  archivos.iniciar();
  editor.iniciar();
  selector.iniciar();
  contenedores.iniciar();
  basesDatos.iniciar();
  compresion.iniciar();
  correo.iniciar();
  $("boton-salir-contenedor").addEventListener("click", alSalirContenedor);
  document.addEventListener("destino-cambiado",
                            (e) => destinoCambiado(e.detail.mensaje, "boton-salir-contenedor"));
  usuarios.iniciar();
  programas.iniciar();
  infoServidor.iniciar();
  discos.iniciar();

  alPerderSesion(() => {
    if (!sesion.usuario) return;
    olvidarSesion();
    mostrarEntrar("La sesión venció o se cerró. Vuelva a entrar.");
  });
  window.addEventListener("hashchange", navegar);
}

async function arrancar() {
  iniciar();
  try {
    await cargarEstado();
  } catch {
    // Sin sesión: pantalla de entrada.
  }
  hashActual = location.hash;
  await navegar();
}

arrancar();
