use super::Formato::*;
use super::*;
use crate::compresion::compresores::Compresor;
use crate::compresion::ejemplos::*;
use crate::compresion::entorno::MIB;

fn claves(lista: &[Parametro]) -> Vec<&'static str> {
    lista.iter().map(|p| p.clave).collect()
}

fn r(rutas: &[&str]) -> Vec<String> {
    rutas.iter().map(|r| (*r).to_owned()).collect()
}

const TGZ: Formato = Tar(Compresor::Gzip);

#[test]
fn catalogo_y_disponibilidad() {
    assert_eq!(catalogo().len(), 20);
    let e = e_min();
    assert_eq!(formatos_comprimir(&e), [Tar(Compresor::Sin), TGZ]);
    assert_eq!(formatos_descomprimir(&e), [Tar(Compresor::Sin), TGZ, Flujo(Compresor::Gzip)]);
    let e = e8();
    assert!(!formatos_comprimir(&e).contains(&Rar));
    assert!(formatos_descomprimir(&e).contains(&Rar));
    assert_eq!(Rar.etiqueta(&e), "rar (.rar, solo para descomprimir)");
    let lista = formatos_comprimir(&e);
    assert_eq!(lista[preferido(&lista).unwrap()], TGZ);
    assert_eq!(preferido(&[Zip, SieteZ]), Some(1));
    assert_eq!(preferido(&[Flujo(Compresor::Gzip)]), Some(0));
    assert_eq!(preferido(&[]), None);
    assert!(hay_motores(&e));
    assert!(!hay_motores(&Entorno::default()));
}

#[test]
fn etiquetas_y_extensiones() {
    let e = e8();
    assert_eq!(Tar(Compresor::Sin).etiqueta(&e), "tar sin comprimir (.tar)");
    assert_eq!(TGZ.etiqueta(&e), "tar + gzip (pigz, multihilo) (.tar.gz)");
    assert_eq!(Flujo(Compresor::Xz).etiqueta(&e), "xz (LZMA2) (.xz)");
    assert_eq!(SieteZ.etiqueta(&e), "7-Zip (.7z)");
    assert_eq!(Zip.etiqueta(&e), "zip (.zip)");
    assert_eq!(TGZ.extensiones(), [".tar.gz", ".tgz"]);
    assert_eq!(Tar(Compresor::Bzip2).extensiones(), [".tar.bz2", ".tbz2", ".tbz"]);
    assert_eq!(Tar(Compresor::Sin).extensiones(), [".tar"]);
    assert_eq!(Flujo(Compresor::Zstd).extensiones(), [".zst"]);
}

#[test]
fn parametros_de_cada_formato() {
    let e = e8();
    assert_eq!(claves(&TGZ.parametros(&e)), ["nivel", "hilos", "rsyncable", "seguir_errores"]);
    assert_eq!(claves(&TGZ.parametros_extraer(&e)), ["hilos", "sobrescribir"]);
    assert_eq!(TGZ.parametros_extraer(&e)[1].predeterminado, si());
    assert_eq!(claves(&Tar(Compresor::Zstd).parametros_extraer(&e)), ["hilos", "memoria", "sobrescribir"]);
    let flujo = Flujo(Compresor::Gzip).parametros_extraer(&e_min());
    assert_eq!(claves(&flujo), ["sobrescribir"]);
    assert_eq!((flujo[0].etiqueta.as_str(), &flujo[0].predeterminado), ("Sobrescribir el archivo si ya existe", &no()));
    assert_eq!(
        claves(&SieteZ.parametros(&e)),
        ["nivel", "metodo", "hilos", "diccionario", "palabras", "solido", "volumen"]
    );
    assert_eq!(SieteZ.parametros(&e)[0].opciones[3].0, "5 - normal, predeterminado");
    assert_eq!(claves(&SieteZ.parametros_extraer(&e)), ["hilos", "sobrescribir"]);
    assert_eq!(claves(&Zip.parametros(&e)), ["nivel", "metodo", "volumen"]);
    assert_eq!(claves(&Zip.parametros(&sin(&["zip"]))), ["nivel", "hilos", "volumen"]);
    assert_eq!(claves(&Zip.parametros_extraer(&e)), ["sobrescribir"]);
    assert_eq!(claves(&Zip.parametros_extraer(&sin(&["unzip"]))), ["hilos", "sobrescribir"]);
    assert_eq!(claves(&Rar.parametros(&e)), ["nivel", "hilos", "diccionario", "solido", "recuperacion", "volumen"]);
}

