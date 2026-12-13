use super::*;

fn v(pares: &[(&str, &str)]) -> Valores {
    pares.iter().map(|(clave, valor)| ((*clave).to_owned(), (*valor).to_owned())).collect()
}

fn t(textos: &[&str]) -> Vec<String> {
    textos.iter().map(|texto| (*texto).to_owned()).collect()
}

fn datos(tipo: Tipo, valores: &[(&str, &str)]) -> Datos {
    Datos { tipo, valores: v(valores), banderas: vec![], primario: String::new(), secundarios: vec![], miembros: vec![] }
}

fn ana() -> Valores {
    v(&[
        ("username", "ana"),
        ("newname", ""),
        ("uid", "1500"),
        ("group", "users"),
        ("groups", "adm,sudo"),
        ("home", "/home/ana"),
        ("shell", "/bin/bash"),
        ("comment", ""),
        ("expire", ""),
    ])
}

/// Lo que manda el formulario de modificar sin tocar nada.
fn ana_sin_cambios() -> Datos {
    let mut d = datos(Tipo::UsuarioModificar, &[]);
    d.valores = ana();
    d.primario = "users".into();
    d.secundarios = t(&["adm", "sudo"]);
    d
}

fn web() -> Valores {
    v(&[("groupname", "web"), ("newname", ""), ("gid", "2000"), ("members", "ana,eva")])
}

fn web_sin_cambios() -> Datos {
    let mut d = datos(Tipo::GrupoModificar, &[]);
    d.valores = web();
    d.miembros = t(&["ana", "eva"]);
    d
}

fn error(datos: &Datos, inicial: &Valores) -> Option<String> {
    armar(datos, inicial, "", "").1
}

#[test]
fn nombres_validos_y_no() {
    for nombre in ["ana", "_x", "a-b_1", "maquina$"] {
        assert!(nombre_valido(nombre), "{nombre}");
    }
    for nombre in ["", "Ana", "1a", "a b", "a$b", "-a", "ñ", "$"] {
        assert!(!nombre_valido(nombre), "{nombre}");
    }
}

#[test]
fn las_banderas_van_en_el_orden_del_formulario_y_sin_incompatibles() {
    let f = Tipo::UsuarioNuevo.formulario();
    assert_eq!(normalizar_banderas(f, &t(&["-U", "-m", "-r"])), ["-m", "-r", "-U"]);
    // Con las dos marcadas gana la segunda del formulario, como en el original.
    assert_eq!(normalizar_banderas(f, &t(&["-M", "-m"])), ["-M"]);
    assert_eq!(normalizar_banderas(f, &t(&["-z"])), Vec::<&str>::new());
    assert_eq!(bloqueadas(f, &t(&["-m"])), ["-M"]);
    assert_eq!(bloqueadas(f, &t(&["-m", "-N"])), ["-M", "-U"]);
    assert_eq!(bloqueadas(f, &[]), Vec::<&str>::new());
}

#[test]
fn alta_de_usuario_arma_el_comando_con_lo_escrito() {
    let mut d = datos(
        Tipo::UsuarioNuevo,
        &[("username", " ana "), ("uid", "1500"), ("home", "/home/a b"), ("comment", "Ana 'la' jefa")],
    );
    d.banderas = t(&["-m"]);
    d.primario = "users".into();
    d.secundarios = t(&["sudo", "adm"]);
    let (comando, error) = armar(&d, &Valores::new(), "x", "x");
    assert_eq!(comando, "useradd -m -u 1500 -d '/home/a b' -c 'Ana '\"'\"'la'\"'\"' jefa' -g users -G adm,sudo ana");
    assert_eq!(error, None);
}

#[test]
fn alta_de_usuario_dice_lo_que_falta() {
    let nuevo = |valores: &[(&str, &str)]| datos(Tipo::UsuarioNuevo, valores);
    assert_eq!(error(&nuevo(&[]), &Valores::new()).unwrap(), "El nombre de usuario es obligatorio");
    assert_eq!(error(&nuevo(&[("username", "Ana")]), &Valores::new()).unwrap(), INVALIDO_USUARIO);
    assert_eq!(
        error(&nuevo(&[("username", "ana"), ("uid", "12a")]), &Valores::new()).unwrap(),
        "El UID debe ser un número entero"
    );
    let d = nuevo(&[("username", "ana")]);
    assert_eq!(armar(&d, &Valores::new(), "uno", "otro").1.unwrap(), "Las contraseñas no coinciden");
    assert_eq!(armar(&d, &Valores::new(), "a\nroot:x", "a\nroot:x").1.unwrap(), CLAVE_CON_SALTO);
    assert_eq!(armar(&d, &Valores::new(), "a\rb", "a\rb").1.unwrap(), CLAVE_CON_SALTO);
    let mut d = nuevo(&[("username", "ana")]);
    d.banderas = t(&["-U"]);
    d.primario = "users".into();
    assert_eq!(
        error(&d, &Valores::new()).unwrap(),
        "No marque un grupo primario si pidió crear un grupo con el mismo nombre del usuario (-U)"
    );
    assert_eq!(armar(&d, &Valores::new(), "", "").0, "useradd -U -g users ana");
}

