use nucleo::formularios_cuentas::{Datos, Tipo, Valores};
use nucleo::usuarios::Clase;
use zeroize::Zeroizing;

use super::super::doble::{Doble, bien, mal};
use super::*;
use crate::error::ErrorRemoto;

const PASSWD: &str = "root:x:0:0:root:/root:/bin/bash\n\
ana:x:1500:100:Ana:/home/ana:/bin/bash\n\
eva:x:1501:1501::/home/eva:/bin/sh\n";
const GROUP: &str = "root:x:0:\nusers:x:100:\nadm:x:4:ana,eva\nsudo:x:27:ana\neva:x:1501:\nweb:x:2000:ana,eva\n";

fn servidor() -> Doble {
    Doble::nuevo().con("getent passwd", &[bien(PASSWD)]).con("getent group", &[bien(GROUP)])
}

fn t(textos: &[&str]) -> Vec<String> {
    textos.iter().map(|texto| (*texto).to_owned()).collect()
}

fn solicitud(tipo: Tipo, valores: &[(&str, &str)], clave: &str) -> Solicitud {
    let valores: Valores = valores.iter().map(|(c, v)| ((*c).to_owned(), (*v).to_owned())).collect();
    Solicitud {
        datos: Datos { tipo, valores, banderas: vec![], primario: String::new(), secundarios: vec![], miembros: vec![] },
        clave: Zeroizing::new(clave.to_owned()),
        repetida: Zeroizing::new(clave.to_owned()),
    }
}

/// Lo que manda el formulario de modificar a ana sin tocar nada.
fn ana(clave: &str) -> Solicitud {
    let mut s = solicitud(
        Tipo::UsuarioModificar,
        &[("username", "ana"), ("uid", "1500"), ("home", "/home/ana"), ("shell", "/bin/bash"), ("comment", "Ana")],
        clave,
    );
    s.datos.primario = "users".into();
    s.datos.secundarios = t(&["adm", "sudo", "web"]);
    s
}

fn web() -> Solicitud {
    let mut s = solicitud(Tipo::GrupoModificar, &[("groupname", "web"), ("gid", "2000")], "");
    s.datos.miembros = t(&["ana", "eva"]);
    s
}

#[test]
fn listar_lee_usuarios_y_grupos_sin_root() {
    let r = servidor().sin_root();
    let cuentas = listar(&r).unwrap();
    assert_eq!(cuentas.nombres_usuarios(), ["root", "ana", "eva"]);
    assert_eq!(cuentas.grupos.len(), 6);
    let pedidos = r.pedidos.borrow();
    assert_eq!(pedidos[0].comando, "getent passwd 2>/dev/null || cat /etc/passwd");
    assert_eq!(pedidos[1].comando, "getent group 2>/dev/null || cat /etc/group");
    assert!(pedidos.iter().all(|p| !p.como_root && p.tiempo == TIEMPO));
}

#[test]
fn listar_dice_que_no_pudo_leer() {
    let r = Doble::nuevo().con("getent passwd", &[mal("cat: /etc/passwd: No such file\n", 1)]);
    assert_eq!(listar(&r).unwrap_err(), ErrorOperacion::fallo("cat: /etc/passwd: No such file"));
    let r = Doble::nuevo().con("getent passwd", &[bien(PASSWD)]).con("getent group", &[mal("", 2)]);
    assert_eq!(listar(&r).unwrap_err(), ErrorOperacion::fallo("No se pudo leer group (código 2)"));
}

