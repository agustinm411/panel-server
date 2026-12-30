use nucleo::contenedores::{
    DENTRO_DE_CONTENEDOR, Motor, Operacion, SIN_MOTORES, YA_NO_EXISTE, cmd_arrancar, cmd_escribir, cmd_listar,
    cmd_probar_shell, cmd_sugerencias, cmd_validar,
};

use super::*;
use crate::actualizacion::{
    Estado, cmd_compose_config, cmd_compose_pull, cmd_compose_up, cmd_descargar, cmd_eliminar_imagen, cmd_inspeccionar,
    cmd_inspeccionar_imagenes, cmd_leer, cmd_reemplazar, cmd_restaurar, origen,
};
use crate::docker_hub::Hub;
use crate::error::ErrorRemoto;
use crate::operaciones::ErrorOperacion;
use crate::operaciones::doble::{Doble, bien, mal};

fn motor() -> Motor {
    Motor { clave: "docker".into(), etiqueta: "Docker".into(), binario: "/usr/bin/docker".into(), version: "Docker 27".into() }
}

/// Un Docker Hub que no contesta: nadie escucha en ese puerto.
fn sin_hub() -> Hub {
    Hub::con_bases("http://127.0.0.1:9/oficiales", "http://127.0.0.1:9")
}

const WEB: &str = "abc123def456";
const VIEJO: &str = "0123456789ab";
const LISTA: &str = "web\tnginx:1.27\tUp 2 hours\t80/tcp\tabc123def456\nviejo\tmi-app:latest\tExited (0) 3 days ago\t\t0123456789ab\n";
const NEGADO: &str = "permission denied while trying to connect to the Docker daemon socket";

fn con_lista() -> Doble {
    Doble::nuevo().con(&cmd_listar(&motor()), &[bien(LISTA)])
}

fn mensaje<T: std::fmt::Debug>(resultado: Result<T, ErrorOperacion>) -> String {
    resultado.unwrap_err().to_string()
}

// ---- Motores, lista y operaciones ----

#[test]
fn dentro_de_un_contenedor_no_se_gestiona() {
    let doble = Doble::nuevo().en_contenedor("web");
    assert_eq!(motores(&doble), Err(ErrorOperacion::EnContenedor(DENTRO_DE_CONTENEDOR.into())));
    assert_eq!(listar(&doble, &motor()).unwrap_err(), ErrorOperacion::EnContenedor(DENTRO_DE_CONTENEDOR.into()));
    assert!(doble.pedidos.borrow().is_empty());
}

#[test]
fn sin_motores_lo_dice() {
    assert_eq!(mensaje(motores(&Doble::nuevo())), SIN_MOTORES);
    let doble = Doble::nuevo().con("sh -c", &[bien("docker|/usr/bin/docker|Docker version 27\n")]);
    assert_eq!(motores(&doble).unwrap()[0].binario, "/usr/bin/docker");
}

#[test]
fn podman_no_se_gestiona() {
    let podman = Motor { clave: "podman".into(), etiqueta: "Podman".into(), binario: "/usr/bin/podman".into(), version: String::new() };
    assert_eq!(mensaje(listar(&Doble::nuevo(), &podman)), "La gestión de contenedores de Podman todavía no está disponible.");
}

#[test]
fn la_lista_va_con_sudo_solo_si_la_sesion_es_root() {
    let doble = con_lista();
    let filas = listar(&doble, &motor()).unwrap();
    assert_eq!(filas.len(), 2);
    assert_eq!(filas[0].nombre, "web");
    assert!(doble.pedido(&cmd_listar(&motor())).como_root);

    let doble = con_lista().sin_root();
    listar(&doble, &motor()).unwrap();
    assert!(!doble.pedido(&cmd_listar(&motor())).como_root);
}

#[test]
fn sin_permiso_para_el_socket_pide_elevar() {
    let doble = Doble::nuevo().sin_root().con(&cmd_listar(&motor()), &[mal(NEGADO, 1)]);
    assert_eq!(listar(&doble, &motor()).unwrap_err(), ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot));
}

#[test]
fn la_lista_que_falla_dice_por_que() {
    let doble = Doble::nuevo().con(&cmd_listar(&motor()), &[mal("template: error", 1)]);
    assert_eq!(
        mensaje(listar(&doble, &motor())),
        "No se pudo leer la lista de contenedores de Docker:\n\ntemplate: error"
    );
    let doble = Doble::nuevo().con(&cmd_listar(&motor()), &[mal("Cannot connect to the Docker daemon", 1)]);
    assert_eq!(
        listar(&doble, &motor()).unwrap_err(),
        ErrorOperacion::Validacion(nucleo::contenedores::MOTOR_SIN_RESPUESTA.to_owned())
    );
}

