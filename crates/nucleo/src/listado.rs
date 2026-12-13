//! Listado de carpetas del servidor remoto: el comando y cómo leerlo.
//!
//! Lo usan el administrador de archivos y el selector de archivos.

use crate::ResultadoComando;
use crate::shell::citar;

/// Formato de `find -printf`: un registro por entrada, terminado en NUL para
/// que los nombres con saltos de línea no rompan el listado. Los campos van
/// separados por tabulador y el nombre va último: si el nombre tuviera un
/// tabulador, el corte limitado lo deja intacto.
///
/// `%y` tipo, `%Y` tipo del destino (si es enlace), `%m` modo octal, `%M`
/// modo rwx, `%u` usuario, `%g` grupo, `%s` tamaño, `%T` fecha, `%f` nombre.
pub const FORMATO_FIND: &str = r"%y\t%Y\t%m\t%M\t%u\t%g\t%s\t%TY-%Tm-%Td %TH:%TM\t%f\0";

/// Lo mismo que [`FORMATO_FIND`] para cuando `find` no tiene `-printf`: el de
/// busybox, que traen muchos contenedores. Los tres patrones cubren los
/// archivos ocultos sin `.` ni `..`; los que no coinciden con nada quedan tal
/// cual y el primer `[` los descarta. Los tabuladores del formato de `stat`
/// son literales: `-c` no entiende `\t`.
pub const LISTAR_SIN_PRINTF: &str = concat!(
    "for f in * .[!.]* ..?*; do\n",
    "  [ -e \"$f\" ] || [ -L \"$f\" ] || continue\n",
    "  if [ -L \"$f\" ]; then t=l\n",
    "    if [ -d \"$f\" ]; then d=d; elif [ -e \"$f\" ]; then d=f; else d=N; fi\n",
    "  elif [ -d \"$f\" ]; then t=d; d=d\n",
    "  else t=f; d=f; fi\n",
    "  printf '%s\\t%s\\t%s\\t%.16s\\t%s\\0' \"$t\" \"$d\" ",
    "\"$(stat -c '%a\t%A\t%U\t%G\t%s' -- \"$f\")\" ",
    "\"$(stat -c '%y' -- \"$f\")\" \"$f\"\n",
    "done\n",
);

/// Una entrada de una carpeta.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Entrada {
    pub nombre: String,
    /// `d` carpeta, `l` enlace, `f` archivo (u otra letra de `find`).
    pub tipo: String,
    /// Tipo de aquello a lo que apunta un enlace.
    pub destino: String,
    pub modo: u32,
    pub permisos: String,
    pub usuario: String,
    pub grupo: String,
    pub tamano: String,
    pub fecha: String,
}

/// Comando que imprime la ruta real, un NUL y luego un registro por
/// entrada. El NUL marca dónde termina la ruta aunque tenga saltos de línea.
pub fn comando_listar(ruta: &str) -> String {
    format!(
        "cd {} && pwd && printf '\\0' && if find . -maxdepth 0 -printf '' 2>/dev/null; then \
         find . -maxdepth 1 -mindepth 1 -printf {}; else {}fi",
        citar(ruta),
        citar(FORMATO_FIND),
        LISTAR_SIN_PRINTF
    )
}

/// Parte la salida de `comando_listar` en la ruta real y los registros.
pub fn separar_ruta(salida: &str) -> Option<(&str, &str)> {
    salida.split_once("\n\0")
}

/// Convierte la salida de `comando_listar` (sin la línea de `pwd`) en una
/// entrada por registro, las carpetas primero y cada bloque por nombre.
pub fn parsear(crudo: &str) -> Vec<Entrada> {
    let mut entradas: Vec<Entrada> = crudo
        .split('\0')
        .filter(|registro| !registro.is_empty())
        .filter_map(|registro| {
            let campos: Vec<&str> = registro.splitn(9, '\t').collect();
            let [tipo, destino, modo, permisos, usuario, grupo, tamano, fecha, nombre] =
                campos[..]
            else {
                return None;
            };
            Some(Entrada {
                nombre: nombre.to_string(),
                tipo: tipo.to_string(),
                destino: destino.to_string(),
                modo: u32::from_str_radix(modo, 8).unwrap_or(0),
                permisos: permisos.to_string(),
                usuario: usuario.to_string(),
                grupo: grupo.to_string(),
                tamano: tamano.to_string(),
                fecha: fecha.to_string(),
            })
        })
        .collect();
    entradas.sort_by_cached_key(|e| (e.tipo != "d", e.nombre.to_lowercase()));
    entradas
}

