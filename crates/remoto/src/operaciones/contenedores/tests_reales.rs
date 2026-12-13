//! Las operaciones contra un Docker de verdad, en esta misma máquina.
//! No corren solas: `cargo test -p remoto contenedores::tests_reales -- --ignored --test-threads 1`.
//! Crean y borran contenedores `panel-prueba-*` y descargan imágenes de alpine.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

use nucleo::ResultadoComando;
use nucleo::contenedores::{Motor, Operacion};

use super::*;
use crate::actualizacion::Estado;
use crate::cancelacion::Cancelacion;
use crate::docker_hub::Hub;
use crate::error::ErrorRemoto;
use crate::operaciones::Remoto;

/// Corre los comandos aquí mismo, como root.
struct Local;

fn sh(comando: &str, entrada: Option<&str>) -> ResultadoComando {
    let mut proceso = Command::new("sh")
        .args(["-c", comando])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut tuberia = proceso.stdin.take().unwrap();
    tuberia.write_all(entrada.unwrap_or_default().as_bytes()).unwrap();
    drop(tuberia);
    let salida = proceso.wait_with_output().unwrap();
    ResultadoComando::nuevo(
        &String::from_utf8_lossy(&salida.stdout),
        &String::from_utf8_lossy(&salida.stderr),
        salida.status.code().unwrap_or(-1),
    )
}

impl Remoto for Local {
    fn correr(&self, comando: &str, _: bool, entrada: Option<&str>, _: u64) -> Result<ResultadoComando, ErrorRemoto> {
        Ok(sh(comando, entrada))
    }

    fn correr_en_vivo(&self, comando: &str, _: bool, _: u64, al_llegar: &mut dyn FnMut(&str)) -> Result<ResultadoComando, ErrorRemoto> {
        let resultado = sh(&format!("exec 2>&1; {comando}"), None);
        resultado.stdout.lines().for_each(al_llegar);
        Ok(resultado)
    }

    fn correr_seguido(
        &self,
        _: &str,
        _: bool,
        _: Option<&str>,
        _: u64,
        _: Option<&Cancelacion>,
        _: &mut dyn FnMut(&str),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        unimplemented!()
    }

    fn correr_binario(
        &self,
        _: &str,
        _: bool,
        _: Option<&mut dyn Read>,
        _: Option<&mut dyn Write>,
        _: Option<&Cancelacion>,
        _: &mut dyn FnMut(u64),
    ) -> Result<ResultadoComando, ErrorRemoto> {
        unimplemented!()
    }

    fn exigir_root(&self) -> Result<(), ErrorRemoto> {
        Ok(())
    }

    fn es_root(&self) -> bool {
        true
    }

    fn nombre_contenedor(&self) -> Option<String> {
        None
    }
}

fn motor() -> Motor {
    motores(&Local).unwrap().into_iter().find(Motor::gestionable).expect("hace falta Docker")
}

fn docker(argumentos: &str) -> String {
    let resultado = sh(&format!("docker {argumentos}"), None);
    assert!(resultado.ok(), "docker {argumentos}: {}", resultado.stderr);
    resultado.stdout.trim().to_owned()
}

fn limpiar(nombre: &str) {
    sh(&format!("docker rm -f {nombre} $(docker ps -aq --filter name={nombre}-anterior)"), None);
}

fn id_de(nombre: &str) -> String {
    listar(&Local, &motor()).unwrap().into_iter().find(|fila| fila.nombre == nombre).expect("no está en la lista").id
}

fn actualizar(peticion: Peticion) -> (Actualizado, Vec<String>) {
    let trabajo = preparar(&Local, Hub::global(), &motor(), peticion).unwrap();
    let mut lineas = Vec::new();
    let fin = trabajo.correr(&Local, &mut |linea| lineas.push(linea.to_owned())).unwrap();
    (fin, lineas)
}

