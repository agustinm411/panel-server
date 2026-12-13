//! El correo: leer la configuración de Postfix y Dovecot, revisar qué
//! cambiaría, aplicarlo y obtener el certificado.
//!
//! Qué se cambia y cómo se lee es de `nucleo::correo`; aquí está el orden
//! en que se le pide al servidor. Todo va como root. Antes de cada cosa se
//! vuelve a leer el servidor: lo que se aplica siempre parte de lo que el
//! servidor tiene de verdad.
//!
//! Las contraseñas (relays, credenciales del proveedor DNS) solo viajan
//! por la entrada de los comandos: nunca en una orden ni en lo que se
//! informa.

use std::cell::RefCell;

use nucleo::ResultadoComando;
use nucleo::correo::certificados::{self, CRON, DIR_LETSENCRYPT, MARCA_CRON, TIEMPO_CERTBOT, TIEMPO_PUERTO80};
use nucleo::correo::estado::{EnContenedor, Estado, TIEMPO_DETECCION, TIEMPO_PASO, cmd_estado};
use nucleo::correo::lectura::leer_valores;
use nucleo::correo::plan::{self, Certbot, Plan, TareaCron, cmd_crear_archivo};
use nucleo::correo::validacion::{ErrorCampo, validar};
use nucleo::correo::valores::Valores;
use nucleo::shell::citar;

use super::{ErrorOperacion, Remoto};
use crate::cancelacion::Cancelacion;
use crate::error::ErrorRemoto;

/// El grupo de las tareas del correo: de a una por vez.
pub const GRUPO: &str = "correo";
pub const TITULO_APLICAR: &str = "Aplicar la configuración del correo";
pub const TITULO_CERTIFICADO: &str = "Obtener el certificado";

/// Lo que hay en el servidor, y los valores de cada campo según eso.
#[derive(Debug, Clone)]
pub struct Leido {
    pub estado: Estado,
    pub valores: Valores,
}

fn en_contenedor(r: &dyn Remoto) -> Option<EnContenedor> {
    r.contenedor().map(|c| EnContenedor { id: c.id, nombre: c.nombre, docker: c.docker, sudo: c.sudo })
}

/// Lee la configuración del correo.
pub fn leer(r: &dyn Remoto) -> Result<Leido, ErrorOperacion> {
    r.exigir_root()?;
    let mut salida = r.correr(&cmd_estado(), true, None, TIEMPO_DETECCION)?;
    let mut estado = Estado::leer(&salida.stdout, en_contenedor(r));
    // Lo leído trae las tablas con contraseñas: no queda en memoria.
    nucleo::secreto::borrar(&mut salida.stdout);
    if let Some(mensaje) = estado.sin_servicios() {
        return Err(ErrorOperacion::Validacion(mensaje));
    }
    completar_servidor(r, &mut estado)?;
    let valores = leer_valores(&estado);
    Ok(Leido { estado, valores })
}

/// Corre en el servidor (fuera del contenedor) algo de solo mirar, con lo
/// que hace falta para usar Docker: root, salvo dentro de un contenedor
/// cuando Docker no necesita sudo.
///
/// Mirar el puerto 80 o los contenedores puede fallar (no hay Docker, no
/// hay permiso): eso no impide configurar el correo, y da `None`.
fn mirar_servidor(r: &dyn Remoto, estado: &Estado, comando: &str, tiempo: u64) -> Result<Option<ResultadoComando>, ErrorRemoto> {
    let como_root = estado.contenedor.as_ref().is_none_or(|c| c.sudo);
    tolerar(r.correr_en_servidor(comando, como_root, None, tiempo))
}

/// Un fallo al mirar algo accesorio da `None`; que se caiga la conexión, no.
fn tolerar(resultado: Result<ResultadoComando, ErrorRemoto>) -> Result<Option<ResultadoComando>, ErrorRemoto> {
    match resultado {
        Ok(resultado) => Ok(Some(resultado)),
        Err(error @ (ErrorRemoto::ConexionPerdida | ErrorRemoto::SinSesion | ErrorRemoto::Cancelada)) => Err(error),
        Err(_) => Ok(None),
    }
}

