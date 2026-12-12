// Asistente de Compose.
//
// El servidor manda el esquema (compose_esquema.py, descrito por
// logica/compose_formulario.py) y aquí cada tipo de campo se convierte en
// su control. Los controles guardan lo que el usuario escribió tal cual, el
// valor "crudo"; convertirlo y validarlo lo hace siempre el servidor.
//
// Todo son controles nativos: cuadros de texto, listas desplegables,
// casillas, grupos con su leyenda. Las pestañas siguen el patrón de ARIA
// (flechas para cambiar, Inicio y Fin), y cada lista de elementos es una
// tabla con un botón de opción por fila y sus botones Añadir, Editar,
// Duplicar y Quitar dentro del mismo grupo, para que el lector de pantalla
// diga a qué pertenecen.

import { consulta, enviar, obtener } from "./api.js";
import * as dialogos from "./dialogos.js";
import { mostrarError } from "./errores.js";
import { armarDialogo, crear, sugerenciasPara, nuevoId, opcionesDe, Pestanas, sinRepetir } from "./formulario.js";
import { anunciar } from "./interfaz.js";

const SIN_ESPECIFICAR = "(sin especificar)";
const POR_DEFECTO = "(por defecto)";
const RETARDO_VERSIONES = 500;

// Una etiqueta con su control a la derecha.
function fila(campo, control, extra = null) {
  const id = control.id || (control.id = nuevoId());
  return crear("div", { class: "campo-fila" },
               crear("label", { htmlFor: id }, campo.etiqueta_completa),
               extra ? crear("div", { class: "en-linea" }, control, extra) : control);
}

// --- Contexto: de dónde salen las opciones dinámicas -------------------------

class Contexto {
  constructor(servidor) {
    this.servidor = servidor || {};
    this.raiz = null;
    // El servicio que se está editando no puede depender de sí mismo.
    this.servicioActual = null;
  }

  nombres(clave) {
    const control = this.raiz ? this.raiz.control(clave) : null;
    return control && control.nombres ? control.nombres() : [];
  }

  fuente(nombre) {
    switch (nombre) {
      case null: case undefined: return [];
      case "imagenes": case "oficiales": case "redes_servidor": case "volumenes_servidor":
        return [...(this.servidor[nombre] || [])];
      case "servicios": return this.nombres("services").filter((s) => s !== this.servicioActual);
      case "redes": return sinRepetir(this.nombres("networks"), ["default"]);
      case "volumenes": return this.nombres("volumes");
      case "secretos": return this.nombres("secrets");
      case "configs": return this.nombres("configs");
      case "modos_red":
        return ["bridge", "host", "none", ...this.fuente("servicios").map((s) => `service:${s}`)];
      default: return [];
    }
  }
}

// --- Formulario: una lista de campos ------------------------------------------

class Formulario {
  constructor(campos, crudo, contexto) {
    this.contexto = contexto;
    this.controles = campos.map((campo) => crearControl(campo, contexto));
    this.elemento = crear("div", { class: "formulario-compose" },
                          ...this.controles.map((c) => c.elemento));
    this.poner(crudo || {});
  }

  leer() {
    const datos = {};
    for (const control of this.controles) {
      if (control.campo.clave === null) Object.assign(datos, control.leer());
      else datos[control.campo.clave] = control.leer();
    }
    return datos;
  }

  poner(crudo) {
    for (const control of this.controles) {
      if (control.campo.clave === null) control.poner(crudo);
      else if (crudo[control.campo.clave] !== undefined) control.poner(crudo[control.campo.clave]);
    }
  }

  control(clave) {
    for (const control of this.controles) {
      if (control.campo.clave === clave) return control;
      if (control.control) {
        const encontrado = control.control(clave);
        if (encontrado) return encontrado;
      }
    }
    return null;
  }

  tiene(id) {
    return this.controles.some((c) => c.campo.id === id);
  }

