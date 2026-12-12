// Cuentas de correo: la configuración de Postfix y Dovecot.
//
// El servidor manda las pestañas (correo_esquema.py), los valores que tiene
// configurados, las opciones que dependen de él (redes, usuarios,
// certificados...) y los textos que explican lo que detectó. Aquí cada tipo
// de campo se convierte en su control; validar y decidir qué se escribe lo
// hace siempre el servidor.
//
// Los campos con `si` se muestran solo cuando se cumple su condición: la
// pregunta de arriba (por ejemplo, cómo se obtiene el certificado) decide
// qué opciones se ven debajo.
//
// Aplicar y obtener el certificado son tareas del servidor: su salida se ve
// en vivo y, si se sale de la pantalla, siguen y se retoman al volver.

import { enviar, obtener } from "./api.js";
import * as dialogos from "./dialogos.js";
import { mostrarError } from "./errores.js";
import { armarDialogo, crear, sugerenciasPara, nuevoId, opcionesDe, Pestanas } from "./formulario.js";
import { $, anexarSalida, anunciar } from "./interfaz.js";
import { comoRoot } from "./privilegios.js";
import { seguirEnPantalla, ultima } from "./seguimiento.js";

const GRUPO = "correo";
const SIN_ESPECIFICAR = "(sin especificar)";

const estado = {
  datos: null,
  formulario: null,
  seguimiento: null,
  ocupado: false,
};

// Cambia cada vez que se entra o se sale de la pantalla: un seguimiento de
// otra visita no toca nada al despertar (ver programas.js).
let visita = 0;

// Operaciones cuyo resultado ya se le mostró al usuario.
const vistas = new Set();

const par = (opcion) => (Array.isArray(opcion) ? opcion : [opcion, opcion]);

// --- Controles ------------------------------------------------------------------

class Control {
  constructor(campo, contexto) {
    this.campo = campo;
    this.contexto = contexto;
    this.elemento = this.construir();
  }

  // La ayuda del campo, asociada al control para que el lector la lea.
  ayuda(control) {
    if (!this.campo.ayuda) return null;
    const id = nuevoId("ayuda");
    control.setAttribute("aria-describedby", id);
    return crear("p", { class: "nota", id }, this.campo.ayuda);
  }

  enfocar() { this.foco?.focus(); }
}

function fila(etiqueta, control, ayuda = null) {
  const id = control.id || (control.id = nuevoId());
  return crear("div", { class: "campo" }, crear("label", { htmlFor: id }, etiqueta), control, ayuda);
}

class CtrlTexto extends Control {
  construir() {
    this.entrada = crear("input", { spellcheck: false, autocomplete: "off", autocapitalize: "none" });
    if (this.campo.sugerencia) {
      queueMicrotask(() => sugerenciasPara(this.entrada, this.contexto.fuentes[this.campo.sugerencia] || []));
    }
    this.foco = this.entrada;
    return fila(this.campo.etiqueta, this.entrada, this.ayuda(this.entrada));
  }
  leer() { return this.entrada.value.trim(); }
  poner(valor) { this.entrada.value = valor ?? ""; }
}

// Una contraseña o un token: nunca llega el valor guardado, solo si lo hay.
class CtrlSecreto extends Control {
  construir() {
    this.entrada = crear("input", { type: "password", autocomplete: "new-password" });
    this.foco = this.entrada;
    return fila(this.campo.etiqueta, this.entrada, this.ayuda(this.entrada));
  }
  guardado(hay) { this.entrada.placeholder = hay ? "(guardada)" : ""; }
  leer() { return this.entrada.value; }
  poner(valor) { this.entrada.value = valor ?? ""; }
}

class CtrlOpcion extends Control {
  opciones() {
    let lista = [...(this.campo.opciones || [])];
    if (this.campo.fuente) {
      const fuente = this.contexto.fuentes[this.campo.fuente];
      if (this.campo.segun) lista = lista.concat((fuente || {})[this.contexto.valor(this.campo.segun)] || []);
      else lista = lista.concat(fuente || []);
    }
    return lista;
  }