#[test]
fn inicial_da_los_valores_del_servidor_y_lo_que_se_puede_marcar() {
    let r = servidor();
    let inicial_ana = inicial(&r, Clase::Usuario, "ana").unwrap();
    assert_eq!(inicial_ana.valores["groups"], "adm,sudo,web");
    assert_eq!(inicial_ana.disponibles, ["root", "users", "adm", "sudo", "eva", "web"]);
    let inicial_web = inicial(&r, Clase::Grupo, "web").unwrap();
    assert_eq!(inicial_web.valores["members"], "ana,eva");
    assert_eq!(inicial_web.disponibles, ["root", "ana", "eva"]);
    assert_eq!(
        inicial(&r, Clase::Usuario, "nadie").unwrap_err(),
        ErrorOperacion::NoExiste("El usuario 'nadie' ya no existe".into())
    );
    assert_eq!(
        inicial(&r, Clase::Grupo, "nadie").unwrap_err(),
        ErrorOperacion::NoExiste("El grupo 'nadie' ya no existe".into())
    );
}

#[test]
fn alta_de_usuario_con_la_clave_por_la_entrada() {
    let r = servidor();
    let mut s = solicitud(Tipo::UsuarioNuevo, &[("username", "luis"), ("shell", "/bin/bash")], "se:creta 1");
    s.datos.banderas = t(&["-m"]);
    s.datos.secundarios = t(&["web"]);
    assert_eq!(aplicar(&r, &s).unwrap(), Fin::Hecho("Usuario 'luis' creado correctamente".into()));
    assert_eq!(r.como_root(), ["useradd -m -s /bin/bash -G web luis", "chpasswd"]);
    assert_eq!(r.pedido("chpasswd").entrada.as_deref(), Some("luis:se:creta 1\n"));
    assert_eq!(r.pedido("useradd").entrada, None);
    assert!(r.pedidos.borrow().iter().all(|p| !p.comando.contains("creta")));
}

#[test]
fn alta_sin_clave_no_llama_a_chpasswd() {
    let r = servidor();
    let s = solicitud(Tipo::UsuarioNuevo, &[("username", "luis")], "");
    aplicar(&r, &s).unwrap();
    assert_eq!(r.como_root(), ["useradd luis"]);
}

#[test]
fn sin_root_se_pide_elevar_antes_de_nada() {
    let r = servidor().sin_root();
    let s = solicitud(Tipo::UsuarioNuevo, &[("username", "luis")], "");
    assert_eq!(aplicar(&r, &s).unwrap_err(), ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot));
    assert_eq!(eliminar(&r, Clase::Usuario, "ana", false).unwrap_err(), ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot));
    assert!(r.pedidos.borrow().is_empty());
}

#[test]
fn lo_que_no_valida_no_se_ejecuta() {
    let r = servidor();
    let s = solicitud(Tipo::UsuarioNuevo, &[("username", "Luis")], "");
    assert!(matches!(aplicar(&r, &s).unwrap_err(), ErrorOperacion::Validacion(m) if m.starts_with("Nombre de usuario inválido")));
    let mut s = solicitud(Tipo::UsuarioNuevo, &[("username", "luis")], "a\nroot:x");
    s.repetida = s.clave.clone();
    assert_eq!(
        aplicar(&r, &s).unwrap_err(),
        ErrorOperacion::Validacion("La contraseña no puede tener saltos de línea".into())
    );
    assert!(r.como_root().is_empty());
}

#[test]
fn si_useradd_falla_se_dice_y_no_se_pone_la_clave() {
    let r = servidor().con("useradd", &[mal("", 9)]);
    let s = solicitud(Tipo::UsuarioNuevo, &[("username", "luis")], "x");
    assert_eq!(aplicar(&r, &s).unwrap_err(), ErrorOperacion::fallo("useradd devolvió el código 9"));
    assert_eq!(r.como_root(), ["useradd luis"]);
    let r = servidor().con("useradd", &[mal("useradd: user 'luis' already exists\n", 9)]);
    assert_eq!(aplicar(&r, &s).unwrap_err(), ErrorOperacion::fallo("useradd: user 'luis' already exists"));
}

#[test]
fn si_la_clave_no_se_pudo_poner_la_cuenta_igual_quedo_creada() {
    let r = servidor().con("chpasswd", &[mal("chpasswd: fallo de PAM\n", 1)]);
    let s = solicitud(Tipo::UsuarioNuevo, &[("username", "luis")], "x");
    assert_eq!(
        aplicar(&r, &s).unwrap(),
        Fin::Parcial("El usuario 'luis' se creó, pero no se pudo asignar la contraseña: chpasswd: fallo de PAM".into())
    );
}

