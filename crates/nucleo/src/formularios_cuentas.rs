//! Formularios de usuarios y grupos: qué campos tienen y qué comando arman.
//!
//! Cada formulario (alta y modificación de usuario, alta y modificación de
//! grupo) es una tabla: cada campo con contenido agrega su parámetro y cada
//! casilla marcada agrega su bandera. De eso salen el comando que se
//! ejecuta en el servidor y los errores que impiden ejecutarlo.
//!
//! La interfaz entrega los valores de los campos, nunca un comando. En una
//! modificación solo va al comando lo que cambió respecto de los valores
//! con los que se abrió el formulario (`inicial`).

use std::collections::BTreeMap;

use crate::shell::citar;

#[cfg(test)]
mod tests;

/// Lo escrito en cada campo, por su clave.
pub type Valores = BTreeMap<String, String>;

pub const INVALIDO_USUARIO: &str = "Nombre de usuario inválido. Debe empezar con una letra minúscula o guion bajo y \
                                    contener solo minúsculas, dígitos, guiones o guiones bajos.";
pub const INVALIDO_GRUPO: &str = "Nombre de grupo inválido. Debe empezar con una letra minúscula o guion bajo y \
                                  contener solo minúsculas, dígitos, guiones o guiones bajos.";
/// `chpasswd` lee una cuenta por línea: un salto en la contraseña sería
/// otra cuenta.
pub const BLOQUEO_CON_CLAVE: &str = "No se puede bloquear la cuenta y cambiarle la contraseña a la vez: la contraseña nueva la dejaría desbloqueada";
pub const CLAVE_CON_SALTO: &str = "La contraseña no puede tener saltos de línea";
const SIN_CAMBIOS: &str = "No hay ningún cambio que aplicar";

pub struct Campo {
    pub etiqueta: &'static str,
    pub clave: &'static str,
    /// La opción con la que va al comando; `None` si no va.
    pub parametro: Option<&'static str>,
}

pub struct Bandera {
    pub bandera: &'static str,
    pub etiqueta: &'static str,
    /// La bandera con la que no puede ir.
    pub conflicto: Option<&'static str>,
}

pub struct Formulario {
    pub titulo: &'static str,
    /// El ejecutable, p. ej. `useradd`.
    pub comando: &'static str,
    /// El campo que va como argumento posicional.
    pub clave_nombre: &'static str,
    pub campos: &'static [Campo],
    pub banderas: &'static [Bandera],
    pub banderas_iniciales: &'static [&'static str],
    pub solo_lectura: &'static [&'static str],
    /// Los campos que deben ser números, con su error.
    pub numericos: &'static [(&'static str, &'static str)],
    pub mensaje_requerido: &'static str,
    pub mensaje_invalido: &'static str,
}

const fn campo(etiqueta: &'static str, clave: &'static str, parametro: Option<&'static str>) -> Campo {
    Campo { etiqueta, clave, parametro }
}

const fn bandera(bandera: &'static str, etiqueta: &'static str, conflicto: Option<&'static str>) -> Bandera {
    Bandera { bandera, etiqueta, conflicto }
}

static USUARIO_NUEVO: Formulario = Formulario {
    titulo: "Agregar usuario",
    comando: "useradd",
    clave_nombre: "username",
    campos: &[
        campo("Nombre de usuario:", "username", None),
        campo("UID:", "uid", Some("-u")),
        campo("Directorio personal:", "home", Some("-d")),
        campo("Shell:", "shell", Some("-s")),
        campo("Comentario:", "comment", Some("-c")),
        campo("Expiración (AAAA-MM-DD):", "expire", Some("-e")),
    ],
    banderas: &[
        bandera("-m", "Crear el directorio personal", Some("-M")),
        bandera("-M", "No crear el directorio personal", Some("-m")),
        bandera("-r", "Cuenta de sistema", None),
        bandera("-U", "Crear un grupo con el mismo nombre", Some("-N")),
        bandera("-N", "No crear un grupo propio", Some("-U")),
        bandera("-o", "Permitir un UID duplicado", None),
    ],
    // Casi siempre se quiere el directorio personal creado.
    banderas_iniciales: &["-m"],
    solo_lectura: &[],
    numericos: &[("uid", "El UID debe ser un número entero")],
    mensaje_requerido: "El nombre de usuario es obligatorio",
    mensaje_invalido: INVALIDO_USUARIO,
};