#[test]
fn modificar_sin_cambios_no_tiene_nada_que_aplicar() {
    let d = ana_sin_cambios();
    assert_eq!(armar(&d, &ana(), "", ""), ("usermod ana".to_owned(), Some("No hay ningún cambio que aplicar".to_owned())));
    assert!(sin_parametros(&d, &ana()));
    // Solo la contraseña: nada para usermod, y sin error.
    assert_eq!(armar(&d, &ana(), "nueva", "nueva").1, None);
    // Los mismos secundarios en otro orden no son un cambio.
    let mut d = ana_sin_cambios();
    d.secundarios = t(&["sudo", "adm"]);
    assert!(sin_parametros(&d, &ana()));
}

#[test]
fn modificar_solo_manda_lo_que_cambio() {
    let mut d = ana_sin_cambios();
    d.valores.insert("shell".into(), "/bin/zsh".into());
    assert_eq!(armar(&d, &ana(), "", ""), ("usermod -s /bin/zsh ana".to_owned(), None));
    assert!(!sin_parametros(&d, &ana()));

    let mut d = ana_sin_cambios();
    d.secundarios.clear();
    assert_eq!(armar(&d, &ana(), "", ""), ("usermod -G '' ana".to_owned(), None));

    let mut d = ana_sin_cambios();
    d.primario = "staff".into();
    d.secundarios.push("web".into());
    assert_eq!(armar(&d, &ana(), "", ""), ("usermod -g staff -G adm,sudo,web ana".to_owned(), None));

    let mut d = ana_sin_cambios();
    d.valores.insert("newname".into(), "eva".into());
    assert_eq!(armar(&d, &ana(), "", ""), ("usermod -l eva ana".to_owned(), None));
    assert_eq!(nombre_final(&d.valores, "username"), "eva");
    assert_eq!(nombre_final(&ana(), "username"), "ana");

    let mut d = ana_sin_cambios();
    d.valores.insert("newname".into(), "Mal".into());
    assert_eq!(error(&d, &ana()).unwrap(), INVALIDO_USUARIO);
}

#[test]
fn modificar_avisa_de_las_opciones_que_dependen_de_otras() {
    let mut d = ana_sin_cambios();
    d.banderas = t(&["-a"]);
    assert_eq!(
        error(&d, &ana()).unwrap(),
        "La opción -a solo se puede usar junto con un cambio de grupos secundarios"
    );
    d.secundarios.clear();
    assert_eq!(
        error(&d, &ana()).unwrap(),
        "Marque al menos un grupo secundario: con -a y ninguno marcado no se agrega nada"
    );
    d.secundarios = t(&["web"]);
    assert_eq!(armar(&d, &ana(), "", ""), ("usermod -a -G web ana".to_owned(), None));

    let mut d = ana_sin_cambios();
    d.banderas = t(&["-m"]);
    assert_eq!(
        error(&d, &ana()).unwrap(),
        "La opción -m solo se puede usar junto con un cambio de directorio personal"
    );
    d.valores.insert("home".into(), "/srv/ana".into());
    assert_eq!(armar(&d, &ana(), "", ""), ("usermod -m -d /srv/ana ana".to_owned(), None));
    // Un comentario que parece una opción no cuenta como cambio de grupos.
    let mut d = ana_sin_cambios();
    d.banderas = t(&["-a"]);
    d.valores.insert("comment".into(), "-G".into());
    assert!(error(&d, &ana()).unwrap().starts_with("La opción -a"));
}

#[test]
fn una_cuenta_que_ya_existe_se_modifica_aunque_su_nombre_no_sirva_para_una_nueva() {
    let inicial = v(&[("username", "Debian-exim"), ("shell", "/bin/sh"), ("group", "Debian-exim")]);
    let mut d = datos(Tipo::UsuarioModificar, &[("username", "Debian-exim"), ("shell", "/bin/false")]);
    d.primario = "Debian-exim".into();
    assert_eq!(armar(&d, &inicial, "", ""), ("usermod -s /bin/false Debian-exim".to_owned(), None));
    let d = datos(Tipo::UsuarioModificar, &[("username", "-x"), ("shell", "/bin/false")]);
    assert_eq!(error(&d, &v(&[("username", "-x")])).unwrap(), INVALIDO_USUARIO);
    let d = datos(Tipo::UsuarioModificar, &[("shell", "/bin/false")]);
    assert_eq!(error(&d, &Valores::new()).unwrap(), "No hay ningún usuario seleccionado");
}

