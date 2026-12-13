use nucleo::comando::Contenedor;
use nucleo::correo::certificados::{HOOK_RENOVACION, TIEMPO_CERTBOT, cmd_montajes, cmd_puerto80};
use nucleo::correo::estado::cmd_estado;
use nucleo::correo::formatos::{seccion, secciones};
use nucleo::correo::valores::{Relay, Valor, Valores};

use super::*;
use crate::cancelacion::Cancelacion;
use crate::error::ErrorRemoto;
use crate::operaciones::ErrorOperacion;
use crate::operaciones::doble::{Doble, Pedido, bien, mal};

/// La misma salida de ejemplo que usan las pruebas de `nucleo`.
use nucleo::correo::EJEMPLO as BASE;
const SELLO: &str = "20261213-101500";

fn salida(cambios: &[(&str, &str)]) -> String {
    let mut todas = secciones(BASE);
    for (nombre, texto) in cambios {
        match todas.iter_mut().find(|(n, _)| n == nombre) {
            Some(par) => par.1 = texto.to_string(),
            None => todas.push((nombre.to_string(), texto.to_string())),
        }
    }
    todas.iter().map(|(nombre, texto)| format!("@@{nombre}@@\n{texto}\n")).collect()
}

fn salida_con(parametros: &[(&str, &str)], cambios: &[(&str, &str)]) -> String {
    let todas = secciones(BASE);
    let mut lineas: Vec<String> = seccion(&todas, "postconf").lines().map(str::to_owned).collect();
    for (clave, valor) in parametros {
        let nueva = format!("{clave} = {valor}").trim_end().to_owned();
        match lineas.iter_mut().find(|l| l.split(" =").next() == Some(clave)) {
            Some(linea) => *linea = nueva,
            None => lineas.push(nueva),
        }
    }
    let postconf = lineas.join("\n");
    let mut todos = vec![("postconf", postconf.as_str())];
    todos.extend_from_slice(cambios);
    salida(&todos)
}

fn servidor(salida: &str) -> Doble {
    Doble::nuevo().con(&cmd_estado(), &[bien(salida)]).con("date ", &[bien(&format!("{SELLO}\n"))])
}

fn contenedor(sudo: bool) -> Contenedor {
    Contenedor {
        id: "abc123".into(),
        nombre: "mi correo".into(),
        imagen: "correo:1".into(),
        docker: "/usr/bin/docker".into(),
        sudo,
        clave: None,
        usuario: "root".into(),
    }
}

fn valores(cambios: &[(&str, Valor)]) -> Valores {
    let mut v = Valores::default();
    for (clave, valor) in cambios {
        v.poner(clave, valor.clone());
    }
    v
}

fn t(texto: &str) -> Valor {
    Valor::Texto(texto.to_owned())
}

fn trabajo(r: &Doble, cambios: &[(&str, Valor)]) -> Trabajo {
    match revisar(r, &valores(cambios)).unwrap() {
        Revision::Cambios { trabajo, .. } => *trabajo,
        otra => panic!("se esperaban cambios: {otra:?}"),
    }
}

/// Ejecuta el trabajo: (resultado, lo informado, los pedidos que hizo).
fn ejecutar(r: &Doble, trabajo: &Trabajo) -> (Result<String, ErrorOperacion>, Vec<String>, Vec<Pedido>) {
    let antes = r.pedidos.borrow().len();
    let mut informado = Vec::new();
    let resultado = trabajo.ejecutar(r, &mut |linea| informado.push(linea.to_owned()));
    let pedidos = r.pedidos.borrow()[antes..].to_vec();
    (resultado, informado, pedidos)
}

fn comandos(pedidos: &[Pedido]) -> Vec<&str> {
    pedidos.iter().map(|p| p.comando.as_str()).collect()
}

fn fallo(resultado: Result<String, ErrorOperacion>) -> String {
    match resultado {
        Err(ErrorOperacion::Fallo { mensaje, .. }) => mensaje,
        otro => panic!("se esperaba un fallo: {otro:?}"),
    }
}

// --- Leer ------------------------------------------------------------------

#[test]
fn leer_pide_root_antes_de_nada() {
    let r = servidor(BASE).sin_root();
    assert_eq!(leer(&r).unwrap_err(), ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot));
    assert!(r.pedidos.borrow().is_empty());
}

#[test]
fn leer_da_el_estado_y_los_valores() {
    let r = servidor(BASE);
    let leido = leer(&r).unwrap();
    assert_eq!(leido.valores.texto("hostname"), "mail.ejemplo.com");
    assert_eq!(leido.estado.version, "2.3");
    let pedido = r.pedido(&cmd_estado());
    assert_eq!((pedido.como_root, pedido.tiempo), (true, 120));
    let puerto = r.pedido(&cmd_puerto80("docker", None));
    assert_eq!((puerto.como_root, puerto.en_servidor), (true, true));
}

