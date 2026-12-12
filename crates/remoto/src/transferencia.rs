//! Subida y bajada de archivos y carpetas por SFTP.
//!
//! SFTP actúa siempre con la identidad del usuario con el que se inició
//! sesión. Lo que haga falta leer como root va por el SFTP de comandos.

use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};

use nucleo::rutas;

use crate::cancelacion::Cancelacion;
use crate::sftp::{ErrorSftp, Sftp};

#[cfg(test)]
mod tests;

/// Avance acumulado de una transferencia, medido en bytes. `informar`
/// recibe los bytes hechos, los totales y el nombre del archivo actual.
pub struct Progreso<'a> {
    total: u64,
    hechos: u64,
    actual: String,
    informar: &'a mut dyn FnMut(u64, u64, &str),
}

impl<'a> Progreso<'a> {
    pub fn nuevo(total: u64, informar: &'a mut dyn FnMut(u64, u64, &str)) -> Self {
        Progreso { total, hechos: 0, actual: String::new(), informar }
    }

    pub fn empezar(&mut self, nombre: &str) {
        self.actual = nombre.to_owned();
        self.avisar(0);
    }

    /// `parcial` es lo transferido del archivo actual, no del total.
    pub fn avisar(&mut self, parcial: u64) {
        (self.informar)(self.hechos + parcial, self.total, &self.actual);
    }

    pub fn terminar(&mut self, tamano: u64) {
        self.hechos += tamano;
        self.avisar(0);
    }
}

fn exigir_seguir(cancelacion: Option<&Cancelacion>) -> Result<(), ErrorSftp> {
    if cancelacion.is_some_and(Cancelacion::cancelada) { Err(ErrorSftp::Cancelada) } else { Ok(()) }
}

// --- Subida ----------------------------------------------------------------------

/// `mkdir` que no falla si la carpeta ya existe.
pub fn crear_carpeta(sftp: &dyn Sftp, remoto: &str) -> Result<(), ErrorSftp> {
    let Err(error) = sftp.crear_carpeta(remoto) else {
        return Ok(());
    };
    // Puede ser que ya exista, que es lo deseado, o que no se haya podido
    // crear. La diferencia la da preguntar qué hay en esa ruta: si no hay
    // nada, el que explica el problema es el error del mkdir (falta de
    // permiso, por ejemplo), no el «no existe» del stat.
    match sftp.stat(remoto) {
        Err(ErrorSftp::ConexionPerdida) => Err(ErrorSftp::ConexionPerdida),
        Err(_) => Err(error),
        Ok(atributos) if atributos.es_carpeta() => Ok(()),
        Ok(_) => Err(ErrorSftp::Otro(format!("{remoto} existe y no es una carpeta"))),
    }
}

/// Crea `destino/partes[0]/partes[1]/…` nivel a nivel y devuelve la ruta.
/// `creadas` recuerda las que ya se crearon en esta subida, para no volver
/// a pedirle al servidor cada carpeta por cada archivo que contiene.
pub fn asegurar_carpeta(
    sftp: &dyn Sftp,
    destino: &str,
    partes: &[String],
    creadas: &mut HashSet<String>,
) -> Result<String, ErrorSftp> {
    let mut carpeta = destino.to_owned();
    for parte in partes {
        carpeta = rutas::unir(&carpeta, parte);
        if !creadas.contains(&carpeta) {
            crear_carpeta(sftp, &carpeta)?;
            creadas.insert(carpeta.clone());
        }
    }
    Ok(carpeta)
}

/// Un archivo de este equipo que se va a subir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivoLocal {
    pub ruta: PathBuf,
    /// Dónde va dentro del destino: carpetas y, al final, el nombre.
    pub partes: Vec<String>,
    pub tamano: u64,
}

/// Lo que se va a subir.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlanSubida {
    pub archivos: Vec<ArchivoLocal>,
    /// Las carpetas, para crearlas aunque estén vacías.
    pub carpetas: Vec<Vec<String>>,
    /// «ruta: motivo» de lo que no se pudo leer.
    pub omitidos: Vec<String>,
    pub total: u64,
}

impl PlanSubida {
    /// Los nombres del primer nivel: lo que puede pisar algo que ya existe.
    pub fn primer_nivel(&self) -> Vec<String> {
        let mut nombres: Vec<String> = Vec::new();
        let primeros = self.carpetas.iter().chain(self.archivos.iter().map(|a| &a.partes)).filter_map(|p| p.first());
        for nombre in primeros {
            if !nombres.contains(nombre) {
                nombres.push(nombre.clone());
            }
        }
        nombres
    }

    pub fn vacio(&self) -> bool {
        self.archivos.is_empty() && self.carpetas.is_empty()
    }

    fn agregar(&mut self, ruta: &Path, partes: Vec<String>) {
        match std::fs::metadata(ruta) {
            Ok(datos) if datos.is_file() => {
                self.total += datos.len();
                self.archivos.push(ArchivoLocal { ruta: ruta.to_owned(), partes, tamano: datos.len() });
            }
            Ok(_) => self.omitidos.push(format!("{}: no es un archivo", partes.join("/"))),
            Err(error) => self.omitidos.push(format!("{}: {}", partes.join("/"), motivo_local(&error))),
        }
    }

