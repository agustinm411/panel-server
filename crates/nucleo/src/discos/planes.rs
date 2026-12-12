//! Los planes de cada operación: qué comandos se ejecutan y qué se avisa.
//!
//! Nada de aquí toca el servidor: recibe lo leído y devuelve los comandos.

use std::collections::BTreeSet;

use super::{Accion, EXT, Fila, Lectura, es_del_sistema, exigir, fstab, normalizar};
use crate::ResultadoComando;
use crate::shell::citar;

/// Un comando del plan, con lo que se le dice a la persona.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paso {
    pub descripcion: String,
    pub comando: String,
    /// Códigos de salida que también valen, además del 0.
    pub tambien: Vec<i32>,
}

impl Paso {
    fn nuevo(descripcion: impl Into<String>, comando: impl Into<String>, tambien: &[i32]) -> Self {
        Paso { descripcion: descripcion.into(), comando: comando.into(), tambien: tambien.to_vec() }
    }
}

/// Qué paquete instalar si falta una herramienta.
fn paquete(herramienta: &str) -> &str {
    match herramienta {
        "growpart" => "cloud-guest-utils en Debian y Ubuntu, cloud-utils-growpart en RHEL, Rocky y CentOS",
        "resize2fs" | "e2fsck" | "mkfs.ext4" => "e2fsprogs",
        "xfs_growfs" | "mkfs.xfs" => "xfsprogs",
        "btrfs" | "mkfs.btrfs" => "btrfs-progs",
        "wipefs" => "util-linux",
        "mkfs.vfat" => "dosfstools",
        otra => otra,
    }
}

/// Mensaje con lo que falta instalar, si falta algo.
pub fn faltantes(necesarias: &[&str], herramientas: &BTreeSet<String>) -> Option<String> {
    let faltan: Vec<String> = necesarias
        .iter()
        .filter(|h| !herramientas.contains(**h))
        .map(|h| format!("{h} (paquete {})", paquete(h)))
        .collect();
    if faltan.is_empty() { None } else { Some(format!("Falta en el servidor: {}.", faltan.join("; "))) }
}

// --- Ampliar -------------------------------------------------------------------

/// `(pasos, avisos)` para ampliar la fila.
pub fn plan_ampliar(fila: &Fila, herramientas: &BTreeSet<String>) -> Result<(Vec<Paso>, Vec<String>), String> {
    exigir(fila, Accion::Ampliar)?;
    let mut pasos = Vec::new();
    let mut avisos = Vec::new();
    let mut necesarias = Vec::new();
    let ruta = citar(&fila.ruta);

    if fila.tipo == "part" {
        match fila.particion {
            Some(particion) if fila.libre > 0 => {
                necesarias.push("growpart");
                let disco = citar(&format!("/dev/{}", fila.padre));
                // growpart sale con 1 cuando no hay nada que agrandar (NOCHANGE).
                pasos.push(Paso::nuevo(
                    format!(
                        "Agrandar la partición {particion} de /dev/{} hasta el final del espacio libre ({})",
                        fila.padre, fila.libre_texto
                    ),
                    format!("growpart {disco} {particion}"),
                    &[1],
                ));
            }
            _ => avisos.push(
                "No hay espacio libre detrás de la partición. Si agrandó el disco en la consola, use antes \
                 «Reconocer cambios». Se ampliará solo el sistema de archivos, por si es más chico que la partición."
                    .to_owned(),
            ),
        }
    }

    let fs = fila.fs.as_str();
    if EXT.contains(&fs) {
        necesarias.push("resize2fs");
        if fila.punto.is_empty() {
            necesarias.push("e2fsck");
            avisos.push(
                "El sistema de archivos no está montado: antes de ampliarlo se revisa con e2fsck, que en un disco \
                 grande puede tardar."
                    .to_owned(),
            );
            // e2fsck: 1 es «errores corregidos», que no impide seguir.
            pasos.push(Paso::nuevo("Revisar el sistema de archivos", format!("e2fsck -f -p {ruta}"), &[1]));
        }
        pasos.push(Paso::nuevo(format!("Ampliar el sistema de archivos {fs}"), format!("resize2fs {ruta}"), &[]));
    } else if fs == "xfs" {
        necesarias.push("xfs_growfs");
        pasos.push(Paso::nuevo(
            "Ampliar el sistema de archivos xfs",
            format!("xfs_growfs {}", citar(&fila.punto)),
            &[],
        ));
    } else if fs == "btrfs" {
        necesarias.push("btrfs");
        pasos.push(Paso::nuevo(
            "Ampliar el sistema de archivos btrfs",
            format!("btrfs filesystem resize max {}", citar(&fila.punto)),
            &[],
        ));
    }

    match faltantes(&necesarias, herramientas) {
        Some(falta) => Err(falta),
        None => Ok((pasos, avisos)),
    }
}

