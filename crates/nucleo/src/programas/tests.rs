use super::*;

fn p(nombre: &str, estado: Estado) -> Paquete {
    Paquete { nombre: nombre.into(), version: String::new(), estado, origen: String::new() }
}

fn lista() -> Vec<Paquete> {
    vec![
        p("Hello", Estado::Disponible),
        p("hello-traditional", Estado::Instalado),
        p("viejo", Estado::SoloConfig),
        p("zsh", Estado::Disponible),
    ]
}

fn nombres(paquetes: &[&Paquete]) -> Vec<String> {
    paquetes.iter().map(|p| p.nombre.clone()).collect()
}

fn t(textos: &[&str]) -> Vec<String> {
    textos.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn el_filtro_es_por_texto_y_por_estado() {
    let l = lista();
    assert_eq!(nombres(&filtrar(&l, "", Modo::Todos)).len(), 4);
    assert_eq!(nombres(&filtrar(&l, " HELLO ", Modo::Todos)), ["Hello", "hello-traditional"]);
    assert_eq!(nombres(&filtrar(&l, "", Modo::Instalados)), ["hello-traditional", "viejo"]);
    assert_eq!(nombres(&filtrar(&l, "", Modo::Disponibles)), ["Hello", "zsh"]);
    assert_eq!(nombres(&filtrar(&l, "hello", Modo::Disponibles)), ["Hello"]);
    assert!(filtrar(&l, "nada", Modo::Todos).is_empty());
    assert_eq!(posiciones(&l, "", Modo::Disponibles), [0, 3]);
    assert_eq!(Modo::TODOS.map(Modo::texto), ["Todos", "Instalados", "Disponibles"]);
}

#[test]
fn resumenes() {
    assert_eq!(resumen_listado(&lista(), ""), "4 paquetes en total, 2 instalados.");
    assert_eq!(
        resumen_listado(&lista(), "  No se pudo leer el repositorio: sin red"),
        "4 paquetes en total, 2 instalados.  No se pudo leer el repositorio: sin red"
    );
    assert_eq!(resumen_visibles(1), "1 paquete encontrado");
    assert_eq!(resumen_visibles(0), "0 paquetes encontrados");
    assert_eq!(leyenda(1, 1), "1 paquete encontrado");
    assert_eq!(leyenda(950, 200), "950 paquetes encontrados. Se muestran los primeros 200.");
}

#[test]
fn que_se_puede_hacer_con_cada_estado() {
    use Accion::*;
    use Estado::*;
    let posibles: Vec<(Accion, Estado)> = [Instalar, Desinstalar, Purgar]
        .into_iter()
        .flat_map(|a| [Instalado, Disponible, SoloConfig].map(|e| (a, e)))
        .filter(|(a, e)| posible(*a, *e))
        .collect();
    assert_eq!(posibles, [(Instalar, Disponible), (Desinstalar, Instalado), (Purgar, Instalado), (Purgar, SoloConfig)]);
    assert_eq!(no_aplica(Instalar, "x"), "«x» ya está instalado.");
    assert_eq!(no_aplica(Desinstalar, "x"), "«x» no está instalado.");
    assert_eq!(no_aplica(Purgar, "x"), "«x» no está instalado.");
    assert_eq!([Instalar, Desinstalar, Purgar].map(Accion::titulo), ["Instalar", "Desinstalar", "Purgar configuración"]);
    assert!(!Instalar.purga() && !Desinstalar.purga() && Purgar.purga());
}

#[test]
fn la_confirmacion_avisa_de_los_paquetes_del_sistema() {
    assert_eq!(mensaje_confirmacion("hello", false, None), "¿Confirma la desinstalación de «hello»?");
    assert_eq!(mensaje_confirmacion("hello", true, None), "¿Confirma la purga de su configuración de «hello»?");
    assert_eq!(
        mensaje_confirmacion("hello", false, Some(&t(&["hello"]))),
        "¿Confirma la desinstalación de «hello»?\n\nLa operación afecta a 1 paquete:"
    );
    assert_eq!(
        mensaje_confirmacion("libx", false, Some(&t(&["libx", "openssh-server", "libc6:i386"]))),
        "¿Confirma la desinstalación de «libx»?\n\nLa operación afecta a 3 paquetes:\n\n\
         ATENCIÓN: entre ellos hay paquetes del sistema (openssh-server, libc6:i386). Quitarlos puede dejar \
         el servidor sin arrancar o sin acceso por SSH."
    );
    assert!(mensaje_confirmacion("sudo", false, None).contains("paquetes del sistema (sudo)"));
    let muchos = t(&["sudo", "bash", "dash", "apt", "dpkg", "rpm", "init"]);
    assert!(mensaje_confirmacion("x", true, Some(&muchos)).contains("(sudo, bash, dash, apt, dpkg)."));
    assert_eq!(
        confirma_instalar("hello"),
        "¿Confirma la instalación de «hello»?\n\nSe instalarán también las dependencias que haga falta."
    );
}

#[test]
fn una_simulacion_que_no_dice_nada_no_deja_seguir() {
    let fallo = ResultadoComando::nuevo("", "E: no", 100);
    assert_eq!(
        interpretar_simulacion(Gestor::Apt, "x", &fallo),
        Simulacion::Bloqueada {
            estado: "No se pudo comprobar la operación sobre «x»".into(),
            encabezado: "El gestor no pudo simular la operación, así que no se ejecutó nada:".into(),
        }
    );
    let vacia = ResultadoComando::nuevo("Reading package lists...\n", "", 0);
    assert_eq!(
        interpretar_simulacion(Gestor::Apt, "x", &vacia),
        Simulacion::Bloqueada {
            estado: "El gestor no informó ningún cambio para «x»".into(),
            encabezado: "El gestor no informó ningún paquete afectado. No se ejecutó nada.".into(),
        }
    );
    let bien = ResultadoComando::nuevo("Remv x [1]\nRemv y [2]\n", "", 0);
    assert_eq!(interpretar_simulacion(Gestor::Apt, "x", &bien), Simulacion::Seguir(t(&["x", "y"])));
}

#[test]
fn textos_del_detalle_y_del_resultado() {
    let detalle = ResultadoComando::nuevo("Package: hello\nVersion: 2.10\nMD5sum: x\n", "", 0);
    assert_eq!(texto_detalle(Gestor::Apt, &detalle), "Package: hello\nVersion: 2.10");
    let error = ResultadoComando::nuevo(" \n", "E: No packages found\n", 100);
    assert_eq!(texto_detalle(Gestor::Apt, &error), "E: No packages found");
    assert_eq!(
        texto_detalle(Gestor::Apt, &ResultadoComando::nuevo("", "", 1)),
        "El servidor no devolvió información sobre este paquete."
    );

    assert_eq!(texto_resultado(&ResultadoComando::nuevo(" a \n", " b \n", 0)), "a\nb");
    assert_eq!(texto_resultado(&ResultadoComando::nuevo("", "b", 1)), "b");
    assert_eq!(texto_resultado(&ResultadoComando::nuevo("", "", 0)), "El gestor terminó sin devolver ningún mensaje.");
}

#[test]
fn textos_de_la_operacion() {
    assert_eq!(titulo_operacion(Accion::Instalar, "x"), "Instalación de x");
    assert_eq!(titulo_operacion(Accion::Desinstalar, "x"), "Desinstalar - x");
    assert_eq!(titulo_operacion(Accion::Purgar, "x"), "Purgar configuración - x");
    assert_eq!(descripcion_operacion(Accion::Instalar, "x"), "Instalando «x». Esto puede tardar varios minutos...");
    assert_eq!(descripcion_operacion(Accion::Purgar, "x"), "Purgar configuración «x»...");
    assert_eq!(
        encabezado_operacion(&ResultadoComando::nuevo("", "", 0)),
        "La operación terminó correctamente. Esto respondió el servidor:"
    );
    assert_eq!(
        encabezado_operacion(&ResultadoComando::nuevo("", "", 100)),
        "La operación falló (código 100). Esto respondió el servidor:"
    );
    assert_eq!(estado_operacion("Instalación de x", true), "Instalación de x: terminada correctamente");
    assert_eq!(estado_operacion("Instalación de x", false), "Instalación de x: falló");
    assert!(SIN_GESTOR.starts_with("No se reconoció el gestor de paquetes del servidor."));
}