  // Lleva el foco al campo con el error: `ruta` son los números de los
  // campos desde este formulario hasta el que falló.
  enfocar(ruta, parte) {
    const control = this.controles.find((c) => c.campo.id === ruta[0]);
    if (control) control.enfocar(ruta.slice(1), parte);
    return Boolean(control);
  }

  primero() {
    return this.elemento.querySelector("input:not([type=hidden]), select, textarea, button");
  }
}

// --- Controles ------------------------------------------------------------------

class Control {
  constructor(campo, contexto) {
    this.campo = campo;
    this.contexto = contexto;
    this.elemento = this.construir();
  }

  enfocar(_ruta, parte) {
    const destino = (parte && this.partes && this.partes[parte]) || this.foco;
    if (destino) destino.focus();
  }
}

class CtrlTexto extends Control {
  construir() {
    this.entrada = crear("input", { spellcheck: false, autocomplete: "off", autocapitalize: "none" });
    if (this.campo.tipo === "Entero" || this.campo.tipo === "Decimal") {
      this.entrada.inputMode = this.campo.tipo === "Entero" ? "numeric" : "decimal";
    }
    this.foco = this.entrada;
    return fila(this.campo, this.entrada);
  }
  leer() { return this.entrada.value; }
  poner(valor) { this.entrada.value = valor ?? ""; }
}

class CtrlUnidad extends Control {
  construir() {
    this.entrada = crear("input", { inputMode: "decimal", autocomplete: "off" });
    this.unidad = crear("select", { "aria-label": `${this.campo.etiqueta} (unidad)` });
    opcionesDe(this.unidad, this.campo.unidades, this.campo.por_defecto);
    this.foco = this.entrada;
    return fila(this.campo, this.entrada, this.unidad);
  }
  leer() { return { numero: this.entrada.value, unidad: this.unidad.value }; }
  poner(valor) {
    this.entrada.value = (valor && valor.numero) || "";
    if (valor && valor.unidad) this.unidad.value = valor.unidad;
  }
}

class CtrlOpcion extends Control {
  opciones() {
    return sinRepetir(this.campo.opciones || [], this.contexto.fuente(this.campo.fuente));
  }

  construir() {
    if (this.campo.editable) {
      this.entrada = crear("input", { spellcheck: false, autocomplete: "off", autocapitalize: "none" });
      // Las opciones que salen del proyecto (servicios, redes...) cambian
      // mientras se lo arma: se recalculan al entrar al campo.
      this.entrada.addEventListener("focus", () => sugerenciasPara(this.entrada, this.opciones()));
      queueMicrotask(() => sugerenciasPara(this.entrada, this.opciones()));
    } else {
      this.entrada = crear("select");
      this.rellenar("");
      this.entrada.addEventListener("focus", () => this.rellenar(this.entrada.value));
    }
    this.foco = this.entrada;
    return fila(this.campo, this.entrada);
  }

  rellenar(actual) {
    opcionesDe(this.entrada, this.opciones(), actual,
               this.campo.requerido ? null : ["", SIN_ESPECIFICAR]);
  }

  leer() { return this.entrada.value; }

  poner(valor) {
    if (this.campo.editable) this.entrada.value = valor ?? "";
    else this.rellenar(valor ?? "");
  }
}

class CtrlSiNo extends Control {
  construir() {
    this.casilla = crear("input", { type: "checkbox" });
    this.foco = this.casilla;
    return crear("div", { class: "campo-casilla" },
                 crear("label", { class: "opcion" }, this.casilla, ` ${this.campo.etiqueta_completa}`));
  }
  leer() { return this.casilla.checked; }
  poner(valor) { this.casilla.checked = Boolean(valor); }
}

class CtrlTri extends Control {
  construir() {
    this.entrada = crear("select");
    opcionesDe(this.entrada, [["", POR_DEFECTO], ["si", "Sí"], ["no", "No"]], "");
    this.foco = this.entrada;
    return fila(this.campo, this.entrada);
  }
  leer() { return this.entrada.value; }
  poner(valor) { this.entrada.value = valor || ""; }
}

