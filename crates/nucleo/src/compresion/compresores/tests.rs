use super::Compresor::*;
use super::*;
use crate::compresion::ejemplos::*;
use crate::compresion::entorno::{GIB, MIB};
use crate::compresion::parametros::Valor;

fn claves(lista: &[Parametro]) -> Vec<&'static str> {
    lista.iter().map(|p| p.clave).collect()
}

#[test]
fn gzip_prefiere_pigz() {
    let e = e8();
    assert_eq!(Gzip.binario(&e), Some("pigz"));
    assert_eq!(Gzip.etiqueta(&e), "gzip (pigz, multihilo)");
    let lista = Gzip.parametros(&e);
    assert_eq!(claves(&lista), ["nivel", "hilos", "rsyncable"]);
    assert_eq!(lista[0].opciones.last().unwrap(), &("11 - zopfli, extremadamente lento".to_owned(), n(11)));
    let e = e_min();
    assert_eq!(Gzip.binario(&e), Some("gzip"));
    assert_eq!(Gzip.etiqueta(&e), "gzip");
    let lista = Gzip.parametros(&e);
    assert_eq!(claves(&lista), ["nivel", "rsyncable"]);
    assert_eq!(lista[0].opciones.len(), 9);
    assert!(!Zstd.disponible(&e));
    assert_eq!(Sin.binario(&e), Some("tar"));
    assert!(Sin.parametros(&e).is_empty());
}

#[test]
fn parametros_de_cada_compresor() {
    let e = e8();
    assert_eq!(claves(&Xz.parametros(&e)), ["nivel", "hilos", "extremo", "diccionario", "memoria"]);
    assert_eq!(claves(&Xz.parametros_extraer(&e)), ["memoria"]);
    // El límite de memoria no pasa de la memoria del servidor.
    let memoria = &Xz.parametros(&e)[4];
    assert_eq!(memoria.opciones.first().unwrap().0, "Sin límite");
    assert_eq!(memoria.opciones.last().unwrap(), &("16 GiB".to_owned(), n(16 * GIB)));
    assert_eq!(claves(&Zstd.parametros(&e)), ["nivel", "hilos", "diccionario", "adaptativo"]);
    assert_eq!(Zstd.parametros(&e)[2].etiqueta, "Ventana (--long):");
    assert_eq!(Zstd.parametros(&e)[0].opciones[21].0, "22 - ultra, la más alta");
    assert_eq!(Zstd.parametros(&e)[0].opciones[2].0, "3 - predeterminado");
    assert_eq!(claves(&Zstd.parametros_extraer(&e)), ["hilos", "memoria"]);
    assert_eq!(claves(&Lz4.parametros(&e)), ["nivel", "bloque", "descompresion"]);
    assert_eq!(claves(&Brotli.parametros(&e)), ["nivel", "ventana"]);
    assert_eq!(Brotli.parametros(&e)[0].etiqueta, "Calidad:");
    assert_eq!(Brotli.parametros(&e)[1].opciones.len(), 16);
    assert_eq!(Bzip2.parametros(&e)[0].opciones[8].0, "9 - bloques de 900 kB, la más alta, predeterminado");
    assert_eq!(claves(&Bzip2.parametros(&e)), ["nivel"]);
}

#[test]
fn filtros() {
    let e = e8();
    assert_eq!(Gzip.filtro(&v(&[("nivel", n(9)), ("hilos", n(4)), ("rsyncable", si())]), &e), "pigz -9 -p4 --rsyncable");
    assert_eq!(Gzip.filtro(&v(&[]), &e_min()), "gzip -6");
    assert_eq!(
        Xz.filtro(
            &v(&[("nivel", n(9)), ("extremo", si()), ("diccionario", n(64 * MIB)), ("hilos", n(2)), ("memoria", n(GIB))]),
            &e
        ),
        "xz --lzma2=preset=9e,dict=64MiB --threads=2 --memlimit-compress=1GiB"
    );
    assert_eq!(Xz.filtro(&v(&[("nivel", n(6))]), &e), "xz -6 --threads=1");
    assert_eq!(Xz.filtro(&v(&[("nivel", n(0)), ("extremo", si())]), &e_min()), "xz -0e");
    assert_eq!(
        Zstd.filtro(&v(&[("nivel", n(22)), ("hilos", n(8)), ("diccionario", n(128 * MIB)), ("adaptativo", si())]), &e),
        "zstd --ultra -22 -T8 --long=27 --adapt"
    );
    assert_eq!(Zstd.filtro(&v(&[]), &e), "zstd -3 -T1");
    assert_eq!(Brotli.filtro(&v(&[("nivel", n(11)), ("ventana", n(30))]), &e), "brotli -q11 --large_window=30");
    assert_eq!(Brotli.filtro(&v(&[("ventana", n(22))]), &e), "brotli -q11 --lgwin=22");
    assert_eq!(
        Lz4.filtro(&v(&[("nivel", n(9)), ("bloque", n(7)), ("descompresion", si())]), &e),
        "lz4 -9 -B7 --favor-decSpeed"
    );
    assert_eq!(Bzip2.filtro(&v(&[]), &e), "bzip2 -9");
    assert_eq!(Sin.filtro(&v(&[]), &e), "");
    assert_eq!(Sin.filtro_extraer(&v(&[]), &e), "");
}

#[test]
fn filtros_para_extraer() {
    let e = e8();
    assert_eq!(Gzip.filtro_extraer(&v(&[("hilos", n(8))]), &e), "pigz -p8");
    assert_eq!(Gzip.filtro_extraer(&v(&[]), &e_min()), "gzip");
    assert_eq!(Xz.filtro_extraer(&v(&[("hilos", n(4)), ("memoria", n(GIB))]), &e), "xz --threads=4 --memlimit-decompress=1GiB");
    assert_eq!(Zstd.filtro_extraer(&v(&[("hilos", n(4)), ("memoria", n(GIB))]), &e), "zstd -T4 --memory=1g");
    assert_eq!(
        Gzip.comando_suelto(&v(&[("hilos", n(8))]), &e, "/v/a b.gz", "/d/a b", false),
        "pigz -d -c -p8 -- '/v/a b.gz' > '/d/a b'"
    );
    assert_eq!(Gzip.comando_suelto(&v(&[]), &e_min(), "/v/a.gz", "/d/a", true), "gzip -d -c > /d/a");
}

#[test]
fn memoria_estimada() {
    let e = e8();
    assert_eq!(Bzip2.memoria_estimada(&v(&[("nivel", n(9)), ("hilos", n(2))]), &e), 13_680_000);
    assert_eq!(Xz.memoria_estimada(&v(&[("nivel", n(9)), ("hilos", n(1))]), &e), 64 * MIB * 21 / 2);
    assert_eq!(Xz.memoria_estimada(&v(&[("diccionario", n(MIB))]), &e), MIB * 21 / 2);
    assert_eq!(Zstd.memoria_estimada(&v(&[("nivel", n(3))]), &e), (1 << 18) * 9 / 2);
    assert_eq!(Zstd.memoria_estimada(&v(&[("nivel", n(22)), ("hilos", n(2))]), &e), (1 << 27) * 9);
    assert_eq!(Gzip.memoria_estimada(&v(&[]), &e), 0);
    let _ = Valor::Nada;
}
