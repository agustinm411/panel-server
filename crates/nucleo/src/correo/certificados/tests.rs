use super::*;

fn p80(salida: &str) -> Puerto80 {
    leer_puerto80(salida)
}

#[test]
fn proveedores_y_sus_archivos() {
    let claves: Vec<&str> = PROVEEDORES.iter().map(|p| p.clave).collect();
    assert_eq!(claves, ["cloudflare", "digitalocean", "ovh", "route53"]);
    let cloudflare = proveedor("cloudflare").unwrap();
    assert_eq!(cloudflare.clave_campo("api_token"), "dns_cloudflare_api_token");
    assert_eq!(cloudflare.archivo(), "/etc/letsencrypt/panel-correo-cloudflare.ini");
    assert_eq!(cloudflare.parametro("api_token"), "dns_cloudflare_api_token");
    let aws = proveedor("route53").unwrap();
    assert_eq!(aws.archivo(), "/root/.aws/credentials");
    assert_eq!(aws.parametro("aws_access_key_id"), "aws_access_key_id");
    assert!(!aws.propagacion && cloudflare.propagacion);
    assert!(proveedor("otro").is_none());
}

#[test]
fn reconoce_los_proxies() {
    assert_eq!(reconocer_proxy("jc21/Nginx-Proxy-Manager:latest"), Some(("Nginx Proxy Manager", true)));
    assert_eq!(reconocer_proxy("nginx:1.27"), Some(("nginx", false)));
    assert_eq!(reconocer_proxy("httpd"), Some(("Apache", false)));
    assert_eq!(reconocer_proxy("redis"), None);
}

#[test]
fn vigia_lleva_la_ruta_del_certificado() {
    let texto = texto_vigia("/etc/npm/live/npm-1/fullchain.pem");
    assert!(texto.starts_with("#!/bin/sh\n"));
    assert!(texto.contains("cert='/etc/npm/live/npm-1/fullchain.pem'\nestado='/var/lib/panel-correo/huella'\n"));
    assert!(texto.ends_with("doveadm reload >/dev/null 2>&1\nexit 0\n"));
    assert!(TEXTO_HOOK.contains("postfix reload >/dev/null 2>&1\n"));
}

#[test]
fn vigia_cita_una_ruta_con_comillas() {
    let texto = texto_vigia("/srv/o'brien; $(reboot)/fullchain.pem");
    assert!(texto.contains("cert='/srv/o'\"'\"'brien; $(reboot)/fullchain.pem'\nestado="), "{texto}");
}

#[test]
fn comando_del_puerto_80() {
    let fuera = cmd_puerto80("docker", None);
    assert!(fuera.starts_with("exec 2>/dev/null\necho '@@escucha@@'\nss -Hltnp 'sport = :80'"));
    assert!(fuera.contains("docker ps --format '{{.Names}}\t{{.Image}}\t{{.Ports}}'"));
    assert!(!fuera.contains("@@publica@@"));
    let dentro = cmd_puerto80("/usr/bin/mi docker", Some("ab'c"));
    assert!(dentro.contains("'/usr/bin/mi docker' port 'ab'\"'\"'c' 80/tcp"));
    assert!(dentro.contains("inspect -f '{{.HostConfig.NetworkMode}}' 'ab'\"'\"'c'"));
}

#[test]
fn puerto_80_libre() {
    let p = p80("@@escucha@@\n@@ips@@\n127.0.0.1 10.0.0.5 ::1 2001:db8::5\n@@docker@@\n");
    assert!(!p.ocupado && p.sin_docker && p.npm.is_none());
    assert_eq!(p.ips, ["10.0.0.5", "2001:db8::5"]);
    assert_eq!(texto_puerto80(&p, false), "El puerto 80 del servidor está libre: certbot puede usarlo.");
    assert!(texto_puerto80(&p, true).ends_with("habría que publicarlo (-p 80:80)."));
}

