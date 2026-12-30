//! Docker y Podman en el servidor: detección, comandos y respuestas.
//!
//! Este módulo sabe qué comando mandar, cómo leer lo que contesta el motor
//! y qué significa un error. Cuándo ejecutar cada comando lo decide
//! `remoto::operaciones::contenedores`.

use crate::ResultadoComando;
use crate::comando::Contenedor;
use crate::rutas;
use crate::shell::citar;

pub const TIEMPO_DETECCION: u64 = 30;
pub const TIEMPO_LISTA: u64 = 60;
/// `docker stop` espera 10 s a que el contenedor cierre solo antes de forzarlo.
pub const TIEMPO_OPERAR: u64 = 60;
pub const TIEMPO_ESCRIBIR: u64 = 60;
pub const TIEMPO_VALIDAR: u64 = 60;
/// `up -d` descarga las imágenes que falten: con imágenes grandes, minutos.
pub const TIEMPO_ARRANCAR: u64 = 1800;

/// Código de salida con el que el script de escritura dice «ya existe».
pub const YA_EXISTE: i32 = 3;

pub const SIN_MOTORES: &str = "No hay ningún gestor de contenedores disponible en el servidor.\n\nPara usar esta \
                               característica instale uno (Docker o Podman), por ejemplo desde el Gestor de paquetes.";

pub const DENTRO_DE_CONTENEDOR: &str =
    "Está dentro de un contenedor. Para volver al servidor pulse «Salir del contenedor» (Ctrl+Mayús+K).";

pub const YA_NO_EXISTE: &str = "Ese contenedor ya no existe. Actualice la lista.";

pub const OCUPADO: &str = "Hay una operación en curso. Espere a que termine.";

/// Una sola ida y vuelta. Por cada motor instalado sale una línea:
/// `clave|ruta del binario|salida de --version`. `--version` no necesita
/// permisos ni que el servicio esté en marcha: aquí solo se sabe que está
/// instalado, no que se pueda usar.
pub const COMANDO_DETECCION: &str = r#"sh -c '
export PATH="$PATH:/usr/sbin:/sbin:/usr/local/sbin:/usr/local/bin"
for m in docker podman; do
  bin=$(command -v "$m")
  if [ -n "$bin" ]; then
    ver=$("$bin" --version 2>/dev/null | head -n 1)
    echo "$m|$bin|$ver"
  fi
done
true
'"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Motor {
    pub clave: String,
    pub etiqueta: String,
    pub binario: String,
    pub version: String,
}

impl Motor {
    pub fn descripcion(&self) -> &str {
        if self.version.is_empty() { &self.etiqueta } else { &self.version }
    }

    /// Por ahora solo Docker se gestiona; Podman se detecta y nada más.
    pub fn gestionable(&self) -> bool {
        self.clave == "docker"
    }

    pub fn no_gestionable(&self) -> String {
        format!("La gestión de contenedores de {} todavía no está disponible.", self.etiqueta)
    }
}

/// Los motores instalados, a partir de la salida de `COMANDO_DETECCION`.
pub fn leer_motores(salida: &str) -> Vec<Motor> {
    salida
        .lines()
        .filter_map(|linea| {
            let mut partes = linea.splitn(3, '|').map(str::trim);
            let (clave, binario, version) = (partes.next()?, partes.next()?, partes.next()?);
            let etiqueta = match clave {
                "docker" => "Docker",
                "podman" => "Podman",
                _ => return None,
            };
            Some(Motor { clave: clave.into(), etiqueta: etiqueta.into(), binario: binario.into(), version: version.into() })
        })
        .collect()
}

// ---- La lista ----

/// Una línea por contenedor, con los campos separados por tabuladores, en
/// el orden de `Fila`.
const FORMATO_LISTA: &str = "{{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}\t{{.ID}}";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fila {
    pub nombre: String,
    pub imagen: String,
    pub estado: String,
    pub puertos: String,
    pub id: String,
}

impl Fila {
    /// Está corriendo (también si está en pausa).
    pub fn en_marcha(&self) -> bool {
        self.estado.starts_with("Up")
    }

    pub fn descripcion(&self) -> String {
        format!("«{}» ({})", self.nombre, self.imagen)
    }
}

