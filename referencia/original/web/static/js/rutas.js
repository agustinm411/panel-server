// Rutas del servidor remoto (siempre con "/", sea cual sea el sistema local).

export function unir(carpeta, nombre) {
  return carpeta.endsWith("/") ? carpeta + nombre : `${carpeta}/${nombre}`;
}

// La carpeta que contiene la ruta; "/" si ya es la raíz.
export function padre(ruta) {
  const corte = ruta.replace(/\/+$/, "").lastIndexOf("/");
  return corte <= 0 ? "/" : ruta.slice(0, corte);
}
