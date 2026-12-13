//! Los controles que cada formato le pide a la interfaz, y lo que el
//! usuario puso en ellos.

use std::collections::BTreeMap;

use super::entorno::{Entorno, potencias, tamano_legible};

#[cfg(test)]
mod tests;

/// Tipo de control que un parámetro le pide a la interfaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    /// Lista desplegable de opciones cerradas.
    Eleccion,
    /// Número dentro de un rango.
    Entero,
    /// Sí o no.
    Casilla,
    /// Texto libre.
    Texto,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Valor {
    #[default]
    Nada,
    Entero(u64),
    Texto(String),
    Si(bool),
}

/// Un control que la interfaz tiene que ofrecer para este formato.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parametro {
    pub clave: &'static str,
    pub etiqueta: String,
    pub tipo: Tipo,
    /// Etiqueta y valor de cada opción, en una elección.
    pub opciones: Vec<(String, Valor)>,
    pub predeterminado: Valor,
    pub minimo: u64,
    pub maximo: u64,
    pub ayuda: String,
}

impl Parametro {
    pub fn nuevo(clave: &'static str, etiqueta: &str, tipo: Tipo, predeterminado: Valor) -> Self {
        Self {
            clave,
            etiqueta: etiqueta.to_owned(),
            tipo,
            opciones: Vec::new(),
            predeterminado,
            minimo: 1,
            maximo: 1,
            ayuda: String::new(),
        }
    }

    pub fn eleccion(clave: &'static str, etiqueta: &str, opciones: Vec<(String, Valor)>, predeterminado: Valor) -> Self {
        Self { opciones, ..Self::nuevo(clave, etiqueta, Tipo::Eleccion, predeterminado) }
    }

    pub fn casilla(clave: &'static str, etiqueta: &str, marcada: bool) -> Self {
        Self::nuevo(clave, etiqueta, Tipo::Casilla, Valor::Si(marcada))
    }

    pub fn con_ayuda(mut self, ayuda: &str) -> Self {
        self.ayuda = ayuda.to_owned();
        self
    }
}

/// Lo que eligió el usuario, por clave de parámetro.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Valores(pub BTreeMap<&'static str, Valor>);

impl Valores {
    pub fn poner(&mut self, clave: &'static str, valor: Valor) {
        self.0.insert(clave, valor);
    }

    pub fn entero(&self, clave: &str) -> Option<u64> {
        match self.0.get(clave) {
            Some(Valor::Entero(numero)) => Some(*numero),
            _ => None,
        }
    }

    pub fn entero_o(&self, clave: &str, respaldo: u64) -> u64 {
        self.entero(clave).unwrap_or(respaldo)
    }

    pub fn si(&self, clave: &str, respaldo: bool) -> bool {
        match self.0.get(clave) {
            Some(Valor::Si(marcada)) => *marcada,
            _ => respaldo,
        }
    }

    pub fn texto(&self, clave: &str) -> &str {
        match self.0.get(clave) {
            Some(Valor::Texto(texto)) => texto,
            _ => "",
        }
    }
}

/// Lo que hay en el control de un parámetro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Crudo {
    /// La opción elegida de una elección.
    Indice(Option<usize>),
    /// Lo escrito en un entero.
    Numero(String),
    Marcada(bool),
    Texto(String),
}

