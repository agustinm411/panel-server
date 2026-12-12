//! Información del sistema.

use nucleo::servidor::{self as logica, Bloque};

use super::{ErrorOperacion, Remoto};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Informe {
    /// Lo que hay que aclarar cuando se trabaja dentro de un contenedor.
    pub aviso: Option<String>,
    pub bloques: Vec<Bloque>,
}

/// Lee la información del sistema: una consulta corta y sin root.
pub fn info(r: &dyn Remoto) -> Result<Informe, ErrorOperacion> {
    let resultado = r.correr(logica::COMANDO, false, None, logica::TIEMPO)?;
    if resultado.stdout.trim().is_empty() {
        let mut mensaje = "El servidor no devolvió información del sistema.".to_owned();
        let detalle = resultado.mensaje();
        if !detalle.is_empty() {
            mensaje.push(' ');
            mensaje.push_str(&detalle);
        }
        return Err(ErrorOperacion::fallo(mensaje));
    }
    Ok(Informe {
        aviso: r.nombre_contenedor().map(|nombre| logica::aviso_contenedor(&nombre)),
        bloques: logica::secciones(&logica::interpretar(&resultado.stdout)),
    })
}

#[cfg(test)]
mod tests {
    use super::super::doble::{Doble, bien, mal};
    use super::*;

    #[test]
    fn sin_salida_dice_que_no_hubo_informacion() {
        let doble = Doble::nuevo().con(logica::COMANDO, &[mal("bash: no se puede\n", 127)]);
        assert_eq!(
            info(&doble).unwrap_err().to_string(),
            "El servidor no devolvió información del sistema. bash: no se puede"
        );
        let doble = Doble::nuevo().con(logica::COMANDO, &[bien(" \n")]);
        assert_eq!(info(&doble).unwrap_err().to_string(), "El servidor no devolvió información del sistema.");
    }

    #[test]
    fn se_pide_sin_root_y_con_el_tiempo_corto() {
        let doble = Doble::nuevo().con(logica::COMANDO, &[bien("==SISTEMA==\nhostname=web1\n")]);
        let informe = info(&doble).unwrap();
        assert_eq!(informe.aviso, None);
        assert_eq!(informe.bloques, logica::secciones(&logica::interpretar("==SISTEMA==\nhostname=web1\n")));
        let pedido = doble.pedido(logica::COMANDO);
        assert!(!pedido.como_root);
        assert_eq!(pedido.tiempo, logica::TIEMPO);
    }

    #[test]
    fn dentro_de_un_contenedor_lo_avisa() {
        let doble = Doble::nuevo().con(logica::COMANDO, &[bien("==SISTEMA==\n")]).en_contenedor("web");
        assert_eq!(info(&doble).unwrap().aviso, Some(logica::aviso_contenedor("web")));
    }
}
