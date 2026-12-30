use std::collections::HashSet;

use nucleo::permisos;

use super::super::doble::{Doble, bien, mal};
use super::*;
use crate::sftp::memoria::{EnMemoria, Nodo};

const PERMISOS: &str = "sh -c '\nM=$1";

fn rutas(lista: &[&str]) -> Vec<String> {
    lista.iter().map(|r| (*r).to_owned()).collect()
}

fn falta(error: ErrorOperacion) -> (String, String) {
    match error {
        ErrorOperacion::FaltaPermiso { mensaje, pregunta } => (mensaje, pregunta),
        otro => panic!("se esperaba falta de permiso y fue {otro:?}"),
    }
}

fn fallo(error: ErrorOperacion) -> String {
    match error {
        ErrorOperacion::Fallo { mensaje, .. } => mensaje,
        otro => panic!("se esperaba un fallo y fue {otro:?}"),
    }
}

fn validacion(error: ErrorOperacion) -> String {
    match error {
        ErrorOperacion::Validacion(mensaje) => mensaje,
        otro => panic!("se esperaba una validación y fue {otro:?}"),
    }
}

// --- Listado -----------------------------------------------------------------------

#[test]
fn listar_da_la_ruta_real_y_las_entradas() {
    let salida = "/home/ana\n\0f\tf\t644\t-rw-r--r--\tana\tana\t12\t2024-01-02 03:04\tnotas.txt\0";
    let r = Doble::nuevo().sin_root().con("cd ", &[bien(salida)]);
    let listado = listar(&r, "", false).unwrap();
    assert_eq!(listado.ruta, "/home/ana");
    assert_eq!(listado.entradas.len(), 1);
    assert_eq!(listado.entradas[0].nombre, "notas.txt");
    assert_eq!(listado.aviso, "");
    assert!(!listado.como_root);
    assert_eq!(r.pedido("cd ").comando, nucleo::listado::comando_listar("."));
}

#[test]
fn listar_una_carpeta_con_salto_de_linea_en_el_nombre() {
    let salida = "/tmp/a\nb\n\0f\tf\t644\t-rw-r--r--\tana\tana\t12\t2024-01-02 03:04\tnotas.txt\0";
    let r = Doble::nuevo().sin_root().con("cd ", &[bien(salida)]);
    let listado = listar(&r, "/tmp/a\nb", false).unwrap();
    assert_eq!(listado.ruta, "/tmp/a\nb");
    assert_eq!(listado.entradas.len(), 1);
}

#[test]
fn listar_con_avisos_y_como_root() {
    let parcial = nucleo::ResultadoComando::nuevo("/\n\0", "find: './x': Permission denied\n", 1);
    let r = Doble::nuevo().con("cd ", &[parcial]);
    let listado = listar(&r, "/", false).unwrap();
    assert_eq!(listado.ruta, "/");
    assert_eq!(listado.aviso, "find: './x': Permission denied");
    assert!(listado.como_root, "con la sesión elevada se lista como root");
    assert!(r.pedido("cd ").como_root);
}

#[test]
fn listar_sin_permiso_ofrece_root_solo_si_no_se_era() {
    let negado = mal("sh: cd: /root: Permission denied\n", 2);
    let r = Doble::nuevo().sin_root().con("cd ", std::slice::from_ref(&negado));
    assert_eq!(
        falta(listar(&r, "/root", false).unwrap_err()),
        (
            "No se pudo abrir la carpeta.\n\nsh: cd: /root: Permission denied".to_owned(),
            "¿Desea reintentarlo con privilegios de root?".to_owned()
        )
    );
    let r = Doble::nuevo().con("cd ", &[negado]);
    assert_eq!(fallo(listar(&r, "/root", true).unwrap_err()), "sh: cd: /root: Permission denied");
    let r = Doble::nuevo().con("cd ", &[mal("", 3)]);
    assert_eq!(fallo(listar(&r, "/x y", true).unwrap_err()), "No se pudo abrir '/x y' (código 3)");
}

#[test]
fn listar_lo_que_no_es_carpeta_o_no_existe_lo_dice_en_claro() {
    for (es, esperado) in [
        ("otro\n", "«/x» no es una carpeta."),
        ("nada\n", "No existe la carpeta «/x»."),
        ("carpeta\n", "sh: cd: /x: fallo raro"),
        ("", "sh: cd: /x: fallo raro"),
    ] {
        let r = Doble::nuevo().con("cd ", &[mal("sh: cd: /x: fallo raro\n", 2)]).con("if [ -d ", &[bien(es)]);
        assert_eq!(fallo(listar(&r, "/x", false).unwrap_err()), esperado);
        assert!(r.pedido("if [ -d ").como_root);
    }
}

