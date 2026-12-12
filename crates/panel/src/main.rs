//! Panel de Administración: administración de servidores Linux por SSH.

// En Windows el programa no abre una consola al iniciarse.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod anuncio;
mod dialogos;
mod estilo;
mod hilo;
mod ventana;

use wxdragon::prelude::*;

use ventana::{Seccion, SeccionCreada};

fn inicio(padre: &Panel, _contexto: &ventana::Contexto) -> SeccionCreada {
    let panel = Panel::builder(padre).build();
    let foco = panel;
    SeccionCreada {
        panel,
        acciones: Vec::new(),
        enfocar: std::rc::Rc::new(move || foco.set_focus()),
        al_mostrar: None,
        pruebas: Vec::new(),
    }
}

fn main() {
    let autoprueba = std::env::args().any(|a| a == "--autoprueba");
    let resultado = wxdragon::main(move |_| {
        ventana::abrir(vec![Seccion { nombre: "Inicio", crear: inicio }], autoprueba);
    });
    if let Err(e) = resultado {
        eprintln!("No se pudo iniciar la interfaz: {e}");
        std::process::exit(1);
    }
}
