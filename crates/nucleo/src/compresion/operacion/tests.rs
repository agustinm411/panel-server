use super::*;
use crate::compresion::compresores::Compresor;
use crate::compresion::ejemplos::*;
use crate::compresion::entorno::GIB;

fn r(rutas: &[&str]) -> Vec<String> {
    rutas.iter().map(|r| (*r).to_owned()).collect()
}

fn comprimir(formato: Formato, destino: &str) -> Datos {
    Datos {
        comprimiendo: true,
        formato,
        elementos: r(&["/home/ana/docs"]),
        destino: destino.to_owned(),
        valores: v(&[]),
        cifrar: false,
    }
}

fn extraer(formato: Formato, archivo: &str) -> Datos {
    Datos { comprimiendo: false, elementos: r(&[archivo]), destino: "/d".to_owned(), ..comprimir(formato, "") }
}

const TGZ: Formato = Formato::Tar(Compresor::Gzip);

#[test]
fn el_comando_segun_la_operacion() {
    let e = e_min();
    assert_eq!(
        comando(&e, &comprimir(TGZ, "/tmp/x.tar.gz")),
        "cd -- /home/ana || exit 2; tar --create --verbose --checkpoint=500 '--checkpoint-action=echo=avance %{r}T' \
         --use-compress-program 'gzip -6' --file /tmp/x.tar.gz -- docs"
    );
    assert_eq!(
        comando(&e, &extraer(TGZ, "/a.tgz")),
        "mkdir -p -- /d || exit 2; cd -- /d || exit 2; tar --extract --verbose --use-compress-program gzip --file /a.tgz"
    );
    // Mientras falte algo no hay comando.
    assert_eq!(comando(&e, &comprimir(TGZ, "")), "");
    assert_eq!(comando(&e, &Datos { elementos: Vec::new(), ..comprimir(TGZ, "/x.tgz") }), "");
    assert_eq!(comando(&e, &comprimir(Formato::Flujo(Compresor::Gzip), "/x.gz")), "");
}

#[test]
fn a_un_destino_sin_extension_se_le_pone_la_que_le_va_a_agregar_la_herramienta() {
    let e = e8();
    for (formato, real) in [(Formato::Zip, "/tmp/copia.zip"), (Formato::SieteZ, "/tmp/copia.7z"), (Formato::Rar, "/tmp/copia.rar")] {
        let datos = comprimir(formato, "/tmp/copia");
        assert_eq!(destino_real(&datos), real);
        assert_eq!(mensaje_exito(&datos), format!("Se creó '{real}'."));
        let comando = comando(&e, &datos);
        assert!(comando.contains(&format!(" {real} ")) && !comando.contains("/tmp/copia "), "{comando}");
    }
    // tar escribe donde se le dice; y con extensión, o al extraer, no se toca.
    assert_eq!(destino_real(&comprimir(TGZ, "/tmp/copia")), "/tmp/copia");
    assert_eq!(destino_real(&comprimir(Formato::Zip, "/tmp.d/copia.bak")), "/tmp.d/copia.bak");
    assert_eq!(destino_real(&comprimir(Formato::Zip, "/tmp.d/copia")), "/tmp.d/copia.zip");
    assert_eq!(destino_real(&extraer(Formato::Zip, "/a.zip")), "/d");
}

#[test]
fn destinos_propuestos() {
    let e = e8();
    assert_eq!(destino_propuesto(&r(&["/home/ana/docs"]), TGZ, &e, true), "/home/ana/docs.tar.gz");
    assert_eq!(destino_propuesto(&r(&["/etc", "/var"]), Formato::Zip, &e, true), "/archivos.zip");
    assert_eq!(destino_propuesto(&r(&["/x/a.tar.gz"]), TGZ, &e, false), "/x/a");
    assert_eq!(
        partes_guardar_como("/tmp/copia.tgz", "/home/ana", &r(&["/home/ana/docs"]), TGZ, &e),
        ("/tmp".to_owned(), "copia.tgz".to_owned())
    );
    assert_eq!(
        partes_guardar_como("", "/home/ana", &r(&["/home/ana/docs"]), TGZ, &e),
        ("/home/ana".to_owned(), "docs.tar.gz".to_owned())
    );
}

#[test]
fn validar_antes_de_ejecutar() {
    assert_eq!(
        validar(&comprimir(TGZ, "/tmp/"), "", None).unwrap(),
        "El destino tiene que ser un archivo, no una carpeta."
    );
    assert_eq!(validar(&comprimir(TGZ, "/tmp/x.tgz"), "", None), None);
    // Un destino relativo se entendería distinto en cada paso.
    let relativo = "El destino tiene que ser una ruta completa, que empiece con «/».";
    assert_eq!(validar(&comprimir(TGZ, "copia.tgz"), "", None).unwrap(), relativo);
    assert_eq!(validar(&comprimir(TGZ, "-x"), "", None).unwrap(), relativo);
    assert_eq!(validar(&Datos { destino: "d".into(), ..extraer(TGZ, "/a.tgz") }, "", None).unwrap(), relativo);
    // Al extraer el destino es una carpeta.
    assert_eq!(validar(&Datos { destino: "/d/".into(), ..extraer(TGZ, "/a.tgz") }, "", None), None);
    let cifrado = Datos { cifrar: true, ..comprimir(Formato::SieteZ, "/x.7z") };
    assert_eq!(validar(&cifrado, "", Some("")).unwrap(), "Escriba la contraseña.");
    assert_eq!(
        validar(&cifrado, "una", Some("otra")).unwrap(),
        "Las dos contraseñas no coinciden. Si se escribe mal, el archivo queda cifrado con una clave que usted no \
         conoce."
    );
    assert_eq!(validar(&cifrado, "una", Some("una")), None);
    assert_eq!(validar(&cifrado, "una", None), None);
    for mala in ["a\nb", "a\rb"] {
        assert_eq!(validar(&cifrado, mala, Some(mala)).unwrap(), "La contraseña no puede tener saltos de línea.");
    }
    // Sin cifrar, lo que haya en los campos de contraseña no importa.
    assert_eq!(validar(&comprimir(Formato::SieteZ, "/x.7z"), "a\nb", Some("x")), None);
    let volumen = Datos { valores: v(&[("volumen", t("10x"))]), ..comprimir(Formato::SieteZ, "/x.7z") };
    assert!(validar(&volumen, "", None).unwrap().starts_with("El tamaño de volumen no es válido."));
}

