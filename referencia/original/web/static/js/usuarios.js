// Administración de usuarios y grupos.
//
// Cada tabla elige una fila con un botón de opción nativo (la selección es
// de a una). Los formularios se arman a partir de la
// descripción que manda el servidor (logica/formularios_cuentas.py), y el
// comando lo arma siempre el servidor: la página solo manda los valores.

import { enviar, obtener } from "./api.js";
import * as dialogos from "./dialogos.js";
import { mostrarError } from "./errores.js";
import { $, anunciar } from "./interfaz.js";
import { comoRoot } from "./privilegios.js";

const estado = {
  usuarios: [],
  grupos: [],
  formularios: {},
  elegidoUsuario: null,
  elegidoGrupo: null,
  formulario: null,     // lo que está abierto en el diálogo: {tipo, inicial, aplicar}
};

// --- Listas ------------------------------------------------------------------

export async function mostrar() {
  await cargar();
}

async function cargar() {
  let datos;
  try {
    datos = await obtener("/api/usuarios");
  } catch (e) {
    await mostrarError(e, "No se pudieron obtener los usuarios y grupos");
    return false;
  }
  estado.usuarios = datos.usuarios;
  estado.grupos = datos.grupos;
  estado.formularios = datos.formularios;
  if (!estado.usuarios.some((u) => u.name === estado.elegidoUsuario)) estado.elegidoUsuario = null;
  if (!estado.grupos.some((g) => g.name === estado.elegidoGrupo)) estado.elegidoGrupo = null;

  dibujar($("cuerpo-usuarios"), "usuario", estado.usuarios, estado.elegidoUsuario,
          (u) => [u.uid, u.gid, u.home, u.shell],
          (nombre) => { estado.elegidoUsuario = nombre; });
  dibujar($("cuerpo-grupos"), "grupo", estado.grupos, estado.elegidoGrupo,
          (g) => [g.gid, g.members.join(", ")],
          (nombre) => { estado.elegidoGrupo = nombre; });
  anunciar(`${estado.usuarios.length} usuarios y ${estado.grupos.length} grupos.`);
  return true;
}

function dibujar(cuerpo, clase, registros, elegido, columnas, alElegir) {
  const filas = registros.map((registro, indice) => {
    const fila = document.createElement("tr");
    const id = `elegir-${clase}-${indice}`;

    const celdaMarca = document.createElement("td");
    const radio = document.createElement("input");
    radio.type = "radio";
    radio.name = `elegir-${clase}`;
    radio.id = id;
    radio.value = registro.name;
    radio.checked = registro.name === elegido;
    radio.setAttribute("aria-label", `Elegir ${registro.name}`);
    radio.addEventListener("change", () => alElegir(registro.name));
    celdaMarca.appendChild(radio);
    fila.appendChild(celdaMarca);

    // El nombre es la etiqueta del botón de opción: pulsarlo también elige.
    const nombre = document.createElement("th");
    nombre.scope = "row";
    const etiqueta = document.createElement("label");
    etiqueta.htmlFor = id;
    etiqueta.textContent = registro.name;
    nombre.appendChild(etiqueta);
    fila.appendChild(nombre);

    for (const valor of columnas(registro)) {
      const celda = document.createElement("td");
      celda.textContent = valor;
      fila.appendChild(celda);
    }
    return fila;
  });
  cuerpo.replaceChildren(...filas);
}

// --- Formulario --------------------------------------------------------------

function crear(etiqueta, atributos = {}, texto = "") {
  const elemento = document.createElement(etiqueta);
  Object.assign(elemento, atributos);
  if (texto) elemento.textContent = texto;
  return elemento;
}

