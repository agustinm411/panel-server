use super::*;
use crate::compose::esquema::{self as e, proyecto};
use crate::compose::yaml::a_yaml;

fn t(texto: &str) -> Crudo {
    Crudo::Texto(texto.to_string())
}

fn m(pares: &[(&str, Crudo)]) -> Crudo {
    Crudo::Mapa(pares.iter().map(|(clave, valor)| (clave.to_string(), valor.clone())).collect())
}

fn lista(elementos: &[Crudo]) -> Crudo {
    Crudo::Elementos(elementos.to_vec())
}

fn unidad(numero: &str, unidad: &str) -> Crudo {
    m(&[("numero", t(numero)), ("unidad", t(unidad))])
}

fn vt(texto: &str) -> Valor {
    Valor::texto(texto)
}

fn error(campo: &Campo, crudo: &Crudo) -> Option<(String, Option<&'static str>)> {
    validar_campo(campo, crudo)
}

#[test]
fn la_etiqueta_lleva_la_clave_del_yaml() {
    assert_eq!(etiqueta_de(&e::texto("image", "Imagen")), "Imagen (image)");
    assert_eq!(etiqueta_de(&e::texto("_nombre", "Nombre")), "Nombre");
    assert_eq!(etiqueta_de(&e::pestanas(vec![])), "");
}

#[test]
fn convierte_los_campos_sencillos() {
    assert_eq!(convertir_campo(&e::texto("a", "A"), &t("  hola ")), Some(vt("hola")));
    assert_eq!(convertir_campo(&e::texto("a", "A"), &t("   ")), None);
    assert_eq!(convertir_campo(&e::texto("a", "A"), &Crudo::Vacio), None);
    assert_eq!(convertir_campo(&e::entero("a", "A"), &t(" 12 ")), Some(Valor::Entero(12)));
    assert_eq!(convertir_campo(&e::entero("a", "A"), &t("doce")), Some(vt("doce")));
    assert_eq!(convertir_campo(&e::decimal("a", "A"), &t("0.5")), Some(Valor::Decimal(0.5)));
    assert_eq!(convertir_campo(&e::si_no("a", "A"), &Crudo::Logico(true)), Some(Valor::Logico(true)));
    assert_eq!(convertir_campo(&e::si_no("a", "A"), &Crudo::Logico(false)), None);
    assert_eq!(convertir_campo(&e::tri("a", "A"), &t("si")), Some(Valor::Logico(true)));
    assert_eq!(convertir_campo(&e::tri("a", "A"), &t("no")), Some(Valor::Logico(false)));
    assert_eq!(convertir_campo(&e::tri("a", "A"), &t("")), None);
}

#[test]
fn convierte_numeros_con_unidad() {
    assert_eq!(convertir_campo(&e::duracion("a", "A"), &unidad("30", "m")), Some(vt("30m")));
    assert_eq!(convertir_campo(&e::duracion("a", "A"), &m(&[("numero", t("30"))])), Some(vt("30s")));
    assert_eq!(convertir_campo(&e::tamano("a", "A"), &unidad("512", "")), Some(vt("512m")));
    assert_eq!(convertir_campo(&e::tamano("a", "A"), &unidad(" ", "g")), None);
}

#[test]
fn convierte_las_opciones() {
    let permisos = e::opcion("mode", "Permisos", &[]).editable().octal();
    assert_eq!(convertir_campo(&permisos, &t("0440")), Some(Valor::Entero(288)));
    assert_eq!(convertir_campo(&permisos, &t("rw")), Some(vt("rw")));
    let cantidad = e::opcion("count", "Cantidad", &[]).editable().entero();
    assert_eq!(convertir_campo(&cantidad, &t("all")), Some(vt("all")));
    assert_eq!(convertir_campo(&cantidad, &t("2")), Some(Valor::Entero(2)));
    assert_eq!(convertir_campo(&e::opcion("a", "A", &["x"]), &t("")), None);
    assert_eq!(
        convertir_campo(&e::multiple("a", "A", &[]), &Crudo::Marcadas(vec!["gpu".into()])),
        Some(Valor::Lista(vec![vt("gpu")]))
    );
    assert_eq!(convertir_campo(&e::multiple("a", "A", &[]), &Crudo::Marcadas(vec![])), None);
}