#[test]
fn detener_reiniciar_y_eliminar() {
    let doble = con_lista();
    assert_eq!(operar(&doble, &motor(), Operacion::Detener, WEB).unwrap(), "Contenedor «web» detenido.");
    assert_eq!(doble.pedido("/usr/bin/docker stop").comando, "/usr/bin/docker stop abc123def456");
    assert_eq!(operar(&doble, &motor(), Operacion::Eliminar, VIEJO).unwrap(), "Contenedor «viejo» eliminado.");
    assert_eq!(
        mensaje(operar(&doble, &motor(), Operacion::Eliminar, WEB)),
        "No se puede eliminar el contenedor «web» en su estado actual (Up 2 hours)."
    );
    assert_eq!(operar(&doble, &motor(), Operacion::Reiniciar, "no-esta").unwrap_err(), ErrorOperacion::NoExiste(YA_NO_EXISTE.into()));

    let doble = con_lista().con("/usr/bin/docker restart", &[mal("no puedo", 1)]);
    assert_eq!(mensaje(operar(&doble, &motor(), Operacion::Reiniciar, WEB)), "No se pudo reiniciar el contenedor «web»:\n\nno puedo");
}

// ---- Entrar ----

#[test]
fn entrar_dice_con_que_usuario() {
    let doble = con_lista().con(&cmd_probar_shell(&motor(), WEB), &[bien("root\n")]);
    let (fila, usuario) = entrar(&doble, &motor(), WEB).unwrap();
    assert_eq!((fila.nombre.as_str(), usuario.as_str()), ("web", "root"));
}

#[test]
fn no_se_entra_a_uno_detenido_ni_sin_sh() {
    let doble = con_lista();
    assert_eq!(mensaje(entrar(&doble, &motor(), VIEJO)), "El contenedor «viejo» no está en marcha.");

    let doble = con_lista().con(&cmd_probar_shell(&motor(), WEB), &[mal("exec: \"sh\": executable file not found in $PATH", 127)]);
    assert_eq!(
        mensaje(entrar(&doble, &motor(), WEB)),
        "El contenedor «web» no tiene un intérprete de comandos (sh), así que no se puede trabajar dentro de él. \
         Pasa con las imágenes mínimas, como las distroless."
    );

    let doble = con_lista().con(&cmd_probar_shell(&motor(), WEB), &[mal("está en pausa", 1)]);
    assert_eq!(mensaje(entrar(&doble, &motor(), WEB)), "No se pudo entrar al contenedor «web»:\n\nestá en pausa");
}

// ---- Arrancar un proyecto ----

#[test]
fn arrancar_cuenta_lo_que_pasa() {
    let ruta = "/srv/mi proyecto/compose.yaml";
    let doble = Doble::nuevo().con(&cmd_arrancar(&motor(), ruta), &[bien("Container web  Started\n")]);
    let mut lineas = Vec::new();
    let arranque = arrancar(&doble, &motor(), ruta, true, &mut |linea| lineas.push(linea.to_owned())).unwrap();
    assert!(arranque.ok && !arranque.falta_permiso);
    assert_eq!(arranque.estado, "Proyecto de /srv/mi proyecto/compose.yaml arrancado.");
    assert_eq!(
        lineas,
        [
            "Arrancando el proyecto de /srv/mi proyecto/compose.yaml... Si hay que descargar imágenes puede tardar varios minutos.",
            "Container web  Started"
        ]
    );
    let pedido = doble.pedido("/usr/bin/docker compose");
    assert_eq!(pedido.comando, "/usr/bin/docker compose -f '/srv/mi proyecto/compose.yaml' up -d");
    assert_eq!(pedido.tiempo, 1800);
    assert_eq!(titulo_arranque(ruta), "Arrancar el proyecto de /srv/mi proyecto/compose.yaml");
}

#[test]
fn arrancar_sin_permiso_lo_marca_para_repetir_como_root() {
    let ruta = "/srv/p/compose.yaml";
    let negado = nucleo::ResultadoComando::nuevo("open /srv/p/compose.yaml: Permission denied\n", "", 1);
    let doble = Doble::nuevo().sin_root().con(&cmd_arrancar(&motor(), ruta), std::slice::from_ref(&negado));
    let arranque = arrancar(&doble, &motor(), ruta, false, &mut |_| {}).unwrap();
    assert!(!arranque.ok && arranque.falta_permiso);
    assert_eq!(arranque.estado, "No se pudo arrancar el proyecto de /srv/p/compose.yaml.");

    let doble = Doble::nuevo().con(&cmd_arrancar(&motor(), ruta), &[negado]);
    assert!(!arrancar(&doble, &motor(), ruta, true, &mut |_| {}).unwrap().falta_permiso);
}

