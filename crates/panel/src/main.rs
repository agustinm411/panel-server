//! Panel de Administración: administración de servidores Linux por SSH.

// En Windows el programa no abre una consola al iniciarse.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod anuncio;
mod compresion;
mod asistente_compose;
mod atajos;
mod dialogos;
mod dialogos_archivos;
mod editor;
mod dialogos_bd;
mod dialogos_contenedores;
mod dialogos_cuentas;
mod dialogos_discos;
mod estilo;
mod formulario_compose;
mod formulario_correo;
mod geometria;
mod hilo;
mod panel_tarea;
mod parrafo;
mod pantalla_conexion;
mod prototipo;
mod reloj;
mod selector;
mod seccion_conexion;
mod seccion_archivos;
mod seccion_bd;
mod seccion_correo;
mod seccion_contenedores;
mod seccion_discos;
mod seccion_info;
mod seccion_programas;
mod seccion_usuarios;
mod sesion;
mod teclas;
mod ventana;

/// Los perfiles de ejemplo con los que corre la autoprueba, para no tocar
/// los del usuario. No llevan contraseña.
const PERFILES_DE_PRUEBA: &str = r#"{
  "version": 1,
  "perfiles": [
    {"servidor": "zeta", "puerto": 2222, "usuario": "root", "autenticacion": "key",
     "llave": "/ruta/de/prueba/id_ed25519", "secreto": ""},
    {"servidor": "alfa", "puerto": 22, "usuario": "ana", "autenticacion": "password",
     "llave": "", "secreto": ""}
  ]
}"#;

/// La autoprueba trabaja en una carpeta de datos propia, que se borra al
/// terminar. Devuelve la carpeta creada.
fn datos_de_autoprueba() -> Option<std::path::PathBuf> {
    if std::env::var_os(remoto::datos::VARIABLE).is_some() {
        return None;
    }
    let carpeta = std::env::temp_dir().join(format!("panel-admin-autoprueba-{}", std::process::id()));
    std::fs::create_dir_all(&carpeta).ok()?;
    std::fs::write(carpeta.join("credenciales.json"), PERFILES_DE_PRUEBA).ok()?;
    // SAFETY: todavía no hay ningún otro hilo: la interfaz no arrancó.
    unsafe { std::env::set_var(remoto::datos::VARIABLE, &carpeta) };
    Some(carpeta)
}

fn main() {
    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    let autoprueba = argumentos.iter().any(|a| a == "--autoprueba");
    // `--prototipo` abre las secciones de ensayo, sin conexión a ningún
    // servidor: sirven para probar los controles con un lector de pantalla.
    let prototipo = argumentos.iter().any(|a| a == "--prototipo");
    // `--seccion=N` abre directamente la sección número N (desde 1).
    let inicial = argumentos
        .iter()
        .find_map(|a| a.strip_prefix("--seccion=")?.parse::<usize>().ok())
        .map_or(0, |n| n.saturating_sub(1));
    let datos_temporales = if autoprueba { datos_de_autoprueba() } else { None };
    let resultado = wxdragon::main(move |_| {
        let modo = if prototipo { ventana::Modo::Prototipo(prototipo::secciones()) } else { ventana::Modo::Programa };
        ventana::abrir(modo, inicial, autoprueba);
    });
    if let Some(carpeta) = datos_temporales {
        let _ = std::fs::remove_dir_all(carpeta);
    }
    if let Err(e) = resultado {
        eprintln!("No se pudo iniciar la interfaz: {e}");
        std::process::exit(1);
    }
}