class CtrlMultiple extends Control {
  construir() {
    this.lista = crear("div", { class: "lista-opciones" });
    this.grupo = crear("fieldset", {}, crear("legend", {}, this.campo.etiqueta_completa), this.lista);
    this.rellenar([]);
    this.grupo.addEventListener("focusin", (e) => {
      // Las secciones del proyecto pueden haber cambiado (secretos...).
      if (e.target === this.lista.querySelector("input") && this.campo.fuente) this.rellenar(this.leer());
    });
    return this.grupo;
  }

  rellenar(marcadas) {
    const opciones = sinRepetir(this.campo.opciones || [], this.contexto.fuente(this.campo.fuente), marcadas);
    this.lista.replaceChildren(...opciones.map((o) => {
      const casilla = crear("input", { type: "checkbox", value: o, checked: marcadas.includes(o) });
      return crear("label", { class: "opcion" }, casilla, ` ${o}`);
    }));
    if (!opciones.length) {
      this.lista.append(crear("p", { class: "nota" }, "No hay opciones todavía."));
    }
  }

  get foco() { return this.lista.querySelector("input") || this.grupo; }
  leer() { return [...this.lista.querySelectorAll("input:checked")].map((c) => c.value); }
  poner(valor) { this.rellenar((valor || []).map(String)); }
}

class CtrlPrueba extends Control {
  construir() {
    this.tipo = crear("select");
    opcionesDe(this.tipo, [["", SIN_ESPECIFICAR], ...this.campo.tipos], "");
    this.comando = crear("input", { spellcheck: false, autocomplete: "off", id: nuevoId() });
    this.foco = this.tipo;
    this.partes = { comando: this.comando };
    return crear("div", {}, fila(this.campo, this.tipo),
                 crear("div", { class: "campo-fila" },
                       crear("label", { htmlFor: this.comando.id }, "Comando de la prueba"),
                       this.comando));
  }
  leer() { return { tipo: this.tipo.value, comando: this.comando.value }; }
  poner(valor) {
    this.tipo.value = (valor && valor.tipo) || "";
    this.comando.value = (valor && valor.comando) || "";
  }
}

class CtrlImagen extends Control {
  construir() {
    this.nombre = crear("input", { spellcheck: false, autocomplete: "off", autocapitalize: "none" });
    this.version = crear("input", { spellcheck: false, autocomplete: "off", id: nuevoId() });
    this.aviso = crear("p", { class: "nota", "aria-live": "polite" });
    this.foco = this.nombre;
    this.partes = { version: this.version };
    this.pedida = null;
    this.espera = null;
    queueMicrotask(() => sugerenciasPara(this.nombre, this.contexto.servidor.nombres_imagen || []));
    if (this.contexto.servidor.sin_oficiales) {
      this.aviso.textContent = "No se pudo obtener la lista de imágenes oficiales de Docker; "
        + "solo se muestran las del servidor.";
    }
    // Al escribir se espera a que el usuario pare, así no se pide una lista
    // a Docker Hub por cada letra.
    this.nombre.addEventListener("input", () => {
      clearTimeout(this.espera);
      this.espera = setTimeout(() => this.cargarVersiones(), RETARDO_VERSIONES);
    });
    return crear("div", {}, fila(this.campo, this.nombre),
                 crear("div", { class: "campo-fila" },
                       crear("label", { htmlFor: this.version.id }, "Versión (etiqueta)"),
                       this.version),
                 this.aviso);
  }

  async cargarVersiones() {
    // El nombre puede traer la versión: "nginx:1.27".
    const texto = this.nombre.value.trim();
    const ultima = texto.split("/").pop();
    const nombre = !texto.includes("@") && ultima.includes(":")
      ? texto.slice(0, texto.lastIndexOf(":")) : texto;
    if (!nombre || nombre === this.pedida) return;
    this.pedida = nombre;
    this.aviso.textContent = "Buscando versiones…";
    let datos;
    try {
      datos = await obtener(`/api/contenedores/compose/versiones?${consulta({ nombre })}`);
    } catch {
      this.aviso.textContent = "No se pudo consultar las versiones; escriba la versión si la conoce.";
      return;
    }
    // Mientras llegaba la respuesta pudo haberse elegido otra imagen.
    if (nombre !== this.pedida) return;
    sugerenciasPara(this.version, datos.versiones);
    this.aviso.textContent = datos.aviso;
    if (!this.version.value) {
      if (datos.versiones.includes("latest")) this.version.value = "latest";
      else if (datos.versiones.length) this.version.value = datos.versiones[0];
    }
  }

