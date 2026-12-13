use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// Un servidor HTTP mínimo: contesta según la ruta y cuenta las peticiones.
struct Falso {
    base: String,
    peticiones: Arc<AtomicUsize>,
    vistas: Arc<Mutex<Vec<String>>>,
}

fn servidor(rutas: &'static [(&'static str, u16, &'static str)]) -> Falso {
    let escucha = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", escucha.local_addr().unwrap());
    let peticiones = Arc::new(AtomicUsize::new(0));
    let vistas = Arc::new(Mutex::new(Vec::new()));
    let (cuenta, lista) = (peticiones.clone(), vistas.clone());
    std::thread::spawn(move || {
        for conexion in escucha.incoming() {
            let Ok(mut conexion) = conexion else { break };
            let mut lector = BufReader::new(conexion.try_clone().unwrap());
            let mut primera = String::new();
            lector.read_line(&mut primera).unwrap();
            let mut cabeceras = String::new();
            loop {
                let mut linea = String::new();
                lector.read_line(&mut linea).unwrap();
                if linea.trim().is_empty() {
                    break;
                }
                cabeceras += &linea.to_lowercase();
            }
            let ruta = primera.split(' ').nth(1).unwrap_or_default().to_string();
            cuenta.fetch_add(1, Ordering::SeqCst);
            lista.lock().unwrap().push(format!("{ruta} {}", cabeceras.contains("user-agent: cliente-ssh")));
            let (estado, cuerpo) =
                rutas.iter().find(|(esperada, _, _)| *esperada == ruta).map_or((404, "{}"), |(_, estado, cuerpo)| (*estado, *cuerpo));
            let _ = write!(
                conexion,
                "HTTP/1.1 {estado} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
                cuerpo.len()
            );
        }
    });
    Falso { base, peticiones, vistas }
}

impl Falso {
    fn hub(&self) -> Hub {
        Hub::con_bases(&format!("{}/oficiales", self.base), &self.base)
    }

    fn cuantas(&self) -> usize {
        self.peticiones.load(Ordering::SeqCst)
    }
}

#[test]
fn sabe_que_repositorio_de_docker_hub_es_cada_imagen() {
    assert_eq!(repositorio_hub("nginx").as_deref(), Some("library/nginx"));
    assert_eq!(repositorio_hub("usuario/app").as_deref(), Some("usuario/app"));
    assert_eq!(repositorio_hub("docker.io/usuario/app").as_deref(), Some("usuario/app"));
    assert_eq!(repositorio_hub("index.docker.io/nginx").as_deref(), Some("library/nginx"));
    assert_eq!(repositorio_hub("ghcr.io/org/app"), None);
    assert_eq!(repositorio_hub("registro:5000/app"), None);
    assert_eq!(repositorio_hub("localhost/app"), None);
    assert_eq!(repositorio_hub("a/b/c"), None);
}

#[test]
fn lista_las_imagenes_oficiales_una_sola_vez() {
    let falso = servidor(&[(
        "/oficiales",
        200,
        r#"[{"name":"nginx","type":"file"},{"name":".github","type":"file"},{"name":"carpeta","type":"dir"},{"name":"alpine","type":"file"}]"#,
    )]);
    let hub = falso.hub();
    assert_eq!(hub.imagenes_oficiales().unwrap(), ["alpine", "nginx"]);
    assert_eq!(hub.imagenes_oficiales().unwrap(), ["alpine", "nginx"]);
    assert_eq!(falso.cuantas(), 1);
    assert_eq!(*falso.vistas.lock().unwrap(), ["/oficiales true"]);
}

#[test]
fn las_etiquetas_salen_sin_ruido_y_con_latest_primero() {
    let falso = servidor(&[(
        "/v2/repositories/library/nginx/tags?page_size=100",
        200,
        r#"{"results":[{"name":"1.27"},{"name":"sha256-abc.sig"},{"name":"latest"},{"name":"1.27.att"},{"name":"x.sbom"},{"name":"1-metadata"},{"name":"alpine"}]}"#,
    )]);
    let hub = falso.hub();
    assert_eq!(hub.etiquetas("nginx").unwrap(), ["latest", "1.27", "alpine"]);
    assert_eq!(hub.etiquetas("docker.io/library/nginx").unwrap(), ["latest", "1.27", "alpine"]);
    assert_eq!(falso.cuantas(), 1);
    assert_eq!(hub.etiquetas("ghcr.io/org/app").unwrap(), Vec::<String>::new());
    assert_eq!(falso.cuantas(), 1);
}

