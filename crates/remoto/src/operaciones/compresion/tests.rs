use nucleo::compresion::compresores::Compresor;
use nucleo::compresion::formatos::Formato;
use nucleo::compresion::parametros::Valores;

use super::super::doble::{Doble, bien, mal};
use super::*;
use crate::cancelacion::Cancelacion;
use crate::error::ErrorRemoto;

const DETECCION: &str = "bin|tar|/usr/bin/tar|tar (GNU tar) 1.35\nbin|gzip|/usr/bin/gzip|gzip 1.12\n\
                         bin|7z|/usr/bin/7z|\nbin|zip|/usr/bin/zip|zip\nbin|unzip|/usr/bin/unzip|unzip\n\
                         bin|dd|/usr/bin/dd|dd\ncpus|4\nmem|8589934592|4294967296\ncap|tar-gnu\ncap|dd-progreso\n";

const TGZ: Formato = Formato::Tar(Compresor::Gzip);

fn entorno() -> Entorno {
    nucleo::compresion::entorno::detectar(DETECCION)
}

fn comprimir(formato: Formato, destino: &str) -> Datos {
    Datos {
        comprimiendo: true,
        formato,
        elementos: vec!["/home/ana/docs".to_owned()],
        destino: destino.to_owned(),
        valores: Valores::default(),
        cifrar: false,
    }
}

fn extraer(formato: Formato, archivo: &str) -> Datos {
    Datos { comprimiendo: false, elementos: vec![archivo.to_owned()], destino: "/d".to_owned(), ..comprimir(formato, "") }
}

fn comandos(r: &Doble) -> Vec<String> {
    r.pedidos.borrow().iter().map(|p| p.comando.clone()).collect()
}

/// Corre `ejecutar` juntando los avances que avisa.
type Avances = Vec<(Option<u8>, String)>;

fn correr(r: &Doble, datos: &Datos, clave: Option<&str>, root: bool) -> (Result<Fin, ErrorOperacion>, Avances) {
    let mut avances = Vec::new();
    let fin = ejecutar(r, &entorno(), datos, clave, root, None, &mut |p, d| avances.push((p, d.to_owned())));
    (fin, avances)
}

#[test]
fn detecta_el_entorno_con_un_solo_comando() {
    let r = Doble::nuevo().con("sh -c ", &[bien(DETECCION)]);
    let e = detectar(&r).unwrap();
    assert_eq!(e.cpus, 4);
    assert!(e.tiene(&["tar", "7z"]));
    let pedidos = r.pedidos.borrow();
    assert_eq!(pedidos.len(), 1);
    assert_eq!((pedidos[0].como_root, pedidos[0].tiempo), (false, 60));
}

#[test]
fn reconoce_por_nombre_sin_preguntar_al_servidor() {
    let r = Doble::nuevo();
    let e = entorno();
    let reconocido = reconocer(&r, &e, "/x/copia.tar.gz").unwrap();
    assert_eq!(formatos::formatos_descomprimir(&e)[reconocido.formato.unwrap()], TGZ);
    assert_eq!(reconocido.mensaje, "");
    assert!(r.pedidos.borrow().is_empty());
}

#[test]
fn reconoce_por_contenido() {
    let r = Doble::nuevo().con("file -b --mime-type -- /x/copia", &[bien("application/gzip\ntar|si\n")]);
    let e = entorno();
    let reconocido = reconocer(&r, &e, "/x/copia").unwrap();
    assert_eq!(formatos::formatos_descomprimir(&e)[reconocido.formato.unwrap()], TGZ);
    assert_eq!(reconocido.mensaje, "Formato reconocido por el contenido del archivo: tar + gzip (.tar.gz)");
}