#[test]
fn donde_se_puede_cifrar() {
    let e = e8();
    assert!(SieteZ.cifrado(&e, true) && SieteZ.cifrado(&e, false));
    assert!(Zip.cifrado(&e, true) && Zip.cifrado(&e, false));
    assert!(Rar.cifrado(&e, false));
    assert!(!TGZ.cifrado(&e, true) && !Flujo(Compresor::Gzip).cifrado(&e, false));
    // zip y unzip no leen la contraseña de la entrada: sin 7-Zip no se cifra.
    let solo_zip = sin(&["7z"]);
    assert!(!Zip.cifrado(&solo_zip, true) && !Zip.cifrado(&solo_zip, false));
}

#[test]
fn tar_comprimir() {
    let e = e8();
    let valores = v(&[("nivel", n(6)), ("hilos", n(8)), ("seguir_errores", si())]);
    assert_eq!(
        TGZ.comando(&e, "/home/ana", &r(&["docs", "-raro", "con espacio"]), "/tmp/x.tar.gz", &valores, false),
        "cd -- /home/ana || exit 2; tar --create --verbose --checkpoint=500 '--checkpoint-action=echo=avance %{r}T' \
         --ignore-failed-read --use-compress-program 'pigz -6 -p8' --file /tmp/x.tar.gz -- docs -raro 'con espacio'"
    );
    assert_eq!(
        Tar(Compresor::Sin).comando(&e, "/", &r(&["etc"]), "/tmp/x.tar", &v(&[]), false),
        "cd -- / || exit 2; tar --create --verbose --checkpoint=500 '--checkpoint-action=echo=avance %{r}T' --file /tmp/x.tar -- etc"
    );
}

#[test]
fn tar_extraer() {
    let valores = v(&[("hilos", n(8)), ("sobrescribir", no())]);
    assert_eq!(
        TGZ.comando_extraer(&e8(), "/a.tar.gz", "/d", &valores, false),
        "mkdir -p -- /d || exit 2; cd -- /d || exit 2; dd if=/a.tar.gz bs=1M status=progress | tar --extract --verbose \
         --use-compress-program 'pigz -p8' --keep-old-files --file -"
    );
    let mut e = e8();
    e.capacidades.clear();
    assert_eq!(
        TGZ.comando_extraer(&e, "/a b.tar.gz", "/d", &v(&[]), false),
        "mkdir -p -- /d || exit 2; cd -- /d || exit 2; tar --extract --verbose --use-compress-program 'pigz -p1' --file '/a b.tar.gz'"
    );
    assert_eq!(
        Tar(Compresor::Sin).comando_extraer(&e, "/a.tar", "/d", &v(&[]), false),
        "mkdir -p -- /d || exit 2; cd -- /d || exit 2; tar --extract --verbose --file /a.tar"
    );
}

#[test]
fn flujo_extraer() {
    let f = Flujo(Compresor::Gzip);
    assert_eq!(
        f.comando_extraer(&e8(), "/v/log.gz", "/d", &v(&[("hilos", n(8))]), false),
        "mkdir -p -- /d || exit 2; { set -C; dd if=/v/log.gz bs=1M status=progress | pigz -d -c -p8 > /d/log; }"
    );
    assert_eq!(
        f.comando_extraer(&e_min(), "/v/LOG.GZ", "/d", &v(&[("sobrescribir", si())]), false),
        "mkdir -p -- /d || exit 2; gzip -d -c -- /v/LOG.GZ > /d/LOG"
    );
    assert!(f.comando_extraer(&e_min(), "/v/log", "/d", &v(&[]), false).ends_with("> /d/log.sin_comprimir; }"));
}