#[test]
fn puerto_80_de_un_contenedor_con_npm() {
    let p = p80("@@escucha@@\nLISTEN 0 4096 0.0.0.0:80 0.0.0.0:* users:((\"docker-proxy\",pid=1,fd=4))\n@@ips@@\n10.0.0.5\n@@docker@@\nproxy\tjc21/nginx-proxy-manager:latest\t0.0.0.0:80->80/tcp, 0.0.0.0:81->81/tcp\nweb\tmiapp\t8080/tcp\n");
    assert!(p.ocupado && !p.sin_docker);
    assert_eq!(p.npm.as_deref(), Some("proxy"));
    assert_eq!(p.proxy, Some("Nginx Proxy Manager"));
    assert_eq!(p.quien, "el contenedor «proxy» (Nginx Proxy Manager)");
    assert_eq!(
        texto_puerto80(&p, false),
        "El puerto 80 lo ocupa el contenedor «proxy» (Nginx Proxy Manager). Certbot no puede usarlo directamente: elija el proxy inverso, el desafío DNS o el certificado que ya renueva Nginx Proxy Manager."
    );
}

#[test]
fn puerto_80_de_un_programa() {
    let p = p80("@@escucha@@\nLISTEN 0 511 *:80 *:* users:((\"apache2\",pid=9,fd=4))\n@@ips@@\n@@docker@@\n");
    assert_eq!(p.quien, "el programa apache2 (Apache)");
    assert_eq!(p.proxy, Some("Apache"));
    let p = p80("@@escucha@@\ntcp 0 0 0.0.0.0:80 0.0.0.0:* LISTEN\n");
    assert_eq!(p.quien, "otro programa");
    assert!(texto_puerto80(&p, false).ends_with("elija el proxy inverso o el desafío DNS."));
    let p = p80("@@escucha@@\n@@docker@@\nweb\tmiapp:1\t0.0.0.0:80->8080/tcp\n");
    assert_eq!(p.quien, "el contenedor «web» (imagen miapp:1)");
}

#[test]
fn si_el_contenedor_recibe_el_puerto_80() {
    assert!(p80("@@publica@@\n0.0.0.0:80\nbridge\n").contenedor_publica);
    assert!(p80("@@publica@@\nhost\n").contenedor_publica);
    assert!(!p80("@@publica@@\n0.0.0.0:8080\nbridge\n").contenedor_publica);
}

#[test]
fn instrucciones_para_el_proxy() {
    let mut p = Puerto80 { ips: vec!["10.0.0.5".to_owned()], proxy: Some("nginx"), ..Puerto80::default() };
    let texto = instrucciones_proxy(&p, None);
    assert!(texto.starts_with("En nginx, reenvíe las peticiones a http://{dominios_cert}/.well-known/acme-challenge/ hacia http://10.0.0.5:{puerto_certbot}. Con nginx, por ejemplo:\n\nlocation ^~ /.well-known/acme-challenge/ {\n    proxy_pass http://10.0.0.5:{puerto_certbot};\n}\n\nDespués pulse «Obtener certificado ahora»."));
    p.npm = Some("proxy".to_owned());
    let texto = instrucciones_proxy(&p, Some("correo"));
    assert!(texto.starts_with("En Nginx Proxy Manager:\n1. Hosts › Proxy Hosts › Add Proxy Host.\n2. Domain Names: {dominios_cert}.\n3. Scheme: http. Forward Hostname / IP: correo. Forward Port: {puerto_certbot}.\n"));
    assert!(texto.ends_with("\n\nEl correo corre en el contenedor «correo». El proxy lo alcanza por su nombre si los dos comparten una red de Docker; si no, use la IP del servidor y publique el puerto de certbot en el contenedor."));
    assert!(instrucciones_proxy(&Puerto80::default(), None).contains("En el proxy inverso, reenvíe") );
    assert!(instrucciones_proxy(&Puerto80::default(), None).contains("http://la IP de este servidor:{puerto_certbot}"));
}