#[test]
fn memoria() {
    let mut e = e8();
    e.memoria_disponible = GIB;
    let xz = Formato::Tar(Compresor::Xz);
    let pesado = Datos { valores: v(&[("nivel", n(9)), ("hilos", n(8))]), ..comprimir(xz, "/x.tar.xz") };
    assert_eq!(
        texto_memoria(&e, &pesado),
        "Memoria estimada para comprimir: 5.2 GiB de 1 GiB disponibles en el servidor. Con estos parámetros la \
         compresión puede quedarse sin memoria: baje el diccionario o la cantidad de hilos."
    );
    assert_eq!(
        aviso_memoria(&e, &pesado).unwrap(),
        "Con estos parámetros la compresión necesita alrededor de 5.2 GiB y el servidor tiene 1 GiB disponibles.\n\n\
         Es probable que el sistema corte el proceso por falta de memoria.\n\n¿Desea ejecutarla igual?"
    );
    let liviano = Datos { valores: v(&[("nivel", n(1))]), ..comprimir(xz, "/x.tar.xz") };
    assert_eq!(texto_memoria(&e, &liviano), "Memoria estimada para comprimir: 10.5 MiB de 1 GiB disponibles en el servidor");
    assert_eq!(aviso_memoria(&e, &liviano), None);
    // gzip no declara consumo; al descomprimir no se estima.
    assert_eq!(texto_memoria(&e, &comprimir(TGZ, "/x.tgz")), "");
    assert_eq!(texto_memoria(&e, &Datos { comprimiendo: false, ..pesado.clone() }), "");
    assert_eq!(aviso_memoria(&e, &Datos { comprimiendo: false, ..pesado.clone() }), None);
    // Sin saber la memoria del servidor no se puede avisar.
    e.memoria_disponible = 0;
    e.memoria_total = 0;
    assert_eq!(texto_memoria(&e, &pesado), "Memoria estimada para comprimir: 5.2 GiB");
    assert_eq!(aviso_memoria(&e, &pesado), None);
}

#[test]
fn como_termino() {
    assert_eq!(desenlace(true, Some(0), TGZ, false, ""), Desenlace::Exito);
    assert_eq!(desenlace(false, Some(1), TGZ, false, "tar: x: file changed as we read it"), Desenlace::ConAvisos);
    assert_eq!(desenlace(false, Some(2), TGZ, false, "tar: x: Cannot open: Permission denied"), Desenlace::SinPermiso);
    assert_eq!(desenlace(false, Some(2), TGZ, false, "tar: x: No se puede open: Permiso denegado"), Desenlace::SinPermiso);
    assert_eq!(desenlace(false, Some(2), TGZ, true, "tar: x: Cannot open: Permission denied"), Desenlace::Fallo);
    assert_eq!(desenlace(false, Some(2), TGZ, false, "tar: Unexpected EOF"), Desenlace::Fallo);
    assert_eq!(desenlace(false, None, TGZ, false, ""), Desenlace::Fallo);
    // En un archivo suelto el 1 es un error: gzip no creó nada.
    assert_eq!(desenlace(false, Some(1), Formato::Flujo(Compresor::Gzip), false, "gzip: x: not in gzip format"), Desenlace::Fallo);
    for d in [Desenlace::Exito, Desenlace::ConAvisos, Desenlace::SinPermiso, Desenlace::Fallo] {
        assert_eq!(Desenlace::desde(d.clave()), d);
    }
    assert_eq!(Desenlace::desde("otra cosa"), Desenlace::Fallo);
}

#[test]
fn textos() {
    assert_eq!(mensaje_exito(&comprimir(TGZ, "/tmp/x.tgz")), "Se creó '/tmp/x.tgz'.");
    assert_eq!(mensaje_exito(&extraer(TGZ, "/a.tgz")), "Se extrajo el contenido en '/d'.");
    assert_eq!(titulo(&comprimir(TGZ, "/tmp/x.tgz")), "Comprimir en /tmp/x.tgz");
    assert_eq!(titulo(&extraer(TGZ, "/a.tgz")), "Descomprimir en /d");
}

#[test]
fn la_clave_va_por_la_entrada() {
    let e = e8();
    let clave = "s3 'c$x";
    let cifrado = Datos { cifrar: true, ..comprimir(Formato::SieteZ, "/x.7z") };
    assert_eq!(entrada_clave(&cifrado, clave).unwrap(), "s3 'c$x\ns3 'c$x\n");
    assert!(!comando(&e, &cifrado).contains("s3"));
    let abrir = Datos { cifrar: true, ..extraer(Formato::SieteZ, "/a.7z") };
    assert_eq!(entrada_clave(&abrir, clave).unwrap(), "s3 'c$x\n");
    assert!(!comando(&e, &abrir).contains("s3"));
    assert_eq!(entrada_clave(&comprimir(Formato::SieteZ, "/x.7z"), clave), None);
    assert_eq!(entrada_clave(&cifrado, ""), None);
}