/// Agrega lo que se ve desde el servidor: el puerto 80 y Nginx Proxy
/// Manager.
fn completar_servidor(r: &dyn Remoto, estado: &mut Estado) -> Result<(), ErrorRemoto> {
    let docker = estado.contenedor.as_ref().map_or("docker".to_owned(), |c| c.docker.clone());
    let salida = |resultado: Option<ResultadoComando>| resultado.map(|r| r.stdout).unwrap_or_default();

    let id = estado.contenedor.as_ref().map(|c| c.id.clone());
    let puerto = salida(mirar_servidor(r, estado, &certificados::cmd_puerto80(&docker, id.as_deref()), TIEMPO_PUERTO80)?);
    estado.puerto80 = certificados::leer_puerto80(&puerto);
    let Some(npm) = estado.puerto80.npm.clone() else { return Ok(()) };

    let montajes = certificados::leer_montajes(&salida(mirar_servidor(r, estado, &certificados::cmd_montajes(&docker, &npm), TIEMPO_PASO)?));
    let Some(origen) = certificados::origen_de(&montajes, DIR_LETSENCRYPT) else {
        estado.aviso_npm = format!(
            "No se encontró la carpeta de certificados de Nginx Proxy Manager (el volumen montado en {DIR_LETSENCRYPT} del contenedor «{npm}»)."
        );
        return Ok(());
    };
    let mut carpeta = origen.clone();
    if let Some(contenedor) = estado.contenedor.clone() {
        let propios = certificados::leer_montajes(&salida(mirar_servidor(r, estado, &certificados::cmd_montajes(&docker, &contenedor.id), TIEMPO_PASO)?));
        match certificados::ruta_dentro(&propios, &origen) {
            Some(dentro) => carpeta = dentro,
            None => {
                estado.aviso_npm = format!(
                    "El contenedor «{}» no ve los certificados de Nginx Proxy Manager. Monte en él la carpeta {origen} del servidor (por ejemplo en /etc/npm-letsencrypt, solo lectura) y vuelva a leer la configuración.",
                    contenedor.nombre
                );
                return Ok(());
            }
        }
    }
    let Some(listado) = tolerar(r.correr(&certificados::cmd_listar_certificados(&carpeta), true, None, TIEMPO_PASO))? else {
        estado.aviso_npm = "No se pudieron leer los certificados de Nginx Proxy Manager.".to_owned();
        return Ok(());
    };
    estado.certs_npm = certificados::leer_certificados(&listado.stdout);
    if estado.certs_npm.is_empty() {
        estado.aviso_npm = "Nginx Proxy Manager todavía no tiene certificados de Let's Encrypt.".to_owned();
    }
    Ok(())
}

// --- Revisar ---------------------------------------------------------------

/// Qué pasaría al aplicar los valores del formulario.
#[derive(Debug)]
pub enum Revision {
    /// Hay algo mal en los valores.
    Errores(Vec<ErrorCampo>),
    /// La configuración del servidor ya es esa.
    Vacio,
    Cambios {
        /// La vista previa de lo que cambia.
        texto: String,
        avisos: Vec<String>,
        trabajo: Box<Trabajo>,
    },
}

