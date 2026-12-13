use super::super::doble::{Doble, FSTAB, LSBLK, bien, discos, discos_con, mal};
use super::*;

const FSTAB_SDB: &str = "UUID=3333-cccc /mnt/datos ext4 defaults,nofail 0 2\n";

fn servidor() -> Doble {
    Doble::nuevo().con(logica::COMANDO, &[discos()])
}

fn montar_datos() -> DatosMontar {
    DatosMontar { dispositivo: "sdb".into(), punto: "/mnt/datos".into(), solo_lectura: false, al_arrancar: true }
}

fn formatear_datos(r: &Doble) -> DatosFormatear {
    let filas = listar(r).unwrap().filas;
    let fila = filas.iter().find(|f| f.id == "sdb").unwrap();
    r.pedidos.borrow_mut().clear();
    DatosFormatear {
        dispositivo: "sdb".into(),
        fs: "ext4".into(),
        etiqueta: "backup".into(),
        confirmacion: "sdb".into(),
        visto: Visto::de(fila),
    }
}

fn validacion(error: ErrorOperacion) -> String {
    match error {
        ErrorOperacion::Validacion(mensaje) => mensaje,
        otro => panic!("se esperaba una validación y fue {otro:?}"),
    }
}

// --- Lista -----------------------------------------------------------------------

#[test]
fn la_lista_se_lee_sin_root() {
    let r = servidor();
    let lista = listar(&r).unwrap();
    assert_eq!(lista.aviso, None);
    assert_eq!(lista.filas.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["sda", "sda1", "sdb", "sdc"]);
    let pedido = r.pedido(logica::COMANDO);
    assert!(!pedido.como_root);
    assert_eq!(pedido.tiempo, 30);
}

#[test]
fn si_lsblk_falla_se_dice_con_el_detalle() {
    let r = Doble::nuevo().con(logica::COMANDO, &[discos_con("lsblk: unknown column\n", FSTAB)]);
    assert_eq!(
        listar(&r).unwrap_err(),
        ErrorOperacion::Fallo {
            mensaje: "No se pudo leer la lista de discos (lsblk). lsblk: unknown column".into(),
            salida: String::new()
        }
    );
    let r = Doble::nuevo().con(logica::COMANDO, &[mal("sh: no hay nada\n", 127)]);
    assert_eq!(listar(&r).unwrap_err().to_string(), "No se pudo leer la lista de discos (lsblk). sh: no hay nada");
    let r = Doble::nuevo();
    assert_eq!(listar(&r).unwrap_err().to_string(), "No se pudo leer la lista de discos (lsblk).");
}

#[test]
fn dentro_de_un_contenedor_no_hay_discos() {
    let r = servidor().en_contenedor("web");
    let lista = listar(&r).unwrap();
    assert_eq!(lista.aviso, Some(logica::aviso_contenedor("web")));
    assert!(lista.filas.is_empty());
    assert!(r.pedidos.borrow().is_empty());

    let en_contenedor = ErrorOperacion::EnContenedor(logica::aviso_contenedor("web"));
    assert_eq!(reconocer(&r).unwrap_err(), en_contenedor);
    assert_eq!(montar(&r, &montar_datos()).unwrap_err(), en_contenedor);
    assert_eq!(desmontar(&r, "sdc", false).unwrap_err(), en_contenedor);
    assert_eq!(preparar_ampliar(&r, "sda1").unwrap_err(), en_contenedor);
    assert_eq!(vista_previa_ampliar(&r, "sda1").unwrap_err(), en_contenedor);
    assert!(r.pedidos.borrow().is_empty());
}

// --- Reconocer -------------------------------------------------------------------