/// Una carpeta, o un enlace que apunta a una.
pub fn es_navegable(entrada: &Entrada) -> bool {
    entrada.tipo == "d" || (entrada.tipo == "l" && entrada.destino == "d")
}

/// El tipo dicho con palabras, que es como lo lee el lector de pantalla.
pub fn descripcion_tipo(entrada: &Entrada) -> &'static str {
    match entrada.tipo.as_str() {
        "d" => "Carpeta",
        "l" if entrada.destino == "d" => "Enlace a carpeta",
        "l" => "Enlace",
        _ => "Archivo",
    }
}

/// Un tamaño en bytes con la unidad que mejor se lee. Lo que no es un
/// número se devuelve tal cual.
pub fn tamano_legible(bytes: &str) -> String {
    match bytes.trim().parse::<f64>() {
        Ok(valor) => tamano(valor),
        Err(_) => bytes.to_string(),
    }
}

/// Lo mismo, para un número de bytes.
pub fn tamano_bytes(bytes: u64) -> String {
    tamano(bytes as f64)
}

fn tamano(mut valor: f64) -> String {
    for unidad in ["B", "KB", "MB", "GB"] {
        if valor < 1024.0 {
            return if unidad == "B" { format!("{valor:.0} {unidad}") } else { format!("{valor:.1} {unidad}") };
        }
        valor /= 1024.0;
    }
    format!("{valor:.1} TB")
}

// --- Tamaño de una carpeta --------------------------------------------------

/// Segundos que puede tardar `du` en una carpeta. Lo corta `timeout` en el
/// servidor, no solo la espera de este lado: si no, seguiría recorriendo el
/// disco.
pub const LIMITE_TAMANO: u32 = 60;

/// Comando que mide lo que ocupa el contenido de una carpeta.
///
/// El primer renglón dice en qué viene el total: `b` bytes reales, como la
/// columna de los archivos, o `k` kilobytes ocupados en disco, del `du` de
/// busybox, que no tiene `-b`. `-x` no sale del sistema de archivos. `timeout
/// 1 true` descarta el `timeout` de busybox viejo, que solo entiende
/// `-t SEGUNDOS`.
pub fn comando_tamano(ruta: &str) -> String {
    let du = format!(
        "T=; if timeout 1 true 2>/dev/null; then T='timeout {LIMITE_TAMANO}'; fi; \
         if du -sxb /dev/null >/dev/null 2>&1; then echo b; $T du -sxb -- \"$1\"; \
         else echo k; $T du -sxk -- \"$1\"; fi"
    );
    format!("sh -c {} sh {}", citar(&du), citar(ruta))
}

/// Lo que ocupa una carpeta, como lo muestra la tabla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tamano {
    pub bytes: Option<u64>,
    pub texto: String,
    /// `du` no pudo leer alguna subcarpeta: el total se queda corto.
    pub parcial: bool,
    /// Se cortó por [`LIMITE_TAMANO`].
    pub agotado: bool,
    pub motivo: String,
}

/// Lee la salida de [`comando_tamano`].
pub fn leer_tamano(resultado: &ResultadoComando) -> Tamano {
    let (unidad, resto) = resultado.stdout.split_once('\n').unwrap_or((&resultado.stdout, ""));
    let cantidad = resto.split_whitespace().next().and_then(|c| c.parse::<u64>().ok());
    let Some(cantidad) = cantidad else {
        // Sin total: se cortó por tiempo (124 el timeout de GNU, 143 el de
        // busybox, 137 si hubo que matarlo) o du no pudo ni empezar.
        let agotado = matches!(resultado.estado, 124 | 137 | 143);
        let motivo = if agotado {
            format!("Tardó más de {LIMITE_TAMANO} s en medirse")
        } else if resultado.stderr.trim().is_empty() {
            "No se pudo medir".to_string()
        } else {
            resultado.stderr.trim().to_string()
        };
        return Tamano { bytes: None, texto: "—".to_string(), parcial: false, agotado, motivo };
    };

    let aproximado = unidad.trim() == "k";
    let bytes = if aproximado { cantidad.saturating_mul(1024) } else { cantidad };
    let parcial = !resultado.ok();
    let mut texto = tamano_legible(&bytes.to_string());
    let mut motivos = Vec::new();
    if parcial {
        texto = format!("≥ {texto}");
        motivos.push("No se pudo leer todo su contenido: el total es un mínimo");
    }
    if aproximado {
        motivos.push("Espacio ocupado en disco: el servidor no puede medir el tamaño exacto");
    }
    Tamano { bytes: Some(bytes), texto, parcial, agotado: false, motivo: motivos.join(". ") }
}