#[test]
fn convierte_la_prueba_de_salud() {
    let campo = Campo::nuevo("test", "Prueba", Tipo::PruebaSalud);
    let prueba = |tipo: &str, comando: &str| convertir_campo(&campo, &m(&[("tipo", t(tipo)), ("comando", t(comando))]));
    assert_eq!(prueba("", "x"), None);
    assert_eq!(prueba("NONE", "x"), Some(Valor::Lista(vec![vt("NONE")])));
    assert_eq!(prueba("CMD-SHELL", "curl -f http://x || exit 1"), Some(Valor::Lista(vec![vt("CMD-SHELL"), vt("curl -f http://x || exit 1")])));
    assert_eq!(
        prueba("CMD", "curl -f 'http://x y' \"a\\\"b\" c\\ d"),
        Some(Valor::Lista(vec![vt("CMD"), vt("curl"), vt("-f"), vt("http://x y"), vt("a\"b"), vt("c d")]))
    );
    assert_eq!(prueba("CMD", "echo 'sin cerrar"), Some(Valor::Lista(vec![vt("CMD"), vt("echo 'sin cerrar")])));
    assert_eq!(error(&campo, &m(&[("tipo", t("CMD")), ("comando", t(" "))])), Some(("escriba el comando de la prueba.".into(), Some("comando"))));
    assert_eq!(
        error(&campo, &m(&[("tipo", t("CMD")), ("comando", t("echo 'a"))])),
        Some(("el comando tiene comillas sin cerrar.".into(), Some("comando")))
    );
    assert_eq!(error(&campo, &m(&[("tipo", t("CMD-SHELL")), ("comando", t("echo 'a"))])), None);
    assert_eq!(error(&campo, &Crudo::Vacio), None);
}

#[test]
fn parte_un_comando_como_el_shell() {
    assert_eq!(partir_comando("a  b\tc"), Ok(vec!["a".to_string(), "b".into(), "c".into()]));
    assert_eq!(partir_comando("'' \"\""), Ok(vec![String::new(), String::new()]));
    assert_eq!(partir_comando("\"a \\$ \\\\ b\""), Ok(vec!["a \\$ \\ b".to_string()]));
    assert_eq!(partir_comando(""), Ok(vec![]));
    assert!(partir_comando("a \"b").is_err());
    assert!(partir_comando("a\\").is_err());
}

#[test]
fn convierte_y_valida_la_imagen() {
    let campo = Campo::nuevo("image", "Imagen", Tipo::Imagen);
    let imagen = |nombre: &str, version: &str| m(&[("nombre", t(nombre)), ("version", t(version))]);
    assert_eq!(convertir_campo(&campo, &imagen("nginx", "1.27")), Some(vt("nginx:1.27")));
    assert_eq!(convertir_campo(&campo, &imagen("nginx:1.27", "")), Some(vt("nginx:1.27")));
    assert_eq!(convertir_campo(&campo, &imagen("nginx", "")), Some(vt("nginx")));
    assert_eq!(convertir_campo(&campo, &imagen("", "1")), None);
    assert_eq!(error(&campo, &imagen("nginx", "1.27")), None);
    assert_eq!(error(&campo, &imagen("", "")), None);
    assert_eq!(error(&campo.clone().req(), &imagen("", "")), Some(("es obligatorio.".into(), None)));
    assert_eq!(
        error(&campo, &imagen("nginx:1.26", "1.27")),
        Some(("la imagen ya lleva la versión «1.26» y además se eligió «1.27»; deje solo una.".into(), Some("version")))
    );
    assert_eq!(error(&campo, &imagen("nginx:1.27", "1.27")), None);
    assert_eq!(error(&campo, &imagen("Nginx", "")), Some(("el nombre de la imagen va en minúsculas y sin espacios.".into(), None)));
    assert_eq!(error(&campo, &imagen("mi imagen", "")).unwrap().0, "el nombre de la imagen va en minúsculas y sin espacios.");
    assert_eq!(error(&campo, &imagen("repo/App@sha256:ABC", "")), None);
    assert_eq!(
        error(&campo, &imagen("nginx", "1 27")),
        Some(("la versión solo admite letras, dígitos, puntos, guiones y guiones bajos.".into(), Some("version")))
    );
    assert!(error(&campo, &imagen("nginx", ".1")).is_some());
}

