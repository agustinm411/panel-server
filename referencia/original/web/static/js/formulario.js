// Piezas comunes de los formularios que se arman a partir de un esquema del
// servidor (el asistente de Compose, la configuración del correo).
//
// Casi todo son controles nativos. Las pestañas siguen el patrón de ARIA:
// flechas para cambiar, Inicio y Fin; Tab entra en el panel. Los campos con
// sugerencias siguen el patrón combobox (ver Sugerencias).

let contador = 0;
export const nuevoId = (prefijo = "cmp") => `${prefijo}-${++contador}`;

export function crear(etiqueta, atributos = {}, ...hijos) {
  const elemento = document.createElement(etiqueta);
  for (const [clave, valor] of Object.entries(atributos)) {
    if (clave === "class") elemento.className = valor;
    else if (clave.startsWith("aria-") || clave === "role" || clave === "for") {
      elemento.setAttribute(clave, valor);
    } else elemento[clave] = valor;
  }
  for (const hijo of hijos) {
    if (hijo !== null && hijo !== undefined) elemento.append(hijo);
  }
  return elemento;
}

export function sinRepetir(...listas) {
  return [...new Set(listas.flat().filter((v) => v !== undefined && v !== null))];
}

// Llena una lista desplegable. Cada valor es un texto o un par [valor, texto].
// Si el valor actual no está entre las opciones, se agrega: lo que tiene el
// servidor nunca se pierde por no estar en la lista.
export function opcionesDe(select, valores, actual, primera = null) {
  const lista = primera === null ? valores : [primera, ...valores];
  select.replaceChildren(...lista.map((v) => {
    const [valor, texto] = Array.isArray(v) ? v : [v, v];
    return new Option(texto, valor);
  }));
  if (actual !== undefined && actual !== null) {
    if (![...select.options].some((o) => o.value === actual) && actual !== "") {
      select.append(new Option(actual, actual));
    }
    select.value = actual;
  }
}

// Un campo de texto con sugerencias. No es un <datalist>: los lectores de
// pantalla no anuncian sus opciones. Sigue el patrón combobox de ARIA: el
// foco se queda en el campo, las flechas recorren la lista (que se lee con
// aria-activedescendant), Intro elige, Escape la cierra y Alt+flechas la
// abren o cierran sin moverse. Al escribir se filtra y se dice cuántas
// sugerencias quedan. El aviso va dentro del campo y no en la barra de
// estado: con un diálogo modal abierto lo de fuera no se lee.
class Sugerencias {
  constructor(input) {
    this.input = input;
    this.valores = [];
    this.visibles = [];
    this.activa = -1;
    this.lista = crear("ul", { role: "listbox", id: nuevoId("lista"), class: "sugerencias", hidden: true });
    this.aviso = crear("span", { class: "solo-lector", "aria-live": "polite" });
    this.esperaAviso = null;
    const enfocado = document.activeElement === input;
    const caja = crear("div", { class: "combo" });
    input.replaceWith(caja);
    caja.append(input, this.lista, this.aviso);
    if (enfocado) input.focus();

    input.setAttribute("role", "combobox");
    input.setAttribute("aria-autocomplete", "list");
    input.setAttribute("aria-expanded", "false");
    input.setAttribute("aria-controls", this.lista.id);
    const etiqueta = input.labels && input.labels[0];
    if (etiqueta) {
      etiqueta.id = etiqueta.id || nuevoId("etiqueta");
      this.lista.setAttribute("aria-labelledby", etiqueta.id);
    }

    input.addEventListener("input", () => this.alEscribir());
    input.addEventListener("keydown", (e) => this.teclas(e));
    input.addEventListener("click", () => (this.abierta ? this.cerrar() : this.abrir()));
    input.addEventListener("blur", () => this.cerrar());
    // Pulsar una opción no le quita el foco al campo.
    this.lista.addEventListener("mousedown", (e) => e.preventDefault());
    this.lista.addEventListener("click", (e) => {
      const opcion = e.target.closest("[role=option]");
      if (opcion) this.elegir(Number(opcion.dataset.indice));
    });
  }

  get abierta() { return !this.lista.hidden; }

