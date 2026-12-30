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
fn conecta_con_clave_si_el_servidor_solo_la_pide_por_teclado() {
    let carpeta = tempfile::tempdir().unwrap();
    let srv =
        Servidor::iniciar(Opciones { clave: Some("s3creta".into()), solo_teclado: true, ..Default::default() });
    let conexion = Conexion::conectar(&con_clave(srv.puerto(), "s3creta"), &hosts(&carpeta), None).unwrap();
    assert!(conexion.activa());
    conexion.cerrar();
    let error = falla(Conexion::conectar(&con_clave(srv.puerto(), "otra"), &hosts(&carpeta), None));
    assert!(matches!(error, ErrorConexion::Fallo(FalloConexion::Autenticacion)), "{error:?}");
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
    let conexion = Conexion::conectar(&con_clave(puerto, "s3creta"), &h, None).unwrap();
    assert!(conexion.primera_vez());
    assert_eq!(conexion.huella().map(str::to_owned), h.huella("127.0.0.1", puerto));
    conexion.cerrar();
    let primera = h.huella("127.0.0.1", puerto).expect("la huella quedó recordada");
    assert!(primera.starts_with("SHA256:"), "{primera}");
    // La misma llave otra vez: entra sin preguntar.
    let conexion = Conexion::conectar(&con_clave(puerto, "s3creta"), &h, None).unwrap();
    assert!(!conexion.primera_vez());
    conexion.cerrar();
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

// ---- Ejecución de comandos ----

use remoto::cancelacion::Cancelacion;
use remoto::error::ErrorRemoto;
use std::sync::Arc;

fn conectada() -> (Servidor, Arc<Conexion>, tempfile::TempDir) {
    let carpeta = tempfile::tempdir().unwrap();
    let srv = Servidor::iniciar(Opciones { clave: Some("s3creta".into()), ..Default::default() });
    let conexion = Conexion::conectar(&con_clave(srv.puerto(), "s3creta"), &hosts(&carpeta), None).unwrap();
    (srv, conexion, carpeta)
}

#[test]
fn devuelve_salida_errores_y_estado() {
    let (_srv, c, _d) = conectada();
    let r = c.prueba_ejecutar("printf hola; printf mal >&2; exit 3", None, Some(30)).unwrap();
    assert_eq!((r.stdout.as_str(), r.stderr.as_str(), r.estado), ("hola", "mal", 3));
}

#[test]
fn la_entrada_llega_al_comando() {
    let (_srv, c, _d) = conectada();
    let r = c.prueba_ejecutar("cat", Some("línea ñ\n"), Some(30)).unwrap();
    assert_eq!(r.stdout, "línea ñ\n");
    assert_eq!(r.estado, 0);
}

#[test]
fn salida_que_no_es_utf8_no_rompe() {
    let (_srv, c, _d) = conectada();
    let r = c.prueba_ejecutar("printf 'a\\377b'", None, Some(30)).unwrap();
    assert_eq!(r.stdout, "a\u{FFFD}b");
}

#[test]
fn supera_el_tiempo() {
    let (_srv, c, _d) = conectada();
    let inicio = Instant::now();
    let error = c.prueba_ejecutar("sleep 5", None, Some(1)).unwrap_err();
    assert_eq!(error, ErrorRemoto::Otro("El comando superó el tiempo límite de 1s".into()));
    assert!(inicio.elapsed() < Duration::from_secs(3));
    // La conexión sigue sirviendo.
    assert_eq!(c.prueba_ejecutar("echo sigue", None, Some(30)).unwrap().stdout, "sigue\n");
}

#[test]
fn en_vivo_entrega_las_lineas_a_medida_que_llegan() {
    let (_srv, c, _d) = conectada();
    let inicio = Instant::now();
    let mut lineas: Vec<(String, Duration)> = Vec::new();
    let r = c
        .prueba_ejecutar_en_vivo(
            "printf 'a\\n'; sleep 1; printf 'b\\rc\\n'; printf 'err\\n' >&2",
            None,
            Some(30),
            10,
            None,
            &mut |linea| lineas.push((linea.to_owned(), inicio.elapsed())),
        )
        .unwrap();
    let total = inicio.elapsed();
    assert!(total >= Duration::from_millis(900));
    assert_eq!(lineas[0].0, "a");
    assert!(lineas[0].1 < Duration::from_millis(700), "«a» llegó a los {:?}", lineas[0].1);
    let mut textos: Vec<&str> = lineas.iter().map(|(t, _)| t.as_str()).collect();
    textos.sort();
    assert_eq!(textos, ["a", "b", "c", "err"]);
    assert_eq!(r.stderr, "");
    assert_eq!(r.estado, 0);
    let mut ultimas: Vec<&str> = r.stdout.lines().collect();
    ultimas.sort();
    assert_eq!(ultimas, ["a", "b", "c", "err"]);
}

#[test]
fn en_vivo_la_ultima_linea_sin_salto_tambien_llega_y_solo_recuerda_las_ultimas() {
    let (_srv, c, _d) = conectada();
    let mut lineas = Vec::new();
    let r = c
        .prueba_ejecutar_en_vivo("printf '1\\n2\\n3\\nfin'; exit 2", None, Some(30), 2, None, &mut |l| {
            lineas.push(l.to_owned())
        })
        .unwrap();
    assert_eq!(lineas, ["1", "2", "3", "fin"]);
    assert_eq!(r.stdout, "3\nfin");
    assert_eq!(r.estado, 2);
}

#[test]
fn en_vivo_sin_senales_de_vida() {
    let (_srv, c, _d) = conectada();
    let error = c.prueba_ejecutar_en_vivo("sleep 5", None, Some(1), 10, None, &mut |_| {}).unwrap_err();
    assert_eq!(error, ErrorRemoto::Otro("El comando estuvo 1s sin dar señales de vida".into()));
}

#[test]
fn cancelar_corta_el_comando() {
    let (_srv, c, _d) = conectada();
    let cancelacion = Cancelacion::nueva();
    let otra = cancelacion.clone();
    let hilo = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        otra.cancelar();
    });
    let inicio = Instant::now();
    let error =
        c.prueba_ejecutar_en_vivo("sleep 30", None, Some(30), 10, Some(&cancelacion), &mut |_| {}).unwrap_err();
    assert_eq!(error, ErrorRemoto::Cancelada);
    assert!(inicio.elapsed() < Duration::from_secs(2));
    hilo.join().unwrap();

    // Cancelada antes de empezar.
    let error =
        c.prueba_ejecutar_en_vivo("echo no", None, Some(30), 10, Some(&cancelacion), &mut |_| {}).unwrap_err();
    assert_eq!(error, ErrorRemoto::Cancelada);
    // Y la conexión sigue sirviendo.
    assert_eq!(c.prueba_ejecutar("echo sigue", None, Some(30)).unwrap().stdout, "sigue\n");
}

