//! Comprobar si hay versión nueva de la imagen de un contenedor, y
//! aplicarla. Comprobar no descarga nada; actualizar es el trabajo de una
//! tarea, porque descargar o construir una imagen lleva minutos.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{SystemTime, UNIX_EPOCH};

use nucleo::ResultadoComando;
use nucleo::contenedores::{self as logica, Motor, YA_NO_EXISTE};
use nucleo::rutas;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{docker, error_motor, exigir, fila_de, leer_lista, niega_permiso};
use crate::actualizacion::{self as act, Analisis, Estado, Fuente, Origen, Remotos, cierto};
use crate::docker_hub::Hub;
use crate::error::ErrorRemoto;
use crate::operaciones::{ErrorOperacion, Remoto};

fn inspeccionar(r: &dyn Remoto, motor: &Motor, ids: &[String]) -> Result<Vec<Value>, ErrorOperacion> {
    let resultado = docker(r, &act::cmd_inspeccionar(motor, ids), act::TIEMPO_INSPECCION, None, logica::sin_permiso)?;
    if !resultado.ok() {
        return Err(error_motor("No se pudieron inspeccionar los contenedores", &resultado));
    }
    Ok(act::leer_json(&resultado.stdout))
}

fn indice_imagenes(r: &dyn Remoto, motor: &Motor, contenedores: &[Value]) -> Result<HashMap<String, Value>, ErrorOperacion> {
    let refs = act::refs_a_inspeccionar(contenedores);
    if refs.is_empty() {
        return Ok(HashMap::new());
    }
    // Si alguna etiqueta ya no existe, docker falla pero lista las demás.
    let resultado =
        docker(r, &act::cmd_inspeccionar_imagenes(motor, &refs), act::TIEMPO_INSPECCION, None, logica::sin_permiso)?;
    Ok(act::indexar_imagenes(&act::leer_json(&resultado.stdout)))
}

/// Lo que contestaron los registros sobre las imágenes.
///
/// Docker Hub se consulta desde este equipo; lo que no se pudo (otros
/// registros, imágenes privadas, sin internet aquí), desde el servidor.
fn digests_remotos<'a>(
    r: &dyn Remoto,
    hub: &Hub,
    motor: &Motor,
    analisis: impl Iterator<Item = &'a Analisis>,
) -> Result<Remotos, ErrorOperacion> {
    let refs: Vec<String> = analisis.filter_map(act::consulta_remota).collect::<BTreeSet<_>>().into_iter().collect();
    let mut encontrados = act::consultar_hub(hub, &refs);
    let faltan: Vec<String> = refs.into_iter().filter(|referencia| !encontrados.contains_key(referencia)).collect();
    if !faltan.is_empty() {
        let resultado =
            docker(r, &act::cmd_consultar_registros(motor, &faltan), act::TIEMPO_REGISTROS, None, logica::sin_permiso)?;
        encontrados.extend(act::leer_registros(&resultado.stdout));
    }
    Ok(encontrados)
}

fn estado_de(analisis: &Analisis, remotos: &Remotos) -> Estado {
    act::estado(analisis, act::consulta_remota(analisis).and_then(|consulta| remotos.get(&consulta)))
}

fn resumen_estados(estados: &BTreeMap<String, Estado>) -> String {
    match estados.values().filter(|estado| matches!(estado, Estado::Disponible | Estado::Pendiente)).count() {
        0 => "Ningún contenedor tiene actualizaciones.".to_owned(),
        1 => "1 contenedor tiene actualización.".to_owned(),
        pendientes => format!("{pendientes} contenedores tienen actualización."),
    }
}

/// El estado de actualización de cada contenedor, por su ID de la lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comprobacion {
    pub estados: BTreeMap<String, Estado>,
    pub resumen: String,
}

