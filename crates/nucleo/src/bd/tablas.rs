//! Tablas y columnas de una base de datos: validación y presentación.
//!
//! Las validaciones devuelven el mensaje y el campo culpable; la interfaz
//! sabe qué control es cada uno y le pone el foco.

use super::bases::con_aviso;
use super::motor::{Columna, Motor, Pred, Tabla, validar_fragmento, validar_nombre};

/// El campo del formulario de una columna (o de una tabla) que no vale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Campo {
    Nombre,
    Tipo,
    Valor,
    Modo,
}

/// Lo que se escribió en el formulario de una columna.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formulario {
    pub nombre: String,
    pub tipo: String,
    pub nulo: bool,
    pub clave: bool,
    pub auto: bool,
    pub modo: Pred,
    pub valor: String,
}

impl Formulario {
    /// El formulario con lo que la columna tiene ahora.
    pub fn de(columna: &Columna) -> Self {
        Self {
            nombre: columna.nombre.clone(),
            tipo: columna.tipo.clone(),
            nulo: columna.nulo,
            clave: columna.clave,
            auto: columna.auto,
            modo: columna.pred_modo,
            valor: columna.pred_valor.clone(),
        }
    }
}

/// Cómo se ve una columna en las listas de estructura.
pub fn fila_columna(columna: &Columna) -> [String; 6] {
    let extra = columna.extra.clone().unwrap_or_else(|| if columna.auto { "autoincremental" } else { "" }.to_owned());
    [
        columna.nombre.clone(),
        columna.tipo.clone(),
        if columna.nulo { "Sí" } else { "No" }.to_owned(),
        if columna.clave { "Primaria" } else { "" }.to_owned(),
        Motor::texto_predeterminado(columna),
        extra,
    ]
}

pub fn nombres_columnas(columnas: &[Columna]) -> Vec<String> {
    columnas.iter().map(|c| c.nombre.clone()).collect()
}

pub fn nombres_tablas(tablas: &[Tabla]) -> Vec<String> {
    tablas.iter().map(|t| t.nombre.clone()).collect()
}

pub fn resumen_tablas(tablas: &[Tabla], aviso: &str) -> String {
    let texto = match tablas.len() {
        0 => "La base de datos no tiene tablas.".to_owned(),
        1 => "1 tabla.".to_owned(),
        cantidad => format!("{cantidad} tablas."),
    };
    con_aviso(aviso, &texto)
}

pub fn resumen_columnas(columnas: &[Columna], aviso: &str) -> String {
    let texto = if columnas.len() == 1 { "1 columna.".to_owned() } else { format!("{} columnas.", columnas.len()) };
    con_aviso(aviso, &texto)
}

/// (error, campo) si la tabla no se puede crear.
pub fn validar_tabla_nueva(motor: &Motor, nombre: &str, existentes: &[String], columnas: &[Columna]) -> Option<(String, Option<Campo>)> {
    let error = validar_nombre(nombre, "La tabla", motor.max_nombre())
        .or_else(|| existentes.iter().any(|e| e == nombre).then(|| format!("Ya existe una tabla llamada «{nombre}».")));
    if let Some(error) = error {
        return Some((error, Some(Campo::Nombre)));
    }
    if columnas.is_empty() {
        return Some(("La tabla necesita al menos una columna.".to_owned(), None));
    }
    None
}

pub fn sql_crear_tabla(motor: &Motor, bd: &str, nombre: &str, columnas: &[Columna]) -> String {
    motor.sql_crear_tabla(&motor.tabla_nueva(bd, nombre), columnas)
}

/// (cambia, error): si hay algo que hacer y, si no vale, por qué.
pub fn validar_renombre(motor: &Motor, actual: &str, nuevo: &str) -> (bool, Option<String>) {
    if nuevo == actual {
        return (false, None);
    }
    (true, validar_nombre(nuevo, "La tabla", motor.max_nombre()))
}

pub fn tabla_renombrada(tabla: &Tabla, nuevo: &str) -> Tabla {
    Tabla { nombre: nuevo.to_owned(), ..tabla.clone() }
}

/// Si el modo del predeterminado necesita un valor escrito.
pub fn usa_valor(modo: Pred) -> bool {
    matches!(modo, Pred::Valor | Pred::Expresion)
}

