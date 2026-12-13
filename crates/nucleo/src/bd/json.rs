//! Lo justo de JSON para leer las filas que devuelven los motores.

/// Un valor de una fila.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dato {
    Nulo,
    Texto(String),
    /// El número tal como vino escrito.
    Numero(String),
    Logico(bool),
    Lista(Vec<Dato>),
}

impl Dato {
    /// El valor como texto; `None` si es nulo.
    pub fn texto(&self) -> Option<String> {
        match self {
            Dato::Nulo => None,
            Dato::Texto(texto) | Dato::Numero(texto) => Some(texto.clone()),
            Dato::Logico(valor) => Some(valor.to_string()),
            Dato::Lista(_) => Some(String::new()),
        }
    }

    /// El texto, o vacío si es nulo.
    pub fn texto_o_vacio(&self) -> String {
        self.texto().unwrap_or_default()
    }

    /// Como `bool()` de Python: nulo, cero, falso y vacío no lo son.
    pub fn cierto(&self) -> bool {
        match self {
            Dato::Nulo => false,
            Dato::Texto(texto) => !texto.is_empty(),
            Dato::Numero(numero) => numero.parse::<f64>().is_ok_and(|n| n != 0.0),
            Dato::Logico(valor) => *valor,
            Dato::Lista(lista) => !lista.is_empty(),
        }
    }

    /// El valor como entero; lo que no sea un número vale 0.
    pub fn entero(&self) -> i64 {
        match self {
            Dato::Texto(texto) | Dato::Numero(texto) => {
                texto.trim().parse::<i64>().unwrap_or_else(|_| texto.trim().parse::<f64>().map_or(0, |n| n as i64))
            }
            Dato::Logico(valor) => i64::from(*valor),
            _ => 0,
        }
    }
}

/// La fila de una línea de respuesta: una lista JSON, o un valor suelto
/// (que queda como fila de un solo valor).
pub fn fila(linea: &str) -> Result<Vec<Dato>, ()> {
    let mut lector = Lector { texto: linea.as_bytes(), pos: 0 };
    lector.blancos();
    let dato = lector.valor(0)?;
    lector.blancos();
    if lector.pos != lector.texto.len() {
        return Err(());
    }
    Ok(match dato {
        Dato::Lista(lista) => lista,
        otro => vec![otro],
    })
}

/// Hasta dónde se admiten listas dentro de listas.
const PROFUNDIDAD: usize = 32;

struct Lector<'a> {
    texto: &'a [u8],
    pos: usize,
}