/// Si hay versión nueva de la imagen de cada contenedor, sin descargar.
pub fn comprobar(r: &dyn Remoto, hub: &Hub, motor: &Motor) -> Result<Comprobacion, ErrorOperacion> {
    exigir(r, motor)?;
    let filas = leer_lista(r, motor)?;
    if filas.is_empty() {
        return Ok(Comprobacion { estados: BTreeMap::new(), resumen: "No hay contenedores.".to_owned() });
    }
    let ids: Vec<String> = filas.iter().map(|fila| fila.id.clone()).collect();
    let contenedores = inspeccionar(r, motor, &ids)?;
    let indice = indice_imagenes(r, motor, &contenedores)?;
    let analisis: Vec<(&str, Analisis)> =
        contenedores.iter().map(|contenedor| (act::texto(contenedor, "Id"), act::analizar(contenedor, &indice))).collect();
    let remotos = digests_remotos(r, hub, motor, analisis.iter().map(|(_, uno)| uno))?;
    // La lista usa el ID corto, y docker inspect el largo.
    let mut estados = BTreeMap::new();
    for corto in ids.iter().filter(|id| !id.is_empty()) {
        for (completo, uno) in &analisis {
            if completo.starts_with(corto.as_str()) {
                estados.insert(corto.clone(), estado_de(uno, &remotos));
            }
        }
    }
    let resumen = resumen_estados(&estados);
    Ok(Comprobacion { estados, resumen })
}

// ---- El plan ----

/// Qué hay que hacer para actualizar un contenedor.
struct Plan {
    contenedor: Value,
    analisis: Analisis,
    remotos: Remotos,
    origen: Origen,
    /// La imagen no se descarga: se construye en el servidor.
    construir: bool,
    /// El archivo Compose donde se puede cambiar la versión.
    editable: Option<String>,
    /// Por qué no se puede cambiar la versión, si no se puede.
    motivo_version: String,
    avisos: Vec<String>,
}

fn no_aplica(mensaje: String) -> ErrorOperacion {
    ErrorOperacion::Validacion(mensaje)
}

fn leer_archivos(r: &dyn Remoto, rutas: &[String]) -> Result<Vec<(String, String)>, ErrorOperacion> {
    let mut textos = Vec::new();
    for ruta in rutas {
        let resultado = docker(r, &act::cmd_leer(ruta), act::TIEMPO_LEER, None, logica::sin_permiso_archivo)?;
        if !resultado.ok() {
            return Err(error_motor(&format!("No se pudo leer {ruta}"), &resultado));
        }
        textos.push((ruta.clone(), resultado.stdout));
    }
    Ok(textos)
}

fn planear(r: &dyn Remoto, hub: &Hub, motor: &Motor, id: &str) -> Result<Plan, ErrorOperacion> {
    let fila = fila_de(leer_lista(r, motor)?, id)?;
    let nombre = &fila.nombre;
    let contenedor = inspeccionar(r, motor, &[id.to_owned()])?
        .into_iter()
        .next()
        .ok_or_else(|| ErrorOperacion::NoExiste(YA_NO_EXISTE.to_owned()))?;
    let analisis = act::analizar(&contenedor, &indice_imagenes(r, motor, std::slice::from_ref(&contenedor))?);
    if analisis.referencia.por_id {
        return Err(no_aplica(format!(
            "El contenedor «{nombre}» se creó a partir del ID de una imagen, sin nombre ni etiqueta: no hay de dónde \
             sacar una versión nueva."
        )));
    }
    let remotos = digests_remotos(r, hub, motor, std::iter::once(&analisis))?;
    let origen = act::origen(&contenedor);
    let construir;
    let (mut editable, mut motivo_version, mut avisos) = (None, String::new(), Vec::new());

    if origen.compose {
        if origen.archivos.is_empty() {
            return Err(no_aplica(format!("No se sabe con qué archivo Compose se creó «{nombre}».")));
        }
        let resultado =
            docker(r, &act::cmd_compose_config(motor, &origen), act::TIEMPO_COMPOSE, None, logica::sin_permiso_compose)?;
        if !resultado.ok() {
            return Err(error_motor(&format!("Docker Compose no pudo leer el proyecto «{}»", origen.proyecto), &resultado));
        }
        let Some(servicio) = act::servicio_config(&resultado.stdout, &origen.servicio) else {
            return Err(no_aplica(format!(
                "El servicio «{}» ya no está en el proyecto «{}».",
                origen.servicio, origen.proyecto
            )));
        };
        construir = servicio.get("build").is_some();
        if construir {
            motivo_version = "La imagen se construye con build:, así que la versión la decide su Dockerfile.".to_owned();
        } else {
            match act::yaml::archivo_editable(&leer_archivos(r, &origen.archivos)?, &origen.servicio) {
                Ok(archivo) => editable = Some(archivo),
                Err(error) => motivo_version = format!("No se puede cambiar la versión desde aquí: {}", error.0),
            }
        }
    } else {
        construir = act::es_local(&analisis, &remotos);
        if construir {
            motivo_version = "La imagen se construyó en el servidor; se reconstruye con la misma etiqueta.".to_owned();
        }
        avisos = act::recrear::argumentos_crear(&contenedor, analisis.imagen_contenedor.as_ref(), &analisis.referencia.texto)
            .map_err(|error| no_aplica(error.0))?
            .avisos;
    }
    Ok(Plan { contenedor, analisis, remotos, origen, construir, editable, motivo_version, avisos })
}