/// Mensajes con los que el servidor indica que falta permiso, en las dos
/// localizaciones que suelen estar instaladas.
const FALTA_PERMISO: [&str; 6] = [
    "permission denied",
    "permiso denegado",
    "operation not permitted",
    "operación no permitida",
    "not permitted",
    "no se permite",
];

/// True si el comando falló porque el usuario no tenía permiso.
pub fn falta_permiso(resultado: &ResultadoComando) -> bool {
    let texto = format!("{}{}", resultado.stderr, resultado.stdout).to_lowercase();
    FALTA_PERMISO.iter().any(|pista| texto.contains(pista))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ResultadoComando;

    fn leer(stdout: &str, stderr: &str, estado: i32) -> Tamano {
        leer_tamano(&ResultadoComando::nuevo(stdout, stderr, estado))
    }

    #[test]
    fn bytes_exactos() {
        let t = leer("b\n300005\t/srv/app\n", "", 0);
        assert_eq!(t.bytes, Some(300005));
        assert_eq!(t.texto, "293.0 KB");
        assert_eq!(t.motivo, "");
    }

    #[test]
    fn sin_permiso_en_una_subcarpeta_es_parcial() {
        let t = leer(
            "b\n4096\t/srv/app\n",
            "du: cannot read directory '/srv/app/s': Permission denied\n",
            1,
        );
        assert!(t.parcial);
        assert_eq!(t.texto, "≥ 4.0 KB");
    }

    #[test]
    fn busybox_da_kilobytes() {
        let t = leer("k\n12\t/srv/app\n", "", 0);
        assert_eq!(t.bytes, Some(12 * 1024));
        assert!(t.motivo.contains("disco"));
    }

    #[test]
    fn cortado_por_timeout() {
        for estado in [124, 143] {
            let t = leer("b\n", "", estado);
            assert!(t.agotado);
            assert_eq!(t.texto, "—");
            assert_eq!(t.motivo, "Tardó más de 60 s en medirse");
        }
    }

    #[test]
    fn error_de_du() {
        let t = leer("b\n", "du: cannot access '/x': No such file or directory\n", 1);
        assert!(!t.agotado);
        assert_eq!(t.bytes, None);
        assert!(t.motivo.contains("No such file"));
    }

    #[test]
    fn sin_total_ni_mensaje() {
        assert_eq!(leer("b\n", "", 1).motivo, "No se pudo medir");
    }

    const CRUDO: &str = "f\tf\t644\t-rw-r--r--\troot\troot\t12\t2026-01-02 03:04\tzeta\0\
                         d\td\t755\tdrwxr-xr-x\troot\troot\t4096\t2026-01-02 03:04\tBeta\0\
                         f\tf\t600\t-rw-------\tana\tana\t5\t2026-01-02 03:04\talfa\0";

    #[test]
    fn carpetas_primero_y_luego_por_nombre() {
        let e = parsear(CRUDO);
        let nombres: Vec<_> = e.iter().map(|x| x.nombre.as_str()).collect();
        assert_eq!(nombres, ["Beta", "alfa", "zeta"]);
    }

    #[test]
    fn lee_todos_los_campos() {
        let e = &parsear(CRUDO)[1];
        assert_eq!(e.modo, 0o600);
        assert_eq!(e.permisos, "-rw-------");
        assert_eq!((e.usuario.as_str(), e.grupo.as_str()), ("ana", "ana"));
        assert_eq!(e.tamano, "5");
        assert_eq!(e.fecha, "2026-01-02 03:04");
        assert_eq!((e.tipo.as_str(), e.destino.as_str()), ("f", "f"));
    }

    #[test]
    fn nombre_con_tabulador_y_salto_de_linea_queda_entero() {
        let raro = "f\tf\t644\t-rw-r--r--\tu\tg\t1\t2026-01-02 03:04\ta\tb\nc\0";
        let e = parsear(raro);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].nombre, "a\tb\nc");
    }

    #[test]
    fn registro_incompleto_se_descarta() {
        assert!(parsear("f\tf\t644\0").is_empty());
        assert!(parsear("").is_empty());
    }

    #[test]
    fn modo_no_octal_vale_cero() {
        let e = parsear("f\tf\t9z\t-\tu\tg\t1\tx\tn\0");
        assert_eq!(e[0].modo, 0);
    }

    #[test]
    fn tamanos_legibles() {
        assert_eq!(tamano_legible("512"), "512 B");
        assert_eq!(tamano_legible("1536"), "1.5 KB");
        assert_eq!(tamano_legible("1073741824"), "1.0 GB");
        assert_eq!(tamano_legible("1125899906842624"), "1024.0 TB");
        assert_eq!(tamano_legible("x"), "x");
    }

    fn entrada(tipo: &str, destino: &str) -> Entrada {
        Entrada { tipo: tipo.into(), destino: destino.into(), ..Entrada::default() }
    }

    #[test]
    fn navegable_es_carpeta_o_enlace_a_carpeta() {
        assert!(es_navegable(&entrada("d", "d")));
        assert!(es_navegable(&entrada("l", "d")));
        assert!(!es_navegable(&entrada("l", "f")));
        assert!(!es_navegable(&entrada("f", "f")));
    }

    #[test]
    fn tipos_con_palabras() {
        assert_eq!(descripcion_tipo(&entrada("d", "d")), "Carpeta");
        assert_eq!(descripcion_tipo(&entrada("l", "d")), "Enlace a carpeta");
        assert_eq!(descripcion_tipo(&entrada("l", "N")), "Enlace");
        assert_eq!(descripcion_tipo(&entrada("f", "f")), "Archivo");
    }

    #[test]
    fn comando_listar_cita_la_ruta() {
        let c = comando_listar("/a b");
        assert!(c.starts_with("cd '/a b' && pwd && printf '\\0' && if find . -maxdepth 0 -printf '' 2>/dev/null; then find . -maxdepth 1 -mindepth 1 -printf '%y\\t%Y\\t%m\\t%M\\t%u\\t%g\\t%s\\t%TY-%Tm-%Td %TH:%TM\\t%f\\0'; else for f in * .[!.]* ..?*; do\n"));
        assert!(c.ends_with("done\nfi"));
    }

    #[test]
    fn separar_ruta_aguanta_saltos_de_linea_en_la_ruta() {
        assert_eq!(separar_ruta("/a\nb\n\0f\tx\0"), Some(("/a\nb", "f\tx\0")));
        assert_eq!(separar_ruta("/\n\0"), Some(("/", "")));
        assert_eq!(separar_ruta("sin nada"), None);
        assert_eq!(separar_ruta(""), None);
    }

    #[test]
    fn comando_tamano_pasa_la_ruta_como_argumento() {
        let c = comando_tamano("/srv/mi app");
        assert!(c.starts_with("sh -c 'T=; if timeout 1 true 2>/dev/null; then T='\"'\"'timeout 60'\"'\"'; fi; "));
        assert!(c.ends_with(" sh '/srv/mi app'"));
    }

    #[test]
    fn falta_permiso_en_las_dos_localizaciones() {
        assert!(falta_permiso(&ResultadoComando::nuevo("", "rm: Permiso denegado", 1)));
        assert!(falta_permiso(&ResultadoComando::nuevo("Operation not permitted", "", 1)));
        assert!(!falta_permiso(&ResultadoComando::nuevo("", "No such file", 1)));
    }

    #[test]
    fn tamano_de_un_numero() {
        assert_eq!(tamano_bytes(0), "0 B");
        assert_eq!(tamano_bytes(1023), "1023 B");
        assert_eq!(tamano_bytes(1536), "1.5 KB");
        assert_eq!(tamano_bytes(8000000 * 1024), "7.6 GB");
        assert_eq!(tamano_bytes(5 * 1024 * 1024 * 1024 * 1024 * 1024), "5120.0 TB");
    }
}