pub fn cmd_listar(motor: &Motor) -> String {
    format!("{} ps -a --format {}", citar(&motor.binario), citar(FORMATO_LISTA))
}

pub fn leer_lista(salida: &str) -> Vec<Fila> {
    salida
        .lines()
        .filter(|linea| !linea.trim().is_empty())
        .map(|linea| {
            let mut partes = linea.split('\t').map(str::to_string);
            let mut siguiente = || partes.next().unwrap_or_default();
            Fila { nombre: siguiente(), imagen: siguiente(), estado: siguiente(), puertos: siguiente(), id: siguiente() }
        })
        .collect()
}

pub fn resumen(cuantos: usize) -> String {
    match cuantos {
        0 => "No hay contenedores.".into(),
        1 => "1 contenedor.".into(),
        n => format!("{n} contenedores."),
    }
}

pub fn error_lista(motor: &Motor) -> String {
    format!("No se pudo leer la lista de contenedores de {}", motor.etiqueta)
}

// ---- Detener, reiniciar, eliminar ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operacion {
    Detener,
    Reiniciar,
    Eliminar,
}

impl Operacion {
    fn palabras(self) -> (&'static str, &'static str, &'static str, &'static str, &'static str) {
        match self {
            Operacion::Detener => ("stop", "detener", "Deteniendo", "detenido", "Detener contenedor"),
            Operacion::Reiniciar => ("restart", "reiniciar", "Reiniciando", "reiniciado", "Reiniciar contenedor"),
            // Sin -v: los volúmenes anónimos pueden tener todos los datos
            // del contenedor, así que se conservan. Sin -f: uno en marcha
            // no se borra.
            Operacion::Eliminar => ("rm", "eliminar", "Eliminando", "eliminado", "Eliminar contenedor"),
        }
    }

    pub fn comando(self, motor: &Motor, id: &str) -> String {
        format!("{} {} {}", citar(&motor.binario), self.palabras().0, citar(id))
    }

    /// Solo se detiene uno en marcha y solo se elimina uno detenido.
    pub fn permitida(self, fila: &Fila) -> bool {
        match self {
            Operacion::Detener => fila.en_marcha(),
            Operacion::Reiniciar => true,
            Operacion::Eliminar => !fila.en_marcha(),
        }
    }

    pub fn titulo(self) -> &'static str {
        self.palabras().4
    }

    pub fn pregunta(self, fila: &Fila) -> String {
        let nombre = fila.descripcion();
        match self {
            Operacion::Detener => format!("¿Detener el contenedor {nombre}?"),
            Operacion::Reiniciar if fila.en_marcha() => format!("¿Reiniciar el contenedor {nombre}?"),
            // docker restart sobre uno detenido simplemente lo arranca.
            Operacion::Reiniciar => format!("El contenedor {nombre} está detenido. ¿Ponerlo en marcha?"),
            Operacion::Eliminar => format!("¿Eliminar el contenedor {nombre}?\n\nEsta acción no se puede deshacer."),
        }
    }

    pub fn en_curso(self, nombre: &str) -> String {
        format!("{} el contenedor «{nombre}»…", self.palabras().2)
    }

    pub fn hecho(self, nombre: &str) -> String {
        format!("Contenedor «{nombre}» {}.", self.palabras().3)
    }

    pub fn no_permitida(self, fila: &Fila) -> String {
        format!(
            "No se puede {} el contenedor «{}» en su estado actual ({}).",
            self.palabras().1,
            fila.nombre,
            fila.estado
        )
    }

    pub fn fallo(self, nombre: &str) -> String {
        format!("No se pudo {} el contenedor «{nombre}»", self.palabras().1)
    }
}

// ---- Entrar a un contenedor ----

/// Comprueba que el contenedor tiene sh, y con qué usuario se entra.
pub fn cmd_probar_shell(motor: &Motor, id: &str) -> String {
    format!("{} exec {} sh -c 'id -un 2>/dev/null || id -u'", citar(&motor.binario), citar(id))
}

/// El contenedor no tiene sh (imágenes distroless, scratch...).
pub fn sin_shell(resultado: &ResultadoComando) -> bool {
    let texto = format!("{}{}", resultado.stderr, resultado.stdout).to_lowercase();
    matches!(resultado.estado, 126 | 127)
        || texto.contains("executable file not found")
        || texto.contains("no such file or directory")
}