/// Lo que dicen los controles, listo para armar el comando. `cifrar` es la
/// casilla de la contraseña, o `None` si el formato no la tiene.
pub fn valores_desde(parametros: &[Parametro], crudos: &BTreeMap<&'static str, Crudo>, cifrar: Option<bool>) -> Valores {
    let mut valores = Valores::default();
    for parametro in parametros {
        let crudo = crudos.get(parametro.clave);
        let valor = match parametro.tipo {
            Tipo::Eleccion => match crudo {
                Some(Crudo::Indice(Some(indice))) => {
                    parametro.opciones.get(*indice).map(|(_, v)| v.clone()).unwrap_or_default()
                }
                _ => Valor::Nada,
            },
            Tipo::Entero => {
                let escrito = match crudo {
                    Some(Crudo::Numero(texto)) => texto.trim().parse::<u64>().ok(),
                    _ => None,
                };
                let numero = escrito.unwrap_or(match parametro.predeterminado {
                    Valor::Entero(numero) if numero > 0 => numero,
                    _ => parametro.minimo,
                });
                Valor::Entero(numero.clamp(parametro.minimo, parametro.maximo.max(parametro.minimo)))
            }
            Tipo::Casilla => Valor::Si(matches!(crudo, Some(Crudo::Marcada(true)))),
            Tipo::Texto => Valor::Texto(match crudo {
                Some(Crudo::Texto(texto)) => texto.trim().to_owned(),
                _ => String::new(),
            }),
        };
        valores.poner(parametro.clave, valor);
    }
    if let Some(cifrar) = cifrar {
        valores.poner("cifrar", Valor::Si(cifrar));
    }
    valores
}

/// La opción que una elección trae elegida de entrada.
pub fn indice_opcion(parametro: &Parametro) -> usize {
    parametro.opciones.iter().position(|(_, v)| *v == parametro.predeterminado).unwrap_or(0)
}

/// Lista de niveles con su descripción, de la mínima a la máxima.
pub fn nivel(minimo: u64, maximo: u64, predeterminado: u64, notas: &[(u64, &str)]) -> Parametro {
    let opciones = (minimo..=maximo)
        .map(|n| {
            let mut partes = Vec::new();
            if let Some((_, nota)) = notas.iter().find(|(nivel, _)| *nivel == n) {
                partes.push(*nota);
            } else if n == minimo {
                partes.push("la más rápida");
            } else if n == maximo {
                partes.push("la más alta");
            }
            if n == predeterminado {
                partes.push("predeterminado");
            }
            let etiqueta = if partes.is_empty() { n.to_string() } else { format!("{n} - {}", partes.join(", ")) };
            (etiqueta, Valor::Entero(n))
        })
        .collect();
    Parametro::eleccion("nivel", "Nivel de compresión:", opciones, Valor::Entero(predeterminado))
}

pub fn hilos(entorno: &Entorno) -> Parametro {
    Parametro {
        minimo: 1,
        maximo: entorno.cpus.max(1),
        ..Parametro::nuevo("hilos", "Hilos de vCPU:", Tipo::Entero, Valor::Entero(entorno.cpus))
    }
    .con_ayuda(&format!("El servidor tiene {} vCPU disponibles.", entorno.cpus))
}

pub fn diccionario(minimo: u64, maximo: u64) -> Parametro {
    diccionario_con(
        minimo,
        maximo,
        "Diccionario:",
        "Un diccionario más grande comprime mejor y consume más memoria, al comprimir y al descomprimir.",
    )
}

pub fn diccionario_con(minimo: u64, maximo: u64, etiqueta: &str, ayuda: &str) -> Parametro {
    let mut opciones = vec![("El del nivel de compresión elegido".to_owned(), Valor::Nada)];
    opciones.extend(potencias(minimo, maximo).into_iter().map(|v| (tamano_legible(v), Valor::Entero(v))));
    Parametro::eleccion("diccionario", etiqueta, opciones, Valor::Nada).con_ayuda(ayuda)
}

pub fn volumen() -> Parametro {
    Parametro::nuevo("volumen", "Dividir en volúmenes de:", Tipo::Texto, Valor::Texto(String::new()))
        .con_ayuda("Vacío para un solo archivo. Admite 100m, 4g o 700k.")
}

pub fn solido() -> Parametro {
    Parametro::casilla("solido", "Bloque sólido (comprime el conjunto como uno solo)", true)
        .con_ayuda("Comprime más, pero para sacar un archivo suelto hay que leer todo el bloque.")
}