#[test]
#[ignore = "requiere Docker"]
fn la_lista_y_las_operaciones_con_un_docker_real() {
    let nombre = "panel-prueba-lista";
    limpiar(nombre);
    docker(&format!("run -d --name {nombre} --network none alpine:3.20 sleep 100000"));
    let id = id_de(nombre);
    let (fila, usuario) = entrar(&Local, &motor(), &id).unwrap();
    assert_eq!((fila.imagen.as_str(), usuario.as_str()), ("alpine:3.20", "root"));
    assert!(fila.en_marcha());

    assert_eq!(operar(&Local, &motor(), Operacion::Detener, &id).unwrap(), format!("Contenedor «{nombre}» detenido."));
    let detenido = listar(&Local, &motor()).unwrap().into_iter().find(|fila| fila.id == id).unwrap();
    assert!(!detenido.en_marcha());
    assert!(entrar(&Local, &motor(), &id).unwrap_err().to_string().contains("no está en marcha"));
    assert_eq!(operar(&Local, &motor(), Operacion::Reiniciar, &id).unwrap(), format!("Contenedor «{nombre}» reiniciado."));
    assert!(operar(&Local, &motor(), Operacion::Eliminar, &id).unwrap_err().to_string().contains("en su estado actual"));
    operar(&Local, &motor(), Operacion::Detener, &id).unwrap();
    assert_eq!(operar(&Local, &motor(), Operacion::Eliminar, &id).unwrap(), format!("Contenedor «{nombre}» eliminado."));
    assert!(listar(&Local, &motor()).unwrap().iter().all(|fila| fila.id != id));
}

#[test]
#[ignore = "requiere Docker"]
fn actualizar_un_docker_run_real_a_otra_version() {
    let nombre = "panel-prueba-run";
    limpiar(nombre);
    docker(&format!(
        "run -d --name {nombre} --network none -e SALUDO='hola mundo' -v panel-prueba-datos:/datos \
         --label 'nota=con espacios' alpine:3.20 sleep 100000"
    ));
    let id = id_de(nombre);

    let comprobacion = comprobar(&Local, Hub::global(), &motor()).unwrap();
    let estado = comprobacion.estados.get(&id).copied();
    assert!(matches!(estado, Some(Estado::AlDia | Estado::Disponible | Estado::Desconocido)), "{estado:?}");

    let info = info_actualizacion(&Local, Hub::global(), &motor(), &id).unwrap();
    assert_eq!((info.nombre.as_str(), info.imagen.as_str(), info.etiqueta.as_str()), (nombre, "alpine:3.20", "3.20"));
    assert!(!info.compose && info.en_marcha && info.cambiar_version && !info.construir, "{info:?}");

    let (fin, lineas) = actualizar(Peticion { id: id.clone(), version: "3.21".into(), ..Peticion::default() });
    assert!(fin.ok && fin.actualizado, "{} — {lineas:?}", fin.estado);
    assert_eq!(fin.estado, format!("«{nombre}» actualizado a alpine:3.21."));
    assert!(fin.imagen_anterior.is_some_and(|anterior| anterior.texto.contains("alpine:3.20")));
    // Otro contenedor, igual al anterior salvo la imagen, y en marcha.
    let formato = "{{.Config.Image}}|{{.State.Running}}|{{index .Config.Labels \"nota\"}}|{{range .Mounts}}{{.Name}}:{{.Destination}}{{end}}";
    assert_eq!(docker(&format!("inspect -f '{formato}' {nombre}")), "alpine:3.21|true|con espacios|panel-prueba-datos:/datos");
    assert_eq!(docker(&format!("exec {nombre} sh -c 'echo $SALUDO; cut -d. -f1,2 /etc/alpine-release'")), "hola mundo\n3.21");
    assert_ne!(id_de(nombre), id);
    assert_eq!(docker(&format!("ps -aq --filter name={nombre}-anterior")), "");

    // Sin cambios no se toca.
    let nuevo = id_de(nombre);
    let (fin, _) = actualizar(Peticion { id: nuevo.clone(), ..Peticion::default() });
    assert!(fin.ok && !fin.actualizado, "{}", fin.estado);
    assert_eq!(id_de(nombre), nuevo);
    limpiar(nombre);
    sh("docker volume rm panel-prueba-datos", None);
}

