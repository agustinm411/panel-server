use super::*;

fn r(stdout: &str, estado: i32) -> ResultadoComando {
    ResultadoComando::nuevo(stdout, "", estado)
}

fn c(nombre: &str, actual: &str, nueva: &str) -> Cambio {
    Cambio::nuevo(nombre, actual, nueva)
}

fn encontradas(gestor: Gestor, cambios: Vec<Cambio>) -> Actualizaciones {
    Actualizaciones {
        gestor,
        cambios,
        quitados: Vec::new(),
        kernel: Some(Kernel { en_uso: "6.8.0-45-generic".into(), reinicio: false }),
        avisos: Vec::new(),
        impedimento: None,
    }
}

#[test]
fn el_kernel_en_uso_y_el_reinicio_pendiente() {
    assert_eq!(leer_kernel("6.8.0-45\n"), Kernel { en_uso: "6.8.0-45".into(), reinicio: false });
    assert_eq!(leer_kernel("6.8.0-45\nreinicio\n"), Kernel { en_uso: "6.8.0-45".into(), reinicio: true });
    assert_eq!(leer_kernel(""), Kernel::default());
}

#[test]
fn que_paquetes_son_un_kernel() {
    for (gestor, nombre) in [
        (Gestor::Apt, "linux-image-6.8.0-49-generic"),
        (Gestor::Apt, "linux-image-amd64:amd64"),
        (Gestor::Apt, "proxmox-kernel-6.8"),
        (Gestor::Dnf, "kernel"),
        (Gestor::Dnf, "kernel-core"),
        (Gestor::Dnf, "kernel-uek-core"),
        (Gestor::Dnf, "kernel6.12"),
        (Gestor::Yum, "kernel"),
        (Gestor::Pacman, "linux"),
        (Gestor::Pacman, "linux-lts"),
        (Gestor::Pacman, "linux612"),
    ] {
        assert!(es_kernel(gestor, nombre), "{nombre}");
    }
    for (gestor, nombre) in [
        (Gestor::Apt, "linux-libc-dev"),
        (Gestor::Apt, "linux-headers-generic"),
        (Gestor::Dnf, "kernel-tools"),
        (Gestor::Dnf, "kernel-headers"),
        (Gestor::Dnf, "kernelshark"),
        (Gestor::Pacman, "linux-firmware"),
        (Gestor::Pacman, "linux-api-headers"),
    ] {
        assert!(!es_kernel(gestor, nombre), "{nombre}");
    }
}

#[test]
fn ordenes_de_cada_gestor() {
    assert_eq!(Gestor::Apt.cmd_refrescar(), Some("LC_ALL=C apt-get update -q"));
    assert!([Gestor::Dnf, Gestor::Yum, Gestor::Pacman].iter().all(|g| g.cmd_refrescar().is_none()));
    // `upgrade` a secas no instala kernels nuevos.
    assert_eq!(Gestor::Apt.cmd_buscar_actualizaciones(), "LC_ALL=C apt-get -s dist-upgrade");
    assert!(Gestor::Apt.cmd_actualizar().contains("apt-get dist-upgrade -y -q -o Dpkg::Options::=--force-confdef"));
    assert_eq!(Gestor::Dnf.cmd_actualizar(), "LC_ALL=C dnf upgrade -y");
    assert_eq!(Gestor::Pacman.cmd_actualizar(), "LC_ALL=C pacman -Syu --noconfirm");
    // Buscar en Arch no toca la base de datos del sistema.
    let buscar = Gestor::Pacman.cmd_buscar_actualizaciones();
    assert!(buscar.lines().filter(|l| l.starts_with("pacman -")).all(|l| l.contains("--dbpath \"$d\"")));
    assert!(buscar.contains(PENDIENTES) && buscar.contains(TRANSACCION));
}

#[test]
fn lee_la_simulacion_de_apt() {
    let salida = "Reading package lists...\n\
        Remv viejo [1.0]\n\
        Inst nginx [1.24.0-1] (1.24.0-2 Ubuntu:24.04/noble-updates, Ubuntu:24.04/noble-security [amd64]) []\n\
        Inst linux-image-6.8.0-49-generic (6.8.0-49.49 Ubuntu:24.04/noble-updates [amd64])\n\
        Conf nginx (1.24.0-2 Ubuntu:24.04/noble-updates [amd64])\n";
    let l = leer_apt(&r(salida, 0));
    assert_eq!(l.cambios, [c("nginx", "1.24.0-1", "1.24.0-2"), c("linux-image-6.8.0-49-generic", "", "6.8.0-49.49")]);
    assert_eq!(l.quitados, ["viejo"]);
    assert_eq!(l.impedimento, None);

    let roto = ResultadoComando::nuevo("Reading...\n", "E: Unmet dependencies\n", 100);
    assert_eq!(leer_apt(&roto).impedimento.as_deref(), Some("E: Unmet dependencies"));
    assert_eq!(leer_apt(&r("", 0)), Lectura::default());
}