fn bytes_al_azar(cuantos: usize) -> Vec<u8> {
    // Generador simple y repetible; pasa por todos los valores de byte.
    let mut estado: u32 = 0x1234_5678;
    let mut datos: Vec<u8> = (0..cuantos)
        .map(|_| {
            estado = estado.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (estado >> 24) as u8
        })
        .collect();
    datos[0] = 0x00;
    datos[1] = 0xFF;
    datos
}

#[test]
fn binario_ida_y_vuelta() {
    let (_srv, c, _d) = conectada();
    let datos = bytes_al_azar(1024 * 1024);
    let mut entrada = std::io::Cursor::new(datos.clone());
    let mut salida: Vec<u8> = Vec::new();
    let mut avances: Vec<u64> = Vec::new();
    let r = c
        .prueba_ejecutar_binario(
            "cat; echo aviso >&2",
            None,
            Some(&mut entrada),
            Some(&mut salida),
            Some(30),
            None,
            &mut |hechos| avances.push(hechos),
        )
        .unwrap();
    assert_eq!(salida.len(), datos.len());
    assert!(salida == datos, "lo que volvió no es lo que se mandó");
    assert!(avances.windows(2).all(|par| par[0] <= par[1]), "el avance retrocedió");
    assert_eq!(avances.last().copied(), Some(2 * 1024 * 1024));
    assert_eq!(r.stdout, "");
    assert_eq!(r.stderr, "aviso\n");
    assert_eq!(r.estado, 0);
}