#[test]
fn siete_zeta() {
    let e = e8();
    let valores = v(&[("nivel", n(5)), ("metodo", t("LZMA2")), ("hilos", n(8)), ("solido", si())]);
    assert_eq!(
        SieteZ.comando(&e, "/b", &r(&["docs"]), "/tmp/x.7z", &valores, false),
        "cd -- /b || exit 2; rm -f -- /tmp/x.7z /tmp/x.7z.[0-9][0-9][0-9] || exit 2; 7z a -t7z -mx=5 -mmt=8 -m0=LZMA2 -ms=on -bb1 -bsp1 -y -spd -- /tmp/x.7z docs"
    );
    let valores = v(&[
        ("nivel", n(9)),
        ("metodo", t("PPMd")),
        ("hilos", n(2)),
        ("diccionario", n(64 * MIB)),
        ("palabras", n(273)),
        ("solido", no()),
        ("volumen", t("100m")),
    ]);
    assert_eq!(
        SieteZ.comando(&e, "/b", &r(&["a b"]), "/tmp/x.7z", &valores, true),
        "cd -- /b || exit 2; rm -f -- /tmp/x.7z /tmp/x.7z.[0-9][0-9][0-9] || exit 2; 7z a -t7z -mx=9 -mmt=2 -m0=PPMd -md=64m -mfb=273 -ms=off -v100m -p -mhe=on -bb1 -bsp1 -y -spd -- /tmp/x.7z 'a b'"
    );
    // Sin valores: nivel 5, todos los hilos y bloque sólido.
    assert!(SieteZ.comando(&e, "/b", &r(&["a"]), "/x.7z", &v(&[]), false).contains(" -t7z -mx=5 -mmt=8 -ms=on -bb1 "));
    // Al extraer, 7-Zip pide la contraseña si hace falta: no lleva -p.
    for cifrado in [false, true] {
        assert_eq!(
            SieteZ.comando_extraer(&e, "/a.7z", "/d x", &v(&[("hilos", n(8)), ("sobrescribir", si())]), cifrado),
            "mkdir -p -- '/d x' || exit 2; 7z x -mmt=8 -aoa -bb1 -bsp1 -y -spd -o'/d x' -- /a.7z"
        );
    }
    assert!(SieteZ.comando_extraer(&e, "/a.7z", "/d", &v(&[("sobrescribir", no())]), false).contains(" -aos "));
    // Se prefiere 7zz, después 7z y después 7za.
    let mut e = e8();
    e.herramientas.insert("7zz".into(), Default::default());
    assert!(SieteZ.comando(&e, "/b", &r(&["a"]), "/x.7z", &v(&[]), false).starts_with("cd -- /b || exit 2; rm -f -- /x.7z /x.7z.[0-9][0-9][0-9] || exit 2; 7zz a "));
}

