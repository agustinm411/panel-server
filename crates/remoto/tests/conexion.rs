//! Conexión de extremo a extremo contra el servidor SSH de prueba.
#![cfg(unix)]

mod servidor;

use std::path::Path;
use std::time::{Duration, Instant};

use nucleo::conexion::{
    Autenticacion, DatosConexion, FalloConexion, LLAVE_FRASE_INCORRECTA, LLAVE_NO_RECONOCIDA, LLAVE_PROTEGIDA,
};
use remoto::conexion::Conexion;
use remoto::error::ErrorConexion;
use remoto::hosts::Hosts;
use russh::keys::ssh_key::LineEnding;
use russh::keys::{Algorithm, PrivateKey};
use servidor::{Opciones, Servidor};

fn con_clave(puerto: u16, clave: &str) -> DatosConexion {
    DatosConexion {
        servidor: "127.0.0.1".into(),
        puerto: puerto.into(),
        usuario: "ana".into(),
        autenticacion: Autenticacion::Clave,
        clave: clave.into(),
        ruta_llave: String::new(),
        frase: String::new(),
    }
}

fn con_llave(puerto: u16, ruta: &Path, frase: &str) -> DatosConexion {
    DatosConexion {
        autenticacion: Autenticacion::Llave,
        clave: String::new(),
        ruta_llave: ruta.to_string_lossy().into_owned(),
        frase: frase.into(),
        ..con_clave(puerto, "")
    }
}

fn hosts(carpeta: &tempfile::TempDir) -> Hosts {
    Hosts::abrir(carpeta.path().join("hosts_conocidos.json"))
}

fn falla(resultado: Result<std::sync::Arc<Conexion>, ErrorConexion>) -> ErrorConexion {
    match resultado {
        Ok(_) => panic!("se esperaba un fallo y conectó"),
        Err(e) => e,
    }
}

#[test]
fn conecta_con_clave() {
    let carpeta = tempfile::tempdir().unwrap();
    let srv = Servidor::iniciar(Opciones { clave: Some("s3creta".into()), ..Default::default() });
    let conexion = Conexion::conectar(&con_clave(srv.puerto(), "s3creta"), &hosts(&carpeta), None).unwrap();
    assert_eq!(conexion.descripcion(), format!("ana@127.0.0.1:{}", srv.puerto()));
    assert_eq!(conexion.usuario_remoto(), "ana");
    assert!(conexion.activa());
    conexion.cerrar();
    assert!(!conexion.activa());
}

#[test]
fn clave_equivocada() {
    let carpeta = tempfile::tempdir().unwrap();
    let srv = Servidor::iniciar(Opciones { clave: Some("s3creta".into()), ..Default::default() });
    let error = falla(Conexion::conectar(&con_clave(srv.puerto(), "otra"), &hosts(&carpeta), None));
    assert_eq!(error, ErrorConexion::Fallo(FalloConexion::Autenticacion));
}