#[test]
fn tamano_y_nombres() {
    let r = Doble::nuevo()
        .con("sh -c ", &[bien("b\n2048\t/d\n")])
        .con("getent passwd", &[bien("root:x:0\nana:x:1000\n")])
        .con("getent group", &[mal("", 1)]);
    let medido = tamano(&r, "/d", false).unwrap();
    assert_eq!(medido.bytes, Some(2048));
    assert_eq!(r.pedido("sh -c ").tiempo, u64::from(nucleo::listado::LIMITE_TAMANO) + 15);
    assert_eq!(nombres(&r), (rutas(&["ana", "root"]), Vec::new()));
}

// --- Pegar, eliminar, permisos, propietario ----------------------------------------

#[test]
fn pegar_comprueba_antes_y_luego_copia() {
    let r = Doble::nuevo().sin_root();
    let mensaje = pegar(&r, &rutas(&["/o/a b"]), "/dst", false, false).unwrap();
    assert_eq!(mensaje, "1 elemento copiado a /dst");
    let pedidos = r.pedidos.borrow();
    assert_eq!(pedidos[0].comando, permisos::comando(&permisos::para_pegar(&rutas(&["/o/a b"]), "/dst", false), 25));
    assert_eq!((pedidos[0].como_root, pedidos[0].tiempo), (false, 55));
    assert_eq!(pedidos[1].comando, "cp -a -- '/o/a b' /dst");
}

#[test]
fn si_la_comprobacion_dice_que_falta_permiso_no_se_empieza() {
    let r = Doble::nuevo().sin_root().con(PERMISOS, &[bien("escritura\t/dst\n")]);
    assert_eq!(
        falta(pegar(&r, &rutas(&["/o/a"]), "/dst", true, false).unwrap_err()),
        (
            "No se pudieron mover los elementos.\n\nNo tiene permiso para:\n- escribir en: /dst".to_owned(),
            "¿Desea hacerlo con privilegios de root?".to_owned()
        )
    );
    assert_eq!(r.pedidos.borrow().len(), 1);
}

#[test]
fn como_root_no_se_comprueba() {
    let r = Doble::nuevo();
    assert_eq!(pegar(&r, &rutas(&["/o/a", "/o/b"]), "/dst", true, true).unwrap(), "2 elementos movidos a /dst");
    assert_eq!(r.como_root(), ["mv -- /o/a /o/b /dst"]);
    assert_eq!(r.pedidos.borrow().len(), 1);
}

#[test]
fn renombrar_y_sus_fallos() {
    let r = Doble::nuevo().sin_root();
    assert_eq!(renombrar(&r, "/d/a b", "c", false).unwrap(), "Se renombró 'a b' a 'c'");
    assert_eq!(r.pedidos.borrow()[0].comando, permisos::comando(&[(permisos::Tipo::EscribirEn, "/d".to_owned())], 25));
    assert_eq!(r.pedidos.borrow()[1].comando, "if [ -e /d/c ] || [ -L /d/c ]; then echo existe; else mv -- '/d/a b' /d/c; fi");

    // En la raíz no se duplica la barra.
    let r = Doble::nuevo();
    renombrar(&r, "/a", "b", false).unwrap();
    assert_eq!(r.como_root(), ["if [ -e /b ] || [ -L /b ]; then echo existe; else mv -- /a /b; fi"]);

    let r = Doble::nuevo().con("if ", &[bien("existe\n")]);
    assert_eq!(
        validacion(renombrar(&r, "/d/a", "c", false).unwrap_err()),
        "Ya existe 'c' en esta carpeta. Elija otro nombre."
    );

    // Un nombre inválido no llega al servidor.
    let r = Doble::nuevo();
    assert!(validacion(renombrar(&r, "/d/a", "../c", false).unwrap_err()).contains('/'));
    assert!(r.pedidos.borrow().is_empty());

    let r = Doble::nuevo().sin_root().con(PERMISOS, &[bien("escritura\t/d\n")]);
    let (mensaje, _) = falta(renombrar(&r, "/d/a", "c", false).unwrap_err());
    assert!(mensaje.starts_with("No se pudo renombrar.\n\n"));
    // Con la carpeta pegajosa (/tmp) recién lo dice mv.
    let r = Doble::nuevo().sin_root().con("if ", &[mal("mv: cannot move: Operation not permitted\n", 1)]);
    falta(renombrar(&r, "/tmp/a", "c", false).unwrap_err());
}