#[test]
fn sin_postfix_se_dice_que_instalar() {
    let r = servidor(&salida(&[("postfix", "")]));
    assert_eq!(
        leer(&r).unwrap_err(),
        ErrorOperacion::Validacion(
            "En el servidor no está instalado Postfix.\n\nInstálelo desde el Administrador de programas (paquetes postfix) y vuelva a esta pantalla."
                .to_owned()
        )
    );
}

#[test]
fn que_falle_mirar_el_puerto_80_no_impide_leer() {
    let r = servidor(BASE).con_error(&cmd_puerto80("docker", None), "no se pudo abrir el canal");
    let leido = leer(&r).unwrap();
    assert!(leido.estado.puerto80.sin_docker && !leido.estado.puerto80.ocupado);
    assert_eq!(leido.valores.texto("dominio"), "ejemplo.com");
}

const DOCKER_CON_NPM: &str = "@@escucha@@\n@@ips@@\n192.168.1.10\n@@docker@@\nnpm\tjc21/nginx-proxy-manager:latest\t0.0.0.0:80->80/tcp\n";

#[test]
fn en_un_contenedor_lo_del_servidor_va_por_fuera() {
    let puerto = cmd_puerto80("/usr/bin/docker", Some("abc123"));
    let r = servidor(BASE)
        .en_contenedor_de(contenedor(true))
        .con(&puerto, &[bien(DOCKER_CON_NPM)])
        .con(&cmd_montajes("/usr/bin/docker", "npm"), &[bien("/data\t/srv/npm/data\n/etc/letsencrypt\t/srv/npm/le\n")])
        .con(&cmd_montajes("/usr/bin/docker", "abc123"), &[bien("/etc/npm-le\t/srv/npm/le\n")])
        .con("exec 2>/dev/null\nfor d in /etc/npm-le/live/*/", &[bien("@@cert:/etc/npm-le/live/npm-1/@@\nnotAfter=Mar  1 12:00:00 2027 GMT\nDNS:mail.ejemplo.com\n")]);
    let leido = leer(&r).unwrap();
    assert_eq!(leido.estado.contenedor.as_ref().map(|c| c.nombre.as_str()), Some("mi correo"));
    assert_eq!(leido.estado.puerto80.npm.as_deref(), Some("npm"));
    assert_eq!(leido.estado.certs_npm.len(), 1);
    assert_eq!(leido.estado.certs_npm[0].carpeta, "/etc/npm-le/live/npm-1");
    for comienzo in [puerto.as_str(), &cmd_montajes("/usr/bin/docker", "npm"), &cmd_montajes("/usr/bin/docker", "abc123")] {
        let pedido = r.pedido(comienzo);
        assert!(pedido.en_servidor && pedido.como_root, "{comienzo}");
    }
    assert!(!r.pedido("exec 2>/dev/null\nfor d in").en_servidor, "los certificados se miran desde el contenedor");
    assert!(!r.pedido(&cmd_estado()).en_servidor);

    // Si Docker no necesita sudo, en el servidor no se es root.
    let r = servidor(BASE).en_contenedor_de(contenedor(false));
    leer(&r).unwrap();
    assert!(!r.pedido(&puerto).como_root);
}

#[test]
fn el_contenedor_que_no_ve_los_certificados_de_npm() {
    let r = servidor(BASE)
        .en_contenedor_de(contenedor(true))
        .con(&cmd_puerto80("/usr/bin/docker", Some("abc123")), &[bien(DOCKER_CON_NPM)])
        .con(&cmd_montajes("/usr/bin/docker", "npm"), &[bien("/etc/letsencrypt\t/srv/npm/le\n")]);
    assert_eq!(
        leer(&r).unwrap().estado.aviso_npm,
        "El contenedor «mi correo» no ve los certificados de Nginx Proxy Manager. Monte en él la carpeta /srv/npm/le del servidor (por ejemplo en /etc/npm-letsencrypt, solo lectura) y vuelva a leer la configuración."
    );
    let r = servidor(BASE).con(&cmd_puerto80("docker", None), &[bien(DOCKER_CON_NPM)]);
    assert_eq!(
        leer(&r).unwrap().estado.aviso_npm,
        "No se encontró la carpeta de certificados de Nginx Proxy Manager (el volumen montado en /etc/letsencrypt del contenedor «npm»)."
    );
    let r = servidor(BASE)
        .con(&cmd_puerto80("docker", None), &[bien(DOCKER_CON_NPM)])
        .con(&cmd_montajes("docker", "npm"), &[bien("/etc/letsencrypt\t/srv/npm/le\n")]);
    assert_eq!(leer(&r).unwrap().estado.aviso_npm, "Nginx Proxy Manager todavía no tiene certificados de Let's Encrypt.");
    assert_eq!(r.pedido("exec 2>/dev/null\nfor d in").comando.lines().nth(1), Some("for d in /srv/npm/le/live/*/; do"));
}

