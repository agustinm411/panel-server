use std::collections::BTreeSet;

use nucleo::formularios_cuentas::Tipo;

use super::*;
use crate::ventana::teclas_repetidas;

const TIPOS: [Tipo; 4] = [Tipo::UsuarioNuevo, Tipo::UsuarioModificar, Tipo::GrupoNuevo, Tipo::GrupoModificar];

fn t(textos: &[&str]) -> Vec<String> {
    textos.iter().map(|texto| (*texto).to_owned()).collect()
}

#[test]
fn el_filtro_deja_lo_que_coincide_y_lo_marcado() {
    let opciones = t(&["adm", "Admins", "sudo", "web"]);
    let marcadas: BTreeSet<String> = ["web".to_owned()].into();
    assert_eq!(visibles(&opciones, &marcadas, ""), opciones);
    assert_eq!(visibles(&opciones, &marcadas, "  "), opciones);
    assert_eq!(visibles(&opciones, &marcadas, "ad"), ["adm", "Admins", "web"]);
    assert_eq!(visibles(&opciones, &marcadas, " ADM "), ["adm", "Admins", "web"]);
    assert_eq!(visibles(&opciones, &BTreeSet::new(), "zzz"), Vec::<String>::new());
}

#[test]
fn las_opciones_incluyen_lo_marcado_que_no_estaba_en_la_lista() {
    assert_eq!(con_marcadas(&t(&["adm", "web"]), &t(&["web", "ido"])), ["adm", "web", "ido"]);
    assert_eq!(con_marcadas(&t(&["adm"]), &[]), ["adm"]);
}

#[test]
fn el_rotulo_de_una_bandera_dice_cual_es() {
    let bandera = &Tipo::UsuarioNuevo.formulario().banderas[0];
    assert_eq!(rotulo_bandera(bandera), "Crear el directorio personal (-m)");
}

#[test]
fn cada_campo_tiene_su_rotulo_con_tecla_de_acceso() {
    for tipo in TIPOS {
        for campo in tipo.formulario().campos {
            let rotulo = rotulo_campo(tipo, campo.clave);
            assert_eq!(rotulo.replace('&', ""), campo.etiqueta, "{tipo:?} {}", campo.clave);
            assert!(rotulo.contains('&'), "{rotulo}");
        }
    }
    assert_eq!(rotulo_campo(Tipo::UsuarioNuevo, "username"), "&Nombre de usuario:");
    assert_eq!(rotulo_campo(Tipo::UsuarioModificar, "username"), "&Usuario:");
    assert_eq!(rotulo_campo(Tipo::GrupoModificar, "groupname"), "&Grupo:");
}

#[test]
fn las_teclas_de_acceso_de_cada_formulario_no_se_repiten() {
    for tipo in TIPOS {
        let rotulos = rotulos(tipo);
        assert_eq!(teclas_repetidas(&rotulos), Vec::<char>::new(), "{tipo:?}: {rotulos:?}");
    }
    assert!(rotulos(Tipo::UsuarioNuevo).contains(&"C&ontraseña:"));
    assert!(rotulos(Tipo::UsuarioModificar).contains(&"C&ontraseña nueva:"));
    assert!(rotulos(Tipo::GrupoNuevo).contains(&"&Miembros:"));
    assert!(!rotulos(Tipo::GrupoNuevo).contains(&"Grupo &primario:"));
}

#[test]
fn la_casilla_de_la_carpeta_dice_cual_es() {
    assert_eq!(rotulo_borrar_home("/home/ana"), "&Eliminar también la carpeta personal (/home/ana)");
    assert_eq!(rotulo_borrar_home("/srv/a&b"), "&Eliminar también la carpeta personal (/srv/a&&b)");
}

#[test]
fn al_marcar_con_el_teclado_se_dice_como_quedo() {
    assert_eq!(texto_marca("sudo", true), "sudo, marcado");
    assert_eq!(texto_marca("sudo", false), "sudo, sin marcar");
}

#[test]
fn marcar_una_opcion_desmarca_la_incompatible_y_lo_dice() {
    let formulario = Tipo::UsuarioNuevo.formulario();
    let otra = incompatible(formulario, "-m").unwrap();
    assert_eq!(otra.bandera, "-M");
    assert!(incompatible(formulario, "-r").is_none());
    assert_eq!(
        texto_desmarcada(otra.etiqueta),
        format!("Se desmarcó «{}», que es incompatible con esta opción", otra.etiqueta)
    );
}