// El usuario a modificar va como argumento posicional y no se edita: para
// renombrarlo está el campo «Nuevo nombre», que se traduce a -l.
static USUARIO_MODIFICAR: Formulario = Formulario {
    titulo: "Modificar usuario",
    comando: "usermod",
    clave_nombre: "username",
    campos: &[
        campo("Usuario:", "username", None),
        campo("Nuevo nombre:", "newname", Some("-l")),
        campo("UID:", "uid", Some("-u")),
        campo("Directorio personal:", "home", Some("-d")),
        campo("Shell:", "shell", Some("-s")),
        campo("Comentario:", "comment", Some("-c")),
        campo("Expiración (AAAA-MM-DD):", "expire", Some("-e")),
    ],
    banderas: &[
        bandera("-a", "Agregar a los grupos en vez de reemplazarlos", None),
        bandera("-m", "Mover el contenido del directorio personal", None),
        bandera("-L", "Bloquear la cuenta", Some("-U")),
        bandera("-U", "Desbloquear la cuenta", Some("-L")),
        bandera("-o", "Permitir un UID duplicado", None),
    ],
    banderas_iniciales: &[],
    solo_lectura: &["username"],
    numericos: &[("uid", "El UID debe ser un número entero")],
    mensaje_requerido: "No hay ningún usuario seleccionado",
    mensaje_invalido: INVALIDO_USUARIO,
};

static GRUPO_NUEVO: Formulario = Formulario {
    titulo: "Agregar grupo",
    comando: "groupadd",
    clave_nombre: "groupname",
    campos: &[campo("Nombre del grupo:", "groupname", None), campo("GID:", "gid", Some("-g"))],
    banderas: &[
        bandera("-r", "Grupo de sistema", None),
        bandera("-f", "No fallar si el grupo ya existe", None),
        bandera("-o", "Permitir un GID duplicado", None),
    ],
    banderas_iniciales: &[],
    solo_lectura: &[],
    numericos: &[("gid", "El GID debe ser un número entero")],
    mensaje_requerido: "El nombre del grupo es obligatorio",
    mensaje_invalido: INVALIDO_GRUPO,
};

// Igual que en usuarios: el grupo va como argumento y «Nuevo nombre» es -n.
static GRUPO_MODIFICAR: Formulario = Formulario {
    titulo: "Modificar grupo",
    comando: "groupmod",
    clave_nombre: "groupname",
    campos: &[
        campo("Grupo:", "groupname", None),
        campo("Nuevo nombre:", "newname", Some("-n")),
        campo("GID:", "gid", Some("-g")),
    ],
    banderas: &[bandera("-o", "Permitir un GID duplicado", None)],
    banderas_iniciales: &[],
    solo_lectura: &["groupname"],
    numericos: &[("gid", "El GID debe ser un número entero")],
    mensaje_requerido: "No hay ningún grupo seleccionado",
    mensaje_invalido: INVALIDO_GRUPO,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    UsuarioNuevo,
    UsuarioModificar,
    GrupoNuevo,
    GrupoModificar,
}

impl Tipo {
    pub fn formulario(self) -> &'static Formulario {
        match self {
            Tipo::UsuarioNuevo => &USUARIO_NUEVO,
            Tipo::UsuarioModificar => &USUARIO_MODIFICAR,
            Tipo::GrupoNuevo => &GRUPO_NUEVO,
            Tipo::GrupoModificar => &GRUPO_MODIFICAR,
        }
    }

    pub fn de_usuario(self) -> bool {
        matches!(self, Tipo::UsuarioNuevo | Tipo::UsuarioModificar)
    }

    pub fn modifica(self) -> bool {
        matches!(self, Tipo::UsuarioModificar | Tipo::GrupoModificar)
    }
}

/// Lo que se llenó en un formulario, sin las contraseñas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Datos {
    pub tipo: Tipo,
    pub valores: Valores,
    /// Las banderas marcadas.
    pub banderas: Vec<String>,
    /// Grupo primario elegido; vacío, el que elija el sistema.
    pub primario: String,
    pub secundarios: Vec<String>,
    /// Miembros marcados, en un formulario de grupo.
    pub miembros: Vec<String>,
}

/// Un nombre que sirve para una cuenta o un grupo nuevos: empieza con
/// minúscula o guion bajo, sigue con minúsculas, dígitos, guiones o guiones
/// bajos, y puede terminar en `$`.
pub fn nombre_valido(nombre: &str) -> bool {
    let cuerpo = nombre.strip_suffix('$').unwrap_or(nombre);
    let mut letras = cuerpo.chars();
    letras.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && letras.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// Las banderas marcadas que valen, en el orden del formulario: la
/// incompatible con una marcada queda desmarcada.
pub fn normalizar_banderas(formulario: &Formulario, marcadas: &[String]) -> Vec<&'static str> {
    let mut quedan: Vec<&str> = marcadas.iter().map(String::as_str).collect();
    for bandera in formulario.banderas {
        if bandera.conflicto.is_some_and(|conflicto| quedan.contains(&conflicto)) {
            quedan.retain(|marcada| *marcada != bandera.bandera);
        }
    }
    formulario.banderas.iter().map(|b| b.bandera).filter(|b| quedan.contains(b)).collect()
}