fn describir_plan(plan: &Plan) -> String {
    let (origen, referencia) = (&plan.origen, &plan.analisis.referencia);
    let texto = if origen.compose {
        format!(
            "Servicio «{}» del proyecto Compose «{}» ({}).",
            origen.servicio,
            origen.proyecto,
            origen.archivos.join(", ")
        )
    } else {
        "Contenedor creado con docker run.".to_owned()
    };
    if plan.construir {
        return texto + " Imagen construida en el servidor.";
    }
    let procedencia = match act::fuente(referencia) {
        Fuente::Oficial => "imagen oficial de Docker Hub".to_owned(),
        Fuente::Hub => "imagen de Docker Hub".to_owned(),
        Fuente::Registro => format!("imagen del registro {}", referencia.nombre.split('/').next().unwrap_or_default()),
    };
    format!("{texto} {}: {procedencia}.", referencia.texto)
}

fn en_marcha(contenedor: &Value) -> bool {
    cierto(&contenedor["State"]["Running"])
}

/// Lo que el diálogo de actualizar necesita saber del contenedor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoActualizacion {
    pub nombre: String,
    pub imagen: String,
    pub etiqueta: String,
    /// Es un servicio de un proyecto Compose; si no, se creó con docker run.
    pub compose: bool,
    pub descripcion: String,
    pub estado: Estado,
    /// La imagen se construye en el servidor.
    pub construir: bool,
    /// Un contenedor de docker run también se puede reconstruir desde un
    /// Dockerfile aunque su imagen parezca de un registro: una propia con
    /// «/» en el nombre que nunca se subió no se distingue de una privada.
    pub puede_construir: bool,
    pub cambiar_version: bool,
    pub motivo_version: String,
    pub archivo: String,
    pub versiones: Vec<String>,
    pub avisos: Vec<String>,
    pub en_marcha: bool,
}

pub fn info_actualizacion(r: &dyn Remoto, hub: &Hub, motor: &Motor, id: &str) -> Result<InfoActualizacion, ErrorOperacion> {
    exigir(r, motor)?;
    let plan = planear(r, hub, motor, id)?;
    let referencia = &plan.analisis.referencia;
    let cambiar_version = !plan.construir && plan.motivo_version.is_empty();
    let mut versiones = Vec::new();
    if cambiar_version && act::fuente(referencia) != Fuente::Registro {
        // Sin la lista se puede escribir la versión a mano.
        versiones = hub.etiquetas(&referencia.nombre).unwrap_or_default();
    }
    if !referencia.etiqueta.is_empty() && !versiones.contains(&referencia.etiqueta) {
        versiones.insert(0, referencia.etiqueta.clone());
    }
    Ok(InfoActualizacion {
        nombre: act::nombre_contenedor(&plan.contenedor),
        imagen: referencia.texto.clone(),
        etiqueta: referencia.etiqueta.clone(),
        compose: plan.origen.compose,
        descripcion: describir_plan(&plan),
        estado: estado_de(&plan.analisis, &plan.remotos),
        construir: plan.construir,
        puede_construir: !plan.origen.compose,
        cambiar_version,
        archivo: plan.editable.clone().unwrap_or_default(),
        versiones,
        en_marcha: en_marcha(&plan.contenedor),
        motivo_version: plan.motivo_version,
        avisos: plan.avisos,
    })
}

