//! Compara el port con lo que hace el original: `casos_del_original.json`
//! se generó ejecutando `logica/actualizacion.py` sobre estos mismos datos.

use std::sync::OnceLock;

use serde_json::{Value, json};

use super::recrear::*;
use super::yaml::*;
use super::*;

fn casos() -> &'static Value {
    static CASOS: OnceLock<Value> = OnceLock::new();
    CASOS.get_or_init(|| serde_json::from_str(include_str!("casos_del_original.json")).unwrap())
}

fn motor() -> Motor {
    Motor { clave: "docker".into(), etiqueta: "Docker".into(), binario: "/usr/bin/docker".into(), version: String::new() }
}

fn cadenas(valor: &Value) -> Vec<String> {
    valor.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
}

fn clave_estado(estado: Estado) -> &'static str {
    match estado {
        Estado::AlDia => "al_dia",
        Estado::Disponible => "disponible",
        Estado::Pendiente => "pendiente",
        Estado::Local => "local",
        Estado::Fijada => "fijada",
        Estado::Desconocido => "desconocido",
    }
}

#[test]
fn lee_las_referencias_como_el_original() {
    for caso in casos()["referencias"].as_array().unwrap() {
        let escrita = caso[0].as_str().unwrap();
        let leida = referencia(escrita);
        let esperada = &caso[1];
        assert_eq!(
            json!([leida.texto, leida.nombre, leida.etiqueta, leida.fijada, leida.por_id]),
            *esperada,
            "referencia de {escrita:?}"
        );
        let de = match fuente(&leida) {
            Fuente::Oficial => "oficial",
            Fuente::Hub => "hub",
            Fuente::Registro => "registro",
        };
        assert_eq!(de, caso[2], "fuente de {escrita:?}");
        assert_eq!(clave_ref(&leida.nombre, &leida.etiqueta), caso[3].as_str().unwrap(), "clave de {escrita:?}");
    }
    for caso in casos()["repo_normal"].as_array().unwrap() {
        assert_eq!(repo_normal(caso[0].as_str().unwrap()), caso[1].as_str().unwrap());
    }
}

#[test]
fn analiza_cada_contenedor_y_da_su_estado_como_el_original() {
    let imagenes = casos()["imagenes"].as_array().unwrap();
    let contenedores = casos()["contenedores"].as_array().unwrap();
    assert_eq!(refs_a_inspeccionar(contenedores), cadenas(&casos()["refs_a_inspeccionar"]));
    let remotos_casos = casos()["remotos_casos"].as_array().unwrap();
    for caso in casos()["analisis"].as_array().unwrap() {
        let elegidas: Vec<Value> =
            imagenes.iter().filter(|imagen| caso["imagenes"].as_array().unwrap().contains(&imagen["Id"])).cloned().collect();
        let analisis = analizar(&caso["contenedor"], &indexar_imagenes(&elegidas));
        let donde = format!("{} con {}", caso["contenedor"], caso["imagenes"]);
        assert_eq!(analisis.propios.iter().cloned().collect::<Vec<_>>(), cadenas(&caso["propios"]), "{donde}");
        assert_eq!(analisis.imagen_contenedor.as_ref().map_or(&Value::Null, |i| &i["Id"]), &caso["imagen_contenedor"], "{donde}");
        assert_eq!(analisis.imagen_etiqueta.as_ref().map_or(&Value::Null, |i| &i["Id"]), &caso["imagen_etiqueta"], "{donde}");
        let consulta = consulta_remota(&analisis);
        assert_eq!(json!(consulta), caso["consulta"], "{donde}");
        for (remoto, esperado) in remotos_casos.iter().zip(caso["estados"].as_array().unwrap()) {
            let remoto = match remoto {
                Value::Null => None,
                Value::String(_) => Some(EnRegistro::NoExiste),
                digests => Some(EnRegistro::Digests(cadenas(digests).into_iter().collect())),
            };
            assert_eq!(clave_estado(estado(&analisis, remoto.as_ref())), esperado, "{donde} con {remoto:?}");
        }
        assert_eq!(es_local(&analisis, &Remotos::new()), caso["local_sin"], "{donde}");
        // Sin consulta que hacer no hay respuesta «no existe» posible.
        if let Some(consulta) = consulta {
            let no_existe = Remotos::from([(consulta, EnRegistro::NoExiste)]);
            assert_eq!(es_local(&analisis, &no_existe), caso["local_noexiste"], "{donde}");
        }
    }
}