// --- Revisar -----------------------------------------------------------------

#[test]
fn revisar_sin_cambios() {
    let r = servidor(BASE);
    assert!(matches!(revisar(&r, &Valores::default()).unwrap(), Revision::Vacio));
    assert!(matches!(revisar(&r, &valores(&[("dominio", t("ejemplo.com"))])).unwrap(), Revision::Vacio));
}

#[test]
fn revisar_con_errores() {
    let r = servidor(BASE);
    let Revision::Errores(errores) = revisar(&r, &valores(&[("hostname", t(""))])).unwrap() else { panic!("se esperaban errores") };
    assert_eq!(errores[0].clave, "hostname");

    // Que el certificado exista se mira en el servidor, como root.
    let r = servidor(BASE).con("test -r /etc/ssl/no-esta.pem", &[mal("", 1)]);
    let propio = [("metodo_cert", t("propio")), ("cert_propio", t("/etc/ssl/no-esta.pem")), ("clave_propia", t("/etc/ssl/mia.key"))];
    let Revision::Errores(errores) = revisar(&r, &valores(&propio)).unwrap() else { panic!("se esperaban errores") };
    assert_eq!(errores.iter().map(|e| e.clave.as_str()).collect::<Vec<_>>(), ["cert_propio"]);
    assert!(r.pedido("test -r /etc/ssl/mia.key").como_root);
}

#[test]
fn revisar_con_cambios() {
    let r = servidor(BASE);
    let Revision::Cambios { texto, avisos, .. } = revisar(&r, &valores(&[("dominio", t("otro.com")), ("interfaces", t("loopback-only"))])).unwrap() else {
        panic!("se esperaban cambios")
    };
    assert_eq!(texto, "=== /etc/postfix/main.cf ===\nmydomain = otro.com\n    antes: ejemplo.com\ninet_interfaces = loopback-only\n    antes: all");
    assert_eq!(avisos, ["Postfix se reinicia (no solo se recarga): cambian las interfaces o los protocolos de red."]);
}

#[test]
fn revisar_no_calla_una_conexion_caida() {
    let r = servidor(BASE).con_error("test -r", "se cortó");
    let propio = [("metodo_cert", t("propio")), ("cert_propio", t("/etc/ssl/a.pem")), ("clave_propia", t("/etc/ssl/a.key"))];
    assert_eq!(revisar(&r, &valores(&propio)).unwrap_err(), ErrorOperacion::Remoto(ErrorRemoto::Otro("se cortó".to_owned())));
}

// --- Aplicar ------------------------------------------------------------------

fn relay_con_clave() -> Valor {
    let mut relay = Relay::default();
    relay.uso = "principal".to_owned();
    relay.servidor = "smtp.x.com".to_owned();
    relay.puerto = "587".to_owned();
    relay.seguridad = "starttls".to_owned();
    relay.autenticar = true;
    relay.usuario = "ana".to_owned();
    relay.clave = "s3cr3ta".to_owned();
    Valor::Relays(vec![relay])
}