  poner(valores) {
    this.valores = valores.map((v) => {
      const [valor, texto] = Array.isArray(v) ? v : [v, v];
      return { valor: String(valor), texto: texto === valor ? String(valor) : `${valor} — ${texto}` };
    });
    if (this.abierta) this.filtrar();
  }

  // Primero las que empiezan por lo escrito, después las que lo contienen.
  filtrar() {
    const buscado = this.input.value.trim().toLowerCase();
    const empiezan = [], contienen = [];
    for (const v of this.valores) {
      const texto = v.texto.toLowerCase();
      if (!buscado || texto.startsWith(buscado)) empiezan.push(v);
      else if (texto.includes(buscado)) contienen.push(v);
    }
    this.visibles = empiezan.concat(contienen);
    this.activa = -1;
    this.input.removeAttribute("aria-activedescendant");
    const total = this.visibles.length;
    this.lista.replaceChildren(...this.visibles.map((v, i) => crear("li", {
      role: "option", id: `${this.lista.id}-${i}`, "aria-selected": "false",
      "aria-setsize": String(total), "aria-posinset": String(i + 1),
    }, v.texto)));
    this.lista.querySelectorAll("li").forEach((li, i) => { li.dataset.indice = i; });
  }

  abrir() {
    this.filtrar();
    if (!this.visibles.length) {
      this.cerrar();
      return false;
    }
    this.lista.hidden = false;
    this.input.setAttribute("aria-expanded", "true");
    return true;
  }

  cerrar() {
    clearTimeout(this.esperaAviso);
    this.lista.hidden = true;
    this.activa = -1;
    this.input.setAttribute("aria-expanded", "false");
    this.input.removeAttribute("aria-activedescendant");
  }

  marcar(indice) {
    const opciones = this.lista.children;
    if (this.activa >= 0 && opciones[this.activa]) opciones[this.activa].setAttribute("aria-selected", "false");
    this.activa = indice;
    const opcion = opciones[indice];
    opcion.setAttribute("aria-selected", "true");
    this.input.setAttribute("aria-activedescendant", opcion.id);
    opcion.scrollIntoView({ block: "nearest" });
  }

  mover(paso) {
    if (!this.abierta && !this.abrir()) {
      this.anunciar("No hay sugerencias.");
      return;
    }
    const total = this.visibles.length;
    const desde = this.activa < 0 ? (paso > 0 ? -1 : total) : this.activa;
    this.marcar((desde + paso + total) % total);
  }

  elegir(indice) {
    const elegida = this.visibles[indice];
    if (!elegida) return;
    this.cerrar();
    this.input.value = elegida.valor;
    // Quien escucha el campo (las versiones de una imagen, por ejemplo) se
    // entera como si se hubiera escrito.
    this.eligiendo = true;
    this.input.dispatchEvent(new Event("input", { bubbles: true }));
    this.input.dispatchEvent(new Event("change", { bubbles: true }));
    this.eligiendo = false;
  }

  alEscribir() {
    if (this.eligiendo) return;
    if (!this.abrir()) {
      this.anunciar(this.input.value.trim() && this.valores.length ? "Sin sugerencias." : "");
      return;
    }
    const n = this.visibles.length;
    this.anunciar(`${n} sugerencia${n === 1 ? "" : "s"}. Flecha abajo para recorrerlas.`);
  }

  // Se espera a que se deje de escribir: no se lee un número por cada letra.
  anunciar(texto) {
    clearTimeout(this.esperaAviso);
    this.aviso.textContent = "";
    if (texto) this.esperaAviso = setTimeout(() => { this.aviso.textContent = texto; }, 500);
  }

  teclas(evento) {
    const { key, altKey } = evento;
    if (key === "ArrowDown" || key === "ArrowUp") {
      evento.preventDefault();
      if (altKey) {
        if (key === "ArrowUp") this.cerrar();
        else if (!this.abierta && !this.abrir()) this.anunciar("No hay sugerencias.");
        else if (this.abierta) {
          const n = this.visibles.length;
          this.anunciar(`${n} sugerencia${n === 1 ? "" : "s"}.`);
        }
        return;
      }
      this.mover(key === "ArrowDown" ? 1 : -1);
    } else if (key === "Enter" && this.abierta && this.activa >= 0) {
      // Intro elige la sugerencia; no acepta el diálogo.
      evento.preventDefault();
      this.elegir(this.activa);
    } else if (key === "Escape" && this.abierta) {
      // Escape cierra la lista; el diálogo sigue abierto.
      evento.preventDefault();
      evento.stopPropagation();
      this.cerrar();
    } else if (key === "Tab") {
      this.cerrar();
    }
  }
}