const RPM: &str = "bash\t5.1.8-6\tx86_64\nkernel\t5.14.0-1\tx86_64\nkernel\t5.14.0-2\tx86_64\n";

#[test]
fn lee_check_update() {
    let salida = "\nbash.x86_64     5.1.8-9.el9     baseos\n\
        kernel.x86_64   5.14.0-3.el9    baseos\n\
        un-paquete-de-nombre-larguisimo.noarch\n\
        \x20               2.0-1.el9       appstream\n\
        Security: kernel-core-5.14 is an installed security update\n\
        Obsoleting Packages\n\
        nuevo.x86_64    1.0    baseos\n    antiguo.x86_64    0.9    @baseos\n";
    assert_eq!(
        leer_check_update(&r(salida, 100), RPM).unwrap(),
        [
            c("bash", "5.1.8-6", "5.1.8-9.el9"),
            c("kernel", "5.14.0-1 y 5.14.0-2", "5.14.0-3.el9"),
            c("un-paquete-de-nombre-larguisimo", "", "2.0-1.el9"),
        ]
    );
    assert_eq!(leer_check_update(&r("", 0), RPM).unwrap(), []);
    let error = ResultadoComando::nuevo("", "Error: sin red\n", 1);
    assert_eq!(leer_check_update(&error, RPM), Err("Error: sin red".into()));
}

#[test]
fn la_transaccion_de_dnf_agrega_lo_nuevo_y_lo_que_se_quita() {
    let salida = "Dependencies resolved.\n\
        ================\n Package   Arch   Version   Repository   Size\n================\n\
        Installing:\n kernel    x86_64   5.14.0-3.el9   baseos   1 M\n\
        Upgrading:\n bash      x86_64   5.1.8-9.el9    baseos   1 M\n\
        \x20    replacing  antiguo.x86_64 0.9-1\n\
        Installing dependencies:\n una-dependencia-de-nombre-larguisimo\n             x86_64   1.0-1   baseos   1 k\n\
        Removing:\n kernel    x86_64   5.14.0-1.el9   @baseos   1 M\n\n\
        Transaction Summary\n================\nInstall  2 Packages\nOperation aborted.\n";
    let previos = vec![c("bash", "5.1.8-6", "5.1.8-9.el9"), c("kernel", "5.14.0-1", "5.14.0-3.el9")];
    let l = leer_transaccion(&r(salida, 1), previos.clone());
    assert_eq!(l.cambios.len(), 3);
    assert_eq!(l.cambios[2], c("una-dependencia-de-nombre-larguisimo", "", "1.0-1"));
    assert_eq!(l.quitados, ["antiguo", "kernel"]);
    assert_eq!(l.impedimento, None);

    let error = ResultadoComando::nuevo("", "Error: Problem: conflicto\n", 1);
    assert_eq!(leer_transaccion(&error, previos).impedimento.as_deref(), Some("Error: Problem: conflicto"));
    assert_eq!(leer_transaccion(&r("Nothing to do.\n", 0), Vec::new()), Lectura::default());
}

#[test]
fn en_dnf_5_lo_reemplazado_por_su_version_nueva_no_se_quita() {
    let salida = "Package   Arch   Version   Repository   Size\n\
        Upgrading:\n bash    x86_64 5.2.37-1.fc41 updates 8.2 MiB\n   replacing bash x86_64 5.2.32-1.fc41 anaconda 8.2 MiB\n\n\
        Transaction Summary:\n Upgrading: 1 package\n";
    let l = leer_transaccion(&r(salida, 1), vec![c("bash", "5.2.32-1.fc41", "5.2.37-1.fc41")]);
    assert_eq!(l.cambios.len(), 1);
    assert!(l.quitados.is_empty());
}

#[test]
fn lee_la_busqueda_de_pacman() {
    let salida = "---pendientes---\nlinux 6.9.1-1 -> 6.9.3-1\nfijado 1-1 -> 2-1 [ignored]\n\
        ---transaccion---\nlinux 6.9.3-1\nlibnueva 1.0-1\n";
    let l = leer_pacman(&r(salida, 0)).unwrap();
    assert_eq!(l.cambios, [c("linux", "6.9.1-1", "6.9.3-1"), c("libnueva", "", "1.0-1")]);
    assert_eq!(l.impedimento, None);

    let error = ResultadoComando::nuevo("", "error: sin red\n", 1);
    assert_eq!(leer_pacman(&error), Err("error: sin red".into()));
    let conflicto = ResultadoComando::nuevo("---pendientes---\na 1 -> 2\n---transaccion---\n", "error: conflicto\n", 1);
    assert_eq!(leer_pacman(&conflicto).unwrap().impedimento.as_deref(), Some("error: conflicto"));
    assert_eq!(leer_pacman(&r("---pendientes---\n---transaccion---\n", 0)).unwrap(), Lectura::default());
}