impl Lector<'_> {
    fn blancos(&mut self) {
        while matches!(self.texto.get(self.pos), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn palabra(&mut self, palabra: &str, dato: Dato) -> Result<Dato, ()> {
        if self.texto[self.pos..].starts_with(palabra.as_bytes()) {
            self.pos += palabra.len();
            Ok(dato)
        } else {
            Err(())
        }
    }

    fn valor(&mut self, nivel: usize) -> Result<Dato, ()> {
        match self.texto.get(self.pos) {
            Some(b'[') if nivel < PROFUNDIDAD => self.lista(nivel),
            Some(b'"') => self.cadena().map(Dato::Texto),
            Some(b'n') => self.palabra("null", Dato::Nulo),
            Some(b't') => self.palabra("true", Dato::Logico(true)),
            Some(b'f') => self.palabra("false", Dato::Logico(false)),
            Some(b'-' | b'0'..=b'9') => self.numero(),
            _ => Err(()),
        }
    }

    fn lista(&mut self, nivel: usize) -> Result<Dato, ()> {
        self.pos += 1;
        let mut lista = Vec::new();
        self.blancos();
        if self.texto.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Ok(Dato::Lista(lista));
        }
        loop {
            self.blancos();
            lista.push(self.valor(nivel + 1)?);
            self.blancos();
            match self.texto.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Dato::Lista(lista));
                }
                _ => return Err(()),
            }
        }
    }

    fn numero(&mut self) -> Result<Dato, ()> {
        let inicio = self.pos;
        while matches!(self.texto.get(self.pos), Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')) {
            self.pos += 1;
        }
        let texto = std::str::from_utf8(&self.texto[inicio..self.pos]).map_err(|_| ())?;
        if texto.parse::<f64>().is_err() {
            return Err(());
        }
        Ok(Dato::Numero(texto.to_string()))
    }

    fn hex4(&mut self) -> Result<u32, ()> {
        let tramo = self.texto.get(self.pos..self.pos + 4).ok_or(())?;
        let texto = std::str::from_utf8(tramo).map_err(|_| ())?;
        let valor = u32::from_str_radix(texto, 16).map_err(|_| ())?;
        self.pos += 4;
        Ok(valor)
    }

    /// Una cadena. Los caracteres de control sin escapar se aceptan.
    fn cadena(&mut self) -> Result<String, ()> {
        self.pos += 1;
        let mut bytes = Vec::new();
        loop {
            let byte = *self.texto.get(self.pos).ok_or(())?;
            self.pos += 1;
            match byte {
                b'"' => break,
                b'\\' => {
                    let escape = *self.texto.get(self.pos).ok_or(())?;
                    self.pos += 1;
                    let caracter = match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => self.unicode()?,
                        _ => return Err(()),
                    };
                    let mut espacio = [0u8; 4];
                    bytes.extend_from_slice(caracter.encode_utf8(&mut espacio).as_bytes());
                }
                otro => bytes.push(otro),
            }
        }
        String::from_utf8(bytes).map_err(|_| ())
    }

    /// Lo que sigue a `\u`, juntando los pares sustitutos. Una mitad suelta
    /// queda como el carácter de reemplazo.
    fn unicode(&mut self) -> Result<char, ()> {
        let primero = self.hex4()?;
        if (0xD800..0xDC00).contains(&primero) && self.texto[self.pos..].starts_with(b"\\u") {
            let vuelta = self.pos;
            self.pos += 2;
            let segundo = self.hex4()?;
            if (0xDC00..0xE000).contains(&segundo) {
                let codigo = 0x10000 + ((primero - 0xD800) << 10) + (segundo - 0xDC00);
                return Ok(char::from_u32(codigo).unwrap_or('\u{FFFD}'));
            }
            self.pos = vuelta;
        }
        Ok(char::from_u32(primero).unwrap_or('\u{FFFD}'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(texto: &str) -> Dato {
        Dato::Texto(texto.to_string())
    }

    #[test]
    fn una_lista_con_de_todo() {
        let fila = fila(r#"["a\"b\\c\n", null, 12, -3.5, true, false, "\u00e1\ud83d\ude00"]"#).unwrap();
        assert_eq!(
            fila,
            vec![t("a\"b\\c\n"), Dato::Nulo, Dato::Numero("12".into()), Dato::Numero("-3.5".into()), Dato::Logico(true), Dato::Logico(false), t("á😀")]
        );
    }

    #[test]
    fn un_valor_suelto_es_una_fila_de_uno() {
        assert_eq!(fila("1").unwrap(), vec![Dato::Numero("1".into())]);
        assert_eq!(fila("[]").unwrap(), vec![]);
    }

    #[test]
    fn un_caracter_de_control_crudo_dentro_de_una_cadena_se_acepta() {
        assert_eq!(fila("[\"a\tb\"]").unwrap(), vec![t("a\tb")]);
    }

    #[test]
    fn lo_que_no_es_json_se_rechaza() {
        for basura in ["", "hola", "[1,", "[1] x", "{\"a\": 1}", "[\"a]", "[1 2]", "[\"\\x\"]", "nul"] {
            assert!(fila(basura).is_err(), "{basura}");
        }
    }

    #[test]
    fn conversiones() {
        assert_eq!(Dato::Nulo.texto(), None);
        assert_eq!(Dato::Numero("7".into()).texto().as_deref(), Some("7"));
        assert!(Dato::Numero("1".into()).cierto());
        assert!(!Dato::Numero("0".into()).cierto());
        assert!(Dato::Logico(true).cierto());
        assert!(!Dato::Nulo.cierto());
        assert_eq!(Dato::Numero("42".into()).entero(), 42);
        assert_eq!(Dato::Texto("x".into()).entero(), 0);
        assert_eq!(Dato::Nulo.entero(), 0);
    }
}
