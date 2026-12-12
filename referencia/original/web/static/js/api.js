// Comunicación con el servidor y estado compartido de la página.
//
// Toda petición que cambia algo lleva el token CSRF en una cabecera; el
// servidor la rechaza sin él. Los errores llegan como ErrorApi, con el
// mensaje para mostrar y un código para decidir qué hacer.

export const sesion = {
  usuario: null,
  csrf: "",
  local: false,
  conexion: null,   // {descripcion, activa, root, usuario_remoto, contenedor}
};

export class ErrorApi extends Error {
  constructor(estado, datos) {
    super((datos && datos.error) || `Error ${estado}`);
    this.estado = estado;
    this.codigo = (datos && datos.codigo) || "error";
    this.datos = datos || {};
  }
}

// Quien quiera enterarse de que la sesión web venció (para volver a la
// pantalla de entrada) se registra aquí.
const oyentesSinSesion = [];
export function alPerderSesion(funcion) {
  oyentesSinSesion.push(funcion);
}

function revisar(error) {
  if (error.codigo === "sin_sesion") {
    oyentesSinSesion.forEach((f) => f(error));
  }
  if (error.codigo === "conexion_perdida" && sesion.conexion) {
    sesion.conexion = { ...sesion.conexion, activa: false, root: false };
  }
  return error;
}

async function leerRespuesta(respuesta) {
  let datos = null;
  try {
    datos = await respuesta.json();
  } catch {
    datos = null;
  }
  if (!respuesta.ok) {
    throw revisar(new ErrorApi(respuesta.status, datos));
  }
  return datos;
}

export async function pedir(metodo, ruta, cuerpo) {
  const opciones = { method: metodo, headers: {}, credentials: "same-origin" };
  if (metodo !== "GET") {
    opciones.headers["X-CSRF-Token"] = sesion.csrf;
  }
  if (cuerpo instanceof FormData) {
    opciones.body = cuerpo;
  } else if (cuerpo !== undefined) {
    opciones.headers["Content-Type"] = "application/json";
    opciones.body = JSON.stringify(cuerpo);
  }
  let respuesta;
  try {
    respuesta = await fetch(ruta, opciones);
  } catch {
    throw new ErrorApi(0, {
      error: "No se pudo contactar con el servidor web. Compruebe que siga en marcha.",
      codigo: "red",
    });
  }
  return leerRespuesta(respuesta);
}

export const obtener = (ruta) => pedir("GET", ruta);
export const enviar = (ruta, cuerpo) => pedir("POST", ruta, cuerpo ?? {});

// Subida con avance. fetch no informa cuánto se lleva enviado, así que se
// usa XMLHttpRequest. Devuelve {promesa, cancelar}.
export function subirConAvance(ruta, formulario, alAvanzar) {
  const xhr = new XMLHttpRequest();
  const promesa = new Promise((resolver, rechazar) => {
    xhr.open("POST", ruta);
    xhr.setRequestHeader("X-CSRF-Token", sesion.csrf);
    xhr.responseType = "json";
    xhr.upload.addEventListener("progress", (e) => {
      if (e.lengthComputable) alAvanzar(e.loaded, e.total);
    });
    xhr.addEventListener("load", () => {
      if (xhr.status >= 200 && xhr.status < 300) {
        resolver(xhr.response);
      } else {
        rechazar(revisar(new ErrorApi(xhr.status, xhr.response)));
      }
    });
    xhr.addEventListener("error", () => rechazar(new ErrorApi(0, {
      error: "Se interrumpió la comunicación con el servidor web.",
      codigo: "red",
    })));
    xhr.addEventListener("abort", () => rechazar(new ErrorApi(0, {
      error: "Transferencia cancelada.", codigo: "cancelada",
    })));
    xhr.send(formulario);
  });
  return { promesa, cancelar: () => xhr.abort() };
}

export function consulta(parametros) {
  const busqueda = new URLSearchParams();
  for (const [clave, valor] of Object.entries(parametros)) {
    if (Array.isArray(valor)) valor.forEach((v) => busqueda.append(clave, v));
    else if (valor !== undefined && valor !== null) busqueda.append(clave, valor);
  }
  return busqueda.toString();
}

// Baja una descarga preparada por el servidor (ver web/sesiones.Descargas)
// con un enlace normal: así el navegador la guarda sin cargarla en memoria.
export function descargar(token, nombre) {
  const enlace = document.createElement("a");
  enlace.href = `/api/archivos/descarga/${encodeURIComponent(token)}`;
  enlace.download = nombre;
  document.body.appendChild(enlace);
  enlace.click();
  enlace.remove();
}