#[test]
fn valida_requeridos_numeros_y_validaciones_propias() {
    assert_eq!(error(&e::texto("a", "A").req(), &t(" ")), Some(("es obligatorio.".into(), None)));
    assert_eq!(error(&e::texto("a", "A"), &t(" ")), None);
    let puerto = e::entero("target", "Puerto").min(1).max(65535);
    assert_eq!(error(&puerto, &t("80")), None);
    assert_eq!(error(&puerto, &t("x")), Some(("debe ser un número entero.".into(), None)));
    assert_eq!(error(&puerto, &t("0")), Some(("no puede ser menor que 1.".into(), None)));
    assert_eq!(error(&puerto, &t("70000")), Some(("no puede ser mayor que 65535.".into(), None)));
    assert_eq!(error(&e::decimal("cpus", "CPU"), &t("0,5")), Some(("debe ser un número (use punto decimal).".into(), None)));
    assert_eq!(error(&e::decimal("cpus", "CPU"), &t("-1")), Some(("no puede ser menor que 0.".into(), None)));
    assert_eq!(error(&e::duracion("a", "A"), &unidad("30s", "s")), Some(("escriba solo el número; la unidad se elige al lado.".into(), None)));
    assert_eq!(error(&e::duracion("a", "A"), &unidad("1.5", "s")), None);
    assert_eq!(error(&e::duracion("a", "A").req(), &unidad("", "s")), Some(("es obligatorio.".into(), None)));
    let permisos = e::opcion("mode", "Permisos", &[]).editable().octal();
    assert_eq!(error(&permisos, &t("rw")), Some(("los permisos se escriben en octal, p. ej. 0440.".into(), None)));
    assert_eq!(error(&permisos, &t("0440")), None);
    assert_eq!(error(&e::texto("a", "A").val(e::ruta_absoluta), &t("x")), Some(("Debe ser una ruta absoluta (empezar por /).".into(), None)));
    assert_eq!(error(&e::multiple("a", "A", &[]).req(), &Crudo::Marcadas(vec![])), Some(("marque al menos una opción.".into(), None)));
    assert_eq!(error(&e::lista_texto("a", "A").req(), &lista(&[])), Some(("añada al menos un valor.".into(), Some("anadir"))));
    assert_eq!(error(&e::si_no("a", "A").req(), &Crudo::Logico(false)), None);
}

#[test]
fn describe_el_formulario_de_cada_coleccion() {
    let simple = describir(&e::lista_texto("dns", "DNS"));
    assert_eq!((simple.campos.len(), simple.columnas.clone(), simple.elemento), (1, vec!["valor"], "valor"));
    assert!(matches!(simple.campos[0].tipo, Tipo::Texto) && simple.campos[0].requerido);
    let con_sugerencias = describir(&e::lista_texto("dns", "DNS").sugerencias(&["1.1.1.1"]).val(e::ip));
    assert!(matches!(&con_sugerencias.campos[0].tipo, Tipo::Opcion { editable: true, opciones, .. } if opciones == &["1.1.1.1"]));
    assert!(con_sugerencias.campos[0].validar.is_some());

    let mapa = describir(&e::mapa("extra_hosts", "Hosts").hosts());
    assert_eq!(mapa.columnas, ["clave", "valor"]);
    assert_eq!((mapa.campos[0].etiqueta, mapa.campos[1].etiqueta, mapa.elemento), ("Host", "IP", "entrada"));
    assert!(mapa.campos[0].requerido && !mapa.campos[1].requerido && mapa.campos[1].validar.is_some());
    assert!(matches!(describir(&e::mapa("o", "O").claves(&["size"])).campos[0].tipo, Tipo::Opcion { editable: true, .. }));

    let objetos = e::mapa_objetos("ulimits", "Límites", e::texto("_nombre", "Límite").req(), vec![e::entero("soft", "Suave")], &["soft"], "límite");
    let descripcion = describir(&objetos);
    assert_eq!(descripcion.columnas, ["_nombre", "soft"]);
    assert_eq!(descripcion.campos.len(), 2);
    assert_eq!(titulos_columnas(&objetos), ["Límite", "Suave"]);
    let anidada = e::lista_objetos("x", "X", vec![e::grupo("build", "B", vec![e::texto("context", "Contexto")])], &["build.context", "otra"], "cosa");
    assert_eq!(titulos_columnas(&anidada), ["Contexto", "otra"]);
}