  leer() { return { nombre: this.nombre.value, version: this.version.value }; }
  poner(valor) {
    this.nombre.value = (valor && valor.nombre) || "";
    this.version.value = (valor && valor.version) || "";
    if (this.nombre.value) queueMicrotask(() => this.cargarVersiones());
  }
}

class CtrlGrupo extends Control {
  construir() {
    this.formulario = new Formulario(this.campo.campos, {}, this.contexto);
    return crear("fieldset", { class: "grupo-compose" },
                 crear("legend", {}, this.campo.etiqueta_completa), this.formulario.elemento);
  }
  get foco() { return this.formulario.primero(); }
  leer() { return this.formulario.leer(); }
  poner(valor) { this.formulario.poner(valor || {}); }
  control(clave) { return this.formulario.control(clave); }
  enfocar(ruta, parte) {
    if (!ruta.length || !this.formulario.enfocar(ruta, parte)) this.foco?.focus();
  }
}

// Pestañas con el patrón de ARIA: una lista de pestañas y sus paneles. Las
// flechas cambian de pestaña; Tab entra en el panel.
class CtrlPestanas extends Control {
  construir() {
    this.tabs = new Pestanas(this.campo.etiqueta);
    this.formularios = [];
    for (const pagina of this.campo.paginas) {
      const formulario = new Formulario(pagina.campos, {}, this.contexto);
      this.tabs.agregar(pagina.titulo, formulario.elemento);
      this.formularios.push(formulario);
    }
    this.tabs.elegir(0, false);
    return this.tabs.elemento;
  }

  agregarPagina(titulo, contenido) { return this.tabs.agregar(titulo, contenido); }

  set alCambiar(funcion) { this.tabs.alCambiar = funcion; }

  get foco() { return this.tabs.foco; }

  leer() {
    return Object.assign({}, ...this.formularios.map((f) => f.leer()));
  }

  poner(valor) {
    for (const formulario of this.formularios) formulario.poner(valor || {});
  }

  control(clave) {
    for (const formulario of this.formularios) {
      const encontrado = formulario.control(clave);
      if (encontrado) return encontrado;
    }
    return null;
  }

  enfocar(ruta, parte) {
    const indice = this.formularios.findIndex((f) => f.tiene(ruta[0]));
    if (indice < 0) return;
    this.tabs.elegir(indice, false);
    this.formularios[indice].enfocar(ruta, parte);
  }
}

// Listas de elementos: ListaTexto, Mapa, ListaObjetos y MapaObjetos. Cada
// elemento se edita en un diálogo propio y el servidor lo valida antes de
// guardarlo en la lista.
class CtrlColeccion extends Control {
  construir() {
    this.elementos = [];     // {crudo, estado, celdas, nombre}
    this.nombreGrupo = nuevoId("elegir");
    const campo = this.campo;

    this.cuerpo = crear("tbody");
    const cabecera = crear("tr", {},
                           crear("th", { scope: "col", class: "col-marca" },
                                 crear("span", { class: "solo-lector" }, "Elegir")),
                           ...campo.columnas.map((c) => crear("th", { scope: "col" }, c.titulo)));
    this.tabla = crear("table", { class: "tabla" },
                       crear("caption", { class: "solo-lector" }, campo.etiqueta_completa),
                       crear("thead", {}, cabecera), this.cuerpo);

    this.botonAnadir = crear("button", { type: "button" }, `Añadir ${campo.elemento}…`);
    this.botonEditar = crear("button", { type: "button" }, "Editar…");
    this.botonDuplicar = campo.duplicable ? crear("button", { type: "button" }, "Duplicar…") : null;
    this.botonQuitar = crear("button", { type: "button" }, "Quitar");
    this.botonAnadir.addEventListener("click", () => this.anadir());
    this.botonEditar.addEventListener("click", () => this.editarElegido());
    if (this.botonDuplicar) this.botonDuplicar.addEventListener("click", () => this.duplicar());
    this.botonQuitar.addEventListener("click", () => this.quitar());
    this.foco = this.botonAnadir;
    this.partes = { anadir: this.botonAnadir };

    this.dibujar();
    return crear("fieldset", { class: "coleccion" },
                 crear("legend", {}, campo.etiqueta_completa),
                 crear("div", { class: "tabla-contenedor" }, this.tabla),
                 crear("div", { class: "botonera" }, this.botonAnadir, this.botonEditar,
                       this.botonDuplicar, this.botonQuitar));
  }

