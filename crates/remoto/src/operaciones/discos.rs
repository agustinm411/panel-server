//! Administración de discos.
//!
//! - La lista es una consulta corta y sin root.
//! - Reconocer cambios, montar y desmontar van como root y terminan en
//!   segundos.
//! - Ampliar y formatear son trabajos largos: se preparan aquí y la interfaz
//!   los corre como tarea en segundo plano, viendo la salida en vivo.
//!
//! Antes de montar, desmontar, ampliar o formatear se vuelve a leer el estado
//! de los discos: lo que diga la interfaz solo indica qué dispositivo se
//! eligió. Al formatear, además, tiene que coincidir con lo que mostró.

use nucleo::ResultadoComando;
use nucleo::discos::planes::{self, Visto};
use nucleo::discos::{self as logica, Fila, Lectura, fstab};

use super::{ErrorOperacion, Remoto, motivo};
use crate::error::ErrorRemoto;

fn fuera_de_contenedor(r: &dyn Remoto) -> Result<(), ErrorOperacion> {
    match r.nombre_contenedor() {
        Some(nombre) => Err(ErrorOperacion::EnContenedor(logica::aviso_contenedor(&nombre))),
        None => Ok(()),
    }
}

fn leer(r: &dyn Remoto) -> Result<Lectura, ErrorOperacion> {
    let resultado = r.correr(logica::COMANDO, false, None, logica::TIEMPO)?;
    let lectura = logica::leer(&resultado.stdout);
    if lectura.lsblk_falla {
        let detalle = if !lectura.lsblk.is_empty() {
            lectura.lsblk
        } else if resultado.stdout.contains("==LSBLK==") {
            "lsblk no devolvió ningún disco.".to_owned()
        } else {
            resultado.mensaje()
        };
        let mut mensaje = "No se pudo leer la lista de discos (lsblk).".to_owned();
        if !detalle.is_empty() {
            mensaje.push(' ');
            mensaje.push_str(&detalle);
        }
        return Err(ErrorOperacion::fallo(mensaje));
    }
    Ok(lectura)
}

fn validar<T>(resultado: Result<T, String>) -> Result<T, ErrorOperacion> {
    resultado.map_err(ErrorOperacion::Validacion)
}

/// Lo que se escribe termina siempre en salto de línea: sin él, la próxima
/// línea que alguien agregue queda pegada a la última.
fn escribir_fstab(r: &dyn Remoto, texto: &str) -> Result<ResultadoComando, ErrorRemoto> {
    let completo = if texto.is_empty() || texto.ends_with('\n') { texto.to_owned() } else { format!("{texto}\n") };
    r.correr(fstab::ESCRIBIR_FSTAB, true, Some(&completo), logica::TIEMPO)
}

fn junto(resultado: &ResultadoComando) -> String {
    format!("{}{}", resultado.stdout, resultado.stderr)
}

fn salida_de(comando: &str, resultado: &ResultadoComando) -> String {
    let texto = junto(resultado);
    let texto = texto.trim();
    if texto.is_empty() { format!("$ {comando}") } else { format!("$ {comando}\n{texto}") }
}

// --- Lista y reconocer cambios -------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lista {
    /// Por qué no hay filas, cuando se trabaja dentro de un contenedor.
    pub aviso: Option<String>,
    pub filas: Vec<Fila>,
}

pub fn listar(r: &dyn Remoto) -> Result<Lista, ErrorOperacion> {
    if let Some(nombre) = r.nombre_contenedor() {
        return Ok(Lista { aviso: Some(logica::aviso_contenedor(&nombre)), filas: Vec::new() });
    }
    Ok(Lista { aviso: None, filas: leer(r)?.filas })
}

/// Una operación corta que salió bien.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hecho {
    pub mensaje: String,
    /// Lo que se ejecutó y lo que respondió el servidor.
    pub salida: String,
    /// Los discos, vueltos a leer.
    pub filas: Vec<Fila>,
}