    fn recorrer(&mut self, carpeta: &Path, partes: Vec<String>, ancestros: &mut Vec<PathBuf>) {
        let relativa = partes.join("/");
        let real = match carpeta.canonicalize() {
            Ok(real) => real,
            Err(error) => return self.omitidos.push(format!("{relativa}: {}", motivo_local(&error))),
        };
        if ancestros.contains(&real) {
            return self.omitidos.push(format!("{relativa}: el enlace forma un bucle"));
        }
        let entradas = match std::fs::read_dir(carpeta) {
            Ok(entradas) => entradas,
            Err(error) => return self.omitidos.push(format!("{relativa}: {}", motivo_local(&error))),
        };
        self.carpetas.push(partes.clone());
        let mut rutas: Vec<PathBuf> = entradas.filter_map(Result::ok).map(|e| e.path()).collect();
        rutas.sort();
        ancestros.push(real);
        for ruta in rutas {
            let mut dentro = partes.clone();
            dentro.push(nombre_de(&ruta));
            if ruta.is_dir() {
                self.recorrer(&ruta, dentro, ancestros);
            } else {
                self.agregar(&ruta, dentro);
            }
        }
        ancestros.pop();
    }
}

fn nombre_de(ruta: &Path) -> String {
    ruta.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn motivo_local(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "ya no existe".to_owned(),
        std::io::ErrorKind::PermissionDenied => "no se puede leer (falta permiso en este equipo)".to_owned(),
        _ => format!("no se pudo leer ({error})"),
    }
}

/// El plan para subir archivos sueltos.
pub fn plan_de_archivos(rutas: &[PathBuf]) -> PlanSubida {
    let mut plan = PlanSubida::default();
    for ruta in rutas {
        plan.agregar(ruta, vec![nombre_de(ruta)]);
    }
    plan
}

/// El plan para subir una carpeta entera, con las subcarpetas vacías.
pub fn plan_de_carpeta(carpeta: &Path) -> PlanSubida {
    let mut plan = PlanSubida::default();
    plan.recorrer(carpeta, vec![nombre_de(carpeta)], &mut Vec::new());
    plan
}

/// Sube lo del plan dentro de `destino`. Devuelve lo que se omitió porque
/// dejó de poder leerse en este equipo.
pub fn subir(
    sftp: &dyn Sftp,
    plan: &PlanSubida,
    destino: &str,
    cancelacion: Option<&Cancelacion>,
    progreso: &mut Progreso,
) -> Result<Vec<String>, ErrorSftp> {
    let mut creadas = HashSet::new();
    let mut omitidos = Vec::new();
    for partes in &plan.carpetas {
        exigir_seguir(cancelacion)?;
        asegurar_carpeta(sftp, destino, partes, &mut creadas)?;
    }
    for archivo in &plan.archivos {
        exigir_seguir(cancelacion)?;
        let Some((nombre, carpetas)) = archivo.partes.split_last() else {
            continue;
        };
        let carpeta = asegurar_carpeta(sftp, destino, carpetas, &mut creadas)?;
        progreso.empezar(nombre);
        match File::open(&archivo.ruta) {
            Ok(mut origen) => {
                sftp.subir(&mut origen, &rutas::unir(&carpeta, nombre), cancelacion, &mut |hechos| {
                    progreso.avisar(hechos)
                })?;
            }
            Err(error) => omitidos.push(format!("{}: {}", archivo.partes.join("/"), motivo_local(&error))),
        }
        progreso.terminar(archivo.tamano);
    }
    Ok(omitidos)
}

// --- Bajada ----------------------------------------------------------------------

const NO_SIRVE: &str = "el nombre no sirve en este equipo";

/// Si con ese nombre se puede crear algo dentro de una carpeta de este
/// equipo sin salirse de ella. Los nombres vienen del servidor.
pub fn nombre_seguro(nombre: &str, windows: bool) -> Result<(), String> {
    let mal = || Err(NO_SIRVE.to_owned());
    if nombre.is_empty() || nombre == "." || nombre == ".." || nombre.contains(['/', '\0']) {
        return mal();
    }
    if !windows {
        return Ok(());
    }
    if nombre.chars().any(|c| c.is_control() || "<>:\"|?*\\".contains(c)) || nombre.ends_with(['.', ' ']) {
        return mal();
    }
    let base = nombre.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numerado = |prefijo: &str| {
        base.strip_prefix(prefijo).is_some_and(|resto| resto.len() == 1 && resto != "0" && resto.as_bytes()[0].is_ascii_digit())
    };
    if ["CON", "PRN", "AUX", "NUL"].contains(&base.as_str()) || numerado("COM") || numerado("LPT") {
        return mal();
    }
    Ok(())
}

fn nombre_local_seguro(nombre: &str) -> Result<(), String> {
    nombre_seguro(nombre, cfg!(windows))
}

fn error_local(ruta: &Path, error: &std::io::Error) -> ErrorSftp {
    ErrorSftp::Otro(format!("No se pudo crear {}: {error}", ruta.display()))
}