#[test]
fn conecta_con_llave_ed25519_con_y_sin_frase() {
    let carpeta = tempfile::tempdir().unwrap();
    let mut azar = rand::rng();
    let llave = PrivateKey::random(&mut azar, Algorithm::Ed25519).unwrap();
    let publica = llave.public_key().to_openssh().unwrap();
    let srv = Servidor::iniciar(Opciones { llave_publica: Some(publica), ..Default::default() });
    let h = hosts(&carpeta);

    let simple = carpeta.path().join("id_simple");
    std::fs::write(&simple, llave.to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
    let conexion = Conexion::conectar(&con_llave(srv.puerto(), &simple, ""), &h, None).unwrap();
    assert!(conexion.activa());

    let cifrada = carpeta.path().join("id_cifrada");
    let protegida = llave.encrypt(&mut azar, "frase buena").unwrap();
    std::fs::write(&cifrada, protegida.to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
    let conexion = Conexion::conectar(&con_llave(srv.puerto(), &cifrada, "frase buena"), &h, None).unwrap();
    assert!(conexion.activa());

    let error = falla(Conexion::conectar(&con_llave(srv.puerto(), &cifrada, "frase mala"), &h, None));
    assert_eq!(error, ErrorConexion::Llave(LLAVE_FRASE_INCORRECTA));
    let error = falla(Conexion::conectar(&con_llave(srv.puerto(), &cifrada, ""), &h, None));
    assert_eq!(error, ErrorConexion::Llave(LLAVE_PROTEGIDA));

    let texto = carpeta.path().join("notas.txt");
    std::fs::write(&texto, "esto no es una llave\n").unwrap();
    let error = falla(Conexion::conectar(&con_llave(srv.puerto(), &texto, ""), &h, None));
    assert_eq!(error, ErrorConexion::Llave(LLAVE_NO_RECONOCIDA));
    let error = falla(Conexion::conectar(&con_llave(srv.puerto(), &carpeta.path().join("no-esta"), ""), &h, None));
    assert_eq!(error, ErrorConexion::Llave(LLAVE_NO_RECONOCIDA));

    // Otra llave, que el servidor no conoce: es un fallo de autenticación.
    let ajena = carpeta.path().join("id_ajena");
    let otra = PrivateKey::random(&mut azar, Algorithm::Ed25519).unwrap();
    std::fs::write(&ajena, otra.to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
    let error = falla(Conexion::conectar(&con_llave(srv.puerto(), &ajena, ""), &h, None));
    assert_eq!(error, ErrorConexion::Fallo(FalloConexion::Autenticacion));
}

#[test]
fn puerto_cerrado() {
    let carpeta = tempfile::tempdir().unwrap();
    let puerto = {
        let escucha = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        escucha.local_addr().unwrap().port()
    };
    let error = falla(Conexion::conectar(&con_clave(puerto, "x"), &hosts(&carpeta), None));
    assert_eq!(error, ErrorConexion::Fallo(FalloConexion::Rechazada));
}

#[test]
fn servidor_desconocido() {
    let carpeta = tempfile::tempdir().unwrap();
    let mut datos = con_clave(22, "x");
    datos.servidor = "no-existe.invalid".into();
    let error = falla(Conexion::conectar(&datos, &hosts(&carpeta), None));
    assert_eq!(error, ErrorConexion::Fallo(FalloConexion::ServidorDesconocido));
}

#[test]
fn servidor_mudo_no_cuelga() {
    let carpeta = tempfile::tempdir().unwrap();
    let srv = Servidor::iniciar(Opciones { mudo: true, ..Default::default() });
    let inicio = Instant::now();
    let error = falla(Conexion::conectar_con_tiempo(
        &con_clave(srv.puerto(), "x"),
        &hosts(&carpeta),
        None,
        Duration::from_secs(1),
    ));
    assert_eq!(error, ErrorConexion::Fallo(FalloConexion::SinRespuesta));
    assert!(inicio.elapsed() < Duration::from_secs(3), "tardó {:?}", inicio.elapsed());
}

#[test]
fn la_primera_vez_recuerda_la_llave_y_si_cambia_pregunta() {
    let carpeta = tempfile::tempdir().unwrap();
    let h = hosts(&carpeta);
    let opciones = Opciones { clave: Some("s3creta".into()), ..Default::default() };
    let srv = Servidor::iniciar(opciones.clone());
    let puerto = srv.puerto();
    assert_eq!(h.huella("127.0.0.1", puerto), None);
    Conexion::conectar(&con_clave(puerto, "s3creta"), &h, None).unwrap().cerrar();
    let primera = h.huella("127.0.0.1", puerto).expect("la huella quedó recordada");
    assert!(primera.starts_with("SHA256:"), "{primera}");
    // La misma llave otra vez: entra sin preguntar.
    Conexion::conectar(&con_clave(puerto, "s3creta"), &h, None).unwrap().cerrar();
    drop(srv);

    let srv = Servidor::iniciar_en(puerto, Opciones { semilla_llave: 7, ..opciones });
    let error = falla(Conexion::conectar(&con_clave(puerto, "s3creta"), &h, None));
    let ErrorConexion::LlaveDeServidorCambiada { anterior, nueva } = error else {
        panic!("se esperaba el aviso de llave cambiada: {error:?}");
    };
    assert_eq!(anterior, primera);
    assert_ne!(nueva, primera);
    assert!(nueva.starts_with("SHA256:"));
    assert_eq!(h.huella("127.0.0.1", puerto), Some(primera.clone()), "no se toca el archivo");

    // Aceptar otra huella distinta de la que presenta el servidor no sirve.
    let error = falla(Conexion::conectar(&con_clave(puerto, "s3creta"), &h, Some(&primera)));
    assert!(matches!(error, ErrorConexion::LlaveDeServidorCambiada { .. }));

    Conexion::conectar(&con_clave(puerto, "s3creta"), &h, Some(&nueva)).unwrap().cerrar();
    assert_eq!(h.huella("127.0.0.1", puerto), Some(nueva));
    drop(srv);
}

#[test]
fn no_recuerda_la_llave_si_la_autenticacion_falla() {
    let carpeta = tempfile::tempdir().unwrap();
    let h = hosts(&carpeta);
    let srv = Servidor::iniciar(Opciones { clave: Some("s3creta".into()), ..Default::default() });
    let _ = falla(Conexion::conectar(&con_clave(srv.puerto(), "otra"), &h, None));
    assert_eq!(h.huella("127.0.0.1", srv.puerto()), None);
}
