use super::*;

fn docker() -> Motor {
    Motor { clave: "docker".into(), etiqueta: "Docker".into(), binario: "/usr/bin/docker".into(), version: "Docker version 27.0".into() }
}

fn fila(estado: &str) -> Fila {
    Fila { nombre: "web".into(), imagen: "nginx:1.27".into(), estado: estado.into(), puertos: String::new(), id: "abc123".into() }
}

#[test]
fn detecta_los_motores_instalados() {
    let motores = leer_motores("docker|/usr/bin/docker|Docker version 27.0\npodman|/usr/bin/podman|\notro|/x|y\nbasura\n");
    assert_eq!(motores.len(), 2);
    assert_eq!(motores[0], docker());
    assert_eq!(motores[0].descripcion(), "Docker version 27.0");
    assert_eq!(motores[1].descripcion(), "Podman");
    assert!(motores[0].gestionable());
    assert!(!motores[1].gestionable());
}

#[test]
fn el_comando_de_deteccion_es_un_solo_sh() {
    assert!(COMANDO_DETECCION.starts_with("sh -c '"));
    assert!(COMANDO_DETECCION.contains("for m in docker podman; do"));
}

#[test]
fn lista_con_el_formato_de_columnas() {
    assert_eq!(cmd_listar(&docker()), "/usr/bin/docker ps -a --format '{{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}\t{{.ID}}'");
}

#[test]
fn lee_la_lista_y_completa_lo_que_falta() {
    let filas = leer_lista("web\tnginx\tUp 2 hours\t80/tcp\tabc\n\nbd\tpostgres\tExited (0)\n");
    assert_eq!(filas.len(), 2);
    assert_eq!(filas[0].puertos, "80/tcp");
    assert_eq!(filas[0].id, "abc");
    assert!(filas[0].en_marcha());
    assert_eq!(filas[1].id, "");
    assert!(!filas[1].en_marcha());
}

#[test]
fn resume_cuantos_hay() {
    assert_eq!(resumen(0), "No hay contenedores.");
    assert_eq!(resumen(1), "1 contenedor.");
    assert_eq!(resumen(4), "4 contenedores.");
}

#[test]
fn los_comandos_citan_el_identificador() {
    let hostil = "a'b; $(id)";
    assert_eq!(Operacion::Detener.comando(&docker(), "abc"), "/usr/bin/docker stop abc");
    assert_eq!(Operacion::Reiniciar.comando(&docker(), "abc"), "/usr/bin/docker restart abc");
    assert_eq!(Operacion::Eliminar.comando(&docker(), hostil), "/usr/bin/docker rm 'a'\"'\"'b; $(id)'");
    assert_eq!(cmd_probar_shell(&docker(), hostil), "/usr/bin/docker exec 'a'\"'\"'b; $(id)' sh -c 'id -un 2>/dev/null || id -u'");
}

#[test]
fn cada_operacion_tiene_su_condicion_y_sus_textos() {
    let arriba = fila("Up 3 minutes");
    let parado = fila("Exited (0) 2 hours ago");
    assert!(Operacion::Detener.permitida(&arriba));
    assert!(!Operacion::Detener.permitida(&parado));
    assert!(Operacion::Eliminar.permitida(&parado));
    assert!(!Operacion::Eliminar.permitida(&arriba));
    assert!(Operacion::Reiniciar.permitida(&arriba) && Operacion::Reiniciar.permitida(&parado));

    assert_eq!(Operacion::Detener.pregunta(&arriba), "¿Detener el contenedor «web» (nginx:1.27)?");
    assert_eq!(Operacion::Reiniciar.pregunta(&arriba), "¿Reiniciar el contenedor «web» (nginx:1.27)?");
    assert_eq!(Operacion::Reiniciar.pregunta(&parado), "El contenedor «web» (nginx:1.27) está detenido. ¿Ponerlo en marcha?");
    assert_eq!(
        Operacion::Eliminar.pregunta(&parado),
        "¿Eliminar el contenedor «web» (nginx:1.27)?\n\nEsta acción no se puede deshacer."
    );
    assert_eq!(Operacion::Eliminar.titulo(), "Eliminar contenedor");
    assert_eq!(Operacion::Detener.en_curso("web"), "Deteniendo el contenedor «web»…");
    assert_eq!(Operacion::Reiniciar.hecho("web"), "Contenedor «web» reiniciado.");
    assert_eq!(
        Operacion::Eliminar.no_permitida(&arriba),
        "No se puede eliminar el contenedor «web» en su estado actual (Up 3 minutes)."
    );
}

#[test]
fn pide_y_lee_las_sugerencias() {
    assert_eq!(
        cmd_sugerencias(&docker()),
        "/usr/bin/docker image ls --format '{{.Repository}}:{{.Tag}}'; echo ---; \
         /usr/bin/docker network ls --format '{{.Name}}'; echo ---; /usr/bin/docker volume ls --format '{{.Name}}'"
    );
    let s = leer_sugerencias("nginx:1.27\n<none>:<none>\nalpine:3\nnginx:1.27\n---\nbridge\nhost\n---\ndatos\n");
    assert_eq!(s.imagenes, ["alpine:3", "nginx:1.27"]);
    assert_eq!(s.redes, ["bridge", "host"]);
    assert_eq!(s.volumenes, ["datos"]);
    assert_eq!(leer_sugerencias("").imagenes, Vec::<String>::new());
}

#[test]
fn los_avisos_del_asistente() {
    assert_eq!(aviso_asistente(true, true), "");
    assert_eq!(
        aviso_asistente(false, false),
        "No se pudo consultar lo que hay en el servidor; el asistente no mostrará sus imágenes, redes ni volúmenes. \
         No se pudo obtener la lista de imágenes oficiales de Docker (¿hay conexión a internet?)."
    );
}

