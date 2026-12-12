use std::collections::BTreeSet;

use super::planes::*;
use super::pruebas::*;
use super::*;
use crate::ResultadoComando;

fn lectura() -> Lectura {
    leer(&salida())
}

fn fila<'a>(lectura: &'a Lectura, id: &str) -> &'a Fila {
    buscar(lectura, id).unwrap()
}

fn comandos(pasos: &[Paso]) -> Vec<&str> {
    pasos.iter().map(|p| p.comando.as_str()).collect()
}

// --- Ampliar -----------------------------------------------------------------

#[test]
fn particion_con_espacio_libre() {
    let l = lectura();
    let (pasos, avisos) = plan_ampliar(fila(&l, "sda1"), &l.herramientas).unwrap();
    assert_eq!(comandos(&pasos), ["growpart /dev/sda 1", "resize2fs /dev/sda1"]);
    assert_eq!(pasos[0].tambien, [1]);
    assert_eq!(
        pasos[0].descripcion,
        format!(
            "Agrandar la partición 1 de /dev/sda hasta el final del espacio libre ({})",
            fila(&l, "sda1").libre_texto
        )
    );
    assert_eq!(pasos[1].descripcion, "Ampliar el sistema de archivos ext4");
    assert!(avisos.is_empty());
}

#[test]
fn disco_entero_sin_montar_se_revisa_antes() {
    let l = lectura();
    let (pasos, avisos) = plan_ampliar(fila(&l, "sdb"), &l.herramientas).unwrap();
    assert_eq!(comandos(&pasos), ["e2fsck -f -p /dev/sdb", "resize2fs /dev/sdb"]);
    assert_eq!(pasos[0].tambien, [1]);
    assert!(avisos.iter().any(|a| a.contains("e2fsck")));
}

#[test]
fn xfs_por_punto_de_montaje() {
    let l = lectura();
    let (pasos, _) = plan_ampliar(fila(&l, "sdc"), &l.herramientas).unwrap();
    assert_eq!(comandos(&pasos), ["xfs_growfs /srv/web"]);
}

