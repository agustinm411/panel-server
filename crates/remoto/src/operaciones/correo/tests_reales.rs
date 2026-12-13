//! Las operaciones contra un Postfix y un Dovecot de verdad, en esta misma
//! máquina. No corren solas:
//! `cargo test -p remoto correo::tests_reales -- --ignored --test-threads 1`.
//! Cambian `/etc/postfix` y `/etc/dovecot` y los dejan como estaban.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

use nucleo::ResultadoComando;
use nucleo::correo::valores::{Relay, Valor, Valores};

use super::*;
use crate::cancelacion::Cancelacion;
use crate::error::ErrorRemoto;
use crate::operaciones::{ErrorOperacion, Remoto};

const CLAVE: &str = "Secreto-del-relay-1";

/// Corre los comandos aquí mismo, como root.
struct Local;

fn sh(comando: &str, entrada: Option<&str>) -> ResultadoComando {
    let mut proceso =
        Command::new("sh").args(["-c", comando]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut tuberia = proceso.stdin.take().unwrap();
    tuberia.write_all(entrada.unwrap_or_default().as_bytes()).unwrap();
    drop(tuberia);
    let salida = proceso.wait_with_output().unwrap();
    ResultadoComando::nuevo(&String::from_utf8_lossy(&salida.stdout), &String::from_utf8_lossy(&salida.stderr), salida.status.code().unwrap_or(-1))
}

impl Remoto for Local {
    fn correr(&self, comando: &str, _: bool, entrada: Option<&str>, _: u64) -> Result<ResultadoComando, ErrorRemoto> {
        assert!(!comando.contains(CLAVE), "la contraseña llegó a una línea de comando");
        Ok(sh(comando, entrada))
    }

    fn correr_en_vivo(&self, _: &str, _: bool, _: u64, _: &mut dyn FnMut(&str)) -> Result<ResultadoComando, ErrorRemoto> {
        unimplemented!()
    }

    fn correr_seguido(
        &self,
        _: &str,
        _: bool,
        _: Option<&str>,
        _: u64,
        _: Option<&Cancelacion>,
        _: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        unimplemented!()
    }

    fn correr_binario(
        &self,
        _: &str,
        _: bool,
        _: Option<&mut dyn Read>,
        _: Option<&mut dyn Write>,
        _: Option<&Cancelacion>,
        _: &mut dyn FnMut(u64),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        unimplemented!()
    }

    fn exigir_root(&self) -> Result<(), ErrorRemoto> {
        Ok(())
    }

    fn es_root(&self) -> bool {
        true
    }

    fn nombre_contenedor(&self) -> Option<String> {
        None
    }
}

/// Guarda la configuración al empezar y la repone al terminar, pase lo que pase.
struct Reponer;

impl Reponer {
    fn nuevo() -> Self {
        let hecho = sh("rm -rf /tmp/panel-correo-real && mkdir /tmp/panel-correo-real && cp -a /etc/postfix /etc/dovecot /tmp/panel-correo-real/", None);
        assert!(hecho.ok(), "{}", hecho.stderr);
        Reponer
    }
}

impl Drop for Reponer {
    fn drop(&mut self) {
        sh("rm -rf /etc/postfix /etc/dovecot && cp -a /tmp/panel-correo-real/postfix /tmp/panel-correo-real/dovecot /etc/ && rm -rf /tmp/panel-correo-real", None);
    }
}

fn leidos() -> Valores {
    leer(&Local).unwrap().valores
}

/// Lo leído, con un nombre completo: el de esta máquina («vm») no pasa la
/// validación.
fn con_nombre() -> Valores {
    let mut valores = leidos();
    valores.poner_texto("hostname", "correo.ejemplo.test");
    valores.poner_texto("dominio", "ejemplo.test");
    valores
}

fn aplicar(valores: &Valores) -> (String, Vec<String>) {
    let Revision::Cambios { trabajo, texto, .. } = revisar(&Local, valores).unwrap() else { panic!("no hay cambios") };
    assert!(!texto.contains(CLAVE), "la contraseña llegó a la vista previa");
    let mut lineas = Vec::new();
    let fin = trabajo.ejecutar(&Local, &mut |linea| lineas.push(linea.to_owned())).unwrap();
    assert!(!lineas.iter().any(|l| l.contains(CLAVE)) && !fin.contains(CLAVE), "la contraseña llegó a la salida");
    (fin, lineas)
}

fn postconf(clave: &str) -> String {
    sh(&format!("postconf -h {clave}"), None).stdout.trim().to_owned()
}

#[test]
#[ignore = "requiere Postfix y Dovecot"]
fn lo_recien_instalado_se_lee_y_no_pide_cambios() {
    let _reponer = Reponer::nuevo();
    assert_eq!(leidos().texto("hostname"), postconf("myhostname"));
    // Con solo el nombre cambiado cambia main.cf, y Dovecot pasa a usar
    // el mismo certificado que Postfix: hay uno solo para los dos.
    let Revision::Cambios { texto, avisos, .. } = revisar(&Local, &con_nombre()).unwrap() else { panic!("no hay cambios") };
    println!("{texto}\n{avisos:?}");
    let archivos: Vec<&str> = texto.lines().filter(|l| l.starts_with("=== ")).collect();
    assert_eq!(archivos, ["=== /etc/postfix/main.cf ===", "=== /etc/dovecot/conf.d/10-ssl.conf ==="], "{texto}");
    let parametros: Vec<&str> = texto.lines().take_while(|l| !l.contains("10-ssl.conf")).filter(|l| l.contains(" = ")).collect();
    assert_eq!(parametros, ["myhostname = correo.ejemplo.test", "mydomain = ejemplo.test"], "{texto}");
}

#[test]
#[ignore = "requiere Postfix y Dovecot"]
fn un_cambio_se_aplica_con_copia_y_despues_no_queda_nada_por_cambiar() {
    let _reponer = Reponer::nuevo();
    let mut valores = con_nombre();
    valores.poner("submission", Valor::Logico(true));
    valores.poner("sasl_entrada", Valor::Logico(true));
    valores.poner("socket_auth", Valor::Logico(true));
    valores.poner("socket_lmtp", Valor::Logico(true));
    valores.poner("mecanismos", Valor::Lista(vec!["plain".to_owned(), "login".to_owned()]));
    valores.poner_texto("relay_modo", "uno");
    let mut relay = Relay::default();
    relay.uso = "principal".to_owned();
    relay.servidor = "smtp.ejemplo.test".to_owned();
    relay.puerto = "587".to_owned();
    relay.seguridad = "starttls".to_owned();
    relay.autenticar = true;
    relay.usuario = "usuario@ejemplo.test".to_owned();
    relay.clave = CLAVE.to_owned();
    valores.poner("relays", Valor::Relays(vec![relay]));
    let (fin, lineas) = aplicar(&valores);
    assert!(!fin.is_empty(), "{lineas:?}");
    assert_eq!(postconf("myhostname"), "correo.ejemplo.test");
    assert_eq!(postconf("relayhost"), "[smtp.ejemplo.test]:587");
    assert!(sh("ls /etc/postfix/main.cf.bak-panel-*", None).ok(), "no quedó la copia de main.cf");
    let tabla = sh("stat -c %a /etc/postfix/sasl_passwd && cat /etc/postfix/sasl_passwd", None);
    assert!(tabla.stdout.starts_with("600\n"), "{}", tabla.stdout);
    assert!(tabla.stdout.contains(CLAVE), "la contraseña no quedó en la tabla");
    assert!(sh("postfix check && doveconf -n >/dev/null", None).ok());
    assert!(sh("postconf -M submission/inet", None).stdout.contains("submission"));

    // Lo que se lee ahora es lo que se aplicó: no queda nada por cambiar.
    let ahora = leidos();
    assert_eq!(ahora.texto("hostname"), "correo.ejemplo.test");
    assert!(ahora.logico("submission") && ahora.logico("sasl_entrada") && ahora.logico("socket_auth"));
    assert_eq!(ahora.relays().len(), 1);
    assert!(ahora.relays()[0].tiene_clave && ahora.relays()[0].clave.is_empty());
    match revisar(&Local, &ahora).unwrap() {
        Revision::Vacio => {}
        otra => panic!("tras aplicar todavía hay cambios: {otra:?}"),
    }
}

#[test]
#[ignore = "requiere Postfix y Dovecot"]
fn si_la_configuracion_nueva_no_vale_todo_vuelve_a_como_estaba() {
    let _reponer = Reponer::nuevo();
    let antes = sh("cat /etc/postfix/main.cf /etc/postfix/master.cf /etc/dovecot/conf.d/10-master.conf", None).stdout;
    let mut valores = con_nombre();
    valores.poner("socket_auth", Valor::Logico(true));
    let Revision::Cambios { trabajo, .. } = revisar(&Local, &valores).unwrap() else { panic!("no hay cambios") };
    // Entre la revisión y la aplicación alguien deja Dovecot roto.
    std::fs::write("/etc/dovecot/conf.d/99-panel-roto.conf", "esto no es {\n").unwrap();
    let mut lineas = Vec::new();
    let error = trabajo.ejecutar(&Local, &mut |linea| lineas.push(linea.to_owned())).unwrap_err();
    std::fs::remove_file("/etc/dovecot/conf.d/99-panel-roto.conf").unwrap();
    assert!(matches!(error, ErrorOperacion::Fallo { .. }), "{error:?}");
    assert!(error.to_string().contains("doveconf") || format!("{error:?}").contains("doveconf"), "{error:?}");
    let despues = sh("cat /etc/postfix/main.cf /etc/postfix/master.cf /etc/dovecot/conf.d/10-master.conf", None).stdout;
    assert_eq!(antes, despues, "{lineas:?}");
    assert_eq!(postconf("myhostname"), valores_originales());
}

#[test]
#[ignore = "requiere Postfix y Dovecot"]
fn una_tabla_que_ya_estaba_sin_usarse_vuelve_tras_el_fallo() {
    let _reponer = Reponer::nuevo();
    std::fs::write("/etc/postfix/sasl_passwd", "[viejo.ejemplo.test]:25 uno:dos\n").unwrap();
    let mut valores = con_nombre();
    valores.poner_texto("relay_modo", "uno");
    let mut relay = Relay::default();
    relay.uso = "principal".to_owned();
    relay.servidor = "smtp.ejemplo.test".to_owned();
    relay.puerto = "587".to_owned();
    relay.seguridad = "starttls".to_owned();
    relay.autenticar = true;
    relay.usuario = "usuario".to_owned();
    relay.clave = CLAVE.to_owned();
    valores.poner("relays", Valor::Relays(vec![relay]));
    let Revision::Cambios { trabajo, .. } = revisar(&Local, &valores).unwrap() else { panic!("no hay cambios") };
    std::fs::write("/etc/dovecot/conf.d/99-panel-roto.conf", "esto no es {\n").unwrap();
    let error = trabajo.ejecutar(&Local, &mut |_| {}).unwrap_err();
    std::fs::remove_file("/etc/dovecot/conf.d/99-panel-roto.conf").unwrap();
    assert!(matches!(error, ErrorOperacion::Fallo { .. }), "{error:?}");
    assert_eq!(std::fs::read_to_string("/etc/postfix/sasl_passwd").unwrap(), "[viejo.ejemplo.test]:25 uno:dos\n");
}

fn valores_originales() -> String {
    sh("postconf -c /tmp/panel-correo-real/postfix -h myhostname", None).stdout.trim().to_owned()
}