#[test]
#[ignore = "requiere Docker"]
fn si_el_contenedor_real_no_arranca_con_la_imagen_nueva_se_vuelve_al_anterior() {
    let nombre = "panel-prueba-vuelta";
    limpiar(nombre);
    // Solo se queda en marcha con alpine 3.20.
    docker(&format!(
        "run -d --name {nombre} --network none alpine:3.20 sh -c 'grep -q ^3.20 /etc/alpine-release && sleep 100000'"
    ));
    let id = id_de(nombre);
    let (fin, lineas) = actualizar(Peticion { id: id.clone(), version: "3.21".into(), ..Peticion::default() });
    assert!(!fin.ok && !fin.actualizado);
    assert_eq!(
        fin.estado,
        format!("No se pudo poner en marcha «{nombre}» con la imagen nueva; el contenedor anterior quedó como estaba."),
        "{lineas:?}"
    );
    assert!(lineas.iter().any(|linea| linea == "El contenedor anterior quedó como estaba."), "{lineas:?}");
    // El de antes, con su nombre, su imagen y en marcha.
    assert_eq!(id_de(nombre), id);
    assert_eq!(docker(&format!("inspect -f '{{{{.Config.Image}}}}|{{{{.State.Running}}}}' {nombre}")), "alpine:3.20|true");
    limpiar(nombre);
}

#[test]
#[ignore = "requiere Docker"]
fn un_proyecto_compose_real_se_guarda_se_valida_se_arranca_y_se_actualiza() {
    let carpeta = std::env::temp_dir().join(format!("panel prueba compose {}", std::process::id()));
    let ruta = format!("{}/tienda/compose.yaml", carpeta.display());
    let yaml = "name: panel-prueba-compose\nservices:\n  web:\n    image: alpine:3.20  # la versión\n    command: sleep 100000\n    network_mode: none\n";
    sh("docker rm -f panel-prueba-compose-web-1", None);

    assert_eq!(guardar_compose(&Local, &motor(), &ruta, yaml, false), Ok(Guardado::Hecho(ruta.clone())));
    assert_eq!(guardar_compose(&Local, &motor(), &ruta, "otra cosa", false), Ok(Guardado::YaExiste));
    assert_eq!(std::fs::read_to_string(&ruta).unwrap(), yaml);
    let validacion = validar_compose(&Local, &motor(), &ruta).unwrap();
    assert!(validacion.valido, "{}", validacion.mensaje);

    let mut lineas = Vec::new();
    let arranque = arrancar(&Local, &motor(), &ruta, true, &mut |linea| lineas.push(linea.to_owned())).unwrap();
    assert!(arranque.ok, "{lineas:?}");
    let id = id_de("panel-prueba-compose-web-1");

    let info = info_actualizacion(&Local, Hub::global(), &motor(), &id).unwrap();
    assert!(info.compose && info.cambiar_version && !info.puede_construir, "{info:?}");
    assert_eq!(info.archivo, ruta);

    let (fin, lineas) = actualizar(Peticion { id, version: "3.21".into(), ..Peticion::default() });
    assert!(fin.ok && fin.actualizado, "{} — {lineas:?}", fin.estado);
    assert_eq!(std::fs::read_to_string(&ruta).unwrap(), yaml.replace("alpine:3.20", "alpine:3.21"));
    assert_eq!(std::fs::read_to_string(format!("{ruta}.bak")).unwrap(), yaml);
    assert_eq!(docker("inspect -f '{{.Config.Image}}|{{.State.Running}}' panel-prueba-compose-web-1"), "alpine:3.21|true");

    // Un archivo que Compose no entiende se dice, sin dar por malo el guardado.
    let malo = format!("{}/malo.yaml", carpeta.display());
    guardar_compose(&Local, &motor(), &malo, "services:\n  web:\n    ports: 80\n", false).unwrap();
    let validacion = validar_compose(&Local, &motor(), &malo).unwrap();
    assert!(!validacion.valido && !validacion.sin_compose);
    assert!(validacion.mensaje.starts_with(&format!("El archivo se guardó en {malo}, pero Docker Compose dice:\n\n")));

    sh("docker rm -f panel-prueba-compose-web-1", None);
    std::fs::remove_dir_all(carpeta).unwrap();
}
