//! Un SFTP hecho con comandos, para cuando el de verdad no llega: dentro
//! de un contenedor, o para leer como root. Usa lo que hay en cualquier
//! sistema con shell, incluso en los mínimos que traen busybox.

use std::io::{Read, Write};

use nucleo::ResultadoComando;
use nucleo::shell::citar;

use super::{Atributos, ErrorSftp, Sftp, TIEMPO_DATOS};
use crate::cancelacion::Cancelacion;
use crate::error::ErrorRemoto;
use crate::operaciones::Remoto;

/// Lista una carpeta sin `find -printf`, que busybox no tiene. Los tres
/// patrones cubren también los archivos ocultos sin incluir «.» ni «..».
const LISTAR: &str = r#"
for f in * .[!.]* ..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  printf '%s\t%s\0' "$(stat -c '%f %s %Y' -- "$f")" "$f"
done
"#;

pub struct PorComandos<'a> {
    remoto: &'a dyn Remoto,
    como_root: bool,
}

/// De «81a4 1024 1700000000»: modo en hexadecimal, tamaño y fecha.
fn atributos(texto: &str, nombre: &str) -> Option<Atributos> {
    let mut campos = texto.split_whitespace();
    let modo = u32::from_str_radix(campos.next()?, 16).ok()?;
    let tamano = campos.next()?.parse().ok()?;
    let fecha = campos.next()?.parse().ok()?;
    Some(Atributos { modo, tamano, fecha, nombre: nombre.to_owned() })
}

/// El error que corresponde a lo que contestó el comando.
fn error(resultado: &ResultadoComando) -> ErrorSftp {
    let texto = match resultado.stderr.trim() {
        "" => format!("código {}", resultado.estado),
        texto => texto.to_owned(),
    };
    let minusculas = texto.to_lowercase();
    if minusculas.contains("permission denied") {
        ErrorSftp::SinPermiso(texto)
    } else if minusculas.contains("no such file") || minusculas.contains("can't stat") {
        ErrorSftp::NoExiste(texto)
    } else {
        ErrorSftp::Otro(texto)
    }
}

fn de_remoto(error: ErrorRemoto) -> ErrorSftp {
    match error {
        ErrorRemoto::ConexionPerdida => ErrorSftp::ConexionPerdida,
        ErrorRemoto::Cancelada => ErrorSftp::Cancelada,
        otro => ErrorSftp::Otro(otro.to_string()),
    }
}

impl<'a> PorComandos<'a> {
    pub fn nuevo(remoto: &'a dyn Remoto, como_root: bool) -> Self {
        PorComandos { remoto, como_root }
    }

    fn correr(&self, comando: &str) -> Result<ResultadoComando, ErrorSftp> {
        self.remoto.correr(comando, self.como_root, None, TIEMPO_DATOS).map_err(de_remoto)
    }

    fn exigir(&self, comando: &str) -> Result<ResultadoComando, ErrorSftp> {
        let resultado = self.correr(comando)?;
        if resultado.ok() { Ok(resultado) } else { Err(error(&resultado)) }
    }
}