// Una lista de opciones (botones de opción o casillas) con un campo para
// filtrarla: un servidor tiene fácilmente cincuenta grupos.
function listaOpciones(titulo, nombre, tipo, opciones, marcadas, { sinEleccion } = {}) {
  const grupo = crear("fieldset");
  grupo.appendChild(crear("legend", {}, titulo));

  const idFiltro = `dcu-filtro-${nombre}`;
  const filtro = crear("div", { className: "filtro-lista" });
  filtro.appendChild(crear("label", { htmlFor: idFiltro }, `Filtrar ${titulo.toLowerCase()}`));
  const campo = crear("input", { id: idFiltro, type: "search", spellcheck: false, autocomplete: "off" });
  filtro.appendChild(campo);
  grupo.appendChild(filtro);

  const lista = crear("div", { className: "lista-opciones" });
  const todas = sinEleccion ? [["", sinEleccion], ...opciones.map((o) => [o, o])]
                            : opciones.map((o) => [o, o]);
  for (const [valor, texto] of todas) {
    const etiqueta = crear("label", { className: "opcion" });
    const control = crear("input", { type: tipo, name: nombre, value: valor });
    control.checked = marcadas.includes(valor);
    etiqueta.append(control, ` ${texto}`);
    lista.appendChild(etiqueta);
  }
  grupo.appendChild(lista);

  // Intro en el filtro no debe aceptar el formulario entero.
  campo.addEventListener("keydown", (e) => {
    if (e.key === "Enter") e.preventDefault();
  });
  campo.addEventListener("input", () => {
    const texto = campo.value.trim().toLowerCase();
    for (const etiqueta of lista.children) {
      const control = etiqueta.querySelector("input");
      // Lo marcado se sigue viendo aunque no coincida.
      etiqueta.hidden = Boolean(texto) && !control.checked
        && !etiqueta.textContent.toLowerCase().includes(texto);
    }
  });
  return grupo;
}

function campoClave(id, texto) {
  const fila = crear("div", { className: "campo-fila" });
  fila.appendChild(crear("label", { htmlFor: id }, texto));
  fila.appendChild(crear("input", { id, type: "password", autocomplete: "new-password" }));
  return fila;
}

function abrirFormulario(tipo, inicial, disponibles, aplicar) {
  const descripcion = estado.formularios[tipo];
  const esUsuario = tipo.startsWith("usuario");
  const modificando = tipo.endsWith("modificar");
  estado.formulario = { tipo, inicial, aplicar };

  $("dcu-titulo").textContent = descripcion.titulo;
  $("dcu-error").textContent = "";

  const campos = $("dcu-campos");
  campos.replaceChildren(...descripcion.campos.map((c) => {
    const fila = crear("div", { className: "campo-fila" });
    const id = `dcu-c-${c.clave}`;
    fila.appendChild(crear("label", { htmlFor: id }, c.etiqueta));
    const campo = crear("input", { id, value: inicial[c.clave] || "", spellcheck: false,
                                   autocomplete: "off", autocapitalize: "none" });
    campo.dataset.clave = c.clave;
    campo.readOnly = c.solo_lectura;
    fila.appendChild(campo);
    return fila;
  }));

  const extra = $("dcu-extra");
  extra.replaceChildren();
  if (esUsuario) {
    const grupos = crear("div", { className: "grupos-cuenta" });
    grupos.appendChild(listaOpciones(
      "Grupo primario", "dcu-primario", "radio", disponibles,
      [inicial.group || ""],
      // En una cuenta que ya existe no se puede quitar el grupo primario; al
      // crearla, no elegir ninguno significa "el que elija el sistema".
      { sinEleccion: modificando ? null : "El que elija el sistema" }));
    grupos.appendChild(listaOpciones(
      "Grupos secundarios", "dcu-secundarios", "checkbox", disponibles,
      (inicial.groups || "").split(",").filter(Boolean)));
    extra.appendChild(grupos);
    extra.appendChild(campoClave("dcu-clave", modificando ? "Contraseña nueva" : "Contraseña"));
    extra.appendChild(campoClave("dcu-repetida", "Repetir contraseña"));
  } else {
    extra.appendChild(listaOpciones(
      "Miembros", "dcu-miembros", "checkbox", disponibles,
      (inicial.members || "").split(",").filter(Boolean)));
  }

  const banderas = $("dcu-lista-banderas");
  banderas.replaceChildren(...descripcion.banderas.map((b) => {
    const etiqueta = crear("label", { className: "opcion" });
    const casilla = crear("input", { type: "checkbox", value: b.bandera });
    casilla.checked = b.inicial;
    casilla.dataset.conflicto = b.conflicto || "";
    etiqueta.append(casilla, ` ${b.etiqueta}  (${b.bandera})`);
    return etiqueta;
  }));
  $("dcu-banderas").hidden = !descripcion.banderas.length;
  aplicarConflictos();
  vistaPrevia();

  const primero = campos.querySelector("input:not([readonly])");
  return dialogos.abrir($("dialogo-cuenta"), () => primero && primero.focus());
}