#[test]
fn eliminar_y_sus_fallos() {
    let r = Doble::nuevo().sin_root();
    assert_eq!(eliminar(&r, &rutas(&["/a", "/b"]), false).unwrap(), "2 elementos eliminados");
    assert_eq!(r.pedidos.borrow()[1].comando, "rm -rf -- /a /b");

    let r = Doble::nuevo().sin_root().con("rm ", &[mal("rm: cannot remove '/a': Operation not permitted\n", 1)]);
    let (mensaje, pregunta) = falta(eliminar(&r, &rutas(&["/a"]), false).unwrap_err());
    assert!(mensaje.starts_with("No se pudieron eliminar los elementos.\n\nrm: cannot remove"));
    assert_eq!(pregunta, "¿Desea reintentarlo con privilegios de root?");

    let r = Doble::nuevo().con("rm ", &[mal("", 4)]);
    assert_eq!(fallo(eliminar(&r, &rutas(&["/a"]), true).unwrap_err()), "rm devolvió el código 4");
    assert_eq!(validacion(eliminar(&r, &[], true).unwrap_err()), "Seleccione al menos un archivo o carpeta");
}

#[test]
fn permisos_y_propietario() {
    let r = Doble::nuevo().sin_root();
    assert_eq!(cambiar_permisos(&r, &rutas(&["/a"]), "0750", true, false).unwrap(), "Permisos cambiados a 0750");
    assert_eq!(r.pedidos.borrow()[1].comando, "chmod -R 0750 -- /a");
    assert_eq!(
        validacion(cambiar_permisos(&r, &rutas(&["/a"]), "u+x", false, false).unwrap_err()),
        "El modo debe ser un número octal de 3 o 4 cifras"
    );

    let r = Doble::nuevo();
    assert_eq!(cambiar_propietario(&r, &rutas(&["/a"]), "ana", "web", false).unwrap(), "Propietario cambiado");
    assert_eq!(r.como_root(), ["chown ana:web -- /a"]);
    assert_eq!(
        validacion(cambiar_propietario(&r, &rutas(&["/a"]), " ", "", false).unwrap_err()),
        "Indique un propietario, un grupo, o ambos"
    );
    let r = Doble::nuevo().sin_root();
    assert_eq!(
        cambiar_propietario(&r, &rutas(&["/a"]), "ana", "", true).unwrap_err(),
        ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot)
    );
}

#[test]
fn si_la_comprobacion_no_responde_se_sigue() {
    struct Lento(Doble);
    impl Remoto for Lento {
        fn correr(&self, comando: &str, como_root: bool, entrada: Option<&str>, tiempo: u64) -> Result<nucleo::ResultadoComando, ErrorRemoto> {
            if comando.starts_with(PERMISOS) {
                return Err(ErrorRemoto::Otro("El comando no respondió a tiempo".into()));
            }
            self.0.correr(comando, como_root, entrada, tiempo)
        }
        fn correr_seguido(
            &self,
            comando: &str,
            como_root: bool,
            _entrada: Option<&str>,
            tiempo: u64,
            _cancelacion: Option<&Cancelacion>,
            al_llegar: &mut dyn FnMut(&str),
        ) -> Result<ResultadoComando, ErrorRemoto> {
            self.correr_en_vivo(comando, como_root, tiempo, al_llegar)
        }

        fn correr_en_vivo(&self, c: &str, r: bool, t: u64, a: &mut dyn FnMut(&str)) -> Result<nucleo::ResultadoComando, ErrorRemoto> {
            self.0.correr_en_vivo(c, r, t, a)
        }
        fn correr_binario(
            &self,
            c: &str,
            r: bool,
            e: Option<&mut dyn std::io::Read>,
            s: Option<&mut dyn std::io::Write>,
            k: Option<&Cancelacion>,
            a: &mut dyn FnMut(u64),
        ) -> Result<nucleo::ResultadoComando, ErrorRemoto> {
            self.0.correr_binario(c, r, e, s, k, a)
        }
        fn exigir_root(&self) -> Result<(), ErrorRemoto> {
            self.0.exigir_root()
        }
        fn es_root(&self) -> bool {
            self.0.es_root()
        }
        fn nombre_contenedor(&self) -> Option<String> {
            None
        }
    }
    let r = Lento(Doble::nuevo().sin_root());
    assert_eq!(eliminar(&r, &rutas(&["/a"]), false).unwrap(), "1 elemento eliminado");
}