#[test]
fn el_permiso_se_decide_antes_de_lanzar() {
    assert_eq!(exigir_permiso(&Doble::nuevo(), false), Ok(true));
    assert_eq!(exigir_permiso(&Doble::nuevo().sin_root(), false), Ok(false));
    assert_eq!(exigir_permiso(&Doble::nuevo().sin_root(), true), Err(ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot)));
    assert_eq!(mensaje(validar_ruta_arranque("  ")), "Elija el archivo Compose del proyecto");
    assert_eq!(validar_ruta_arranque(" /a/b.yaml ").unwrap(), "/a/b.yaml");
}

// ---- Asistente de Compose ----

#[test]
fn el_asistente_funciona_sin_docker_hub() {
    let salida = "nginx:1.27\nmi-app:latest\n<none>:<none>\n---\nbridge\n---\ndatos\n";
    let doble = Doble::nuevo().con(&cmd_sugerencias(&motor()), &[bien(salida)]);
    let asistente = asistente(&doble, &sin_hub(), &motor()).unwrap();
    assert_eq!(asistente.servidor.redes, ["bridge"]);
    assert_eq!(asistente.nombres_imagen, ["mi-app", "nginx"]);
    assert!(asistente.oficiales.is_empty());
    assert_eq!(asistente.aviso, "No se pudo obtener la lista de imágenes oficiales de Docker (¿hay conexión a internet?).");
}

#[test]
fn los_nombres_de_imagen_no_se_repiten() {
    let locales = ["nginx:1.27".to_owned(), "nginx:1.26".to_owned(), "mi-app:latest".to_owned()];
    let oficiales = ["alpine".to_owned(), "nginx".to_owned()];
    assert_eq!(nombres_imagen(&locales, &oficiales), ["nginx", "mi-app", "alpine"]);
}

#[test]
fn las_versiones_locales_salen_aunque_docker_hub_no_conteste() {
    let imagenes = ["nginx:1.27".to_owned(), "nginx:1.26".to_owned(), "mi-app:2".to_owned()];
    let con_hub = versiones(&sin_hub(), &imagenes, &[], "nginx:latest");
    assert_eq!(con_hub.versiones, ["1.27", "1.26"]);
    assert_eq!(con_hub.aviso, "No se pudo consultar Docker Hub; escriba la versión si la conoce.");

    // Un nombre suelto que no es imagen oficial es una imagen del servidor.
    let local = versiones(&sin_hub(), &imagenes, &["nginx".to_owned()], "mi-app");
    assert_eq!((local.versiones, local.aviso.as_str()), (vec!["2".to_owned()], ""));
    // Y una de otro registro no se le pregunta a Docker Hub.
    assert_eq!(versiones(&sin_hub(), &imagenes, &[], "ghcr.io/org/app").aviso, "");
}

#[test]
fn guardar_no_pisa_un_archivo_que_ya_existe() {
    let ruta = "/srv/p/compose.yaml";
    let doble = Doble::nuevo().con(&cmd_escribir(ruta, false), &[mal("", 3)]);
    assert_eq!(guardar_compose(&doble, &motor(), ruta, "name: p\n", false), Ok(Guardado::YaExiste));

    let doble = Doble::nuevo();
    assert_eq!(guardar_compose(&doble, &motor(), " /srv/p/compose.yaml ", "name: p\n", true), Ok(Guardado::Hecho(ruta.into())));
    let pedido = doble.pedido("LC_ALL=C sh -c");
    assert_eq!(pedido.entrada.as_deref(), Some("name: p\n"));
    assert_eq!(pedido.comando, cmd_escribir(ruta, true));
}

#[test]
fn guardar_sin_permiso_pide_elevar_y_si_falla_lo_dice() {
    let ruta = "/srv/p/compose.yaml";
    let negado = mal("sh: 1: cannot create /srv/p/compose.yaml: Permission denied", 2);
    let doble = Doble::nuevo().sin_root().con(&cmd_escribir(ruta, false), &[negado]);
    assert_eq!(
        guardar_compose(&doble, &motor(), ruta, "x", false).unwrap_err(),
        ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot)
    );
    let doble = Doble::nuevo().con(&cmd_escribir(ruta, false), &[mal("disco lleno", 1)]);
    assert_eq!(mensaje(guardar_compose(&doble, &motor(), ruta, "x", false)), "No se pudo guardar /srv/p/compose.yaml:\n\ndisco lleno");
}

