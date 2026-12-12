//! Cómo se le manda un comando al servidor: con sudo, dentro de un
//! contenedor, y cómo se corta en líneas lo que contesta.
//!
//! Aquí solo se arma texto. Quien lo ejecuta es `remoto`.

use std::collections::VecDeque;

use crate::ResultadoComando;
use crate::shell::citar;

/// Segundos que se espera a un comando si quien lo pide no dice otra cosa.
pub const TIEMPO_COMANDO: u64 = 30;

/// Tamaño de lectura del canal y de los bloques que se envían.
pub const BLOQUE_LECTURA: usize = 32768;

pub const CONEXION_PERDIDA: &str =
    "Se perdió la conexión con el servidor. Desconéctese y vuelva a conectarse.";

/// El comando envuelto en sudo y lo que hay que darle por la entrada.
///
/// `sudo -S` lee la contraseña por la entrada y `-p ''` suprime el pedido,
/// para que no ensucie la salida. sudo consume solo la primera línea (la
/// contraseña); el resto le llega al comando.
pub fn envolver_sudo(
    comando: &str,
    clave: Option<&str>,
    entrada: Option<&str>,
) -> (String, Option<String>) {
    let envuelto = format!("sudo -S -p '' -- /bin/sh -c {}", citar(comando));
    let mut datos = String::new();
    if let Some(clave) = clave.filter(|c| !c.is_empty()) {
        datos.push_str(clave);
        datos.push('\n');
    }
    datos.push_str(entrada.unwrap_or_default());
    (envuelto, (!datos.is_empty()).then_some(datos))
}

/// El contenedor dentro del cual se está trabajando.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contenedor {
    pub id: String,
    pub nombre: String,
    pub imagen: String,
    /// Ruta del binario de docker (o podman) en el servidor.
    pub docker: String,
    /// Si docker necesita sudo en el servidor.
    pub sudo: bool,
    /// La contraseña de sudo, si hace falta.
    pub clave: Option<String>,
    /// Usuario con el que se entra.
    pub usuario: String,
}

impl Contenedor {
    pub fn descripcion(&self) -> String {
        format!("«{}» ({})", self.nombre, self.imagen)
    }
}

/// El comando y su entrada tal como hay que enviarlos al servidor.
///
/// Fuera de un contenedor no cambia nada. Dentro, el comando va en un
/// `docker exec` (como root con `-u 0`: los contenedores casi nunca tienen
/// sudo), y si docker necesita sudo la contraseña va primero por la entrada.
/// `sudo -k` obliga a que la pida siempre: si la tuviera en caché no la
/// leería, y le llegaría al comando del contenedor como parte de sus datos.
pub fn destino(
    contenedor: Option<&Contenedor>,
    comando: &str,
    entrada: Option<&str>,
    como_root: bool,
) -> (String, Option<String>) {
    let Some(contenedor) = contenedor else {
        return (comando.to_string(), entrada.map(String::from));
    };
    let envuelto = format!(
        "{} exec -i {}{} sh -c {}",
        citar(&contenedor.docker),
        if como_root { "-u 0 " } else { "" },
        citar(&contenedor.id),
        citar(comando)
    );
    if !contenedor.sudo {
        return (envuelto, entrada.map(String::from));
    }
    let mut datos = String::new();
    if let Some(clave) = contenedor.clave.as_deref().filter(|c| !c.is_empty()) {
        datos.push_str(clave);
        datos.push('\n');
    }
    datos.push_str(entrada.unwrap_or_default());
    (
        format!("sudo -k -S -p '' -- {envuelto}"),
        (!datos.is_empty()).then_some(datos),
    )
}

pub fn mensaje_contenedor_perdido(contenedor: &Contenedor) -> String {
    format!(
        "El contenedor {} ya no está en marcha. Pulse «Salir del contenedor» en el panel para volver a \
         trabajar en el servidor.",
        contenedor.descripcion()
    )
}

