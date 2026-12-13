//! El archivo Docker Compose: su modelo, la descripción de sus campos, la
//! conversión desde el formulario y el texto YAML.

pub mod esquema;
pub mod formulario;
pub mod yaml;

/// Un valor del archivo, con la misma forma que el YAML. Los mapas guardan
/// el orden en que se rellenaron.
#[derive(Debug, Clone, PartialEq)]
pub enum Valor {
    Mapa(Vec<(String, Valor)>),
    Lista(Vec<Valor>),
    Texto(String),
    Entero(i64),
    Decimal(f64),
    Logico(bool),
}

impl Valor {
    pub fn texto(texto: &str) -> Valor {
        Valor::Texto(texto.to_string())
    }

    /// El valor de una clave, si esto es un mapa y la tiene.
    pub fn obtener(&self, clave: &str) -> Option<&Valor> {
        self.mapa().iter().find(|(nombre, _)| nombre == clave).map(|(_, valor)| valor)
    }

    pub fn tiene(&self, clave: &str) -> bool {
        self.obtener(clave).is_some()
    }

    /// Los pares de un mapa; nada si no lo es.
    pub fn mapa(&self) -> &[(String, Valor)] {
        match self {
            Valor::Mapa(pares) => pares,
            _ => &[],
        }
    }

    /// Los elementos de una lista; nada si no lo es.
    pub fn lista(&self) -> &[Valor] {
        match self {
            Valor::Lista(elementos) => elementos,
            _ => &[],
        }
    }

    pub fn como_texto(&self) -> Option<&str> {
        match self {
            Valor::Texto(texto) => Some(texto),
            _ => None,
        }
    }

    pub fn como_entero(&self) -> Option<i64> {
        match self {
            Valor::Entero(numero) => Some(*numero),
            _ => None,
        }
    }

    /// Tiene algo: ni vacío, ni cero, ni falso.
    pub fn cierto(&self) -> bool {
        match self {
            Valor::Mapa(pares) => !pares.is_empty(),
            Valor::Lista(elementos) => !elementos.is_empty(),
            Valor::Texto(texto) => !texto.is_empty(),
            Valor::Entero(numero) => *numero != 0,
            Valor::Decimal(numero) => *numero != 0.0,
            Valor::Logico(valor) => *valor,
        }
    }
}

/// El valor de una clave si tiene algo (ver `Valor::cierto`).
pub(crate) fn con_algo<'a>(valor: &'a Valor, clave: &str) -> Option<&'a Valor> {
    valor.obtener(clave).filter(|hijo| hijo.cierto())
}
