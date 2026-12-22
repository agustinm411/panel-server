use nucleo::paquetes::Estado;

use super::super::doble::{Doble, bien, mal};
use super::*;
use crate::error::ErrorRemoto;

const DEBIAN: &str = "ID=debian\n---binarios---\napt-get\n";
const ROCKY: &str = "ID=rocky\n---binarios---\ndnf\nyum\n";
const DPKG: &str = "ii \thello\t2.10\tamd64\nii \tsudo\t1.9\tamd64\nrc \tviejo\t1.0\tamd64\n";

fn apt() -> Doble {
    Doble::nuevo()
        .con("cat /etc/os-release", &[bien(DEBIAN)])
        .con("LC_ALL=C dpkg-query -W", &[bien(DPKG)])
        .con("LC_ALL=C apt-cache pkgnames", &[bien("zsh\nhello\n")])
}

fn lista(r: &Doble) -> Lista {
    let lista = cargar(r, &mut |_| {}).unwrap();
    r.pedidos.borrow_mut().clear();
    lista
}

fn validacion(error: ErrorOperacion) -> String {
    match error {
        ErrorOperacion::Validacion(texto) => texto,
        otro => panic!("no es de validación: {otro:?}"),
    }
}

#[test]
fn cargar_junta_lo_instalado_con_el_repositorio() {
    let r = apt();
    let mut dicho = Vec::new();
    let lista = cargar(&r, &mut |linea| dicho.push(linea.to_owned())).unwrap();
    assert_eq!(lista.gestor, Gestor::Apt);
    assert_eq!(lista.paquetes.iter().map(|p| p.nombre.as_str()).collect::<Vec<_>>(), ["hello", "sudo", "viejo", "zsh"]);
    assert_eq!(lista.buscar("hello").unwrap().estado, Estado::Instalado);
    assert_eq!(lista.buscar("zsh").unwrap().estado, Estado::Disponible);
    assert!(lista.buscar("nada").is_none());
    assert_eq!(lista.aviso, "");
    assert_eq!(lista.resumen(), "4 paquetes en total, 3 instalados.");
    assert_eq!(
        dicho,
        [
            "Identificando el gestor de paquetes del servidor...",
            "Gestor: apt (Debian y derivados). Leyendo la lista de paquetes instalados y del repositorio...",
            "4 paquetes en total, 3 instalados.",
        ]
    );
    let pedidos = r.pedidos.borrow();
    assert!(pedidos.iter().all(|p| !p.como_root));
    assert_eq!((pedidos[0].tiempo, pedidos[1].tiempo, pedidos[2].tiempo), (30, 300, 300));
}

#[test]
fn sin_gestor_conocido_se_dice() {
    let r = Doble::nuevo().con("cat /etc/os-release", &[bien("ID=alpine\n---binarios---\n")]);
    assert_eq!(cargar(&r, &mut |_| {}).unwrap_err(), ErrorOperacion::fallo(nucleo::programas::SIN_GESTOR));
    assert_eq!(r.pedidos.borrow().len(), 1);
}

#[test]
fn si_el_repositorio_no_se_puede_leer_queda_lo_instalado() {
    let r = Doble::nuevo()
        .con("cat /etc/os-release", &[bien(DEBIAN)])
        .con("LC_ALL=C dpkg-query -W", &[bien(DPKG)])
        .con("LC_ALL=C apt-cache pkgnames", &[mal("E: sin caché\n", 100)]);
    let lista = cargar(&r, &mut |_| {}).unwrap();
    assert_eq!(lista.paquetes.len(), 3);
    assert_eq!(lista.aviso, "  No se pudo leer el repositorio: E: sin caché");
    assert_eq!(lista.resumen(), "3 paquetes en total, 3 instalados.  No se pudo leer el repositorio: E: sin caché");

    // Lo instalado sí tiene que poder leerse.
    let r = Doble::nuevo().con("cat /etc/os-release", &[bien(DEBIAN)]).con("LC_ALL=C dpkg-query -W", &[mal("", 2)]);
    assert_eq!(cargar(&r, &mut |_| {}).unwrap_err(), ErrorOperacion::fallo("el comando devolvió el código 2"));

    // Un comando que no responde a tiempo también es un aviso.
    let r = Doble::nuevo()
        .con("cat /etc/os-release", &[bien(DEBIAN)])
        .con("LC_ALL=C dpkg-query -W", &[bien(DPKG)])
        .con_error("LC_ALL=C apt-cache pkgnames", "El comando superó el tiempo límite de 300s");
    let lista = cargar(&r, &mut |_| {}).unwrap();
    assert_eq!(lista.paquetes.len(), 3);
    assert_eq!(lista.aviso, "  No se pudo leer el repositorio: El comando superó el tiempo límite de 300s");
}

