use super::*;

fn deteccion(os_release: &str, binarios: &[&str]) -> Option<Gestor> {
    detectar(&format!("{os_release}\n{MARCA_BINARIOS}\n{}\n", binarios.join("\n")))
}

fn p(nombre: &str, version: &str, estado: Estado, origen: &str) -> Paquete {
    Paquete { nombre: nombre.into(), version: version.into(), estado, origen: origen.into() }
}

fn nombres(paquetes: &[Paquete]) -> Vec<&str> {
    paquetes.iter().map(|p| p.nombre.as_str()).collect()
}

#[test]
fn el_gestor_sale_de_la_distribucion_y_si_no_de_los_binarios() {
    assert_eq!(deteccion("ID=ubuntu\nID_LIKE=debian", &["apt-get"]), Some(Gestor::Apt));
    assert_eq!(deteccion("ID=\"rocky\"", &["dnf", "yum"]), Some(Gestor::Dnf));
    assert_eq!(deteccion("ID='centos'", &["yum"]), Some(Gestor::Yum));
    assert_eq!(deteccion("ID=desconocida\nID_LIKE=\"otra arch\"", &["pacman"]), Some(Gestor::Pacman));
    assert_eq!(deteccion("ID=desconocida", &["pacman"]), Some(Gestor::Pacman));
    assert_eq!(deteccion("ID=debian", &["dnf"]), Some(Gestor::Dnf));
    assert_eq!(deteccion("", &["apt-get", "pacman"]), Some(Gestor::Apt));
    assert_eq!(deteccion("ID=ubuntu", &[]), None);
    assert_eq!(detectar(""), None);
}

#[test]
fn paquetes_criticos() {
    for nombre in ["openssh-server", "libc6:i386", "linux-image-6.1.0-amd64", "kernel-core", "sudo", "grub-pc-bin"] {
        assert!(es_critico(nombre), "{nombre}");
    }
    for nombre in ["hello", "libcurl4", "kernelshark", "linux-libc-dev"] {
        assert!(!es_critico(nombre), "{nombre}");
    }
}

#[test]
fn nombres_que_pueden_ir_a_un_comando() {
    for nombre in ["hello", "libc6:i386", "g++", "lib32-glibc", "python3.11"] {
        assert!(nombre_valido(nombre), "{nombre}");
    }
    for nombre in ["", "-rf", "--purge", "a b", "a\tb", "a\u{7}b"] {
        assert!(!nombre_valido(nombre), "{nombre:?}");
    }
}

#[test]
fn etiquetas_y_purga() {
    assert_eq!(Gestor::Apt.etiqueta(), "apt (Debian y derivados)");
    assert_eq!(Gestor::Dnf.etiqueta(), "dnf (RedHat y derivados)");
    assert_eq!(Gestor::Yum.etiqueta(), "yum (RedHat y derivados)");
    assert_eq!(Gestor::Pacman.etiqueta(), "pacman (Arch y derivados)");
    assert_eq!(Gestor::Apt.etiqueta_origen(), "Arquitectura");
    assert_eq!(Gestor::Dnf.etiqueta_origen(), "Repositorio");
    assert!(Gestor::Apt.soporta_purga() && Gestor::Pacman.soporta_purga());
    assert!(!Gestor::Dnf.soporta_purga() && !Gestor::Yum.soporta_purga());
    assert!(Gestor::Yum.aviso_purga().starts_with("RPM no tiene una operación equivalente a purgar."));
    assert_eq!(Estado::SoloConfig.texto(), "Solo configuración");
}