#[test]
fn aplicar_va_en_orden_y_el_secreto_solo_por_la_entrada() {
    let r = servidor(BASE);
    let cambios = [
        ("hostname", t("mx.ejemplo.com")),
        ("submission", Valor::Logico(true)),
        ("mecanismos", Valor::Lista(vec!["plain".to_owned()])),
        ("origen_usuarios", t("archivo")),
        ("relay_modo", t("uno")),
        ("relays", relay_con_clave()),
    ];
    let trabajo = trabajo(&r, &cambios);
    let (resultado, informado, pedidos) = ejecutar(&r, &trabajo);
    assert_eq!(
        resultado.unwrap(),
        "Configuración aplicada. Las copias de seguridad quedaron junto a cada archivo (terminan en bak-panel-20261213-101500)."
    );
    let crear = |ruta: &str, modo: &str| format!("umask 077 && mkdir -p /etc/postfix && cat > {ruta} && chmod {modo} {ruta}");
    let previa = |ruta: &str| format!("if [ -e {ruta} ]; then cp -a {ruta} {ruta}.bak-panel-{SELLO}; fi");
    assert_eq!(
        comandos(&pedidos),
        [
            "date +%Y%m%d-%H%M%S",
            "cp -a /etc/postfix/main.cf /etc/postfix/main.cf.bak-panel-20261213-101500",
            "cp -a /etc/postfix/master.cf /etc/postfix/master.cf.bak-panel-20261213-101500",
            "cp -a /etc/dovecot/conf.d/10-auth.conf /etc/dovecot/conf.d/10-auth.conf.bak-panel-20261213-101500",
            "postconf -e myhostname=mx.ejemplo.com 'relayhost=[smtp.x.com]:587' smtp_tls_policy_maps=hash:/etc/postfix/tls_policy smtp_sasl_password_maps=hash:/etc/postfix/sasl_passwd smtp_sasl_auth_enable=yes smtp_sasl_security_options=noanonymous smtp_sasl_tls_security_options=noanonymous",
            "postconf -M 'submission/inet=submission inet n - y - - smtpd'",
            "postconf -P submission/inet/syslog_name=postfix/submission",
            previa("/etc/postfix/tls_policy").as_str(),
            crear("/etc/postfix/tls_policy", "644").as_str(),
            previa("/etc/postfix/sasl_passwd").as_str(),
            crear("/etc/postfix/sasl_passwd", "600").as_str(),
            "cat > /etc/dovecot/conf.d/10-auth.conf",
            "postmap hash:/etc/postfix/sasl_passwd",
            "postmap hash:/etc/postfix/tls_policy",
            "touch /etc/dovecot/users && chown root:dovecot /etc/dovecot/users && chmod 640 /etc/dovecot/users",
            "postfix check",
            "doveconf -n >/dev/null",
            "if postfix status >/dev/null 2>&1; then postfix reload; else exit 3; fi",
            "doveadm reload",
        ]
    );
    assert!(pedidos.iter().all(|p| p.como_root && !p.en_servidor && p.tiempo == 120));
    assert!(pedidos[10].entrada.as_deref().unwrap().ends_with("[smtp.x.com]:587 ana:s3cr3ta\n"));
    assert!(pedidos[11].entrada.as_deref().unwrap().contains("auth_mechanisms = plain\n"));
    assert!(!pedidos.iter().any(|p| p.comando.contains("s3cr3ta")), "la contraseña no va en ninguna orden");
    assert!(!informado.iter().any(|l| l.contains("s3cr3ta")), "{informado:?}");
    assert!(!format!("{trabajo:?}").contains("s3cr3ta"));
    assert_eq!(
        &informado[..4],
        [
            "Copia de seguridad: /etc/postfix/main.cf.bak-panel-20261213-101500",
            "Copia de seguridad: /etc/postfix/master.cf.bak-panel-20261213-101500",
            "Copia de seguridad: /etc/dovecot/conf.d/10-auth.conf.bak-panel-20261213-101500",
            "Cambiando main.cf con postconf",
        ]
    );
    for linea in ["Creando /etc/postfix/sasl_passwd", "Escribiendo /etc/dovecot/conf.d/10-auth.conf", "postmap /etc/postfix/tls_policy", "Validando la configuración…", "Recargando Postfix…", "Recargando Dovecot…"] {
        assert!(informado.iter().any(|l| l == linea), "falta «{linea}» en {informado:?}");
    }
}

#[test]
fn lo_que_dicen_los_pasos_se_informa() {
    let r = servidor(BASE).con("postconf -e", &[ResultadoComando::nuevo("uno\n\n", "postconf: warning: dos\n", 0)]).con("postfix check", &[bien("aviso de postfix\n")]);
    let trabajo = trabajo(&r, &[("dominio", t("otro.com"))]);
    let (resultado, informado, _) = ejecutar(&r, &trabajo);
    assert!(resultado.is_ok());
    assert_eq!(&informado[1..6], ["Cambiando main.cf con postconf", "    uno", "    postconf: warning: dos", "Validando la configuración…", "    aviso de postfix"]);
}

#[test]
fn un_paso_que_falla_deja_todo_como_estaba() {
    let r = servidor(BASE).con("postconf -e", &[mal("postconf: fatal: no se puede escribir", 1)]);
    let trabajo = trabajo(&r, &[("dominio", t("otro.com"))]);
    let (resultado, informado, pedidos) = ejecutar(&r, &trabajo);
    assert_eq!(fallo(resultado), "Falló: Cambiando main.cf con postconf\n\npostconf: fatal: no se puede escribir");
    assert_eq!(
        comandos(&pedidos),
        [
            "date +%Y%m%d-%H%M%S",
            "cp -a /etc/postfix/main.cf /etc/postfix/main.cf.bak-panel-20261213-101500",
            "postconf -e mydomain=otro.com",
            "cp -a /etc/postfix/main.cf.bak-panel-20261213-101500 /etc/postfix/main.cf",
        ]
    );
    assert_eq!(&informado[informado.len() - 2..], ["Restaurando las copias de seguridad…", "Se dejó la configuración como estaba."]);

    // Sin copia no se cambia nada.
    let r = servidor(BASE).con("cp -a", &[mal("cp: disco lleno", 1)]);
    let trabajo = super::tests::trabajo(&r, &[("dominio", t("otro.com"))]);
    let (resultado, _, pedidos) = ejecutar(&r, &trabajo);
    assert_eq!(fallo(resultado), "Falló: Copia de seguridad: /etc/postfix/main.cf.bak-panel-20261213-101500\n\ncp: disco lleno");
    assert_eq!(pedidos.len(), 2);
}