#[test]
fn sin_espacio_avisa_reconocer() {
    let lsblk = LSBLK.replace(r#"SIZE="21474836480""#, r#"SIZE="10737418240""#);
    let l = leer(&salida_con(&lsblk, FSTAB));
    let (pasos, avisos) = plan_ampliar(fila(&l, "sda1"), &l.herramientas).unwrap();
    assert_eq!(comandos(&pasos), ["resize2fs /dev/sda1"]);
    assert_eq!(
        avisos,
        ["No hay espacio libre detrás de la partición. Si agrandó el disco en la consola, use antes «Reconocer \
          cambios». Se ampliará solo el sistema de archivos, por si es más chico que la partición."]
    );
}

#[test]
fn falta_growpart() {
    let l = lectura();
    let solo = BTreeSet::from(["resize2fs".to_owned()]);
    assert_eq!(
        plan_ampliar(fila(&l, "sda1"), &solo).unwrap_err(),
        "Falta en el servidor: growpart (paquete cloud-guest-utils en Debian y Ubuntu, cloud-utils-growpart en \
         RHEL, Rocky y CentOS)."
    );
}

#[test]
fn ampliar_no_aplica_a_un_disco_con_particiones() {
    let l = lectura();
    assert_eq!(
        plan_ampliar(fila(&l, "sda"), &l.herramientas).unwrap_err(),
        "Tiene particiones: elija la partición que quiere ampliar."
    );
}

#[test]
fn el_guion_acepta_los_codigos_indicados() {
    let paso = Paso { descripcion: "Paso".into(), comando: "growpart /dev/sda 1".into(), tambien: vec![1] };
    let otro = Paso { descripcion: "Otro".into(), comando: "resize2fs /dev/sda1".into(), tambien: vec![] };
    assert_eq!(
        guion(&[paso, otro]),
        "echo '>> Paso'; echo '$ growpart /dev/sda 1'; growpart /dev/sda 1; r=$?; case \" 0 1 \" in *\" $r \"*) ;; \
         *) exit $r;; esac\n\
         echo '>> Otro'; echo '$ resize2fs /dev/sda1'; resize2fs /dev/sda1; r=$?; case \" 0 \" in *\" $r \"*) ;; \
         *) exit $r;; esac"
    );
}

// --- Montar ------------------------------------------------------------------

#[test]
fn validar_el_punto_de_montaje() {
    assert_eq!(validar_punto(" /mnt/datos/ ").unwrap(), "/mnt/datos");
    assert_eq!(validar_punto("/var/lib/docker").unwrap(), "/var/lib/docker");
    for malo in [
        "", "mnt/datos", "/mnt/mis datos", "/mnt/../etc", "/", "/etc", "/etc/algo", "/usr/local", "/boot", "/var",
        "/mnt/$(reboot)", "/mnt/a;b", "/mnt/año", "/mnt/a'b", "/mnt/a\"b", "//etc",
    ] {
        assert!(validar_punto(malo).is_err(), "{malo}");
    }
    assert_eq!(validar_punto("").unwrap_err(), "Escriba la carpeta donde montar.");
    assert_eq!(
        validar_punto("mnt").unwrap_err(),
        "La carpeta tiene que ser una ruta absoluta, que empiece con /."
    );
    assert_eq!(
        validar_punto("/mnt/mis datos").unwrap_err(),
        "La carpeta solo puede tener letras sin acentos, números y . _ - @ +, sin espacios."
    );
    assert_eq!(validar_punto(&format!("/{}", "a".repeat(255))).unwrap_err(), validar_punto("/a b").unwrap_err());
    assert_eq!(validar_punto("/mnt/../x").unwrap_err(), "La carpeta no puede tener «..».");
    assert_eq!(
        validar_punto("/etc/algo").unwrap_err(),
        "/etc/algo es una carpeta del sistema: no se monta nada encima."
    );
}

#[test]
fn plan_de_montar_con_fstab() {
    let l = lectura();
    let plan = plan_montar(fila(&l, "sdb"), "/mnt/datos", false, true, &l, "").unwrap();
    assert_eq!(plan.comandos, ["mkdir -p /mnt/datos", "mount /dev/sdb /mnt/datos"]);
    assert!(plan.avisos.is_empty());
    assert_eq!(plan.linea.as_deref(), Some("UUID=3333-cccc /mnt/datos ext4 defaults,nofail 0 2"));
}

#[test]
fn solo_lectura_sin_fstab() {
    let l = lectura();
    let plan = plan_montar(fila(&l, "sdb"), "/mnt/datos", true, false, &l, "").unwrap();
    assert_eq!(plan.comandos[1], "mount -o ro /dev/sdb /mnt/datos");
    assert_eq!(plan.linea, None);
}

#[test]
fn carpeta_no_vacia_avisa() {
    let l = lectura();
    let plan = plan_montar(fila(&l, "sdb"), "/mnt/datos", false, false, &l, "NO_VACIA\n").unwrap();
    assert_eq!(
        plan.avisos,
        ["/mnt/datos no está vacía: lo que tiene quedará oculto mientras el disco esté montado (no se borra)."]
    );
}

#[test]
fn rechazos_al_montar() {
    let l = lectura();
    let sdb = fila(&l, "sdb");
    assert_eq!(
        plan_montar(sdb, "/mnt/datos", false, false, &l, "NO_ES_CARPETA\n").unwrap_err(),
        "/mnt/datos existe y no es una carpeta."
    );
    assert_eq!(
        plan_montar(sdb, "/mnt/datos", false, false, &l, "MONTADO\n").unwrap_err(),
        "Ya hay algo montado en /mnt/datos."
    );
    // Ya hay algo montado ahí según la lista.
    assert_eq!(plan_montar(sdb, "/srv/web", false, false, &l, "").unwrap_err(), "Ya hay algo montado en /srv/web.");
    // La fila no se puede montar.
    assert_eq!(
        plan_montar(fila(&l, "sdc"), "/mnt/x", false, false, &l, "").unwrap_err(),
        "Ya está montado en /srv/web."
    );
}

#[test]
fn punto_ocupado_en_fstab() {
    let l = leer(&salida_con(LSBLK, &format!("{FSTAB}UUID=9999 /mnt/datos ext4 defaults 0 2\n")));
    assert_eq!(
        plan_montar(fila(&l, "sdb"), "/mnt/datos", false, true, &l, "").unwrap_err(),
        "/etc/fstab ya tiene una línea para /mnt/datos (UUID=9999). Quítela o elija otra carpeta."
    );
}

#[test]
fn ya_figura_en_fstab_no_duplica() {
    let l = leer(&salida_con(LSBLK, &format!("{FSTAB}LABEL=datos /otro ext4 defaults 0 2\n")));
    let plan = plan_montar(fila(&l, "sdb"), "/mnt/datos", false, true, &l, "").unwrap();
    assert_eq!(plan.linea, None);
    assert_eq!(plan.avisos, ["El dispositivo ya figura en /etc/fstab: no se agrega otra línea."]);
}

#[test]
fn sin_uuid_no_va_a_fstab() {
    let lsblk = r#"NAME="sdx" KNAME="sdx" TYPE="disk" SIZE="10737418240" FSTYPE="ext4""#;
    let l = leer(&salida_con(&format!("{lsblk}\n"), ""));
    assert_eq!(
        plan_montar(fila(&l, "sdx"), "/mnt/x", false, true, &l, "").unwrap_err(),
        "El dispositivo no tiene UUID: no se puede agregar a /etc/fstab de forma segura."
    );
    assert!(plan_montar(fila(&l, "sdx"), "/mnt/x", false, false, &l, "").is_ok());
}

#[test]
fn comprobar_el_punto_cita_la_carpeta() {
    assert_eq!(
        comprobar_punto("/mnt/datos"),
        "if [ -e /mnt/datos ] && [ ! -d /mnt/datos ]; then echo NO_ES_CARPETA; fi; if [ -d /mnt/datos ] && [ -n \
         \"$(ls -A /mnt/datos 2>/dev/null)\" ]; then echo NO_VACIA; fi; if command -v mountpoint >/dev/null 2>&1 \
         && mountpoint -q /mnt/datos; then echo MONTADO; fi; exit 0"
    );
}

#[test]
fn punto_sugerido_para_montar() {
    let l = lectura();
    assert_eq!(punto_sugerido(fila(&l, "sdb")), "/mnt/datos");
    assert_eq!(punto_sugerido(fila(&l, "sdc")), "/mnt/sdc");
    let lsblk = r#"NAME="sdx" KNAME="sdx" TYPE="disk" SIZE="1" FSTYPE="ext4" LABEL="mis datos""#;
    let l = leer(&salida_con(&format!("{lsblk}\n"), ""));
    assert_eq!(punto_sugerido(fila(&l, "sdx")), "/mnt/sdx");
}

// --- Desmontar -----------------------------------------------------------------

#[test]
fn comando_de_desmontar() {
    let l = lectura();
    assert_eq!(comando_desmontar(fila(&l, "sdc")).unwrap(), "umount /srv/web");
    assert!(comando_desmontar(fila(&l, "sda1")).is_err());
    assert_eq!(comando_ocupado("/srv/mi web"), "fuser -vm '/srv/mi web' 2>&1; exit 0");
}

#[test]
fn un_punto_con_espacios_va_entre_comillas() {
    let lsblk = r#"NAME="sdx" KNAME="sdx" TYPE="disk" SIZE="10737418240" FSTYPE="xfs" MOUNTPOINT="/srv/mi\x20web;reboot""#;
    let l = leer(&salida_con(&format!("{lsblk}\n"), ""));
    assert_eq!(comando_desmontar(fila(&l, "sdx")).unwrap(), "umount '/srv/mi web;reboot'");
    let (pasos, _) = plan_ampliar(fila(&l, "sdx"), &BTreeSet::from(["xfs_growfs".to_owned()])).unwrap();
    assert_eq!(comandos(&pasos), ["xfs_growfs '/srv/mi web;reboot'"]);
}

#[test]
fn ocupado_segun_la_salida() {
    assert!(ocupado(&ResultadoComando::nuevo("", "umount: /srv/web: target is busy.", 32)));
    assert!(ocupado(&ResultadoComando::nuevo("", "umount: /srv/web: el destino está Ocupado.", 32)));
    assert!(!ocupado(&ResultadoComando::nuevo("", "umount: /srv/web: not mounted.", 32)));
}

// --- Formatear -----------------------------------------------------------------

fn plan(l: &Lectura, id: &str, fs: &str, etiqueta: &str) -> Result<PlanFormatear, String> {
    let f = fila(l, id);
    plan_formatear(f, fs, etiqueta, id, &Visto::de(f), l)
}

#[test]
fn comandos_ext4_con_etiqueta() {
    let l = lectura();
    let p = plan(&l, "sdb", "ext4", "backup").unwrap();
    assert_eq!(
        comandos(&p.pasos),
        ["wipefs -a /dev/sdb", "mkfs.ext4 -F -L backup /dev/sdb", "udevadm settle --timeout=15"]
    );
    assert_eq!(p.pasos[2].tambien, [127]);
    assert_eq!(
        p.avisos,
        ["Se borrará todo lo que tiene /dev/sdb (50.0 GB, ext4, etiqueta «datos»). No se puede deshacer."]
    );
    assert_eq!(p.fstab, None);
    assert!(p.quitadas.is_empty());
    assert_eq!(
        p.pasos[0].descripcion,
        "Borrar las firmas anteriores (sistema de archivos, tabla de particiones)"
    );
    assert_eq!(p.pasos[1].descripcion, "Crear el sistema de archivos ext4");
    assert_eq!(p.pasos[2].descripcion, "Esperar a que el sistema reconozca el formato nuevo");
}

#[test]
fn xfs_sin_etiqueta() {
    let l = lectura();
    assert_eq!(plan(&l, "sdb", "xfs", "").unwrap().pasos[1].comando, "mkfs.xfs -f /dev/sdb");
}

#[test]
fn falta_mkfs() {
    let l = lectura();
    assert_eq!(
        plan(&l, "sdb", "vfat", "").unwrap_err(),
        "Falta en el servidor: mkfs.vfat (paquete dosfstools)."
    );
}

#[test]
fn etiquetas() {
    assert_eq!(validar_etiqueta("vfat", " datos ").unwrap(), "DATOS");
    assert_eq!(validar_etiqueta("ext4", "").unwrap(), "");
    for (fs, mala) in [
        ("ext4", "con espacio".to_owned()),
        ("ext4", "año".to_owned()),
        ("ext4", "$(reboot)".to_owned()),
        ("xfs", "a".repeat(13)),
        ("vfat", "a".repeat(12)),
    ] {
        assert!(validar_etiqueta(fs, &mala).is_err(), "{fs} {mala}");
    }
    assert_eq!(
        validar_etiqueta("ext4", "a b").unwrap_err(),
        "La etiqueta solo puede tener letras sin acentos, números y . _ -, sin espacios."
    );
    assert_eq!(
        validar_etiqueta("xfs", &"a".repeat(13)).unwrap_err(),
        "En xfs la etiqueta puede tener hasta 12 caracteres."
    );
    assert_eq!(largo_etiqueta("btrfs"), Some(255));
    assert_eq!(largo_etiqueta("ntfs"), None);
    assert_eq!(nota_etiqueta("ext4"), "Hasta 16 letras sin acentos, números y . _ -.");
    assert_eq!(nota_etiqueta("vfat"), "Hasta 11 letras sin acentos, números y . _ -, en mayúsculas.");
}

#[test]
fn confirmacion_y_sistema_de_archivos() {
    let l = lectura();
    let f = fila(&l, "sdb");
    let visto = Visto::de(f);
    assert_eq!(
        plan_formatear(f, "ext4", "", "sdc", &visto, &l).unwrap_err(),
        "Para confirmar, escriba sdb."
    );
    assert_eq!(plan_formatear(f, "ext4", "", "", &visto, &l).unwrap_err(), "Para confirmar, escriba sdb.");
    assert!(plan_formatear(f, "ext4", "", " sdb ", &visto, &l).is_ok());
    assert_eq!(plan_formatear(f, "ntfs", "", "sdb", &visto, &l).unwrap_err(), "Elija ext4, xfs, btrfs o vfat.");
}

#[test]
fn si_cambio_desde_la_lista_no_se_toca() {
    let l = lectura();
    let f = fila(&l, "sdb");
    let bueno = Visto::de(f);
    for visto in [
        Visto { uuid: "otro".into(), ..bueno.clone() },
        Visto { tamano: 1, ..bueno.clone() },
        Visto { fs: String::new(), ..bueno.clone() },
    ] {
        assert_eq!(
            plan_formatear(f, "ext4", "", "sdb", &visto, &l).unwrap_err(),
            "/dev/sdb cambió desde que se leyó la lista. Actualice la lista y vuelva a elegirlo."
        );
    }
}

#[test]
fn formatear_no_aplica_a_lo_montado() {
    let l = lectura();
    assert_eq!(plan(&l, "sda1", "ext4", "").unwrap_err(), "Está montado en /: desmóntelo primero.");
}

#[test]
fn quita_su_linea_de_fstab() {
    let l = leer(&salida_con(LSBLK, &format!("{FSTAB}UUID=3333-cccc /mnt/datos ext4 defaults,nofail 0 2\n")));
    let p = plan(&l, "sdb", "ext4", "").unwrap();
    assert_eq!(p.quitadas, ["UUID=3333-cccc /mnt/datos ext4 defaults,nofail 0 2"]);
    assert_eq!(p.fstab.as_deref(), Some(FSTAB));
    assert_eq!(
        p.avisos[1],
        "Se quitará de /etc/fstab: UUID=3333-cccc /mnt/datos ext4 defaults,nofail 0 2"
    );
}

#[test]
fn sin_formato_previo_lo_dice() {
    let lsblk = r#"NAME="sdx" KNAME="sdx" TYPE="disk" SIZE="10737418240""#;
    let l = leer(&salida_con(&format!("{lsblk}\n"), ""));
    let p = plan(&l, "sdx", "ext4", "").unwrap();
    assert_eq!(p.avisos, ["Se borrará todo lo que tiene /dev/sdx (10.0 GB, sin formato). No se puede deshacer."]);
    assert_eq!(etiqueta_sugerida(fila(&l, "sdx")), "");
    assert_eq!(etiqueta_sugerida(fila(&lectura(), "sdb")), "datos");
}