/// Vuelve a leer el servidor y calcula qué cambia con los valores
/// `recibidos` del formulario.
pub fn revisar(r: &dyn Remoto, recibidos: &Valores) -> Result<Revision, ErrorOperacion> {
    let Leido { estado, valores: actuales } = leer(r)?;
    let nuevos = actuales.con(recibidos);

    let caida: RefCell<Option<ErrorRemoto>> = RefCell::new(None);
    let existe = |ruta: &str| match r.correr(&format!("test -r {}", citar(ruta)), true, None, TIEMPO_PASO) {
        Ok(resultado) => resultado.ok(),
        Err(error) => {
            caida.borrow_mut().get_or_insert(error);
            false
        }
    };
    let errores = validar(&estado, &nuevos, &existe);
    if let Some(error) = caida.into_inner() {
        return Err(error.into());
    }
    if !errores.is_empty() {
        return Ok(Revision::Errores(errores));
    }
    let plan = plan::planificar(&estado, &actuales, &nuevos);
    if plan.vacio() {
        return Ok(Revision::Vacio);
    }
    let (partes, avisos) = plan::vista_previa(&estado, &plan);
    let trabajo = Box::new(Trabajo { plan, dir_postfix: estado.dir_postfix.clone(), tipo_tabla: estado.tipo_tabla.clone(), contenedor: estado.contenedor.clone() });
    Ok(Revision::Cambios { texto: plan::texto_vista(&partes), avisos, trabajo })
}

// --- Aplicar ---------------------------------------------------------------

/// Los cambios ya calculados, listos para aplicar.
#[derive(Debug, Clone)]
pub struct Trabajo {
    plan: Plan,
    dir_postfix: String,
    tipo_tabla: String,
    contenedor: Option<EnContenedor>,
}

/// Un paso del trabajo: se informa qué se hace y lo que el comando diga.
fn paso(r: &dyn Remoto, informar: &mut dyn FnMut(&str), descripcion: &str, comando: &str, entrada: Option<&str>) -> Result<(), ErrorOperacion> {
    informar(descripcion);
    let resultado = r.correr(comando, true, entrada, TIEMPO_PASO)?;
    for linea in resultado.stdout.lines().chain(resultado.stderr.lines()).filter(|l| !l.trim().is_empty()) {
        informar(&format!("    {linea}"));
    }
    if resultado.ok() {
        return Ok(());
    }
    let mensaje = resultado.mensaje();
    let motivo = if mensaje.is_empty() { format!("código {}", resultado.estado) } else { mensaje };
    Err(ErrorOperacion::fallo(format!("Falló: {descripcion}\n\n{motivo}")))
}

/// La fecha y la hora del servidor, para el nombre de las copias.
fn sello(r: &dyn Remoto) -> Result<String, ErrorOperacion> {
    let resultado = r.correr("date +%Y%m%d-%H%M%S", true, None, TIEMPO_PASO)?;
    let sello = resultado.stdout.trim();
    let valido = sello.len() == 15 && sello.bytes().enumerate().all(|(i, b)| if i == 8 { b == b'-' } else { b.is_ascii_digit() });
    if resultado.ok() && valido {
        Ok(sello.to_owned())
    } else {
        Err(ErrorOperacion::fallo("No se pudo leer la fecha del servidor para nombrar las copias de seguridad."))
    }
}