  construir() {
    if (this.campo.editable) {
      this.entrada = crear("input", { spellcheck: false, autocomplete: "off", autocapitalize: "none" });
    } else {
      this.entrada = crear("select");
    }
    this.foco = this.entrada;
    return fila(this.campo.etiqueta, this.entrada, this.ayuda(this.entrada));
  }

  rellenar(actual) {
    if (this.campo.editable) {
      sugerenciasPara(this.entrada, this.opciones());
      this.entrada.value = actual ?? "";
      return;
    }
    const opciones = this.opciones();
    opcionesDe(this.entrada, opciones, actual ?? "",
               !actual || !opciones.length ? ["", SIN_ESPECIFICAR] : null);
  }

  // Si depende de otro campo y ese cambió, las opciones son otras: si el
  // valor ya no está entre ellas, se propone la primera.
  actualizar(origen) {
    if (!this.campo.segun || origen !== this.campo.segun) return;
    const opciones = this.opciones().map((o) => par(o)[0]);
    const actual = this.leer();
    this.rellenar(opciones.includes(actual) || !opciones.length ? actual : opciones[0]);
  }

  leer() { return this.campo.editable ? this.entrada.value.trim() : this.entrada.value; }
  poner(valor) { this.rellenar(valor ?? ""); }
}

// Botones de opción: la etiqueta es la pregunta. Si el servidor tiene un
// valor que no está entre las opciones, se muestra como una más.
class CtrlRadio extends Control {
  construir() {
    this.nombre = nuevoId("radio");
    this.lista = crear("div");
    this.permitidas = null;
    const grupo = crear("fieldset", { class: "campo" }, crear("legend", {}, this.campo.etiqueta), this.lista);
    const ayuda = this.ayuda(grupo);
    if (ayuda) grupo.append(ayuda);
    return grupo;
  }

  rellenar(actual) {
    let opciones = this.campo.opciones.map(par);
    if (this.permitidas) opciones = opciones.filter(([v]) => this.permitidas.includes(v));
    if (actual && !opciones.some(([v]) => v === actual)) opciones.push([actual, `Valor actual: ${actual}`]);
    this.lista.replaceChildren(...opciones.map(([valor, texto]) => crear(
      "label", { class: "opcion" },
      crear("input", { type: "radio", name: this.nombre, value: valor, checked: valor === actual }),
      ` ${texto}`)));
  }

  // Limita las opciones (los usos de un relay según lo elegido arriba).
  limitar(permitidas) {
    const actual = this.leer();
    this.permitidas = permitidas;
    this.rellenar(permitidas.includes(actual) ? actual : permitidas[0]);
  }

  get foco() { return this.lista.querySelector("input:checked") || this.lista.querySelector("input"); }
  leer() { return this.lista.querySelector("input:checked")?.value ?? ""; }
  poner(valor) { this.rellenar(valor ?? ""); }
}

class CtrlSiNo extends Control {
  construir() {
    this.casilla = crear("input", { type: "checkbox" });
    this.foco = this.casilla;
    return crear("div", { class: "campo" },
                 crear("label", { class: "opcion" }, this.casilla, ` ${this.campo.etiqueta}`),
                 this.ayuda(this.casilla));
  }
  leer() { return this.casilla.checked; }
  poner(valor) { this.casilla.checked = Boolean(valor); }
}

// Lista de casillas. Con `otros`, un cuadro para agregar un valor que no
// está en la lista (una red propia, otro destino).
class CtrlMultiple extends Control {
  construir() {
    this.lista = crear("div", { class: "rejilla-opciones" });
    const grupo = crear("fieldset", { class: "campo" }, crear("legend", {}, this.campo.etiqueta), this.lista);
    if (this.campo.otros) {
      this.nuevo = crear("input", { spellcheck: false, autocomplete: "off", autocapitalize: "none" });
      const boton = crear("button", { type: "button" }, "Agregar");
      boton.addEventListener("click", () => this.agregar());
      this.nuevo.addEventListener("keydown", (e) => {
        if (e.key === "Enter") { e.preventDefault(); this.agregar(); }
      });
      grupo.append(crear("div", { class: "filtro-lista" },
                         crear("label", { htmlFor: (this.nuevo.id = nuevoId()) }, "Agregar otro valor"),
                         crear("div", { class: "en-linea" }, this.nuevo, boton)));
    }
    const ayuda = this.ayuda(grupo);
    if (ayuda) grupo.append(ayuda);
    return grupo;
  }