#[test]
fn zip() {
    let e = e8();
    assert_eq!(
        Zip.comando(&e, "/b", &r(&["docs", "-raro"]), "/tmp/x.zip", &v(&[("nivel", n(6)), ("metodo", t("deflate"))]), false),
        "cd -- /b || exit 2; rm -f -- /tmp/x.zip /tmp/x.zip.[0-9][0-9][0-9] /tmp/x.z[0-9][0-9] || exit 2; zip --recurse-paths -6 /tmp/x.zip ./docs ./-raro"
    );
    assert_eq!(
        Zip.comando(&e, "/b", &r(&["a"]), "/x.zip", &v(&[("nivel", n(9)), ("metodo", t("bzip2")), ("volumen", t("4g"))]), false),
        "cd -- /b || exit 2; rm -f -- /x.zip /x.zip.[0-9][0-9][0-9] /x.z[0-9][0-9] || exit 2; zip --recurse-paths -9 -Z bzip2 -s 4g /x.zip ./a"
    );
    // Con contraseña se usa 7-Zip, que cifra con AES-256 y la lee de la entrada.
    assert_eq!(
        Zip.comando(&e, "/b", &r(&["a"]), "/x.zip", &v(&[("nivel", n(6)), ("metodo", t("bzip2"))]), true),
        "cd -- /b || exit 2; rm -f -- /x.zip /x.zip.[0-9][0-9][0-9] /x.z[0-9][0-9] || exit 2; 7z a -tzip -mx=6 -mmt=8 -mm=BZip2 -p -mem=AES256 -bb1 -bsp1 -y -spd -- /x.zip a"
    );
    // Sin `zip`, todo va por 7-Zip.
    assert_eq!(
        Zip.comando(&sin(&["zip"]), "/b", &r(&["a"]), "/x.zip", &v(&[("nivel", n(5)), ("hilos", n(4))]), false),
        "cd -- /b || exit 2; rm -f -- /x.zip /x.zip.[0-9][0-9][0-9] /x.z[0-9][0-9] || exit 2; 7z a -tzip -mx=5 -mmt=4 -bb1 -bsp1 -y -spd -- /x.zip a"
    );
    assert_eq!(Zip.comando_extraer(&e, "/a.zip", "/d", &v(&[("sobrescribir", si())]), false), "unzip -o /a.zip -d /d");
    assert_eq!(Zip.comando_extraer(&e, "/a.zip", "/d", &v(&[("sobrescribir", no())]), false), "unzip -n /a.zip -d /d");
    assert_eq!(
        Zip.comando_extraer(&e, "/a.zip", "/d", &v(&[("sobrescribir", si())]), true),
        "mkdir -p -- /d || exit 2; 7z x -mmt=8 -aoa -bb1 -bsp1 -y -spd -o/d -- /a.zip"
    );
    assert!(Zip.comando_extraer(&sin(&["unzip"]), "/a.zip", "/d", &v(&[]), false).contains("7z x "));
}

#[test]
fn rar() {
    let mut e = e8();
    e.herramientas.insert("rar".into(), Default::default());
    let valores = v(&[
        ("nivel", n(5)),
        ("hilos", n(4)),
        ("diccionario", n(64 * MIB)),
        ("solido", no()),
        ("recuperacion", n(3)),
        ("volumen", t("700k")),
    ]);
    assert_eq!(
        Rar.comando(&e, "/b", &r(&["a"]), "/x.rar", &valores, true),
        "cd -- /b || exit 2; rm -f -- /x.rar /x.rar.[0-9][0-9][0-9] /x.part[0-9]*.rar || exit 2; rar a -m5 -mt4 -md64m -s- -rr3p -v700k -hp -y -- /x.rar a"
    );
    assert_eq!(Rar.comando(&e, "/b", &r(&["a"]), "/x.rar", &v(&[]), false), "cd -- /b || exit 2; rm -f -- /x.rar /x.rar.[0-9][0-9][0-9] /x.part[0-9]*.rar || exit 2; rar a -m3 -mt1 -s -y -- /x.rar a");
    // Sin contraseña hay que decírselo: si no, rar se queda esperándola.
    assert_eq!(
        Rar.comando_extraer(&e8(), "/a.rar", "/d/", &v(&[]), false),
        "mkdir -p -- /d/ || exit 2; unrar x -o+ -y -p- -- /a.rar /d/"
    );
    assert_eq!(
        Rar.comando_extraer(&e8(), "/a.rar", "/d", &v(&[("sobrescribir", no())]), true),
        "mkdir -p -- /d || exit 2; unrar x -o- -y -- /a.rar /d/"
    );
}

#[test]
fn validar_los_parametros() {
    assert_eq!(
        SieteZ.validar(&v(&[("volumen", t("10x"))]), false).unwrap(),
        "El tamaño de volumen no es válido. Escriba un número con k, m o g al final, por ejemplo 100m."
    );
    for bueno in ["", "100m", "4G", "1500k", "123"] {
        assert_eq!(SieteZ.validar(&v(&[("volumen", t(bueno))]), false), None, "{bueno}");
    }
    for malo in ["m", "10 m", "-1", "10mb", "1.5g", "10m; rm -rf /"] {
        assert!(SieteZ.validar(&v(&[("volumen", t(malo))]), false).is_some(), "{malo}");
    }
    assert_eq!(
        SieteZ.validar(&v(&[("cifrar", si())]), false).unwrap(),
        "Escriba la contraseña con la que se va a cifrar el archivo."
    );
    assert_eq!(SieteZ.validar(&v(&[("cifrar", si())]), true), None);
}