#[test]
fn modificar_una_cuenta_que_ya_no_esta() {
    let r = servidor();
    let mut s = ana("");
    s.datos.valores.insert("username".into(), "ida".into());
    assert_eq!(aplicar(&r, &s).unwrap_err(), ErrorOperacion::NoExiste("El usuario 'ida' ya no existe".into()));
    assert!(r.como_root().is_empty());
}

#[test]
fn modificar_solo_la_clave_no_llama_a_usermod() {
    let r = servidor();
    assert_eq!(aplicar(&r, &ana("nueva")).unwrap(), Fin::Hecho("Usuario 'ana' modificado correctamente".into()));
    assert_eq!(r.como_root(), ["chpasswd"]);
    assert_eq!(r.pedido("chpasswd").entrada.as_deref(), Some("ana:nueva\n"));
    let r = servidor().con("chpasswd", &[mal("", 3)]);
    assert_eq!(
        aplicar(&r, &ana("nueva")).unwrap_err(),
        ErrorOperacion::fallo("No se pudo cambiar la contraseña: chpasswd devolvió el código 3")
    );
}

#[test]
fn modificar_y_renombrar_pone_la_clave_al_nombre_nuevo() {
    let r = servidor();
    let mut s = ana("nueva");
    s.datos.valores.insert("newname".into(), "anita".into());
    s.datos.valores.insert("shell".into(), "/bin/zsh".into());
    assert_eq!(aplicar(&r, &s).unwrap(), Fin::Hecho("Usuario 'ana' modificado correctamente".into()));
    assert_eq!(r.como_root(), ["usermod -l anita -s /bin/zsh ana", "chpasswd"]);
    assert_eq!(r.pedido("usermod").tiempo, TIEMPO_LARGO);
    assert_eq!(r.pedido("chpasswd").entrada.as_deref(), Some("anita:nueva\n"));

    let r = servidor().con("chpasswd", &[mal("no", 1)]);
    assert_eq!(
        aplicar(&r, &s).unwrap(),
        Fin::Parcial("El usuario 'ana' se modificó, pero no se pudo cambiar la contraseña: no".into())
    );
    let r = servidor().con("usermod", &[mal("", 6)]);
    assert_eq!(aplicar(&r, &s).unwrap_err(), ErrorOperacion::fallo("usermod devolvió el código 6"));
    assert_eq!(r.como_root().len(), 1);
}

#[test]
fn los_valores_de_antes_son_los_del_servidor() {
    // Lo mismo que hay en el servidor: no es un cambio, diga lo que diga quien lo pide.
    let r = servidor();
    assert_eq!(aplicar(&r, &ana("")).unwrap_err(), ErrorOperacion::Validacion("No hay ningún cambio que aplicar".into()));
    let mut s = ana("");
    s.datos.valores.insert("shell".into(), "/bin/sh".into());
    aplicar(&r, &s).unwrap();
    assert_eq!(r.como_root(), ["usermod -s /bin/sh ana"]);
}

#[test]
fn alta_de_grupo_con_miembros() {
    let r = servidor();
    let mut s = solicitud(Tipo::GrupoNuevo, &[("groupname", "obra"), ("gid", "3000")], "");
    s.datos.miembros = t(&["eva", "ana"]);
    assert_eq!(aplicar(&r, &s).unwrap(), Fin::Hecho("Grupo 'obra' creado correctamente".into()));
    assert_eq!(r.como_root(), ["groupadd -g 3000 obra", "gpasswd -M ana,eva obra"]);

    let r = servidor();
    s.datos.miembros.clear();
    aplicar(&r, &s).unwrap();
    assert_eq!(r.como_root(), ["groupadd -g 3000 obra"]);

    let r = servidor().con("gpasswd", &[mal("gpasswd: no", 1)]);
    s.datos.miembros = t(&["ana"]);
    assert_eq!(
        aplicar(&r, &s).unwrap(),
        Fin::Parcial("El grupo 'obra' se creó, pero no se pudieron asignar los miembros: gpasswd: no".into())
    );
    let r = servidor().con("groupadd", &[mal("", 4)]);
    assert_eq!(aplicar(&r, &s).unwrap_err(), ErrorOperacion::fallo("groupadd devolvió el código 4"));
}