pub fn mensaje_sin_shell(nombre: &str) -> String {
    format!(
        "El contenedor «{nombre}» no tiene un intérprete de comandos (sh), así que no se puede trabajar dentro de él. \
         Pasa con las imágenes mínimas, como las distroless."
    )
}

pub fn mensaje_detenido(nombre: &str) -> String {
    format!("El contenedor «{nombre}» no está en marcha.")
}

/// El destino con el que se ejecuta dentro del contenedor.
pub fn contenedor_para_entrar(fila: &Fila, motor: &Motor, con_sudo: bool, clave: Option<&str>, usuario: &str) -> Contenedor {
    Contenedor {
        id: fila.id.clone(),
        nombre: fila.nombre.clone(),
        imagen: fila.imagen.clone(),
        docker: motor.binario.clone(),
        sudo: con_sudo,
        clave: clave.filter(|_| con_sudo).map(str::to_string),
        usuario: usuario.trim().to_string(),
    }
}

pub fn mensaje_dentro(contenedor: &Contenedor) -> String {
    let usuario = if contenedor.usuario.is_empty() { String::new() } else { format!(" como {}", contenedor.usuario) };
    format!(
        "Dentro del contenedor {}{usuario}. Las acciones se ejecutan dentro del contenedor. Para volver al servidor, \
         «Salir del contenedor» en el menú Conexión, o Ctrl+Mayús+K.",
        contenedor.descripcion()
    )
}

pub fn mensaje_fuera(contenedor: &Contenedor) -> String {
    format!(
        "Se salió del contenedor {}. Las acciones vuelven a ejecutarse en el servidor.",
        contenedor.descripcion()
    )
}

// ---- Lo que ofrece el asistente de Compose ----

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sugerencias {
    pub imagenes: Vec<String>,
    pub redes: Vec<String>,
    pub volumenes: Vec<String>,
}

/// Imágenes, redes y volúmenes del servidor, en tres bloques.
pub fn cmd_sugerencias(motor: &Motor) -> String {
    let docker = citar(&motor.binario);
    format!(
        "{docker} image ls --format '{{{{.Repository}}}}:{{{{.Tag}}}}'; echo ---; \
         {docker} network ls --format '{{{{.Name}}}}'; echo ---; {docker} volume ls --format '{{{{.Name}}}}'"
    )
}

pub fn leer_sugerencias(salida: &str) -> Sugerencias {
    let mut bloques = salida.split("---\n").map(|bloque| {
        bloque.lines().map(str::trim).filter(|linea| !linea.is_empty()).map(str::to_string).collect::<Vec<_>>()
    });
    let mut siguiente = || bloques.next().unwrap_or_default();
    // Las imágenes sin nombre salen como "<none>:<none>".
    let mut imagenes: Vec<String> = siguiente().into_iter().filter(|imagen| !imagen.contains("<none>")).collect();
    imagenes.sort();
    imagenes.dedup();
    Sugerencias { imagenes, redes: siguiente(), volumenes: siguiente() }
}

/// Lo que hay que avisar al abrir el asistente. Sin sugerencias funciona igual.
pub fn aviso_asistente(servidor_ok: bool, con_oficiales: bool) -> String {
    let mut avisos = Vec::new();
    if !servidor_ok {
        avisos.push(
            "No se pudo consultar lo que hay en el servidor; el asistente no mostrará sus imágenes, redes ni volúmenes.",
        );
    }
    if !con_oficiales {
        avisos.push("No se pudo obtener la lista de imágenes oficiales de Docker (¿hay conexión a internet?).");
    }
    avisos.join(" ")
}

// ---- El archivo Compose ----

/// La ruta dentro de una carpeta nueva con el nombre del proyecto, o nada
/// si ya está en una carpeta que se llama así.
pub fn ruta_en_carpeta_propia(ruta: &str, proyecto: &str) -> Option<String> {
    let carpeta = rutas::carpeta_de(ruta);
    if rutas::nombre(carpeta) == proyecto {
        return None;
    }
    Some(rutas::unir(&rutas::unir(carpeta, proyecto), rutas::nombre(ruta)))
}