/// Las banderas que no se pueden marcar porque su incompatible lo está.
pub fn bloqueadas(formulario: &Formulario, marcadas: &[String]) -> Vec<&'static str> {
    formulario
        .banderas
        .iter()
        .filter(|b| b.conflicto.is_some_and(|conflicto| marcadas.iter().any(|marcada| marcada == conflicto)))
        .map(|b| b.bandera)
        .collect()
}

fn valor<'a>(valores: &'a Valores, clave: &str) -> &'a str {
    valores.get(clave).map_or("", String::as_str)
}

/// Los valores de los campos del formulario, sin espacios alrededor.
pub fn limpiar(formulario: &Formulario, valores: &Valores) -> Valores {
    formulario.campos.iter().map(|c| (c.clave.to_owned(), valor(valores, c.clave).trim().to_owned())).collect()
}

/// Los campos con parámetro que cambiaron respecto de `inicial`.
fn cambiados(formulario: &Formulario, valores: &Valores, inicial: &Valores) -> Vec<(&'static str, String)> {
    let valores = limpiar(formulario, valores);
    formulario
        .campos
        .iter()
        .filter_map(|c| {
            let parametro = c.parametro?;
            let escrito = valor(&valores, c.clave);
            (escrito != valor(inicial, c.clave)).then(|| (parametro, escrito.to_owned()))
        })
        .collect()
}

/// Banderas marcadas y campos modificados. Vacío = nada que hacer.
pub fn partes(
    formulario: &Formulario,
    valores: &Valores,
    inicial: &Valores,
    marcadas: &[String],
    extra: &[String],
) -> Vec<String> {
    let mut resultado: Vec<String> =
        normalizar_banderas(formulario, marcadas).into_iter().map(str::to_owned).collect();
    for (parametro, escrito) in cambiados(formulario, valores, inicial) {
        resultado.push(parametro.to_owned());
        resultado.push(citar(&escrito));
    }
    resultado.extend(extra.iter().cloned());
    resultado
}

pub fn comando(
    formulario: &Formulario,
    valores: &Valores,
    inicial: &Valores,
    marcadas: &[String],
    extra: &[String],
) -> String {
    let mut lista = vec![formulario.comando.to_owned()];
    lista.extend(partes(formulario, valores, inicial, marcadas, extra));
    let limpios = limpiar(formulario, valores);
    let nombre = valor(&limpios, formulario.clave_nombre);
    if !nombre.is_empty() {
        lista.push(citar(nombre));
    }
    lista.join(" ")
}

/// Nombre obligatorio y válido, y campos numéricos. `None` si está bien.
fn validar_base(formulario: &Formulario, valores: &Valores) -> Option<String> {
    let valores = limpiar(formulario, valores);
    let nombre = valor(&valores, formulario.clave_nombre);
    if nombre.is_empty() {
        return Some(formulario.mensaje_requerido.to_owned());
    }
    // Lo que ya existe se llama como se llame: la regla es para lo nuevo.
    let existente = formulario.solo_lectura.contains(&formulario.clave_nombre);
    let valido = if existente { !nombre.starts_with('-') } else { nombre_valido(nombre) };
    if !valido {
        return Some(formulario.mensaje_invalido.to_owned());
    }
    formulario
        .numericos
        .iter()
        .find(|(clave, _)| {
            let escrito = valor(&valores, clave);
            !escrito.is_empty() && !escrito.chars().all(|c| c.is_ascii_digit())
        })
        .map(|(_, mensaje)| (*mensaje).to_owned())
}

/// `"a, b,c"` → `["a", "b", "c"]`.
pub fn separar(texto: &str) -> Vec<String> {
    texto.split(',').map(str::trim).filter(|parte| !parte.is_empty()).map(str::to_owned).collect()
}

fn ordenados(nombres: &[String]) -> Vec<String> {
    let mut nombres = nombres.to_vec();
    nombres.sort();
    nombres
}

fn cambian_secundarios(secundarios: &[String], inicial: &Valores) -> bool {
    ordenados(secundarios) != ordenados(&separar(valor(inicial, "groups")))
}

/// `-g` y `-G`, solo si cambiaron respecto de `inicial`.
pub fn partes_grupos(primario: &str, secundarios: &[String], inicial: &Valores) -> Vec<String> {
    let mut resultado = Vec::new();
    if !primario.is_empty() && primario != valor(inicial, "group") {
        resultado.extend(["-g".to_owned(), citar(primario)]);
    }
    if cambian_secundarios(secundarios, inicial) {
        resultado.extend(["-G".to_owned(), citar(&ordenados(secundarios).join(","))]);
    }
    resultado
}