pub fn reconocer(r: &dyn Remoto) -> Result<Hecho, ErrorOperacion> {
    fuera_de_contenedor(r)?;
    r.exigir_root()?;
    let antes = leer(r)?;
    let resultado = r.correr(logica::RECONOCER, true, None, logica::TIEMPO_RECONOCER)?;
    let despues = leer(r)?;
    let cambios = logica::diferencias(&antes.filas, &despues.filas);
    let mensaje = if cambios.is_empty() {
        "No cambió ningún disco. Si acaba de agrandarlo en la consola, espere unos segundos y vuelva a intentarlo."
            .to_owned()
    } else {
        format!(
            "Cambios: {}. Para usar el espacio nuevo, elija la partición y pulse Ampliar.",
            cambios.join("; ")
        )
    };
    Ok(Hecho { mensaje, salida: junto(&resultado).trim().to_owned(), filas: despues.filas })
}

/// Lo que se va a hacer, para mostrarlo antes de confirmar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VistaPrevia {
    pub titulo: String,
    pub comandos: Vec<String>,
    pub avisos: Vec<String>,
}

// --- Trabajos largos -------------------------------------------------------------

/// Cómo terminó un trabajo largo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Final {
    pub ok: bool,
    /// Para anunciar y para la barra de estado.
    pub estado: String,
    /// Para encabezar la salida.
    pub encabezado: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Clase {
    Ampliar,
    Formatear { ruta: String, fs: String },
}

/// Un trabajo largo ya comprobado, listo para correr como tarea.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trabajo {
    pub titulo: String,
    guion: String,
    /// El fstab nuevo y las líneas que se le quitan, si hay que tocarlo antes.
    fstab: Option<(String, Vec<String>)>,
    clase: Clase,
}

impl Trabajo {
    pub fn correr(self, r: &dyn Remoto, al_llegar: &mut dyn FnMut(&str)) -> Result<Final, ErrorRemoto> {
        let titulo = &self.titulo;
        // El fstab primero: si no se puede corregir, no se formatea y la
        // línea sigue apuntando a un disco que existe.
        if let Some((texto, quitadas)) = &self.fstab {
            al_llegar(&format!(">> Quitar de /etc/fstab: {}", quitadas.join(" | ")));
            let resultado = escribir_fstab(r, texto)?;
            junto(&resultado).lines().for_each(&mut *al_llegar);
            if !resultado.ok() {
                return Ok(Final {
                    ok: false,
                    estado: format!("{titulo}: falló."),
                    encabezado: "No se pudo quitar el dispositivo de /etc/fstab, así que no se formateó. La salida \
                                 dice por qué."
                        .to_owned(),
                });
            }
        }
        let resultado = r.correr_en_vivo(&self.guion, true, logica::TIEMPO_AMPLIAR, al_llegar)?;
        let (estado, encabezado) = match (&self.clase, resultado.ok()) {
            (Clase::Ampliar, true) => (format!("{titulo}: terminada."), "El disco se amplió correctamente.".to_owned()),
            (Clase::Ampliar, false) => (
                format!("{titulo}: falló."),
                format!("La ampliación falló (código {}). La salida dice por qué.", resultado.estado),
            ),
            (Clase::Formatear { ruta, fs }, true) => (
                format!("{titulo}: terminado."),
                format!("{ruta} quedó formateado como {fs}. Para usarlo, elíjalo y pulse Montar."),
            ),
            (Clase::Formatear { .. }, false) => (
                format!("{titulo}: falló."),
                format!("El formateo falló (código {}). La salida dice por qué.", resultado.estado),
            ),
        };
        Ok(Final { ok: resultado.ok(), estado, encabezado })
    }
}

// --- Ampliar ---------------------------------------------------------------------

fn plan_ampliar(r: &dyn Remoto, dispositivo: &str) -> Result<(Fila, Vec<planes::Paso>, Vec<String>), ErrorOperacion> {
    let lectura = leer(r)?;
    let fila = validar(logica::buscar(&lectura, dispositivo))?;
    let (pasos, avisos) = validar(planes::plan_ampliar(fila, &lectura.herramientas))?;
    Ok((fila.clone(), pasos, avisos))
}

pub fn vista_previa_ampliar(r: &dyn Remoto, dispositivo: &str) -> Result<VistaPrevia, ErrorOperacion> {
    fuera_de_contenedor(r)?;
    let (fila, pasos, avisos) = plan_ampliar(r, dispositivo)?;
    Ok(VistaPrevia {
        titulo: format!("Ampliar {}", fila.ruta),
        comandos: pasos.into_iter().map(|paso| paso.comando).collect(),
        avisos,
    })
}

