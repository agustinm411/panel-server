use remoto::operaciones::bd::Etapa;

use super::*;
use crate::ventana::teclas_repetidas;

#[test]
fn migas_por_nivel() {
    let ruta = |nivel| migas(nivel, "tienda", "public.clientes");
    assert_eq!(ruta(Nivel::Bases), vec![(NOMBRE.to_owned(), None)]);
    assert_eq!(ruta(Nivel::Tablas), vec![(NOMBRE.to_owned(), Some(Nivel::Bases)), ("tienda".to_owned(), None)]);
    assert_eq!(
        ruta(Nivel::Estructura),
        vec![
            (NOMBRE.to_owned(), Some(Nivel::Bases)),
            ("tienda".to_owned(), Some(Nivel::Tablas)),
            ("Estructura de public.clientes".to_owned(), None)
        ]
    );
    assert_eq!(ruta(Nivel::Filas).last(), Some(&("Filas de public.clientes".to_owned(), None)));
    assert_eq!(ruta(Nivel::Privilegios).last(), Some(&("Privilegios".to_owned(), None)));
    // Solo el último paso es donde se está.
    for nivel in NIVELES {
        let ruta = ruta(nivel);
        assert_eq!(ruta.iter().filter(|(_, a)| a.is_none()).count(), 1);
        assert!(ruta.last().unwrap().1.is_none());
    }
}

#[test]
fn titulos_por_nivel() {
    let de = |nivel| titulo(nivel, "tienda", "clientes");
    assert_eq!(de(Nivel::Bases), "Bases de datos");
    assert_eq!(de(Nivel::Tablas), "Base de datos «tienda»");
    assert_eq!(de(Nivel::Estructura), "Estructura de «clientes»");
    assert_eq!(de(Nivel::Filas), "Filas de «clientes»");
    assert_eq!(de(Nivel::Privilegios), "Privilegios sobre «tienda»");
}

#[test]
fn subir_desde_cada_nivel() {
    assert_eq!(superior(Nivel::Bases), None);
    assert_eq!(superior(Nivel::Tablas), Some(Nivel::Bases));
    for nivel in [Nivel::Estructura, Nivel::Filas, Nivel::Privilegios] {
        assert_eq!(superior(nivel), Some(Nivel::Tablas));
    }
}

#[test]
fn acciones_por_nivel() {
    let pedidos = |nivel| acciones_de(nivel).into_iter().map(|(pedido, _, _)| pedido).collect::<Vec<_>>();
    assert_eq!(
        pedidos(Nivel::Bases),
        [Pedido::CrearBase, Pedido::AbrirBase, Pedido::EliminarBase, Pedido::Exportar, Pedido::Importar, Pedido::Actualizar]
    );
    assert_eq!(
        pedidos(Nivel::Filas),
        [Pedido::AgregarFila, Pedido::EditarFila, Pedido::EliminarFila, Pedido::Actualizar, Pedido::MostrarMas, Pedido::Subir]
    );
    for nivel in NIVELES {
        let acciones = acciones_de(nivel);
        // Actualizar está en todos, con F5; subir, en todos menos el primero.
        assert!(acciones.contains(&(Pedido::Actualizar, Some("F5"), None)), "{nivel:?}");
        assert_eq!(acciones.contains(&(Pedido::Subir, None, Some("Retroceso"))), nivel != Nivel::Bases, "{nivel:?}");
        // Ninguna tecla de la lista pide dos cosas.
        let teclas: Vec<_> = acciones.iter().filter_map(|(_, _, tecla)| *tecla).collect();
        let mut unicas = teclas.clone();
        unicas.sort_unstable();
        unicas.dedup();
        assert_eq!(teclas.len(), unicas.len(), "{nivel:?}");
        // Y ningún pedido está dos veces en el menú.
        let etiquetas: std::collections::BTreeSet<_> = acciones.iter().map(|(pedido, _, _)| etiqueta(*pedido)).collect();
        assert_eq!(etiquetas.len(), acciones.len(), "{nivel:?}");
    }
}

#[test]
fn las_teclas_de_acceso_no_se_repiten_en_ningun_nivel() {
    // Las de la ventana y, donde se ve, las del panel de la operación.
    const VENTANA: [&str; 6] = ["&a", "&x", "&s", "&c", "&y", "&o"];
    for nivel in NIVELES {
        let mut todos = rotulos(nivel);
        todos.extend(VENTANA);
        assert_eq!(teclas_repetidas(&todos), Vec::<char>::new(), "{nivel:?}");
        // Cada botón tiene la suya.
        for (_, rotulo, _) in botones(nivel) {
            assert!(crate::ventana::tecla_de_acceso(rotulo).is_some(), "{rotulo}");
        }
    }
}

#[test]
fn titulo_de_los_dialogos_de_un_pedido() {
    assert_eq!(titulo_pedido(Pedido::CrearBase), "Crear base de datos");
    assert_eq!(titulo_pedido(Pedido::EliminarFila), "Eliminar fila");
}

#[test]
fn detalle_de_avance_por_etapa() {
    assert_eq!(detalle_importar(Etapa::Revisando, 40), "Revisando el archivo… 40 %");
    assert_eq!(detalle_importar(Etapa::Creando, 0), "Creando la base de datos…");
    assert_eq!(detalle_importar(Etapa::Importando, 73), "Importando… 73 %");
    assert_eq!(detalle_exportar(0), format!("{} exportados", textos::texto_tamano(0)));
}

#[test]
fn textos_de_la_seccion() {
    assert_eq!(texto_agregadas(200, 400, 450), "Se agregaron 200 filas. Se muestran 400 de 450.");
    assert_eq!(rotulo_privilegio("SELECT", "leer filas"), "SELECT: leer filas");
    assert_eq!(literal("a&b"), "a&&b");
    assert!(bases::pregunta_iniciar("MariaDB").starts_with("El servicio de MariaDB está detenido."));
    assert!(tablas::pregunta_eliminar_tabla("public.x").contains("la tabla «public.x»"));
    assert_eq!(
        privilegios::pregunta_descartar("ana@localhost"),
        "Hay cambios en los privilegios de ana@localhost que no se aplicaron. ¿Desea descartarlos?"
    );
    assert!(privilegios::mensaje_usuario_creado("ana").starts_with("El usuario ana se creó correctamente."));
    assert!(tablas::columna_nueva().nulo);
}
