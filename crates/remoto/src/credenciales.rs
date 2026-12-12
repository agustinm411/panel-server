//! Los perfiles de conexión guardados, para no volver a escribirlos.
//!
//! El archivo es el mismo `credenciales.json` del programa original, con
//! el mismo formato. De todo lo que se guarda, la contraseña es el único
//! campo secreto y nunca va en claro: la protege el `Almacen` del sistema.
//! Donde no hay almacén, los perfiles siguen sirviendo sin contraseña.

use std::fmt;
use std::io::Write;
use std::path::PathBuf;

use nucleo::conexion::{Autenticacion, PUERTO_POR_DEFECTO, nombre_perfil};
use serde::Serialize;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::almacen::{Almacen, almacen_del_sistema};

const VERSION: u32 = 1;

pub const AVISO_SIN_ALMACEN: &str = "Este sistema no tiene un almacén de contraseñas disponible, así que la \
                                     contraseña no se guardó. El resto de los datos sí.";
pub const AVISO_ILEGIBLE: &str = "No se pudo recuperar la contraseña guardada: viene de otra cuenta o de otro \
                                  equipo. Escríbala de nuevo.";

/// Un perfil guardado, con la contraseña ya recuperada.
#[derive(Clone, PartialEq, Eq)]
pub struct Perfil {
    pub servidor: String,
    pub puerto: u16,
    pub usuario: String,
    pub autenticacion: Autenticacion,
    /// Ruta del archivo de llave privada, si se entra con llave.
    pub llave: String,
    /// La contraseña; vacía si no se guardó o no se pudo recuperar.
    pub clave: Zeroizing<String>,
    /// Había una contraseña guardada y no se pudo recuperar.
    pub ilegible: bool,
}

impl Perfil {
    /// La etiqueta del perfil, que también es su identidad: guardar dos
    /// veces el mismo usuario, servidor y puerto actualiza la entrada.
    pub fn nombre(&self) -> String {
        nombre_perfil(&self.usuario, &self.servidor, self.puerto)
    }
}

impl fmt::Debug for Perfil {
    // La contraseña no sale nunca en un registro.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Perfil")
            .field("nombre", &self.nombre())
            .field("autenticacion", &self.autenticacion)
            .field("llave", &self.llave)
            .field("con_clave", &!self.clave.is_empty())
            .field("ilegible", &self.ilegible)
            .finish()
    }
}

/// Un perfil tal como está en el disco.
#[derive(Serialize, Clone)]
struct Guardado {
    servidor: String,
    puerto: u16,
    usuario: String,
    autenticacion: &'static str,
    llave: String,
    secreto: String,
}

#[derive(Serialize)]
struct Archivo<'a> {
    version: u32,
    perfiles: &'a [Guardado],
}

fn texto(valor: Option<&Value>) -> String {
    match valor {
        Some(Value::String(texto)) => texto.clone(),
        Some(Value::Number(numero)) => numero.to_string(),
        _ => String::new(),
    }
}

fn puerto(valor: Option<&Value>) -> u16 {
    let numero = match valor {
        Some(Value::Number(numero)) => numero.as_u64(),
        Some(Value::String(texto)) => texto.trim().parse().ok(),
        _ => None,
    };
    numero
        .and_then(|n| u16::try_from(n).ok())
        .filter(|p| *p != 0)
        .unwrap_or(PUERTO_POR_DEFECTO)
}

impl Guardado {
    fn de_disco(valor: &Value) -> Option<Guardado> {
        let campos = valor.as_object()?;
        Some(Guardado {
            servidor: texto(campos.get("servidor")),
            puerto: puerto(campos.get("puerto")),
            usuario: texto(campos.get("usuario")),
            autenticacion: if campos.get("autenticacion").and_then(Value::as_str) == Some("key") {
                "key"
            } else {
                "password"
            },
            llave: texto(campos.get("llave")),
            secreto: texto(campos.get("secreto")),
        })
    }

    fn nombre(&self) -> String {
        nombre_perfil(&self.usuario, &self.servidor, self.puerto)
    }
}