const sugerencias = new WeakMap();

// Pone (o cambia) las sugerencias de un campo de texto. Cada valor es un
// texto o un par [valor, texto]. El campo tiene que estar ya en su fila.
export function sugerenciasPara(input, valores) {
  let combo = sugerencias.get(input);
  if (!combo) {
    combo = new Sugerencias(input);
    sugerencias.set(input, combo);
  }
  combo.poner(valores);
}

// Un <dialog> armado en el momento, con su título, el mensaje de error y los
// botones. Devuelve {dialogo, formulario, cuerpo, error, aceptar}; quien lo
// abre lo quita del documento al terminar (ver dialogos.abrir).
export function armarDialogo(titulo, { ancho = false, textoAceptar = "Aceptar" } = {}) {
  const idTitulo = nuevoId("titulo");
  const error = crear("p", { class: "error", role: "alert" });
  const cuerpo = crear("div", { class: "cuerpo-dialogo" });
  const aceptar = crear("button", { type: "submit", value: "si", class: "principal" }, textoAceptar);
  const cancelar = crear("button", { type: "submit", value: "no", formNoValidate: true }, "Cancelar");
  const formulario = crear("form", { method: "dialog", noValidate: true },
                           crear("h2", { id: idTitulo }, titulo), error, cuerpo,
                           crear("div", { class: "acciones" }, aceptar, cancelar));
  const dialogo = crear("dialog", { class: ancho ? "asistente" : "ancho",
                                    "aria-labelledby": idTitulo }, formulario);
  document.body.append(dialogo);
  return { dialogo, formulario, cuerpo, error, aceptar };
}

// Pestañas: una lista de pestañas y sus paneles. `alCambiar(indice)` se
// llama cada vez que se elige una.
export class Pestanas {
  constructor(etiqueta) {
    this.lista = crear("div", { role: "tablist", class: "pestanas",
                                "aria-label": etiqueta || "Secciones" });
    this.elemento = crear("div", { class: "contenedor-pestanas" }, this.lista);
    this.pestanas = [];
    this.paneles = [];
    this.actual = 0;
    this.alCambiar = null;
    this.lista.addEventListener("keydown", (e) => this.teclas(e));
  }

  agregar(titulo, contenido) {
    const idPestana = nuevoId("pestana");
    const idPanel = nuevoId("panel");
    const pestana = crear("button", { type: "button", role: "tab", id: idPestana,
                                      "aria-controls": idPanel, "aria-selected": "false",
                                      tabIndex: -1 }, titulo);
    const panel = crear("div", { role: "tabpanel", id: idPanel, class: "panel-pestana",
                                 "aria-labelledby": idPestana, hidden: true }, contenido);
    const indice = this.pestanas.length;
    pestana.addEventListener("click", () => this.elegir(indice));
    this.lista.append(pestana);
    this.elemento.append(panel);
    this.pestanas.push(pestana);
    this.paneles.push(panel);
    return indice;
  }

  elegir(indice, enfocar = true) {
    this.pestanas.forEach((p, i) => {
      const activa = i === indice;
      p.setAttribute("aria-selected", String(activa));
      p.tabIndex = activa ? 0 : -1;
      this.paneles[i].hidden = !activa;
    });
    this.actual = indice;
    if (enfocar) this.pestanas[indice].focus();
    if (this.alCambiar) this.alCambiar(indice);
  }

  teclas(evento) {
    const total = this.pestanas.length;
    const destino = { ArrowRight: this.actual + 1, ArrowLeft: this.actual - 1,
                      Home: 0, End: total - 1 }[evento.key];
    if (destino === undefined) return;
    evento.preventDefault();
    this.elegir((destino + total) % total);
  }

  get foco() { return this.pestanas[this.actual]; }
}
