//! `/etc/fstab`: qué se monta al arrancar, y cómo agregar o quitar una
//! línea sin tocar las demás.

use std::collections::BTreeSet;

use super::{EXT, Fila};

/// fstab escapa los espacios y otros caracteres como `\040`.
pub fn desescapar(campo: &str) -> String {
    let bytes = campo.as_bytes();
    let mut salida = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let octal = |j: usize| bytes.get(j).filter(|b| (b'0'..=b'7').contains(*b)).map(|b| u32::from(b - b'0'));
        if bytes[i] == b'\\'
            && let (Some(a), Some(b), Some(c)) = (octal(i + 1), octal(i + 2), octal(i + 3))
        {
            let mut tampon = [0u8; 4];
            let letra = char::from_u32(a * 64 + b * 8 + c).unwrap_or(char::REPLACEMENT_CHARACTER);
            salida.extend_from_slice(letra.encode_utf8(&mut tampon).as_bytes());
            i += 4;
        } else {
            salida.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&salida).into_owned()
}

/// `[(origen, punto)]` de las líneas que no son comentarios.
pub fn entradas(texto: &str) -> Vec<(String, String)> {
    texto
        .lines()
        .filter_map(|linea| {
            let mut trozos = linea.split_whitespace();
            let (origen, punto) = (trozos.next()?, trozos.next()?);
            (!origen.starts_with('#')).then(|| (origen.to_owned(), desescapar(punto)))
        })
        .collect()
}

/// Las formas en que una línea de fstab puede nombrar al dispositivo.
pub fn origenes(fila: &Fila) -> BTreeSet<String> {
    let mut nombres =
        BTreeSet::from([fila.ruta.clone(), format!("/dev/{}", fila.nombre), format!("/dev/mapper/{}", fila.nombre)]);
    if !fila.uuid.is_empty() {
        nombres.insert(format!("UUID={}", fila.uuid));
        nombres.insert(format!("/dev/disk/by-uuid/{}", fila.uuid));
    }
    if !fila.etiqueta.is_empty() {
        nombres.insert(format!("LABEL={}", fila.etiqueta));
        nombres.insert(format!("/dev/disk/by-label/{}", fila.etiqueta));
    }
    nombres
}

/// Si fstab nombra al dispositivo o a su punto de montaje.
pub fn en_fstab(texto: &str, fila: &Fila) -> bool {
    let nombres = origenes(fila);
    entradas(texto)
        .iter()
        .any(|(origen, punto)| nombres.contains(origen) || (!fila.punto.is_empty() && *punto == fila.punto))
}

/// La línea con que se monta al arrancar.
pub fn linea(uuid: &str, punto: &str, fs: &str, solo_lectura: bool) -> String {
    // nofail: si el disco falta (se lo quitó en la consola), la máquina
    // arranca igual. Es lo que recomienda Google para los discos extra.
    let opciones = if solo_lectura { "defaults,nofail,ro" } else { "defaults,nofail" };
    let revisar = if EXT.contains(&fs) || fs == "vfat" { 2 } else { 0 };
    format!("UUID={uuid} {punto} {fs} {opciones} 0 {revisar}")
}

pub fn agregar(texto: &str, linea: &str) -> String {
    let salto = if texto.is_empty() || texto.ends_with('\n') { "" } else { "\n" };
    format!("{texto}{salto}{linea}\n")
}

/// `(texto nuevo, líneas quitadas)`: las de ese punto de montaje o ese
/// dispositivo. Los comentarios y el resto quedan como estaban.
pub fn quitar(texto: &str, fila: &Fila, punto: &str) -> (String, Vec<String>) {
    let nombres = origenes(fila);
    let mut quedan = String::new();
    let mut quitadas = Vec::new();
    for renglon in texto.split_inclusive('\n') {
        let mut trozos = renglon.split_whitespace();
        let se_quita = match (trozos.next(), trozos.next()) {
            (Some(origen), Some(destino)) if !origen.starts_with('#') => {
                desescapar(destino) == punto || nombres.contains(origen)
            }
            _ => false,
        };
        if se_quita {
            quitadas.push(renglon.trim_end_matches('\n').to_owned());
        } else {
            quedan.push_str(renglon);
        }
    }
    (quedan, quitadas)
}

/// El fstab nuevo llega por la entrada. Se escribe aparte, se comprueba con
/// findmnt (si el actual ya pasa la comprobación: si no, cualquier error
/// viejo impediría tocarlo) y recién entonces reemplaza al actual, después
/// de guardar una copia con fecha. `cat >` en vez de mover conserva dueño,
/// permisos y etiqueta de SELinux.
pub const ESCRIBIR_FSTAB: &str = concat!(
    "nuevo=/etc/fstab.panel-nuevo; ",
    "cat > \"$nuevo\" || exit 1; ",
    "if command -v findmnt >/dev/null 2>&1 ",
    "&& findmnt --verify --tab-file /etc/fstab >/dev/null 2>&1; then ",
    "if ! findmnt --verify --tab-file \"$nuevo\"; then ",
    "rm -f \"$nuevo\"; ",
    "echo 'El fstab nuevo no pasó la comprobación: no se cambió.' >&2; ",
    "exit 1; fi; fi; ",
    "copia=/etc/fstab.panel-$(date +%Y%m%d-%H%M%S); ",
    "cp -p /etc/fstab \"$copia\" || { rm -f \"$nuevo\"; exit 1; }; ",
    "cat \"$nuevo\" > /etc/fstab && rm -f \"$nuevo\" ",
    "&& echo \"Copia del fstab anterior: $copia\""
);