#[test]
fn modificar_grupo() {
    let r = servidor();
    let mut s = web();
    s.datos.miembros = t(&["eva"]);
    assert_eq!(aplicar(&r, &s).unwrap(), Fin::Hecho("Grupo 'web' modificado correctamente".into()));
    assert_eq!(r.como_root(), ["gpasswd -M eva web"]);

    let r = servidor();
    let mut s = web();
    s.datos.valores.insert("newname".into(), "sitio".into());
    s.datos.miembros.clear();
    aplicar(&r, &s).unwrap();
    assert_eq!(r.como_root(), ["groupmod -n sitio web", "gpasswd -M '' sitio"]);

    let r = servidor();
    let mut s = web();
    s.datos.valores.insert("gid".into(), "2001".into());
    aplicar(&r, &s).unwrap();
    assert_eq!(r.como_root(), ["groupmod -g 2001 web"]);

    let r = servidor().con("gpasswd", &[mal("", 1)]);
    let mut s = web();
    s.datos.miembros = t(&["eva"]);
    assert_eq!(
        aplicar(&r, &s).unwrap_err(),
        ErrorOperacion::fallo("No se pudieron cambiar los miembros: gpasswd devolvió el código 1")
    );
    s.datos.valores.insert("gid".into(), "2001".into());
    assert_eq!(
        aplicar(&r, &s).unwrap(),
        Fin::Parcial("El grupo 'web' se modificó, pero no se pudieron cambiar los miembros: gpasswd devolvió el código 1".into())
    );

    let r = servidor();
    assert_eq!(aplicar(&r, &web()).unwrap_err(), ErrorOperacion::Validacion("No hay ningún cambio que aplicar".into()));
    let mut s = web();
    s.datos.valores.insert("groupname".into(), "ido".into());
    assert_eq!(aplicar(&r, &s).unwrap_err(), ErrorOperacion::NoExiste("El grupo 'ido' ya no existe".into()));
    assert!(r.como_root().is_empty());
}

#[test]
fn avisos_y_bajas() {
    let r = servidor().sin_root();
    let aviso = aviso_eliminar(&r, Clase::Usuario, "ana", Some("ana")).unwrap();
    assert!(aviso.mensaje.ends_with("ATENCIÓN: es la cuenta con la que está conectado."));
    assert_eq!(aviso.home.as_deref(), Some("/home/ana"));
    let aviso = aviso_eliminar(&r, Clase::Grupo, "web", None).unwrap();
    assert_eq!(aviso.mensaje, "¿Eliminar el grupo 'web'?\n\nEsta acción no se puede deshacer.\n\nEl grupo tiene estos miembros: ana, eva");
    assert_eq!(aviso.home, None);
    assert_eq!(
        aviso_eliminar(&r, Clase::Grupo, "ido", None).unwrap_err(),
        ErrorOperacion::NoExiste("El grupo 'ido' ya no existe".into())
    );

    let r = servidor();
    assert_eq!(eliminar(&r, Clase::Usuario, "ana", true).unwrap(), "Usuario 'ana' eliminado correctamente");
    assert_eq!(r.como_root(), ["userdel -r -- ana"]);
    assert_eq!(r.pedido("userdel").tiempo, TIEMPO_LARGO);
    let r = servidor();
    eliminar(&r, Clase::Usuario, "eva", false).unwrap();
    assert_eq!(r.como_root(), ["userdel -- eva"]);
    let r = servidor();
    assert_eq!(eliminar(&r, Clase::Grupo, "web", false).unwrap(), "Grupo 'web' eliminado correctamente");
    assert_eq!(r.como_root(), ["groupdel -- web"]);
    assert_eq!(
        eliminar(&r, Clase::Usuario, "ido", false).unwrap_err(),
        ErrorOperacion::NoExiste("El usuario 'ido' ya no existe".into())
    );
    let r = servidor().con("groupdel", &[mal("groupdel: cannot remove the primary group of user 'eva'\n", 8)]);
    assert_eq!(
        eliminar(&r, Clase::Grupo, "eva", false).unwrap_err(),
        ErrorOperacion::fallo("groupdel: cannot remove the primary group of user 'eva'")
    );
    let r = servidor().con("userdel", &[mal("", 8)]);
    assert_eq!(eliminar(&r, Clase::Usuario, "eva", false).unwrap_err(), ErrorOperacion::fallo("userdel devolvió el código 8"));
}