#[test]
fn no_reconocido() {
    let r = Doble::nuevo().con("file -b", &[bien("text/plain\ntar|no\n")]);
    let reconocido = reconocer(&r, &entorno(), "/x/notas.txt").unwrap();
    assert_eq!(reconocido.formato, None);
    assert_eq!(
        reconocido.mensaje,
        "No se pudo reconocer el formato de 'notas.txt'.\n\nElíjalo a mano en la lista de formatos."
    );
    // Un formato conocido que este servidor no puede abrir tampoco sirve.
    let r = Doble::nuevo().con("file -b", &[bien("application/x-rar\ntar|no\n")]);
    assert_eq!(reconocer(&r, &entorno(), "/x/a.rar").unwrap().formato, None);
}

#[test]
fn preparar_pregunta_por_el_destino_que_existe() {
    let r = Doble::nuevo().con("test -e /tmp/x.tar.gz", &[bien("existe\n")]).con("sh -c ", &[bien("")]);
    let previa = preparar(&r, &entorno(), &comprimir(TGZ, "/tmp/x.tar.gz"), false).unwrap();
    assert_eq!(previa.existe.unwrap(), "Ya hay algo en '/tmp/x.tar.gz'.\n\n¿Desea reemplazarlo?");
    assert_eq!((previa.permiso, previa.memoria, previa.permiso_incompleto), (None, None, false));
    // Al extraer no se pregunta: la carpeta puede existir.
    let r = Doble::nuevo().con("test -e", &[bien("existe\n")]).con("sh -c ", &[bien("")]);
    let previa = preparar(&r, &entorno(), &extraer(TGZ, "/a.tgz"), false).unwrap();
    assert_eq!(previa.existe, None);
    assert!(!comandos(&r).iter().any(|c| c.starts_with("test -e")));
}

#[test]
fn lo_que_ya_existe_se_mira_con_la_identidad_con_que_se_va_a_escribir() {
    let r = Doble::nuevo().con("test -e", &[bien("libre\n")]);
    preparar(&r, &entorno(), &comprimir(TGZ, "/root/x.tar.gz"), true).unwrap();
    assert!(r.pedido("test -e").como_root);
    let r = Doble::nuevo().con("test -e", &[bien("libre\n")]).con("sh -c ", &[bien("")]);
    preparar(&r, &entorno(), &comprimir(TGZ, "/tmp/x.tar.gz"), false).unwrap();
    assert!(!r.pedido("test -e").como_root);
}

#[test]
fn un_destino_sin_extension_se_nombra_como_va_a_quedar() {
    // zip, 7-Zip y rar le agregan la suya a un nombre que no trae ninguna.
    let r = Doble::nuevo().con("test -e /tmp/copia.zip", &[bien("existe\n")]).con("sh -c ", &[bien("")]);
    let previa = preparar(&r, &entorno(), &comprimir(Formato::Zip, "/tmp/copia"), false).unwrap();
    assert_eq!(previa.existe.unwrap(), "Ya hay algo en '/tmp/copia.zip'.\n\n¿Desea reemplazarlo?");
}

#[test]
fn preparar_avisa_permiso() {
    let r = Doble::nuevo()
        .con("test -e", &[bien("libre\n")])
        .con("sh -c ", &[bien("lectura\t/home/ana/docs/secreto\n")]);
    let previa = preparar(&r, &entorno(), &comprimir(TGZ, "/tmp/x.tar.gz"), false).unwrap();
    let permiso = previa.permiso.unwrap();
    assert!(permiso.contains("/home/ana/docs/secreto"), "{permiso}");
    assert!(permiso.ends_with("\n\n¿Desea ejecutarla con privilegios de root?"), "{permiso}");
}

#[test]
fn como_root_no_comprueba_permisos() {
    let r = Doble::nuevo().con("test -e", &[bien("libre\n")]);
    let previa = preparar(&r, &entorno(), &comprimir(TGZ, "/tmp/x.tar.gz"), true).unwrap();
    assert_eq!(previa.permiso, None);
    assert_eq!(comandos(&r).len(), 1);
}