/// Lee, valida y exige root: lo que devuelve ya se puede lanzar.
pub fn preparar_ampliar(r: &dyn Remoto, dispositivo: &str) -> Result<Trabajo, ErrorOperacion> {
    fuera_de_contenedor(r)?;
    let (fila, pasos, _) = plan_ampliar(r, dispositivo)?;
    r.exigir_root()?;
    Ok(Trabajo {
        titulo: format!("Ampliación de {}", fila.ruta),
        guion: planes::guion(&pasos),
        fstab: None,
        clase: Clase::Ampliar,
    })
}

// --- Montar ----------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DatosMontar {
    pub dispositivo: String,
    pub punto: String,
    pub solo_lectura: bool,
    pub al_arrancar: bool,
}

struct Montaje {
    lectura: Lectura,
    fila: Fila,
    punto: String,
    plan: planes::PlanMontar,
}

fn preparar_montar(r: &dyn Remoto, datos: &DatosMontar) -> Result<Montaje, ErrorOperacion> {
    let lectura = leer(r)?;
    let fila = validar(logica::buscar(&lectura, &datos.dispositivo))?.clone();
    let punto = validar(planes::validar_punto(&datos.punto))?;
    let estado = r.correr(&planes::comprobar_punto(&punto), false, None, logica::TIEMPO)?.stdout;
    let plan =
        validar(planes::plan_montar(&fila, &punto, datos.solo_lectura, datos.al_arrancar, &lectura, &estado))?;
    Ok(Montaje { lectura, fila, punto, plan })
}

pub fn vista_previa_montar(r: &dyn Remoto, datos: &DatosMontar) -> Result<VistaPrevia, ErrorOperacion> {
    fuera_de_contenedor(r)?;
    let Montaje { fila, punto, plan, .. } = preparar_montar(r, datos)?;
    let mut comandos = plan.comandos;
    if let Some(linea) = plan.linea {
        comandos.push(format!("# Línea nueva en /etc/fstab:\n{linea}"));
    }
    Ok(VistaPrevia { titulo: format!("Montar {} en {punto}", fila.ruta), comandos, avisos: plan.avisos })
}

pub fn montar(r: &dyn Remoto, datos: &DatosMontar) -> Result<Hecho, ErrorOperacion> {
    fuera_de_contenedor(r)?;
    r.exigir_root()?;
    let Montaje { lectura, fila, punto, plan } = preparar_montar(r, datos)?;

    let mut salida = Vec::new();
    for comando in &plan.comandos {
        let resultado = r.correr(comando, true, None, logica::TIEMPO)?;
        salida.push(salida_de(comando, &resultado));
        if !resultado.ok() {
            return Err(ErrorOperacion::Fallo {
                mensaje: format!("No se pudo montar {}: {}", fila.ruta, motivo(&resultado)),
                salida: salida.join("\n"),
            });
        }
    }

    let mut mensaje = format!("{} quedó montado en {punto}.", fila.ruta);
    if let Some(linea) = &plan.linea {
        let resultado = escribir_fstab(r, &fstab::agregar(&lectura.fstab, linea))?;
        salida.push(salida_de(&format!("Agregar a /etc/fstab: {linea}"), &resultado));
        if resultado.ok() {
            mensaje.push_str(" Se montará también al arrancar.");
        } else {
            mensaje.push_str(&format!(
                " Pero no se pudo agregar a /etc/fstab, así que no se montará al arrancar: {}",
                motivo(&resultado)
            ));
        }
    }
    Ok(Hecho { mensaje, salida: salida.join("\n"), filas: leer(r)?.filas })
}

// --- Desmontar -------------------------------------------------------------------