  base() {
    const fuente = this.campo.fuente ? this.contexto.fuentes[this.campo.fuente] || [] : [];
    return [...(this.campo.opciones || []), ...fuente].map(par);
  }

  rellenar(marcadas) {
    const opciones = this.base();
    for (const valor of marcadas) {
      if (!opciones.some(([v]) => v === valor)) opciones.push([valor, valor]);
    }
    this.lista.replaceChildren(...opciones.map(([valor, texto]) => crear(
      "label", { class: "opcion" },
      crear("input", { type: "checkbox", value: valor, checked: marcadas.includes(valor) }),
      ` ${texto}`)));
  }

  agregar() {
    const valor = this.nuevo.value.trim();
    if (!valor) { this.nuevo.focus(); return; }
    const marcadas = this.leer();
    if (!marcadas.includes(valor)) marcadas.push(valor);
    this.rellenar(marcadas);
    this.nuevo.value = "";
    this.nuevo.focus();
    anunciar(`«${valor}» agregado y marcado.`);
    this.elemento.dispatchEvent(new Event("change", { bubbles: true }));
  }

  get foco() { return this.lista.querySelector("input"); }
  leer() { return [...this.lista.querySelectorAll("input:checked")].map((c) => c.value); }
  poner(valor) { this.rellenar((valor || []).map(String)); }
}

// Un texto de lo que el servidor detectó. Puede nombrar campos entre llaves
// ({puerto_certbot}); se completan con lo que tengan en cada momento.
class CtrlNota extends Control {
  construir() {
    this.texto = crear("p", { class: "texto-nota" });
    return crear("div", { class: "nota-correo", role: "group", "aria-label": this.campo.etiqueta },
                 crear("p", { class: "etiqueta-bloque" }, this.campo.etiqueta), this.texto);
  }

  actualizar() {
    let texto = this.contexto.notas[this.campo.clave] ?? "";
    if (this.campo.segun) texto = texto[this.contexto.valor(this.campo.segun)] ?? "";
    texto = texto.replace(/\{([a-z0-9_]+)\}/g, (entero, clave) => {
      const valor = this.contexto.valor(clave);
      if (valor === undefined) return entero;
      return (Array.isArray(valor) ? valor.join(", ") : String(valor)) || `(${clave})`;
    });
    this.texto.textContent = texto;
    this.vacia = !texto;
  }
}

class CtrlAccion extends Control {
  construir() {
    this.boton = crear("button", { type: "button" }, this.campo.etiqueta);
    this.boton.addEventListener("click", () => this.contexto.accion(this.campo.clave));
    this.foco = this.boton;
    return crear("div", { class: "campo" }, this.boton, this.ayuda(this.boton));
  }
}