#[test]
fn un_corte_de_conexion_no_es_un_aviso() {
    for error in [ErrorRemoto::ConexionPerdida, ErrorRemoto::SinSesion, ErrorRemoto::Cancelada] {
        assert!(corta(&error), "{error:?}");
    }
    assert!(corta(&ErrorRemoto::ContenedorPerdido("ya no está".into())));
    assert!(!corta(&ErrorRemoto::Otro("tiempo".into())));
}

#[test]
fn se_prueban_las_alternativas_en_orden() {
    let r = Doble::nuevo()
        .con("cat /etc/os-release", &[bien(ROCKY)])
        .con("LC_ALL=C rpm -qa", &[bien("bash\t5.1-2\tx86_64\n")])
        .con("LC_ALL=C dnf -q --cacheonly repoquery", &[bien("")])
        .con("LC_ALL=C dnf -q repoquery", &[bien("hello\t2.12-1\tappstream\n")]);
    let lista = cargar(&r, &mut |_| {}).unwrap();
    assert_eq!(lista.gestor, Gestor::Dnf);
    assert_eq!(lista.buscar("hello").unwrap().origen, "appstream");
    assert_eq!(r.pedidos.borrow().len(), 4);
}

#[test]
fn el_detalle_son_los_campos_del_paquete() {
    let r = apt().con("LC_ALL=C apt-cache show", &[bien("Package: hello\nVersion: 2.10\nSHA256: abc\n")]);
    assert_eq!(detalle(&r, Gestor::Apt, "hello").unwrap(), "Package: hello\nVersion: 2.10");
    let pedido = r.pedido("LC_ALL=C apt-cache show");
    assert!(!pedido.como_root);
    assert_eq!(pedido.tiempo, 60);
    assert_eq!(validacion(detalle(&r, Gestor::Apt, "-x").unwrap_err()), "El nombre del paquete no es válido.");
}

#[test]
fn antes_de_simular_se_comprueba_que_tenga_sentido() {
    let r = apt();
    let l = lista(&r);
    assert_eq!(
        validacion(simular(&r, &l, "nada", false).unwrap_err()),
        "No se encontró el paquete «nada» en la lista. Actualícela."
    );
    assert_eq!(validacion(simular(&r, &l, "zsh", false).unwrap_err()), "«zsh» no está instalado.");
    assert_eq!(validacion(simular(&r, &l, "viejo", false).unwrap_err()), "«viejo» no está instalado.");
    assert_eq!(validacion(operar(&r, &l, Accion::Instalar, "hello", &mut |_| {}).unwrap_err()), "«hello» ya está instalado.");
    assert!(r.pedidos.borrow().is_empty());

    let dnf = Lista { gestor: Gestor::Dnf, paquetes: l.paquetes.clone(), aviso: String::new() };
    assert_eq!(validacion(simular(&r, &dnf, "hello", true).unwrap_err()), Gestor::Dnf.aviso_purga());
    assert_eq!(validacion(operar(&r, &dnf, Accion::Purgar, "hello", &mut |_| {}).unwrap_err()), Gestor::Dnf.aviso_purga());
    assert!(r.pedidos.borrow().is_empty());
}

#[test]
fn sin_root_no_se_simula_ni_se_opera() {
    let r = apt();
    let l = lista(&r);
    r.root.set(false);
    assert_eq!(simular(&r, &l, "hello", false).unwrap_err(), ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot));
    assert_eq!(
        operar(&r, &l, Accion::Instalar, "zsh", &mut |_| {}).unwrap_err(),
        ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot)
    );
    assert!(r.pedidos.borrow().is_empty());
}

#[test]
fn la_simulacion_dice_que_se_lleva_la_operacion() {
    let r = apt().con("LC_ALL=C apt-get -s", &[bien("Remv hello [2.10]\nRemv sudo [1.9]\n")]);
    let l = lista(&r);
    let Previa::Confirmar { mensaje, afectados } = simular(&r, &l, "hello", false).unwrap() else {
        panic!("tenía que dejar seguir");
    };
    assert_eq!(afectados.unwrap(), ["hello", "sudo"]);
    assert!(mensaje.starts_with("¿Confirma la desinstalación de «hello»?\n\nLa operación afecta a 2 paquetes:"));
    assert!(mensaje.contains("paquetes del sistema (sudo)"));
    assert_eq!(r.como_root(), ["LC_ALL=C apt-get -s remove hello"]);
    assert_eq!(r.pedido("LC_ALL=C apt-get -s").tiempo, 300);

    // Purgar lo que solo dejó su configuración.
    let r = apt().con("LC_ALL=C apt-get -s", &[bien("Purg viejo\n")]);
    let l = lista(&r);
    assert!(matches!(simular(&r, &l, "viejo", true).unwrap(), Previa::Confirmar { .. }));
    assert_eq!(r.como_root(), ["LC_ALL=C apt-get -s purge viejo"]);
}