/// La columna tal como quedó, conservando lo que el formulario no toca.
pub fn armar_columna(original: &Columna, formulario: &Formulario) -> Columna {
    Columna {
        nombre: formulario.nombre.trim().to_owned(),
        tipo: formulario.tipo.trim().to_owned(),
        nulo: formulario.nulo,
        clave: formulario.clave,
        auto: formulario.auto,
        pred_modo: formulario.modo,
        pred_valor: if usa_valor(formulario.modo) { formulario.valor.clone() } else { String::new() },
        ..original.clone()
    }
}

/// (error, campo) si la columna no vale. `existentes` son los nombres de
/// las otras columnas de la tabla.
pub fn validar_columna(motor: &Motor, columna: &Columna, original: &Columna, existentes: &[String], modificar: bool) -> Option<(String, Campo)> {
    let nombre = &columna.nombre;
    // Un nombre que ya existía se respeta tal cual.
    if !(modificar && *nombre == original.nombre)
        && let Some(error) = validar_nombre(nombre, "La columna", motor.max_nombre())
    {
        return Some((error, Campo::Nombre));
    }
    if existentes.iter().any(|e| e == nombre) {
        return Some((format!("Ya hay una columna llamada «{nombre}»."), Campo::Nombre));
    }
    if (columna.tipo != original.tipo || columna.tipo.is_empty())
        && let Some(error) = validar_fragmento(&columna.tipo, "El tipo")
    {
        return Some((error, Campo::Tipo));
    }
    if columna.pred_modo == Pred::Expresion
        && let Some(error) = validar_fragmento(&columna.pred_valor, "La expresión")
    {
        return Some((error, Campo::Valor));
    }
    if columna.pred_modo == Pred::Nulo && !columna.nulo {
        return Some(("Una columna que no admite NULL no puede tener NULL como valor predeterminado.".to_owned(), Campo::Modo));
    }
    None
}

/// Lo que se le dice al usuario antes de modificar una columna.
pub fn encabezado_modificar(original: &Columna, nueva: &Columna) -> &'static str {
    if nueva.tipo != original.tipo {
        "Se cambiará el tipo de la columna. Si los datos actuales no caben en el tipo nuevo, el servidor rechazará el cambio o \
         los recortará. SQL:"
    } else {
        "Se modificará la columna con este SQL:"
    }
}

pub fn encabezado_eliminar_columna(columna: &Columna) -> String {
    format!("Se eliminará la columna «{}» con todos sus datos. Esta acción no se puede deshacer. SQL:", columna.nombre)
}

// --- Cambios de estructura ----------------------------------------------------

/// Un cambio pedido sobre la estructura de una tabla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cambio {
    Agregar(Formulario),
    /// `original`: el nombre de la columna que se modifica.
    Modificar { original: String, nueva: Formulario },
    Eliminar(String),
    Renombrar(String),
}