impl Sftp for PorComandos<'_> {
    fn stat(&self, ruta: &str) -> Result<Atributos, ErrorSftp> {
        let resultado = self.exigir(&format!("stat -L -c '%f %s %Y' -- {}", citar(ruta)))?;
        atributos(&resultado.stdout, "").ok_or_else(|| ErrorSftp::Otro(format!("No se pudo leer {ruta}")))
    }

    fn normalizar(&self, ruta: &str) -> Result<String, ErrorSftp> {
        let resultado = self.correr(&format!("readlink -f -- {}", citar(ruta)))?;
        match resultado.stdout.trim() {
            real if resultado.ok() && !real.is_empty() => Ok(real.to_owned()),
            _ => Err(error(&resultado)),
        }
    }

    fn listar(&self, ruta: &str) -> Result<Vec<Atributos>, ErrorSftp> {
        let resultado = self.correr(&format!("cd -- {} && {LISTAR}", citar(ruta)))?;
        if !resultado.ok() && resultado.stdout.is_empty() {
            return Err(error(&resultado));
        }
        // Si stat no pudo con una entrada, se sigue con las demás.
        Ok(resultado
            .stdout
            .split('\0')
            .filter_map(|registro| registro.split_once('\t'))
            .filter_map(|(datos, nombre)| atributos(datos, nombre))
            .collect())
    }

    fn crear_carpeta(&self, ruta: &str) -> Result<(), ErrorSftp> {
        self.exigir(&format!("mkdir -- {}", citar(ruta))).map(|_| ())
    }

    fn quitar(&self, ruta: &str) -> Result<(), ErrorSftp> {
        self.exigir(&format!("rm -f -- {}", citar(ruta))).map(|_| ())
    }

    fn subir(
        &self,
        origen: &mut dyn Read,
        remoto: &str,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<(), ErrorSftp> {
        let comando = format!("cat > {}", citar(remoto));
        let resultado = self
            .remoto
            .correr_binario(&comando, self.como_root, Some(origen), None, cancelacion, al_avanzar)
            .map_err(de_remoto)?;
        if resultado.ok() { Ok(()) } else { Err(error(&resultado)) }
    }

    fn bajar(
        &self,
        remoto: &str,
        destino: &mut dyn Write,
        cancelacion: Option<&Cancelacion>,
        al_avanzar: &mut dyn FnMut(u64),
    ) -> Result<(), ErrorSftp> {
        let comando = format!("cat -- {}", citar(remoto));
        let resultado = self
            .remoto
            .correr_binario(&comando, self.como_root, None, Some(destino), cancelacion, al_avanzar)
            .map_err(de_remoto)?;
        if resultado.ok() { Ok(()) } else { Err(error(&resultado)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operaciones::doble::{Doble, bien, mal};

    #[test]
    fn stat_lee_modo_tamano_y_fecha() {
        let r = Doble::nuevo().con("stat ", &[bien("81a4 1024 1700000000\n")]);
        let leido = PorComandos::nuevo(&r, false).stat("/a b").unwrap();
        assert_eq!(leido, Atributos { modo: 0x81a4, tamano: 1024, fecha: 1_700_000_000, nombre: String::new() });
        assert!(!leido.es_carpeta() && !leido.es_enlace());
        let pedido = r.pedido("stat ");
        assert_eq!(pedido.comando, "stat -L -c '%f %s %Y' -- '/a b'");
        assert_eq!((pedido.como_root, pedido.tiempo), (false, 120));
    }

    #[test]
    fn los_errores_se_reconocen_por_el_texto() {
        let r = Doble::nuevo().con("stat ", &[
            mal("stat: cannot stat '/x': No such file or directory\n", 1),
            mal("stat: can't stat '/x'\n", 1),
            mal("stat: /x: Permission denied\n", 1),
            mal("", 3),
        ]);
        let sftp = PorComandos::nuevo(&r, false);
        assert!(matches!(sftp.stat("/x"), Err(ErrorSftp::NoExiste(_))));
        assert!(matches!(sftp.stat("/x"), Err(ErrorSftp::NoExiste(_))));
        assert_eq!(sftp.stat("/x"), Err(ErrorSftp::SinPermiso("stat: /x: Permission denied".into())));
        assert_eq!(sftp.stat("/x"), Err(ErrorSftp::Otro("código 3".into())));
    }

    #[test]
    fn listar_separa_por_nul_y_salta_lo_que_stat_no_pudo() {
        let r = Doble::nuevo().con("cd ", &[bien("41ed 4096 10\tsub\0a1ff 7 20\tenlace\0\tsin datos\081a4 5 30\tcon\ttab\0")]);
        let lista = PorComandos::nuevo(&r, true).listar("/d").unwrap();
        let nombres: Vec<&str> = lista.iter().map(|a| a.nombre.as_str()).collect();
        assert_eq!(nombres, ["sub", "enlace", "con\ttab"]);
        assert!(lista[0].es_carpeta());
        assert!(lista[1].es_enlace());
        let pedido = r.pedido("cd ");
        assert!(pedido.comando.starts_with("cd -- /d && \nfor f in * .[!.]* ..?*; do\n"));
        assert!(pedido.comando.contains(r#"printf '%s\t%s\0' "$(stat -c '%f %s %Y' -- "$f")" "$f""#));
        assert!(pedido.como_root);
    }

    #[test]
    fn listar_una_carpeta_que_no_se_puede_abrir() {
        let r = Doble::nuevo().con("cd ", &[mal("sh: cd: /d: Permission denied\n", 2)]);
        assert!(matches!(PorComandos::nuevo(&r, false).listar("/d"), Err(ErrorSftp::SinPermiso(_))));
    }

    #[test]
    fn normalizar_crear_y_quitar() {
        let r = Doble::nuevo().con("readlink ", &[bien("/real/ruta\n"), bien("\n")]);
        let sftp = PorComandos::nuevo(&r, false);
        assert_eq!(sftp.normalizar("/e").unwrap(), "/real/ruta");
        assert!(sftp.normalizar("/e").is_err());
        sftp.crear_carpeta("/n d").unwrap();
        sftp.quitar("-x").unwrap();
        let comandos: Vec<String> = r.pedidos.borrow().iter().map(|p| p.comando.clone()).collect();
        assert_eq!(comandos[2..], ["mkdir -- '/n d'", "rm -f -- -x"]);
    }

    #[test]
    fn subir_y_bajar_van_por_cat() {
        let r = Doble::nuevo().con_datos("cat -- ", b"contenido\0binario");
        let sftp = PorComandos::nuevo(&r, true);
        let mut avances = Vec::new();
        sftp.subir(&mut &b"abc"[..], "/d/a b", None, &mut |n| avances.push(n)).unwrap();
        let mut bajado = Vec::new();
        sftp.bajar("/d/x", &mut bajado, None, &mut |n| avances.push(n)).unwrap();
        assert_eq!(bajado, b"contenido\0binario");
        assert_eq!(avances, [3, 17]);
        let subida = r.pedido("cat > ");
        assert_eq!(subida.comando, "cat > '/d/a b'");
        assert_eq!(subida.recibido.as_deref(), Some(&b"abc"[..]));
        assert!(subida.como_root);
        assert_eq!(r.pedido("cat -- ").comando, "cat -- /d/x");
    }

    #[test]
    fn un_cat_que_falla_dice_por_que() {
        let r = Doble::nuevo().con("cat ", &[mal("cat: /x: Permission denied\n", 1)]);
        let sftp = PorComandos::nuevo(&r, false);
        assert!(matches!(sftp.bajar("/x", &mut Vec::new(), None, &mut |_| {}), Err(ErrorSftp::SinPermiso(_))));
        assert!(matches!(sftp.subir(&mut &b""[..], "/x", None, &mut |_| {}), Err(ErrorSftp::SinPermiso(_))));
    }
}