#[test]
fn solo_se_avisa_de_los_repositorios_que_fallan() {
    let lineas = [
        "Hit:1 http://deb.debian.org stable InRelease",
        "W: http://x: Key is stored in legacy trusted.gpg keyring",
        "W: Failed to fetch http://y  Could not resolve",
        "W: Failed to fetch http://y  Could not resolve",
        "E: The repository 'http://z' is not signed.",
    ];
    assert_eq!(fallos_repositorio(lineas.into_iter()), [lineas[2], lineas[4]]);
}

#[test]
fn el_resultado_muestra_el_kernel_aparte() {
    let mut a = encontradas(
        Gestor::Apt,
        vec![c("nginx", "1.24.0-1", "1.24.0-2"), c("linux-image-6.8.0-49-generic", "", "6.8.0-49.49")],
    );
    a.quitados = vec!["viejo".into()];
    assert_eq!(a.resumen(), "Actualizaciones encontradas: 2 paquetes. Incluye un kernel nuevo.");
    assert_eq!(
        a.texto(),
        "Kernel en uso: 6.8.0-45-generic. Kernel nuevo:\n  linux-image-6.8.0-49-generic: se agrega, versión 6.8.0-49.49\n\n\
         Paquetes (1):\n  nginx: de 1.24.0-1 a 1.24.0-2\n\nSe quitan (1):\n  viejo"
    );
    assert!(a.se_puede() && a.trae_kernel());

    // En un contenedor el kernel no es suyo.
    a.kernel = None;
    assert!(!a.trae_kernel());
    assert_eq!(a.resumen(), "Actualizaciones encontradas: 2 paquetes.");
    assert!(a.texto().starts_with("Paquetes (2):"));
}

#[test]
fn sin_novedades_o_con_problemas_se_dice() {
    let mut a = encontradas(Gestor::Apt, Vec::new());
    assert!(!a.se_puede());
    assert_eq!(a.resumen(), "No hay actualizaciones disponibles.");
    assert_eq!(a.texto(), "Kernel en uso: 6.8.0-45-generic. No hay un kernel nuevo.");
    assert_eq!(a.sin_novedades(), "No hay actualizaciones disponibles.");
    a.kernel.as_mut().unwrap().reinicio = true;
    assert_eq!(a.sin_novedades(), "No hay actualizaciones disponibles.\n\nEl sistema tiene pendiente un reinicio.");
    assert!(a.texto().contains("El sistema ya tiene pendiente un reinicio."));
    a.avisos = vec!["W: Failed to fetch x".into()];
    assert_eq!(a.resumen(), "No se encontraron actualizaciones, pero la búsqueda no fue completa.");
    assert!(a.texto().starts_with("Avisos:\n  W: Failed to fetch x\n\n"));
    assert!(a.sin_novedades().contains("no fue completa.\n\nW: Failed to fetch x\n\n"));

    let mut a = encontradas(Gestor::Dnf, vec![c("bash", "1", "2")]);
    a.impedimento = Some("Error: conflicto".into());
    assert!(!a.se_puede());
    assert!(a.resumen().starts_with("El gestor no pudo calcular la actualización"));
    assert!(a.texto().starts_with("Lo que respondió el gestor:\n  Error: conflicto"));
}

#[test]
fn la_pregunta_avisa_de_lo_que_importa() {
    let mut a = encontradas(Gestor::Dnf, vec![c("bash", "1", "2")]);
    assert_eq!(
        a.pregunta(),
        "Actualizaciones encontradas: 1 paquete. No hay un kernel nuevo. ¿Desea actualizar todo?"
    );
    assert_eq!(a.detalle(), a.texto());
    // El kernel más viejo se va porque entra otro: no es para alarmarse.
    a.cambios.push(c("kernel-core", "1", "2"));
    a.quitados = vec!["kernel-core".into()];
    let mensaje = a.detalle();
    assert!(mensaje.contains("Se quita 1 paquete: kernel-core."));
    assert!(mensaje.contains("El programa no lo reinicia.") && !mensaje.contains("ATENCIÓN"));
    a.quitados.push("openssh-server".into());
    assert!(a.detalle().starts_with("ATENCIÓN: entre los que se quitan hay paquetes del sistema (openssh-server)"));
    a.cambios.push(c("nuevo", "", "1"));
    assert!(a.detalle().contains("De ellos, 1 se agrega al sistema."));
    assert!(encontradas(Gestor::Pacman, vec![c("a", "1", "2")]).detalle().contains("pacman no informa"));
}
