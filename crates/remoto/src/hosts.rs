//! Las llaves de servidor recordadas: la primera vez se confía y se anota
//! la huella; si después cambia, se avisa.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Default)]
struct Archivo {
    version: u32,
    #[serde(default)]
    hosts: BTreeMap<String, String>,
}

/// El archivo `hosts_conocidos.json`.
#[derive(Debug, Clone)]
pub struct Hosts {
    ruta: PathBuf,
}

fn entrada(servidor: &str, puerto: u16) -> String {
    format!("{}:{puerto}", servidor.trim().to_lowercase())
}

impl Hosts {
    /// `ruta` es el archivo; no hace falta que exista.
    pub fn abrir(ruta: PathBuf) -> Hosts {
        Hosts { ruta }
    }

    /// El archivo del programa, en la carpeta de datos.
    pub fn del_programa() -> Hosts {
        Hosts::abrir(crate::datos::carpeta().join("hosts_conocidos.json"))
    }

    /// Un archivo que falta, está dañado o es de otra versión cuenta como vacío.
    fn leer(&self) -> BTreeMap<String, String> {
        std::fs::read(&self.ruta)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Archivo>(&bytes).ok())
            .filter(|archivo| archivo.version == VERSION)
            .map(|archivo| archivo.hosts)
            .unwrap_or_default()
    }

    /// La huella recordada de ese servidor, si hay.
    pub fn huella(&self, servidor: &str, puerto: u16) -> Option<String> {
        self.leer().remove(&entrada(servidor, puerto))
    }

    /// Anota (o cambia) la huella de ese servidor.
    pub fn recordar(&self, servidor: &str, puerto: u16, huella: &str) -> io::Result<()> {
        let mut hosts = self.leer();
        hosts.insert(entrada(servidor, puerto), huella.to_owned());
        let texto = serde_json::to_vec_pretty(&Archivo {
            version: VERSION,
            hosts,
        })
        .map_err(io::Error::other)?;
        if let Some(carpeta) = self.ruta.parent() {
            std::fs::create_dir_all(carpeta)?;
        }
        // Se escribe aparte y se renombra: un corte no deja medio archivo.
        let temporal = self.ruta.with_extension("json.tmp");
        let mut archivo = std::fs::File::create(&temporal)?;
        archivo.write_all(&texto)?;
        archivo.sync_all()?;
        drop(archivo);
        std::fs::rename(&temporal, &self.ruta)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn recuerda_y_cambia() {
        let carpeta = tempfile::tempdir().unwrap();
        let hosts = Hosts::abrir(carpeta.path().join("sub").join("hosts_conocidos.json"));
        assert_eq!(hosts.huella("srv", 22), None);
        hosts.recordar("srv", 22, "SHA256:aaa").unwrap();
        hosts.recordar("Otro", 2222, "SHA256:bbb").unwrap();
        assert_eq!(hosts.huella("srv", 22).as_deref(), Some("SHA256:aaa"));
        assert_eq!(hosts.huella("otro", 2222).as_deref(), Some("SHA256:bbb"));
        assert_eq!(hosts.huella("srv", 2222), None);
        hosts.recordar("srv", 22, "SHA256:ccc").unwrap();
        assert_eq!(hosts.huella("srv", 22).as_deref(), Some("SHA256:ccc"));
        let texto =
            std::fs::read_to_string(carpeta.path().join("sub").join("hosts_conocidos.json"))
                .unwrap();
        let valor: serde_json::Value = serde_json::from_str(&texto).unwrap();
        assert_eq!(valor["version"], 1);
        assert_eq!(valor["hosts"]["srv:22"], "SHA256:ccc");
    }

    #[test]
    fn un_archivo_danado_cuenta_como_vacio() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("hosts_conocidos.json");
        std::fs::write(&ruta, b"{ esto no es json").unwrap();
        let hosts = Hosts::abrir(ruta);
        assert_eq!(hosts.huella("srv", 22), None);
        hosts.recordar("srv", 22, "SHA256:aaa").unwrap();
        assert_eq!(hosts.huella("srv", 22).as_deref(), Some("SHA256:aaa"));
    }
}