#[test]
fn validar_distingue_que_falte_compose() {
    let ruta = "/srv/p/compose.yaml";
    let validacion = validar_compose(&Doble::nuevo(), &motor(), ruta).unwrap();
    assert!(validacion.valido);
    assert_eq!(validacion.mensaje, "Archivo guardado en /srv/p/compose.yaml y validado por Docker Compose.");

    let doble = Doble::nuevo().con(&cmd_validar(&motor(), ruta), &[mal("docker: 'compose' is not a docker command.", 1)]);
    let validacion = validar_compose(&doble, &motor(), ruta).unwrap();
    assert!(!validacion.valido && validacion.sin_compose);
    assert_eq!(
        validacion.mensaje,
        "Archivo guardado en /srv/p/compose.yaml. No se pudo validar: el servidor no tiene el plugin compose de Docker."
    );

    let doble = Doble::nuevo().con(&cmd_validar(&motor(), ruta), &[mal("services.web.ports must be a list", 15)]);
    let validacion = validar_compose(&doble, &motor(), ruta).unwrap();
    assert!(!validacion.valido && !validacion.sin_compose);
    assert_eq!(
        validacion.mensaje,
        "El archivo se guardó en /srv/p/compose.yaml, pero Docker Compose dice:\n\nservices.web.ports must be a list"
    );
}

// ---- Actualizaciones ----

const ID_WEB: &str = "abc123def4567890abc123def4567890abc123def4567890abc123def4567890";

/// Un contenedor de `docker run`, o de Compose si lleva `etiquetas`.
fn contenedor(etiquetas: &str) -> String {
    format!(
        r#"[{{"Id":"{ID_WEB}","Name":"/web","Image":"sha256:vieja",
            "Config":{{"Image":"nginx:1.27","Labels":{{{etiquetas}}}}},"HostConfig":{{}},"State":{{"Running":true}}}}]"#
    )
}

const ETIQUETAS_COMPOSE: &str = r#""com.docker.compose.project":"tienda","com.docker.compose.service":"web",
    "com.docker.compose.project.config_files":"/srv/tienda/compose.yaml","com.docker.compose.project.working_dir":"/srv/tienda""#;