function casillasBanderas() {
  return [...$("dcu-lista-banderas").querySelectorAll("input")];
}

// La bandera incompatible con una marcada queda desmarcada y
// deshabilitada, como hace logica/formularios_cuentas.py al armar el
// comando.
function aplicarConflictos() {
  const casillas = casillasBanderas();
  const por = Object.fromEntries(casillas.map((c) => [c.value, c]));
  for (const casilla of casillas) {
    const conflicto = por[casilla.dataset.conflicto];
    if (!conflicto) continue;
    if (conflicto.checked) casilla.checked = false;
    casilla.disabled = conflicto.checked;
  }
}

function marcados(nombre) {
  return [...$("form-cuenta").querySelectorAll(`input[name="${nombre}"]:checked`)]
    .map((c) => c.value);
}

function datosFormulario() {
  const { tipo, inicial } = estado.formulario;
  const valores = {};
  for (const campo of $("dcu-campos").querySelectorAll("input")) {
    valores[campo.dataset.clave] = campo.value;
  }
  const clave = $("dcu-clave");
  const repetida = $("dcu-repetida");
  return {
    tipo,
    valores,
    inicial,
    banderas: casillasBanderas().filter((c) => c.checked).map((c) => c.value),
    primario: marcados("dcu-primario")[0] || "",
    secundarios: marcados("dcu-secundarios"),
    miembros: marcados("dcu-miembros"),
    clave: clave ? clave.value : "",
    repetida: repetida ? repetida.value : "",
  };
}

// La vista previa del comando la calcula el servidor, con la misma lógica
// que al aplicar. Se pide un poco después de la última tecla.
let esperaVista = null;
let pedidoVista = 0;

function vistaPrevia() {
  clearTimeout(esperaVista);
  esperaVista = setTimeout(async () => {
    const numero = ++pedidoVista;
    const { clave, repetida, ...sinClaves } = datosFormulario();
    try {
      // Las contraseñas no hacen falta para armar el comando: no viajan.
      const datos = await enviar("/api/usuarios/vista-previa",
                                 { ...sinClaves, clave: "", repetida: "" });
      if (numero === pedidoVista) $("dcu-comando").value = datos.comando;
    } catch {
      /* la vista previa es solo informativa */
    }
  }, 250);
}

async function alEnviarFormulario(evento) {
  if (!evento.submitter || evento.submitter.value !== "si") return;
  evento.preventDefault();
  const boton = evento.submitter;
  boton.disabled = true;
  $("dcu-error").textContent = "";
  try {
    const resultado = await estado.formulario.aplicar(datosFormulario());
    if (resultado === null) return;           // no quiso elevar
    $("dialogo-cuenta").close("hecho");
    await cargar();
    anunciar(resultado.mensaje);
  } catch (e) {
    if (["validacion", "fallo", "error"].includes(e.codigo)) {
      $("dcu-error").textContent = e.message;
    } else {
      await mostrarError(e);
    }
  } finally {
    boton.disabled = false;
  }
}

// --- Acciones ----------------------------------------------------------------

function exigir(elegido, mensaje, titulo) {
  if (!elegido) dialogos.avisar(mensaje, titulo);
  return elegido;
}

async function agregarUsuario() {
  const nombres = estado.grupos.map((g) => g.name);
  await abrirFormulario("usuario_nuevo", {}, nombres,
                        (datos) => comoRoot(() => enviar("/api/usuarios", datos)));
}