// Tabla de relays: cada uno se edita en un diálogo con sus propios campos.
class CtrlRelays extends Control {
  construir() {
    this.relays = [];
    this.nombreGrupo = nuevoId("relay");
    this.cuerpo = crear("tbody");
    const columnas = ["Uso", "Servidor", "Puerto", "Seguridad", "Usuario", "Se aplica a"];
    const tabla = crear("table", { class: "tabla" },
                        crear("caption", { class: "solo-lector" }, this.campo.etiqueta),
                        crear("thead", {}, crear("tr", {},
                              crear("th", { scope: "col", class: "col-marca" },
                                    crear("span", { class: "solo-lector" }, "Elegir")),
                              ...columnas.map((c) => crear("th", { scope: "col" }, c)))),
                        this.cuerpo);
    this.botonAnadir = crear("button", { type: "button" }, "Añadir relay…");
    this.botonEditar = crear("button", { type: "button" }, "Editar…");
    this.botonQuitar = crear("button", { type: "button" }, "Quitar");
    this.botonAnadir.addEventListener("click", () => this.anadir());
    this.botonEditar.addEventListener("click", () => this.editarElegido());
    this.botonQuitar.addEventListener("click", () => this.quitar());
    this.foco = this.botonAnadir;
    this.dibujar();
    return crear("fieldset", { class: "coleccion" }, crear("legend", {}, this.campo.etiqueta),
                 crear("div", { class: "tabla-contenedor" }, tabla),
                 crear("div", { class: "botonera" }, this.botonAnadir, this.botonEditar, this.botonQuitar));
  }

  etiqueta(clave, valor) {
    const campo = this.campo.campos.find((c) => c.clave === clave);
    const opcion = (campo?.opciones || []).map(par).find(([v]) => v === valor);
    return opcion ? opcion[1] : valor;
  }

  elegido() {
    const radio = this.cuerpo.querySelector("input:checked");
    return radio ? Number(radio.value) : null;
  }

  dibujar(elegir = null) {
    const filas = this.relays.map((r, i) => {
      const radio = crear("input", { type: "radio", name: this.nombreGrupo, value: String(i),
                                     checked: i === elegir, "aria-label": `Elegir ${r.servidor}` });
      radio.addEventListener("change", () => this.actualizarBotones());
      radio.addEventListener("keydown", (e) => {
        if (e.key === "Delete") { e.preventDefault(); this.quitar(); }
        if (e.key === "Enter") { e.preventDefault(); this.editarElegido(); }
      });
      const aplica = r.uso === "remitente" ? r.aplica : r.uso === "destino" ? r.dominios : "";
      const uso = this.contexto.valor("relay_modo") === "uno" ? "principal" : r.uso;
      return crear("tr", {}, crear("td", {}, radio),
                   ...[this.etiqueta("uso", uso), r.servidor, r.puerto,
                       this.etiqueta("seguridad", r.seguridad),
                       r.autenticar ? r.usuario : "—", aplica || "—"]
                     .map((t) => crear("td", {}, t)));
    });
    if (!filas.length) {
      filas.push(crear("tr", {}, crear("td", { colSpan: 7, class: "vacio" }, "Sin relays.")));
    }
    this.cuerpo.replaceChildren(...filas);
    this.actualizarBotones();
    if (elegir !== null) this.cuerpo.querySelector(`input[value="${elegir}"]`)?.focus();
  }

  actualizarBotones() {
    const hay = this.elegido() !== null;
    this.botonEditar.disabled = !hay;
    this.botonQuitar.disabled = !hay;
  }

  actualizar() { this.dibujar(this.elegido()); }

  // Los usos que se pueden elegir, según lo que se contestó arriba.
  usos() {
    if (this.contexto.valor("relay_modo") === "uno") return ["principal"];
    return ["principal", ...(this.contexto.valor("relay_criterios") || [])];
  }

  async editar(titulo, relay) {
    const partes = armarDialogo(titulo);
    const campos = new Campos([{ titulo: "", campos: this.campo.campos }], {
      fuentes: this.contexto.fuentes, notas: {}, accion: () => {},
    });
    campos.poner(relay);
    const uso = campos.controles.get("uso");
    uso.limitar(this.usos());
    // Con un solo relay no hay nada que elegir: sale todo por él.
    if (this.usos().length === 1) uso.elemento.hidden = true;
    campos.controles.get("clave").guardado(Boolean(relay.tiene_clave));
    campos.actualizar();
    partes.cuerpo.append(campos.elemento);

    let resultado = null;
    partes.formulario.addEventListener("submit", (evento) => {
      if (!evento.submitter || evento.submitter.value !== "si") return;
      evento.preventDefault();
      const valor = campos.leer();
      const problema = !valor.servidor ? ["servidor", "Escriba el nombre o la IP del relay."]
        : valor.autenticar && !valor.usuario ? ["usuario", "Escriba el usuario."]
          : valor.autenticar && !valor.clave && !relay.tiene_clave ? ["clave", "Escriba la contraseña."]
            : valor.uso === "remitente" && !valor.aplica ? ["aplica", "Indique los remitentes."]
              : valor.uso === "destino" && !valor.dominios ? ["dominios", "Indique los dominios."]
                : null;
      if (problema) {
        partes.error.textContent = problema[1];
        campos.enfocar(problema[0]);
        return;
      }
      resultado = { ...relay, ...valor };
      if (!valor.clave) resultado.clave = relay.clave || "";
      partes.dialogo.close("hecho");
    });

    await dialogos.abrir(partes.dialogo, () => campos.primero()?.focus());
    partes.dialogo.remove();
    return resultado;
  }

