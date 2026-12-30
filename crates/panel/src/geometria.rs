//! El tamaño y la posición de la ventana, que se recuerdan entre usos.

use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Cuánto de la barra de título tiene que caer dentro de una pantalla para
/// poder agarrarla con el ratón.
const AGARRE_ANCHO: i32 = 120;
const AGARRE_ALTO: i32 = 24;

/// Un rectángulo de la pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub ancho: i32,
    pub alto: i32,
}

/// Cómo estaba la ventana. Con la ventana maximizada, `area` es la que
/// vuelve a tener al restaurarla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometria {
    pub area: Area,
    pub maximizada: bool,
}

/// El archivo del programa, en la carpeta de datos.
pub fn ruta() -> PathBuf {
    remoto::datos::carpeta().join("ventana.json")
}

/// Lo guardado, si el archivo existe y se entiende.
pub fn leer(ruta: &Path) -> Option<Geometria> {
    let valor: Value = serde_json::from_slice(&std::fs::read(ruta).ok()?).ok()?;
    let numero = |clave: &str| i32::try_from(valor[clave].as_i64()?).ok();
    let area = Area { x: numero("x")?, y: numero("y")?, ancho: numero("ancho")?, alto: numero("alto")? };
    Some(Geometria { area, maximizada: valor["maximizada"].as_bool().unwrap_or(false) })
}

pub fn guardar(ruta: &Path, geometria: &Geometria) -> io::Result<()> {
    let Area { x, y, ancho, alto } = geometria.area;
    let valor = json!({ "x": x, "y": y, "ancho": ancho, "alto": alto, "maximizada": geometria.maximizada });
    if let Some(carpeta) = ruta.parent() {
        std::fs::create_dir_all(carpeta)?;
    }
    // Se escribe aparte y se renombra: un corte no deja medio archivo.
    let temporal = ruta.with_extension("json.tmp");
    std::fs::write(&temporal, valor.to_string())?;
    std::fs::rename(&temporal, ruta)
}

/// Dónde abrir la ventana: lo guardado, sin pasarse de la pantalla en la
/// que está ni bajar del mínimo. `None` si ninguna pantalla la muestra
/// (por ejemplo, se desconectó el segundo monitor).
pub fn ajustar(area: Area, pantallas: &[Area], minimo: (i32, i32)) -> Option<Area> {
    // En i64: un archivo tocado a mano no puede desbordar la cuenta.
    let comun = |desde: i32, largo: i32, desde_p: i32, largo_p: i32| {
        let fin = (i64::from(desde) + i64::from(largo)).min(i64::from(desde_p) + i64::from(largo_p));
        fin - i64::from(desde.max(desde_p))
    };
    let pantalla = pantallas
        .iter()
        .filter(|p| {
            comun(area.x, area.ancho, p.x, p.ancho) >= i64::from(AGARRE_ANCHO)
                && comun(area.y, AGARRE_ALTO, p.y, p.alto) >= i64::from(AGARRE_ALTO)
        })
        .max_by_key(|p| comun(area.x, area.ancho, p.x, p.ancho))?;
    Some(Area {
        ancho: area.ancho.min(pantalla.ancho).max(minimo.0),
        alto: area.alto.min(pantalla.alto).max(minimo.1),
        ..area
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANTALLA: Area = Area { x: 0, y: 0, ancho: 1920, alto: 1040 };
    const MINIMO: (i32, i32) = (720, 480);

    fn area(x: i32, y: i32, ancho: i32, alto: i32) -> Area {
        Area { x, y, ancho, alto }
    }

    #[test]
    fn guarda_y_vuelve_a_leer() {
        let carpeta = std::env::temp_dir().join(format!("panel-admin-geometria-{}", std::process::id()));
        let ruta = carpeta.join("sub").join("ventana.json");
        assert_eq!(leer(&ruta), None);
        let geometria = Geometria { area: area(-300, 40, 900, 600), maximizada: true };
        guardar(&ruta, &geometria).unwrap();
        assert_eq!(leer(&ruta), Some(geometria));
        for danado in ["{ no es json", "{}", r#"{"x":1,"y":2,"ancho":99999999999,"alto":4}"#] {
            std::fs::write(&ruta, danado).unwrap();
            assert_eq!(leer(&ruta), None, "{danado}");
        }
        std::fs::remove_dir_all(&carpeta).unwrap();
    }

    #[test]
    fn lo_que_entra_queda_igual() {
        let guardada = area(100, 50, 1000, 680);
        assert_eq!(ajustar(guardada, &[PANTALLA], MINIMO), Some(guardada));
        // En un segundo monitor a la izquierda, con posición negativa.
        let izquierda = area(-1500, 50, 1000, 680);
        assert_eq!(ajustar(izquierda, &[PANTALLA, area(-1920, 0, 1920, 1080)], MINIMO), Some(izquierda));
    }

    #[test]
    fn si_no_se_ve_en_ninguna_pantalla_no_vale() {
        assert_eq!(ajustar(area(2500, 50, 1000, 680), &[PANTALLA], MINIMO), None);
        assert_eq!(ajustar(area(100, -200, 1000, 680), &[PANTALLA], MINIMO), None);
        assert_eq!(ajustar(area(i32::MAX, i32::MAX, i32::MAX, 1), &[PANTALLA], MINIMO), None);
        assert_eq!(ajustar(area(0, 0, 1000, 680), &[], MINIMO), None);
    }

    #[test]
    fn el_tamano_no_pasa_de_la_pantalla_ni_baja_del_minimo() {
        assert_eq!(ajustar(area(0, 0, 3000, 2000), &[PANTALLA], MINIMO), Some(area(0, 0, 1920, 1040)));
        assert_eq!(ajustar(area(0, 0, 200, 100), &[PANTALLA], MINIMO), Some(area(0, 0, 720, 480)));
    }
}