fn validar_usuario(datos: &Datos, inicial: &Valores, clave: &str, repetida: &str) -> Option<String> {
    let formulario = datos.tipo.formulario();
    if let Some(error) = validar_base(formulario, &datos.valores) {
        return Some(error);
    }
    if clave != repetida {
        return Some("Las contraseñas no coinciden".to_owned());
    }
    if clave.contains(['\n', '\r']) {
        return Some(CLAVE_CON_SALTO.to_owned());
    }

    let marcadas = normalizar_banderas(formulario, &datos.banderas);
    // chpasswd reemplaza la contraseña entera, también la marca del bloqueo.
    if datos.tipo.modifica() && marcadas.contains(&"-L") && !clave.is_empty() {
        return Some(BLOQUEO_CON_CLAVE.to_owned());
    }
    if !datos.tipo.modifica() {
        // -U crea un grupo con el nombre del usuario: no tiene sentido pedirlo
        // y a la vez elegir otro grupo primario.
        if marcadas.contains(&"-U") && !datos.primario.is_empty() {
            return Some(
                "No marque un grupo primario si pidió crear un grupo con el mismo nombre del usuario (-U)".to_owned(),
            );
        }
        return None;
    }

    let valores = limpiar(formulario, &datos.valores);
    let nuevo = valor(&valores, "newname");
    if !nuevo.is_empty() && !nombre_valido(nuevo) {
        return Some(formulario.mensaje_invalido.to_owned());
    }
    // Dependencias que usermod rechazaría con un error poco claro.
    if marcadas.contains(&"-a") {
        if !cambian_secundarios(&datos.secundarios, inicial) {
            return Some("La opción -a solo se puede usar junto con un cambio de grupos secundarios".to_owned());
        }
        if datos.secundarios.is_empty() {
            return Some("Marque al menos un grupo secundario: con -a y ninguno marcado no se agrega nada".to_owned());
        }
    }
    let cambia_home = cambiados(formulario, &valores, inicial).iter().any(|(parametro, _)| *parametro == "-d");
    if marcadas.contains(&"-m") && !cambia_home {
        return Some("La opción -m solo se puede usar junto con un cambio de directorio personal".to_owned());
    }
    if sin_parametros(datos, inicial) && clave.is_empty() {
        return Some(SIN_CAMBIOS.to_owned());
    }
    None
}

/// Nombre con el que queda la cuenta o el grupo tras renombrarlo.
pub fn nombre_final(valores: &Valores, clave_nombre: &str) -> String {
    let nuevo = valor(valores, "newname").trim();
    if nuevo.is_empty() { valor(valores, clave_nombre).trim().to_owned() } else { nuevo.to_owned() }
}

fn validar_grupo(datos: &Datos, inicial: &Valores) -> Option<String> {
    let formulario = datos.tipo.formulario();
    let error = validar_base(formulario, &datos.valores);
    if error.is_some() || !datos.tipo.modifica() {
        return error;
    }
    let valores = limpiar(formulario, &datos.valores);
    let nuevo = valor(&valores, "newname");
    if !nuevo.is_empty() && !nombre_valido(nuevo) {
        return Some(formulario.mensaje_invalido.to_owned());
    }
    let cambian = ordenados(&datos.miembros) != ordenados(&separar(valor(inicial, "members")));
    if sin_parametros(datos, inicial) && !cambian {
        return Some(SIN_CAMBIOS.to_owned());
    }
    None
}

fn extra(datos: &Datos, inicial: &Valores) -> Vec<String> {
    if datos.tipo.de_usuario() { partes_grupos(&datos.primario, &datos.secundarios, inicial) } else { Vec::new() }
}

/// El comando del formulario con esos datos, y el error que impide
/// ejecutarlo, si lo hay.
pub fn armar(datos: &Datos, inicial: &Valores, clave: &str, repetida: &str) -> (String, Option<String>) {
    let formulario = datos.tipo.formulario();
    let error = if datos.tipo.de_usuario() {
        validar_usuario(datos, inicial, clave, repetida)
    } else {
        validar_grupo(datos, inicial)
    };
    (comando(formulario, &datos.valores, inicial, &datos.banderas, &extra(datos, inicial)), error)
}

/// No hay nada que pedirle al comando del formulario: puede que el único
/// cambio sea la contraseña o los miembros.
pub fn sin_parametros(datos: &Datos, inicial: &Valores) -> bool {
    partes(datos.tipo.formulario(), &datos.valores, inicial, &datos.banderas, &extra(datos, inicial)).is_empty()
}