// ---- Actualizar ----

/// Lo que se eligió en el diálogo de actualizar.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Peticion {
    pub id: String,
    /// La etiqueta nueva; vacía deja la que tiene.
    pub version: String,
    pub dockerfile: String,
    pub contexto: String,
    /// Recrear aunque la imagen no haya cambiado.
    pub forzar: bool,
    /// Solo para docker run: `None` deja lo que se detectó.
    pub construir: Option<bool>,
    pub root: bool,
}

/// La imagen que dejó de usarse tras actualizar, para ofrecer borrarla.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagenAnterior {
    pub id: String,
    pub texto: String,
}

/// Cómo terminó la actualización.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Actualizado {
    pub ok: bool,
    /// Se recreó el contenedor; falso si ya estaba al día.
    pub actualizado: bool,
    pub estado: String,
    /// Falló por permisos sin ser root: se puede repetir como root.
    pub falta_permiso: bool,
    pub imagen_anterior: Option<ImagenAnterior>,
}

/// Una etiqueta de imagen válida: letras, números, «_», «.» y «-», hasta
/// 128 caracteres, sin empezar por «.» ni «-».
fn etiqueta_valida(version: &str) -> bool {
    let permitido = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
    (1..=128).contains(&version.len())
        && version.chars().all(permitido)
        && !version.starts_with(['.', '-'])
}

/// Una actualización ya comprobada, lista para correr como tarea.
pub struct Trabajo {
    motor: Motor,
    plan: Plan,
    nombre: String,
    imagen: String,
    /// Se pidió otra versión que la que tiene.
    cambia: bool,
    construir: bool,
    dockerfile: String,
    contexto: String,
    forzar: bool,
    como_root: bool,
}

/// Comprueba lo que se pidió y deja la actualización lista. El sudo se
/// decide aquí: desde el hilo de la tarea no se puede pedir la contraseña.
pub fn preparar(r: &dyn Remoto, hub: &Hub, motor: &Motor, peticion: Peticion) -> Result<Trabajo, ErrorOperacion> {
    exigir(r, motor)?;
    let plan = planear(r, hub, motor, &peticion.id)?;
    let referencia = &plan.analisis.referencia;
    let de_run = !plan.origen.compose;
    let construir = match peticion.construir {
        Some(elegido) if de_run => elegido,
        _ => plan.construir,
    };

    let version = peticion.version.trim();
    let cambia = !version.is_empty() && version != referencia.etiqueta;
    if cambia {
        if construir || !plan.motivo_version.is_empty() {
            return Err(no_aplica(if plan.motivo_version.is_empty() {
                "La versión de este contenedor no se puede cambiar.".to_owned()
            } else {
                plan.motivo_version
            }));
        }
        if !etiqueta_valida(version) {
            return Err(ErrorOperacion::Validacion(format!(
                "«{version}» no es una versión válida: use letras, números, puntos, guiones y guiones bajos."
            )));
        }
    }
    let imagen = if cambia { act::con_etiqueta(referencia, version) } else { referencia.texto.clone() };
    let dockerfile = peticion.dockerfile.trim().to_owned();
    let mut contexto = peticion.contexto.trim().to_owned();
    if construir && de_run {
        if dockerfile.is_empty() {
            return Err(ErrorOperacion::Validacion("Elija el Dockerfile con el que se construye la imagen.".to_owned()));
        }
        if contexto.is_empty() {
            contexto = match rutas::carpeta_de(&dockerfile) {
                "" => ".".to_owned(),
                carpeta => carpeta.to_owned(),
            };
        }
    }
    let como_root = peticion.root || r.es_root();
    if como_root {
        r.exigir_root()?;
    }
    Ok(Trabajo {
        motor: motor.clone(),
        nombre: act::nombre_contenedor(&plan.contenedor),
        plan,
        imagen,
        cambia,
        construir,
        dockerfile,
        contexto,
        forzar: peticion.forzar,
        como_root,
    })
}