async function modificarUsuario() {
  const usuario = exigir(estado.elegidoUsuario, "Seleccione un usuario de la lista",
                         "Modificar usuario");
  if (!usuario) return;
  let datos;
  try {
    datos = await obtener(`/api/usuarios/formulario?usuario=${encodeURIComponent(usuario)}`);
  } catch (e) {
    await mostrarError(e);
    return;
  }
  await abrirFormulario("usuario_modificar", datos.valores, datos.grupos,
                        (d) => comoRoot(() => enviar("/api/usuarios/modificar", d)));
}

async function eliminarUsuario() {
  const usuario = exigir(estado.elegidoUsuario, "Seleccione un usuario de la lista",
                         "Eliminar usuario");
  if (!usuario) return;
  try {
    const aviso = await obtener(`/api/usuarios/aviso-eliminar?usuario=${encodeURIComponent(usuario)}`);
    if (!(await dialogos.confirmar(aviso.mensaje, "Eliminar usuario"))) return;
    const borrarHome = await dialogos.confirmar(
      `¿Desea eliminar también la carpeta personal del usuario?\n\n${aviso.home}`,
      "Eliminar carpeta personal");
    const resultado = await comoRoot(() => enviar("/api/usuarios/eliminar",
                                                  { usuario, borrar_home: borrarHome }));
    if (resultado === null) return;
    await cargar();
    anunciar(resultado.mensaje);
  } catch (e) {
    await mostrarError(e, "No se pudo eliminar el usuario");
  }
}

async function agregarGrupo() {
  const nombres = estado.usuarios.map((u) => u.name);
  await abrirFormulario("grupo_nuevo", {}, nombres,
                        (datos) => comoRoot(() => enviar("/api/grupos", datos)));
}

async function modificarGrupo() {
  const grupo = exigir(estado.elegidoGrupo, "Seleccione un grupo de la lista",
                       "Modificar grupo");
  if (!grupo) return;
  let datos;
  try {
    datos = await obtener(`/api/grupos/formulario?grupo=${encodeURIComponent(grupo)}`);
  } catch (e) {
    await mostrarError(e);
    return;
  }
  await abrirFormulario("grupo_modificar", datos.valores, datos.usuarios,
                        (d) => comoRoot(() => enviar("/api/grupos/modificar", d)));
}

async function eliminarGrupo() {
  const grupo = exigir(estado.elegidoGrupo, "Seleccione un grupo de la lista",
                       "Eliminar grupo");
  if (!grupo) return;
  try {
    const aviso = await obtener(`/api/grupos/aviso-eliminar?grupo=${encodeURIComponent(grupo)}`);
    if (!(await dialogos.confirmar(aviso.mensaje, "Eliminar grupo"))) return;
    const resultado = await comoRoot(() => enviar("/api/grupos/eliminar", { grupo }));
    if (resultado === null) return;
    await cargar();
    anunciar(resultado.mensaje);
  } catch (e) {
    await mostrarError(e, "No se pudo eliminar el grupo");
  }
}

const ACCIONES = {
  "agregar-usuario": agregarUsuario,
  "modificar-usuario": modificarUsuario,
  "eliminar-usuario": eliminarUsuario,
  "agregar-grupo": agregarGrupo,
  "modificar-grupo": modificarGrupo,
  "eliminar-grupo": eliminarGrupo,
};

export function iniciar() {
  for (const boton of document.querySelectorAll("[data-cuenta]")) {
    boton.addEventListener("click", ACCIONES[boton.dataset.cuenta]);
  }
  const formulario = $("form-cuenta");
  formulario.addEventListener("submit", alEnviarFormulario);
  formulario.addEventListener("input", vistaPrevia);
  formulario.addEventListener("change", (e) => {
    if (e.target.closest("#dcu-lista-banderas")) aplicarConflictos();
    vistaPrevia();
  });
}

export function olvidar() {
  estado.usuarios = [];
  estado.grupos = [];
  estado.elegidoUsuario = null;
  estado.elegidoGrupo = null;
}
