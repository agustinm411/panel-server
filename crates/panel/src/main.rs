//! Panel de Administración: administración de servidores Linux por SSH.

// En Windows el programa no abre una consola al iniciarse.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod anuncio;
mod dialogos;
mod estilo;
mod hilo;
mod panel_tarea;
mod prototipo;
mod ventana;

fn main() {
    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    let autoprueba = argumentos.iter().any(|a| a == "--autoprueba");
    // `--seccion=N` abre directamente la sección número N (desde 1).
    let inicial = argumentos
        .iter()
        .find_map(|a| a.strip_prefix("--seccion=")?.parse::<usize>().ok())
        .map_or(0, |n| n.saturating_sub(1));
    let resultado = wxdragon::main(move |_| {
        ventana::abrir(prototipo::secciones(), inicial, autoprueba);
    });
    if let Err(e) = resultado {
        eprintln!("No se pudo iniciar la interfaz: {e}");
        std::process::exit(1);
    }
}
