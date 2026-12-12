use super::fstab;
use super::pruebas::*;
use super::*;

fn fila<'a>(lectura: &'a Lectura, id: &str) -> &'a Fila {
    buscar(lectura, id).unwrap()
}

fn motivo(lectura: &Lectura, id: &str, accion: Accion) -> String {
    fila(lectura, id).acciones.motivo(accion).unwrap_or("").to_owned()
}

#[test]
fn filas_en_orden_y_niveles() {
    let lectura = leer(&salida());
    let ids: Vec<&str> = lectura.filas.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["sda", "sda1", "sda14", "sda15", "sdb", "sdc"]);
    assert_eq!(fila(&lectura, "sda").nivel, 0);
    assert_eq!(fila(&lectura, "sda1").nivel, 1);
    assert_eq!(fila(&lectura, "sda1").padre, "sda");
    assert_eq!(fila(&lectura, "sda").hijos, 3);
}

#[test]
fn datos_de_una_particion() {
    let lectura = leer(&salida());
    let raiz = fila(&lectura, "sda1");
    assert_eq!(raiz.fs, "ext4");
    assert_eq!(raiz.punto, "/");
    assert_eq!(raiz.particion, Some(1));
    assert_eq!(raiz.ruta, "/dev/sda1");
    assert_eq!(raiz.uso, "3.0 GB de 9.7 GB (31%)");
    assert!(raiz.en_fstab);
    assert_eq!(raiz.tamano_texto, "9.9 GB");
}

#[test]
fn libre_detras_de_la_ultima_particion() {
    let lectura = leer(&salida());
    // 20 GB de disco, la partición termina cerca de los 10 GB.
    let libre = fila(&lectura, "sda1").libre;
    assert!(libre > 9 * GB && libre < 11 * GB, "{libre}");
    assert_eq!(fila(&lectura, "sda1").libre_texto, tamano_bytes(libre));
    // Entre sda14 y sda15 no queda nada que valga la pena.
    assert_eq!(fila(&lectura, "sda14").libre, 0);
    assert_eq!(fila(&lectura, "sda14").libre_texto, "");
}

#[test]
fn que_se_puede_hacer_con_cada_fila() {
    let lectura = leer(&salida());
    let raiz = &fila(&lectura, "sda1").acciones;
    assert_eq!(raiz.ampliar, None);
    assert_eq!(raiz.montar.as_deref(), Some("Ya está montado en /."));
    assert_eq!(raiz.desmontar.as_deref(), Some("/ es parte del sistema: no se puede desmontar desde aquí."));
    assert_eq!(motivo(&lectura, "sda", Accion::Montar), "Tiene particiones: elija una de ellas.");
    assert!(motivo(&lectura, "sda15", Accion::Desmontar).contains("sistema"));
    // Un disco entero con ext4, sin montar: se monta y se amplía.
    let datos = &fila(&lectura, "sdb").acciones;
    assert_eq!(datos.montar, None);
    assert_eq!(datos.ampliar, None);
    assert_eq!(datos.desmontar.as_deref(), Some("No está montado."));
    // xfs montado fuera del sistema: se desmonta y se amplía.
    let web = &fila(&lectura, "sdc").acciones;
    assert_eq!(web.desmontar, None);
    assert_eq!(web.ampliar, None);
    assert_eq!(
        motivo(&lectura, "sda14", Accion::Montar),
        "No tiene un sistema de archivos (está sin formatear)."
    );
}