  async anadir() {
    const nuevo = { uso: this.usos().at(-1), servidor: "", puerto: "587", seguridad: "starttls",
                    autenticar: true, usuario: "", clave: "", aplica: "", dominios: "",
                    original: "", tiene_clave: false };
    const valor = await this.editar("Añadir relay", nuevo);
    if (!valor) return;
    this.relays.push(valor);
    this.dibujar(this.relays.length - 1);
    this.avisarCambio();
  }

  async editarElegido() {
    const indice = this.elegido();
    if (indice === null) return;
    const valor = await this.editar("Editar relay", { ...this.relays[indice] });
    if (!valor) { this.cuerpo.querySelector(`input[value="${indice}"]`)?.focus(); return; }
    this.relays[indice] = valor;
    this.dibujar(indice);
    this.avisarCambio();
  }

  quitar() {
    const indice = this.elegido();
    if (indice === null) return;
    const nombre = this.relays[indice].servidor;
    this.relays.splice(indice, 1);
    this.dibujar(this.relays.length ? Math.min(indice, this.relays.length - 1) : null);
    if (!this.relays.length) this.botonAnadir.focus();
    anunciar(`Relay ${nombre} quitado.`);
    this.avisarCambio();
  }

  avisarCambio() { this.elemento.dispatchEvent(new Event("change", { bubbles: true })); }

  enfocarRelay(indice) {
    const radio = this.cuerpo.querySelector(`input[value="${indice}"]`);
    if (radio) { radio.checked = true; this.actualizarBotones(); radio.focus(); } else this.enfocar();
  }

  leer() { return this.relays.map((r) => ({ ...r })); }
  poner(valor) { this.relays = (valor || []).map((r) => ({ ...r })); this.dibujar(); }
}

const TIPOS = {
  Texto: CtrlTexto, Secreto: CtrlSecreto, Opcion: CtrlOpcion, Radio: CtrlRadio, SiNo: CtrlSiNo,
  Multiple: CtrlMultiple, Relays: CtrlRelays, Nota: CtrlNota, Accion: CtrlAccion,
};

// --- Campos: una o varias páginas de controles -------------------------------

class Campos {
  // `paginas`: [{titulo, campos}]. Con más de una, van en pestañas.
  constructor(paginas, contexto) {
    this.contexto = { ...contexto, valor: (clave) => this.controles.get(clave)?.leer?.() };
    this.controles = new Map();
    this.pagina = new Map();
    const contenidos = paginas.map((pagina, indice) => {
      const panel = crear("div");
      for (const campo of pagina.campos) {
        const Clase = TIPOS[campo.tipo];
        if (!Clase) throw new Error(`Campo sin control: ${campo.tipo}`);
        const control = new Clase(campo, this.contexto);
        this.controles.set(campo.clave, control);
        this.pagina.set(campo.clave, indice);
        panel.append(control.elemento);
      }
      return panel;
    });
    if (paginas.length > 1) {
      this.pestanas = new Pestanas("Secciones de la configuración");
      paginas.forEach((p, i) => this.pestanas.agregar(p.titulo, contenidos[i]));
      this.pestanas.elegir(0, false);
      this.elemento = this.pestanas.elemento;
    } else {
      this.elemento = contenidos[0];
    }
    const alCambiar = (evento) => this.actualizar(this.claveDe(evento.target));
    this.elemento.addEventListener("change", alCambiar);
    this.elemento.addEventListener("input", alCambiar);
  }