  nombres() {
    return this.elementos.map((e) => e.nombre).filter((n) => n !== null && n !== undefined);
  }

  elegido() {
    const radio = this.cuerpo.querySelector("input:checked");
    return radio ? Number(radio.value) : null;
  }

  dibujar(elegir = null) {
    const filas = this.elementos.map((e, i) => {
      const radio = crear("input", { type: "radio", name: this.nombreGrupo, value: String(i),
                                     checked: i === elegir,
                                     "aria-label": `Elegir ${e.celdas[0] || `${this.campo.elemento} ${i + 1}`}` });
      radio.addEventListener("change", () => this.actualizarBotones());
      radio.addEventListener("keydown", (ev) => {
        if (ev.key === "Delete") { ev.preventDefault(); this.quitar(); }
        if (ev.key === "Enter") { ev.preventDefault(); this.editarElegido(); }
      });
      return crear("tr", {}, crear("td", {}, radio),
                   ...e.celdas.map((c) => crear("td", {}, c)));
    });
    if (!filas.length) {
      filas.push(crear("tr", {}, crear("td", { colSpan: this.campo.columnas.length + 1, class: "vacio" },
                                          "Sin elementos.")));
    }
    this.cuerpo.replaceChildren(...filas);
    this.actualizarBotones();
    if (elegir !== null) this.cuerpo.querySelector(`input[value="${elegir}"]`)?.focus();
  }

  actualizarBotones() {
    const hay = this.elegido() !== null;
    for (const boton of [this.botonEditar, this.botonDuplicar, this.botonQuitar]) {
      if (boton) boton.disabled = !hay;
    }
  }

  // Abre el formulario del elemento. Devuelve {crudo, celdas, nombre} o null.
  async editar(titulo, crudo, indicePropio) {
    const otros = this.elementos.filter((_, i) => i !== indicePropio).map((e) => e.nombre)
      .filter((n) => n !== null && n !== undefined);
    const anterior = this.contexto.servicioActual;
    if (this.campo.clave === "services") this.contexto.servicioActual = crudo ? (crudo._nombre || "").trim() : null;
    try {
      return await dialogoElemento(titulo, this.campo, crudo, this.contexto, otros);
    } finally {
      this.contexto.servicioActual = anterior;
    }
  }

  async anadir() {
    const valor = await this.editar(`Añadir ${this.campo.elemento}`, null, null);
    if (!valor) return;
    this.elementos.push(valor);
    this.dibujar(this.elementos.length - 1);
  }

  async editarElegido() {
    const indice = this.elegido();
    if (indice === null) return;
    const elemento = this.elementos[indice];
    const valor = await this.editar(`Editar ${this.campo.elemento}`,
                                    structuredClone(elemento.estado || elemento.crudo), indice);
    if (!valor) { this.cuerpo.querySelector(`input[value="${indice}"]`)?.focus(); return; }
    this.elementos[indice] = valor;
    this.dibujar(indice);
  }