#[test]
fn montajes_de_un_contenedor() {
    assert_eq!(cmd_montajes("docker", "mi npm"), "docker inspect -f '{{range .Mounts}}{{.Destination}}\t{{.Source}}{{\"\\n\"}}{{end}}' 'mi npm'");
    let m = leer_montajes("/data\t/srv/npm/data\n/etc/letsencrypt\t/srv/npm/le\n\nsin tabulador\n");
    assert_eq!(m.len(), 2);
    assert_eq!(origen_de(&m, "/etc/letsencrypt").as_deref(), Some("/srv/npm/le"));
    assert_eq!(origen_de(&m, "/otra"), None);
    let propios = leer_montajes("/mnt\t/srv\n/etc/npm-le/\t/srv/npm/le/\n");
    assert_eq!(ruta_dentro(&propios, "/srv/npm/le").as_deref(), Some("/etc/npm-le"));
    assert_eq!(ruta_dentro(&propios, "/srv/npm/le/live").as_deref(), Some("/etc/npm-le/live"));
    assert_eq!(ruta_dentro(&propios, "/srv/otra").as_deref(), Some("/mnt/otra"));
    assert_eq!(ruta_dentro(&propios, "/srvx"), None);
}

#[test]
fn certificados_de_una_carpeta() {
    let cmd = cmd_listar_certificados("/etc/mi le/");
    assert!(cmd.starts_with("exec 2>/dev/null\nfor d in '/etc/mi le'/live/*/; do\n  f=\"$d\"fullchain.pem\n"));
    let c = leer_certificados("@@otra@@\nx\n@@cert:/etc/letsencrypt/live/mail.ejemplo.com/@@\nnotAfter=Mar  1 12:00:00 2027 GMT\nDNS:mail.ejemplo.com\n DNS:ejemplo.com\n@@cert:/etc/letsencrypt/live/vacio/@@\n");
    assert_eq!(c.len(), 2);
    assert_eq!(c[0].nombre(), "mail.ejemplo.com");
    assert_eq!(c[0].cert(), "/etc/letsencrypt/live/mail.ejemplo.com/fullchain.pem");
    assert_eq!(c[0].clave(), "/etc/letsencrypt/live/mail.ejemplo.com/privkey.pem");
    assert_eq!(c[0].etiqueta(), "mail.ejemplo.com: mail.ejemplo.com, ejemplo.com (vence Mar  1 12:00:00 2027 GMT)");
    assert_eq!(c[1].etiqueta(), "vacio: sin nombre");
}

#[test]
fn validacion_de_los_dominios() {
    assert_eq!(validar_dominios("mail.ejemplo.com, ejemplo.com", false), None);
    assert_eq!(validar_dominios(" ", false).as_deref(), Some("Indique al menos un dominio para el certificado."));
    assert_eq!(validar_dominios("mail", false).as_deref(), Some("«mail» no es un nombre de dominio válido."));
    assert_eq!(validar_dominios("*.ejemplo.com", false).as_deref(), Some("«*.ejemplo.com» es un comodín: solo se puede obtener con el desafío DNS."));
    assert_eq!(validar_dominios("*.Ejemplo.com", true), None);
    for hostil in ["a;b.com", "$(id).com", "-a.com", "a..com", "a.c", "a.com/x", "a.c0m"] {
        assert!(validar_dominios(hostil, true).is_some(), "{hostil}");
    }
    assert_eq!(dominios_de("A.com,  b.com\nc.com"), ["a.com", "b.com", "c.com"]);
}

#[test]
fn direcciones_ip_y_correos() {
    assert!(validar_ip("10.0.0.1") && validar_ip("2001:db8::1") && !validar_ip("10.0.0") && !validar_ip("mail.x.com"));
    assert!(correo_valido("ana@ejemplo.com"));
    for malo in ["ana", "ana@ejemplo", "ana @ejemplo.com", "a@b@c.com", "@ejemplo.com", "ana@.com", "ana@ejemplo."] {
        assert!(!correo_valido(malo), "{malo}");
    }
}

#[test]
fn nombre_y_rutas_del_certificado() {
    assert_eq!(nombre_certificado("*.Ejemplo.com, mail.ejemplo.com"), "ejemplo.com");
    assert_eq!(nombre_certificado(""), "");
    assert_eq!(
        rutas_certbot("mail.ejemplo.com"),
        ("/etc/letsencrypt/live/mail.ejemplo.com/fullchain.pem".to_owned(), "/etc/letsencrypt/live/mail.ejemplo.com/privkey.pem".to_owned())
    );
}