#[test]
fn alta_de_grupo() {
    let mut d = datos(Tipo::GrupoNuevo, &[("groupname", "web"), ("gid", "2000")]);
    d.banderas = t(&["-r"]);
    d.miembros = t(&["ana"]);
    assert_eq!(armar(&d, &Valores::new(), "", ""), ("groupadd -r -g 2000 web".to_owned(), None));
    let nuevo = |valores: &[(&str, &str)]| datos(Tipo::GrupoNuevo, valores);
    assert_eq!(error(&nuevo(&[]), &Valores::new()).unwrap(), "El nombre del grupo es obligatorio");
    assert_eq!(error(&nuevo(&[("groupname", "Web")]), &Valores::new()).unwrap(), INVALIDO_GRUPO);
    assert_eq!(
        error(&nuevo(&[("groupname", "web"), ("gid", "x")]), &Valores::new()).unwrap(),
        "El GID debe ser un número entero"
    );
    // Los dígitos que no son ASCII no valen.
    assert!(error(&nuevo(&[("groupname", "web"), ("gid", "٣")]), &Valores::new()).is_some());
}

#[test]
fn modificar_grupo() {
    let d = web_sin_cambios();
    assert_eq!(armar(&d, &web(), "", ""), ("groupmod web".to_owned(), Some("No hay ningún cambio que aplicar".to_owned())));

    let mut d = web_sin_cambios();
    d.miembros = t(&["eva"]);
    assert_eq!(error(&d, &web()), None);
    assert!(sin_parametros(&d, &web()));

    let mut d = web_sin_cambios();
    d.miembros = t(&["eva", "ana"]);
    assert_eq!(error(&d, &web()).unwrap(), "No hay ningún cambio que aplicar");

    let mut d = web_sin_cambios();
    d.valores.insert("newname".into(), "nuevo".into());
    d.valores.insert("gid".into(), "2001".into());
    d.banderas = t(&["-o"]);
    assert_eq!(armar(&d, &web(), "", ""), ("groupmod -o -n nuevo -g 2001 web".to_owned(), None));
    assert!(!sin_parametros(&d, &web()));

    let mut d = web_sin_cambios();
    d.valores.insert("newname".into(), "Mal".into());
    assert_eq!(error(&d, &web()).unwrap(), INVALIDO_GRUPO);
    assert_eq!(error(&datos(Tipo::GrupoModificar, &[]), &Valores::new()).unwrap(), "No hay ningún grupo seleccionado");
}

#[test]
fn separar_quita_espacios_y_vacios() {
    assert_eq!(separar("a, b,,c "), ["a", "b", "c"]);
    assert_eq!(separar(""), Vec::<String>::new());
}

#[test]
fn los_formularios_son_los_del_original() {
    let f = Tipo::UsuarioNuevo.formulario();
    assert_eq!((f.titulo, f.comando, f.clave_nombre), ("Agregar usuario", "useradd", "username"));
    assert_eq!(f.banderas_iniciales, ["-m"]);
    assert_eq!(f.campos.iter().map(|c| c.clave).collect::<Vec<_>>(), ["username", "uid", "home", "shell", "comment", "expire"]);
    let f = Tipo::UsuarioModificar.formulario();
    assert_eq!((f.titulo, f.comando), ("Modificar usuario", "usermod"));
    assert_eq!(f.solo_lectura, ["username"]);
    assert_eq!(f.banderas.iter().map(|b| b.bandera).collect::<Vec<_>>(), ["-a", "-m", "-L", "-U", "-o"]);
    let f = Tipo::GrupoNuevo.formulario();
    assert_eq!((f.titulo, f.comando, f.clave_nombre), ("Agregar grupo", "groupadd", "groupname"));
    let f = Tipo::GrupoModificar.formulario();
    assert_eq!((f.titulo, f.comando), ("Modificar grupo", "groupmod"));
    assert!(Tipo::UsuarioNuevo.de_usuario() && !Tipo::UsuarioNuevo.modifica());
    assert!(!Tipo::GrupoModificar.de_usuario() && Tipo::GrupoModificar.modifica());
}

#[test]
fn bloquear_y_cambiar_la_clave_a_la_vez_no_se_puede() {
    let mut d = ana_sin_cambios();
    d.banderas = t(&["-L"]);
    assert_eq!(armar(&d, &ana(), "", "").1, None);
    assert_eq!(armar(&d, &ana(), "nueva", "nueva").1.unwrap(), BLOQUEO_CON_CLAVE);
    d.banderas = t(&["-U"]);
    assert_eq!(armar(&d, &ana(), "nueva", "nueva").1, None);
}
