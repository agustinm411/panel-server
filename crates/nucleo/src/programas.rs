//! Administrador de programas: el filtro de la lista y los textos que se
//! muestran. Los comandos de cada gestor están en `paquetes`.

use crate::ResultadoComando;
use crate::paquetes::{Estado, Gestor, Paquete, es_critico};

#[cfg(test)]
mod tests;

pub const SIN_GESTOR: &str = "No se reconoció el gestor de paquetes del servidor. \
El administrador de programas funciona con apt, dnf, yum y pacman.";

/// Qué paquetes se muestran, en el orden del desplegable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    Todos,
    Instalados,
    Disponibles,
}

impl Modo {
    pub const TODOS: [Modo; 3] = [Modo::Todos, Modo::Instalados, Modo::Disponibles];

    pub fn texto(self) -> &'static str {
        match self {
            Modo::Todos => "Todos",
            Modo::Instalados => "Instalados",
            Modo::Disponibles => "Disponibles",
        }
    }

    fn admite(self, estado: Estado) -> bool {
        match self {
            Modo::Todos => true,
            Modo::Instalados => estado != Estado::Disponible,
            Modo::Disponibles => estado == Estado::Disponible,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accion {
    Instalar,
    Desinstalar,
    Purgar,
}

impl Accion {
    pub fn titulo(self) -> &'static str {
        match self {
            Accion::Instalar => "Instalar",
            Accion::Desinstalar => "Desinstalar",
            Accion::Purgar => "Purgar configuración",
        }
    }

    pub fn purga(self) -> bool {
        self == Accion::Purgar
    }
}

// --- Lista y filtro ----------------------------------------------------------

pub fn resumen_listado(paquetes: &[Paquete], aviso: &str) -> String {
    let instalados = paquetes.iter().filter(|p| p.estado != Estado::Disponible).count();
    format!("{} paquetes en total, {instalados} instalados.{aviso}", paquetes.len())
}

/// Las posiciones de los paquetes que pasan el filtro. Es en memoria: no
/// se le vuelve a preguntar nada al servidor.
pub fn posiciones(paquetes: &[Paquete], texto: &str, modo: Modo) -> Vec<usize> {
    let texto = texto.trim().to_lowercase();
    paquetes
        .iter()
        .enumerate()
        .filter(|(_, p)| modo.admite(p.estado) && (texto.is_empty() || p.nombre.to_lowercase().contains(&texto)))
        .map(|(i, _)| i)
        .collect()
}

pub fn filtrar<'a>(paquetes: &'a [Paquete], texto: &str, modo: Modo) -> Vec<&'a Paquete> {
    posiciones(paquetes, texto, modo).into_iter().map(|i| &paquetes[i]).collect()
}

pub fn resumen_visibles(cantidad: usize) -> String {
    if cantidad == 1 { "1 paquete encontrado".to_owned() } else { format!("{cantidad} paquetes encontrados") }
}

/// El resumen de lo encontrado y, si no se muestra todo, cuánto se ve.
pub fn leyenda(cantidad: usize, mostrados: usize) -> String {
    let resumen = resumen_visibles(cantidad);
    if mostrados < cantidad { format!("{resumen}. Se muestran los primeros {mostrados}.") } else { resumen }
}

pub fn texto_detalle(gestor: Gestor, resultado: &ResultadoComando) -> String {
    if resultado.stdout.trim().is_empty() {
        let mensaje = resultado.stderr.trim().to_owned();
        return if mensaje.is_empty() {
            "El servidor no devolvió información sobre este paquete.".to_owned()
        } else {
            mensaje
        };
    }
    let campos = gestor.leer_detalle(&resultado.stdout);
    campos.iter().map(|(clave, valor)| format!("{clave}: {valor}")).collect::<Vec<_>>().join("\n")
}

/// Si la acción tiene sentido con el paquete en ese estado.
pub fn posible(accion: Accion, estado: Estado) -> bool {
    match accion {
        Accion::Instalar => estado == Estado::Disponible,
        Accion::Desinstalar => estado == Estado::Instalado,
        Accion::Purgar => matches!(estado, Estado::Instalado | Estado::SoloConfig),
    }
}