#[test]
fn convierte_las_colecciones() {
    let dns = e::lista_texto("dns", "DNS");
    assert_eq!(
        convertir_campo(&dns, &lista(&[m(&[("valor", t("1.1.1.1"))]), m(&[("valor", t("8.8.8.8"))])])),
        Some(Valor::Lista(vec![vt("1.1.1.1"), vt("8.8.8.8")]))
    );
    assert_eq!(convertir_campo(&dns, &lista(&[])), None);
    let entorno = e::mapa("environment", "Variables");
    assert_eq!(
        convertir_campo(&entorno, &lista(&[m(&[("clave", t("A")), ("valor", t("1"))]), m(&[("clave", t("B")), ("valor", t(""))])])),
        Some(Valor::Mapa(vec![("A".into(), vt("1")), ("B".into(), vt(""))]))
    );
    let dispositivos = e::lista_objetos(
        "devices",
        "Dispositivos",
        vec![e::texto("source", "S"), e::texto("target", "T"), e::opcion("permissions", "P", &["rw"])],
        &["source"],
        "dispositivo",
    )
    .como_dispositivo();
    assert_eq!(
        convertir_campo(
            &dispositivos,
            &lista(&[m(&[("source", t("/dev/a"))]), m(&[("source", t("/dev/a")), ("target", t("/dev/b")), ("permissions", t("rw"))])])
        ),
        Some(Valor::Lista(vec![vt("/dev/a:/dev/a"), vt("/dev/a:/dev/b:rw")]))
    );
}

#[test]
fn valida_un_elemento_antes_de_guardarlo() {
    let entorno = e::mapa("environment", "Variables de entorno").val_clave(e::nombre_variable);
    let bien = validar_elemento(&entorno, &m(&[("clave", t("A")), ("valor", t("1"))]), &[]).unwrap();
    assert_eq!(celdas(&entorno, &bien), ["A", "1"]);
    assert_eq!(nombre_elemento(&entorno, &bien), Some("A".to_string()));
    let mal = validar_elemento(&entorno, &m(&[("clave", t("1A"))]), &[]).unwrap_err();
    assert_eq!(mal.mensaje, "Nombre: Debe empezar por una letra o guion bajo y contener solo letras, dígitos, puntos, guiones y guiones bajos.");
    assert_eq!(mal.ruta, ["clave"]);
    let repetido = validar_elemento(&entorno, &m(&[("clave", t("A"))]), &["A".to_string()]).unwrap_err();
    assert_eq!((repetido.mensaje.as_str(), repetido.ruta.clone(), repetido.parte), ("Ya hay un entrada llamado «A».", vec!["clave"], None));
    let dns = e::lista_texto("dns", "DNS");
    assert_eq!(nombre_elemento(&dns, &validar_elemento(&dns, &m(&[("valor", t("x"))]), &["x".to_string()]).unwrap()), None);
}

fn servicio(nombre: &str, resto: &[(&str, Crudo)]) -> Crudo {
    let mut pares = vec![("_nombre", t(nombre))];
    pares.extend(resto.iter().cloned());
    m(&pares)
}