fn imagen(id: &str, digests: &str) -> String {
    format!(r#"[{{"Id":"sha256:{id}","RepoTags":["nginx:1.27"],"RepoDigests":[{digests}],"RootFS":{{"Layers":["{id}"]}},"Config":{{}}}}]"#)
}

const DE_REGISTRO: &str = r#""nginx@sha256:aaa""#;

fn inspeccion(ids: &[&str]) -> String {
    cmd_inspeccionar(&motor(), &ids.iter().map(|id| id.to_string()).collect::<Vec<_>>())
}

fn imagenes(refs: &[&str]) -> String {
    cmd_inspeccionar_imagenes(&motor(), &refs.iter().map(|r| r.to_string()).collect::<Vec<_>>())
}

/// El servidor con el contenedor «web» creado con `docker run`.
fn con_run(digests: &str) -> Doble {
    con_lista()
        .con(&inspeccion(&[WEB]), &[bien(&contenedor(""))])
        .con(&imagenes(&["nginx:1.27", "sha256:vieja"]), &[bien(&imagen("vieja", digests))])
}

fn peticion() -> Peticion {
    Peticion { id: WEB.into(), ..Peticion::default() }
}

#[test]
fn comprobar_dice_el_estado_de_cada_contenedor() {
    let doble = Doble::nuevo().con(&cmd_listar(&motor()), &[bien("")]);
    assert_eq!(comprobar(&doble, &sin_hub(), &motor()).unwrap().resumen, "No hay contenedores.");

    let doble = con_lista()
        .con(&inspeccion(&[WEB, VIEJO]), &[bien(&contenedor(""))])
        .con(&imagenes(&["nginx:1.27", "sha256:vieja"]), &[bien(&imagen("vieja", ""))]);
    let comprobacion = comprobar(&doble, &sin_hub(), &motor()).unwrap();
    assert_eq!(comprobacion.estados.get(WEB), Some(&Estado::Local));
    assert_eq!(comprobacion.estados.len(), 1);
    assert_eq!(comprobacion.resumen, "Ningún contenedor tiene actualizaciones.");
}

#[test]
fn si_docker_hub_no_contesta_se_pregunta_desde_el_servidor() {
    let registro = format!("{} nginx:1.27\n{{\"digest\":\"sha256:bbb\"}}\n", crate::actualizacion::MARCA);
    let marca = crate::actualizacion::cmd_consultar_registros(&motor(), &["nginx:1.27".to_owned()]);
    let doble = con_lista()
        .con(&inspeccion(&[WEB, VIEJO]), &[bien(&contenedor(""))])
        .con(&imagenes(&["nginx:1.27", "sha256:vieja"]), &[bien(&imagen("vieja", DE_REGISTRO))])
        .con(&marca, &[bien(&registro)]);
    let comprobacion = comprobar(&doble, &sin_hub(), &motor()).unwrap();
    assert_eq!(comprobacion.estados.get(WEB), Some(&Estado::Disponible));
    assert_eq!(comprobacion.resumen, "1 contenedor tiene actualización.");
}

#[test]
fn la_informacion_de_un_contenedor_de_docker_run() {
    let info = info_actualizacion(&con_run(DE_REGISTRO), &sin_hub(), &motor(), WEB).unwrap();
    assert_eq!((info.nombre.as_str(), info.imagen.as_str(), info.etiqueta.as_str()), ("web", "nginx:1.27", "1.27"));
    assert!(!info.compose && !info.construir && info.puede_construir && info.cambiar_version && info.en_marcha);
    assert_eq!(info.descripcion, "Contenedor creado con docker run. nginx:1.27: imagen oficial de Docker Hub.");
    assert_eq!(info.versiones, ["1.27"]);
    assert_eq!(info.estado, Estado::Desconocido);

    let info = info_actualizacion(&con_run(""), &sin_hub(), &motor(), WEB).unwrap();
    assert!(info.construir && !info.cambiar_version);
    assert_eq!(info.motivo_version, "La imagen se construyó en el servidor; se reconstruye con la misma etiqueta.");
    assert_eq!(info.descripcion, "Contenedor creado con docker run. Imagen construida en el servidor.");
}

#[test]
fn un_contenedor_que_ya_no_esta_no_se_actualiza() {
    let doble = con_lista();
    assert_eq!(info_actualizacion(&doble, &sin_hub(), &motor(), "otro").unwrap_err(), ErrorOperacion::NoExiste(YA_NO_EXISTE.into()));
    // Estaba en la lista, pero al inspeccionarlo ya no.
    assert_eq!(info_actualizacion(&doble, &sin_hub(), &motor(), WEB).unwrap_err(), ErrorOperacion::NoExiste(YA_NO_EXISTE.into()));
}

#[test]
fn la_version_y_el_dockerfile_se_validan_antes_de_lanzar() {
    let preparar_con = |cambio: &dyn Fn(&mut Peticion), digests: &str| {
        let mut p = peticion();
        cambio(&mut p);
        preparar(&con_run(digests), &sin_hub(), &motor(), p).map(|_| ())
    };
    assert_eq!(
        mensaje(preparar_con(&|p| p.version = "1.28; rm -rf /".into(), DE_REGISTRO)),
        "«1.28; rm -rf /» no es una versión válida: use letras, números, puntos, guiones y guiones bajos."
    );
    assert_eq!(
        mensaje(preparar_con(&|p| p.version = "2".into(), "")),
        "La imagen se construyó en el servidor; se reconstruye con la misma etiqueta."
    );
    assert_eq!(mensaje(preparar_con(&|_| {}, "")), "Elija el Dockerfile con el que se construye la imagen.");
    assert_eq!(
        mensaje(preparar_con(&|p| (p.construir, p.version) = (Some(true), "2".into()), DE_REGISTRO)),
        "La versión de este contenedor no se puede cambiar."
    );

    let doble = con_run(DE_REGISTRO).sin_root();
    let mut con_root = peticion();
    con_root.root = true;
    assert_eq!(
        preparar(&doble, &sin_hub(), &motor(), con_root).map(|_| ()).unwrap_err(),
        ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot)
    );
}

const RECREAR: &str = "sh -c 'restaurar() {";

fn correr(doble: &Doble, peticion: Peticion) -> (Actualizado, Vec<String>) {
    let trabajo = preparar(doble, &sin_hub(), &motor(), peticion).unwrap();
    let mut lineas = Vec::new();
    let actualizado = trabajo.correr(doble, &mut |linea| lineas.push(linea.to_owned())).unwrap();
    (actualizado, lineas)
}

#[test]
fn actualizar_un_docker_run_descarga_y_recrea() {
    let doble = con_run(DE_REGISTRO)
        .con(&cmd_descargar(&motor(), "nginx:1.27"), &[bien("Downloaded newer image\n")])
        .con(&imagenes(&["nginx:1.27"]), &[bien(&imagen("nueva", DE_REGISTRO))])
        .con(&imagenes(&["sha256:vieja"]), &[bien(&imagen("vieja", "").replace("\"nginx:1.27\"", ""))])
        .con(RECREAR, &[bien("Contenedor anterior eliminado.\n")]);
    let trabajo = preparar(&doble, &sin_hub(), &motor(), peticion()).unwrap();
    assert_eq!(trabajo.titulo(), "Actualizar el contenedor web");
    let (actualizado, lineas) = correr(&doble, peticion());
    assert!(actualizado.ok && actualizado.actualizado);
    assert_eq!(actualizado.estado, "«web» actualizado a nginx:1.27.");
    let anterior = actualizado.imagen_anterior.unwrap();
    assert_eq!((anterior.id.as_str(), anterior.texto.as_str()), ("sha256:vieja", "vieja"));
    assert_eq!(lineas, ["Descargando nginx:1.27...", "Downloaded newer image", "Contenedor anterior eliminado."]);
    let recrear = doble.pedido(RECREAR);
    assert!(recrear.comando.contains("create --name web"), "{}", recrear.comando);
    assert_eq!((recrear.tiempo, doble.pedido("/usr/bin/docker pull").tiempo), (300, 1800));
}

