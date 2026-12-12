use crate::error::ErrorRemoto;
use nucleo::edicion::Firma;
use nucleo::permisos;

use super::super::doble::{Doble, bien, mal};
use super::*;
use crate::sftp::memoria::{EnMemoria, Nodo};

const PERMISOS: &str = "sh -c '\nM=$1";

fn servidor(contenido: &[u8]) -> EnMemoria {
    let sftp = EnMemoria::con(&[("/etc", Nodo::Carpeta), ("/etc/x.conf", Nodo::Archivo(contenido.to_vec())), ("/tmp", Nodo::Carpeta)]);
    *sftp.fecha.borrow_mut() = 100;
    sftp
}

fn validacion(error: ErrorOperacion) -> String {
    match error {
        ErrorOperacion::Validacion(mensaje) => mensaje,
        otro => panic!("se esperaba una validación y fue {otro:?}"),
    }
}

fn pedido(abierto: &Abierto, texto: &str) -> Guardar {
    Guardar {
        ruta: abierto.ruta.clone(),
        texto: texto.to_owned(),
        firma: abierto.firma,
        crlf: abierto.crlf,
        bom: abierto.bom,
        forzar: false,
        como_root: false,
    }
}

#[test]
fn abrir_un_archivo_de_texto() {
    let r = Doble::nuevo();
    let abierto = abrir(&r, &servidor(b"\xef\xbb\xbfuno\r\ndos\r\n"), "/etc/x.conf").unwrap();
    assert_eq!(
        abierto,
        Abierto {
            ruta: "/etc/x.conf".into(),
            nombre: "x.conf".into(),
            texto: "uno\ndos\n".into(),
            firma: Some(Firma { fecha: 100, tamano: 13 }),
            crlf: true,
            bom: true,
        }
    );
}

#[test]
fn lo_que_no_se_puede_editar() {
    let r = Doble::nuevo();
    let sftp = servidor(b"a\0b");
    assert_eq!(validacion(abrir(&r, &sftp, "/etc").unwrap_err()), "'/etc' es una carpeta");
    assert_eq!(
        validacion(abrir(&r, &sftp, "/etc/x.conf").unwrap_err()),
        "El archivo no es de texto. Descárguelo para abrirlo con otro programa."
    );
    let grande = servidor(&vec![b'a'; 2 * 1024 * 1024 + 1]);
    assert_eq!(
        validacion(abrir(&r, &grande, "/etc/x.conf").unwrap_err()),
        "El archivo es demasiado grande para editarlo aquí. Descárguelo."
    );
    assert!(abrir(&r, &servidor(&vec![b'a'; 2 * 1024 * 1024]), "/etc/x.conf").is_ok());
    assert_eq!(
        abrir(&r, &sftp, "/etc/no").unwrap_err().to_string(),
        "Abrir archivo: /etc/no: No such file"
    );
    let cerrado = servidor(b"x").sin_permiso(&["/etc/x.conf"]);
    assert!(abrir(&r, &cerrado, "/etc/x.conf").unwrap_err().to_string().starts_with("Abrir archivo: no tiene permiso."));
}

#[test]
fn guardar_restituye_saltos_y_marca_y_devuelve_la_firma_nueva() {
    let r = Doble::nuevo().sin_root();
    let sftp = servidor(b"\xef\xbb\xbfuno\r\n");
    let abierto = abrir(&r, &sftp, "/etc/x.conf").unwrap();
    let guardado = guardar(&r, &sftp, &pedido(&abierto, "uno\ndos\n")).unwrap();
    assert_eq!(guardado.mensaje, "Se guardó 'x.conf' en el servidor.");
    assert_eq!(sftp.contenido("/etc/x.conf").unwrap(), b"\xef\xbb\xbfuno\r\ndos\r\n");
    assert_eq!(guardado.firma, Some(Firma { fecha: 101, tamano: 13 }));
    assert_eq!(r.pedido(PERMISOS).comando, permisos::comando(&permisos::para_guardar("/etc/x.conf"), 25));
}

#[test]
fn si_cambio_en_el_servidor_se_pregunta() {
    let r = Doble::nuevo().sin_root();
    let sftp = servidor(b"uno\n");
    let abierto = abrir(&r, &sftp, "/etc/x.conf").unwrap();
    sftp.poner("/etc/x.conf", Nodo::Archivo(b"otro\n".to_vec()));
    let mut guardado = pedido(&abierto, "mio\n");
    assert_eq!(
        guardar(&r, &sftp, &guardado).unwrap_err(),
        ErrorOperacion::Conflicto(nucleo::edicion::pregunta_conflicto("/etc/x.conf", "fue modificado"))
    );
    assert_eq!(sftp.contenido("/etc/x.conf").unwrap(), b"otro\n");

    sftp.quitar("/etc/x.conf").unwrap();
    assert_eq!(
        guardar(&r, &sftp, &guardado).unwrap_err(),
        ErrorOperacion::Conflicto(nucleo::edicion::pregunta_conflicto("/etc/x.conf", "fue eliminado"))
    );
    guardado.forzar = true;
    guardar(&r, &sftp, &guardado).unwrap();
    assert_eq!(sftp.contenido("/etc/x.conf").unwrap(), b"mio\n");
}