const CON_RELAY: &[(&str, &str)] = &[
    ("relayhost", "[smtp.x.com]:587"),
    ("smtp_sasl_password_maps", "hash:/etc/postfix/sasl_passwd"),
    ("smtp_sasl_auth_enable", "yes"),
    ("smtp_tls_policy_maps", "hash:/etc/postfix/tls_policy"),
];

#[test]
fn si_la_validacion_falla_se_restaura() {
    let estado = salida_con(
        CON_RELAY,
        &[
            ("postconf_n", "relayhost = [smtp.x.com]:587"),
            ("mapa:smtp_sasl_password_maps", "[smtp.x.com]:587 ana:s3cr3ta"),
            ("mapa:smtp_tls_policy_maps", "[smtp.x.com]:587 encrypt"),
            ("panel", ""),
        ],
    );
    let r = servidor(&estado).con("postfix check", &[mal("postfix: fatal: mal", 1)]).con("doveconf -n", &[mal("doveconf: Fatal: peor", 1)]);
    let mut relay = leer(&r).unwrap().valores.relays()[0].clone();
    relay.puerto = "2525".to_owned();
    let trabajo = trabajo(&r, &[("relays", Valor::Relays(vec![relay]))]);
    let (resultado, informado, pedidos) = ejecutar(&r, &trabajo);
    assert_eq!(fallo(resultado), "La configuración nueva no es válida:\n\npostfix check:\npostfix: fatal: mal\n\ndoveconf -n:\ndoveconf: Fatal: peor");
    let comandos = comandos(&pedidos);
    let desde = comandos.iter().position(|c| *c == "doveconf -n >/dev/null").unwrap() + 1;
    let copia = |ruta: &str| format!("cp -a {ruta}.bak-panel-{SELLO} {ruta}");
    assert_eq!(
        comandos[desde..],
        [
            copia("/etc/postfix/main.cf").as_str(),
            copia("/etc/postfix/tls_policy").as_str(),
            copia("/etc/postfix/sasl_passwd").as_str(),
            // El hook de renovación se creyó nuevo: si había uno vuelve, y si no se borra.
            format!("if [ -e {HOOK_RENOVACION}.bak-panel-{SELLO} ]; then cp -a {HOOK_RENOVACION}.bak-panel-{SELLO} {HOOK_RENOVACION}; else rm -f {HOOK_RENOVACION}; fi").as_str(),
            "postmap hash:/etc/postfix/sasl_passwd",
            "postmap hash:/etc/postfix/tls_policy",
        ]
    );
    assert!(comandos[..desde].contains(&"cat > /etc/postfix/sasl_passwd"), "una tabla que ya existe conserva dueño y permisos");
    // Lo que el plan cree nuevo puede existir: se copia antes de pisarlo.
    let previa = format!("if [ -e {HOOK_RENOVACION} ]; then cp -a {HOOK_RENOVACION} {HOOK_RENOVACION}.bak-panel-{SELLO}; fi");
    let lugar = comandos[..desde].iter().position(|c| *c == previa).expect("no se copió lo que podía existir");
    assert!(comandos[lugar + 1..desde].iter().any(|c| c.contains(HOOK_RENOVACION)), "la copia va antes de crear el archivo");
    assert!(!comandos.iter().any(|c| c.contains("reload")));
    assert_eq!(&informado[informado.len() - 2..], ["Restaurando las copias de seguridad…", "Se dejó la configuración como estaba."]);
    assert!(!informado.iter().any(|l| l.contains("s3cr3ta")));
}

#[test]
fn postfix_parado_o_dovecot_que_no_recarga() {
    let r = servidor(BASE).con("if postfix status", &[mal("", 3)]).con("doveadm reload", &[mal("no hay dovecot", 1)]);
    let trabajo = trabajo(&r, &[("dominio", t("otro.com"))]);
    let (resultado, _, _) = ejecutar(&r, &trabajo);
    assert_eq!(
        resultado.unwrap(),
        "Configuración aplicada. Las copias de seguridad quedaron junto a cada archivo (terminan en bak-panel-20261213-101500).\n\nPostfix no está en marcha: los cambios valdrán cuando se inicie.\nDovecot no está en marcha (o no se pudo recargar): los cambios valdrán cuando se inicie."
    );

    let r = servidor(BASE).con("if [ -d /run/systemd/system ]", &[mal("Job for postfix.service failed", 1)]);
    let trabajo = super::tests::trabajo(&r, &[("interfaces", t("loopback-only"))]);
    let (resultado, _, pedidos) = ejecutar(&r, &trabajo);
    assert!(resultado.unwrap().ends_with("\n\nNo se pudo recargar Postfix: Job for postfix.service failed"));
    assert!(comandos(&pedidos).contains(
        &"if [ -d /run/systemd/system ] && systemctl is-active -q postfix; then systemctl restart postfix; elif postfix status >/dev/null 2>&1; then postfix stop && postfix start; else exit 3; fi"
    ));
}