  claveDe(nodo) {
    for (const [clave, control] of this.controles) {
      if (control.elemento.contains(nodo)) return clave;
    }
    return null;
  }

  cumple(si) {
    return Object.entries(si || {}).every(([clave, valores]) => {
      const valor = this.contexto.valor(clave);
      return Array.isArray(valor) ? valor.some((v) => valores.includes(v)) : valores.includes(valor);
    });
  }

  // Recalcula lo que depende de otros campos: qué se ve, las opciones que
  // cambian según otro campo y los textos.
  actualizar(origen = null) {
    for (const control of this.controles.values()) {
      if (control.actualizar) control.actualizar(origen);
      control.elemento.hidden = !this.cumple(control.campo.si) || control.vacia === true;
    }
  }

  leer() {
    const valores = {};
    for (const [clave, control] of this.controles) {
      if (control.leer) valores[clave] = control.leer();
    }
    return valores;
  }

  poner(valores) {
    for (const [clave, control] of this.controles) {
      if (control.poner && valores[clave] !== undefined) control.poner(valores[clave]);
      else if (control.poner && control.rellenar) control.poner("");
    }
    this.actualizar();
  }

  // Lleva el foco al campo: cambia de pestaña y lo muestra si hace falta.
  enfocar(clave, indice) {
    const control = this.controles.get(clave);
    if (!control) return;
    if (this.pestanas) this.pestanas.elegir(this.pagina.get(clave), false);
    if (indice !== undefined && control.enfocarRelay) control.enfocarRelay(indice);
    else if (!control.elemento.hidden) control.enfocar();
    else this.pestanas?.foco.focus();
  }

  primero() {
    return [...this.controles.values()].find((c) => !c.elemento.hidden && c.foco)?.foco;
  }
}

// --- Entrar y salir de la pantalla -------------------------------------------------

export async function mostrar() {
  visita++;
  let tarea = null;
  try {
    tarea = await ultima(GRUPO);
  } catch (e) {
    await mostrarError(e);
    return;
  }
  if (tarea && tarea.estado === "corriendo") {
    // Había una operación en marcha: se retoma. Mientras tanto se muestra
    // lo que el servidor tiene, sin poder cambiarlo.
    await cargar();
    await seguirTarea(tarea);
    return;
  }
  await cargar();
  if (tarea && !vistas.has(tarea.id)) {
    vistas.add(tarea.id);
    const texto = tarea.estado === "terminada" ? tarea.resultado?.mensaje : tarea.error;
    if (texto) {
      await dialogos.mostrarTexto(tarea.titulo, `Terminó mientras estaba en otra pantalla. ${texto}`,
                                  tarea.lineas.join("\n"));
    }
  }
}

export function salir() {
  visita++;
  if (estado.seguimiento) estado.seguimiento.detener();
  estado.seguimiento = null;
  estado.ocupado = false;
}

export function olvidar() {
  estado.datos = null;
  estado.formulario = null;
  $("correo-formulario").replaceChildren();
  $("correo-acciones").hidden = true;
  $("correo-tarea").hidden = true;
}