/// Copia rutas del servidor dentro de una carpeta local.
///
/// Devuelve lo que se omitió, como textos «ruta: motivo»: los enlaces
/// rotos, los que llevan a una carpeta que ya se está bajando (un bucle) y
/// los nombres que este equipo no admite.
pub fn descargar(
    sftp: &dyn Sftp,
    rutas: &[String],
    carpeta_local: &Path,
    cancelacion: Option<&Cancelacion>,
    progreso: &mut Progreso,
) -> Result<Vec<String>, ErrorSftp> {
    let mut omitidos = Vec::new();
    for ruta in rutas {
        exigir_seguir(cancelacion)?;
        let nombre = rutas::nombre(ruta);
        if let Err(motivo) = nombre_local_seguro(nombre) {
            omitidos.push(format!("{ruta}: {motivo}"));
            continue;
        }
        let destino = carpeta_local.join(nombre);
        let atributos = sftp.stat(ruta)?;
        if !atributos.es_carpeta() && !atributos.es_archivo() {
            omitidos.push(format!("{ruta}: {ESPECIAL}"));
            continue;
        }
        if atributos.es_carpeta() {
            let mut ancestros = vec![sftp.normalizar(ruta)?];
            descargar_carpeta(sftp, ruta, &destino, cancelacion, progreso, &mut ancestros, &mut omitidos)?;
        } else {
            descargar_archivo(sftp, ruta, &destino, cancelacion, progreso)?;
        }
    }
    Ok(omitidos)
}

const ESPECIAL: &str = "no es un archivo ni una carpeta";

fn descargar_archivo(
    sftp: &dyn Sftp,
    remoto: &str,
    local: &Path,
    cancelacion: Option<&Cancelacion>,
    progreso: &mut Progreso,
) -> Result<(), ErrorSftp> {
    let tamano = sftp.stat(remoto)?.tamano;
    progreso.empezar(rutas::nombre(remoto));
    let mut destino = File::create(local).map_err(|e| error_local(local, &e))?;
    sftp.bajar(remoto, &mut destino, cancelacion, &mut |hechos| progreso.avisar(hechos))?;
    progreso.terminar(tamano);
    Ok(())
}

/// Baja una carpeta entera, siguiendo los enlaces como `tar -h`.
///
/// El listado describe cada enlace como enlace, no como lo que hay del
/// otro lado, así que hay que preguntarlo. `ancestros` son las rutas
/// reales de las carpetas que contienen a esta: un enlace hacia una de
/// ellas no se sigue, porque no terminaría nunca.
fn descargar_carpeta(
    sftp: &dyn Sftp,
    remoto: &str,
    local: &Path,
    cancelacion: Option<&Cancelacion>,
    progreso: &mut Progreso,
    ancestros: &mut Vec<String>,
    omitidos: &mut Vec<String>,
) -> Result<(), ErrorSftp> {
    std::fs::create_dir_all(local).map_err(|e| error_local(local, &e))?;
    let mut entradas = sftp.listar(remoto)?;
    entradas.sort_by(|a, b| a.nombre.cmp(&b.nombre));
    for entrada in entradas {
        exigir_seguir(cancelacion)?;
        let origen = rutas::unir(remoto, &entrada.nombre);
        if let Err(motivo) = nombre_local_seguro(&entrada.nombre) {
            omitidos.push(format!("{origen}: {motivo}"));
            continue;
        }
        let destino = local.join(&entrada.nombre);
        let mut es_carpeta = entrada.es_carpeta();
        // Un dispositivo, una tubería o un zócalo: leerlo no termina o falla.
        let mut es_especial = !es_carpeta && !entrada.es_archivo() && !entrada.es_enlace();
        let mut real = rutas::unir(ancestros.last().map_or("/", String::as_str), &entrada.nombre);
        if entrada.es_enlace() {
            es_carpeta = match sftp.stat(&origen) {
                Ok(atributos) => {
                    es_especial = !atributos.es_carpeta() && !atributos.es_archivo();
                    atributos.es_carpeta()
                }
                Err(error @ (ErrorSftp::SinPermiso(_) | ErrorSftp::ConexionPerdida | ErrorSftp::Cancelada)) => {
                    return Err(error);
                }
                // Roto, o un enlace que se apunta a sí mismo.
                Err(_) => {
                    omitidos.push(format!("{origen}: el enlace no lleva a nada"));
                    continue;
                }
            };
            if es_carpeta {
                real = sftp.normalizar(&origen)?;
                if ancestros.contains(&real) {
                    omitidos.push(format!("{origen}: el enlace forma un bucle"));
                    continue;
                }
            }
        }
        if es_especial {
            omitidos.push(format!("{origen}: {ESPECIAL}"));
            continue;
        }
        if es_carpeta {
            ancestros.push(real);
            descargar_carpeta(sftp, &origen, &destino, cancelacion, progreso, ancestros, omitidos)?;
            ancestros.pop();
        } else {
            descargar_archivo(sftp, &origen, &destino, cancelacion, progreso)?;
        }
    }
    Ok(())
}