#[test]
fn sin_la_fecha_del_servidor_no_se_empieza() {
    let r = Doble::nuevo().con(&cmd_estado(), &[bien(BASE)]).con("date ", &[bien("mañana; rm -rf /\n")]);
    let trabajo = trabajo(&r, &[("dominio", t("otro.com"))]);
    let (resultado, _, pedidos) = ejecutar(&r, &trabajo);
    assert_eq!(fallo(resultado), "No se pudo leer la fecha del servidor para nombrar las copias de seguridad.");
    assert_eq!(pedidos.len(), 1);
}

// --- Cron del servidor ------------------------------------------------------

const SIN_RENOVACION: &[(&str, &str)] = &[("panel", ""), ("renovacion_auto", "")];

#[test]
fn en_un_contenedor_con_sudo_la_tarea_va_en_cron_d() {
    let r = servidor(&salida(SIN_RENOVACION)).en_contenedor_de(contenedor(true));
    let trabajo = trabajo(&r, &[]);
    let (resultado, informado, pedidos) = ejecutar(&r, &trabajo);
    assert!(resultado.unwrap().starts_with("Configuración aplicada."));
    let cron = pedidos.last().unwrap();
    assert_eq!(cron.comando, "cat > /etc/cron.d/panel-correo-mi_correo && chmod 644 /etc/cron.d/panel-correo-mi_correo");
    assert!(cron.en_servidor && cron.como_root);
    assert!(cron.entrada.as_deref().unwrap().ends_with("\n17 3,15 * * * root /usr/bin/docker exec 'mi correo' certbot renew -q # panel-correo\n"));
    assert_eq!(informado.last().unwrap(), "Tarea periódica instalada en /etc/cron.d/panel-correo-mi_correo.");
    assert!(pedidos[..pedidos.len() - 1].iter().all(|p| !p.en_servidor), "lo demás va dentro del contenedor");

    // Con un certificado propio las tareas sobran.
    let r = servidor(BASE).en_contenedor_de(contenedor(true));
    let propio = [("metodo_cert", t("propio")), ("cert_propio", t("/etc/ssl/a.pem")), ("clave_propia", t("/etc/ssl/a.key"))];
    let trabajo = super::tests::trabajo(&r, &propio);
    let (_, informado, pedidos) = ejecutar(&r, &trabajo);
    let cron = pedidos.last().unwrap();
    assert_eq!((cron.comando.as_str(), cron.en_servidor, cron.como_root), ("rm -f /etc/cron.d/panel-correo-mi_correo", true, true));
    assert_eq!(informado.last().unwrap(), "Tareas quitadas de /etc/cron.d/panel-correo-mi_correo.");
}

#[test]
fn sin_sudo_la_tarea_va_en_el_crontab_del_usuario() {
    let actual = "0 1 * * * otra\n17 3,15 * * * vieja # panel-correo-mi_correo\n";
    let r = servidor(&salida(SIN_RENOVACION)).en_contenedor_de(contenedor(false)).con("crontab -l", &[bien(actual)]);
    let trabajo = trabajo(&r, &[]);
    let (resultado, informado, pedidos) = ejecutar(&r, &trabajo);
    assert!(resultado.is_ok());
    let [.., leer, escribir] = pedidos.as_slice() else { panic!() };
    assert_eq!((leer.comando.as_str(), leer.en_servidor, leer.como_root), ("crontab -l", true, false));
    assert_eq!((escribir.comando.as_str(), escribir.en_servidor, escribir.como_root), ("crontab -", true, false));
    assert_eq!(
        escribir.entrada.as_deref(),
        Some("0 1 * * * otra\n17 3,15 * * * /usr/bin/docker exec 'mi correo' certbot renew -q # panel-correo-mi_correo\n")
    );
    assert_eq!(informado.last().unwrap(), "Tarea periódica instalada en el crontab del usuario conectado.");

    // Si no se puede, la configuración igual quedó aplicada.
    let r = servidor(&salida(SIN_RENOVACION)).en_contenedor_de(contenedor(false)).con("crontab -l", &[bien("")]).con("crontab -", &[mal("no se permite", 1)]);
    let trabajo = super::tests::trabajo(&r, &[]);
    let (resultado, _, _) = ejecutar(&r, &trabajo);
    let texto = resultado.unwrap();
    assert!(texto.starts_with("Configuración aplicada."));
    assert!(texto.ends_with("\n\nNo se pudo instalar la tarea periódica en el servidor: no se permite"));
}

// --- Certificado -----------------------------------------------------------

fn certbot(r: &Doble, cambios: &[(&str, Valor)]) -> TrabajoCertbot {
    match preparar_certificado(r, &valores(cambios)).unwrap() {
        Certificado::Listo(trabajo) => trabajo,
        Certificado::Rechazado(motivo) => panic!("rechazado: {motivo}"),
    }
}

const CON_TOKEN: &[(&str, &str)] = &[("metodo_cert", "dns"), ("dns_cloudflare_api_token", "nuev0")];