#[test]
fn un_proyecto_entero_sale_como_yaml() {
    let web = servicio("web", &[
        ("image", m(&[("nombre", t("nginx")), ("version", t("1.27"))])),
        ("restart", t("unless-stopped")),
        ("init", Crudo::Logico(true)),
        ("tty", Crudo::Logico(false)),
        ("ports", lista(&[m(&[("target", t("80")), ("published", t("8080")), ("protocol", t(""))])])),
        ("environment", lista(&[m(&[("clave", t("TZ")), ("valor", t("Europe/Madrid"))])])),
        ("depends_on", lista(&[m(&[("_nombre", t("bd")), ("condition", t("service_healthy")), ("required", t("no"))])])),
        ("healthcheck", m(&[("test", m(&[("tipo", t("CMD")), ("comando", t("curl -f http://localhost"))])), ("interval", unidad("30", "s")), ("retries", t("3"))])),
        ("build", m(&[("context", t(""))])),
        ("deploy", m(&[("resources", m(&[("limits", m(&[("cpus", t("0.5")), ("memory", unidad("512", "m"))]))]))])),
        ("volumes", lista(&[m(&[("type", t("volume")), ("source", t("datos")), ("target", t("/var/www")), ("tmpfs", m(&[("mode", t("1777"))]))])])),
    ]);
    let crudo = m(&[
        ("name", t("tienda")),
        ("services", lista(&[web, servicio("bd", &[("image", m(&[("nombre", t("postgres:16"))]))])])),
        ("volumes", lista(&[m(&[("_nombre", t("datos")), ("external", t("si"))])])),
        ("networks", lista(&[])),
    ]);
    let campos = std::slice::from_ref(proyecto());
    assert_eq!(validar_formulario(campos, &crudo), None);
    let modelo = convertir_formulario(campos, &crudo);
    assert_eq!(crate::compose::yaml::validar(&modelo), Vec::<String>::new());
    assert_eq!(
        a_yaml(&modelo),
        r#"name: "tienda"
services:
  web:
    image: "nginx:1.27"
    init: true
    environment:
      TZ: "Europe/Madrid"
    ports:
      - target: 80
        published: "8080"
    volumes:
      - type: "volume"
        source: "datos"
        target: "/var/www"
        tmpfs:
          mode: 1023
    depends_on:
      bd:
        condition: "service_healthy"
        required: false
    restart: "unless-stopped"
    healthcheck:
      test:
        - "CMD"
        - "curl"
        - "-f"
        - "http://localhost"
      interval: "30s"
      retries: 3
    deploy:
      resources:
        limits:
          cpus: 0.5
          memory: "512m"
  bd:
    image: "postgres:16"
volumes:
  datos:
    external: true
"#
    );
}

#[test]
fn el_error_de_un_formulario_dice_donde_esta() {
    let campos = std::slice::from_ref(proyecto());
    let sin_nombre = validar_formulario(campos, &m(&[])).unwrap();
    assert_eq!((sin_nombre.mensaje.as_str(), sin_nombre.ruta.clone(), sin_nombre.parte), ("Nombre del proyecto: es obligatorio.", vec!["", "name"], None));
    let sin_servicios = validar_formulario(campos, &m(&[("name", t("a"))])).unwrap();
    assert_eq!(
        (sin_servicios.mensaje.as_str(), sin_servicios.ruta.clone(), sin_servicios.parte),
        ("Servicios: añada al menos un servicio.", vec!["", "services"], Some("anadir"))
    );
    let grupo = [e::grupo("build", "Construcción", vec![e::tamano("shm_size", "Memoria compartida")])];
    let dentro = validar_formulario(&grupo, &m(&[("build", m(&[("shm_size", unidad("x", "m"))]))])).unwrap();
    assert_eq!(dentro.mensaje, "Memoria compartida: escriba solo el número; la unidad se elige al lado.");
    assert_eq!(dentro.ruta, ["build", "shm_size"]);
}

#[test]
fn las_celdas_muestran_lo_convertido() {
    assert_eq!(texto_celda(None), "");
    assert_eq!(texto_celda(Some(&Valor::Logico(true))), "Sí");
    assert_eq!(texto_celda(Some(&Valor::Logico(false))), "No");
    assert_eq!(texto_celda(Some(&Valor::Lista(vec![vt("a"), Valor::Entero(2)]))), "a, 2");
    assert_eq!(texto_celda(Some(&Valor::Mapa(vec![("x".into(), vt("1")), ("y".into(), vt("2"))]))), "x, y");
    assert_eq!(texto_celda(Some(&Valor::Decimal(0.5))), "0.5");
    let servicios = match &proyecto().tipo {
        Tipo::Pestanas(paginas) => &paginas[1].1[0],
        _ => unreachable!(),
    };
    let convertido = validar_elemento(
        servicios,
        &servicio("web", &[("image", m(&[("nombre", t("nginx"))])), ("build", m(&[("context", t("."))]))]),
        &[],
    )
    .unwrap();
    assert_eq!(celdas(servicios, &convertido), ["web", "nginx", ".", ""]);
    assert_eq!(titulos_columnas(servicios), ["Nombre del servicio", "Imagen", "Contexto", "Reinicio"]);
}