#[test]
fn los_digests_incluyen_el_del_indice_y_los_de_cada_arquitectura() {
    let falso = servidor(&[(
        "/v2/repositories/usuario/app/tags/1.0%2Brc",
        200,
        r#"{"digest":"sha256:indice","images":[{"digest":"sha256:amd"},{"digest":null},{"digest":"sha256:arm"}]}"#,
    )]);
    let hub = falso.hub();
    let esperados: BTreeSet<String> = ["sha256:amd", "sha256:arm", "sha256:indice"].iter().map(|d| d.to_string()).collect();
    assert_eq!(hub.digests("usuario/app", "1.0+rc").unwrap(), esperados);
    assert_eq!(hub.digests("usuario/app", "1.0+rc").unwrap(), esperados);
    assert_eq!(falso.cuantas(), 1);
    assert_eq!(hub.digests("ghcr.io/a/b", "1"), Err(ErrorHub::OtroRegistro("ghcr.io/a/b".into())));
}

#[test]
fn distingue_lo_que_no_existe_de_lo_que_fallo() {
    let falso = servidor(&[("/oficiales", 200, "esto no es json"), ("/v2/repositories/library/roto/tags?page_size=100", 500, "{}")]);
    let hub = falso.hub();
    assert_eq!(hub.digests("nginx", "nada"), Err(ErrorHub::NoExiste));
    assert!(matches!(hub.imagenes_oficiales(), Err(ErrorHub::Fallo(_))));
    assert!(matches!(hub.etiquetas("roto"), Err(ErrorHub::Fallo(_))));
    // Un fallo no se guarda: la próxima vez se vuelve a preguntar.
    assert!(hub.imagenes_oficiales().is_err());
    assert_eq!(falso.cuantas(), 4);
}

#[test]
fn sin_servidor_falla_sin_colgarse() {
    let escucha = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", escucha.local_addr().unwrap());
    drop(escucha);
    let hub = Hub::con_bases(&format!("{base}/oficiales"), &base);
    assert!(matches!(hub.imagenes_oficiales(), Err(ErrorHub::Fallo(_))));
}

/// Consulta de verdad a internet: `cargo test -p remoto docker_hub -- --ignored`.
/// Un Docker Hub que acepta la conexión y no contesta.
#[test]
fn si_no_contesta_se_recuerda_un_rato_y_no_se_vuelve_a_esperar() {
    let escucha = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", escucha.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut abiertas = Vec::new();
        for conexion in escucha.incoming().flatten() {
            abiertas.push(conexion);
        }
    });
    let hub = Hub::con_tiempo(&format!("{base}/oficiales"), &base, Duration::from_secs(1));
    let inicio = Instant::now();
    assert!(matches!(hub.etiquetas("nginx"), Err(ErrorHub::Fallo(_))));
    assert!(inicio.elapsed() >= Duration::from_millis(900), "la primera espera el plazo");
    let inicio = Instant::now();
    for imagen in ["redis", "postgres", "nginx"] {
        assert_eq!(hub.digests(imagen, "latest"), Err(ErrorHub::Fallo(SIN_RESPUESTA.to_owned())));
    }
    assert!(inicio.elapsed() < Duration::from_millis(500), "las siguientes no vuelven a esperar");
}

#[test]
fn una_respuesta_de_error_no_cuenta_como_caido() {
    let falso = servidor(&[("/v2/repositories/library/nginx/tags?page_size=100", 500, "{}"), ("/v2/repositories/library/redis/tags/latest", 200, r#"{"digest":"sha256:a"}"#)]);
    let hub = falso.hub();
    assert!(matches!(hub.etiquetas("nginx"), Err(ErrorHub::Fallo(_))));
    assert!(hub.digests("redis", "latest").is_ok(), "el servicio contesta: se le sigue preguntando");
}

#[test]
#[ignore]
fn consulta_las_direcciones_reales() {
    let oficiales = Hub::global().imagenes_oficiales().unwrap();
    assert!(oficiales.iter().any(|nombre| nombre == "nginx"), "{oficiales:?}");
}