  async duplicar() {
    const indice = this.elegido();
    if (indice === null) return;
    const elemento = this.elementos[indice];
    const copia = structuredClone(elemento.estado || elemento.crudo);
    if (typeof copia._nombre === "string") {
      const base = `${copia._nombre.trim()}-copia`;
      let nombre = base;
      for (let n = 2; this.nombres().includes(nombre); n++) nombre = `${base}${n}`;
      copia._nombre = nombre;
    }
    const valor = await this.editar(`Duplicar ${this.campo.elemento}`, copia, null);
    if (!valor) return;
    this.elementos.splice(indice + 1, 0, valor);
    this.dibujar(indice + 1);
  }

  async quitar() {
    const indice = this.elegido();
    if (indice === null) return;
    const nombre = this.elementos[indice].nombre;
    if (this.campo.tipo === "MapaObjetos" && nombre
        && !(await dialogos.confirmar(`¿Quitar el ${this.campo.elemento} «${nombre}»?`,
                                      `Quitar ${this.campo.elemento}`))) {
      return;
    }
    this.elementos.splice(indice, 1);
    this.dibujar(this.elementos.length ? Math.min(indice, this.elementos.length - 1) : null);
    if (!this.elementos.length) this.botonAnadir.focus();
    anunciar(`${this.campo.elemento} quitado.`);
  }

  leer() { return this.elementos.map((e) => e.crudo); }

  // Al retomar un borrador, los elementos llegan ya validados con su fila.
  poner(valor) {
    this.elementos = (valor || []).map((e) => (e && e.crudo ? e : { crudo: e, celdas: [], nombre: null }));
    this.dibujar();
  }

  guardarEstado() { return this.elementos; }
}

const TIPOS = {
  Pestanas: CtrlPestanas, Grupo: CtrlGrupo,
  ListaTexto: CtrlColeccion, Mapa: CtrlColeccion, ListaObjetos: CtrlColeccion, MapaObjetos: CtrlColeccion,
  Multiple: CtrlMultiple, PruebaSalud: CtrlPrueba, Imagen: CtrlImagen, Opcion: CtrlOpcion,
  SiNo: CtrlSiNo, Tri: CtrlTri, Duracion: CtrlUnidad, Tamano: CtrlUnidad,
  Entero: CtrlTexto, Decimal: CtrlTexto, Texto: CtrlTexto,
};

function crearControl(campo, contexto) {
  const Clase = TIPOS[campo.tipo];
  if (!Clase) throw new Error(`Campo sin control: ${campo.tipo}`);
  return new Clase(campo, contexto);
}

// --- Diálogos ----------------------------------------------------------------------

function mostrarErrorEn(partes, formulario, error) {
  partes.error.textContent = error.mensaje;
  // El mensaje se lee por ser una alerta; el foco va al campo.
  if (!formulario.enfocar(error.ruta || [], error.parte)) partes.error.focus?.();
}

async function dialogoElemento(titulo, coleccion, crudo, contexto, otros) {
  const tienePestanas = coleccion.subcampos.some((c) => c.tipo === "Pestanas");
  const partes = armarDialogo(titulo, { ancho: tienePestanas });
  const formulario = new Formulario(coleccion.subcampos, crudo || {}, contexto);
  partes.cuerpo.append(formulario.elemento);

  let resultado = null;
  partes.formulario.addEventListener("submit", async (evento) => {
    if (!evento.submitter || evento.submitter.value !== "si") return;
    evento.preventDefault();
    partes.aceptar.disabled = true;
    const valor = formulario.leer();
    try {
      const datos = await enviar("/api/contenedores/compose/elemento",
                                 { campo: coleccion.id, crudo: valor, otros });
      if (datos.error) {
        mostrarErrorEn(partes, formulario, datos.error);
        return;
      }
      // Además del crudo se guarda el estado completo, con las filas ya
      // validadas de sus propias listas: al volver a editarlo, esas listas
      // se muestran como estaban.
      resultado = { crudo: valor, estado: estadoCompleto(formulario),
                    celdas: datos.celdas, nombre: datos.nombre };
      partes.dialogo.close("hecho");
    } catch (e) {
      partes.error.textContent = e.message;
    } finally {
      partes.aceptar.disabled = false;
    }
  });

  await dialogos.abrir(partes.dialogo, () => formulario.primero()?.focus());
  partes.dialogo.remove();
  return resultado;
}

