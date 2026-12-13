use super::*;

const SALIDA: &str = "bin|tar|/usr/bin/tar|tar (GNU tar) 1.34\n\
bin|zstd|/usr/bin/zstd|*** Zstandard CLI (64-bit) v1.5.5, by Yann Collet *** multi-threaded\n\
bin|xz|/usr/bin/xz|xz (XZ Utils) 5.4.5\ncpus|8\nmem|16000000000|9000000000\ncap|tar-gnu\ncap|dd-progreso\nbasura";

#[test]
fn detecta_herramientas_cpus_memoria_y_capacidades() {
    let e = detectar(SALIDA);
    assert!(e.tiene(&["tar", "zstd"]));
    assert!(!e.tiene(&["rar"]));
    assert!(!e.tiene(&["tar", "rar"]));
    assert_eq!(e.alguna(&["pigz", "xz", "tar"]), Some("xz"));
    assert_eq!(e.alguna(&["pigz"]), None);
    assert_eq!(e.cpus, 8);
    assert_eq!(e.memoria_total, 16_000_000_000);
    assert_eq!(e.memoria_util(), 9_000_000_000);
    assert!(e.zstd_mt());
    assert!(e.xz_mt());
    assert!(e.dd_progreso());
    assert_eq!(e.version("xz"), vec![5, 4, 5]);
    assert_eq!(e.version("rar"), Vec::<u64>::new());
}

#[test]
fn sin_datos_queda_un_entorno_vacio() {
    let e = detectar("");
    assert_eq!((e.cpus, e.memoria_total, e.memoria_disponible), (1, 0, 0));
    assert!(e.herramientas.is_empty());
    assert!(!e.zstd_mt() && !e.xz_mt() && !e.dd_progreso());
    assert_eq!(detectar("cpus|0").cpus, 1);
    assert_eq!(detectar("cpus|x").cpus, 1);
    // Sin memoria disponible se cuenta con la total.
    assert_eq!(detectar("mem|4096|").memoria_util(), 4096);
    // Un xz viejo no comprime en paralelo.
    assert!(!detectar("bin|xz|/usr/bin/xz|xz (XZ Utils) 5.0.4").xz_mt());
    // Sin ruta no hay herramienta.
    assert!(!detectar("bin|gzip||x").tiene(&["gzip"]));
}

#[test]
fn una_version_con_barras_no_rompe_el_campo() {
    let e = detectar("bin|gzip|/bin/gzip|a|b");
    assert_eq!(e.herramientas["gzip"].version, "a|b");
    assert_eq!(e.herramientas["gzip"].ruta, "/bin/gzip");
}

#[test]
fn tamanos() {
    assert_eq!(tamano_legible(0), "0 B");
    assert_eq!(tamano_legible(1000), "1000 B");
    assert_eq!(tamano_legible(1536), "1.5 KiB");
    assert_eq!(tamano_legible(64 * MIB), "64 MiB");
    assert_eq!(tamano_legible(5 * GIB * 1024), "5 TiB");
    assert_eq!(tamano_legible(5000 * GIB * 1024), "5000 TiB");
    assert_eq!(sufijo(64 * MIB), "64MiB");
    assert_eq!(sufijo(GIB), "1GiB");
    assert_eq!(sufijo(256 * KIB), "256KiB");
    assert_eq!(sufijo(1536 * MIB), "1536MiB");
    assert_eq!(sufijo_corto(64 * MIB), "64m");
    assert_eq!(sufijo_corto(GIB), "1g");
    assert_eq!(sufijo_corto(256 * KIB), "256k");
    assert_eq!(potencias(64 * KIB, 512 * KIB), vec![64 * KIB, 128 * KIB, 256 * KIB, 512 * KIB]);
}

#[test]
fn el_script_de_deteccion_nombra_todos_los_binarios() {
    let comando = cmd_deteccion();
    assert!(comando.starts_with("sh -c '"));
    assert!(comando.contains(
        "for b in tar gzip pigz bzip2 pbzip2 lbzip2 xz zstd lz4 lzop lzip plzip brotli 7zz 7z 7za zip unzip rar unrar dd; do"
    ));
    assert!(comando.contains("echo \"cap|dd-progreso\""));
    assert!(comando.contains("echo \"cap|tar-gnu\""));
}

#[test]
#[ignore = "corre el script en esta máquina"]
fn el_script_corre_en_un_sh_real() {
    let salida = std::process::Command::new("sh").arg("-c").arg(cmd_deteccion()).output().unwrap();
    let texto = String::from_utf8_lossy(&salida.stdout);
    println!("{texto}");
    let e = detectar(&texto);
    assert!(e.tiene(&["tar", "gzip", "dd"]));
    assert!(e.cpus >= 1 && e.memoria_total > 0);
}