#[test]
fn los_textos_de_cada_estado_son_los_del_original() {
    for estado in [Estado::AlDia, Estado::Disponible, Estado::Pendiente, Estado::Local, Estado::Fijada, Estado::Desconocido] {
        let esperado = &casos()["estados"][clave_estado(estado)];
        assert_eq!(estado.texto(), esperado["texto"]);
        assert_eq!(estado.detalle(), esperado["detalle"]);
    }
}

#[test]
fn arma_los_comandos_como_el_original() {
    let c = &casos()["cmds"];
    let m = motor();
    let lista = |textos: &[&str]| textos.iter().map(|t| t.to_string()).collect::<Vec<_>>();
    assert_eq!(cmd_inspeccionar(&m, &lista(&["abc", "d'e"])), c["inspeccionar"]);
    assert_eq!(cmd_inspeccionar_imagenes(&m, &lista(&["nginx:1", "a b"])), c["inspeccionar_imagenes"]);
    assert_eq!(cmd_consultar_registros(&m, &lista(&["ghcr.io/a/b:1", "x y"])), c["consultar_registros"]);
    assert_eq!(cmd_leer("/srv/mi app/c.yaml"), c["leer"]);
    assert_eq!(cmd_reemplazar("/srv/mi app/c.yaml"), c["reemplazar"]);
    assert_eq!(cmd_restaurar("/srv/c.yaml"), c["restaurar"]);
    assert_eq!(cmd_descargar(&m, "nginx:1"), c["descargar"]);
    // El original no pone `--` antes del contexto; aquí sí, para que una
    // carpeta que empiece por guion no se lea como opción.
    let construir = c["construir"].as_str().expect("texto").replace(" '/srv/mi app'", " -- '/srv/mi app'");
    assert_eq!(cmd_construir(&m, "mi:1", "/srv/Dockerfile", "/srv/mi app"), construir);
    assert!(cmd_construir(&m, "mi:1", "/srv/Dockerfile", "-app").ends_with(" -- -app"));
    assert_eq!(cmd_eliminar_imagen(&m, "sha256:aaa"), c["eliminar_imagen"]);
}

#[test]
fn lee_lo_que_contestan_los_registros() {
    let leido = leer_registros(casos()["registros"]["salida"].as_str().unwrap());
    let esperado = casos()["registros"]["leido"].as_object().unwrap();
    assert_eq!(leido.len(), esperado.len());
    for (referencia, digests) in esperado {
        assert_eq!(leido[referencia], EnRegistro::Digests(cadenas(digests).into_iter().collect()));
    }
}

#[test]
fn reconoce_el_origen_y_arma_los_comandos_de_compose() {
    for caso in casos()["origenes"].as_array().unwrap() {
        let o = origen(&json!({"Config": {"Labels": caso["labels"]}}));
        assert_eq!(json!([if o.compose { "compose" } else { "run" }, o.proyecto, o.servicio, o.archivos, o.carpeta]), caso["origen"]);
        if o.compose {
            let m = motor();
            let comandos =
                [cmd_compose_config(&m, &o), cmd_compose_pull(&m, &o), cmd_compose_build(&m, &o), cmd_compose_up(&m, &o, false), cmd_compose_up(&m, &o, true)];
            assert_eq!(json!(comandos), caso["cmds"]);
        }
    }
    for caso in casos()["servicio_config"].as_array().unwrap() {
        assert_eq!(json!(servicio_config(caso[0].as_str().unwrap(), caso[1].as_str().unwrap())), caso[2]);
    }
    for caso in casos()["nombres"].as_array().unwrap() {
        assert_eq!(nombre_contenedor(&caso[0]), caso[1].as_str().unwrap());
    }
}

#[test]
fn busca_y_cambia_la_linea_de_la_imagen_como_el_original() {
    let yamls = &casos()["yamls"];
    for caso in casos()["yaml_casos"].as_array().unwrap() {
        let texto = yamls[caso["yaml"].as_str().unwrap()].as_str().unwrap();
        let servicio = caso["servicio"].as_str().unwrap();
        let donde = format!("{} / {servicio}", caso["yaml"]);
        if caso["fallo_del_original"] == true {
            // El original se rompe con `image:` vacío; aquí se explica.
            assert_eq!(
                cambiar_imagen(texto, servicio, "nueva/img:9"),
                Err(NoEditable("la imagen no está escrita en la misma línea que image:.".into())),
                "{donde}"
            );
            continue;
        }
        match buscar_imagen(texto, servicio) {
            Ok(encontrada) => {
                let encontrada = encontrada.map(|(numero, v)| json!([numero, [v.valor, v.comillas, v.comentario]]));
                assert!(caso.get("buscar_error").is_none(), "{donde}: se esperaba {}", caso["buscar_error"]);
                assert_eq!(json!(encontrada), caso["buscar"], "{donde}");
            }
            Err(NoEditable(motivo)) => assert_eq!(motivo, caso["buscar_error"], "{donde}"),
        }
        match cambiar_imagen(texto, servicio, "nueva/img:9") {
            Ok(cambiado) => assert_eq!(cambiado, caso["cambiar"], "{donde}"),
            Err(NoEditable(motivo)) => assert_eq!(motivo, caso["cambiar_error"], "{donde}"),
        }
    }
}