pub fn no_aplica(accion: Accion, nombre: &str) -> String {
    match accion {
        Accion::Instalar => format!("«{nombre}» ya está instalado."),
        Accion::Desinstalar | Accion::Purgar => format!("«{nombre}» no está instalado."),
    }
}

// --- Operaciones ---------------------------------------------------------------

pub fn confirma_instalar(nombre: &str) -> String {
    format!("¿Confirma la instalación de «{nombre}»?\n\nSe instalarán también las dependencias que haga falta.")
}

/// El texto de la confirmación, con el aviso si algún paquete es crítico.
pub fn mensaje_confirmacion(nombre: &str, purgar: bool, afectados: Option<&[String]>) -> String {
    let accion = if purgar { "la purga de su configuración" } else { "la desinstalación" };
    let mut mensaje = format!("¿Confirma {accion} de «{nombre}»?");

    if let Some(afectados) = afectados {
        let cantidad = afectados.len();
        let paquetes = if cantidad == 1 { "paquete" } else { "paquetes" };
        mensaje += &format!("\n\nLa operación afecta a {cantidad} {paquetes}:");
    }

    let propio = [nombre.to_owned()];
    let criticos: Vec<&str> =
        afectados.unwrap_or(&propio).iter().map(String::as_str).filter(|p| es_critico(p)).take(5).collect();
    if !criticos.is_empty() {
        mensaje += &format!(
            "\n\nATENCIÓN: entre ellos hay paquetes del sistema ({}). Quitarlos puede dejar el servidor sin \
             arrancar o sin acceso por SSH.",
            criticos.join(", ")
        );
    }
    mensaje
}

/// Lo que dijo la simulación: los paquetes afectados, o por qué no se
/// puede seguir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Simulacion {
    Seguir(Vec<String>),
    Bloqueada { estado: String, encabezado: String },
}

pub fn interpretar_simulacion(gestor: Gestor, nombre: &str, resultado: &ResultadoComando) -> Simulacion {
    if !resultado.ok() {
        return Simulacion::Bloqueada {
            estado: format!("No se pudo comprobar la operación sobre «{nombre}»"),
            encabezado: "El gestor no pudo simular la operación, así que no se ejecutó nada:".to_owned(),
        };
    }
    let afectados = gestor.leer_simulacion(&resultado.stdout);
    // El paquete en cuestión tiene que aparecer: si la lista sale vacía, la
    // simulación no entendió la orden y es mejor no seguir a ciegas.
    if afectados.is_empty() {
        return Simulacion::Bloqueada {
            estado: format!("El gestor no informó ningún cambio para «{nombre}»"),
            encabezado: "El gestor no informó ningún paquete afectado. No se ejecutó nada.".to_owned(),
        };
    }
    Simulacion::Seguir(afectados)
}

pub fn titulo_operacion(accion: Accion, nombre: &str) -> String {
    match accion {
        Accion::Instalar => format!("Instalación de {nombre}"),
        Accion::Desinstalar | Accion::Purgar => format!("{} - {nombre}", accion.titulo()),
    }
}

pub fn descripcion_operacion(accion: Accion, nombre: &str) -> String {
    match accion {
        Accion::Instalar => format!("Instalando «{nombre}». Esto puede tardar varios minutos..."),
        Accion::Desinstalar | Accion::Purgar => format!("{} «{nombre}»...", accion.titulo()),
    }
}

pub fn encabezado_operacion(resultado: &ResultadoComando) -> String {
    if resultado.ok() {
        "La operación terminó correctamente. Esto respondió el servidor:".to_owned()
    } else {
        format!("La operación falló (código {}). Esto respondió el servidor:", resultado.estado)
    }
}

pub fn estado_operacion(titulo: &str, ok: bool) -> String {
    format!("{titulo}: {}", if ok { "terminada correctamente" } else { "falló" })
}

/// Todo lo que dijo el servidor: los gestores informan por las dos salidas.
pub fn texto_resultado(resultado: &ResultadoComando) -> String {
    let partes: Vec<&str> = [resultado.stdout.trim(), resultado.stderr.trim()].into_iter().filter(|p| !p.is_empty()).collect();
    if partes.is_empty() { "El gestor terminó sin devolver ningún mensaje.".to_owned() } else { partes.join("\n") }
}