// Lee la configuración del servidor y arma el formulario. Con `conservar`,
// lo que el usuario ya cambió se mantiene (después de obtener un
// certificado, por ejemplo: hay que aplicarlo todavía).
async function cargar(conservar = false) {
  const previos = conservar && estado.formulario ? estado.formulario.leer() : null;
  const resumen = $("correo-resumen");
  resumen.textContent = "Leyendo la configuración del servidor…";
  let datos;
  try {
    datos = await comoRoot(() => obtener("/api/correo/estado"));
  } catch (e) {
    if (e.codigo === "sin_servicios") {
      olvidar();
      resumen.replaceChildren(e.message, " ",
                              crear("a", { href: "#/programas" }, "Ir al Administrador de programas"));
      return;
    }
    resumen.textContent = "";
    await mostrarError(e);
    return;
  }
  if (datos === null) {
    olvidar();
    resumen.textContent = "Para ver y cambiar la configuración del correo hacen falta privilegios "
      + "de root. Vuelva a entrar a la pantalla para intentarlo de nuevo.";
    return;
  }
  estado.datos = datos;
  const donde = datos.contenedor ? ` Dentro del contenedor ${datos.contenedor}.` : "";
  resumen.textContent = `Postfix ${datos.versiones.postfix}, Dovecot ${datos.versiones.dovecot}.${donde}`
    + " Los cambios no se guardan hasta pulsar «Revisar y aplicar…».";

  const pestanaAnterior = estado.formulario?.pestanas?.actual ?? 0;
  const formulario = new Campos(datos.pestanas, {
    fuentes: datos.fuentes, notas: datos.notas, accion: alAccion,
  });
  for (const clave of datos.secretos_guardados) formulario.controles.get(clave)?.guardado(true);
  formulario.poner(previos ? { ...datos.valores, ...previos } : datos.valores);
  formulario.pestanas.elegir(pestanaAnterior, false);
  estado.formulario = formulario;
  $("correo-formulario").replaceChildren(formulario.elemento);
  $("correo-acciones").hidden = false;
  habilitar(!estado.ocupado);
}

function habilitar(activo) {
  for (const id of ["correo-aplicar", "correo-releer"]) $(id).disabled = !activo;
  // Los botones de acción del formulario (obtener el certificado).
  for (const boton of $("correo-formulario").querySelectorAll(".campo > button")) {
    boton.disabled = !activo;
  }
}

// --- Errores de validación ---------------------------------------------------------

async function mostrarErrores(e, titulo) {
  const errores = e.datos?.errores;
  if (e.codigo !== "validacion" || !errores) {
    if (e.codigo === "ocupado" && e.datos.tarea) {
      await seguirTarea(e.datos.tarea);
      return;
    }
    await mostrarError(e, titulo);
    return;
  }
  const relays = estado.formulario.controles.get("relays").relays;
  const lineas = errores.map((x) => {
    const relay = x.indice !== undefined ? relays[x.indice] : null;
    return `• ${relay ? `Relay ${relay.servidor || x.indice + 1}: ` : ""}${x.mensaje}`;
  });
  await dialogos.avisar(`Hay que corregir lo siguiente:\n\n${lineas.join("\n")}`, "Revise la configuración");
  estado.formulario.enfocar(errores[0].clave, errores[0].indice);
}

// --- Aplicar -------------------------------------------------------------------------

async function aplicar() {
  if (!estado.formulario || estado.ocupado) return;
  const valores = estado.formulario.leer();
  anunciar("Calculando los cambios…");
  let vista;
  try {
    vista = await comoRoot(() => enviar("/api/correo/vista-previa", { valores }));
  } catch (e) {
    anunciar("");
    await mostrarErrores(e, "Revisar y aplicar");
    return;
  }
  anunciar("");
  if (!vista) return;
  if (vista.vacio) {
    await dialogos.avisar("No hay nada que cambiar: la configuración del servidor ya es esa.",
                          "Revisar y aplicar");
    return;
  }
  const texto = vista.cambios.map((c) => `=== ${c.archivo} ===\n${c.texto}`).join("\n\n");
  const avisos = vista.avisos.length ? `\n\nAtención:\n${vista.avisos.map((a) => `• ${a}`).join("\n")}` : "";
  const si = await dialogos.mostrarTexto(
    "Revisar y aplicar",
    "Estos son los cambios. Antes de escribir se hace una copia de seguridad de cada archivo, y si "
      + `la configuración nueva no es válida se restaura. ¿Aplicarlos?${avisos}`,
    texto, { confirmar: true });
  if (!si) return;

  let datos;
  try {
    datos = await comoRoot(() => enviar("/api/correo/aplicar", { valores }));
  } catch (e) {
    await mostrarErrores(e, "Aplicar");
    return;
  }
  if (datos) await seguirTarea(datos.tarea);
}