#[test]
fn sin_permiso_de_escritura_se_ofrece_root() {
    let pregunta = ErrorOperacion::FaltaPermiso { mensaje: nucleo::edicion::pregunta_root("/etc/x.conf"), pregunta: String::new() };
    // Lo dice la comprobación previa…
    let r = Doble::nuevo().sin_root().con(PERMISOS, &[bien("escritura\t/etc/x.conf\n")]);
    let sftp = servidor(b"uno\n");
    let abierto = abrir(&r, &sftp, "/etc/x.conf").unwrap();
    assert_eq!(guardar(&r, &sftp, &pedido(&abierto, "dos\n")).unwrap_err(), pregunta);
    // …o el propio SFTP al escribir.
    let r = Doble::nuevo().sin_root();
    let cerrado = servidor(b"uno\n");
    let abierto = abrir(&r, &cerrado, "/etc/x.conf").unwrap();
    let cerrado = cerrado.sin_permiso(&["/etc/x.conf"]);
    let mut guardado = pedido(&abierto, "dos\n");
    guardado.forzar = true;
    assert_eq!(guardar(&r, &cerrado, &guardado).unwrap_err(), pregunta);
    // Pedirlo como root sin haber elevado: hay que elevar, y no se toca nada.
    guardado.como_root = true;
    assert_eq!(guardar(&r, &cerrado, &guardado).unwrap_err(), ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot));
    assert_eq!(cerrado.contenido("/etc/x.conf").unwrap(), b"uno\n");
}

#[test]
fn como_root_sube_a_un_temporal_y_lo_vuelca() {
    let r = Doble::nuevo().con("mktemp ", &[bien("/tmp/cliente-ssh.abc\n")]);
    let sftp = servidor(b"uno\n");
    let abierto = abrir(&r, &sftp, "/etc/x.conf").unwrap();
    let mut guardado = pedido(&abierto, "dos\n");
    guardado.como_root = true;
    guardar(&r, &sftp, &guardado).unwrap();
    let pedidos = r.pedidos.borrow();
    assert_eq!(pedidos.len(), 2, "como root no hay comprobación previa");
    assert_eq!((pedidos[0].comando.as_str(), pedidos[0].como_root), ("mktemp /tmp/cliente-ssh.XXXXXXXXXX", false));
    assert_eq!((pedidos[1].comando.as_str(), pedidos[1].como_root), ("cat /tmp/cliente-ssh.abc > /etc/x.conf", true));
    assert!(sftp.contenido("/tmp/cliente-ssh.abc").is_none(), "el temporal se quita");
}

#[test]
fn si_el_volcado_falla_el_temporal_se_quita_igual() {
    let r = Doble::nuevo().con("mktemp ", &[bien("/tmp/cliente-ssh.abc\n")]).con("cat ", &[mal("cat: disco lleno\n", 1)]);
    let sftp = servidor(b"uno\n");
    let abierto = abrir(&r, &sftp, "/etc/x.conf").unwrap();
    let mut guardado = pedido(&abierto, "dos\n");
    guardado.como_root = true;
    assert_eq!(guardar(&r, &sftp, &guardado).unwrap_err().to_string(), "Guardar: cat: disco lleno");
    assert!(sftp.contenido("/tmp/cliente-ssh.abc").is_none());

    // (El SFTP de mentira cambia la fecha de todo con cada escritura.)
    guardado.forzar = true;
    let r = Doble::nuevo().con("mktemp ", &[mal("", 1)]);
    assert_eq!(guardar(&r, &sftp, &guardado).unwrap_err().to_string(), "Guardar: no se pudo crear un temporal");
}

#[test]
fn un_dispositivo_o_una_tuberia_no_se_abren() {
    let r = Doble::nuevo();
    let sftp = servidor(b"x");
    sftp.poner("/etc/cola", Nodo::Especial);
    assert_eq!(
        validacion(abrir(&r, &sftp, "/etc/cola").unwrap_err()),
        "'/etc/cola' no es un archivo común: no se puede editar."
    );
}

#[test]
fn un_archivo_que_trae_mas_de_lo_que_dijo_no_se_lee_entero() {
    // Como los de /proc: dicen medir 0 y no terminan nunca.
    let r = Doble::nuevo();
    let sftp = servidor(b"x");
    sftp.poner("/etc/sin_fin", Nodo::SinFin);
    assert_eq!(
        validacion(abrir(&r, &sftp, "/etc/sin_fin").unwrap_err()),
        "El archivo es demasiado grande para editarlo aquí. Descárguelo."
    );
    assert!(*sftp.escritos.borrow() <= 2 * 1024 * 1024 + 64 * 1024, "se siguió leyendo después del límite");
}