/// Lo que responde Docker cuando el contenedor ya no puede recibir comandos.
const SIN_CONTENEDOR: [&str; 4] = [
    "is not running",
    "no such container",
    "is paused",
    "is restarting",
];

/// Si el resultado dice que el contenedor se detuvo o ya no existe.
pub fn contenedor_perdido(resultado: &ResultadoComando) -> bool {
    if resultado.ok() {
        return false;
    }
    let texto = format!("{}{}", resultado.stderr, resultado.stdout).to_lowercase();
    texto.contains("error response from daemon")
        && SIN_CONTENEDOR.iter().any(|frase| texto.contains(frase))
}

/// Corta en líneas la salida de un comando a medida que llega.
///
/// El retorno de carro también termina línea: 7-Zip y rar dibujan el
/// porcentaje reescribiendo la misma con `\r`, y sin esto el avance no
/// llegaría hasta el final. Trabaja con bytes y decodifica cada línea
/// entera, así un carácter partido entre dos bloques no se rompe.
pub struct CorteLineas {
    pendiente: Vec<u8>,
    /// El bloque anterior terminó en `\r`: un `\n` inmediato es el mismo fin
    /// de línea.
    tras_retorno: bool,
    ultimas: VecDeque<String>,
    recordadas: usize,
}

impl CorteLineas {
    /// `recordadas` es cuántas líneas se guardan para explicar un fallo.
    pub fn nuevo(recordadas: usize) -> Self {
        Self {
            pendiente: Vec::new(),
            tras_retorno: false,
            ultimas: VecDeque::new(),
            recordadas,
        }
    }

    /// Recibe un bloque y devuelve las líneas que quedaron completas.
    pub fn agregar(&mut self, bloque: &[u8]) -> Vec<String> {
        let mut lineas = Vec::new();
        for &byte in bloque {
            let tras_retorno = std::mem::replace(&mut self.tras_retorno, byte == b'\r');
            match byte {
                b'\n' if tras_retorno => {}
                b'\n' | b'\r' => lineas.push(self.cerrar()),
                otro => self.pendiente.push(otro),
            }
        }
        lineas
    }

    /// Lo que quedó sin fin de línea cuando el comando terminó.
    pub fn terminar(&mut self) -> Option<String> {
        (!self.pendiente.is_empty()).then(|| self.cerrar())
    }

