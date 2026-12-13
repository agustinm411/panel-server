use super::*;
use crate::compresion::compresores::Compresor;
use crate::compresion::ejemplos::*;
use crate::compresion::formatos::Formato;

fn r(rutas: &[&str]) -> Vec<String> {
    rutas.iter().map(|r| (*r).to_owned()).collect()
}

fn bytes(total: u64) -> Seguidor {
    let medicion = Medicion { tipo: Tipo::Bytes, patron: Patron::Tar, comando_total: String::new(), unidad: "bytes" };
    Seguidor::nuevo(Some(medicion), total)
}

#[test]
fn patrones() {
    assert_eq!(Patron::Porcentaje.leer(" 45% 12 + a.txt"), Some(45));
    assert_eq!(Patron::Porcentaje.leer("100 %"), Some(100));
    assert_eq!(Patron::Porcentaje.leer("va 7%"), Some(7));
    assert_eq!(Patron::Porcentaje.leer("1234%"), Some(234));
    assert_eq!(Patron::Porcentaje.leer("sin nada"), None);
    assert_eq!(Patron::Porcentaje.leer("% solo"), None);
    assert_eq!(Patron::Tar.leer("tar: avance 5120000T"), Some(5_120_000));
    assert_eq!(Patron::Tar.leer("avance R: 10240 (10KiB, ?/s)"), Some(10_240));
    assert_eq!(Patron::Tar.leer("/usr/bin/gtar: avance R: 20480 (20KiB, ?/s)"), Some(20_480));
    // El nombre de un archivo que diga «avance» no es avance.
    assert_eq!(Patron::Tar.leer("docs/notas avance 2024.txt"), None);
    assert_eq!(Patron::Tar.leer("avance 2024.txt"), None);
    assert_eq!(Patron::Tar.leer("informe: avance 3.txt"), None);
    assert_eq!(Patron::Tar.leer("./avance/notas.txt"), None);
    assert_eq!(Patron::Tar.leer("docs/a.txt"), None);
    assert_eq!(Patron::Dd.leer("1048576 bytes (1.0 MB, 1.0 MiB) copied, 1 s, 1.0 MB/s"), Some(1_048_576));
    assert_eq!(Patron::Dd.leer("3+0 records in"), None);
    assert_eq!(Patron::Dd.leer("12 megabytes"), None);
    assert_eq!(Patron::Entrada.leer("  adding: a.txt (deflated 5%)"), Some(1));
    assert_eq!(Patron::Entrada.leer("   inflating: /d/a.txt"), Some(1));
    assert_eq!(Patron::Entrada.leer("Archive:  x.zip"), None);
    assert_eq!(Patron::Entrada.leer("  suelto"), None);
    assert_eq!(Patron::Entrada.leer("  adding:"), None);
}

#[test]
fn seguidor_por_bytes() {
    let mut s = bytes(1000);
    assert_eq!(s.recibir("tar: avance 500T", 0.4), Some((Some(50), "50 % — 500 B de 1000 B".to_owned())));
    // Un número menor no hace retroceder el avance.
    assert_eq!(s.recibir("tar: avance 300T", 1.0).unwrap().0, Some(50));
    let (porcentaje, detalle) = s.recibir("docs/a.txt", 10.0).unwrap();
    assert_eq!(porcentaje, Some(50));
    assert_eq!(detalle, "50 % — 500 B de 1000 B — queda menos de un minuto");
    // Nunca pasa de 100.
    assert_eq!(s.recibir("tar: avance 5000T", 11.0).unwrap().0, Some(100));
    assert_eq!(s.detalle(11.0), "100 % — 4.9 KiB de 1000 B");

    let mut s = bytes(1_000_000);
    assert!(s.recibir("tar: avance 10000T", 100.0).unwrap().1.ends_with("quedan unas 2 h 45 min"));
    let mut s = bytes(100);
    assert!(s.recibir("tar: avance 10T", 60.0).unwrap().1.ends_with("quedan unos 9 min"));
}

#[test]
fn seguidor_limita_los_avisos() {
    let mut s = bytes(1000);
    assert_eq!(s.recibir("tar: avance 100T", 0.1), None);
    assert!(s.recibir("tar: avance 200T", 0.35).is_some());
    assert_eq!(s.recibir("tar: avance 300T", 0.45), None);
    assert_eq!(s.recibir("tar: avance 400T", 0.7).unwrap().0, Some(40));
}

#[test]
fn seguidor_sin_medicion() {
    let mut s = Seguidor::nuevo(None, 0);
    assert_eq!(s.recibir("una", 1.0), Some((None, "1 línea de avance".to_owned())));
    s.recibir("   ", 1.1);
    s.recibir("dos", 1.2);
    assert_eq!(s.recibir("tres", 2.0), Some((None, "3 líneas de avance".to_owned())));
    // Sin total conocido tampoco hay porcentaje.
    let mut s = bytes(0);
    assert_eq!(s.recibir("tar: avance 500T", 1.0), Some((None, "1 línea de avance".to_owned())));
}