/// Los perfiles guardados de este usuario.
pub struct Credenciales {
    ruta: PathBuf,
    almacen: Box<dyn Almacen>,
}

impl Credenciales {
    pub fn nuevas(ruta: PathBuf, almacen: Box<dyn Almacen>) -> Credenciales {
        Credenciales { ruta, almacen }
    }

    /// Las del programa: `credenciales.json` en la carpeta de datos, con
    /// el almacén de contraseñas del sistema.
    pub fn del_sistema() -> Credenciales {
        Credenciales::nuevas(
            crate::datos::carpeta().join("credenciales.json"),
            almacen_del_sistema(),
        )
    }

    /// Lo que hay en el disco, ordenado por nombre. Vacío si no hay
    /// archivo o está dañado.
    fn leer(&self) -> Vec<Guardado> {
        let Ok(bytes) = std::fs::read(&self.ruta) else {
            return Vec::new();
        };
        let Ok(Value::Object(datos)) = serde_json::from_slice::<Value>(&bytes) else {
            return Vec::new();
        };
        let Some(Value::Array(lista)) = datos.get("perfiles") else {
            return Vec::new();
        };
        let mut perfiles: Vec<Guardado> = lista.iter().filter_map(Guardado::de_disco).collect();
        perfiles.sort_by_key(Guardado::nombre);
        perfiles
    }