#[test]
fn una_simulacion_que_no_dice_nada_bloquea() {
    let r = apt().con("LC_ALL=C apt-get -s", &[bien("Reading package lists...\n")]);
    let l = lista(&r);
    assert_eq!(
        simular(&r, &l, "hello", false).unwrap(),
        Previa::Bloqueada {
            estado: "El gestor no informó ningún cambio para «hello»".into(),
            encabezado: "El gestor no informó ningún paquete afectado. No se ejecutó nada.".into(),
            texto: "Reading package lists...".into(),
        }
    );
    let r = apt().con("LC_ALL=C apt-get -s", &[mal("E: bloqueado\n", 100)]);
    let l = lista(&r);
    let Previa::Bloqueada { estado, texto, .. } = simular(&r, &l, "hello", false).unwrap() else {
        panic!("tenía que bloquear");
    };
    assert_eq!(estado, "No se pudo comprobar la operación sobre «hello»");
    assert_eq!(texto, "E: bloqueado");
}

#[test]
fn sin_simulacion_se_confirma_sin_ejecutar_nada() {
    let r = apt();
    let dnf = Lista { gestor: Gestor::Dnf, paquetes: lista(&r).paquetes, aviso: String::new() };
    assert_eq!(
        simular(&r, &dnf, "hello", false).unwrap(),
        Previa::Confirmar { mensaje: "¿Confirma la desinstalación de «hello»?".into(), afectados: None }
    );
    assert!(r.pedidos.borrow().is_empty());
}

#[test]
fn operar_corre_como_root_y_pasa_la_salida() {
    let r = apt().con("DEBIAN_FRONTEND=noninteractive", &[bien("Setting up zsh\nlisto\n")]);
    let l = lista(&r);
    let mut lineas = Vec::new();
    let fin = operar(&r, &l, Accion::Instalar, "zsh", &mut |linea| lineas.push(linea.to_owned())).unwrap();
    assert_eq!(
        fin,
        Fin {
            ok: true,
            estado: "Instalación de zsh: terminada correctamente".into(),
            encabezado: "La operación terminó correctamente. Esto respondió el servidor:".into(),
        }
    );
    assert_eq!(lineas, ["Instalando «zsh». Esto puede tardar varios minutos...", "Setting up zsh", "listo"]);
    assert_eq!(r.como_root(), ["DEBIAN_FRONTEND=noninteractive LC_ALL=C apt-get install -y -q zsh"]);
    assert_eq!(r.pedidos.borrow()[0].tiempo, 1800);

    let r = apt().con("DEBIAN_FRONTEND=noninteractive", &[mal("E: dpkg roto\n", 100)]);
    let l = lista(&r);
    let fin = operar(&r, &l, Accion::Purgar, "viejo", &mut |_| {}).unwrap();
    assert_eq!(
        fin,
        Fin {
            ok: false,
            estado: "Purgar configuración - viejo: falló".into(),
            encabezado: "La operación falló (código 100). Esto respondió el servidor:".into(),
        }
    );
    assert_eq!(r.como_root(), ["DEBIAN_FRONTEND=noninteractive LC_ALL=C apt-get purge -y -q viejo"]);
}

const INST: &str = "Inst nginx [1.0] (1.1 Debian [amd64])\nInst linux-image-6.2 (6.2 Debian [amd64])\n";

fn apt_con_actualizaciones() -> Doble {
    Doble::nuevo()
        .con("LC_ALL=C apt-get update", &[bien("Hit:1 x\n")])
        .con("LC_ALL=C apt-get -s dist-upgrade", &[bien(INST)])
        .con("uname -r", &[bien("6.1\n")])
        .con("DEBIAN_FRONTEND=noninteractive", &[bien("listo\n")])
}