#[test]
fn xfs_sin_montar_no_se_amplia() {
    let lsblk = LSBLK.replace(r#"MOUNTPOINT="/srv/web""#, r#"MOUNTPOINT="""#);
    let lectura = leer(&salida_con(&lsblk, FSTAB));
    assert_eq!(
        motivo(&lectura, "sdc", Accion::Ampliar),
        "Un sistema xfs solo se amplía montado: móntelo primero."
    );
}

#[test]
fn escapes_de_lsblk() {
    let lsblk = concat!(
        r#"NAME="sdd" KNAME="sdd" PKNAME="" TYPE="disk" SIZE="1" "#,
        r#"FSTYPE="ext4" MOUNTPOINT="/mnt/mis\x20datos" "#,
        r#"LABEL="a\xc3\xb1o" UUID="u" RO="0""#,
        "\n"
    );
    let lectura = leer(&salida_con(lsblk, FSTAB));
    assert_eq!(lectura.filas[0].punto, "/mnt/mis datos");
    assert_eq!(lectura.filas[0].etiqueta, "año");
}

#[test]
fn un_valor_con_comillas_escapadas_no_corta_el_campo() {
    let lsblk = r#"NAME="sdd" KNAME="sdd" LABEL="a\"b" UUID="u" SIZE="5""#;
    let lectura = leer(&salida_con(&format!("{lsblk}\n"), FSTAB));
    assert_eq!(lectura.filas[0].etiqueta, r#"a\"b"#);
    assert_eq!(lectura.filas[0].uuid, "u");
    assert_eq!(lectura.filas[0].tamano, 5);
}

#[test]
fn lsblk_que_falla() {
    let lectura = leer(&salida_con("lsblk: unknown column\n", FSTAB));
    assert!(lectura.lsblk_falla);
    assert!(lectura.filas.is_empty());
    assert_eq!(lectura.lsblk, "lsblk: unknown column");
}

#[test]
fn sin_la_parte_de_lsblk_tambien_falla() {
    let lectura = leer("sh: lsblk: not found\n");
    assert!(lectura.lsblk_falla);
    assert_eq!(lectura.lsblk, "");
}

#[test]
fn buscar_un_dispositivo() {
    let lectura = leer(&salida());
    assert_eq!(buscar(&lectura, "sdb").unwrap().fs, "ext4");
    assert_eq!(
        buscar(&lectura, "sdz").unwrap_err(),
        "El dispositivo «sdz» ya no está. Actualice la lista."
    );
}

#[test]
fn exigir_devuelve_el_motivo() {
    let lectura = leer(&salida());
    assert_eq!(exigir(fila(&lectura, "sdb"), Accion::Montar), Ok(()));
    assert_eq!(exigir(fila(&lectura, "sdb"), Accion::Desmontar), Err("No está montado.".to_owned()));
}

#[test]
fn herramientas_y_fstab_de_la_lectura() {
    let lectura = leer(&salida());
    assert!(lectura.herramientas.contains("growpart"));
    assert!(!lectura.herramientas.contains("mkfs.vfat"));
    assert_eq!(lectura.fstab, FSTAB);
    assert!(!lectura.lsblk_falla);
}

#[test]
fn un_fstab_sin_salto_final_no_se_come_las_herramientas() {
    let lectura = leer(&salida_con(LSBLK, FSTAB.trim_end_matches('\n')));
    assert!(lectura.herramientas.contains("growpart"));
    assert_eq!(lectura.fstab, FSTAB);
    assert_eq!(fstab::entradas(&lectura.fstab).len(), fstab::entradas(FSTAB).len());
}

#[test]
fn un_fstab_vacio_queda_vacio() {
    assert_eq!(leer(&salida_con(LSBLK, "")).fstab, "");
}

#[test]
fn quitar_una_linea_del_medio_del_fstab_leido_deja_el_salto_final() {
    let lectura = leer(&salida());
    let (nuevo, quitadas) = fstab::quitar(&lectura.fstab, fila(&lectura, "sda15"), "/boot/efi");
    assert_eq!(quitadas, ["LABEL=UEFI /boot/efi vfat umask=0077 0 1"]);
    assert!(nuevo.ends_with("0 0\n"), "{nuevo:?}");
}

// --- Diferencias -------------------------------------------------------------

#[test]
fn diferencias_de_tamano_nuevo_y_quitado() {
    let antes = leer(&salida()).filas;
    let lsblk = LSBLK
        .replace(r#"SIZE="53687091200""#, r#"SIZE="107374182400""#)
        .replace(r#"NAME="sdc" KNAME="sdc""#, r#"NAME="sde" KNAME="sde""#);
    let despues = leer(&salida_con(&lsblk, FSTAB)).filas;
    let cambios = diferencias(&antes, &despues);
    assert_eq!(
        cambios,
        ["/dev/sdb: 50.0 GB → 100.0 GB", "Nuevo: /dev/sde (10.0 GB)", "Ya no está: /dev/sdc"]
    );
}

#[test]
fn sin_diferencias() {
    let filas = leer(&salida()).filas;
    assert!(diferencias(&filas, &filas).is_empty());
}

// --- fstab ---------------------------------------------------------------------

#[test]
fn agregar_sin_salto_final() {
    assert_eq!(fstab::agregar("a b", "c d"), "a b\nc d\n");
    assert_eq!(fstab::agregar("", "c d"), "c d\n");
    assert_eq!(fstab::agregar("a b\n", "c d"), "a b\nc d\n");
}

#[test]
fn quitar_por_punto_o_por_uuid() {
    let lectura = leer(&salida());
    let (nuevo, quitadas) = fstab::quitar(FSTAB, fila(&lectura, "sdc"), "/srv/web");
    assert_eq!(quitadas, ["UUID=4444-dddd /srv/web xfs defaults,nofail 0 0"]);
    assert_eq!(
        nuevo,
        "# /etc/fstab\nLABEL=cloudimg-rootfs / ext4 discard,errors=remount-ro 0 1\n\
         LABEL=UEFI /boot/efi vfat umask=0077 0 1\n"
    );
}

#[test]
fn quitar_deja_lo_ajeno_identico_aunque_falte_el_salto_final() {
    let lectura = leer(&salida());
    let texto = "# nota\n\n  UUID=otro   /mnt/x  ext4 defaults 0 2\nUUID=3333-cccc /mnt/d ext4 defaults 0 2";
    let (nuevo, quitadas) = fstab::quitar(texto, fila(&lectura, "sdb"), "");
    assert_eq!(quitadas, ["UUID=3333-cccc /mnt/d ext4 defaults 0 2"]);
    assert_eq!(nuevo, "# nota\n\n  UUID=otro   /mnt/x  ext4 defaults 0 2\n");
}

#[test]
fn punto_escapado_en_fstab() {
    let texto = "UUID=x /mnt/mis\\040datos ext4 defaults 0 2\n";
    assert_eq!(fstab::entradas(texto), [("UUID=x".to_owned(), "/mnt/mis datos".to_owned())]);
}

#[test]
fn los_comentarios_no_cuentan() {
    let lectura = leer(&salida());
    let texto = "#UUID=3333-cccc /mnt/datos ext4 defaults 0 2\n";
    let sdb = fila(&lectura, "sdb");
    assert!(!fstab::en_fstab(texto, sdb));
    let (nuevo, quitadas) = fstab::quitar(texto, sdb, "/mnt/datos");
    assert!(quitadas.is_empty());
    assert_eq!(nuevo, texto);
}

#[test]
fn figura_en_fstab_por_etiqueta_por_ruta_o_por_punto() {
    let lectura = leer(&salida());
    let sdb = fila(&lectura, "sdb");
    assert!(fstab::en_fstab("LABEL=datos /otro ext4 defaults 0 2\n", sdb));
    assert!(fstab::en_fstab("/dev/sdb /otro ext4 defaults 0 2\n", sdb));
    assert!(fstab::en_fstab("/dev/disk/by-uuid/3333-cccc /otro ext4 defaults 0 2\n", sdb));
    assert!(!fstab::en_fstab("UUID=9 /otro ext4 defaults 0 2\n", sdb));
    // Montado: también cuenta la línea de su punto de montaje.
    assert!(fstab::en_fstab("/dev/raro /srv/web xfs defaults 0 0\n", fila(&lectura, "sdc")));
}

#[test]
fn linea_de_fstab() {
    assert_eq!(fstab::linea("u", "/d", "xfs", true), "UUID=u /d xfs defaults,nofail,ro 0 0");
    assert_eq!(fstab::linea("u", "/d", "ext4", false), "UUID=u /d ext4 defaults,nofail 0 2");
    assert_eq!(fstab::linea("u", "/d", "vfat", false), "UUID=u /d vfat defaults,nofail 0 2");
}

// --- Otros motivos ----------------------------------------------------------------

#[test]
fn que_se_puede_formatear() {
    let lectura = leer(&salida());
    assert_eq!(fila(&lectura, "sdb").acciones.formatear, None); // datos, sin montar
    assert!(motivo(&lectura, "sda", Accion::Formatear).contains("particiones"));
    assert_eq!(motivo(&lectura, "sda1", Accion::Formatear), "Está montado en /: desmóntelo primero.");
    assert_eq!(
        motivo(&lectura, "sda14", Accion::Formatear),
        "Está en el disco del sistema (/dev/sda): no se formatea desde aquí."
    );
    assert!(motivo(&lectura, "sdc", Accion::Formatear).contains("montado en /srv/web"));
}

#[test]
fn otros_motivos_para_no_formatear() {
    let lsblk = concat!(
        r#"NAME="sdd" KNAME="sdd" PKNAME="" TYPE="disk" SIZE="10737418240" FSTYPE="LVM2_member" MOUNTPOINT="" LABEL="" UUID="l" RO="0""#,
        "\n",
        r#"NAME="sde" KNAME="sde" PKNAME="" TYPE="disk" SIZE="10737418240" FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="1""#,
        "\n",
        r#"NAME="sdf" KNAME="sdf" PKNAME="" TYPE="disk" SIZE="10737418240" FSTYPE="swap" MOUNTPOINT="[SWAP]" LABEL="" UUID="s" RO="0""#,
        "\n",
        r#"NAME="sdg" KNAME="sdg" PKNAME="" TYPE="disk" SIZE="10737418240" FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="0""#,
        "\n",
        r#"NAME="sdg1" KNAME="sdg1" PKNAME="sdg" TYPE="part" SIZE="1024" FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="0""#,
        "\n",
        r#"NAME="sdg5" KNAME="sdg5" PKNAME="sdg" TYPE="part" SIZE="5368709120" FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="0""#,
        "\n",
    );
    let lectura = leer(&salida_con(lsblk, FSTAB));
    assert!(motivo(&lectura, "sdd", Accion::Formatear).contains("LVM"));
    assert_eq!(motivo(&lectura, "sde", Accion::Formatear), "Es de solo lectura.");
    assert!(motivo(&lectura, "sdf", Accion::Formatear).contains("swap"));
    assert!(motivo(&lectura, "sdg1", Accion::Formatear).contains("chico")); // extendida de MBR
    assert_eq!(fila(&lectura, "sdg5").acciones.formatear, None);
    assert_eq!(
        motivo(&lectura, "sdf", Accion::Desmontar),
        "Es espacio de intercambio (swap): no se desmonta."
    );
    assert!(motivo(&lectura, "sdd", Accion::Montar).contains("LVM"));
}

#[test]
fn un_volumen_sobre_varios_discos_sale_una_vez() {
    let lsblk = concat!(
        r#"NAME="sda" KNAME="sda" PKNAME="" TYPE="disk" SIZE="100""#,
        "\n",
        r#"NAME="md0" KNAME="md0" PKNAME="sda" TYPE="raid1" SIZE="90" FSTYPE="ext4" MOUNTPOINT="/datos""#,
        "\n",
        r#"NAME="sdb" KNAME="sdb" PKNAME="" TYPE="disk" SIZE="100""#,
        "\n",
        r#"NAME="md0" KNAME="md0" PKNAME="sdb" TYPE="raid1" SIZE="90" FSTYPE="ext4" MOUNTPOINT="/datos""#,
        "\n",
    );
    let lectura = leer(&salida_con(lsblk, ""));
    let ids: Vec<&str> = lectura.filas.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["sda", "md0", "sdb"]);
    assert_eq!(motivo(&lectura, "md0", Accion::Ampliar), "Solo se amplían particiones y discos enteros.");
}

#[test]
fn carpetas_del_sistema() {
    for punto in ["/", "/var", "/etc", "/etc/algo", "/usr/local", "/boot/efi", "//etc/", "/mnt/../etc"] {
        assert!(es_del_sistema(punto), "{punto}");
    }
    for punto in ["/var/lib/docker", "/mnt", "/srv/web", "/etcetera", "/home"] {
        assert!(!es_del_sistema(punto), "{punto}");
    }
}

// --- Lo que muestra la tabla -----------------------------------------------------

#[test]
fn celdas_de_la_tabla() {
    let lectura = leer(&salida());
    assert_eq!(
        fila(&lectura, "sda").celdas(),
        ["/dev/sda", "Disco", "20.0 GB", "—", "—", "—", "10.0 GB", "—"].map(String::from)
    );
    let raiz = fila(&lectura, "sda1").celdas();
    assert_eq!(raiz[0], "/dev/sda1, de /dev/sda");
    assert_eq!(raiz[1], "Partición");
    assert_eq!(raiz[3], "ext4");
    assert_eq!(raiz[4], "/ (al arrancar)");
    assert_eq!(raiz[5], "3.0 GB de 9.7 GB (31%)");
    assert_eq!(raiz[7], "cloudimg-rootfs");
    assert_eq!(nombre_tipo("lvm"), "Volumen LVM");
    assert_eq!(nombre_tipo("rom"), "rom");
}

#[test]
fn detalle_de_la_fila_elegida() {
    let lectura = leer(&salida());
    assert_eq!(detalle(None), "Elija un disco o una partición de la tabla.");
    assert_eq!(
        detalle(Some(fila(&lectura, "sdb"))),
        "/dev/sdb. No se puede desmontar: No está montado."
    );
    assert_eq!(
        detalle(Some(fila(&lectura, "sdc"))),
        "/dev/sdc. No se puede montar: Ya está montado en /srv/web. No se puede formatear: Está montado en \
         /srv/web: desmóntelo primero."
    );
    let lsblk = r#"NAME="sdx" KNAME="sdx" TYPE="disk" SIZE="10737418240" FSTYPE="ext4" MOUNTPOINT="/datos""#;
    let lectura = leer(&salida_con(&format!("{lsblk}\n"), ""));
    assert_eq!(detalle(Some(fila(&lectura, "sdx"))).matches("No se puede").count(), 2);
}

#[test]
fn los_comandos_son_los_del_original() {
    assert!(COMANDO.starts_with(
        "echo '==LSBLK=='; LC_ALL=C lsblk -P -b -e 1,7,11 -o NAME,KNAME,PKNAME,TYPE,SIZE,FSTYPE,MOUNTPOINT,LABEL,UUID,RO 2>&1; echo '==PARTICIONES=='; for p in /sys/class/block/*/partition; do d=${p%/partition}; echo \"${d##*/} $(cat \"$p\") $(cat \"$d/start\") $(cat \"$d/size\")\"; done 2>/dev/null; "
    ));
    assert!(COMANDO.ends_with(
        "echo '==HERRAMIENTAS=='; for h in growpart resize2fs e2fsck xfs_growfs btrfs fuser findmnt wipefs mkfs.ext4 mkfs.xfs mkfs.btrfs mkfs.vfat; do PATH=\"$PATH:/usr/sbin:/sbin\" command -v \"$h\" >/dev/null 2>&1 && echo \"$h\"; done; exit 0"
    ));
    assert!(RECONOCER.starts_with("for f in /sys/class/block/*/device/rescan; do [ -e \"$f\" ] || continue; n=${f#/sys/class/block/}; n=${n%%/*}; echo 1 > \"$f\" 2>/dev/null && echo \"Releído el tamaño de $n\"; done; "));
    assert!(RECONOCER.ends_with("if command -v udevadm >/dev/null 2>&1; then udevadm settle --timeout=15; fi; exit 0"));
    assert!(fstab::ESCRIBIR_FSTAB.starts_with("nuevo=/etc/fstab.panel-nuevo; cat > \"$nuevo\" || exit 1; if command -v findmnt"));
    assert!(fstab::ESCRIBIR_FSTAB.ends_with("cat \"$nuevo\" > /etc/fstab && rm -f \"$nuevo\" && echo \"Copia del fstab anterior: $copia\""));
    assert_eq!(
        aviso_contenedor("web"),
        "Está dentro del contenedor web. Los discos son del servidor anfitrión: salga del contenedor para \
         administrarlos."
    );
    assert_eq!((TIEMPO, TIEMPO_RECONOCER, TIEMPO_AMPLIAR), (30, 60, 3600));
}