// El diálogo principal del asistente. Devuelve el crudo del proyecto, ya
// comprobado por el servidor, o null si se canceló. `alCancelar(crudo)`
// recibe lo rellenado, para poder retomarlo después.
export async function abrirAsistente({ esquema, servidor, crudo = null, alCancelar = null }) {
  const contexto = new Contexto(servidor);
  const partes = armarDialogo("Nuevo proyecto Compose", { ancho: true, textoAceptar: "Guardar…" });
  const formulario = new Formulario([esquema], {}, contexto);
  contexto.raiz = formulario;
  const pestanas = formulario.controles[0];

  // La última pestaña muestra el archivo tal como va a quedar.
  const vista = crear("textarea", { readOnly: true, rows: 20, wrap: "off", spellcheck: false,
                                    id: nuevoId(), class: "vista-yaml" });
  const indiceVista = pestanas.agregarPagina(
    "Vista previa",
    crear("div", {}, crear("label", { htmlFor: vista.id }, "Contenido del archivo compose.yaml"), vista));
  pestanas.alCambiar = async (indice) => {
    if (indice !== indiceVista) return;
    vista.value = "Generando…";
    try {
      vista.value = (await enviar("/api/contenedores/compose/vista-previa",
                                  { crudo: formulario.leer() })).yaml;
    } catch (e) {
      vista.value = e.message;
    }
  };

  if (crudo) formulario.poner(crudo);
  partes.cuerpo.append(formulario.elemento);

  let resultado = null;
  partes.formulario.addEventListener("submit", async (evento) => {
    if (!evento.submitter || evento.submitter.value !== "si") return;
    evento.preventDefault();
    partes.error.textContent = "";
    const valor = formulario.leer();
    let datos;
    try {
      datos = await enviar("/api/contenedores/compose/comprobar", { crudo: valor });
    } catch (e) {
      await mostrarError(e);
      return;
    }
    if (datos.error) {
      await dialogos.avisar(datos.error.mensaje, "Revise los datos");
      formulario.enfocar(datos.error.ruta, datos.error.parte);
      return;
    }
    if (datos.errores) {
      await dialogos.avisar("Hay que corregir lo siguiente antes de guardar:\n\n"
                            + datos.errores.map((e) => `• ${e}`).join("\n"), "Revise el proyecto");
      return;
    }
    resultado = estadoCompleto(formulario);
    partes.dialogo.close("hecho");
  });

  await dialogos.abrir(partes.dialogo, () => formulario.primero()?.focus());
  // Escape o Cancelar: lo rellenado no se pierde, se puede retomar.
  if (!resultado && alCancelar) alCancelar(estadoCompleto(formulario));
  partes.dialogo.remove();
  return resultado;
}

// Lo rellenado, con las filas ya validadas de cada lista, para poder
// retomarlo tal cual (ver CtrlColeccion.poner).
function estadoCompleto(formulario) {
  const recorrer = (controles) => {
    const datos = {};
    for (const control of controles) {
      let valor;
      if (control instanceof CtrlPestanas) {
        Object.assign(datos, ...control.formularios.map((f) => recorrer(f.controles)));
        continue;
      } else if (control instanceof CtrlGrupo) {
        valor = recorrer(control.formulario.controles);
      } else if (control instanceof CtrlColeccion) {
        valor = control.guardarEstado();
      } else {
        valor = control.leer();
      }
      datos[control.campo.clave] = valor;
    }
    return datos;
  };
  return recorrer(formulario.controles);
}

// El crudo que entiende el servidor a partir del estado completo.
export function crudoDe(estado) {
  if (Array.isArray(estado)) return estado.map((e) => (e && e.crudo !== undefined ? e.crudo : crudoDe(e)));
  if (estado && typeof estado === "object") {
    return Object.fromEntries(Object.entries(estado).map(([k, v]) => [k, crudoDe(v)]));
  }
  return estado;
}