#[test]
fn preparar_valida_antes_de_tocar_el_servidor() {
    let r = Doble::nuevo();
    for (datos, esperado) in [
        (Datos { elementos: Vec::new(), ..comprimir(TGZ, "/x.tgz") }, "Elija primero sobre qué hay que trabajar"),
        (comprimir(TGZ, " "), "Indique el destino"),
        (comprimir(TGZ, "/tmp/"), "El destino tiene que ser un archivo, no una carpeta."),
    ] {
        match preparar(&r, &entorno(), &datos, false) {
            Err(ErrorOperacion::Validacion(texto)) => assert_eq!(texto, esperado),
            otro => panic!("{otro:?}"),
        }
    }
    assert!(r.pedidos.borrow().is_empty());
}

#[test]
fn ejecutar_mide_el_total_y_sigue_el_avance() {
    let r = Doble::nuevo()
        .con("cd /home/ana && du -sb", &[bien("1000\n")])
        .con("cd -- /home/ana || exit 2; tar --create", &[bien("docs/\ndocs/a.txt\ntar: avance 500T\n")]);
    let (fin, avances) = correr(&r, &comprimir(TGZ, "/tmp/x.tar.gz"), None, false);
    let fin = fin.unwrap();
    assert_eq!(fin.desenlace, Desenlace::Exito);
    assert_eq!(fin.exito, "Se creó '/tmp/x.tar.gz'.");
    assert_eq!(fin.codigo, Some(0));
    assert_eq!(avances.first().unwrap(), &(None, "Calculando el tamaño de lo que hay que procesar…".to_owned()));
    assert_eq!(avances.last().unwrap(), &(Some(100), "100 %".to_owned()));
    let pedidos = r.pedidos.borrow();
    assert_eq!(pedidos.len(), 2);
    assert_eq!((pedidos[0].tiempo, pedidos[1].tiempo), (900, 14_400));
    assert!(pedidos.iter().all(|p| !p.como_root && p.entrada.is_none()));
}

#[test]
fn si_no_se_puede_medir_se_ejecuta_igual() {
    let r = Doble::nuevo()
        .con_error("cd /home/ana && du -sb", "El comando estuvo 900s sin dar señales de vida")
        .con("cd -- /home/ana || exit 2; tar --create", &[bien("docs/\n")]);
    let (fin, _) = correr(&r, &comprimir(TGZ, "/tmp/x.tar.gz"), None, false);
    assert_eq!(fin.unwrap().desenlace, Desenlace::Exito);
}

#[test]
fn la_contrasena_va_por_la_entrada_y_no_en_el_comando() {
    let r = Doble::nuevo().con("cd -- /home/ana || exit 2; rm -f -- /home/ana/docs.7z /home/ana/docs.7z.[0-9][0-9][0-9] || exit 2; 7z a", &[bien("Everything is Ok\n")]);
    let datos = Datos { cifrar: true, ..comprimir(Formato::SieteZ, "/tmp/x.7z") };
    let (fin, _) = correr(&r, &datos, Some("cl4ve 'rara"), false);
    assert_eq!(fin.unwrap().desenlace, Desenlace::Exito);
    let pedidos = r.pedidos.borrow();
    assert_eq!(pedidos.last().unwrap().entrada.as_deref(), Some("cl4ve 'rara\ncl4ve 'rara\n"));
    assert!(pedidos.iter().all(|p| !p.comando.contains("cl4ve")));
    assert!(pedidos.last().unwrap().comando.contains(" -p -mhe=on "));
}

#[test]
fn cifrar_sin_contrasena_no_ejecuta() {
    let r = Doble::nuevo();
    let datos = Datos { cifrar: true, ..comprimir(Formato::SieteZ, "/tmp/x.7z") };
    for clave in [None, Some(""), Some("a\nb")] {
        assert!(matches!(correr(&r, &datos, clave, false).0, Err(ErrorOperacion::Validacion(_))));
    }
    assert!(r.pedidos.borrow().is_empty());
}