impl Trabajo {
    pub fn titulo(&self) -> String {
        format!("Actualizar el contenedor {}", self.nombre)
    }

    /// El ID de la imagen que el contenedor usa ahora.
    fn anterior(&self) -> &str {
        act::texto(&self.plan.contenedor, "Image")
    }

    fn en_vivo(
        &self,
        r: &dyn Remoto,
        comando: &str,
        tiempo: u64,
        al_llegar: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorOperacion> {
        Ok(r.correr_en_vivo(comando, self.como_root, tiempo, al_llegar)?)
    }

    fn breve(&self, r: &dyn Remoto, comando: &str, entrada: Option<&str>) -> Result<ResultadoComando, ErrorOperacion> {
        Ok(r.correr(comando, self.como_root, entrada, act::TIEMPO_COMPOSE)?)
    }

    fn fallo(&self, estado: String, resultado: Option<&ResultadoComando>, al_llegar: &mut dyn FnMut(&str)) -> Actualizado {
        let mut falta_permiso = false;
        if let Some(resultado) = resultado {
            if !resultado.stderr.trim().is_empty() {
                al_llegar(resultado.stderr.trim());
            }
            falta_permiso = !self.como_root && niega_permiso(resultado);
        }
        Actualizado { ok: false, estado, falta_permiso, ..Actualizado::default() }
    }

    /// El ID de la imagen descargada o construida, y si es la misma que ya
    /// usaba el contenedor.
    fn leer_nueva(&self, r: &dyn Remoto) -> Result<(String, bool), ErrorOperacion> {
        let leida = self.breve(r, &act::cmd_inspeccionar_imagenes(&self.motor, std::slice::from_ref(&self.imagen)), None)?;
        let imagenes = if leida.ok() { act::leer_json(&leida.stdout) } else { Vec::new() };
        let Some(nueva) = imagenes.first() else {
            return Ok((String::new(), false));
        };
        let id = act::texto(nueva, "Id");
        // La huella de la anterior se tomó al planear: con el almacén de
        // containerd, cuando la etiqueta pasa a la nueva, la anterior ya no
        // se puede inspeccionar aunque el contenedor la siga usando.
        let misma = (!id.is_empty() && id == self.anterior())
            || self.plan.analisis.imagen_contenedor.as_ref().is_some_and(|vieja| act::huella(nueva) == act::huella(vieja));
        Ok((id.to_owned(), misma))
    }

    fn al_dia(&self) -> Actualizado {
        Actualizado {
            ok: true,
            estado: format!("«{}» ya estaba al día: la imagen no cambió.", self.nombre),
            ..Actualizado::default()
        }
    }

    fn exito(&self, r: &dyn Remoto, nueva: &str) -> Result<Actualizado, ErrorOperacion> {
        let mut imagen_anterior = None;
        let anterior = self.anterior();
        if !nueva.is_empty() && !anterior.is_empty() && nueva != anterior {
            // Sus etiquetas ahora: la que se actualizó ya no es suya.
            // Si no se puede mirar, la actualización ya está hecha igual:
            // solo no se ofrece borrar la imagen anterior.
            let imagenes = match self.breve(r, &act::cmd_inspeccionar_imagenes(&self.motor, &[anterior.to_owned()]), None) {
                Ok(leida) if leida.ok() => act::leer_json(&leida.stdout),
                _ => Vec::new(),
            };
            if let Some(imagen) = imagenes.first() {
                imagen_anterior = Some(ImagenAnterior { id: anterior.to_owned(), texto: act::describir_imagen(Some(imagen)) });
            }
        }
        Ok(Actualizado {
            ok: true,
            actualizado: true,
            estado: format!("«{}» actualizado a {}.", self.nombre, self.imagen),
            falta_permiso: false,
            imagen_anterior,
        })
    }

    fn que(&self) -> &'static str {
        if self.construir { "construir" } else { "descargar" }
    }