pub fn desmontar(r: &dyn Remoto, dispositivo: &str, quitar_fstab: bool) -> Result<Hecho, ErrorOperacion> {
    fuera_de_contenedor(r)?;
    r.exigir_root()?;
    let lectura = leer(r)?;
    let fila = validar(logica::buscar(&lectura, dispositivo))?;
    let comando = validar(planes::comando_desmontar(fila))?;
    let punto = &fila.punto;

    let resultado = r.correr(&comando, true, None, logica::TIEMPO)?;
    let mut salida = vec![salida_de(&comando, &resultado)];
    if !resultado.ok() {
        let mut mensaje = format!("No se pudo desmontar {punto}: {}", motivo(&resultado));
        if planes::ocupado(&resultado) {
            let procesos = r.correr(&planes::comando_ocupado(punto), true, None, logica::TIEMPO)?.stdout;
            let procesos = procesos.trim();
            mensaje = format!(
                "No se pudo desmontar {punto}: está en uso. Cierre los programas que lo usan y vuelva a intentarlo."
            );
            if !procesos.is_empty() {
                mensaje.push_str(&format!("\n\nLo están usando:\n{procesos}"));
                salida.push(procesos.to_owned());
            }
        }
        return Err(ErrorOperacion::Fallo { mensaje, salida: salida.join("\n") });
    }

    let mut mensaje = format!("{punto} quedó desmontado.");
    if quitar_fstab {
        let (nuevo, quitadas) = fstab::quitar(&lectura.fstab, fila, punto);
        if quitadas.is_empty() {
            mensaje.push_str(" No figuraba en /etc/fstab.");
        } else {
            let resultado = escribir_fstab(r, &nuevo)?;
            salida.push(salida_de(&format!("Quitar de /etc/fstab: {}", quitadas.join(" | ")), &resultado));
            if resultado.ok() {
                mensaje.push_str(" Se quitó de /etc/fstab.");
            } else {
                mensaje.push_str(&format!(" Pero no se pudo quitar de /etc/fstab: {}", motivo(&resultado)));
            }
        }
    }
    Ok(Hecho { mensaje, salida: salida.join("\n"), filas: leer(r)?.filas })
}

// --- Formatear -------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatosFormatear {
    pub dispositivo: String,
    pub fs: String,
    pub etiqueta: String,
    /// Lo que la persona escribió para confirmar: el nombre del dispositivo.
    pub confirmacion: String,
    /// Lo que la interfaz mostraba del dispositivo al elegirlo.
    pub visto: Visto,
}

fn plan_formatear(r: &dyn Remoto, datos: &DatosFormatear) -> Result<(Fila, planes::PlanFormatear), ErrorOperacion> {
    let lectura = leer(r)?;
    let fila = validar(logica::buscar(&lectura, &datos.dispositivo))?;
    let plan = validar(planes::plan_formatear(
        fila,
        &datos.fs,
        &datos.etiqueta,
        &datos.confirmacion,
        &datos.visto,
        &lectura,
    ))?;
    Ok((fila.clone(), plan))
}

pub fn vista_previa_formatear(r: &dyn Remoto, datos: &DatosFormatear) -> Result<VistaPrevia, ErrorOperacion> {
    fuera_de_contenedor(r)?;
    let (fila, plan) = plan_formatear(r, datos)?;
    let mut comandos = Vec::new();
    if !plan.quitadas.is_empty() {
        comandos.push("# Líneas que se quitan de /etc/fstab:".to_owned());
        comandos.extend(plan.quitadas);
    }
    comandos.extend(plan.pasos.into_iter().map(|paso| paso.comando));
    Ok(VistaPrevia { titulo: format!("Formatear {} como {}", fila.ruta, datos.fs), comandos, avisos: plan.avisos })
}

/// Lee, valida y exige root: lo que devuelve ya se puede lanzar.
pub fn preparar_formatear(r: &dyn Remoto, datos: &DatosFormatear) -> Result<Trabajo, ErrorOperacion> {
    fuera_de_contenedor(r)?;
    let (fila, plan) = plan_formatear(r, datos)?;
    r.exigir_root()?;
    Ok(Trabajo {
        titulo: format!("Formateo de {}", fila.ruta),
        guion: planes::guion(&plan.pasos),
        fstab: plan.fstab.map(|texto| (texto, plan.quitadas)),
        clase: Clase::Formatear { ruta: fila.ruta, fs: datos.fs.clone() },
    })
}

#[cfg(test)]
mod tests;