#[test]
fn reconocer_por_nombre_y_por_contenido() {
    let e = e8();
    assert_eq!(reconocer("X.TAR.GZ", Some(&e)), Some(TGZ));
    assert_eq!(reconocer("a.tgz", Some(&e)), Some(TGZ));
    assert_eq!(reconocer("a.gz", Some(&e)), Some(Flujo(Compresor::Gzip)));
    assert_eq!(reconocer("a.tar", Some(&e)), Some(Tar(Compresor::Sin)));
    assert_eq!(reconocer("a.rar", Some(&e_min())), None);
    assert_eq!(reconocer("a.rar", None), Some(Rar));
    assert_eq!(reconocer("a.txt", Some(&e)), None);
    assert_eq!(reconocer_por_tipo("application/gzip\ntar|si", &e), Some(TGZ));
    assert_eq!(reconocer_por_tipo("application/gzip\ntar|no", &e), Some(Flujo(Compresor::Gzip)));
    assert_eq!(reconocer_por_tipo("application/x-tar\ntar|si", &e), Some(Tar(Compresor::Sin)));
    assert_eq!(reconocer_por_tipo("application/zip\ntar|no", &e), Some(Zip));
    assert_eq!(reconocer_por_tipo("text/plain\ntar|no", &e), None);
    assert_eq!(reconocer_por_tipo("", &e), None);
    assert_eq!(
        comando_identificar("/a b"),
        "file -b --mime-type -- '/a b' 2>/dev/null; if tar -tf '/a b' 2>/dev/null | head -n 1 | grep -q .; \
         then echo 'tar|si'; else echo 'tar|no'; fi"
    );
}

#[test]
fn nombres() {
    assert_eq!(carpeta_comun(&r(&["/home/ana/a", "/home/ana/b/c"])), "/home/ana");
    assert_eq!(carpeta_comun(&r(&["/home/ana/a", "/home/anabel/b"])), "/home");
    assert_eq!(carpeta_comun(&r(&["/a", "/b"])), "/");
    assert_eq!(carpeta_comun(&r(&["/home/ana/docs/"])), "/home/ana");
    assert_eq!(carpeta_comun(&[]), "/");
    assert_eq!(nombres_relativos(&r(&["/etc/", "/var/log"]), "/"), ["etc", "var/log"]);
    assert_eq!(nombres_relativos(&r(&["/home/ana/a", "/home/ana/b/c"]), "/home/ana"), ["a", "b/c"]);
    let e = e8();
    assert_eq!(nombre_propuesto(&r(&["/home/ana/docs/"]), TGZ, &e), "docs.tar.gz");
    assert_eq!(nombre_propuesto(&r(&["/home/ana/a", "/home/ana/b"]), Zip, &e), "ana.zip");
    assert_eq!(nombre_propuesto(&r(&["/a", "/b"]), Zip, &e), "archivos.zip");
    assert_eq!(nombre_propuesto(&r(&["/"]), Zip, &e), "raiz.zip");
    assert_eq!(nombre_propuesto(&[], SieteZ, &e), "archivo.7z");
    assert_eq!(carpeta_propuesta("/x/a.tar.gz"), "/x/a");
    assert_eq!(carpeta_propuesta("/x/A.TGZ"), "/x/A");
    assert_eq!(carpeta_propuesta("/x/.zip"), "/x/extraido");
    assert_eq!(carpeta_propuesta("/x/datos"), "/x/datos");
    // Con volúmenes el archivo no queda con el nombre pedido, sino con
    // el de su primera parte.
    assert_eq!(comando_existe("/a b"), "test -e '/a b' || test -e '/a b.001' && echo existe || echo libre");
    assert_eq!(comando_existe("/x.zip"), "test -e /x.zip || test -e /x.zip.001 || test -e /x.z01 && echo existe || echo libre");
    assert_eq!(
        comando_existe("/x.rar"),
        "test -e /x.rar || test -e /x.rar.001 || test -e /x.part1.rar || test -e /x.part01.rar || test -e /x.part001.rar && echo existe || echo libre"
    );
}