#[test]
fn seguidor_por_porcentaje() {
    let medicion = Medicion { tipo: Tipo::Porcentaje, patron: Patron::Porcentaje, comando_total: String::new(), unidad: "" };
    let mut s = Seguidor::nuevo(Some(medicion), 0);
    assert_eq!(s.recibir(" 45% 12 + a.txt", 1.0), Some((Some(45), "45 %".to_owned())));
    assert_eq!(s.recibir("250%", 2.0).unwrap().0, Some(100));
}

#[test]
fn entradas_no_pasan_del_total() {
    let medicion = Medicion { tipo: Tipo::Entradas, patron: Patron::Entrada, comando_total: String::new(), unidad: "archivos" };
    let mut s = Seguidor::nuevo(Some(medicion), 10);
    for _ in 0..5 {
        s.recibir("  adding: a.txt (stored 0%)", 0.0);
    }
    assert_eq!(s.detalle(1.0), "50 % — 5 de 10 archivos");
    for _ in 0..7 {
        s.recibir("  adding: a.txt (stored 0%)", 0.0);
    }
    assert_eq!(s.detalle(1.0), "100 % — 10 de 10 archivos");
}

#[test]
fn seguidor_junta_problemas() {
    let mut s = bytes(1000);
    s.recibir("tar: ./x: Cannot open: Permission denied", 0.0);
    s.recibir("tar: avance 500T", 0.0);
    s.recibir("./docs/a.txt", 0.0);
    s.recibir("docs/error.log", 0.0);
    s.recibir("ERROR: no se puede abrir", 0.0);
    s.recibir("tar: Exiting with failure status due to previous errors", 0.0);
    assert_eq!(
        s.problemas(),
        "tar: ./x: Cannot open: Permission denied\nERROR: no se puede abrir\n\
         tar: Exiting with failure status due to previous errors"
    );
    let mut s = Seguidor::nuevo(None, 0);
    for i in 0..60 {
        s.recibir(&format!("zip: warning: {i}"), 0.0);
    }
    assert_eq!(s.problemas().lines().count(), 50);
    assert!(s.problemas().ends_with("zip: warning: 49"));
}

#[test]
fn como_se_mide_cada_formato() {
    let e = e8();
    let tgz = Formato::Tar(Compresor::Gzip);
    let m = tgz.medicion(&e, "/home/ana", &r(&["docs", "a b"]), false).unwrap();
    assert_eq!((m.tipo, m.patron, m.unidad), (Tipo::Bytes, Patron::Tar, "bytes"));
    assert_eq!(m.comando_total, "cd /home/ana && du -sb -- docs 'a b' 2>/dev/null | awk '{s+=$1} END {print s+0}'");
    let m = tgz.medicion_extraer(&e, "/a b.tgz", false).unwrap();
    assert_eq!((m.tipo, m.patron), (Tipo::Bytes, Patron::Dd));
    assert_eq!(m.comando_total, "stat -c %s -- '/a b.tgz' 2>/dev/null || wc -c < '/a b.tgz'");
    // Sin un dd que informe, no hay forma de medir la extracción.
    assert_eq!(tgz.medicion_extraer(&e_min(), "/a.tgz", false), None);
    assert_eq!(Formato::Flujo(Compresor::Gzip).medicion_extraer(&e, "/a.gz", false).unwrap().patron, Patron::Dd);
    assert_eq!(Formato::Flujo(Compresor::Gzip).medicion(&e, "/", &[], false), None);
    assert_eq!(Formato::SieteZ.medicion(&e, "/", &[], false).unwrap().tipo, Tipo::Porcentaje);
    assert_eq!(Formato::Rar.medicion_extraer(&e, "/a.rar", false).unwrap().comando_total, "");
    let m = Formato::Zip.medicion(&e, "/b", &r(&["-raro"]), false).unwrap();
    assert_eq!((m.tipo, m.unidad), (Tipo::Entradas, "archivos"));
    assert_eq!(m.comando_total, "cd /b && find ./-raro 2>/dev/null | wc -l");
    assert_eq!(Formato::Zip.medicion(&e, "/b", &r(&["a"]), true).unwrap().tipo, Tipo::Porcentaje);
    assert_eq!(
        Formato::Zip.medicion_extraer(&e, "/a.zip", false).unwrap().comando_total,
        "unzip -Z -1 /a.zip 2>/dev/null | wc -l"
    );
    assert_eq!(Formato::Zip.medicion_extraer(&e, "/a.zip", true).unwrap().tipo, Tipo::Porcentaje);
}

#[test]
fn el_total_es_el_ultimo_numero() {
    assert_eq!(leer_total("1000\n"), 1000);
    assert_eq!(leer_total("aviso\n 42 \n"), 42);
    assert_eq!(leer_total("nada"), 0);
    assert_eq!(leer_total(""), 0);
}