impl Trabajo {
    /// Aplica los cambios y devuelve el texto final para mostrar.
    ///
    /// Antes de tocar un archivo se guarda una copia a su lado. Si algo
    /// falla, o la configuración nueva no es válida, se restauran las
    /// copias y no se recarga nada.
    pub fn ejecutar(&self, r: &dyn Remoto, informar: &mut dyn FnMut(&str)) -> Result<String, ErrorOperacion> {
        let plan = &self.plan;
        let sello = sello(r)?;

        let mut respaldar: Vec<&str> = Vec::new();
        let main_cf = format!("{}/main.cf", self.dir_postfix);
        let master_cf = format!("{}/master.cf", self.dir_postfix);
        if !plan.postconf.is_empty() {
            respaldar.push(&main_cf);
        }
        if !plan.master.is_empty() {
            respaldar.push(&master_cf);
        }
        respaldar.extend(plan.archivos.iter().filter(|a| !a.nuevo()).map(|a| a.ruta.as_str()));
        respaldar.extend(plan.borrar.iter().map(String::as_str));

        let mut copias: Vec<(&str, String)> = Vec::new();
        let resultado = self.cambiar(r, informar, &respaldar, &sello, &mut copias);
        match resultado {
            Ok(()) => {}
            // Sin conexión no hay cómo restaurar nada.
            Err(error @ ErrorOperacion::Remoto(ErrorRemoto::ConexionPerdida | ErrorRemoto::SinSesion)) => return Err(error),
            Err(error) => {
                let fallos = self.restaurar(r, informar, &copias, &sello);
                return Err(con_fallos(error, &fallos));
            }
        }

        let mut texto = self.recargar(r, informar, &sello, !copias.is_empty())?;
        if let (Some(tareas), Some(contenedor)) = (&plan.cron_servidor, &self.contenedor) {
            // La configuración ya quedó aplicada: que no se pueda poner la
            // tarea se dice, pero no es un fallo de todo.
            match instalar_cron_servidor(r, contenedor, tareas, informar) {
                Ok(()) => {}
                Err(ErrorOperacion::Remoto(error)) => return Err(error.into()),
                Err(error) => texto = format!("{texto}\n\n{error}"),
            }
        }
        Ok(texto)
    }