async function alAccion(clave) {
  if (clave !== "obtener_cert" || estado.ocupado) return;
  const valores = estado.formulario.leer();
  const confirmar = await dialogos.confirmar(
    "Se va a pedir el certificado a Let's Encrypt con certbot. Si falla varias veces seguidas, "
      + "Let's Encrypt bloquea los intentos durante un rato: revise antes los datos y, si usa el "
      + "proxy inverso, que el reenvío ya esté configurado.\n\n¿Continuar?",
    "Obtener certificado");
  if (!confirmar) return;
  let datos;
  try {
    datos = await comoRoot(() => enviar("/api/correo/certificado", { valores }));
  } catch (e) {
    if (e.codigo === "validacion") {
      await dialogos.avisar(e.message, "Obtener certificado");
      return;
    }
    await mostrarErrores(e, "Obtener certificado");
    return;
  }
  if (datos) await seguirTarea(datos.tarea);
}

// --- Seguimiento de la tarea -----------------------------------------------------------

async function seguirTarea(tarea) {
  const miVisita = visita;
  estado.ocupado = true;
  habilitar(false);
  const panel = $("correo-tarea");
  const salida = $("correo-salida");
  panel.hidden = false;
  salida.value = "";
  $("correo-estado-tarea").textContent = `${tarea.titulo}: en curso…`;
  $("correo-t-tarea").focus();
  anunciar(`${tarea.titulo}: en curso.`);

  const cancelar = $("correo-cancelar");
  cancelar.dataset.tarea = tarea.id;
  const final = await seguirEnPantalla(tarea, estado, {
    vigente: () => miVisita === visita,
    ocupar: (si) => { estado.ocupado = si; habilitar(!si); },
    alLinea: (lineas) => anexarSalida(salida, lineas),
    alEstado: (actual) => { cancelar.hidden = !actual.cancelable; },
  });
  if (!final) return;
  await terminada(final);
}

async function terminada(tarea) {
  vistas.add(tarea.id);
  estado.ocupado = false;
  estado.seguimiento = null;
  $("correo-cancelar").hidden = true;
  habilitar(true);
  const estadoTarea = $("correo-estado-tarea");
  if (tarea.estado === "terminada") {
    estadoTarea.textContent = `${tarea.titulo}: terminado.`;
    await dialogos.avisar(tarea.resultado.mensaje, tarea.titulo);
    // Tras obtener un certificado todavía falta aplicarlo: se conserva lo
    // que el usuario eligió y se recargan las listas (el certificado nuevo).
    await cargar(tarea.titulo === "Obtener el certificado");
  } else if (tarea.estado === "cancelada") {
    estadoTarea.textContent = `${tarea.titulo}: cancelado.`;
    anunciar("Operación cancelada.");
  } else {
    estadoTarea.textContent = `${tarea.titulo}: falló.`;
    await dialogos.error(tarea.error || "La operación falló.", tarea.titulo);
  }
}

async function cancelarTarea() {
  const id = $("correo-cancelar").dataset.tarea;
  if (!id) return;
  try {
    await enviar(`/api/tareas/${encodeURIComponent(id)}/cancelar`);
    anunciar("Cancelando…");
  } catch (e) {
    await mostrarError(e);
  }
}

async function releer() {
  if (estado.ocupado) return;
  if (!(await dialogos.confirmar("Se descartan los cambios que no aplicó y se vuelve a leer la "
                                 + "configuración del servidor. ¿Continuar?", "Volver a leer"))) return;
  await cargar();
  anunciar("Configuración leída del servidor.");
}

export function iniciar() {
  $("correo-aplicar").addEventListener("click", aplicar);
  $("correo-releer").addEventListener("click", releer);
  $("correo-cancelar").addEventListener("click", cancelarTarea);
}
