//! Los valores de los campos del correo: lo que tiene el servidor y lo que
//! se elige en el formulario.

use super::esquema::Condicion;
use crate::secreto;

/// Un relay de salida, tal como se edita.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Relay {
    /// principal, remitente, destino o respaldo.
    pub uso: String,
    pub servidor: String,
    pub puerto: String,
    /// starttls, tls o ninguna.
    pub seguridad: String,
    pub autenticar: bool,
    pub usuario: String,
    /// La contraseña nueva; vacía para conservar la guardada.
    pub clave: String,
    /// Remitentes que salen por él, separados por comas.
    pub aplica: String,
    /// Dominios de destino que salen por él, separados por comas.
    pub dominios: String,
    /// El destino con que estaba en el servidor (`[host]:puerto`).
    pub original: String,
    /// Si el servidor ya tiene una contraseña guardada para él.
    pub tiene_clave: bool,
}

impl std::fmt::Debug for Relay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Relay")
            .field("uso", &self.uso)
            .field("servidor", &self.servidor)
            .field("puerto", &self.puerto)
            .field("seguridad", &self.seguridad)
            .field("autenticar", &self.autenticar)
            .field("usuario", &self.usuario)
            .field("aplica", &self.aplica)
            .field("dominios", &self.dominios)
            .field("original", &self.original)
            .field("tiene_clave", &self.tiene_clave)
            .finish_non_exhaustive()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        secreto::borrar(&mut self.clave);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Valor {
    Texto(String),
    Logico(bool),
    Lista(Vec<String>),
    Relays(Vec<Relay>),
}

/// Los campos cuyo texto es un secreto: los datos de los proveedores DNS.
fn es_secreto(clave: &str) -> bool {
    clave.starts_with("dns_")
}

/// El valor de cada campo, por su clave.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Valores {
    pares: Vec<(String, Valor)>,
}

impl std::fmt::Debug for Valores {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let visibles = self.pares.iter().filter(|(clave, _)| !es_secreto(clave)).map(|(clave, valor)| (clave, valor));
        f.debug_map().entries(visibles).finish()
    }
}

impl Drop for Valores {
    fn drop(&mut self) {
        for (clave, valor) in &mut self.pares {
            if let Valor::Texto(texto) = valor
                && es_secreto(clave)
            {
                secreto::borrar(texto);
            }
        }
    }
}

impl Valores {
    pub fn poner(&mut self, clave: &str, valor: Valor) {
        match self.pares.iter_mut().find(|(c, _)| c == clave) {
            Some(par) => par.1 = valor,
            None => self.pares.push((clave.to_owned(), valor)),
        }
    }

    pub fn poner_texto(&mut self, clave: &str, texto: impl Into<String>) {
        self.poner(clave, Valor::Texto(texto.into()));
    }

    pub fn obtener(&self, clave: &str) -> Option<&Valor> {
        self.pares.iter().find(|(c, _)| c == clave).map(|(_, valor)| valor)
    }

    /// El texto del campo; vacío si no está o no es un texto.
    pub fn texto(&self, clave: &str) -> &str {
        match self.obtener(clave) {
            Some(Valor::Texto(texto)) => texto,
            _ => "",
        }
    }

    pub fn logico(&self, clave: &str) -> bool {
        matches!(self.obtener(clave), Some(Valor::Logico(true)))
    }

    pub fn lista(&self, clave: &str) -> &[String] {
        match self.obtener(clave) {
            Some(Valor::Lista(lista)) => lista,
            _ => &[],
        }
    }

    pub fn relays(&self) -> &[Relay] {
        match self.obtener("relays") {
            Some(Valor::Relays(relays)) => relays,
            _ => &[],
        }
    }

    pub fn claves(&self) -> Vec<&str> {
        self.pares.iter().map(|(clave, _)| clave.as_str()).collect()
    }

    /// Estos valores con los de `otros` encima, solo donde la clave ya
    /// existe y el tipo coincide: lo que llega del formulario nunca agrega
    /// campos ni les cambia el tipo.
    pub fn con(&self, otros: &Valores) -> Valores {
        let mut nuevos = self.clone();
        for (clave, valor) in &mut nuevos.pares {
            if let Some(otro) = otros.obtener(clave)
                && std::mem::discriminant(otro) == std::mem::discriminant(valor)
            {
                *valor = otro.clone();
            }
        }
        nuevos
    }
}

/// Si se cumplen las condiciones para mostrar un campo: el valor de cada
/// clave está entre los permitidos (o, si es una lista de casillas, alguna
/// marcada lo está).
pub fn cumple(si: &[(&str, Vec<Condicion>)], valores: &Valores) -> bool {
    si.iter().all(|(clave, permitidos)| match valores.obtener(clave) {
        Some(Valor::Texto(texto)) => permitidos.iter().any(|p| matches!(p, Condicion::Texto(t) if t == texto)),
        Some(Valor::Logico(logico)) => permitidos.contains(&Condicion::Logico(*logico)),
        Some(Valor::Lista(lista)) => lista.iter().any(|v| permitidos.iter().any(|p| matches!(p, Condicion::Texto(t) if t == v))),
        _ => false,
    })
}