#[test]
fn si_la_imagen_no_cambio_no_se_toca_el_contenedor() {
    let doble = con_run(DE_REGISTRO).con(&imagenes(&["nginx:1.27"]), &[bien(&imagen("vieja", DE_REGISTRO))]);
    let (actualizado, _) = correr(&doble, peticion());
    assert!(actualizado.ok && !actualizado.actualizado);
    assert_eq!(actualizado.estado, "«web» ya estaba al día: la imagen no cambió.");
    assert!(doble.pedidos.borrow().iter().all(|p| !p.comando.starts_with(RECREAR)));

    // Pero si se pide, se recrea igual.
    let mut forzada = peticion();
    forzada.forzar = true;
    let (actualizado, _) = correr(&doble, forzada);
    assert!(actualizado.actualizado && actualizado.imagen_anterior.is_none());
}

#[test]
fn si_el_contenedor_nuevo_no_arranca_se_dice_como_quedo() {
    let con_estado = |estado: i32| {
        let salida = nucleo::ResultadoComando::nuevo("Restaurando el contenedor anterior...\n", "no arrancó\n", estado);
        let doble = con_run(DE_REGISTRO).con(&imagenes(&["nginx:1.27"]), &[bien(&imagen("nueva", DE_REGISTRO))]).con(RECREAR, &[salida]);
        correr(&doble, peticion())
    };
    let (actualizado, lineas) = con_estado(11);
    assert!(!actualizado.ok && !actualizado.falta_permiso);
    assert_eq!(
        actualizado.estado,
        "No se pudo poner en marcha «web» con la imagen nueva; el contenedor anterior quedó como estaba."
    );
    assert_eq!(lineas.last().map(String::as_str), Some("no arrancó"));
    assert_eq!(
        con_estado(12).0.estado,
        "Falló la actualización de «web» y no se pudo restaurar el contenedor anterior. Revise la lista: conserva sus \
         datos con otro nombre."
    );
    assert_eq!(con_estado(10).0.estado, "No se pudo detener «web»; no se cambió nada.");
    assert_eq!(con_estado(1).0.estado, "No se pudo actualizar «web».");
}

#[test]
fn si_no_se_puede_descargar_no_se_toca_y_se_ofrece_root() {
    let doble = con_run(DE_REGISTRO).sin_root().con(&cmd_descargar(&motor(), "nginx:1.28"), &[mal("permission denied", 1)]);
    let mut otra = peticion();
    otra.version = "1.28".into();
    let (actualizado, lineas) = correr(&doble, otra);
    assert!(!actualizado.ok && actualizado.falta_permiso);
    assert_eq!(actualizado.estado, "No se pudo descargar nginx:1.28. El contenedor «web» no se tocó.");
    assert_eq!(lineas, ["Descargando nginx:1.28...", "permission denied"]);
}

#[test]
fn reconstruir_desde_un_dockerfile() {
    let doble = con_run("").con(&imagenes(&["nginx:1.27"]), &[bien(&imagen("nueva", ""))]).con(RECREAR, &[bien("")]);
    let mut p = peticion();
    p.dockerfile = "/srv/mi app/Dockerfile".into();
    let (actualizado, lineas) = correr(&doble, p);
    assert!(actualizado.actualizado);
    assert_eq!(lineas[0], "Construyendo nginx:1.27 con /srv/mi app/Dockerfile...");
    assert_eq!(
        doble.pedido("/usr/bin/docker build").comando,
        "/usr/bin/docker build --pull -t nginx:1.27 -f '/srv/mi app/Dockerfile' -- '/srv/mi app'"
    );
}

// ---- Actualizar un servicio de Compose ----

const ARCHIVO: &str = "/srv/tienda/compose.yaml";
const YAML: &str = "services:\n  web:\n    image: nginx:1.27\n";