#[test]
fn binario_manda_primero_el_texto_previo() {
    let (_srv, c, _d) = conectada();
    let mut entrada = std::io::Cursor::new(b"datos".to_vec());
    let mut salida: Vec<u8> = Vec::new();
    c.prueba_ejecutar_binario("cat", Some("clave\n"), Some(&mut entrada), Some(&mut salida), Some(30), None, &mut |_| {})
        .unwrap();
    assert_eq!(salida, b"clave\ndatos");
}

#[test]
fn binario_con_comando_que_no_lee_la_entrada() {
    let (_srv, c, _d) = conectada();
    let mut entrada = std::io::Cursor::new(vec![7u8; 8 * 1024 * 1024]);
    let r = c
        .prueba_ejecutar_binario(
            "head -c 10 >/dev/null; echo fin >&2; exit 4",
            None,
            Some(&mut entrada),
            None,
            Some(30),
            None,
            &mut |_| {},
        )
        .unwrap();
    assert_eq!(r.estado, 4);
    assert_eq!(r.stderr, "fin\n");
}

#[test]
fn si_se_corta_la_conexion_lo_dice() {
    let (srv, c, _d) = conectada();
    let hilo = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        srv.cortar();
        srv
    });
    let inicio = Instant::now();
    let error = c.prueba_ejecutar("sleep 30", None, Some(30)).unwrap_err();
    assert_eq!(error, ErrorRemoto::ConexionPerdida);
    assert!(inicio.elapsed() < Duration::from_secs(5));
    let _srv = hilo.join().unwrap();
    assert!(!c.activa());
    let inicio = Instant::now();
    assert_eq!(c.prueba_ejecutar("echo x", None, Some(30)).unwrap_err(), ErrorRemoto::ConexionPerdida);
    assert!(inicio.elapsed() < Duration::from_millis(500));
}

#[test]
fn varios_comandos_a_la_vez() {
    let (_srv, c, _d) = conectada();
    let hilos: Vec<_> = (0..8)
        .map(|n| {
            let c = c.clone();
            std::thread::spawn(move || c.prueba_ejecutar(&format!("sleep 0.2; echo {n}"), None, Some(30)).unwrap())
        })
        .collect();
    for (n, hilo) in hilos.into_iter().enumerate() {
        assert_eq!(hilo.join().unwrap().stdout, format!("{n}\n"));
    }
}

#[test]
fn los_errores_tienen_el_texto_del_original() {
    assert_eq!(ErrorRemoto::SinSesion.to_string(), "No hay una sesión SSH activa");
    assert_eq!(ErrorRemoto::ConexionPerdida.to_string(), nucleo::comando::CONEXION_PERDIDA);
    assert_eq!(ErrorRemoto::Cancelada.to_string(), "La operación se canceló");
    assert_eq!(ErrorRemoto::ContenedorPerdido("se fue".into()).to_string(), "se fue");
    assert_eq!(ErrorRemoto::NecesitaRoot.to_string(), "Se necesitan privilegios de root");
    assert_eq!(ErrorRemoto::Otro("x".into()).to_string(), "x");
    use remoto::tareas::ErrorTarea;
    assert_eq!(ErrorTarea::from(ErrorRemoto::Cancelada), ErrorTarea::Cancelada("La operación se canceló".into()));
    assert_eq!(
        ErrorTarea::from(ErrorRemoto::ConexionPerdida),
        ErrorTarea::ConexionPerdida(nucleo::comando::CONEXION_PERDIDA.into())
    );
    assert_eq!(ErrorTarea::from(ErrorRemoto::NecesitaRoot), ErrorTarea::Otro("Se necesitan privilegios de root".into()));
}

// ---- Punto único de ejecución: sudo, elevación y contenedor ----

use nucleo::comando::{Contenedor, mensaje_contenedor_perdido};
use remoto::conexion::Opciones as Al;