fn con_token() -> Vec<(&'static str, Valor)> {
    CON_TOKEN.iter().map(|(clave, valor)| (*clave, t(valor))).collect()
}

#[test]
fn el_certificado_que_no_se_puede_pedir() {
    let r = servidor(BASE);
    let Certificado::Rechazado(motivo) = preparar_certificado(&r, &valores(&[("metodo_cert", t("propio"))])).unwrap() else { panic!() };
    assert_eq!(motivo, "Este método no obtiene certificados con certbot.");
    assert_eq!(preparar_certificado(&servidor(BASE).sin_root(), &Valores::default()).unwrap_err(), ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot));
}

#[test]
fn certbot_recibe_las_credenciales_por_un_archivo() {
    let r = servidor(BASE).con("certbot certonly", &[bien("Requesting a certificate\nSuccessfully received certificate.\n")]);
    let trabajo = certbot(&r, &con_token());
    let antes = r.pedidos.borrow().len();
    let mut informado = Vec::new();
    let resultado = trabajo.ejecutar(&r, None, &mut |linea| informado.push(linea.to_owned()));
    assert_eq!(resultado.unwrap(), "Certificado obtenido. Pulse «Revisar y aplicar…» para que Postfix y Dovecot lo usen.");
    let pedidos = r.pedidos.borrow()[antes..].to_vec();
    let ini = "/etc/letsencrypt/panel-correo-cloudflare.ini";
    assert_eq!(pedidos[0].comando, format!("umask 077 && mkdir -p /etc/letsencrypt && cat > {ini} && chmod 600 {ini}"));
    assert!(pedidos[0].como_root && pedidos[0].entrada.as_deref().unwrap().ends_with("dns_cloudflare_api_token = nuev0\n"));
    assert!(pedidos[1].comando.starts_with("certbot certonly --non-interactive"));
    assert_eq!((pedidos[1].como_root, pedidos[1].tiempo, pedidos[1].entrada.as_ref()), (true, TIEMPO_CERTBOT, None));
    assert_eq!(pedidos.len(), 2);
    assert_eq!(informado[0], format!("Escribiendo {ini}"));
    assert_eq!(informado[1], format!("$ {}", pedidos[1].comando));
    assert_eq!(&informado[2..], ["Requesting a certificate", "Successfully received certificate."]);
    assert!(!pedidos.iter().any(|p| p.comando.contains("nuev0")) && !informado.iter().any(|l| l.contains("nuev0")));
    assert!(!format!("{trabajo:?}").contains("nuev0"));
}

#[test]
fn certbot_que_falla_o_se_cancela() {
    let r = servidor(BASE).con("certbot certonly", &[mal("Some challenges have failed.", 1)]);
    let mut informado = Vec::new();
    let resultado = certbot(&r, &[]).ejecutar(&r, None, &mut |linea| informado.push(linea.to_owned()));
    assert_eq!(fallo(resultado), "certbot no pudo obtener el certificado. La salida de arriba explica por qué.");
    assert_eq!(informado.last().unwrap(), "Some challenges have failed.");

    let r = servidor(BASE).con("umask 077", &[mal("sh: disco lleno", 1)]);
    let resultado = certbot(&r, &con_token()).ejecutar(&r, None, &mut |_| {});
    assert_eq!(fallo(resultado), "No se pudo escribir /etc/letsencrypt/panel-correo-cloudflare.ini: sh: disco lleno");
    assert!(!r.pedidos.borrow().iter().any(|p| p.comando.starts_with("certbot")));

    let r = servidor(BASE);
    let cancelacion = Cancelacion::nueva();
    cancelacion.cancelar();
    let resultado = certbot(&r, &[]).ejecutar(&r, Some(&cancelacion), &mut |_| {});
    assert_eq!(resultado.unwrap_err(), ErrorOperacion::Remoto(ErrorRemoto::Cancelada));
}

// --- Lo que quedó de la revisión del hito 10 ---------------------------------

#[test]
fn si_la_restauracion_falla_se_dice() {
    let r = servidor(BASE)
        .con("postconf -e", &[mal("postconf: fatal: no se puede escribir", 1)])
        .con("cp -a /etc/postfix/main.cf.bak-panel", &[mal("cp: disco lleno", 1)]);
    let trabajo = trabajo(&r, &[("dominio", t("otro.com"))]);
    let (resultado, informado, _) = ejecutar(&r, &trabajo);
    let mensaje = fallo(resultado);
    assert!(mensaje.starts_with("Falló: Cambiando main.cf con postconf\n\npostconf: fatal: no se puede escribir"), "{mensaje}");
    assert!(mensaje.ends_with("\n\nAdemás, no se pudo dejar todo como estaba:\n• /etc/postfix/main.cf: cp: disco lleno"), "{mensaje}");
    assert_eq!(informado.last().unwrap(), "No se pudo dejar todo como estaba.");
}