#[test]
fn buscar_actualizaciones_no_instala_nada() {
    let r = apt_con_actualizaciones();
    let mut dicho = Vec::new();
    let a = buscar_actualizaciones(&r, Gestor::Apt, &mut |linea| dicho.push(linea.to_owned())).unwrap();
    assert_eq!(a.cambios.len(), 2);
    assert_eq!(a.kernel.as_ref().unwrap().en_uso, "6.1");
    assert!(a.trae_kernel() && a.avisos.is_empty());
    assert_eq!(r.como_root(), ["LC_ALL=C apt-get update -q", "LC_ALL=C apt-get -s dist-upgrade"]);
    assert_eq!(dicho.last().unwrap(), "Actualizaciones encontradas: 2 paquetes. Incluye un kernel nuevo.");

    let r = apt_con_actualizaciones().sin_root();
    assert_eq!(
        buscar_actualizaciones(&r, Gestor::Apt, &mut |_| {}).unwrap_err(),
        ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot)
    );
    assert!(r.pedidos.borrow().is_empty());
}

#[test]
fn si_falla_un_repositorio_se_avisa_y_se_sigue() {
    for (fallo, aviso) in [
        (mal("E: sin firma\n", 100), "E: sin firma"),
        (mal("", 100), "No se pudieron actualizar los índices (código 100)."),
        (bien("W: Failed to fetch x\n"), "W: Failed to fetch x"),
    ] {
        let r = Doble::nuevo()
            .con("LC_ALL=C apt-get update", &[fallo])
            .con("LC_ALL=C apt-get -s dist-upgrade", &[bien(INST)]);
        let a = buscar_actualizaciones(&r, Gestor::Apt, &mut |_| {}).unwrap();
        assert_eq!(a.avisos, [aviso]);
        assert_eq!(a.cambios.len(), 2);
    }
}

#[test]
fn en_un_contenedor_no_se_pregunta_por_el_kernel() {
    let r = apt_con_actualizaciones().en_contenedor("web");
    let a = buscar_actualizaciones(&r, Gestor::Apt, &mut |_| {}).unwrap();
    assert_eq!(a.kernel, None);
    assert!(r.pedidos.borrow().iter().all(|p| !p.comando.starts_with("uname")));
}

#[test]
fn dnf_busca_y_despues_simula() {
    let hay = nucleo::ResultadoComando::nuevo("bash.x86_64 5.2-1 baseos\n", "", 100);
    let tabla = nucleo::ResultadoComando::nuevo("Removing:\n viejo x86_64 1 @x 1 k\nTransaction Summary\n", "", 1);
    let r = Doble::nuevo()
        .con("LC_ALL=C dnf -q --refresh check-update", &[hay])
        .con("LC_ALL=C rpm -qa", &[bien("bash\t5.1-1\tx86_64\n")])
        .con("LC_ALL=C dnf --assumeno upgrade", &[tabla]);
    let a = buscar_actualizaciones(&r, Gestor::Dnf, &mut |_| {}).unwrap();
    assert_eq!((a.cambios[0].actual.as_str(), a.cambios[0].nueva.as_str()), ("5.1-1", "5.2-1"));
    assert_eq!(a.quitados, ["viejo"]);

    // Sin novedades no hace falta simular.
    let r = Doble::nuevo()
        .con("LC_ALL=C dnf -q --refresh check-update", &[bien("")])
        .con("LC_ALL=C rpm -qa", &[bien("bash\t5.1-1\tx86_64\n")]);
    assert!(!buscar_actualizaciones(&r, Gestor::Dnf, &mut |_| {}).unwrap().hay());
    assert!(r.pedidos.borrow().iter().all(|p| !p.comando.contains("--assumeno")));

    let r = Doble::nuevo()
        .con("LC_ALL=C dnf -q --refresh check-update", &[mal("Error: sin red\n", 1)])
        .con("LC_ALL=C rpm -qa", &[bien("bash\t5.1-1\tx86_64\n")]);
    assert_eq!(buscar_actualizaciones(&r, Gestor::Dnf, &mut |_| {}).unwrap_err(), ErrorOperacion::fallo("Error: sin red"));
}

#[test]
fn actualizar_corre_como_root_y_avisa_del_reinicio() {
    let r = apt_con_actualizaciones();
    let mut a = buscar_actualizaciones(&r, Gestor::Apt, &mut |_| {}).unwrap();
    r.pedidos.borrow_mut().clear();
    let fin = actualizar(&r, &a, &mut |_| {}).unwrap();
    assert!(fin.ok && fin.encabezado.starts_with("Reinicie el servidor"));
    assert!(fin.estado.starts_with("Actualización de paquetes: terminada correctamente. Reinicie"));
    assert_eq!(r.como_root(), [Gestor::Apt.cmd_actualizar()]);

    a.impedimento = Some("conflicto".into());
    r.pedidos.borrow_mut().clear();
    assert!(matches!(actualizar(&r, &a, &mut |_| {}), Err(ErrorOperacion::Validacion(_))));
    assert!(r.pedidos.borrow().is_empty());
}