fn con_sudo(clave_sudo: &str) -> (Servidor, Arc<Conexion>, tempfile::TempDir) {
    let carpeta = tempfile::tempdir().unwrap();
    let srv = Servidor::iniciar(Opciones {
        clave: Some("s3creta".into()),
        sudo: Some(clave_sudo.into()),
        ..Default::default()
    });
    let conexion = Conexion::conectar(&con_clave(srv.puerto(), "s3creta"), &hosts(&carpeta), None).unwrap();
    (srv, conexion, carpeta)
}

fn root() -> Al<'static> {
    Al { como_root: true, ..Default::default() }
}

#[test]
fn sin_elevar_lo_de_root_pide_elevar() {
    let (_srv, c, _d) = con_sudo("s3creta");
    assert!(!c.es_root());
    assert_eq!(c.correr("true", root()).unwrap_err(), ErrorRemoto::NecesitaRoot);
    assert_eq!(c.exigir_root().unwrap_err(), ErrorRemoto::NecesitaRoot);
    assert_eq!(c.correr_en_vivo("true", root(), None, &mut |_| {}).unwrap_err(), ErrorRemoto::NecesitaRoot);
    assert_eq!(
        c.correr_binario("true", root(), None, None, None, &mut |_| {}).unwrap_err(),
        ErrorRemoto::NecesitaRoot
    );
    // Sin root se puede seguir trabajando.
    assert_eq!(c.correr("echo hola", Al::default()).unwrap().stdout, "hola\n");
}

#[test]
fn eleva_con_la_clave_correcta() {
    let (_srv, c, _d) = con_sudo("s3creta");
    assert_eq!(c.sudo_sin_clave(), Ok(false));
    assert_eq!(c.elevar(Some("s3creta")), Ok(true));
    assert!(c.es_root());
    assert_eq!(c.exigir_root(), Ok(()));
    assert_eq!(c.correr("echo $PANEL_FALSO_ROOT", root()).unwrap().stdout, "1\n");
    assert_eq!(c.correr("echo $PANEL_FALSO_ROOT", Al::default()).unwrap().stdout, "\n");
    let r = c.correr("cat", Al { como_root: true, entrada: Some("datos"), ..Default::default() }).unwrap();
    assert_eq!(r.stdout, "datos");

    let mut lineas = Vec::new();
    let r = c.correr_en_vivo("echo $PANEL_FALSO_ROOT; echo fin", root(), None, &mut |l| lineas.push(l.to_owned()));
    assert_eq!(r.unwrap().estado, 0);
    assert_eq!(lineas, ["1", "fin"]);

    let mut entrada = std::io::Cursor::new(b"\x00\xFFbin".to_vec());
    let mut salida = Vec::new();
    c.correr_binario("cat", root(), Some(&mut entrada), Some(&mut salida), None, &mut |_| {}).unwrap();
    assert_eq!(salida, b"\x00\xFFbin");

    c.olvidar_elevacion();
    assert!(!c.es_root());
    assert_eq!(c.correr("true", root()).unwrap_err(), ErrorRemoto::NecesitaRoot);
}

#[test]
fn clave_de_sudo_equivocada() {
    let (_srv, c, _d) = con_sudo("s3creta");
    let inicio = Instant::now();
    assert_eq!(c.elevar(Some("mala")), Ok(false));
    assert!(inicio.elapsed() < Duration::from_secs(5));
    assert!(!c.es_root());
    assert_eq!(c.elevar(None), Ok(false));
    assert!(!c.es_root());
}

#[test]
fn sudo_sin_clave_eleva_sin_pedirla() {
    let (_srv, c, _d) = con_sudo("");
    assert_eq!(c.sudo_sin_clave(), Ok(true));
    assert_eq!(c.elevar(None), Ok(true));
    assert!(c.es_root());
    assert_eq!(c.correr("echo $PANEL_FALSO_ROOT", root()).unwrap().stdout, "1\n");
}