#[test]
fn apt_comandos() {
    let g = Gestor::Apt;
    assert_eq!(
        g.cmds_instalados(),
        [r"LC_ALL=C dpkg-query -W -f='${db:Status-Abbrev}\t${binary:Package}\t${Version}\t${Architecture}\n'"]
    );
    assert_eq!(g.cmds_disponibles(), [CMD_DISPONIBLES_APT, "LC_ALL=C apt-cache pkgnames"]);
    assert_eq!(
        g.cmd_detalle("hello"),
        "LC_ALL=C apt-cache show --no-all-versions hello 2>/dev/null || LC_ALL=C dpkg-query -s hello"
    );
    assert_eq!(g.cmd_instalar("g++"), "DEBIAN_FRONTEND=noninteractive LC_ALL=C apt-get install -y -q g++");
    assert_eq!(g.cmd_desinstalar("x", false), "DEBIAN_FRONTEND=noninteractive LC_ALL=C apt-get remove -y -q x");
    assert_eq!(g.cmd_desinstalar("x", true), "DEBIAN_FRONTEND=noninteractive LC_ALL=C apt-get purge -y -q x");
    assert_eq!(g.cmd_simular("x", false).unwrap(), "LC_ALL=C apt-get -s remove x");
    assert_eq!(g.cmd_simular("x", true).unwrap(), "LC_ALL=C apt-get -s purge x");
    // Lo que no es seguro va citado.
    assert_eq!(g.cmd_instalar("a'b;c"), "DEBIAN_FRONTEND=noninteractive LC_ALL=C apt-get install -y -q 'a'\"'\"'b;c'");
}

#[test]
fn apt_lecturas() {
    let g = Gestor::Apt;
    let instalados =
        g.leer_instalados("ii \thello\t2.10\tamd64\nrc \tviejo\t1.0\tamd64\niU \tmedio\t1\tamd64\ncorta\nii \t-x\t1\tall\n");
    assert_eq!(
        instalados,
        [p("hello", "2.10", Estado::Instalado, "amd64"), p("viejo", "", Estado::SoloConfig, "amd64")]
    );
    assert_eq!(nombres(&g.leer_disponibles("a\n\n-x\n b \nc d\n")), ["a", "b"]);
    let completos = g.leer_disponibles("hello\t2.10-3\tamd64\nsolo\n");
    assert_eq!(completos[0].celdas(), ["hello", "2.10-3", "Disponible", "amd64"]);
    assert_eq!(completos[1].celdas(), ["solo", "", "Disponible", ""]);
    assert_eq!(
        g.leer_simulacion("Reading package lists...\nRemv hello [2.10]\nPurg otro\nInst no [1]\nRemv -x\n"),
        ["hello", "otro"]
    );
}

#[test]
fn dnf_y_yum() {
    let g = Gestor::Dnf;
    assert_eq!(g.cmds_instalados(), [r"LC_ALL=C rpm -qa --qf '%{NAME}\t%{VERSION}-%{RELEASE}\t%{ARCH}\n'"]);
    assert_eq!(
        g.cmds_disponibles(),
        [
            r"LC_ALL=C dnf -q --cacheonly repoquery --available --qf '%{name}\t%{version}-%{release}\t%{reponame}'",
            r"LC_ALL=C dnf -q repoquery --available --qf '%{name}\t%{version}-%{release}\t%{reponame}'",
            "LC_ALL=C dnf -q list available",
        ]
    );
    assert_eq!(g.leer_instalados("bash\t5.1-2\tx86_64\n\t1\tx\ncorta\n"), [p("bash", "5.1-2", Estado::Instalado, "")]);
    assert_eq!(
        g.leer_disponibles("hello\t2.12-1\tappstream\nAvailable Packages\nbash.x86_64   5.1-2   baseos\nsinpunto 1 r\n\n"),
        [p("hello", "2.12-1", Estado::Disponible, "appstream"), p("bash", "5.1-2", Estado::Disponible, "baseos")]
    );
    assert_eq!(
        g.cmd_detalle("bash"),
        "LC_ALL=C dnf -q --cacheonly info bash 2>/dev/null || LC_ALL=C dnf -q info bash"
    );
    assert_eq!(g.cmd_instalar("bash"), "LC_ALL=C dnf install -y bash");
    assert_eq!(g.cmd_desinstalar("x", true), "LC_ALL=C dnf remove -y x");
    assert_eq!(g.cmd_simular("x", false), None);

    let y = Gestor::Yum;
    assert_eq!(
        y.cmds_disponibles(),
        ["LC_ALL=C yum -q --cacheonly list available", "LC_ALL=C yum -q list available"]
    );
    assert_eq!(y.cmd_instalar("bash"), "LC_ALL=C yum install -y bash");
    assert_eq!(y.cmd_simular("x", true), None);
}