    /// Las copias y todos los cambios, hasta validar la configuración.
    fn cambiar<'a>(
        &self,
        r: &dyn Remoto,
        informar: &mut dyn FnMut(&str),
        respaldar: &[&'a str],
        sello: &str,
        copias: &mut Vec<(&'a str, String)>,
    ) -> Result<(), ErrorOperacion> {
        let plan = &self.plan;
        for ruta in respaldar {
            let copia = format!("{ruta}.bak-panel-{sello}");
            paso(r, informar, &format!("Copia de seguridad: {copia}"), &format!("cp -a {} {}", citar(ruta), citar(&copia)), None)?;
            copias.push((ruta, copia));
        }

        if !plan.postconf.is_empty() {
            let argumentos: Vec<String> = plan.postconf.iter().map(|(clave, valor)| citar(&format!("{clave}={valor}"))).collect();
            paso(r, informar, "Cambiando main.cf con postconf", &format!("postconf -e {}", argumentos.join(" ")), None)?;
        }
        for (descripcion, argumentos) in &plan.master {
            let argumentos: Vec<String> = argumentos.iter().map(|a| citar(a)).collect();
            paso(r, informar, descripcion, &format!("postconf {}", argumentos.join(" ")), None)?;
        }
        for archivo in &plan.archivos {
            if archivo.nuevo() {
                // El plan lo cree nuevo, pero puede haber uno que no se
                // leyó (una tabla sin usar, un script ya instalado): se
                // guarda antes de pisarlo.
                let (ruta, copia) = (citar(&archivo.ruta), citar(&format!("{}.bak-panel-{sello}", archivo.ruta)));
                paso(r, informar, &format!("Copia de seguridad, si existe: {}", archivo.ruta), &format!("if [ -e {ruta} ]; then cp -a {ruta} {copia}; fi"), None)?;
                let comando = cmd_crear_archivo(&archivo.ruta, archivo.modo.unwrap_or("644"));
                paso(r, informar, &format!("Creando {}", archivo.ruta), &comando, Some(&archivo.despues))?;
            } else {
                // `cat >` conserva el dueño y los permisos del archivo.
                paso(r, informar, &format!("Escribiendo {}", archivo.ruta), &format!("cat > {}", citar(&archivo.ruta)), Some(&archivo.despues))?;
            }
        }
        for ruta in &plan.borrar {
            paso(r, informar, &format!("Borrando {ruta}"), &format!("rm -f {}", citar(ruta)), None)?;
        }
        for ruta in &plan.postmap {
            paso(r, informar, &format!("postmap {ruta}"), &self.cmd_postmap(ruta), None)?;
        }
        for (descripcion, comando) in &plan.extras {
            paso(r, informar, descripcion, comando, None)?;
        }

        informar("Validando la configuración…");
        let mut problemas = Vec::new();
        let postfix = r.correr("postfix check", true, None, TIEMPO_PASO)?;
        if !postfix.ok() {
            problemas.push(format!("postfix check:\n{}", postfix.mensaje()));
        } else if !postfix.mensaje().is_empty() {
            informar(&format!("    {}", postfix.mensaje().replace('\n', "\n    ")));
        }
        let dovecot = r.correr("doveconf -n >/dev/null", true, None, TIEMPO_PASO)?;
        if !dovecot.ok() {
            problemas.push(format!("doveconf -n:\n{}", dovecot.mensaje()));
        }
        if problemas.is_empty() {
            Ok(())
        } else {
            Err(ErrorOperacion::fallo(format!("La configuración nueva no es válida:\n\n{}", problemas.join("\n\n"))))
        }
    }

    /// El tipo de la tabla: el que ya tenía, o el del servidor.
    fn tipo_de(&self, ruta: &str) -> &str {
        self.plan.tipos.iter().find(|(tabla, _)| tabla == ruta).map_or(self.tipo_tabla.as_str(), |(_, tipo)| tipo.as_str())
    }

    fn cmd_postmap(&self, ruta: &str) -> String {
        format!("postmap {}", citar(&format!("{}:{ruta}", self.tipo_de(ruta))))
    }

    /// Deja los archivos como estaban. Se hace lo que se pueda: un paso
    /// que falle no impide los demás. Devuelve lo que no se pudo.
    fn restaurar(&self, r: &dyn Remoto, informar: &mut dyn FnMut(&str), copias: &[(&str, String)], sello: &str) -> Vec<String> {
        informar("Restaurando las copias de seguridad…");
        let mut fallos = Vec::new();
        let mut correr = |de: &str, comando: String| match r.correr(&comando, true, None, TIEMPO_PASO) {
            Ok(resultado) if resultado.ok() => {}
            Ok(resultado) => fallos.push(format!("{de}: {}", resultado.mensaje())),
            Err(error) => fallos.push(format!("{de}: {error}")),
        };
        for (ruta, copia) in copias {
            correr(ruta, format!("cp -a {} {}", citar(copia), citar(ruta)));
        }
        for archivo in self.plan.archivos.iter().filter(|a| a.nuevo()) {
            // Si había uno, vuelve; si de verdad era nuevo, se borra, con
            // la tabla que se haya generado a partir de él.
            let ruta = archivo.ruta.as_str();
            let (citada, copia) = (citar(ruta), citar(&format!("{ruta}.bak-panel-{sello}")));
            let comando = if self.plan.postmap.contains(ruta) {
                let generada = citar(&format!("{ruta}{}", extension_tabla(self.tipo_de(ruta))));
                format!("if [ -e {copia} ]; then cp -a {copia} {citada} && {}; else rm -f {citada} {generada}; fi", self.cmd_postmap(ruta))
            } else {
                format!("if [ -e {copia} ]; then cp -a {copia} {citada}; else rm -f {citada}; fi")
            };
            correr(ruta, comando);
        }
        for ruta in &self.plan.postmap {
            if copias.iter().any(|(copiada, _)| copiada == ruta) {
                correr(ruta, self.cmd_postmap(ruta));
            }
        }
        for comando in &self.plan.deshacer {
            correr(comando, comando.clone());
        }
        informar(if fallos.is_empty() { "Se dejó la configuración como estaba." } else { "No se pudo dejar todo como estaba." });
        fallos
    }

    fn recargar(&self, r: &dyn Remoto, informar: &mut dyn FnMut(&str), sello: &str, hay_copias: bool) -> Result<String, ErrorOperacion> {
        let mut mensajes = Vec::new();
        let orden = if self.plan.reiniciar_postfix {
            "if [ -d /run/systemd/system ] && systemctl is-active -q postfix; then systemctl restart postfix; elif postfix status >/dev/null 2>&1; then postfix stop && postfix start; else exit 3; fi"
        } else {
            "if postfix status >/dev/null 2>&1; then postfix reload; else exit 3; fi"
        };
        informar("Recargando Postfix…");
        let postfix = r.correr(orden, true, None, TIEMPO_PASO)?;
        if postfix.estado == 3 {
            mensajes.push("Postfix no está en marcha: los cambios valdrán cuando se inicie.".to_owned());
        } else if !postfix.ok() {
            mensajes.push(format!("No se pudo recargar Postfix: {}", postfix.mensaje()));
        }
        informar("Recargando Dovecot…");
        if !r.correr("doveadm reload", true, None, TIEMPO_PASO)?.ok() {
            mensajes.push("Dovecot no está en marcha (o no se pudo recargar): los cambios valdrán cuando se inicie.".to_owned());
        }
        let mut texto = "Configuración aplicada.".to_owned();
        if hay_copias {
            texto += &format!(" Las copias de seguridad quedaron junto a cada archivo (terminan en bak-panel-{sello}).");
        }
        if !mensajes.is_empty() {
            texto += &format!("\n\n{}", mensajes.join("\n"));
        }
        Ok(texto)
    }
}

/// La extensión del archivo que genera `postmap` según el tipo de tabla.
fn extension_tabla(tipo: &str) -> &'static str {
    match tipo {
        "lmdb" => ".lmdb",
        "cdb" => ".cdb",
        _ => ".db",
    }
}

