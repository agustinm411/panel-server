//! SFTP de extremo a extremo contra el servidor SSH de prueba, que atiende
//! el subsistema con el `sftp-server` del sistema.
#![cfg(unix)]

mod servidor;

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use nucleo::conexion::{Autenticacion, DatosConexion};
use remoto::cancelacion::Cancelacion;
use remoto::conexion::Conexion;
use remoto::hosts::Hosts;
use remoto::sftp::ErrorSftp;
use servidor::{Opciones, Servidor};

struct Banco {
    _srv: Servidor,
    conexion: Arc<Conexion>,
    carpeta: tempfile::TempDir,
}

/// `None` si este sistema no tiene `sftp-server`: la prueba no se hace.
fn banco() -> Option<Banco> {
    if servidor::sftp_server().is_none() {
        eprintln!("sin sftp-server en este sistema: prueba omitida");
        return None;
    }
    let carpeta = tempfile::tempdir().unwrap();
    let srv = Servidor::iniciar(Opciones { clave: Some("s3creta".into()), ..Default::default() });
    let datos = DatosConexion {
        servidor: "127.0.0.1".into(),
        puerto: srv.puerto().into(),
        usuario: "ana".into(),
        autenticacion: Autenticacion::Clave,
        clave: "s3creta".into(),
        ruta_llave: String::new(),
        frase: String::new(),
    };
    let hosts = Hosts::abrir(carpeta.path().join("hosts_conocidos.json"));
    let conexion = Conexion::conectar(&datos, &hosts, None).unwrap();
    Some(Banco { _srv: srv, conexion, carpeta })
}

impl Banco {
    fn ruta(&self, nombre: &str) -> String {
        self.carpeta.path().join(nombre).to_string_lossy().into_owned()
    }
}

#[test]
fn sube_y_baja_identico_con_avance() {
    let Some(banco) = banco() else { return };
    let sftp = banco.conexion.abrir_sftp().unwrap();
    let datos: Vec<u8> = (0..200 * 1024u32).map(|i| (i * 31 % 251) as u8).collect();
    let remoto = banco.ruta("con espacio y ñ.bin");

    let mut avances = Vec::new();
    sftp.subir(&mut &datos[..], &remoto, None, &mut |n| avances.push(n)).unwrap();
    assert_eq!(std::fs::read(&remoto).unwrap(), datos);
    assert_eq!(avances.last(), Some(&(datos.len() as u64)));
    assert!(avances.len() > 1 && avances.windows(2).all(|par| par[0] < par[1]));

    let mut bajado = Vec::new();
    let mut ultimo = 0;
    sftp.bajar(&remoto, &mut bajado, None, &mut |n| ultimo = n).unwrap();
    assert_eq!(bajado, datos);
    assert_eq!(ultimo, datos.len() as u64);

    // Subir sobre algo que existe lo reemplaza entero.
    sftp.subir(&mut &b"corto"[..], &remoto, None, &mut |_| {}).unwrap();
    assert_eq!(std::fs::read(&remoto).unwrap(), b"corto");
}

#[test]
fn stat_listar_crear_y_quitar() {
    let Some(banco) = banco() else { return };
    let sftp = banco.conexion.abrir_sftp().unwrap();
    std::fs::write(banco.ruta("a.txt"), b"hola").unwrap();
    std::os::unix::fs::symlink(banco.ruta("a.txt"), banco.ruta("enlace")).unwrap();
    sftp.crear_carpeta(&banco.ruta("sub")).unwrap();

    let archivo = sftp.stat(&banco.ruta("a.txt")).unwrap();
    assert_eq!(archivo.tamano, 4);
    assert!(!archivo.es_carpeta() && archivo.fecha > 1_600_000_000);
    assert!(sftp.stat(&banco.ruta("sub")).unwrap().es_carpeta());
    // stat sigue el enlace; el listado lo muestra como enlace.
    assert!(!sftp.stat(&banco.ruta("enlace")).unwrap().es_enlace());

    let mut lista = sftp.listar(&banco.carpeta.path().to_string_lossy()).unwrap();
    lista.sort_by(|a, b| a.nombre.cmp(&b.nombre));
    let nombres: Vec<&str> = lista.iter().map(|a| a.nombre.as_str()).collect();
    assert_eq!(nombres, ["a.txt", "enlace", "hosts_conocidos.json", "sub"]);
    assert!(lista[1].es_enlace());
    assert!(lista[3].es_carpeta());

    let real = sftp.normalizar(&banco.ruta("enlace")).unwrap();
    assert!(real.ends_with("/a.txt"), "{real}");

    sftp.quitar(&banco.ruta("a.txt")).unwrap();
    assert!(!std::path::Path::new(&banco.ruta("a.txt")).exists());
}

#[test]
fn los_errores_dicen_que_paso() {
    let Some(banco) = banco() else { return };
    let sftp = banco.conexion.abrir_sftp().unwrap();
    assert!(matches!(sftp.stat(&banco.ruta("no-esta")), Err(ErrorSftp::NoExiste(_))));
    assert!(matches!(sftp.bajar(&banco.ruta("no-esta"), &mut Vec::new(), None, &mut |_| {}), Err(ErrorSftp::NoExiste(_))));
    assert!(sftp.crear_carpeta(&banco.ruta("falta/sub")).is_err());

    let cerrado = banco.ruta("cerrado");
    std::fs::write(&cerrado, b"x").unwrap();
    std::fs::set_permissions(&cerrado, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Root lee igual: ahí no hay nada que comprobar.
    if std::fs::read(&cerrado).is_err() {
        let error = sftp.bajar(&cerrado, &mut Vec::new(), None, &mut |_| {}).unwrap_err();
        assert!(matches!(error, ErrorSftp::SinPermiso(_)), "{error:?}");
    }
}

#[test]
fn una_transferencia_cancelada_se_corta() {
    let Some(banco) = banco() else { return };
    let sftp = banco.conexion.abrir_sftp().unwrap();
    let datos = vec![7u8; 300 * 1024];
    let cancelacion = Cancelacion::nueva();
    let mut avances = 0;
    let resultado = sftp.subir(&mut &datos[..], &banco.ruta("grande"), Some(&cancelacion), &mut |_| {
        avances += 1;
        cancelacion.cancelar();
    });
    assert_eq!(resultado, Err(ErrorSftp::Cancelada));
    assert_eq!(avances, 1);
}

#[test]
fn si_se_corta_la_conexion_se_dice() {
    let Some(banco) = banco() else { return };
    let sftp = banco.conexion.abrir_sftp().unwrap();
    banco._srv.cortar();
    let error = sftp.stat(&banco.ruta("x")).unwrap_err();
    assert_eq!(error, ErrorSftp::ConexionPerdida);
}
