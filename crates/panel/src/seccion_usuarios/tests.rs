use nucleo::usuarios::Clase;
use remoto::error::ErrorRemoto;
use remoto::operaciones::ErrorOperacion;

use super::*;

#[test]
fn cada_boton_tiene_su_titulo() {
    assert_eq!(titulo(Boton::Actualizar), "Actualizar");
    assert_eq!(titulo(Boton::Agregar(Clase::Usuario)), "Agregar usuario");
    assert_eq!(titulo(Boton::Modificar(Clase::Usuario)), "Modificar usuario");
    assert_eq!(titulo(Boton::Eliminar(Clase::Usuario)), "Eliminar usuario");
    assert_eq!(titulo(Boton::Agregar(Clase::Grupo)), "Agregar grupo");
    assert_eq!(titulo(Boton::Modificar(Clase::Grupo)), "Modificar grupo");
    assert_eq!(titulo(Boton::Eliminar(Clase::Grupo)), "Eliminar grupo");
}

#[test]
fn sin_fila_elegida_se_pide_elegir_una() {
    assert_eq!(sin_eleccion(Clase::Usuario), "Seleccione un usuario de la lista");
    assert_eq!(sin_eleccion(Clase::Grupo), "Seleccione un grupo de la lista");
}

#[test]
fn el_formulario_se_vuelve_a_abrir_solo_si_se_puede_corregir() {
    assert!(reabrir(&ErrorOperacion::Validacion("mal".into())));
    assert!(reabrir(&ErrorOperacion::Fallo { mensaje: "useradd: ya existe".into(), salida: String::new() }));
    assert!(!reabrir(&ErrorOperacion::NoExiste("no está".into())));
    assert!(!reabrir(&ErrorOperacion::Remoto(ErrorRemoto::ConexionPerdida)));
    assert!(!reabrir(&ErrorOperacion::FaltaPermiso { mensaje: String::new(), pregunta: String::new() }));
}

#[test]
fn el_tipo_de_formulario_sale_de_la_clase() {
    use nucleo::formularios_cuentas::Tipo;
    assert_eq!(tipo_de(Clase::Usuario, false), Tipo::UsuarioNuevo);
    assert_eq!(tipo_de(Clase::Usuario, true), Tipo::UsuarioModificar);
    assert_eq!(tipo_de(Clase::Grupo, false), Tipo::GrupoNuevo);
    assert_eq!(tipo_de(Clase::Grupo, true), Tipo::GrupoModificar);
}

#[test]
fn quien_esta_conectado_solo_cuenta_fuera_de_un_contenedor() {
    assert_eq!(conectado("ana", None), Some("ana".to_owned()));
    assert_eq!(conectado("ana", Some("web")), None);
    assert_eq!(conectado("", None), None);
}

#[test]
fn las_teclas_de_acceso_no_chocan_con_las_de_la_ventana() {
    let todos: Vec<&str> = crate::ventana::ROTULOS_PROGRAMA.iter().chain(ROTULOS).copied().collect();
    assert_eq!(crate::ventana::teclas_repetidas(&todos), Vec::<char>::new());
}

#[test]
fn la_lista_se_vuelve_a_leer_si_algo_pudo_cambiar() {
    assert!(releer(&ErrorOperacion::Fallo { mensaje: "useradd: falló".into(), salida: String::new() }));
    assert!(releer(&ErrorOperacion::NoExiste("no está".into())));
    assert!(releer(&ErrorOperacion::Remoto(ErrorRemoto::Otro("tiempo".into()))));
    assert!(!releer(&ErrorOperacion::Validacion("mal".into())));
    assert!(!releer(&ErrorOperacion::FaltaPermiso { mensaje: String::new(), pregunta: String::new() }));
}