#[test]
fn al_perder_la_conexion_olvida_la_elevacion() {
    let (srv, c, _d) = con_sudo("s3creta");
    assert_eq!(c.elevar(Some("s3creta")), Ok(true));
    srv.cortar();
    assert_eq!(c.correr("echo x", root()).unwrap_err(), ErrorRemoto::ConexionPerdida);
    assert!(!c.es_root());
}

fn guion(carpeta: &Path, nombre: &str, texto: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let ruta = carpeta.join(nombre);
    std::fs::write(&ruta, texto).unwrap();
    std::fs::set_permissions(&ruta, std::fs::Permissions::from_mode(0o755)).unwrap();
    ruta.to_string_lossy().into_owned()
}

fn contenedor(docker: String) -> Contenedor {
    Contenedor {
        id: "abc123".into(),
        nombre: "web".into(),
        imagen: "nginx:1.27".into(),
        docker,
        sudo: false,
        clave: None,
        usuario: "root".into(),
    }
}

#[test]
fn dentro_de_un_contenedor_todo_va_por_docker_exec() {
    let (_srv, c, d) = conectada();
    let docker = guion(d.path(), "docker", "#!/bin/sh\necho \"$@\"\n");
    assert_eq!(c.contenedor(), None);
    c.entrar_contenedor(contenedor(docker.clone()));
    assert_eq!(c.contenedor(), Some(contenedor(docker)));
    assert!(c.es_root(), "dentro de un contenedor lo de root va con -u 0");
    assert_eq!(c.correr("ls", root()).unwrap().stdout, "exec -i -u 0 abc123 sh -c ls\n");
    assert_eq!(c.correr("ls", Al::default()).unwrap().stdout, "exec -i abc123 sh -c ls\n");
    assert_eq!(c.correr_en_servidor("echo fuera", Al::default()).unwrap().stdout, "fuera\n");
    c.salir_contenedor();
    assert_eq!(c.contenedor(), None);
    assert!(!c.es_root());
    assert_eq!(c.correr("echo fuera", Al::default()).unwrap().stdout, "fuera\n");
}

#[test]
fn entrar_desde_la_lista_y_salir_dicen_lo_que_paso() {
    use nucleo::contenedores::{Fila, Motor};
    let (_srv, c, d) = conectada();
    let docker = guion(d.path(), "docker", "#!/bin/sh\necho \"$@\"\n");
    let motor = Motor { clave: "docker".into(), etiqueta: "Docker".into(), binario: docker.clone(), version: String::new() };
    let fila = Fila { nombre: "web".into(), imagen: "nginx:1.27".into(), estado: "Up 1 hour".into(), puertos: String::new(), id: "abc123".into() };
    assert_eq!(c.salir_de(), None);
    assert_eq!(
        c.entrar_en(&fila, &motor, "root\n"),
        "Dentro del contenedor «web» (nginx:1.27) como root. Las acciones se ejecutan dentro del contenedor. Para volver al servidor, «Salir del contenedor» en el menú Conexión, o Ctrl+Mayús+K."
    );
    // La sesión no está elevada: Docker va sin sudo y sin contraseña.
    assert_eq!(c.contenedor(), Some(contenedor(docker)));
    assert_eq!(
        c.salir_de().as_deref(),
        Some("Se salió del contenedor «web» (nginx:1.27). Las acciones vuelven a ejecutarse en el servidor.")
    );
    assert_eq!(c.contenedor(), None);
}