/// Agrega al error lo que no se pudo restaurar.
fn con_fallos(error: ErrorOperacion, fallos: &[String]) -> ErrorOperacion {
    if fallos.is_empty() {
        return error;
    }
    let lineas: Vec<String> = fallos.iter().map(|fallo| format!("• {fallo}")).collect();
    let agregado = format!("\n\nAdemás, no se pudo dejar todo como estaba:\n{}", lineas.join("\n"));
    match error {
        ErrorOperacion::Fallo { mensaje, salida } => ErrorOperacion::Fallo { mensaje: format!("{mensaje}{agregado}"), salida },
        otro => ErrorOperacion::fallo(format!("{otro}{agregado}")),
    }
}

fn linea_cron(tarea: TareaCron, orden: &str, con_usuario: bool) -> String {
    match tarea {
        TareaCron::Renovar => certificados::linea_cron_renovar(orden, con_usuario),
        TareaCron::Vigia => certificados::linea_cron(orden, con_usuario),
    }
}

/// Pone en el cron del servidor las tareas del contenedor.
///
/// Si Docker necesita sudo, la tarea va en /etc/cron.d (como root, que es
/// quien puede usar Docker). Si no, en el crontab del usuario conectado,
/// que ya puede usar Docker sin sudo.
fn instalar_cron_servidor(
    r: &dyn Remoto,
    contenedor: &EnContenedor,
    tareas: &[(TareaCron, String)],
    informar: &mut dyn FnMut(&str),
) -> Result<(), ErrorOperacion> {
    let nombre: String = contenedor.nombre.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    let (resultado, destino) = if contenedor.sudo {
        let ruta = format!("{CRON}-{nombre}");
        if tareas.is_empty() {
            r.correr_en_servidor(&format!("rm -f {}", citar(&ruta)), true, None, TIEMPO_PASO)?;
            informar(&format!("Tareas quitadas de {ruta}."));
            return Ok(());
        }
        let lineas: Vec<String> = tareas.iter().map(|(tarea, orden)| linea_cron(*tarea, orden, true)).collect();
        let texto = certificados::cron_d(&lineas);
        let comando = format!("cat > {ruta} && chmod 644 {ruta}", ruta = citar(&ruta));
        (r.correr_en_servidor(&comando, true, Some(&texto), TIEMPO_PASO)?, ruta)
    } else {
        // Sin crontab todavía, `crontab -l` falla diciendo «no crontab»:
        // eso es uno vacío. Cualquier otro fallo no: escribir encima
        // borraría las tareas que el usuario ya tenga.
        let leido = r.correr_en_servidor("crontab -l", false, None, TIEMPO_PASO)?;
        if !leido.ok() && !leido.stderr.to_lowercase().contains("no crontab") && !leido.stdout.to_lowercase().contains("no crontab") {
            return Err(ErrorOperacion::fallo(format!(
                "No se pudo instalar la tarea periódica en el servidor: no se pudo leer el crontab actual ({})",
                leido.mensaje()
            )));
        }
        let actual = if leido.ok() { leido.stdout } else { String::new() };
        let marca = format!("{MARCA_CRON}-{nombre}");
        let lineas: Vec<String> = tareas.iter().map(|(tarea, orden)| linea_cron(*tarea, orden, false).replace(MARCA_CRON, &marca)).collect();
        let texto = certificados::crontab_con(&actual, &lineas, &marca);
        (r.correr_en_servidor("crontab -", false, Some(&texto), TIEMPO_PASO)?, "el crontab del usuario conectado".to_owned())
    };
    if !resultado.ok() {
        return Err(ErrorOperacion::fallo(format!("No se pudo instalar la tarea periódica en el servidor: {}", resultado.mensaje())));
    }
    informar(&format!("Tarea periódica instalada en {destino}."));
    Ok(())
}