// --- Subir -------------------------------------------------------------------------

#[test]
fn comprobar_subida_exige_una_carpeta_y_permiso() {
    let r = Doble::nuevo().sin_root().con("if [ -d", &[bien("carpeta\n")]);
    comprobar_subida(&r, "/dst", &rutas(&["a.txt", "fotos"])).unwrap();
    assert_eq!(
        r.pedidos.borrow()[1].comando,
        permisos::comando(&permisos::para_subir("/dst", &rutas(&["a.txt", "fotos"])), 25)
    );

    let r = Doble::nuevo().con("if [ -d", &[bien("otro\n")]);
    assert_eq!(fallo(comprobar_subida(&r, "/dst", &[]).unwrap_err()), "Subir al servidor: /dst no es una carpeta.");
    let r = Doble::nuevo().con("if [ -d", &[bien("")]);
    assert_eq!(
        fallo(comprobar_subida(&r, "/dst", &[]).unwrap_err()),
        "Subir al servidor: la carpeta /dst ya no existe o no se puede acceder a ella. Actualice el listado."
    );
    // Aunque la sesión esté elevada: las transferencias no usan root.
    let r = Doble::nuevo().con("if [ -d", &[bien("carpeta\n")]).con(PERMISOS, &[bien("escritura\t/dst\n")]);
    assert_eq!(
        fallo(comprobar_subida(&r, "/dst", &rutas(&["a"])).unwrap_err()),
        "Subir al servidor: las transferencias usan la identidad del usuario conectado, sin privilegios de \
         root.\n\nNo tiene permiso para:\n- escribir en: /dst"
    );
}

#[test]
fn subir_traduce_los_errores_de_sftp() {
    let base = tempfile::tempdir().unwrap();
    std::fs::write(base.path().join("a.txt"), b"hola").unwrap();
    let plan = crate::transferencia::plan_de_archivos(&[base.path().join("a.txt")]);
    let r = Doble::nuevo();
    let mut nada = |_: u64, _: u64, _: &str| {};

    let sftp = EnMemoria::con(&[("/dst", Nodo::Carpeta)]);
    assert!(subir(&r, &sftp, &plan, "/dst", None, &mut nada).unwrap().is_empty());
    assert_eq!(sftp.contenido("/dst/a.txt").unwrap(), b"hola");

    let sftp = EnMemoria::con(&[("/dst", Nodo::Carpeta)]).sin_permiso(&["/dst/a.txt"]);
    assert_eq!(
        fallo(subir(&r, &sftp, &plan, "/dst", None, &mut nada).unwrap_err()),
        "Subir al servidor: no tiene permiso. Las transferencias usan la identidad del usuario conectado, sin \
         privilegios de root."
    );
    let sftp = EnMemoria::con(&[]);
    assert_eq!(fallo(subir(&r, &sftp, &plan, "/dst", None, &mut nada).unwrap_err()), "Subir al servidor: /dst/a.txt: No such file");

    let cancelacion = Cancelacion::nueva();
    cancelacion.cancelar();
    let sftp = EnMemoria::con(&[("/dst", Nodo::Carpeta)]);
    assert_eq!(
        subir(&r, &sftp, &plan, "/dst", Some(&cancelacion), &mut nada).unwrap_err(),
        ErrorOperacion::Remoto(ErrorRemoto::Cancelada)
    );
    assert_eq!(exito_archivos(2, "/dst"), "2 elementos subidos a /dst");
    assert_eq!(exito_carpeta("fotos", 1, "/dst"), "Carpeta 'fotos' subida a /dst (1 archivo)");
    assert_eq!(exito_descarga(3, "C:\\x"), "3 elementos descargados a C:\\x");
}

// --- Descargar ---------------------------------------------------------------------

