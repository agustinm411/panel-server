use nucleo::bd::Clase;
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
        if nivel == Nivel::Bases {
            // Los dos rótulos del botón del aviso comparten tecla: nunca se
            // ven a la vez.
            assert_eq!(crate::ventana::tecla_de_acceso(R_INICIAR), crate::ventana::tecla_de_acceso(R_VER));
            todos.push(R_INICIAR);
        }
        assert_eq!(teclas_repetidas(&todos), Vec::<char>::new(), "{nivel:?}");
        // Cada botón tiene la suya.
        for (_, rotulo, _) in botones(nivel) {
            assert!(crate::ventana::tecla_de_acceso(rotulo).is_some(), "{rotulo}");
        }
    }
}

#[test]
fn sin_motor_en_marcha_solo_se_puede_actualizar() {
    let usables = |hay_motor, falta| {
        botones(Nivel::Bases).iter().filter(|(pedido, _, _)| disponible(*pedido, hay_motor, falta)).count()
    };
    assert_eq!(usables(true, Falta::Nada), botones(Nivel::Bases).len());
    for (hay_motor, falta) in [(false, Falta::Motor), (false, Falta::Nada), (true, Falta::Servicio), (true, Falta::Root)] {
        assert_eq!(usables(hay_motor, falta), 1, "{falta:?}");
        assert!(disponible(Pedido::Actualizar, hay_motor, falta));
    }
    assert_eq!(rotulo_falta(Falta::Servicio), Some(R_INICIAR));
    assert_eq!(rotulo_falta(Falta::Root), Some(R_VER));
    assert_eq!(rotulo_falta(Falta::Motor), None);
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

fn motor_de(clase: Clase, cliente: &str, activo: bool) -> Motor {
    Motor { clase, cliente: cliente.to_owned(), activo, nombre: cliente.to_owned(), version: "1".to_owned(), es_mariadb: false }
}

#[test]
fn al_volver_a_buscar_los_motores_se_conserva_la_clave_y_el_elegido() {
    let clave = || Some(Zeroizing::new("secreta".to_owned()));
    let antes = vec![
        Acceso { motor: motor_de(Clase::MySql, "mysql", true), clave: clave() },
        Acceso { motor: motor_de(Clase::PostgreSql, "psql", false), clave: None },
    ];
    // Se instaló otro delante, y el que estaba detenido ahora corre.
    let hallados = vec![motor_de(Clase::PostgreSql, "psql", true), motor_de(Clase::MySql, "mysql", true)];
    let (accesos, elegido) = fundir(&antes, hallados, Some(0));
    assert_eq!(accesos.iter().map(|a| a.motor.cliente.as_str()).collect::<Vec<_>>(), ["psql", "mysql"]);
    assert!(accesos[0].clave.is_none() && accesos[0].motor.activo);
    assert_eq!(accesos[1].clave.as_ref().map(|c| c.as_str()), Some("secreta"));
    assert_eq!(elegido, Some(1), "sigue elegido el mismo motor");
    // El elegido ya no está: queda el primero. Sin motores, ninguno.
    assert_eq!(fundir(&antes, vec![motor_de(Clase::PostgreSql, "psql", true)], Some(0)).1, Some(0));
    assert_eq!(fundir(&antes, Vec::new(), Some(0)).1, None);
}

#[test]
fn un_motor_que_dejo_de_contestar_se_reconoce() {
    let caido = ErrorMotor::Bd(format!("{}Can't connect", nucleo::bd::SIN_SERVICIO));
    assert!(sin_servicio(&caido));
    assert!(!sin_servicio(&ErrorMotor::Bd("Access denied".to_owned())));
    assert!(!sin_servicio(&ErrorMotor::Clave));
}

#[test]
fn la_tabla_elegida_se_busca_con_su_esquema() {
    let tabla = |esquema: &str, nombre: &str| Tabla { esquema: esquema.to_owned(), nombre: nombre.to_owned(), filas: 0 };
    let tablas = [tabla("public", "notas"), tabla("ventas", "notas"), tabla("ventas", "clientes")];
    assert_eq!(posicion_tabla(&tablas, Some("ventas"), "notas"), Some(1));
    assert_eq!(posicion_tabla(&tablas, Some("public"), "notas"), Some(0));
    // Sin esquema (una recién creada), la primera con ese nombre.
    assert_eq!(posicion_tabla(&tablas, None, "clientes"), Some(2));
    assert_eq!(posicion_tabla(&tablas, Some("otro"), "notas"), None);
}