#[test]
fn ofrece_una_carpeta_con_el_nombre_del_proyecto() {
    assert_eq!(ruta_en_carpeta_propia("/srv/compose.yaml", "tienda"), Some("/srv/tienda/compose.yaml".into()));
    assert_eq!(ruta_en_carpeta_propia("/srv/tienda/compose.yaml", "tienda"), None);
    assert_eq!(ruta_en_carpeta_propia("/compose.yaml", "tienda"), Some("/tienda/compose.yaml".into()));
}

#[test]
fn escribe_sin_pisar_salvo_que_se_pida() {
    assert_eq!(
        cmd_escribir("/srv/mi app/compose.yaml", false),
        "LC_ALL=C sh -c '[ -e '\"'\"'/srv/mi app/compose.yaml'\"'\"' ] && exit 3; mkdir -p -- '\"'\"'/srv/mi app'\"'\"' && cat > '\"'\"'/srv/mi app/compose.yaml'\"'\"''"
    );
    assert_eq!(cmd_escribir("c.yaml", true), "LC_ALL=C sh -c 'mkdir -p -- . && cat > c.yaml'");
    assert_eq!(cmd_escribir("/srv/c.yaml", true), "LC_ALL=C sh -c 'mkdir -p -- /srv && cat > /srv/c.yaml'");
}

#[test]
fn valida_y_arranca_con_compose() {
    assert_eq!(cmd_validar(&docker(), "/srv/c.yaml"), "/usr/bin/docker compose -f /srv/c.yaml config --quiet");
    assert_eq!(cmd_arrancar(&docker(), "/srv/mi app/c.yaml"), "/usr/bin/docker compose -f '/srv/mi app/c.yaml' up -d");
}

#[test]
fn reconoce_los_errores() {
    let r = |err: &str, estado| ResultadoComando::nuevo("", err, estado);
    assert!(sin_shell(&r("", 127)));
    assert!(sin_shell(&r("OCI runtime exec failed: exec: \"sh\": executable file not found in $PATH", 1)));
    assert!(!sin_shell(&r("otro", 1)));
    assert!(sin_permiso(&r("permission denied while trying to connect to the Docker daemon socket", 1)));
    assert!(!sin_permiso(&r("open /srv/c.yaml: permission denied", 1)));
    assert!(sin_permiso_compose(&r("open /srv/c.yaml: Permission denied", 1)));
    assert!(falta_compose(&r("docker: 'compose' is not a docker command.", 1)));
    assert!(falta_compose(&r("unknown shorthand flag: 'f' in -f", 125)));
    assert!(sin_permiso_archivo(&r("sh: 1: cannot create /x: Permission denied", 2)));
    assert!(!sin_permiso_archivo(&r("Permission denied", 3)));
    assert_eq!(error_motor("No se pudo leer", &r(" el servicio no corre \n", 1)), "No se pudo leer:\n\nel servicio no corre");
    assert_eq!(error_motor("No se pudo leer", &r("", 1)), "No se pudo leer:\n\nEl comando terminó con un error.");
    for detenido in [
        "Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?",
        "failed to connect to the docker API at unix:///var/run/docker.sock; check if the daemon is running",
    ] {
        assert_eq!(error_motor("No se pudo leer", &r(detenido, 1)), format!("No se pudo leer.\n\n{MOTOR_SIN_RESPUESTA}"));
    }
}

#[test]
fn parte_la_imagen_en_nombre_y_etiqueta() {
    assert_eq!(partir_imagen(" nginx:1.27 "), ("nginx".into(), "1.27".into()));
    assert_eq!(partir_imagen("nginx"), ("nginx".into(), String::new()));
    assert_eq!(partir_imagen("registro:5000/app"), ("registro:5000/app".into(), String::new()));
    assert_eq!(partir_imagen("registro:5000/app:2"), ("registro:5000/app".into(), "2".into()));
    assert_eq!(partir_imagen("nginx@sha256:abc"), ("nginx@sha256:abc".into(), String::new()));
}

#[test]
fn los_mensajes_de_entrar_y_salir() {
    let c = contenedor_para_entrar(&fila("Up 1 hour"), &docker(), true, Some("clave"), " root\n");
    assert_eq!(c.usuario, "root");
    assert_eq!(c.docker, "/usr/bin/docker");
    assert_eq!(c.clave.as_deref(), Some("clave"));
    assert_eq!(contenedor_para_entrar(&fila("Up"), &docker(), false, Some("clave"), "").clave, None);
    assert_eq!(
        mensaje_dentro(&c),
        "Dentro del contenedor «web» (nginx:1.27) como root. Las acciones se ejecutan dentro del contenedor. Para volver al servidor, «Salir del contenedor» en el menú Conexión, o Ctrl+Mayús+K."
    );
    let anonimo = contenedor_para_entrar(&fila("Up"), &docker(), false, None, "");
    assert_eq!(mensaje_dentro(&anonimo), "Dentro del contenedor «web» (nginx:1.27). Las acciones se ejecutan dentro del contenedor. Para volver al servidor, «Salir del contenedor» en el menú Conexión, o Ctrl+Mayús+K.");
    assert_eq!(
        mensaje_fuera(&c),
        "Se salió del contenedor «web» (nginx:1.27). Las acciones vuelven a ejecutarse en el servidor."
    );
    assert_eq!(
        mensaje_sin_shell("web"),
        "El contenedor «web» no tiene un intérprete de comandos (sh), así que no se puede trabajar dentro de él. \
         Pasa con las imágenes mínimas, como las distroless."
    );
}