// --- Obtener el certificado ---------------------------------------------------

/// Si se puede pedir el certificado con los valores del formulario.
#[derive(Debug)]
pub enum Certificado {
    /// Falta algo: el motivo, para mostrar.
    Rechazado(String),
    Listo(TrabajoCertbot),
}

/// Vuelve a leer el servidor y prepara la orden de certbot.
pub fn preparar_certificado(r: &dyn Remoto, recibidos: &Valores) -> Result<Certificado, ErrorOperacion> {
    let Leido { estado, valores } = leer(r)?;
    let nuevos = valores.con(recibidos);
    Ok(match plan::preparar_certificado(&estado, &nuevos) {
        Ok(certbot) => Certificado::Listo(TrabajoCertbot { certbot }),
        Err(motivo) => Certificado::Rechazado(motivo),
    })
}

/// La orden de certbot y los archivos que necesita, listos para correr.
#[derive(Debug, Clone)]
pub struct TrabajoCertbot {
    certbot: Certbot,
}

impl TrabajoCertbot {
    /// Escribe los archivos y corre certbot, informando su salida mientras
    /// llega: puede tardar minutos esperando que se propague un registro
    /// DNS.
    pub fn ejecutar(&self, r: &dyn Remoto, cancelacion: Option<&Cancelacion>, informar: &mut dyn FnMut(&str)) -> Result<String, ErrorOperacion> {
        for archivo in &self.certbot.archivos {
            informar(&format!("Escribiendo {}", archivo.ruta));
            let resultado = r.correr(&cmd_crear_archivo(&archivo.ruta, archivo.modo), true, Some(&archivo.texto), TIEMPO_PASO)?;
            if !resultado.ok() {
                return Err(ErrorOperacion::fallo(format!("No se pudo escribir {}: {}", archivo.ruta, resultado.mensaje())));
            }
        }
        let orden = &self.certbot.orden;
        informar(&format!("$ {orden}"));
        let resultado = r.correr_seguido(orden, true, None, TIEMPO_CERTBOT, cancelacion, informar)?;
        if !resultado.ok() {
            return Err(ErrorOperacion::fallo("certbot no pudo obtener el certificado. La salida de arriba explica por qué."));
        }
        Ok("Certificado obtenido. Pulse «Revisar y aplicar…» para que Postfix y Dovecot lo usen.".to_owned())
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_reales;