    /// Descarga (o construye) la imagen y recrea el contenedor.
    pub fn correr(&self, r: &dyn Remoto, al_llegar: &mut dyn FnMut(&str)) -> Result<Actualizado, ErrorOperacion> {
        if self.plan.origen.compose { self.de_compose(r, al_llegar) } else { self.de_run(r, al_llegar) }
    }

    fn de_run(&self, r: &dyn Remoto, al_llegar: &mut dyn FnMut(&str)) -> Result<Actualizado, ErrorOperacion> {
        let (motor, nombre, imagen) = (&self.motor, &self.nombre, &self.imagen);
        let resultado = if self.construir {
            al_llegar(&format!("Construyendo {imagen} con {}...", self.dockerfile));
            let comando = act::cmd_construir(motor, imagen, &self.dockerfile, &self.contexto);
            self.en_vivo(r, &comando, act::TIEMPO_DESCARGA, al_llegar)?
        } else {
            al_llegar(&format!("Descargando {imagen}..."));
            self.en_vivo(r, &act::cmd_descargar(motor, imagen), act::TIEMPO_DESCARGA, al_llegar)?
        };
        if !resultado.ok() {
            let estado = format!("No se pudo {} {imagen}. El contenedor «{nombre}» no se tocó.", self.que());
            return Ok(self.fallo(estado, Some(&resultado), al_llegar));
        }
        let (nueva, misma) = self.leer_nueva(r)?;
        if misma && !(self.forzar || self.cambia) {
            return Ok(self.al_dia());
        }

        let vieja = self.plan.analisis.imagen_contenedor.as_ref();
        let creacion = match act::recrear::argumentos_crear(&self.plan.contenedor, vieja, imagen) {
            Ok(creacion) => creacion,
            Err(error) => return Ok(self.fallo(error.0, None, al_llegar)),
        };
        for aviso in &creacion.avisos {
            al_llegar(&format!("Aviso: {aviso}"));
        }
        let segundos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
        let anterior = act::recrear::nombre_anterior(nombre, segundos);
        let comando = act::recrear::cmd_recrear(motor, nombre, &anterior, &creacion, en_marcha(&self.plan.contenedor));
        let resultado = self.en_vivo(r, &comando, act::TIEMPO_RECREAR, al_llegar)?;
        if resultado.ok() {
            return self.exito(r, &nueva);
        }
        let estado = match resultado.estado {
            act::recrear::REC_SIN_DETENER => format!("No se pudo detener «{nombre}»; no se cambió nada."),
            act::recrear::REC_RESTAURADO => format!(
                "No se pudo poner en marcha «{nombre}» con la imagen nueva; el contenedor anterior quedó como estaba."
            ),
            act::recrear::REC_SIN_RESTAURAR => format!(
                "Falló la actualización de «{nombre}» y no se pudo restaurar el contenedor anterior. Revise la lista: \
                 conserva sus datos con otro nombre."
            ),
            _ => format!("No se pudo actualizar «{nombre}»."),
        };
        Ok(self.fallo(estado, Some(&resultado), al_llegar))
    }

    fn restaurar(&self, r: &dyn Remoto, archivo: &str, al_llegar: &mut dyn FnMut(&str)) -> Result<(), ErrorOperacion> {
        if self.cambia {
            al_llegar(&format!("Restaurando {archivo} desde {archivo}.bak..."));
            self.breve(r, &act::cmd_restaurar(archivo), None)?;
        }
        Ok(())
    }

