use super::*;

pub(crate) const PASSWD: &str = "root:x:0:0:root:/root:/bin/bash\n\
ana:x:1500:100:Ana Pérez,,,:/home/ana:/bin/bash\n\
corta:x:1\n\
+::::::\n\
eva:x:1501:1501::/home/eva:/bin/sh\n\
ana:x:9999:9999:repetida:/x:/y\n\
:x:5:5::/:/bin/sh\n";

pub(crate) const GROUP: &str = "root:x:0:\n\
users:x:100:\n\
adm:x:4:ana,eva\n\
sudo:x:27:ana\n\
eva:x:1501:\n\
mal:x\n\
adm:x:4444:otro\n";

fn cuentas() -> Cuentas {
    Cuentas { usuarios: leer_usuarios(PASSWD), grupos: leer_grupos(GROUP) }
}

#[test]
fn lee_una_fila_por_cuenta_y_se_salta_lo_roto() {
    let usuarios = leer_usuarios(PASSWD);
    assert_eq!(usuarios.iter().map(|u| u.nombre.as_str()).collect::<Vec<_>>(), ["root", "ana", "eva"]);
    let ana = &usuarios[1];
    assert_eq!(ana.celdas(), ["ana", "1500", "100", "/home/ana", "/bin/bash"].map(str::to_owned));
    assert_eq!(ana.comentario, "Ana Pérez,,,");
}

#[test]
fn lee_los_grupos_con_sus_miembros() {
    let grupos = leer_grupos(GROUP);
    assert_eq!(grupos.iter().map(|g| g.nombre.as_str()).collect::<Vec<_>>(), ["root", "users", "adm", "sudo", "eva"]);
    assert_eq!(grupos[2].miembros, ["ana", "eva"]);
    assert_eq!(grupos[2].celdas(), ["adm", "4", "ana, eva"].map(str::to_owned));
    assert!(grupos[1].miembros.is_empty());
}

#[test]
fn consultas_sobre_las_cuentas() {
    let c = cuentas();
    assert_eq!(c.nombres_usuarios(), ["root", "ana", "eva"]);
    assert_eq!(c.nombres_grupos(), ["root", "users", "adm", "sudo", "eva"]);
    assert_eq!(c.nombre_grupo("100"), "users");
    assert_eq!(c.nombre_grupo("999"), "999");
    assert_eq!(c.secundarios("ana"), ["adm", "sudo"]);
    assert_eq!(c.primario_de("1501"), ["eva"]);
    assert!(c.usuario("nadie").is_none() && c.grupo("nadie").is_none());
}

#[test]
fn valores_para_precargar_los_formularios() {
    let c = cuentas();
    let ana = c.valores_usuario("ana").unwrap();
    let esperado = [
        ("comment", "Ana Pérez,,,"),
        ("expire", ""),
        ("group", "users"),
        ("groups", "adm,sudo"),
        ("home", "/home/ana"),
        ("newname", ""),
        ("shell", "/bin/bash"),
        ("uid", "1500"),
        ("username", "ana"),
    ];
    assert_eq!(ana.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>(), esperado);
    assert_eq!(c.valores_usuario("nadie"), None);
    let adm = c.valores_grupo("adm").unwrap();
    let esperado = [("gid", "4"), ("groupname", "adm"), ("members", "ana,eva"), ("newname", "")];
    assert_eq!(adm.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>(), esperado);
    assert_eq!(c.valores_grupo("nadie"), None);
}

#[test]
fn avisos_antes_de_eliminar_un_usuario() {
    let c = cuentas();
    assert_eq!(c.aviso_eliminar_usuario("eva", Some("ana")).unwrap(), "¿Eliminar el usuario 'eva'?\n\nEsta acción no se puede deshacer.");
    assert_eq!(
        c.aviso_eliminar_usuario("root", Some("root")).unwrap(),
        "¿Eliminar el usuario 'root'?\n\nEsta acción no se puede deshacer.\n\nATENCIÓN: es una cuenta con UID 0 (root)."
    );
    assert_eq!(
        c.aviso_eliminar_usuario("ana", Some("ana")).unwrap(),
        "¿Eliminar el usuario 'ana'?\n\nEsta acción no se puede deshacer.\n\nATENCIÓN: es la cuenta con la que está conectado."
    );
    assert_eq!(c.aviso_eliminar_usuario("ana", None).unwrap(), "¿Eliminar el usuario 'ana'?\n\nEsta acción no se puede deshacer.");
    assert_eq!(c.aviso_eliminar_usuario("nadie", None), None);
}

#[test]
fn avisos_antes_de_eliminar_un_grupo() {
    let c = cuentas();
    assert_eq!(c.aviso_eliminar_grupo("users").unwrap(), "¿Eliminar el grupo 'users'?\n\nEsta acción no se puede deshacer.\n\nATENCIÓN: es el grupo primario de: ana.\nNo se podrá eliminar mientras esas cuentas existan.");
    assert_eq!(
        c.aviso_eliminar_grupo("adm").unwrap(),
        "¿Eliminar el grupo 'adm'?\n\nEsta acción no se puede deshacer.\n\nEl grupo tiene estos miembros: ana, eva"
    );
    assert_eq!(c.aviso_eliminar_grupo("sudo").unwrap(), "¿Eliminar el grupo 'sudo'?\n\nEsta acción no se puede deshacer.\n\nEl grupo tiene estos miembros: ana");
    assert_eq!(c.aviso_eliminar_grupo("nadie"), None);
}

#[test]
fn comandos_y_textos() {
    assert_eq!(comando_eliminar_usuario("ana", true), "userdel -r -- ana");
    assert_eq!(comando_eliminar_usuario("a b", false), "userdel -- 'a b'");
    assert_eq!(comando_eliminar_grupo("web"), "groupdel -- web");
    assert_eq!(comando_miembros("web", &["ana".to_owned(), "eva".to_owned()]), "gpasswd -M ana,eva web");
    assert_eq!(comando_miembros("web", &[]), "gpasswd -M '' web");
    assert_eq!(entrada_clave("ana", "se:cre ta"), "ana:se:cre ta\n");
    assert_eq!(texto_cantidad(3, 2), "3 usuarios y 2 grupos.");
    assert_eq!(no_existe(Clase::Usuario, "ana"), "El usuario 'ana' ya no existe");
    assert_eq!(no_existe(Clase::Grupo, "web"), "El grupo 'web' ya no existe");
}