    /// Las últimas líneas, una por renglón.
    pub fn ultimas(&self) -> String {
        self.ultimas
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn cerrar(&mut self) -> String {
        let linea = String::from_utf8_lossy(&std::mem::take(&mut self.pendiente)).into_owned();
        if self.recordadas > 0 {
            if self.ultimas.len() == self.recordadas {
                self.ultimas.pop_front();
            }
            self.ultimas.push_back(linea.clone());
        }
        linea
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sudo_envuelve_en_sh_y_pasa_la_clave_primero() {
        assert_eq!(
            envolver_sudo("id -un", Some("s3creta"), None),
            (
                "sudo -S -p '' -- /bin/sh -c 'id -un'".to_string(),
                Some("s3creta\n".to_string())
            )
        );
        assert_eq!(
            envolver_sudo("chpasswd", Some("x"), Some("ana:clave\n")),
            (
                "sudo -S -p '' -- /bin/sh -c chpasswd".to_string(),
                Some("x\nana:clave\n".to_string())
            )
        );
        // Sin clave y sin entrada no se manda nada.
        assert_eq!(envolver_sudo("true", None, None).1, None);
        assert_eq!(envolver_sudo("true", Some(""), Some("")).1, None);
    }

    fn contenedor(sudo: bool, clave: Option<&str>) -> Contenedor {
        Contenedor {
            id: "abc123".into(),
            nombre: "web".into(),
            imagen: "nginx:1.27".into(),
            docker: "/usr/bin/docker".into(),
            sudo,
            clave: clave.map(String::from),
            usuario: String::new(),
        }
    }

    #[test]
    fn fuera_de_un_contenedor_no_cambia_nada() {
        assert_eq!(
            destino(None, "ls -la", Some("x"), true),
            ("ls -la".to_string(), Some("x".to_string()))
        );
    }

    #[test]
    fn dentro_va_por_docker_exec() {
        let c = contenedor(false, None);
        assert_eq!(
            destino(Some(&c), "ls -la", None, false).0,
            "/usr/bin/docker exec -i abc123 sh -c 'ls -la'"
        );
        assert_eq!(
            destino(Some(&c), "ls -la", None, true).0,
            "/usr/bin/docker exec -i -u 0 abc123 sh -c 'ls -la'"
        );
    }

    #[test]
    fn si_docker_necesita_sudo_la_clave_va_antes_que_los_datos() {
        let c = contenedor(true, Some("s3creta"));
        assert_eq!(
            destino(Some(&c), "cat", Some("hola"), false),
            (
                "sudo -k -S -p '' -- /usr/bin/docker exec -i abc123 sh -c cat".to_string(),
                Some("s3creta\nhola".to_string())
            )
        );
        assert_eq!(
            destino(Some(&contenedor(true, None)), "true", None, false).1,
            None
        );
    }

    #[test]
    fn reconoce_cuando_docker_dice_que_el_contenedor_ya_no_esta() {
        let perdido = ResultadoComando::nuevo(
            "",
            "Error response from daemon: Container abc is not running",
            1,
        );
        assert!(contenedor_perdido(&perdido));
        for frase in [
            "No such container: x",
            "container x is paused",
            "Container x is restarting",
        ] {
            assert!(contenedor_perdido(&ResultadoComando::nuevo(
                "",
                &format!("Error response from daemon: {frase}"),
                1
            )));
        }
        // Si terminó bien, o el error es otro, no.
        assert!(!contenedor_perdido(&ResultadoComando::nuevo(
            "is not running",
            "",
            0
        )));
        assert!(!contenedor_perdido(&ResultadoComando::nuevo(
            "",
            "ls: is not running",
            2
        )));
        assert_eq!(
            mensaje_contenedor_perdido(&contenedor(false, None)),
            "El contenedor «web» (nginx:1.27) ya no está en marcha. Pulse «Salir del contenedor» en el panel \
             para volver a trabajar en el servidor."
        );
    }

    #[test]
    fn corta_por_salto_de_linea_y_por_retorno_de_carro() {
        let mut corte = CorteLineas::nuevo(40);
        assert_eq!(
            corte.agregar(b"uno\ndos\r\ntres\r 50%\r100%"),
            vec!["uno", "dos", "tres", " 50%"]
        );
        assert_eq!(corte.agregar(b" listo\n"), vec!["100% listo"]);
        assert_eq!(corte.terminar(), None);
        assert_eq!(corte.agregar(b"sin fin"), Vec::<String>::new());
        assert_eq!(corte.terminar(), Some("sin fin".to_string()));
    }

    #[test]
    fn un_caracter_partido_entre_dos_bloques_no_se_rompe() {
        // Review Focus 4. «ñ» son dos bytes: 0xC3 0xB1.
        let mut corte = CorteLineas::nuevo(40);
        assert_eq!(corte.agregar(b"a\xC3"), Vec::<String>::new());
        assert_eq!(corte.agregar(b"\xB1o\n"), vec!["año"]);
        // Bytes que no son UTF-8 se reemplazan, no se pierden las líneas.
        assert_eq!(corte.agregar(b"mal\xFF\n"), vec!["mal\u{FFFD}"]);
    }

    #[test]
    fn recuerda_solo_las_ultimas() {
        let mut corte = CorteLineas::nuevo(2);
        corte.agregar(b"a\nb\nc\n");
        assert_eq!(corte.ultimas(), "b\nc");
    }
}