#[test]
fn comprobar_descarga_dice_si_hay_que_leer_como_root() {
    let r = Doble::nuevo().sin_root();
    assert_eq!(comprobar_descarga(&r, &rutas(&["/a"])), Ok(false));
    assert_eq!(r.pedidos.borrow()[0].tiempo, 150);

    let r = Doble::nuevo().sin_root().con(PERMISOS, &[bien("lectura\t/a/x\n")]);
    assert_eq!(
        falta(comprobar_descarga(&r, &rutas(&["/a"])).unwrap_err()),
        (
            "Descargar del servidor.\n\nNo tiene permiso para:\n- leer: /a/x".to_owned(),
            "¿Desea descargarlo con privilegios de root?".to_owned()
        )
    );
    // Con la sesión ya elevada se hace sin preguntar.
    let r = Doble::nuevo().con(PERMISOS, &[bien("lectura\t/a/x\n")]);
    assert_eq!(comprobar_descarga(&r, &rutas(&["/a"])), Ok(true));
}

fn bajados(carpeta: &std::path::Path) -> HashSet<String> {
    std::fs::read_dir(carpeta).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

#[test]
fn descargar_por_sftp_y_como_root() {
    let local = tempfile::tempdir().unwrap();
    let mut nada = |_: u64, _: u64, _: &str| {};
    let sftp = EnMemoria::con(&[("/a.txt", Nodo::Archivo(b"hola".to_vec())), ("/roto", Nodo::Enlace("/nada".into()))]);
    let r = Doble::nuevo().sin_root();
    let omitidos = descargar(&r, &sftp, &rutas(&["/a.txt"]), local.path(), false, None, &mut nada).unwrap();
    assert!(omitidos.is_empty());
    assert_eq!(std::fs::read(local.path().join("a.txt")).unwrap(), b"hola");
    assert!(r.pedidos.borrow().is_empty());

    // Sin permiso por SFTP y sin root: se ofrece.
    let cerrado = EnMemoria::con(&[("/s.txt", Nodo::Archivo(b"x".to_vec()))]).sin_permiso(&["/s.txt"]);
    assert_eq!(
        falta(descargar(&r, &cerrado, &rutas(&["/s.txt"]), local.path(), false, None, &mut nada).unwrap_err()),
        (
            "Descargar del servidor: no tiene permiso para leer lo seleccionado.".to_owned(),
            "¿Desea descargarlo con privilegios de root?".to_owned()
        )
    );

    // Como root se lee con comandos, no por SFTP.
    let r = Doble::nuevo().con("stat ", &[bien("81a4 7 100\n")]).con_datos("cat -- ", b"secreto");
    let omitidos = descargar(&r, &cerrado, &rutas(&["/s.txt"]), local.path(), true, None, &mut nada).unwrap();
    assert!(omitidos.is_empty());
    assert_eq!(std::fs::read(local.path().join("s.txt")).unwrap(), b"secreto");
    assert!(r.pedidos.borrow().iter().all(|p| p.como_root));
    assert_eq!(bajados(local.path()), HashSet::from(["a.txt".to_owned(), "s.txt".to_owned()]));

    // Sin elevar, pedirlo como root dice que hace falta.
    let r = Doble::nuevo().sin_root();
    assert_eq!(
        descargar(&r, &cerrado, &rutas(&["/s.txt"]), local.path(), true, None, &mut nada).unwrap_err(),
        ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot)
    );
}

#[test]
fn con_la_sesion_elevada_un_rechazo_de_sftp_pasa_a_root_sin_preguntar() {
    let local = tempfile::tempdir().unwrap();
    let mut nada = |_: u64, _: u64, _: &str| {};
    let cerrado = EnMemoria::con(&[("/s.txt", Nodo::Archivo(b"x".to_vec()))]).sin_permiso(&["/s.txt"]);
    let r = Doble::nuevo().con("stat ", &[bien("81a4 7 100\n")]).con_datos("cat -- ", b"secreto");
    descargar(&r, &cerrado, &rutas(&["/s.txt"]), local.path(), false, None, &mut nada).unwrap();
    assert_eq!(std::fs::read(local.path().join("s.txt")).unwrap(), b"secreto");
}

#[test]
fn el_error_de_una_operacion_dentro_de_una_tarea_conserva_cancelacion_y_conexion_perdida() {
    use crate::tareas::ErrorTarea;
    assert!(matches!(ErrorTarea::from(ErrorOperacion::Remoto(ErrorRemoto::Cancelada)), ErrorTarea::Cancelada(_)));
    assert!(matches!(
        ErrorTarea::from(ErrorOperacion::Remoto(ErrorRemoto::ConexionPerdida)),
        ErrorTarea::ConexionPerdida(_)
    ));
    assert_eq!(
        ErrorTarea::from(ErrorOperacion::fallo("Subir al servidor: no se pudo")),
        ErrorTarea::Otro("Subir al servidor: no se pudo".to_owned())
    );
}