#[test]
fn elige_el_archivo_que_define_la_imagen() {
    let yamls = &casos()["yamls"];
    for caso in casos()["editable"].as_array().unwrap() {
        let textos: Vec<(String, String)> = cadenas(&caso["archivos"])
            .into_iter()
            .map(|nombre| (format!("/srv/p/{nombre}.yaml"), yamls[nombre.as_str()].as_str().unwrap().to_string()))
            .collect();
        match archivo_editable(&textos, caso["servicio"].as_str().unwrap()) {
            Ok(ruta) => assert_eq!(ruta, caso["ruta"], "{caso}"),
            Err(NoEditable(motivo)) => assert_eq!(motivo, caso["error"], "{caso}"),
        }
    }
}

#[test]
fn arma_el_docker_create_como_el_original() {
    let contenedores = &casos()["contenedores_run"];
    let imagen = &casos()["imagenes"][0];
    let creados = casos()["creados"].as_object().unwrap();
    assert_eq!(creados.len(), 28);
    for (clave, esperado) in creados {
        let (nombre, base) = clave.split_once('/').unwrap();
        let base = (base == "con_base").then_some(imagen);
        match argumentos_crear(&contenedores[nombre], base, "nginx:1.28") {
            Ok(creacion) => {
                assert_eq!(json!(creacion.crear), esperado["args"], "{clave}");
                assert_eq!(json!(creacion.conexiones), esperado["conexiones"], "{clave}");
                assert_eq!(json!(creacion.avisos), esperado["avisos"], "{clave}");
            }
            Err(NoRecreable(motivo)) => assert_eq!(motivo, esperado["error"], "{clave}"),
        }
    }
}

#[test]
fn el_guion_de_recrear_es_el_del_original() {
    let esperado = &casos()["recrear"];
    let rico = argumentos_crear(&casos()["contenedores_run"]["rico"], Some(&casos()["imagenes"][0]), "nginx:1.28").unwrap();
    let anterior = nombre_anterior("mi web", 1_700_000_000);
    assert_eq!(anterior, esperado["anterior"]);
    assert_eq!(cmd_recrear(&motor(), "mi web", &anterior, &rico, true), esperado["en_marcha"]);
    let simple = Creacion { crear: vec!["--name".into(), "s".into(), "img".into()], ..Creacion::default() };
    assert_eq!(cmd_recrear(&motor(), "mi web", &anterior, &simple, false), esperado["detenido"]);
}

#[test]
fn escribe_los_numeros_como_g() {
    for caso in casos()["g"].as_array().unwrap() {
        assert_eq!(formato_g(caso[0].as_f64().unwrap() / 1e9), caso[1].as_str().unwrap(), "{}", caso[0]);
    }
}

#[test]
fn compara_imagenes_por_su_huella_y_las_describe() {
    let imagenes = casos()["imagenes"].as_array().unwrap();
    let mut misma = imagenes[0].clone();
    misma["Id"] = json!("otro");
    assert_eq!(json!([huella(&imagenes[0]) == huella(&misma), huella(&imagenes[0]) == huella(&imagenes[1])]), casos()["huella_iguales"]);
    for caso in casos()["describir"].as_array().unwrap() {
        assert_eq!(describir_imagen(Some(&caso[0]).filter(|v| !v.is_null())), caso[1].as_str().unwrap());
    }
}

#[test]
fn pregunta_a_docker_hub_solo_lo_que_esta_alli() {
    // Sin servidor: nada se puede consultar, y nada se inventa.
    let hub = Hub::con_bases("http://127.0.0.1:9/x", "http://127.0.0.1:9");
    let refs = vec!["nginx:1".to_string(), "ghcr.io/a/b:1".to_string()];
    assert_eq!(consultar_hub(&hub, &refs), Remotos::new());
}