#[test]
fn si_el_contenedor_se_detuvo_no_se_mandan_mas_comandos() {
    let (_srv, c, d) = conectada();
    let cuenta = d.path().join("llamadas");
    let docker = guion(
        d.path(),
        "docker",
        &format!(
            "#!/bin/sh\necho x >> '{}'\necho 'Error response from daemon: container abc123 is not running' >&2\nexit 1\n",
            cuenta.display()
        ),
    );
    let dentro = contenedor(docker);
    let esperado = ErrorRemoto::ContenedorPerdido(mensaje_contenedor_perdido(&dentro));
    c.entrar_contenedor(dentro);
    assert!(!c.contenedor_perdido());
    assert_eq!(c.correr("ls", Al::default()).unwrap_err(), esperado);
    assert!(c.contenedor_perdido());
    let llamadas = || std::fs::read_to_string(&cuenta).unwrap_or_default().lines().count();
    assert_eq!(llamadas(), 1);
    assert_eq!(c.correr("ls", Al::default()).unwrap_err(), esperado);
    assert_eq!(c.correr_en_vivo("ls", Al::default(), None, &mut |_| {}).unwrap_err(), esperado);
    assert_eq!(llamadas(), 1, "no se le mandó nada más al contenedor");
    // El servidor sigue a mano, y salir lo arregla.
    assert_eq!(c.correr_en_servidor("echo fuera", Al::default()).unwrap().stdout, "fuera\n");
    c.salir_contenedor();
    assert!(!c.contenedor_perdido());
    assert_eq!(c.correr("echo ya", Al::default()).unwrap().stdout, "ya\n");
}

#[test]
fn la_cache_es_de_la_conexion() {
    let (_srv, a, _d) = conectada();
    let (_srv2, b, _d2) = conectada();
    a.cache().insert("paquetes".into(), serde_json::json!(["vim"]));
    assert_eq!(a.cache().get("paquetes"), Some(&serde_json::json!(["vim"])));
    assert!(b.cache().is_empty());
}

#[test]
fn las_opciones_por_omision_son_las_del_original() {
    let al = Al::default();
    assert!(!al.como_root);
    assert_eq!(al.entrada, None);
    assert_eq!(al.tiempo, Some(30));
}

#[test]
fn una_transferencia_por_comandos_que_no_da_senales_se_corta() {
    use remoto::operaciones::Remoto;
    let (_servidor, c, _carpeta) = conectada();
    let opciones = remoto::conexion::Opciones { como_root: false, entrada: None, tiempo: Some(1) };
    let error = c.correr_binario("sleep 5", opciones, None, None, None, &mut |_| {}).unwrap_err();
    assert_eq!(error, ErrorRemoto::Otro("El comando estuvo 1s sin dar señales de vida".into()));
    // Con datos llegando no se corta, y lo que usan las transferencias pone el límite.
    let mut salida = Vec::new();
    let remoto: &dyn Remoto = &*c;
    remoto.correr_binario("printf abc", false, None, Some(&mut salida), None, &mut |_| {}).unwrap();
    assert_eq!(salida, b"abc");
}

/// Si queda algún proceso con esa línea de comando.
#[cfg(target_os = "linux")]
fn sigue_vivo(marca: &str) -> bool {
    std::process::Command::new("pgrep").args(["-f", marca]).output().is_ok_and(|s| s.status.success())
}

// El servidor de prueba ejecuta los comandos en este equipo, y detener lo
// que quedó corriendo se apoya en /proc: los servidores que el programa
// administra son Linux, así que solo ahí tiene sentido la prueba.
#[cfg(target_os = "linux")]
#[test]
fn cancelar_detiene_lo_que_el_comando_dejo_corriendo() {
    use remoto::operaciones::Remoto;
    let (_srv, c, _d) = conectada();
    let cancelacion = Cancelacion::nueva();
    let otra = cancelacion.clone();
    let hilo = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        otra.cancelar();
    });
    // El `sleep` es hijo del shell: cortar el canal no lo alcanza.
    let error = Remoto::correr_seguido(&*c, "sleep 31.4159; true", false, None, 30, Some(&cancelacion), &mut |_| {})
        .unwrap_err();
    assert_eq!(error, ErrorRemoto::Cancelada);
    hilo.join().unwrap();
    let limite = Instant::now() + Duration::from_secs(5);
    while sigue_vivo("sleep 31.4159") && Instant::now() < limite {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!sigue_vivo("sleep 31.4159"), "el proceso siguió corriendo después de cancelar");
    // Un comando que termina solo no se toca, y su entrada le llega.
    let salida = Remoto::correr_seguido(&*c, "read x; echo \"dijo $x\"", false, Some("a 'b'\n"), 30, None, &mut |_| {}).unwrap();
    assert_eq!(salida.stdout.trim(), "dijo a 'b'");
}