/// Escribe lo que llegue por la entrada en `ruta`, creando la carpeta.
///
/// Sin `sobrescribir`, si el archivo ya existe sale con `YA_EXISTE` sin
/// tocar nada. `LC_ALL=C` deja los mensajes en inglés, que es como se
/// reconoce «Permission denied» aunque el servidor esté en otro idioma.
pub fn cmd_escribir(ruta: &str, sobrescribir: bool) -> String {
    let archivo = citar(ruta);
    let mut guion = String::new();
    if !sobrescribir {
        guion += &format!("[ -e {archivo} ] && exit {YA_EXISTE}; ");
    }
    let carpeta = match rutas::carpeta_de(ruta) {
        "" => ".",
        carpeta => carpeta,
    };
    guion += &format!("mkdir -p -- {} && cat > {archivo}", citar(carpeta));
    format!("LC_ALL=C sh -c {}", citar(&guion))
}

/// `config` no arranca nada ni necesita el servicio de Docker en marcha:
/// solo lee el archivo y dice si Compose lo entiende.
pub fn cmd_validar(motor: &Motor, ruta: &str) -> String {
    format!("{} compose -f {} config --quiet", citar(&motor.binario), citar(ruta))
}

pub fn cmd_arrancar(motor: &Motor, ruta: &str) -> String {
    format!("{} compose -f {} up -d", citar(&motor.binario), citar(ruta))
}

// ---- Qué significa un error ----

/// El socket de Docker, o un archivo que el usuario no puede leer.
pub fn sin_permiso_compose(resultado: &ResultadoComando) -> bool {
    resultado.stderr.to_lowercase().contains("permission denied")
}

/// El servidor no tiene el plugin compose de Docker.
pub fn falta_compose(resultado: &ResultadoComando) -> bool {
    let texto = resultado.stderr.to_lowercase();
    texto.contains("is not a docker command") || texto.contains("unknown shorthand flag: 'f'") || texto.contains("unknown command")
}

pub fn sin_permiso_archivo(resultado: &ResultadoComando) -> bool {
    resultado.estado != YA_EXISTE && resultado.stderr.to_lowercase().contains("permission denied")
}

/// Docker rechazó al usuario por no poder usar su socket.
pub fn sin_permiso(resultado: &ResultadoComando) -> bool {
    let texto = resultado.stderr.to_lowercase();
    texto.contains("permission denied") && texto.contains("docker")
}

/// Qué hacer cuando el comando `docker` no encuentra su servicio.
pub const MOTOR_SIN_RESPUESTA: &str = "Docker no responde: lo más probable es que su servicio esté detenido.\n\
     Inícielo en el servidor (normalmente, con «sudo systemctl start docker») y vuelva a intentarlo.";

/// El cliente de Docker no pudo hablar con el servicio. Sus mensajes
/// están siempre en inglés; el segundo es el de las versiones nuevas.
pub fn motor_sin_respuesta(resultado: &ResultadoComando) -> bool {
    let texto = resultado.stderr.to_lowercase();
    texto.contains("cannot connect to the docker daemon") || texto.contains("failed to connect to the docker api")
}

/// El motor respondió, pero con un error, o su servicio no corre.
pub fn error_motor(que: &str, resultado: &ResultadoComando) -> String {
    if motor_sin_respuesta(resultado) {
        return format!("{que}.\n\n{MOTOR_SIN_RESPUESTA}");
    }
    let mensaje = resultado.mensaje();
    format!("{que}:\n\n{}", if mensaje.is_empty() { "El comando terminó con un error." } else { &mensaje })
}

/// `("nginx", "1.27")` para `nginx:1.27`; la etiqueta vacía si no hay.
///
/// El «:» de un puerto de registro (`registro:5000/app`) no es una
/// etiqueta: la etiqueta va después de la última «/».
pub fn partir_imagen(texto: &str) -> (String, String) {
    let texto = texto.trim();
    // Una imagen fijada por digest se deja entera como nombre.
    if !texto.contains('@')
        && let Some(corte) = texto.rfind(':')
        && !texto[corte..].contains('/')
    {
        return (texto[..corte].to_string(), texto[corte + 1..].to_string());
    }
    (texto.to_string(), String::new())
}

#[cfg(test)]
mod tests;