fn config(imagen: &str) -> String {
    format!(r#"{{"services":{{"web":{{"image":"{imagen}"}}}}}}"#)
}

fn con_compose() -> (Doble, crate::actualizacion::Origen) {
    let datos = contenedor(ETIQUETAS_COMPOSE);
    let o = origen(&serde_json::from_str::<serde_json::Value>(&datos).unwrap()[0]);
    let doble = con_lista()
        .con(&inspeccion(&[WEB]), &[bien(&datos)])
        .con(&imagenes(&["nginx:1.27", "sha256:vieja"]), &[bien(&imagen("vieja", DE_REGISTRO))])
        .con(&imagenes(&["nginx:1.28"]), &[bien(&imagen("nueva", DE_REGISTRO))])
        .con(&cmd_leer(ARCHIVO), &[bien(YAML)]);
    (doble, o)
}

#[test]
fn la_informacion_de_un_servicio_de_compose() {
    let (doble, o) = con_compose();
    let doble = doble.con(&cmd_compose_config(&motor(), &o), &[bien(&config("nginx:1.27"))]);
    let info = info_actualizacion(&doble, &sin_hub(), &motor(), WEB).unwrap();
    assert!(info.compose && !info.puede_construir && info.cambiar_version);
    assert_eq!(info.archivo, ARCHIVO);
    assert_eq!(
        info.descripcion,
        "Servicio «web» del proyecto Compose «tienda» (/srv/tienda/compose.yaml). nginx:1.27: imagen oficial de Docker Hub."
    );

    let (doble, o) = con_compose();
    let doble = doble.con(&cmd_compose_config(&motor(), &o), &[bien(r#"{"services":{"web":{"build":{"context":"."}}}}"#)]);
    let info = info_actualizacion(&doble, &sin_hub(), &motor(), WEB).unwrap();
    assert!(info.construir && !info.cambiar_version);
    assert_eq!(info.motivo_version, "La imagen se construye con build:, así que la versión la decide su Dockerfile.");

    let (doble, o) = con_compose();
    let doble = doble.con(&cmd_compose_config(&motor(), &o), &[bien(r#"{"services":{}}"#)]);
    assert_eq!(mensaje(info_actualizacion(&doble, &sin_hub(), &motor(), WEB)), "El servicio «web» ya no está en el proyecto «tienda».");

    let (doble, o) = con_compose();
    let doble = doble.con(&cmd_compose_config(&motor(), &o), &[mal("yaml: line 3", 1)]);
    assert_eq!(
        mensaje(info_actualizacion(&doble, &sin_hub(), &motor(), WEB)),
        "Docker Compose no pudo leer el proyecto «tienda»:\n\nyaml: line 3"
    );
}

fn otra_version() -> Peticion {
    Peticion { version: "1.28".into(), ..peticion() }
}

#[test]
fn cambiar_la_version_de_un_servicio_edita_el_archivo() {
    let (doble, o) = con_compose();
    let doble = doble
        .con(&cmd_compose_config(&motor(), &o), &[bien(&config("nginx:1.27")), bien(&config("nginx:1.28"))])
        .con(&imagenes(&["sha256:vieja"]), &[bien(&imagen("vieja", ""))]);
    let (actualizado, lineas) = correr(&doble, otra_version());
    assert!(actualizado.actualizado, "{}", actualizado.estado);
    assert_eq!(actualizado.estado, "«web» actualizado a nginx:1.28.");
    assert_eq!(
        lineas,
        [
            "Cambiando la imagen de «web» a nginx:1.28 en /srv/tienda/compose.yaml (copia en /srv/tienda/compose.yaml.bak)...",
            "Descargando nginx:1.28...",
            "Recreando el servicio «web»..."
        ]
    );
    let escrito = doble.pedido(&cmd_reemplazar(ARCHIVO));
    assert_eq!(escrito.entrada.as_deref(), Some("services:\n  web:\n    image: nginx:1.28\n"));
    assert_eq!(doble.pedido(&cmd_compose_pull(&motor(), &o)).tiempo, 1800);
    assert!(doble.pedidos.borrow().iter().any(|p| p.comando == cmd_compose_up(&motor(), &o, false)));
}

#[test]
fn si_compose_no_acepta_el_cambio_se_restaura_el_archivo() {
    let (doble, o) = con_compose();
    let doble = doble.con(&cmd_compose_config(&motor(), &o), &[bien(&config("nginx:1.27")), mal("no entiendo", 1)]);
    let (actualizado, lineas) = correr(&doble, otra_version());
    assert!(!actualizado.ok);
    assert_eq!(actualizado.estado, "Docker Compose no aceptó el cambio en /srv/tienda/compose.yaml; se dejó como estaba.");
    assert!(lineas.contains(&"Restaurando /srv/tienda/compose.yaml desde /srv/tienda/compose.yaml.bak...".to_owned()));
    assert_eq!(doble.pedido(&cmd_restaurar(ARCHIVO)).comando, cmd_restaurar(ARCHIVO));
    assert!(doble.pedidos.borrow().iter().all(|p| p.comando != cmd_compose_pull(&motor(), &o)));
}

#[test]
fn si_algo_se_corta_con_el_archivo_ya_cambiado_se_restaura() {
    let (doble, o) = con_compose();
    let doble = doble
        .con(&cmd_compose_config(&motor(), &o), &[bien(&config("nginx:1.27")), bien(&config("nginx:1.28"))])
        .con_error(&cmd_compose_pull(&motor(), &o), "se agotó el tiempo");
    let trabajo = preparar(&doble, &sin_hub(), &motor(), otra_version()).unwrap();
    let mut lineas = Vec::new();
    let error = trabajo.correr(&doble, &mut |linea| lineas.push(linea.to_owned())).unwrap_err();
    assert!(error.to_string().contains("se agotó el tiempo"), "{error}");
    assert!(lineas.contains(&"Restaurando /srv/tienda/compose.yaml desde /srv/tienda/compose.yaml.bak...".to_owned()));
    assert!(doble.pedidos.borrow().iter().any(|p| p.comando == cmd_restaurar(ARCHIVO)));
}

#[test]
fn si_tampoco_se_puede_restaurar_se_dice_donde_quedo_la_copia() {
    let (doble, o) = con_compose();
    let doble = doble
        .con(&cmd_compose_config(&motor(), &o), &[bien(&config("nginx:1.27")), bien(&config("nginx:1.28"))])
        .con_error(&cmd_compose_pull(&motor(), &o), "se agotó el tiempo")
        .con_error(&cmd_restaurar(ARCHIVO), "tampoco");
    let trabajo = preparar(&doble, &sin_hub(), &motor(), otra_version()).unwrap();
    let mut lineas = Vec::new();
    trabajo.correr(&doble, &mut |linea| lineas.push(linea.to_owned())).unwrap_err();
    assert_eq!(
        lineas.last().unwrap(),
        "/srv/tienda/compose.yaml quedó con nginx:1.28; el contenido anterior está en /srv/tienda/compose.yaml.bak."
    );
}

#[test]
fn que_no_se_pueda_mirar_la_imagen_anterior_no_estropea_una_actualizacion_hecha() {
    let (doble, o) = con_compose();
    let doble = doble
        .con(&cmd_compose_config(&motor(), &o), &[bien(&config("nginx:1.27")), bien(&config("nginx:1.28"))])
        .con_error(&imagenes(&["sha256:vieja"]), "no contesta");
    let (actualizado, _) = correr(&doble, otra_version());
    assert!(actualizado.ok && actualizado.actualizado);
    assert_eq!(actualizado.imagen_anterior, None);
    assert!(doble.pedidos.borrow().iter().all(|p| p.comando != cmd_restaurar(ARCHIVO)));
}

#[test]
fn si_el_servicio_no_arranca_con_la_version_nueva_se_vuelve_a_la_anterior() {
    let (doble, o) = con_compose();
    let doble = doble
        .con(&cmd_compose_config(&motor(), &o), &[bien(&config("nginx:1.27")), bien(&config("nginx:1.28"))])
        .con(&cmd_compose_up(&motor(), &o, false), &[mal("no arranca", 1), bien("")]);
    let (actualizado, lineas) = correr(&doble, otra_version());
    assert!(!actualizado.ok);
    assert_eq!(actualizado.estado, "No se pudo recrear «web» con nginx:1.28; se volvió a la versión anterior.");
    assert!(lineas.contains(&"Volviendo a la versión anterior...".to_owned()));
    let pedidos = doble.pedidos.borrow();
    let subidas = pedidos.iter().filter(|p| p.comando == cmd_compose_up(&motor(), &o, false)).count();
    assert_eq!(subidas, 2);
    assert!(pedidos.iter().any(|p| p.comando == cmd_restaurar(ARCHIVO)));
}

#[test]
fn eliminar_la_imagen_anterior() {
    assert_eq!(eliminar_imagen(&Doble::nuevo(), &motor(), "sha256:vieja").unwrap(), "Imagen anterior eliminada.");
    let doble = Doble::nuevo().con(&cmd_eliminar_imagen(&motor(), "sha256:vieja"), &[mal("image is being used", 1)]);
    assert_eq!(
        mensaje(eliminar_imagen(&doble, &motor(), "sha256:vieja")),
        "No se pudo eliminar la imagen anterior:\n\nimage is being used"
    );
}

#[test]
fn los_nombres_hostiles_van_citados() {
    let id = "x; rm -rf /";
    let lista = format!("mal\timg\tUp 1 hour\t\t{id}\n");
    let doble = Doble::nuevo().con(&cmd_listar(&motor()), &[bien(&lista)]);
    operar(&doble, &motor(), Operacion::Detener, id).unwrap();
    assert_eq!(doble.pedido("/usr/bin/docker stop").comando, "/usr/bin/docker stop 'x; rm -rf /'");
}