#[test]
fn reconocer_cuenta_lo_que_cambio() {
    let mas_grande = LSBLK.replace(r#"SIZE="53687091200""#, r#"SIZE="107374182400""#);
    let r = Doble::nuevo()
        .con(logica::COMANDO, &[discos(), discos_con(&mas_grande, FSTAB)])
        .con(logica::RECONOCER, &[bien("Releído el tamaño de sdb\nBuscados discos nuevos\n")]);
    let hecho = reconocer(&r).unwrap();
    assert!(hecho.mensaje.starts_with("Cambios: "), "{}", hecho.mensaje);
    assert!(hecho.mensaje.ends_with(". Para usar el espacio nuevo, elija la partición y pulse Ampliar."));
    assert!(hecho.mensaje.contains("/dev/sdb"), "{}", hecho.mensaje);
    assert_eq!(hecho.salida, "Releído el tamaño de sdb\nBuscados discos nuevos");
    assert_eq!(hecho.filas.iter().find(|f| f.id == "sdb").unwrap().tamano, 107374182400);
    let pedido = r.pedido(logica::RECONOCER);
    assert!(pedido.como_root);
    assert_eq!(pedido.tiempo, 60);
    assert_eq!(r.como_root(), [logica::RECONOCER]);
}

#[test]
fn reconocer_sin_cambios() {
    let r = servidor();
    assert_eq!(
        reconocer(&r).unwrap().mensaje,
        "No cambió ningún disco. Si acaba de agrandarlo en la consola, espere unos segundos y vuelva a intentarlo."
    );
}

#[test]
fn sin_root_no_se_ejecuta_nada_que_cambie() {
    let r = servidor().sin_root();
    let falta = ErrorOperacion::Remoto(ErrorRemoto::NecesitaRoot);
    assert_eq!(reconocer(&r).unwrap_err(), falta);
    assert_eq!(montar(&r, &montar_datos()).unwrap_err(), falta);
    assert_eq!(desmontar(&r, "sdc", true).unwrap_err(), falta);
    assert!(r.pedidos.borrow().is_empty());
    assert_eq!(preparar_ampliar(&r, "sda1").unwrap_err(), falta);
    let datos = formatear_datos(&r);
    assert_eq!(preparar_formatear(&r, &datos).unwrap_err(), falta);
    assert!(r.como_root().is_empty());
}

// --- Montar ----------------------------------------------------------------------

#[test]
fn montar_y_agregar_a_fstab() {
    let r = servidor();
    let hecho = montar(&r, &montar_datos()).unwrap();
    assert_eq!(hecho.mensaje, "/dev/sdb quedó montado en /mnt/datos. Se montará también al arrancar.");
    assert_eq!(
        hecho.salida,
        "$ mkdir -p /mnt/datos\n$ mount /dev/sdb /mnt/datos\n$ Agregar a /etc/fstab: UUID=3333-cccc /mnt/datos ext4 \
         defaults,nofail 0 2"
    );
    assert_eq!(hecho.filas.len(), 4);
    assert_eq!(r.como_root(), ["mkdir -p /mnt/datos", "mount /dev/sdb /mnt/datos", fstab::ESCRIBIR_FSTAB]);
    assert_eq!(r.pedido(fstab::ESCRIBIR_FSTAB).entrada, Some(format!("{FSTAB}{FSTAB_SDB}")));
    let comprobar = r.pedido("if [ -e /mnt/datos ]");
    assert!(!comprobar.como_root);
    // La lectura va antes de tocar nada, y otra vez al final.
    let pedidos = r.pedidos.borrow();
    assert_eq!(pedidos[0].comando, logica::COMANDO);
    assert_eq!(pedidos.last().unwrap().comando, logica::COMANDO);
}

#[test]
fn montar_sin_fstab_no_lo_toca() {
    let r = servidor();
    let datos = DatosMontar { al_arrancar: false, solo_lectura: true, ..montar_datos() };
    let hecho = montar(&r, &datos).unwrap();
    assert_eq!(hecho.mensaje, "/dev/sdb quedó montado en /mnt/datos.");
    assert_eq!(r.como_root(), ["mkdir -p /mnt/datos", "mount -o ro /dev/sdb /mnt/datos"]);
}

#[test]
fn si_fstab_falla_queda_montado_y_se_avisa() {
    let r = servidor().con(fstab::ESCRIBIR_FSTAB, &[mal("findmnt: error de sintaxis\n", 1)]);
    let hecho = montar(&r, &montar_datos()).unwrap();
    assert_eq!(
        hecho.mensaje,
        "/dev/sdb quedó montado en /mnt/datos. Pero no se pudo agregar a /etc/fstab, así que no se montará al \
         arrancar: findmnt: error de sintaxis"
    );
    assert!(hecho.salida.ends_with("defaults,nofail 0 2\nfindmnt: error de sintaxis"), "{}", hecho.salida);
}

#[test]
fn si_mount_falla_se_muestra_la_salida() {
    let r = servidor().con("mount ", &[mal("mount: wrong fs type\n", 32)]);
    assert_eq!(
        montar(&r, &montar_datos()).unwrap_err(),
        ErrorOperacion::Fallo {
            mensaje: "No se pudo montar /dev/sdb: mount: wrong fs type".into(),
            salida: "$ mkdir -p /mnt/datos\n$ mount /dev/sdb /mnt/datos\nmount: wrong fs type".into(),
        }
    );
    assert_eq!(r.como_root().len(), 2);

    let r = servidor().con("mkdir ", &[mal("", 1)]);
    assert_eq!(montar(&r, &montar_datos()).unwrap_err().to_string(), "No se pudo montar /dev/sdb: error desconocido");
}

#[test]
fn un_punto_invalido_no_llega_al_servidor() {
    let r = servidor();
    for punto in ["/mnt/mis datos", "/etc/algo", "/mnt/$(reboot)", "/mnt/../etc", ""] {
        let datos = DatosMontar { punto: punto.into(), ..montar_datos() };
        assert!(matches!(montar(&r, &datos), Err(ErrorOperacion::Validacion(_))), "{punto}");
        assert!(matches!(vista_previa_montar(&r, &datos), Err(ErrorOperacion::Validacion(_))), "{punto}");
    }
    assert!(r.como_root().is_empty());
    assert!(r.pedidos.borrow().iter().all(|p| p.comando == logica::COMANDO));
    let datos = DatosMontar { dispositivo: "sdz".into(), ..montar_datos() };
    assert_eq!(validacion(montar(&r, &datos).unwrap_err()), "El dispositivo «sdz» ya no está. Actualice la lista.");
}

#[test]
fn la_carpeta_ocupada_se_rechaza() {
    let r = servidor().con("if [ -e", &[bien("NO_VACIA\nMONTADO\n")]);
    assert_eq!(validacion(montar(&r, &montar_datos()).unwrap_err()), "Ya hay algo montado en /mnt/datos.");
    assert!(r.como_root().is_empty());
}

#[test]
fn vista_previa_de_montar() {
    let r = servidor().con("if [ -e", &[bien("NO_VACIA\n")]);
    let vista = vista_previa_montar(&r, &montar_datos()).unwrap();
    assert_eq!(vista.titulo, "Montar /dev/sdb en /mnt/datos");
    assert_eq!(
        vista.comandos,
        [
            "mkdir -p /mnt/datos",
            "mount /dev/sdb /mnt/datos",
            "# Línea nueva en /etc/fstab:\nUUID=3333-cccc /mnt/datos ext4 defaults,nofail 0 2"
        ]
    );
    assert_eq!(vista.avisos.len(), 1);
    assert!(r.como_root().is_empty());
}

// --- Desmontar -------------------------------------------------------------------

#[test]
fn desmontar_y_quitar_de_fstab() {
    let r = servidor();
    let hecho = desmontar(&r, "sdc", true).unwrap();
    assert_eq!(hecho.mensaje, "/srv/web quedó desmontado. Se quitó de /etc/fstab.");
    assert_eq!(
        hecho.salida,
        "$ umount /srv/web\n$ Quitar de /etc/fstab: UUID=4444-dddd /srv/web xfs defaults,nofail 0 0"
    );
    assert_eq!(r.como_root(), ["umount /srv/web", fstab::ESCRIBIR_FSTAB]);
    assert_eq!(
        r.pedido(fstab::ESCRIBIR_FSTAB).entrada.as_deref(),
        Some("# /etc/fstab\nLABEL=cloudimg-rootfs / ext4 discard,errors=remount-ro 0 1\n")
    );
}

#[test]
fn el_fstab_que_se_escribe_siempre_termina_en_salto() {
    let fstab_medio = "# /etc/fstab\nUUID=4444-dddd /srv/web xfs defaults,nofail 0 0\nLABEL=cloudimg-rootfs / ext4 discard 0 1";
    let r = Doble::nuevo().con(logica::COMANDO, &[discos_con(LSBLK, fstab_medio)]);
    let hecho = desmontar(&r, "sdc", true).unwrap();
    assert_eq!(hecho.mensaje, "/srv/web quedó desmontado. Se quitó de /etc/fstab.");
    assert_eq!(
        r.pedido(fstab::ESCRIBIR_FSTAB).entrada.as_deref(),
        Some("# /etc/fstab\nLABEL=cloudimg-rootfs / ext4 discard 0 1\n")
    );
}

#[test]
fn si_lsblk_no_devuelve_discos_no_se_vuelca_toda_la_salida() {
    let r = Doble::nuevo().con(logica::COMANDO, &[discos_con("", FSTAB)]);
    assert_eq!(
        listar(&r).unwrap_err().to_string(),
        "No se pudo leer la lista de discos (lsblk). lsblk no devolvió ningún disco."
    );
}

#[test]
fn desmontar_sin_tocar_fstab() {
    let r = servidor();
    assert_eq!(desmontar(&r, "sdc", false).unwrap().mensaje, "/srv/web quedó desmontado.");
    assert_eq!(r.como_root(), ["umount /srv/web"]);

    let r = Doble::nuevo().con(logica::COMANDO, &[discos_con(LSBLK, "# nada\n")]);
    assert_eq!(desmontar(&r, "sdc", true).unwrap().mensaje, "/srv/web quedó desmontado. No figuraba en /etc/fstab.");
    assert_eq!(r.como_root(), ["umount /srv/web"]);

    let r = servidor().con(fstab::ESCRIBIR_FSTAB, &[mal("no se pudo\n", 1)]);
    assert_eq!(
        desmontar(&r, "sdc", true).unwrap().mensaje,
        "/srv/web quedó desmontado. Pero no se pudo quitar de /etc/fstab: no se pudo"
    );
}

#[test]
fn desmontar_ocupado_dice_quien_lo_usa() {
    let r = servidor()
        .con("umount ", &[mal("umount: /srv/web: target is busy.\n", 32)])
        .con("fuser ", &[bien("/srv/web: root 812 ..c.. nginx\n")]);
    assert_eq!(
        desmontar(&r, "sdc", true).unwrap_err(),
        ErrorOperacion::Fallo {
            mensaje: "No se pudo desmontar /srv/web: está en uso. Cierre los programas que lo usan y vuelva a \
                      intentarlo.\n\nLo están usando:\n/srv/web: root 812 ..c.. nginx"
                .into(),
            salida: "$ umount /srv/web\numount: /srv/web: target is busy.\n/srv/web: root 812 ..c.. nginx".into(),
        }
    );
    assert_eq!(r.como_root(), ["umount /srv/web", "fuser -vm /srv/web 2>&1; exit 0"]);

    let r = servidor().con("umount ", &[mal("umount: /srv/web: not mounted.\n", 32)]);
    assert_eq!(
        desmontar(&r, "sdc", false).unwrap_err().to_string(),
        "No se pudo desmontar /srv/web: umount: /srv/web: not mounted."
    );
}

#[test]
fn lo_del_sistema_no_se_desmonta() {
    let r = servidor();
    assert_eq!(
        validacion(desmontar(&r, "sda1", false).unwrap_err()),
        "/ es parte del sistema: no se puede desmontar desde aquí."
    );
    assert!(r.como_root().is_empty());
}

// --- Ampliar ---------------------------------------------------------------------

#[test]
fn ampliar_corre_el_guion_como_root() {
    let r = servidor().con("echo '>>", &[bien(">> Agrandar\nCHANGED\n")]);
    let vista = vista_previa_ampliar(&r, "sda1").unwrap();
    assert_eq!(vista.titulo, "Ampliar /dev/sda1");
    assert_eq!(vista.comandos, ["growpart /dev/sda 1", "resize2fs /dev/sda1"]);
    assert!(r.como_root().is_empty());

    let trabajo = preparar_ampliar(&r, "sda1").unwrap();
    assert_eq!(trabajo.titulo, "Ampliación de /dev/sda1");
    assert!(r.como_root().is_empty());
    let mut lineas = Vec::new();
    let fin = trabajo.correr(&r, &mut |linea| lineas.push(linea.to_owned())).unwrap();
    assert_eq!(
        fin,
        Final {
            ok: true,
            estado: "Ampliación de /dev/sda1: terminada.".into(),
            encabezado: "El disco se amplió correctamente.".into()
        }
    );
    assert_eq!(lineas, [">> Agrandar", "CHANGED"]);
    let pedido = r.pedido("echo '>>");
    assert!(pedido.como_root);
    assert_eq!(pedido.tiempo, 3600);
    assert!(pedido.comando.contains("growpart /dev/sda 1; r=$?"));
}

#[test]
fn ampliar_que_falla_dice_el_codigo() {
    let r = servidor().con("echo '>>", &[mal("resize2fs: error\n", 1)]);
    let fin = preparar_ampliar(&r, "sda1").unwrap().correr(&r, &mut |_| {}).unwrap();
    assert_eq!(
        fin,
        Final {
            ok: false,
            estado: "Ampliación de /dev/sda1: falló.".into(),
            encabezado: "La ampliación falló (código 1). La salida dice por qué.".into()
        }
    );
    assert_eq!(
        validacion(preparar_ampliar(&r, "sda").unwrap_err()),
        "Tiene particiones: elija la partición que quiere ampliar."
    );
}

// --- Formatear -------------------------------------------------------------------

#[test]
fn formatear_feliz() {
    let r = servidor().con("echo '>>", &[bien("mke2fs 1.47\n")]);
    let datos = formatear_datos(&r);
    let vista = vista_previa_formatear(&r, &datos).unwrap();
    assert_eq!(vista.titulo, "Formatear /dev/sdb como ext4");
    assert_eq!(
        vista.comandos,
        ["wipefs -a /dev/sdb", "mkfs.ext4 -F -L backup /dev/sdb", "udevadm settle --timeout=15"]
    );
    assert!(r.como_root().is_empty());

    let trabajo = preparar_formatear(&r, &datos).unwrap();
    assert_eq!(trabajo.titulo, "Formateo de /dev/sdb");
    let mut lineas = Vec::new();
    let fin = trabajo.correr(&r, &mut |linea| lineas.push(linea.to_owned())).unwrap();
    assert_eq!(
        fin,
        Final {
            ok: true,
            estado: "Formateo de /dev/sdb: terminado.".into(),
            encabezado: "/dev/sdb quedó formateado como ext4. Para usarlo, elíjalo y pulse Montar.".into()
        }
    );
    assert_eq!(lineas, ["mke2fs 1.47"]);
    assert_eq!(r.como_root().len(), 1);
    assert_eq!(r.pedido("echo '>>").tiempo, 3600);
}

#[test]
fn si_el_disco_cambio_no_se_formatea() {
    let r = servidor();
    let datos = formatear_datos(&r);
    // Otro disco tomó el nombre entre la lista y la confirmación.
    let otro = LSBLK.replace("3333-cccc", "9999-ffff");
    let r = Doble::nuevo().con(logica::COMANDO, &[discos_con(&otro, FSTAB)]);
    let cambio = "/dev/sdb cambió desde que se leyó la lista. Actualice la lista y vuelva a elegirlo.";
    assert_eq!(validacion(preparar_formatear(&r, &datos).unwrap_err()), cambio);
    assert_eq!(validacion(vista_previa_formatear(&r, &datos).unwrap_err()), cambio);

    let r = servidor();
    let mal_confirmado = DatosFormatear { confirmacion: "sdc".into(), ..datos.clone() };
    assert_eq!(validacion(preparar_formatear(&r, &mal_confirmado).unwrap_err()), "Para confirmar, escriba sdb.");
    let montado = DatosFormatear { dispositivo: "sdc".into(), confirmacion: "sdc".into(), ..datos };
    assert_eq!(
        validacion(preparar_formatear(&r, &montado).unwrap_err()),
        "Está montado en /srv/web: desmóntelo primero."
    );
    assert!(r.como_root().is_empty());
}

#[test]
fn formatear_quita_antes_la_linea_de_fstab() {
    let con_linea = format!("{FSTAB}{FSTAB_SDB}");
    let r = Doble::nuevo().con(logica::COMANDO, &[discos_con(LSBLK, &con_linea)]).con("echo '>>", &[bien("listo\n")]);
    let datos = formatear_datos(&r);
    let vista = vista_previa_formatear(&r, &datos).unwrap();
    assert_eq!(vista.comandos[..2], ["# Líneas que se quitan de /etc/fstab:", FSTAB_SDB.trim_end()]);
    assert_eq!(vista.comandos.len(), 5);

    let mut lineas = Vec::new();
    let fin = preparar_formatear(&r, &datos).unwrap().correr(&r, &mut |l| lineas.push(l.to_owned())).unwrap();
    assert!(fin.ok);
    assert_eq!(lineas, [format!(">> Quitar de /etc/fstab: {}", FSTAB_SDB.trim_end()), "listo".to_owned()]);
    let root = r.como_root();
    assert_eq!(root[0], fstab::ESCRIBIR_FSTAB);
    assert!(root[1].contains("mkfs.ext4 -F -L backup /dev/sdb"));
    assert_eq!(r.pedido(fstab::ESCRIBIR_FSTAB).entrada.as_deref(), Some(FSTAB));
}

#[test]
fn si_fstab_no_se_puede_corregir_no_se_formatea() {
    let con_linea = format!("{FSTAB}{FSTAB_SDB}");
    let r = Doble::nuevo()
        .con(logica::COMANDO, &[discos_con(LSBLK, &con_linea)])
        .con(fstab::ESCRIBIR_FSTAB, &[mal("findmnt: error\n", 1)]);
    let datos = formatear_datos(&r);
    let mut lineas = Vec::new();
    let fin = preparar_formatear(&r, &datos).unwrap().correr(&r, &mut |l| lineas.push(l.to_owned())).unwrap();
    assert_eq!(
        fin,
        Final {
            ok: false,
            estado: "Formateo de /dev/sdb: falló.".into(),
            encabezado: "No se pudo quitar el dispositivo de /etc/fstab, así que no se formateó. La salida dice por \
                         qué."
                .into()
        }
    );
    assert_eq!(lineas[1], "findmnt: error");
    assert_eq!(r.como_root(), [fstab::ESCRIBIR_FSTAB]);
}

#[test]
fn formatear_que_falla_dice_el_codigo() {
    let r = servidor().con("echo '>>", &[mal("mkfs.ext4: Device busy\n", 1)]);
    let datos = formatear_datos(&r);
    let fin = preparar_formatear(&r, &datos).unwrap().correr(&r, &mut |_| {}).unwrap();
    assert_eq!(fin.estado, "Formateo de /dev/sdb: falló.");
    assert_eq!(fin.encabezado, "El formateo falló (código 1). La salida dice por qué.");
}

#[test]
fn si_la_conexion_se_cae_se_dice() {
    struct Caida;
    impl Remoto for Caida {
        fn correr(&self, _: &str, _: bool, _: Option<&str>, _: u64) -> Result<ResultadoComando, ErrorRemoto> {
            Err(ErrorRemoto::ConexionPerdida)
        }
        fn correr_seguido(
            &self,
            comando: &str,
            como_root: bool,
            _entrada: Option<&str>,
            tiempo: u64,
            _cancelacion: Option<&crate::cancelacion::Cancelacion>,
            al_llegar: &mut dyn FnMut(&str),
        ) -> Result<ResultadoComando, ErrorRemoto> {
            self.correr_en_vivo(comando, como_root, tiempo, al_llegar)
        }

        fn correr_en_vivo(
            &self,
            _: &str,
            _: bool,
            _: u64,
            _: &mut dyn FnMut(&str),
        ) -> Result<ResultadoComando, ErrorRemoto> {
            Err(ErrorRemoto::ConexionPerdida)
        }
        fn correr_binario(
            &self,
            _: &str,
            _: bool,
            _: Option<&mut dyn std::io::Read>,
            _: Option<&mut dyn std::io::Write>,
            _: Option<&crate::cancelacion::Cancelacion>,
            _: &mut dyn FnMut(u64),
        ) -> Result<ResultadoComando, ErrorRemoto> {
            Err(ErrorRemoto::ConexionPerdida)
        }

        fn es_root(&self) -> bool {
            true
        }

        fn exigir_root(&self) -> Result<(), ErrorRemoto> {
            Ok(())
        }
        fn nombre_contenedor(&self) -> Option<String> {
            None
        }
    }
    let perdida = ErrorOperacion::Remoto(ErrorRemoto::ConexionPerdida);
    assert_eq!(listar(&Caida).unwrap_err(), perdida);
    assert_eq!(reconocer(&Caida).unwrap_err(), perdida);
    assert_eq!(montar(&Caida, &montar_datos()).unwrap_err(), perdida);
    let r = servidor();
    let trabajo = preparar_ampliar(&r, "sda1").unwrap();
    assert_eq!(trabajo.correr(&Caida, &mut |_| {}).unwrap_err(), ErrorRemoto::ConexionPerdida);
}