#[test]
fn pacman() {
    let g = Gestor::Pacman;
    assert_eq!(g.cmds_instalados(), ["LC_ALL=C pacman -Q"]);
    assert_eq!(g.cmds_disponibles(), ["LC_ALL=C pacman -Sl"]);
    assert_eq!(g.leer_instalados("bash 5.2-1\nsola\n"), [p("bash", "5.2-1", Estado::Instalado, "")]);
    assert_eq!(
        g.leer_disponibles("core bash 5.2-1 [installed]\nextra hello 2.12-1\ncorta x\n"),
        [p("bash", "5.2-1", Estado::Instalado, "core"), p("hello", "2.12-1", Estado::Disponible, "extra")]
    );
    assert_eq!(g.cmd_detalle("x"), "LC_ALL=C pacman -Qi x 2>/dev/null || LC_ALL=C pacman -Si x");
    assert_eq!(g.cmd_instalar("x"), "LC_ALL=C pacman -S --noconfirm x");
    assert_eq!(g.cmd_desinstalar("x", false), "LC_ALL=C pacman -R --noconfirm x");
    assert_eq!(g.cmd_desinstalar("x", true), "LC_ALL=C pacman -Rns --noconfirm x");
    assert_eq!(g.cmd_simular("x", false).unwrap(), "LC_ALL=C pacman -R --print --print-format '%n' x");
    assert_eq!(g.cmd_simular("x", true).unwrap(), "LC_ALL=C pacman -Rns --print --print-format '%n' x");
    assert_eq!(g.leer_simulacion("hello\n\n libx \n"), ["hello", "libx"]);
}

#[test]
fn combinar_deja_una_entrada_por_paquete() {
    let instalados = vec![p("Zeta", "1", Estado::Instalado, ""), p("bash", "5", Estado::Instalado, "amd64")];
    let disponibles = vec![
        p("zeta", "", Estado::Disponible, ""),
        p("Zeta", "2", Estado::Disponible, "extra"),
        p("bash", "6", Estado::Disponible, "core"),
        p("abc", "", Estado::Disponible, ""),
    ];
    assert_eq!(
        combinar(instalados, disponibles),
        [
            p("abc", "", Estado::Disponible, ""),
            p("bash", "5", Estado::Instalado, "amd64"),
            p("Zeta", "1", Estado::Instalado, "extra"),
            p("zeta", "", Estado::Disponible, ""),
        ]
    );
}

#[test]
fn campos_con_continuaciones() {
    let apt = "Package: hello\nDescription-en: example package\n The GNU hello program\n produces a greeting.\n .\n Second paragraph.\nMD5sum: abc\nFilename: pool/h.deb\n";
    assert_eq!(
        Gestor::Apt.leer_detalle(apt),
        [
            ("Package".to_owned(), "hello".to_owned()),
            (
                "Description-en".to_owned(),
                "example package The GNU hello program produces a greeting.\nSecond paragraph.".to_owned()
            ),
        ]
    );
    let dnf = "Name         : bash\nDescription  : The GNU Bourne Again shell\n             : is a shell.\nsuelta\n\nPackager     : alguien\n";
    assert_eq!(
        Gestor::Dnf.leer_detalle(dnf),
        [
            ("Name".to_owned(), "bash".to_owned()),
            ("Description".to_owned(), "The GNU Bourne Again shell is a shell. suelta".to_owned()),
        ]
    );
    assert_eq!(leer_campos("URL: https://x.org/a:b\n"), [("URL".to_owned(), "https://x.org/a:b".to_owned())]);
    assert_eq!(leer_campos("  huérfana\n"), []);
}

#[test]
fn las_celdas_de_la_tabla() {
    assert_eq!(p("hello", "2.10", Estado::Instalado, "amd64").celdas(), ["hello", "2.10", "Instalado", "amd64"]);
}