/// Lo que se va a hacer: se muestra, se confirma y se ejecuta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub titulo: &'static str,
    pub encabezado: String,
    pub sql: String,
    /// Lo que se anuncia cuando sale bien.
    pub aviso: &'static str,
    /// La columna que queda elegida después.
    pub seleccionar: Option<String>,
    /// La tabla con su nombre nuevo, si se la renombra.
    pub renombrada: Option<Tabla>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Paso {
    /// No hay nada que hacer; el texto es lo que se anuncia (puede ser vacío).
    SinCambios(&'static str),
    Plan(Plan),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorPlan {
    Validacion(String, Option<Campo>),
    /// Lo que se quería cambiar ya no está en el servidor.
    NoExiste(String),
}

/// El plan de un cambio, armado con lo que el servidor tiene ahora:
/// `columnas` es lo recién leído, no lo que muestra la interfaz.
pub fn plan_estructura(motor: &Motor, tabla: &Tabla, columnas: &[Columna], cambio: &Cambio) -> Result<Paso, ErrorPlan> {
    let nombres = nombres_columnas(columnas);
    let existente = |nombre: &str| {
        columnas.iter().find(|c| c.nombre == nombre).ok_or_else(|| ErrorPlan::NoExiste(format!("La columna «{nombre}» ya no existe.")))
    };
    let validar = |columna: &Columna, original: &Columna, otras: &[String], modificar: bool| match validar_columna(motor, columna, original, otras, modificar) {
        Some((error, campo)) => Err(ErrorPlan::Validacion(error, Some(campo))),
        None => Ok(()),
    };
    let plan = match cambio {
        Cambio::Agregar(formulario) => {
            let vacia = Columna::vacia();
            let columna = armar_columna(&vacia, formulario);
            validar(&columna, &vacia, &nombres, false)?;
            Plan {
                titulo: "Agregar columna",
                encabezado: "Se agregará la columna con este SQL:".to_owned(),
                sql: motor.sql_agregar_columna(tabla, &columna),
                aviso: "Columna agregada.",
                seleccionar: Some(columna.nombre),
                renombrada: None,
            }
        }
        Cambio::Eliminar(nombre) => {
            let original = existente(nombre)?;
            Plan {
                titulo: "Eliminar columna",
                encabezado: encabezado_eliminar_columna(original),
                sql: motor.sql_eliminar_columna(tabla, original),
                aviso: "Columna eliminada.",
                seleccionar: None,
                renombrada: None,
            }
        }
        Cambio::Modificar { original, nueva } => {
            let original = existente(original)?;
            let nueva = armar_columna(original, nueva);
            let otras: Vec<String> = nombres.iter().filter(|n| **n != original.nombre).cloned().collect();
            validar(&nueva, original, &otras, true)?;
            let Some(sql) = motor.sql_modificar_columna(tabla, original, &nueva) else {
                return Ok(Paso::SinCambios("No se cambió nada en la columna."));
            };
            Plan {
                titulo: "Modificar columna",
                encabezado: encabezado_modificar(original, &nueva).to_owned(),
                sql,
                aviso: "Columna modificada.",
                seleccionar: Some(nueva.nombre),
                renombrada: None,
            }
        }
        Cambio::Renombrar(nuevo) => {
            let nuevo = nuevo.trim();
            let (cambia, error) = validar_renombre(motor, &tabla.nombre, nuevo);
            if !cambia {
                return Ok(Paso::SinCambios(""));
            }
            if let Some(error) = error {
                return Err(ErrorPlan::Validacion(error, Some(Campo::Nombre)));
            }
            Plan {
                titulo: "Renombrar tabla",
                encabezado: "Se renombrará la tabla con este SQL:".to_owned(),
                sql: motor.sql_renombrar_tabla(tabla, nuevo),
                aviso: "Tabla renombrada.",
                seleccionar: None,
                renombrada: Some(tabla_renombrada(tabla, nuevo)),
            }
        }
    };
    Ok(Paso::Plan(plan))
}

/// Lo que impide crear la tabla, mirando también cada columna.
pub fn validar_creacion(motor: &Motor, nombre: &str, existentes: &[String], columnas: &[Columna]) -> Option<(String, Option<Campo>)> {
    if let Some(error) = validar_tabla_nueva(motor, nombre, existentes, columnas) {
        return Some(error);
    }
    let vacia = Columna::vacia();
    columnas.iter().enumerate().find_map(|(indice, columna)| {
        let otras: Vec<String> = columnas.iter().enumerate().filter(|(i, _)| *i != indice).map(|(_, c)| c.nombre.clone()).collect();
        validar_columna(motor, columna, &vacia, &otras, false).map(|(error, campo)| (error, Some(campo)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bd::motor::tests::{col, mysql, pg};

    fn formulario(nombre: &str, tipo: &str) -> Formulario {
        Formulario { nombre: nombre.into(), tipo: tipo.into(), nulo: true, clave: false, auto: false, modo: Pred::Ninguno, valor: String::new() }
    }

    fn tabla() -> Tabla {
        Tabla { esquema: "t".into(), nombre: "p".into(), filas: 3 }
    }

    #[test]
    fn como_se_ve_una_columna() {
        let nueva = Columna { auto: true, clave: true, nulo: false, ..col("id", "INT") };
        assert_eq!(fila_columna(&nueva), ["id", "INT", "No", "Primaria", "", "autoincremental"]);
        let leida = Columna { extra: Some("auto_increment".into()), pred_modo: Pred::Valor, pred_valor: "x".into(), ..col("a", "TEXT") };
        assert_eq!(fila_columna(&leida), ["a", "TEXT", "Sí", "", "'x'", "auto_increment"]);
        assert_eq!(fila_columna(&col("a", "TEXT"))[5], "");
    }

    #[test]
    fn resumenes() {
        assert_eq!(resumen_tablas(&[], ""), "La base de datos no tiene tablas.");
        assert_eq!(resumen_tablas(&[tabla()], ""), "1 tabla.");
        assert_eq!(resumen_tablas(&[tabla(), tabla()], "La tabla «x» se eliminó."), "La tabla «x» se eliminó. 2 tablas.");
        assert_eq!(resumen_columnas(&[col("a", "INT")], ""), "1 columna.");
        assert_eq!(resumen_columnas(&[], "Listo."), "Listo. 0 columnas.");
    }

    #[test]
    fn tabla_nueva() {
        let m = mysql();
        let existentes = ["p".to_string()];
        let columnas = [col("a", "INT")];
        assert_eq!(validar_tabla_nueva(&m, "", &existentes, &columnas).unwrap(), ("La tabla necesita un nombre.".to_string(), Some(Campo::Nombre)));
        assert_eq!(validar_tabla_nueva(&m, "p", &existentes, &columnas).unwrap().0, "Ya existe una tabla llamada «p».");
        assert_eq!(validar_tabla_nueva(&m, "q", &existentes, &[]).unwrap(), ("La tabla necesita al menos una columna.".to_string(), None));
        assert_eq!(validar_tabla_nueva(&m, "q", &existentes, &columnas), None);
        assert_eq!(sql_crear_tabla(&m, "t", "q", &columnas), "CREATE TABLE `t`.`q` (\n    `a` INT NULL\n);");
        // Cada columna se vuelve a validar: dos con el mismo nombre no pasan.
        let repetidas = [col("a", "INT"), col("a", "INT")];
        assert_eq!(validar_creacion(&m, "q", &existentes, &repetidas).unwrap(), ("Ya hay una columna llamada «a».".to_string(), Some(Campo::Nombre)));
        assert_eq!(validar_creacion(&m, "q", &existentes, &columnas), None);
    }

    #[test]
    fn columnas() {
        let m = mysql();
        let vacia = Columna::vacia();
        let validar = |c: &Columna| validar_columna(&m, c, &vacia, &["otra".to_string()], false);
        assert_eq!(validar(&col("", "INT")).unwrap(), ("La columna necesita un nombre.".to_string(), Campo::Nombre));
        assert_eq!(validar(&col("otra", "INT")).unwrap(), ("Ya hay una columna llamada «otra».".to_string(), Campo::Nombre));
        assert_eq!(validar(&col("a", "")).unwrap(), ("El tipo no puede quedar vacío.".to_string(), Campo::Tipo));
        assert_eq!(validar(&col("a", "INT; DROP")).unwrap().1, Campo::Tipo);
        let expresion = Columna { pred_modo: Pred::Expresion, ..col("a", "INT") };
        assert_eq!(validar(&expresion).unwrap(), ("La expresión no puede quedar vacío.".to_string(), Campo::Valor));
        let nulo = Columna { pred_modo: Pred::Nulo, nulo: false, ..col("a", "INT") };
        assert_eq!(
            validar(&nulo).unwrap(),
            ("Una columna que no admite NULL no puede tener NULL como valor predeterminado.".to_string(), Campo::Modo)
        );
        assert_eq!(validar(&col("a", "INT")), None);

        // Al modificar, el nombre y el tipo que ya estaban se respetan.
        let rara = col("año nuevo", "enum('a;b')");
        assert_eq!(validar_columna(&m, &rara, &rara, &[], true), None);
        assert_eq!(validar_columna(&m, &rara, &rara, &[], false).unwrap().1, Campo::Nombre);

        let armada = armar_columna(
            &Columna { en_actualizar: Some("x".into()), extra: Some("e".into()), ..col("v", "INT") },
            &Formulario { valor: "sobra".into(), ..formulario(" a ", " TEXT ") },
        );
        assert_eq!(armada, Columna { en_actualizar: Some("x".into()), extra: Some("e".into()), ..col("a", "TEXT") });
        assert!(usa_valor(Pred::Valor) && usa_valor(Pred::Expresion) && !usa_valor(Pred::Nulo) && !usa_valor(Pred::Ninguno));
        assert_eq!(Formulario::de(&col("a", "INT")), formulario("a", "INT"));
    }

    #[test]
    fn planes_de_estructura() {
        let m = mysql();
        let columnas = [col("a", "INT"), col("b", "TEXT")];
        let plan = |cambio: Cambio| plan_estructura(&m, &tabla(), &columnas, &cambio);

        let Ok(Paso::Plan(agregar)) = plan(Cambio::Agregar(formulario("c", "INT"))) else { panic!() };
        assert_eq!(
            agregar,
            Plan {
                titulo: "Agregar columna",
                encabezado: "Se agregará la columna con este SQL:".into(),
                sql: "ALTER TABLE `t`.`p` ADD COLUMN `c` INT NULL;".into(),
                aviso: "Columna agregada.",
                seleccionar: Some("c".into()),
                renombrada: None,
            }
        );
        assert_eq!(
            plan(Cambio::Agregar(formulario("a", "INT"))).unwrap_err(),
            ErrorPlan::Validacion("Ya hay una columna llamada «a».".into(), Some(Campo::Nombre))
        );

        let Ok(Paso::Plan(eliminar)) = plan(Cambio::Eliminar("b".into())) else { panic!() };
        assert_eq!(eliminar.titulo, "Eliminar columna");
        assert_eq!(eliminar.encabezado, "Se eliminará la columna «b» con todos sus datos. Esta acción no se puede deshacer. SQL:");
        assert_eq!(eliminar.sql, "ALTER TABLE `t`.`p` DROP COLUMN `b`;");
        assert_eq!(eliminar.aviso, "Columna eliminada.");
        assert_eq!(plan(Cambio::Eliminar("z".into())).unwrap_err(), ErrorPlan::NoExiste("La columna «z» ya no existe.".into()));

        let igual = Cambio::Modificar { original: "a".into(), nueva: formulario("a", "INT") };
        assert_eq!(plan(igual).unwrap(), Paso::SinCambios("No se cambió nada en la columna."));
        let Ok(Paso::Plan(modificar)) = plan(Cambio::Modificar { original: "a".into(), nueva: formulario("a2", "BIGINT") }) else { panic!() };
        assert_eq!(modificar.titulo, "Modificar columna");
        assert!(modificar.encabezado.starts_with("Se cambiará el tipo de la columna. Si los datos actuales no caben"));
        assert_eq!(modificar.sql, "ALTER TABLE `t`.`p` CHANGE COLUMN `a` `a2` BIGINT NULL;");
        assert_eq!((modificar.aviso, modificar.seleccionar.as_deref()), ("Columna modificada.", Some("a2")));
        let Ok(Paso::Plan(solo_nombre)) = plan(Cambio::Modificar { original: "a".into(), nueva: formulario("a2", "INT") }) else { panic!() };
        assert_eq!(solo_nombre.encabezado, "Se modificará la columna con este SQL:");
        // No puede tomar el nombre de otra columna, pero sí conservar el suyo.
        assert_eq!(
            plan(Cambio::Modificar { original: "a".into(), nueva: formulario("b", "INT") }).unwrap_err(),
            ErrorPlan::Validacion("Ya hay una columna llamada «b».".into(), Some(Campo::Nombre))
        );
        assert_eq!(
            plan(Cambio::Modificar { original: "z".into(), nueva: formulario("b", "INT") }).unwrap_err(),
            ErrorPlan::NoExiste("La columna «z» ya no existe.".into())
        );

        assert_eq!(plan(Cambio::Renombrar(" p ".into())).unwrap(), Paso::SinCambios(""));
        assert_eq!(
            plan(Cambio::Renombrar("1x".into())).unwrap_err(),
            ErrorPlan::Validacion(validar_nombre("1x", "La tabla", 64).unwrap(), Some(Campo::Nombre))
        );
        let Ok(Paso::Plan(renombrar)) = plan(Cambio::Renombrar("q".into())) else { panic!() };
        assert_eq!(renombrar.titulo, "Renombrar tabla");
        assert_eq!(renombrar.encabezado, "Se renombrará la tabla con este SQL:");
        assert_eq!(renombrar.sql, "RENAME TABLE `t`.`p` TO `t`.`q`;");
        assert_eq!(renombrar.aviso, "Tabla renombrada.");
        assert_eq!(renombrar.renombrada, Some(Tabla { esquema: "t".into(), nombre: "q".into(), filas: 3 }));
        assert_eq!(pg().max_nombre(), 63);
    }
}