#[test]
fn codigo_uno_es_con_avisos() {
    let r = Doble::nuevo()
        .con("cd /home/ana && du -sb", &[bien("1000\n")])
        .con("cd -- /home/ana || exit 2; tar --create", &[mal("docs/a.txt\ntar: docs/a.txt: file changed as we read it\n", 1)]);
    let (fin, avances) = correr(&r, &comprimir(TGZ, "/tmp/x.tar.gz"), None, false);
    let fin = fin.unwrap();
    assert_eq!(fin.desenlace, Desenlace::ConAvisos);
    assert_eq!(fin.problemas, "tar: docs/a.txt: file changed as we read it");
    assert_eq!(fin.codigo, Some(1));
    assert_eq!(avances.last().unwrap().0, Some(100));
}

#[test]
fn permiso_denegado_ofrece_root() {
    let salida = "docs/a.txt\ntar: docs/secreto: Cannot open: Permission denied\n\
                  tar: Exiting with failure status due to previous errors\n";
    let r = Doble::nuevo().con("cd /home/ana && du -sb", &[bien("1000\n")]).con("cd -- /home/ana || exit 2; tar", &[mal(salida, 2)]);
    let (fin, avances) = correr(&r, &comprimir(TGZ, "/tmp/x.tar.gz"), None, false);
    let fin = fin.unwrap();
    assert_eq!(fin.desenlace, Desenlace::SinPermiso);
    assert!(fin.problemas.starts_with("tar: docs/secreto: Cannot open: Permission denied\n"));
    assert_ne!(avances.last().unwrap().0, Some(100));
    // Como root ya no hay a quién pedirle más permiso.
    let r = Doble::nuevo().con("cd /home/ana && du -sb", &[bien("1000\n")]).con("cd -- /home/ana || exit 2; tar", &[mal(salida, 2)]);
    let (fin, _) = correr(&r, &comprimir(TGZ, "/tmp/x.tar.gz"), None, true);
    assert_eq!(fin.unwrap().desenlace, Desenlace::Fallo);
    assert!(r.pedidos.borrow().iter().all(|p| p.como_root));
}

#[test]
fn como_root_exige_la_elevacion_antes() {
    let r = Doble::nuevo().sin_root();
    let (fin, _) = correr(&r, &comprimir(TGZ, "/tmp/x.tar.gz"), None, true);
    assert!(matches!(fin, Err(ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot))));
    assert!(r.pedidos.borrow().is_empty());
}

#[test]
fn un_fallo_sin_avisos_cuenta_lo_que_dijo_el_comando() {
    let r = Doble::nuevo().con("mkdir -p -- /d || exit 2; cd -- /d || exit 2; dd", &[mal("gzip: stdin: unexpected end of file\n", 2)]);
    let (fin, _) = correr(&r, &extraer(TGZ, "/a.tgz"), None, false);
    let fin = fin.unwrap();
    assert_eq!(fin.desenlace, Desenlace::Fallo);
    assert!(fin.problemas.contains("unexpected end of file"), "{}", fin.problemas);
}

#[test]
fn cancelada_devuelve_el_error_de_cancelacion() {
    let r = Doble::nuevo().con("cd /home/ana && du -sb", &[bien("1000\n")]).con("cd -- /home/ana || exit 2; tar", &[bien("")]);
    let cancelacion = Cancelacion::nueva();
    cancelacion.cancelar();
    let fin = ejecutar(&r, &entorno(), &comprimir(TGZ, "/tmp/x.tar.gz"), None, false, Some(&cancelacion), &mut |_, _| {});
    assert!(matches!(fin, Err(ErrorOperacion::Remoto(ErrorRemoto::Cancelada))));
}

#[test]
fn preparar_no_pide_la_clave_que_tiene_la_interfaz() {
    use nucleo::compresion::parametros::Valor;
    let r = Doble::nuevo().con("test -e", &[bien("libre\n")]).con("sh -c ", &[bien("")]);
    let mut datos = Datos { cifrar: true, ..comprimir(Formato::SieteZ, "/tmp/x.7z") };
    datos.valores.poner("cifrar", Valor::Si(true));
    assert_eq!(preparar(&r, &entorno(), &datos, false).unwrap(), Previa::default());
}