    fn de_compose(&self, r: &dyn Remoto, al_llegar: &mut dyn FnMut(&str)) -> Result<Actualizado, ErrorOperacion> {
        let (motor, imagen, origen) = (&self.motor, &self.imagen, &self.plan.origen);
        let archivo = self.plan.editable.as_deref().unwrap_or_default();

        if self.cambia {
            al_llegar(&format!(
                "Cambiando la imagen de «{}» a {imagen} en {archivo} (copia en {archivo}.bak)...",
                origen.servicio
            ));
            let leido = self.breve(r, &act::cmd_leer(archivo), None)?;
            if !leido.ok() {
                return Ok(self.fallo(format!("No se pudo leer {archivo}."), Some(&leido), al_llegar));
            }
            let texto = match act::yaml::cambiar_imagen(&leido.stdout, &origen.servicio, imagen) {
                Ok(texto) => texto,
                Err(error) => {
                    return Ok(self.fallo(format!("No se puede cambiar la versión: {}", error.0), None, al_llegar));
                }
            };
            let escrito = self.breve(r, &act::cmd_reemplazar(archivo), Some(&texto))?;
            if !escrito.ok() {
                return Ok(self.fallo(format!("No se pudo guardar {archivo}."), Some(&escrito), al_llegar));
            }
            let config = self.breve(r, &act::cmd_compose_config(motor, origen), None)?;
            let aceptado = config.ok()
                && act::servicio_config(&config.stdout, &origen.servicio)
                    .is_some_and(|servicio| servicio["image"].as_str() == Some(imagen.as_str()));
            if !aceptado {
                self.restaurar(r, archivo, al_llegar)?;
                let estado = format!("Docker Compose no aceptó el cambio en {archivo}; se dejó como estaba.");
                return Ok(self.fallo(estado, Some(&config), al_llegar));
            }
        }

        let hecho = self.con_el_archivo_listo(r, archivo, al_llegar);
        if hecho.is_err() && self.cambia {
            // Se cortó a medias con el archivo ya cambiado: no se deja así
            // sin decirlo.
            let sin_conexion = matches!(
                hecho,
                Err(ErrorOperacion::Remoto(
                    ErrorRemoto::SinSesion | ErrorRemoto::ConexionPerdida | ErrorRemoto::ContenedorPerdido(_)
                ))
            );
            if sin_conexion || self.restaurar(r, archivo, al_llegar).is_err() {
                al_llegar(&format!("{archivo} quedó con {imagen}; el contenido anterior está en {archivo}.bak."));
            }
        }
        hecho
    }

    /// Lo que sigue una vez que el archivo Compose dice la imagen que toca.
    fn con_el_archivo_listo(
        &self,
        r: &dyn Remoto,
        archivo: &str,
        al_llegar: &mut dyn FnMut(&str),
    ) -> Result<Actualizado, ErrorOperacion> {
        let (motor, nombre, imagen, origen) = (&self.motor, &self.nombre, &self.imagen, &self.plan.origen);
        let resultado = if self.plan.construir {
            al_llegar(&format!("Reconstruyendo la imagen de «{}»...", origen.servicio));
            self.en_vivo(r, &act::cmd_compose_build(motor, origen), act::TIEMPO_DESCARGA, al_llegar)?
        } else {
            al_llegar(&format!("Descargando {imagen}..."));
            self.en_vivo(r, &act::cmd_compose_pull(motor, origen), act::TIEMPO_DESCARGA, al_llegar)?
        };
        if !resultado.ok() {
            self.restaurar(r, archivo, al_llegar)?;
            let estado = format!("No se pudo {} la imagen. El contenedor «{nombre}» no se tocó.", self.que());
            return Ok(self.fallo(estado, Some(&resultado), al_llegar));
        }

        let (nueva, misma) = self.leer_nueva(r)?;
        if misma && !(self.forzar || self.cambia) {
            return Ok(self.al_dia());
        }

        al_llegar(&format!("Recreando el servicio «{}»...", origen.servicio));
        let resultado = self.en_vivo(r, &act::cmd_compose_up(motor, origen, self.forzar), act::TIEMPO_DESCARGA, al_llegar)?;
        if resultado.ok() {
            return self.exito(r, &nueva);
        }
        if self.cambia {
            self.restaurar(r, archivo, al_llegar)?;
            al_llegar("Volviendo a la versión anterior...");
            self.en_vivo(r, &act::cmd_compose_up(motor, origen, false), act::TIEMPO_DESCARGA, al_llegar)?;
            let estado = format!("No se pudo recrear «{nombre}» con {imagen}; se volvió a la versión anterior.");
            return Ok(self.fallo(estado, Some(&resultado), al_llegar));
        }
        Ok(self.fallo(format!("No se pudo recrear «{nombre}»."), Some(&resultado), al_llegar))
    }
}
