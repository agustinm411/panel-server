use nucleo::paquetes::{Estado, Gestor, Paquete};
use nucleo::programas::Accion as Operacion;
use remoto::operaciones::programas::Lista;

use super::*;
use crate::ventana::{ROTULOS_PROGRAMA, teclas_repetidas};

#[test]
fn las_teclas_de_acceso_no_se_repiten() {
    let mut todos = ROTULOS.to_vec();
    todos.extend_from_slice(ROTULOS_PROGRAMA);
    assert_eq!(teclas_repetidas(&todos), Vec::<char>::new());
    assert!(crate::panel_tarea::ROTULOS.iter().all(|r| ROTULOS.contains(r)));
}

#[test]
fn las_filas_se_agregan_de_a_tramos() {
    assert_eq!(tramo(950, 0), 200);
    assert_eq!(tramo(950, 800), 150);
    assert_eq!(tramo(10, 0), 10);
    assert_eq!(tramo(10, 10), 0);
    assert_eq!(tramo(0, 0), 0);
}

#[test]
fn antes_de_operar_se_mira_el_paquete_elegido() {
    assert_eq!(revisar(None, Operacion::Instalar), Err(SIN_ELECCION.to_owned()));
    assert_eq!(revisar(Some(("zsh", Estado::Disponible)), Operacion::Instalar), Ok(()));
    assert_eq!(
        revisar(Some(("zsh", Estado::Instalado)), Operacion::Instalar),
        Err("«zsh» ya está instalado.".to_owned())
    );
    assert_eq!(revisar(Some(("zsh", Estado::Instalado)), Operacion::Desinstalar), Ok(()));
    assert_eq!(
        revisar(Some(("zsh", Estado::SoloConfig)), Operacion::Desinstalar),
        Err("«zsh» no está instalado.".to_owned())
    );
    assert_eq!(revisar(Some(("zsh", Estado::SoloConfig)), Operacion::Purgar), Ok(()));
    assert_eq!(
        revisar(Some(("zsh", Estado::Disponible)), Operacion::Purgar),
        Err("«zsh» no está instalado.".to_owned())
    );
}

#[test]
fn el_texto_del_gestor_dice_que_muestra_la_columna_de_origen() {
    let lista = Lista {
        gestor: Gestor::Apt,
        paquetes: vec![Paquete {
            nombre: "hello".into(),
            version: "2.10".into(),
            estado: Estado::Instalado,
            origen: "amd64".into(),
        }],
        aviso: String::new(),
    };
    assert_eq!(
        texto_gestor(Some(&lista)),
        "Gestor: apt (Debian y derivados). 1 paquetes en total, 1 instalados. La columna «Origen» es la arquitectura."
    );
    let lista = Lista { gestor: Gestor::Pacman, ..lista };
    assert!(texto_gestor(Some(&lista)).ends_with("La columna «Origen» es el repositorio."));
    assert_eq!(texto_gestor(None), "");
    assert_eq!(rotulo_gestor(None), "");
    assert_eq!(rotulo_gestor(Some(&lista)), "Gestor: pacman (Arch y derivados). 1 paquetes en total, 1 instalados.");
}

#[test]
fn titulos_de_los_botones() {
    assert_eq!(NOMBRE, "Gestor de paquetes");
    assert_eq!(titulo(Boton::Actualizar), "Actualizar lista");
    assert_eq!(titulo(Boton::BuscarActualizaciones), "Buscar actualizaciones");
    assert_eq!(titulo(Boton::Operar(Operacion::Instalar)), "Instalar");
    assert_eq!(titulo(Boton::Operar(Operacion::Purgar)), "Purgar configuración");
}

#[test]
fn elevar_la_sesion_no_es_cambiar_de_maquina() {
    use crate::sesion::Resumen;
    let conectado = Resumen { activa: true, ..Resumen::default() };
    let elevado = Resumen { root: true, ..conectado.clone() };
    assert_eq!(maquina(&conectado), maquina(&elevado));
    let en_contenedor = Resumen { contenedor: Some("web".into()), ..elevado.clone() };
    assert_ne!(maquina(&elevado), maquina(&en_contenedor));
    assert_ne!(maquina(&elevado), maquina(&Resumen::default()));
}

#[test]
fn lo_que_se_dice_al_agregar_filas() {
    assert_eq!(texto_agregados(200, "x"), "Se agregaron 200 paquetes. x");
    assert_eq!(texto_agregados(1, "x"), "Se agregó 1 paquete. x");
}