#[test]
fn la_solicitud_no_muestra_las_claves() {
    let s = solicitud(Tipo::UsuarioNuevo, &[("username", "luis")], "supersecreta");
    let texto = format!("{s:?}");
    assert!(texto.contains("luis") && !texto.contains("supersecreta"), "{texto}");
}

#[test]
fn si_el_segundo_paso_no_responde_lo_hecho_se_dice() {
    let r = servidor().con_error("chpasswd", "El comando superó el tiempo límite de 30s");
    let s = solicitud(Tipo::UsuarioNuevo, &[("username", "luis")], "x");
    assert_eq!(
        aplicar(&r, &s).unwrap(),
        Fin::Parcial(
            "El usuario 'luis' se creó, pero no se pudo asignar la contraseña: El comando superó el tiempo límite de 30s"
                .into()
        )
    );
    let r = servidor().con_error("gpasswd", "se cortó");
    let mut s = solicitud(Tipo::GrupoNuevo, &[("groupname", "obra")], "");
    s.datos.miembros = t(&["ana"]);
    assert_eq!(
        aplicar(&r, &s).unwrap(),
        Fin::Parcial("El grupo 'obra' se creó, pero no se pudieron asignar los miembros: se cortó".into())
    );
    // Si no hubo primer paso, no hay nada hecho que contar.
    let r = servidor().con_error("chpasswd", "se cortó");
    assert!(matches!(aplicar(&r, &ana("nueva")).unwrap_err(), ErrorOperacion::Remoto(_)));
}

#[test]
fn si_useradd_falla_pero_dejo_la_cuenta_se_dice_que_quedo_creada() {
    let con_luis = format!("{PASSWD}luis:x:1502:1502::/mnt/nfs/luis:/bin/sh\n");
    let r = Doble::nuevo()
        .con("getent passwd", &[bien(PASSWD), bien(&con_luis)])
        .con("getent group", &[bien(GROUP)])
        .con("useradd", &[mal("useradd: cannot create directory /mnt/nfs/luis\n", 12)]);
    let s = solicitud(Tipo::UsuarioNuevo, &[("username", "luis"), ("home", "/mnt/nfs/luis")], "x");
    assert_eq!(
        aplicar(&r, &s).unwrap(),
        Fin::Parcial(
            "El usuario 'luis' quedó creado, pero useradd informó un error: useradd: cannot create directory \
             /mnt/nfs/luis. No se asignó la contraseña."
                .into()
        )
    );
    assert_eq!(r.como_root().len(), 1);

    let con_obra = format!("{GROUP}obra:x:2001:\n");
    let r = Doble::nuevo()
        .con("getent passwd", &[bien(PASSWD)])
        .con("getent group", &[bien(GROUP), bien(&con_obra)])
        .con("groupadd", &[mal("groupadd: fallo raro\n", 10)]);
    let s = solicitud(Tipo::GrupoNuevo, &[("groupname", "obra")], "");
    assert_eq!(
        aplicar(&r, &s).unwrap(),
        Fin::Parcial("El grupo 'obra' quedó creado, pero groupadd informó un error: groupadd: fallo raro.".into())
    );
}
