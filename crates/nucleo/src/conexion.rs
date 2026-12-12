//! Los datos para conectarse a un servidor, su validación y los textos
//! con los que se cuenta un fallo.

pub const PUERTO_POR_DEFECTO: u16 = 22;

pub const LLAVE_PROTEGIDA: &str = "La llave está protegida: escriba su frase de paso";
pub const LLAVE_FRASE_INCORRECTA: &str = "No se pudo abrir la llave: la frase de paso no es correcta o el archivo no es una llave privada";
pub const LLAVE_NO_RECONOCIDA: &str = "El archivo no es una llave privada SSH reconocible";

pub const ELEVACION_FALLIDA: &str = "No se pudieron obtener privilegios de root. Verifique la contraseña y \
                                     que el usuario esté autorizado en sudoers.";

/// Con qué se demuestra la identidad ante el servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Autenticacion {
    Clave,
    Llave,
}

/// Lo que se escribe en la pantalla de conexión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatosConexion {
    pub servidor: String,
    /// Tal como se escribió: puede estar fuera de rango.
    pub puerto: u32,
    pub usuario: String,
    pub autenticacion: Autenticacion,
    pub clave: String,
    /// Ruta del archivo de la llave privada en este equipo.
    pub ruta_llave: String,
    pub frase: String,
}

/// El campo de la pantalla al que se refiere un error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CampoConexion {
    Servidor,
    Puerto,
    Usuario,
    Clave,
    Llave,
    /// La frase de paso de la llave.
    Frase,
}

/// El primer error que impide conectar, con el campo que hay que corregir.
/// `hay_clave_guardada` permite dejar la contraseña vacía.
pub fn validar(
    datos: &DatosConexion,
    hay_clave_guardada: bool,
) -> Result<(), (CampoConexion, &'static str)> {
    const OBLIGATORIOS: &str = "Servidor y usuario son obligatorios";
    if datos.servidor.trim().is_empty() {
        return Err((CampoConexion::Servidor, OBLIGATORIOS));
    }
    if datos.usuario.trim().is_empty() {
        return Err((CampoConexion::Usuario, OBLIGATORIOS));
    }
    if !(1..=65535).contains(&datos.puerto) {
        return Err((
            CampoConexion::Puerto,
            "El puerto debe estar entre 1 y 65535",
        ));
    }
    match datos.autenticacion {
        Autenticacion::Clave if datos.clave.is_empty() && !hay_clave_guardada => {
            Err((CampoConexion::Clave, "Contraseña requerida"))
        }
        Autenticacion::Llave if datos.ruta_llave.trim().is_empty() => Err((
            CampoConexion::Llave,
            "Seleccione el archivo de la llave SSH",
        )),
        _ => Ok(()),
    }
}

/// La etiqueta de una conexión, que también identifica al perfil guardado:
/// `usuario@servidor`, con `:puerto` si no es el 22.
pub fn nombre_perfil(usuario: &str, servidor: &str, puerto: u16) -> String {
    if puerto == PUERTO_POR_DEFECTO {
        format!("{usuario}@{servidor}")
    } else {
        format!("{usuario}@{servidor}:{puerto}")
    }
}

/// Por qué no se pudo abrir la conexión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FalloConexion {
    /// El servidor no aceptó la contraseña o la llave.
    Autenticacion,
    /// El nombre del servidor no existe.
    ServidorDesconocido,
    /// Nadie escucha en ese puerto.
    Rechazada,
    /// No contestó a tiempo.
    SinRespuesta,
    /// No hay camino hasta el servidor.
    SinRuta,
    Otro(String),
}