#[test]
fn al_restaurar_no_queda_lo_que_se_creo() {
    let r = servidor(BASE).con("postfix check", &[mal("postfix: fatal: mal", 1)]);
    let cambios = [
        ("relay_modo", t("uno")),
        ("relays", relay_con_clave()),
        ("submission", Valor::Logico(true)),
        ("origen_usuarios", t("archivo")),
    ];
    let trabajo = trabajo(&r, &cambios);
    let (resultado, _, pedidos) = ejecutar(&r, &trabajo);
    assert!(resultado.is_err());
    let comandos = comandos(&pedidos);
    let desde = comandos.iter().position(|c| *c == "doveconf -n >/dev/null").unwrap() + 1;
    let tabla = |ruta: &str| {
        format!("if [ -e {ruta}.bak-panel-{SELLO} ]; then cp -a {ruta}.bak-panel-{SELLO} {ruta} && postmap hash:{ruta}; else rm -f {ruta} {ruta}.db; fi")
    };
    assert!(comandos[desde..].contains(&tabla("/etc/postfix/sasl_passwd").as_str()), "{:?}", &comandos[desde..]);
    assert!(comandos[desde..].contains(&tabla("/etc/postfix/tls_policy").as_str()));
    if comandos[..desde].iter().any(|c| c.starts_with("touch /etc/dovecot/users")) {
        assert!(comandos[desde..].contains(&"[ -s /etc/dovecot/users ] || rm -f /etc/dovecot/users"), "{:?}", &comandos[desde..]);
    } else {
        panic!("el caso no crea /etc/dovecot/users: {comandos:?}");
    }
}

#[test]
fn postmap_usa_el_tipo_que_ya_tenia_la_tabla() {
    let estado = salida_con(
        &[("relayhost", "[smtp.x.com]:587"), ("smtp_tls_policy_maps", "lmdb:/etc/postfix/tls_policy")],
        &[("postconf_n", "relayhost = [smtp.x.com]:587"), ("mapa:smtp_tls_policy_maps", "[smtp.x.com]:587 encrypt")],
    );
    let r = servidor(&estado);
    let mut relay = leer(&r).unwrap().valores.relays()[0].clone();
    relay.puerto = "2525".to_owned();
    let trabajo = trabajo(&r, &[("relays", Valor::Relays(vec![relay]))]);
    let (resultado, _, pedidos) = ejecutar(&r, &trabajo);
    assert!(resultado.is_ok());
    assert!(comandos(&pedidos).contains(&"postmap lmdb:/etc/postfix/tls_policy"), "{:?}", comandos(&pedidos));
}

#[test]
fn un_crontab_que_no_se_puede_leer_no_se_pisa() {
    let servidor_con = |respuesta| servidor(&salida(SIN_RENOVACION)).en_contenedor_de(contenedor(false)).con("crontab -l", &[respuesta]);
    let r = servidor_con(mal("crontab: no se puede abrir el spool", 1));
    let trabajo = trabajo(&r, &[]);
    let (resultado, _, pedidos) = ejecutar(&r, &trabajo);
    let texto = resultado.unwrap();
    assert!(texto.ends_with("\n\nNo se pudo instalar la tarea periódica en el servidor: no se pudo leer el crontab actual (crontab: no se puede abrir el spool)"), "{texto}");
    assert!(!comandos(&pedidos).contains(&"crontab -"), "no se escribe un crontab que no se pudo leer");

    // Que el usuario todavía no tenga crontab no es un fallo.
    let r = servidor_con(mal("no crontab for prueba", 1));
    let trabajo = super::tests::trabajo(&r, &[]);
    let (resultado, _, pedidos) = ejecutar(&r, &trabajo);
    assert!(resultado.is_ok());
    assert_eq!(pedidos.last().unwrap().entrada.as_deref(), Some("17 3,15 * * * /usr/bin/docker exec 'mi correo' certbot renew -q # panel-correo-mi_correo\n"));
}

#[test]
fn el_puerto_80_se_mira_con_su_propio_plazo() {
    let r = servidor(BASE);
    leer(&r).unwrap();
    assert_eq!(r.pedido(&cmd_puerto80("docker", None)).tiempo, 60);
}

#[test]
fn que_falle_listar_los_certificados_de_npm_no_impide_leer() {
    let r = servidor(BASE)
        .con(&cmd_puerto80("docker", None), &[bien(DOCKER_CON_NPM)])
        .con(&cmd_montajes("docker", "npm"), &[bien("/etc/letsencrypt\t/srv/npm/le\n")])
        .con_error("exec 2>/dev/null\nfor d in", "se agotó el tiempo");
    let leido = leer(&r).unwrap();
    assert_eq!(leido.estado.aviso_npm, "No se pudieron leer los certificados de Nginx Proxy Manager.");
    assert_eq!(leido.valores.texto("dominio"), "ejemplo.com");
}