#[test]
fn orden_de_certbot() {
    assert_eq!(
        cmd_certbot("standalone", "mail.ejemplo.com, ejemplo.com", "", "", None, None),
        "certbot certonly --non-interactive --agree-tos --keep-until-expiring --expand --cert-name mail.ejemplo.com --register-unsafely-without-email --standalone --preferred-challenges http -d mail.ejemplo.com -d ejemplo.com"
    );
    let proxy = cmd_certbot("proxy", "mail.ejemplo.com", "ana@ejemplo.com", "8080", None, None);
    assert!(proxy.contains("-m ana@ejemplo.com --standalone --preferred-challenges http --http-01-port 8080 -d mail.ejemplo.com"));
    let dns = cmd_certbot("dns", "*.ejemplo.com", "", "", proveedor("cloudflare"), Some("30"));
    assert!(dns.contains("--cert-name ejemplo.com"));
    assert!(dns.contains("--authenticator dns-cloudflare --dns-cloudflare-credentials /etc/letsencrypt/panel-correo-cloudflare.ini --dns-cloudflare-propagation-seconds 30 -d '*.ejemplo.com'"));
    let aws = cmd_certbot("dns", "ejemplo.com", "", "", proveedor("route53"), Some("30"));
    assert!(aws.ends_with("--authenticator dns-route53 -d ejemplo.com"));
    let hostil = cmd_certbot("standalone", "a.com", "x'; rm -rf /", "", None, None);
    assert!(hostil.contains("-m 'x'\"'\"'; rm -rf /'"));
}

#[test]
fn credenciales_ida_y_vuelta() {
    let par = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    let ovh = proveedor("ovh").unwrap();
    let datos = vec![par("endpoint", "ovh-eu"), par("application_key", "ak"), par("application_secret", "as = 1"), par("consumer_key", "ck")];
    let texto = texto_credenciales(ovh, &datos);
    assert_eq!(
        texto,
        "# Credenciales de certbot para el desafío DNS (OVH). Instalado por el Panel de Administración.\ndns_ovh_endpoint = ovh-eu\ndns_ovh_application_key = ak\ndns_ovh_application_secret = as = 1\ndns_ovh_consumer_key = ck\n"
    );
    assert_eq!(leer_credenciales(ovh, &texto), datos);
    let aws = proveedor("route53").unwrap();
    let datos = vec![par("aws_access_key_id", "AKIA"), par("aws_secret_access_key", "s3cr3t")];
    assert_eq!(texto_credenciales(aws, &datos), "[default]\naws_access_key_id = AKIA\naws_secret_access_key = s3cr3t\n");
    assert_eq!(leer_credenciales(aws, "[default]\n# x = 1\naws_access_key_id=AKIA\notra = 2\n"), vec![par("aws_access_key_id", "AKIA")]);
}

#[test]
fn tareas_de_cron() {
    assert_eq!(linea_cron("/usr/local/sbin/panel-correo-certificado", true), "*/30 * * * * root /usr/local/sbin/panel-correo-certificado # panel-correo");
    assert_eq!(linea_cron_renovar("certbot renew -q", false), "17 3,15 * * * certbot renew -q # panel-correo");
    assert_eq!(
        cron_d(&["a".to_owned(), "b".to_owned()]),
        "# Instalado por el Panel de Administración (correo).\nSHELL=/bin/sh\nPATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\na\nb\n"
    );
    let actual = "0 1 * * * mio\n17 3,15 * * * viejo # panel-correo-web\n5 5 * * * otro # panel-correo-otro\n";
    assert_eq!(crontab_con(actual, &["nueva # panel-correo-web".to_owned()], "# panel-correo-web"), "0 1 * * * mio\n5 5 * * * otro # panel-correo-otro\nnueva # panel-correo-web\n");
    assert_eq!(crontab_con("", &[], MARCA_CRON), "\n");
}