    /// Se escribe aparte y se reemplaza de una vez: si algo falla a mitad
    /// de camino, el archivo anterior queda intacto.
    fn escribir(&self, perfiles: &[Guardado]) -> Result<(), String> {
        let fallo = |e: std::io::Error| format!("No se pudieron guardar los perfiles: {e}");
        let mut salida = Vec::new();
        let mut escritor = serde_json::Serializer::with_formatter(
            &mut salida,
            serde_json::ser::PrettyFormatter::new(),
        );
        Archivo {
            version: VERSION,
            perfiles,
        }
        .serialize(&mut escritor)
        .map_err(|e| fallo(e.into()))?;
        if let Some(carpeta) = self.ruta.parent() {
            std::fs::create_dir_all(carpeta).map_err(fallo)?;
        }
        let mut temporal = self.ruta.clone().into_os_string();
        temporal.push(".tmp");
        let temporal = PathBuf::from(temporal);
        let mut opciones = std::fs::OpenOptions::new();
        opciones.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opciones.mode(0o600);
        }
        let mut archivo = opciones.open(&temporal).map_err(fallo)?;
        archivo
            .write_all(&salida)
            .and_then(|()| archivo.sync_all())
            .map_err(fallo)?;
        drop(archivo);
        std::fs::rename(&temporal, &self.ruta).map_err(fallo)
    }

    /// Los perfiles guardados, ordenados por nombre, con sus contraseñas.
    /// Si una contraseña no se puede recuperar, ese perfil viene con
    /// `ilegible` y el resto de sus datos sigue sirviendo.
    pub fn cargar(&self) -> Vec<Perfil> {
        self.leer()
            .into_iter()
            .map(|guardado| {
                let nombre = guardado.nombre();
                let (clave, ilegible) = if guardado.secreto.is_empty() {
                    (String::new(), false)
                } else if !self.almacen.disponible() {
                    (String::new(), true)
                } else {
                    match self.almacen.leer(&nombre, &guardado.secreto) {
                        Ok(Some(clave)) => (clave, false),
                        // De otra cuenta, de otro equipo, alterada o perdida.
                        Ok(None) | Err(_) => (String::new(), true),
                    }
                };
                Perfil {
                    servidor: guardado.servidor,
                    puerto: guardado.puerto,
                    usuario: guardado.usuario,
                    autenticacion: if guardado.autenticacion == "key" {
                        Autenticacion::Llave
                    } else {
                        Autenticacion::Clave
                    },
                    llave: guardado.llave,
                    clave: Zeroizing::new(clave),
                    ilegible,
                }
            })
            .collect()
    }

    /// Guarda el perfil, reemplazando el que tuviera el mismo nombre.
    /// Devuelve un aviso si la contraseña no se pudo guardar (el resto sí).
    pub fn guardar(&self, perfil: Perfil) -> Result<Option<&'static str>, String> {
        let nombre = perfil.nombre();
        let con_clave = perfil.autenticacion == Autenticacion::Clave && !perfil.clave.is_empty();
        let mut aviso = None;
        let mut secreto = String::new();
        if con_clave {
            // Nunca se escribe una contraseña en claro como respaldo.
            match self
                .almacen
                .disponible()
                .then(|| self.almacen.guardar(&nombre, &perfil.clave))
            {
                Some(Ok(guardado)) => secreto = guardado,
                Some(Err(_)) | None => aviso = Some(AVISO_SIN_ALMACEN),
            }
        }
        let nuevo = Guardado {
            servidor: perfil.servidor.clone(),
            puerto: perfil.puerto,
            usuario: perfil.usuario.clone(),
            autenticacion: match perfil.autenticacion {
                Autenticacion::Clave => "password",
                Autenticacion::Llave => "key",
            },
            llave: perfil.llave.clone(),
            secreto,
        };
        let mut perfiles: Vec<Guardado> = self
            .leer()
            .into_iter()
            .filter(|p| p.nombre() != nombre)
            .collect();
        let sin_secreto = nuevo.secreto.is_empty();
        perfiles.push(nuevo);
        perfiles.sort_by_key(Guardado::nombre);
        self.escribir(&perfiles)?;
        if sin_secreto {
            // Que no quede en el almacén una contraseña que ya no se usa.
            self.almacen.borrar(&nombre);
        }
        Ok(aviso)
    }

    /// Quita el perfil con ese nombre y olvida su contraseña. Devuelve si
    /// existía.
    pub fn eliminar(&self, nombre: &str) -> Result<bool, String> {
        let perfiles = self.leer();
        let restantes: Vec<Guardado> = perfiles
            .iter()
            .filter(|p| p.nombre() != nombre)
            .cloned()
            .collect();
        if restantes.len() == perfiles.len() {
            return Ok(false);
        }
        self.escribir(&restantes)?;
        self.almacen.borrar(nombre);
        Ok(true)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    /// Almacén en memoria: el secreto es «mem:» y el nombre del perfil.
    #[derive(Default)]
    struct Memoria {
        claves: Mutex<HashMap<String, String>>,
        borrados: Mutex<Vec<String>>,
        no_disponible: AtomicBool,
        falla_al_leer: Mutex<Vec<String>>,
    }

    struct DeMentira(Arc<Memoria>);

    impl Almacen for DeMentira {
        fn disponible(&self) -> bool {
            !self.0.no_disponible.load(Ordering::SeqCst)
        }
        fn guardar(&self, perfil: &str, clave: &str) -> Result<String, String> {
            self.0
                .claves
                .lock()
                .unwrap()
                .insert(perfil.to_owned(), clave.to_owned());
            Ok(format!("mem:{perfil}"))
        }
        fn leer(&self, perfil: &str, secreto: &str) -> Result<Option<String>, String> {
            if self
                .0
                .falla_al_leer
                .lock()
                .unwrap()
                .iter()
                .any(|p| p == perfil)
            {
                return Err("viene de otra cuenta".into());
            }
            assert_eq!(secreto, format!("mem:{perfil}"));
            Ok(self.0.claves.lock().unwrap().get(perfil).cloned())
        }
        fn borrar(&self, perfil: &str) {
            self.0.claves.lock().unwrap().remove(perfil);
            self.0.borrados.lock().unwrap().push(perfil.to_owned());
        }
    }

    fn nuevas() -> (Credenciales, Arc<Memoria>, tempfile::TempDir) {
        let carpeta = tempfile::tempdir().unwrap();
        let memoria = Arc::new(Memoria::default());
        let credenciales = Credenciales::nuevas(
            carpeta.path().join("credenciales.json"),
            Box::new(DeMentira(memoria.clone())),
        );
        (credenciales, memoria, carpeta)
    }

    fn perfil(usuario: &str, servidor: &str, puerto: u16, clave: &str) -> Perfil {
        Perfil {
            servidor: servidor.into(),
            puerto,
            usuario: usuario.into(),
            autenticacion: Autenticacion::Clave,
            llave: String::new(),
            clave: Zeroizing::new(clave.into()),
            ilegible: false,
        }
    }

    fn texto(carpeta: &tempfile::TempDir) -> String {
        std::fs::read_to_string(carpeta.path().join("credenciales.json")).unwrap()
    }

    #[test]
    fn guarda_y_vuelve_a_leer() {
        let (c, _m, carpeta) = nuevas();
        assert_eq!(c.cargar(), vec![]);
        assert_eq!(c.guardar(perfil("ana", "srv", 22, "s3creta-ñ")), Ok(None));
        let leidos = c.cargar();
        assert_eq!(leidos, vec![perfil("ana", "srv", 22, "s3creta-ñ")]);
        assert_eq!(leidos[0].nombre(), "ana@srv");
        assert!(
            !texto(&carpeta).contains("s3creta"),
            "la contraseña quedó en claro en el disco"
        );
    }

    #[test]
    fn el_archivo_tiene_el_formato_del_original() {
        let (c, _m, carpeta) = nuevas();
        c.guardar(perfil("ana", "señor.example", 2222, "x"))
            .unwrap();
        let mut con_llave = perfil("luis", "srv", 22, "");
        con_llave.autenticacion = Autenticacion::Llave;
        con_llave.llave = "/home/luis/.ssh/id".into();
        c.guardar(con_llave).unwrap();
        assert_eq!(
            texto(&carpeta),
            r#"{
  "version": 1,
  "perfiles": [
    {
      "servidor": "señor.example",
      "puerto": 2222,
      "usuario": "ana",
      "autenticacion": "password",
      "llave": "",
      "secreto": "mem:ana@señor.example:2222"
    },
    {
      "servidor": "srv",
      "puerto": 22,
      "usuario": "luis",
      "autenticacion": "key",
      "llave": "/home/luis/.ssh/id",
      "secreto": ""
    }
  ]
}"#
        );
    }

    #[test]
    fn lee_un_archivo_del_original() {
        let (c, _m, carpeta) = nuevas();
        std::fs::write(
            carpeta.path().join("credenciales.json"),
            r#"{"version": 1, "perfiles": [
                {"servidor": "zeta", "puerto": "2222", "usuario": "root", "autenticacion": "key",
                 "llave": "C:\\llaves\\id", "secreto": ""},
                {"servidor": "alfa", "usuario": "ana", "autenticacion": "password", "llave": "", "secreto": ""}
            ]}"#,
        )
        .unwrap();
        let leidos = c.cargar();
        let nombres: Vec<String> = leidos.iter().map(Perfil::nombre).collect();
        assert_eq!(nombres, ["ana@alfa", "root@zeta:2222"]);
        assert_eq!(leidos[0].puerto, 22);
        assert_eq!(leidos[1].puerto, 2222);
        assert_eq!(leidos[1].autenticacion, Autenticacion::Llave);
        assert_eq!(leidos[1].llave, "C:\\llaves\\id");
    }

    #[test]
    fn guardar_el_mismo_nombre_reemplaza() {
        let (c, _m, _carpeta) = nuevas();
        c.guardar(perfil("zoe", "srv", 22, "1")).unwrap();
        c.guardar(perfil("ana", "srv", 22, "vieja")).unwrap();
        c.guardar(perfil("ana", "srv", 22, "nueva")).unwrap();
        let leidos = c.cargar();
        assert_eq!(
            leidos,
            vec![
                perfil("ana", "srv", 22, "nueva"),
                perfil("zoe", "srv", 22, "1")
            ]
        );
    }

    #[test]
    fn eliminar_borra_tambien_el_secreto() {
        let (c, m, _carpeta) = nuevas();
        c.guardar(perfil("ana", "srv", 22, "x")).unwrap();
        c.guardar(perfil("zoe", "srv", 22, "y")).unwrap();
        assert_eq!(c.eliminar("nadie@srv"), Ok(false));
        assert_eq!(c.eliminar("ana@srv"), Ok(true));
        assert!(m.borrados.lock().unwrap().contains(&"ana@srv".to_owned()));
        assert_eq!(c.cargar(), vec![perfil("zoe", "srv", 22, "y")]);
    }

    #[test]
    fn sin_almacen_se_guarda_sin_clave() {
        let (c, m, carpeta) = nuevas();
        m.no_disponible.store(true, Ordering::SeqCst);
        assert_eq!(
            c.guardar(perfil("ana", "srv", 22, "s3creta")),
            Ok(Some(AVISO_SIN_ALMACEN))
        );
        assert!(texto(&carpeta).contains(r#""secreto": """#));
        assert!(!texto(&carpeta).contains("s3creta"));
        assert_eq!(c.cargar(), vec![perfil("ana", "srv", 22, "")]);

        let mut con_llave = perfil("luis", "srv", 22, "");
        con_llave.autenticacion = Autenticacion::Llave;
        con_llave.llave = "/id".into();
        assert_eq!(c.guardar(con_llave), Ok(None));
    }

    #[test]
    fn archivo_danado_o_ajeno_no_rompe() {
        let (c, m, carpeta) = nuevas();
        let ruta = carpeta.path().join("credenciales.json");
        std::fs::write(&ruta, b"\xff\xfe esto no es json").unwrap();
        assert_eq!(c.cargar(), vec![]);
        std::fs::write(&ruta, "[1, 2, 3]").unwrap();
        assert_eq!(c.cargar(), vec![]);
        std::fs::write(&ruta, r#"{"version": 9, "perfiles": "no es una lista"}"#).unwrap();
        assert_eq!(c.cargar(), vec![]);
        std::fs::write(
            &ruta,
            r#"{"version": 1, "perfiles": [7, {"servidor": "srv", "usuario": "ana", "puerto": 99999,
                "autenticacion": "otra", "llave": null, "secreto": null}, null, "x"]}"#,
        )
        .unwrap();
        assert_eq!(c.cargar(), vec![perfil("ana", "srv", 22, "")]);

        // Un archivo dañado no impide guardar de nuevo.
        std::fs::write(&ruta, "basura").unwrap();
        c.guardar(perfil("ana", "srv", 22, "x")).unwrap();
        c.guardar(perfil("zoe", "srv", 22, "y")).unwrap();
        m.falla_al_leer.lock().unwrap().push("ana@srv".into());
        let leidos = c.cargar();
        assert!(leidos[0].ilegible);
        assert_eq!(leidos[0].clave.as_str(), "");
        assert_eq!(leidos[1], perfil("zoe", "srv", 22, "y"));
    }

    #[test]
    fn guardar_otro_perfil_no_toca_un_secreto_ilegible() {
        let (c, m, carpeta) = nuevas();
        c.guardar(perfil("ana", "srv", 22, "x")).unwrap();
        m.falla_al_leer.lock().unwrap().push("ana@srv".into());
        c.guardar(perfil("zoe", "srv", 22, "y")).unwrap();
        assert!(
            texto(&carpeta).contains("mem:ana@srv"),
            "se perdió el secreto de otro perfil"
        );
    }

    #[test]
    fn si_falla_a_mitad_el_archivo_anterior_queda() {
        let (c, _m, carpeta) = nuevas();
        c.guardar(perfil("ana", "srv", 22, "x")).unwrap();
        let antes = texto(&carpeta);
        // Algo ocupa el lugar del archivo temporal: no se puede escribir.
        std::fs::create_dir(carpeta.path().join("credenciales.json.tmp")).unwrap();
        assert!(c.guardar(perfil("zoe", "srv", 22, "y")).is_err());
        assert!(c.eliminar("ana@srv").is_err());
        assert_eq!(texto(&carpeta), antes);
    }
}