/// El fallo dicho para el usuario.
pub fn mensaje_fallo(
    fallo: &FalloConexion,
    servidor: &str,
    puerto: u16,
    con_llave: bool,
) -> String {
    match fallo {
        FalloConexion::Autenticacion if con_llave => {
            "El servidor no aceptó la llave para ese usuario".to_string()
        }
        FalloConexion::Autenticacion => "Usuario o contraseña incorrectos".to_string(),
        FalloConexion::ServidorDesconocido => format!("No se encontró el servidor '{servidor}'"),
        FalloConexion::Rechazada => {
            format!("El servidor rechazó la conexión en el puerto {puerto}")
        }
        FalloConexion::SinRespuesta => "El servidor no respondió a tiempo".to_string(),
        FalloConexion::SinRuta => format!("No se pudo conectar a {servidor} en el puerto {puerto}"),
        FalloConexion::Otro(motivo) => format!("No se pudo conectar: {motivo}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn datos() -> DatosConexion {
        DatosConexion {
            servidor: "srv".into(),
            puerto: 22,
            usuario: "ana".into(),
            autenticacion: Autenticacion::Clave,
            clave: "x".into(),
            ruta_llave: String::new(),
            frase: String::new(),
        }
    }

    #[test]
    fn valida_en_el_orden_del_formulario() {
        assert_eq!(validar(&datos(), false), Ok(()));
        let sin = |cambio: fn(&mut DatosConexion)| {
            let mut d = datos();
            cambio(&mut d);
            validar(&d, false)
        };
        assert_eq!(
            sin(|d| d.servidor = "  ".into()),
            Err((
                CampoConexion::Servidor,
                "Servidor y usuario son obligatorios"
            ))
        );
        assert_eq!(
            sin(|d| d.usuario.clear()),
            Err((
                CampoConexion::Usuario,
                "Servidor y usuario son obligatorios"
            ))
        );
        assert_eq!(
            sin(|d| d.puerto = 0),
            Err((
                CampoConexion::Puerto,
                "El puerto debe estar entre 1 y 65535"
            ))
        );
        assert_eq!(
            sin(|d| d.puerto = 65536),
            Err((
                CampoConexion::Puerto,
                "El puerto debe estar entre 1 y 65535"
            ))
        );
        assert_eq!(
            sin(|d| d.clave.clear()),
            Err((CampoConexion::Clave, "Contraseña requerida"))
        );
        assert_eq!(
            sin(|d| {
                d.autenticacion = Autenticacion::Llave;
                d.ruta_llave = " ".into()
            }),
            Err((
                CampoConexion::Llave,
                "Seleccione el archivo de la llave SSH"
            ))
        );
    }

    #[test]
    fn con_clave_guardada_se_puede_dejar_vacia() {
        let mut d = datos();
        d.clave.clear();
        assert_eq!(validar(&d, true), Ok(()));
    }

    #[test]
    fn el_nombre_del_perfil_omite_el_puerto_22() {
        assert_eq!(nombre_perfil("ana", "srv", 22), "ana@srv");
        assert_eq!(nombre_perfil("ana", "srv", 2222), "ana@srv:2222");
    }

    #[test]
    fn los_fallos_se_dicen_como_en_el_original() {
        let m = |f, llave| mensaje_fallo(&f, "srv", 2222, llave);
        assert_eq!(
            m(FalloConexion::Autenticacion, false),
            "Usuario o contraseña incorrectos"
        );
        assert_eq!(
            m(FalloConexion::Autenticacion, true),
            "El servidor no aceptó la llave para ese usuario"
        );
        assert_eq!(
            m(FalloConexion::ServidorDesconocido, false),
            "No se encontró el servidor 'srv'"
        );
        assert_eq!(
            m(FalloConexion::Rechazada, false),
            "El servidor rechazó la conexión en el puerto 2222"
        );
        assert_eq!(
            m(FalloConexion::SinRespuesta, false),
            "El servidor no respondió a tiempo"
        );
        assert_eq!(
            m(FalloConexion::SinRuta, false),
            "No se pudo conectar a srv en el puerto 2222"
        );
        assert_eq!(
            m(FalloConexion::Otro("eof".into()), false),
            "No se pudo conectar: eof"
        );
    }
}