/// Los pasos como un solo guion: se corta en el primero que falla.
pub fn guion(pasos: &[Paso]) -> String {
    pasos
        .iter()
        .map(|paso| {
            let aceptados: Vec<String> =
                std::iter::once(0).chain(paso.tambien.iter().copied()).map(|c| c.to_string()).collect();
            format!(
                "echo {}; echo {}; {}; r=$?; case \" {} \" in *\" $r \"*) ;; *) exit $r;; esac",
                citar(&format!(">> {}", paso.descripcion)),
                citar(&format!("$ {}", paso.comando)),
                paso.comando,
                aceptados.join(" ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// --- Montar y desmontar ----------------------------------------------------------

const LARGO_MAXIMO: usize = 255;

/// Sin espacios: en fstab irían escapados, y no vale la pena el riesgo.
fn punto_valido(texto: &str) -> bool {
    texto.starts_with('/') && texto.chars().all(|c| c.is_ascii_alphanumeric() || "._@+-/".contains(c))
}

/// La carpeta donde montar, normalizada.
pub fn validar_punto(texto: &str) -> Result<String, String> {
    let texto = texto.trim();
    if texto.is_empty() {
        return Err("Escriba la carpeta donde montar.".to_owned());
    }
    if !texto.starts_with('/') {
        return Err("La carpeta tiene que ser una ruta absoluta, que empiece con /.".to_owned());
    }
    if texto.chars().count() > LARGO_MAXIMO || !punto_valido(texto) {
        return Err("La carpeta solo puede tener letras sin acentos, números y . _ - @ +, sin espacios.".to_owned());
    }
    if texto.split('/').any(|parte| parte == "..") {
        return Err("La carpeta no puede tener «..».".to_owned());
    }
    let punto = normalizar(texto);
    if es_del_sistema(&punto) {
        return Err(format!("{punto} es una carpeta del sistema: no se monta nada encima."));
    }
    Ok(punto)
}

/// Comando sin root que dice cómo está la carpeta: `NO_ES_CARPETA`,
/// `NO_VACIA` o `MONTADO`, una palabra por línea.
pub fn comprobar_punto(punto: &str) -> String {
    let p = citar(punto);
    format!(
        "if [ -e {p} ] && [ ! -d {p} ]; then echo NO_ES_CARPETA; fi; \
         if [ -d {p} ] && [ -n \"$(ls -A {p} 2>/dev/null)\" ]; then echo NO_VACIA; fi; \
         if command -v mountpoint >/dev/null 2>&1 && mountpoint -q {p}; then echo MONTADO; fi; exit 0"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanMontar {
    pub comandos: Vec<String>,
    pub avisos: Vec<String>,
    /// La línea que se agrega a `/etc/fstab`, si se agrega.
    pub linea: Option<String>,
}

/// `estado` es la salida de [`comprobar_punto`].
pub fn plan_montar(
    fila: &Fila,
    punto: &str,
    solo_lectura: bool,
    al_arrancar: bool,
    lectura: &Lectura,
    estado: &str,
) -> Result<PlanMontar, String> {
    exigir(fila, Accion::Montar)?;
    let marcas: BTreeSet<&str> = estado.split_whitespace().collect();
    if marcas.contains("NO_ES_CARPETA") {
        return Err(format!("{punto} existe y no es una carpeta."));
    }
    if marcas.contains("MONTADO") || lectura.filas.iter().any(|f| f.punto == punto) {
        return Err(format!("Ya hay algo montado en {punto}."));
    }

    let mut avisos = Vec::new();
    if marcas.contains("NO_VACIA") {
        avisos.push(format!(
            "{punto} no está vacía: lo que tiene quedará oculto mientras el disco esté montado (no se borra)."
        ));
    }

    let mut linea = None;
    if al_arrancar {
        if fila.uuid.is_empty() {
            return Err("El dispositivo no tiene UUID: no se puede agregar a /etc/fstab de forma segura.".to_owned());
        }
        if let Some((origen, _)) = fstab::entradas(&lectura.fstab).into_iter().find(|(_, destino)| destino == punto)
        {
            return Err(format!(
                "/etc/fstab ya tiene una línea para {punto} ({origen}). Quítela o elija otra carpeta."
            ));
        }
        if fila.en_fstab {
            avisos.push("El dispositivo ya figura en /etc/fstab: no se agrega otra línea.".to_owned());
        } else {
            linea = Some(fstab::linea(&fila.uuid, punto, &fila.fs, solo_lectura));
        }
    }

    let opciones = if solo_lectura { "-o ro " } else { "" };
    let comandos = vec![
        format!("mkdir -p {}", citar(punto)),
        format!("mount {opciones}{} {}", citar(&fila.ruta), citar(punto)),
    ];
    Ok(PlanMontar { comandos, avisos, linea })
}

pub fn comando_desmontar(fila: &Fila) -> Result<String, String> {
    exigir(fila, Accion::Desmontar)?;
    Ok(format!("umount {}", citar(&fila.punto)))
}

/// Qué procesos usan el punto de montaje (fuser escribe en stderr).
pub fn comando_ocupado(punto: &str) -> String {
    format!("fuser -vm {} 2>&1; exit 0", citar(punto))
}

/// El desmontaje falló porque algo usa la carpeta.
pub fn ocupado(resultado: &ResultadoComando) -> bool {
    let texto = format!("{}{}", resultado.stdout, resultado.stderr).to_lowercase();
    texto.contains("busy") || texto.contains("ocupado")
}

// --- Formatear -------------------------------------------------------------------

/// Con qué se formatea cada sistema: `(sistema, programa, opciones fijas,
/// opción de la etiqueta, largo máximo de la etiqueta)`. `-F` y `-f` pisan lo
/// que haya sin preguntar (ya se preguntó en el diálogo); `-I` deja a
/// mkfs.vfat usar un disco entero, sin particiones.
pub const FORMATOS: [(&str, &str, &str, &str, usize); 4] = [
    ("ext4", "mkfs.ext4", "-F", "-L", 16),
    ("xfs", "mkfs.xfs", "-f", "-L", 12),
    ("btrfs", "mkfs.btrfs", "-f", "-L", 255),
    ("vfat", "mkfs.vfat", "-I", "-n", 11),
];

fn formato(fs: &str) -> Option<&'static (&'static str, &'static str, &'static str, &'static str, usize)> {
    FORMATOS.iter().find(|f| f.0 == fs)
}

pub fn largo_etiqueta(fs: &str) -> Option<usize> {
    formato(fs).map(|f| f.4)
}

fn etiqueta_valida(texto: &str) -> bool {
    !texto.is_empty() && texto.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// La etiqueta para el sistema `fs`, o vacía si no se quiere. En vfat va en
/// mayúsculas, como la escribe Windows.
pub fn validar_etiqueta(fs: &str, texto: &str) -> Result<String, String> {
    let texto = texto.trim();
    if texto.is_empty() {
        return Ok(String::new());
    }
    let largo = largo_etiqueta(fs).ok_or("Elija ext4, xfs, btrfs o vfat.")?;
    if !etiqueta_valida(texto) {
        return Err("La etiqueta solo puede tener letras sin acentos, números y . _ -, sin espacios.".to_owned());
    }
    if texto.len() > largo {
        return Err(format!("En {fs} la etiqueta puede tener hasta {largo} caracteres."));
    }
    Ok(if fs == "vfat" { texto.to_uppercase() } else { texto.to_owned() })
}

/// Lo que la interfaz mostró del dispositivo cuando se lo eligió.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visto {
    pub fs: String,
    pub uuid: String,
    pub tamano: u64,
}

impl Visto {
    pub fn de(fila: &Fila) -> Self {
        Visto { fs: fila.fs.clone(), uuid: fila.uuid.clone(), tamano: fila.tamano }
    }
}

/// Que el dispositivo siga siendo el que se eligió: si entre la lista y la
/// confirmación cambió (otro disco tomó el nombre, se formateó por otro
/// lado), no se toca.
pub fn comprobar_visto(fila: &Fila, visto: &Visto) -> Result<(), String> {
    if *visto == Visto::de(fila) {
        Ok(())
    } else {
        Err(format!("{} cambió desde que se leyó la lista. Actualice la lista y vuelva a elegirlo.", fila.ruta))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanFormatear {
    pub pasos: Vec<Paso>,
    pub avisos: Vec<String>,
    /// El `/etc/fstab` nuevo, si hay que quitarle líneas.
    pub fstab: Option<String>,
    pub quitadas: Vec<String>,
}

pub fn plan_formatear(
    fila: &Fila,
    fs: &str,
    etiqueta: &str,
    confirmacion: &str,
    visto: &Visto,
    lectura: &Lectura,
) -> Result<PlanFormatear, String> {
    exigir(fila, Accion::Formatear)?;
    comprobar_visto(fila, visto)?;
    let Some(&(_, programa, opciones, opcion_etiqueta, _)) = formato(fs) else {
        return Err("Elija ext4, xfs, btrfs o vfat.".to_owned());
    };
    if confirmacion.trim() != fila.id {
        return Err(format!("Para confirmar, escriba {}.", fila.id));
    }
    let etiqueta = validar_etiqueta(fs, etiqueta)?;
    if let Some(falta) = faltantes(&["wipefs", programa], &lectura.herramientas) {
        return Err(falta);
    }

    let ruta = citar(&fila.ruta);
    let con_etiqueta =
        if etiqueta.is_empty() { String::new() } else { format!(" {opcion_etiqueta} {}", citar(&etiqueta)) };
    let pasos = vec![
        // Sin esto, una tabla de particiones vieja (su copia al final del
        // disco) o la firma de otro sistema pueden confundir a blkid.
        Paso::nuevo(
            "Borrar las firmas anteriores (sistema de archivos, tabla de particiones)",
            format!("wipefs -a {ruta}"),
            &[],
        ),
        Paso::nuevo(
            format!("Crear el sistema de archivos {fs}"),
            format!("{programa} {opciones}{con_etiqueta} {ruta}"),
            &[],
        ),
        // Que lsblk vea ya el UUID nuevo al volver a leer. 127: no hay udevadm.
        Paso::nuevo("Esperar a que el sistema reconozca el formato nuevo", "udevadm settle --timeout=15", &[127]),
    ];

    let mut descripcion = if fila.fs.is_empty() { "sin formato".to_owned() } else { fila.fs.clone() };
    if !fila.etiqueta.is_empty() {
        descripcion.push_str(&format!(", etiqueta «{}»", fila.etiqueta));
    }
    let mut avisos = vec![format!(
        "Se borrará todo lo que tiene {} ({}, {descripcion}). No se puede deshacer.",
        fila.ruta, fila.tamano_texto
    )];

    // El UUID cambia: una línea vieja en fstab apuntaría a algo que ya no
    // existe. Se quita antes de formatear, con copia del fstab anterior.
    let mut nuevo = None;
    let mut quitadas = Vec::new();
    if fila.en_fstab {
        let (texto, lineas) = fstab::quitar(&lectura.fstab, fila, "");
        if !lineas.is_empty() {
            avisos.push(format!("Se quitará de /etc/fstab: {}", lineas.join(" | ")));
            nuevo = Some(texto);
            quitadas = lineas;
        }
    }
    Ok(PlanFormatear { pasos, avisos, fstab: nuevo, quitadas })
}

// --- Para los diálogos -----------------------------------------------------------

/// La carpeta que se propone para montar la fila.
pub fn punto_sugerido(fila: &Fila) -> String {
    let nombre = if etiqueta_valida(&fila.etiqueta) { &fila.etiqueta } else { &fila.id };
    format!("/mnt/{nombre}")
}

/// La etiqueta que se propone al formatear: la que tiene, si sirve.
pub fn etiqueta_sugerida(fila: &Fila) -> String {
    if etiqueta_valida(&fila.etiqueta) && fila.etiqueta.len() <= 16 { fila.etiqueta.clone() } else { String::new() }
}

/// La aclaración que acompaña al campo de la etiqueta.
pub fn nota_etiqueta(fs: &str) -> String {
    let largo = largo_etiqueta(fs).unwrap_or(16);
    let cierre = if fs == "vfat" { ", en mayúsculas." } else { "." };
    format!("Hasta {largo} letras sin acentos, números y . _ -{cierre}")
}
