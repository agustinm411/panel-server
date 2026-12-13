//! Filas de una tabla: qué se muestra, qué se ofrece y qué se manda.
//!
//! Los valores se leen y se escriben como texto, en la misma forma en que
//! el motor los acepta de vuelta. NULL es `None`, nunca la palabra "NULL":
//! una columna puede contener ese texto sin ser nula.

use std::collections::BTreeMap;

use super::motor::{Clase, Columna, Fila, LIMITE_FILAS, Motor, Pred};

/// Caracteres de un valor que se muestran en la lista; el resto se ve al
/// editar la fila.
pub const LARGO_VISIBLE: usize = 200;

const TIPOS_TEXTO_LARGO: [&str; 7] = ["text", "tinytext", "mediumtext", "longtext", "json", "jsonb", "xml"];

/// Lo que se puede usar en un campo de la fila.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    Valor,
    Nulo,
    Predeterminado,
    /// La columna la calcula el motor.
    Calculada,
}

impl Modo {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Modo::Valor => "Valor escrito",
            Modo::Nulo => "NULL",
            Modo::Predeterminado => "Valor predeterminado",
            Modo::Calculada => "Lo calcula el motor",
        }
    }
}

pub const NOTA_BINARIAS: &str =
    "Las columnas binarias se muestran en hexadecimal (0x...). Para escribir en ellas use el mismo formato.";

pub const SIN_FILAS_AFECTADAS: &str = "El servidor no cambió ninguna fila. Puede que los valores fueran los mismos, o que otra \
    persona haya modificado o eliminado la fila. La lista se volverá a cargar.";

/// Un valor tal como se ve en la lista: en una línea y recortado.
pub fn texto_visible(valor: Option<&str>) -> String {
    let Some(valor) = valor else {
        return "(NULL)".to_owned();
    };
    let mut texto: String = valor.chars().take(LARGO_VISIBLE + 1).map(|c| if c == '\n' { ' ' } else { c }).collect();
    if texto.chars().count() > LARGO_VISIBLE {
        texto = texto.chars().take(LARGO_VISIBLE).collect();
        texto.push('…');
    }
    texto
}

/// Si el campo necesita varias líneas para editarse cómodo.
pub fn es_largo(columna: &Columna, original: Option<&str>) -> bool {
    TIPOS_TEXTO_LARGO.contains(&columna.tipo_base.as_str()) || original.is_some_and(|o| o.contains('\n'))
}

pub fn hay_binarias(motor: &Motor, columnas: &[Columna]) -> bool {
    columnas.iter().any(|c| motor.es_binaria(c))
}

/// Lo que se ofrece para la columna, en orden.
pub fn modos(columna: &Columna, editando: bool) -> Vec<Modo> {
    if columna.solo_lectura {
        return vec![Modo::Calculada];
    }
    let mut lista = vec![Modo::Valor];
    if columna.nulo {
        lista.push(Modo::Nulo);
    }
    if !editando {
        lista.push(Modo::Predeterminado);
    }
    lista
}

/// Lo que viene elegido al abrir el formulario de la fila. `original` es
/// el valor que la fila tiene (`None` dentro: NULL), o `None` al agregar.
pub fn modo_inicial(columna: &Columna, original: Option<Option<&str>>) -> Modo {
    if columna.solo_lectura {
        return Modo::Calculada;
    }
    if let Some(original) = original {
        return if original.is_none() { Modo::Nulo } else { Modo::Valor };
    }
    // Al agregar se propone el predeterminado siempre que la columna lo
    // tenga, se genere sola o admita NULL; si no, hay que escribir algo.
    if columna.auto || columna.nulo || columna.pred_modo != Pred::Ninguno { Modo::Predeterminado } else { Modo::Valor }
}

/// Lo que el formulario de la fila muestra por columna.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Campo {
    pub nombre: String,
    pub tipo: String,
    /// El valor que la fila tiene ahora.
    pub valor: Option<String>,
    pub largo: bool,
    pub modos: Vec<Modo>,
    pub modo: Modo,
}

/// Los campos para agregar (sin `fila`) o editar una fila.
pub fn campos(columnas: &[Columna], fila: Option<&Fila>) -> Vec<Campo> {
    columnas
        .iter()
        .enumerate()
        .map(|(indice, columna)| {
            let original = fila.map(|f| f.valores.get(indice).and_then(|v| v.as_deref()));
            Campo {
                nombre: columna.nombre.clone(),
                tipo: columna.tipo.clone(),
                valor: original.flatten().map(str::to_owned),
                largo: es_largo(columna, original.flatten()),
                modos: modos(columna, fila.is_some()),
                modo: modo_inicial(columna, original),
            }
        })
        .collect()
}

/// Nombre de columna → texto o `None` (NULL), lo que se manda al servidor.
///
/// `entradas` es, por columna y en el mismo orden, (modo, texto escrito).
/// Al agregar (sin `fila`), las columnas con su predeterminado no aparecen.
/// Al editar, solo aparecen las que cambiaron.
pub fn valores(columnas: &[Columna], entradas: &[(Modo, String)], fila: Option<&Fila>) -> BTreeMap<String, Option<String>> {
    let mut resultado = BTreeMap::new();
    for (indice, ((modo, texto), columna)) in entradas.iter().zip(columnas).enumerate() {
        if matches!(modo, Modo::Calculada | Modo::Predeterminado) {
            continue;
        }
        let valor = (*modo != Modo::Nulo).then(|| texto.clone());
        if fila.is_some_and(|f| f.valores.get(indice) == Some(&valor)) {
            continue;
        }
        resultado.insert(columna.nombre.clone(), valor);
    }
    resultado
}

/// Unas pocas columnas para que la confirmación diga de qué fila se trata.
pub fn descripcion_fila(columnas: &[Columna], fila: &Fila) -> String {
    let mut indices: Vec<usize> = columnas.iter().enumerate().filter(|(_, c)| c.clave).map(|(i, _)| i).collect();
    if indices.is_empty() {
        indices = (0..columnas.len().min(3)).collect();
    }
    indices
        .into_iter()
        .map(|i| format!("{} = {}", columnas[i].nombre, texto_visible(fila.valores.get(i).and_then(|v| v.as_deref()))))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn pregunta_eliminar(columnas: &[Columna], fila: &Fila) -> String {
    format!(
        "¿Está seguro de que desea eliminar esta fila?\n\n{}\n\nEsta acción no se puede deshacer.",
        descripcion_fila(columnas, fila)
    )
}

pub fn resumen(motor: &Motor, columnas: &[Columna], filas: usize, hay_mas: bool, aviso: &str) -> String {
    let mut partes = Vec::new();
    if !aviso.is_empty() {
        partes.push(aviso.to_owned());
    }
    partes.push(if hay_mas {
        format!("Se muestran las primeras {LIMITE_FILAS} filas.")
    } else {
        match filas {
            0 => "La tabla está vacía.".to_owned(),
            1 => "1 fila.".to_owned(),
            cantidad => format!("{cantidad} filas."),
        }
    });
    if motor.clase == Clase::MySql && !columnas.iter().any(|c| c.clave) {
        partes.push(
            "La tabla no tiene clave primaria: cada fila se identifica por el valor de todas sus columnas, y si hay filas \
             idénticas se modificará solo una."
                .to_owned(),
        );
    }
    partes.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bd::motor::tests::{col, mysql, pg};

    fn fila(valores: &[Option<&str>]) -> Fila {
        Fila { id: None, valores: valores.iter().map(|v| v.map(str::to_owned)).collect() }
    }

    #[test]
    fn como_se_ve_un_valor() {
        assert_eq!(texto_visible(None), "(NULL)");
        assert_eq!(texto_visible(Some("NULL")), "NULL");
        assert_eq!(texto_visible(Some("a\nb")), "a b");
        assert_eq!(texto_visible(Some(&"á".repeat(200))), "á".repeat(200));
        assert_eq!(texto_visible(Some(&"á".repeat(201))), format!("{}…", "á".repeat(200)));
    }

    #[test]
    fn campos_largos_y_binarios() {
        let texto = Columna { tipo_base: "longtext".into(), ..col("a", "longtext") };
        assert!(es_largo(&texto, None));
        assert!(es_largo(&col("a", "varchar(9)"), Some("x\ny")));
        assert!(!es_largo(&col("a", "varchar(9)"), Some("x")));
        let blob = Columna { tipo_base: "blob".into(), ..col("b", "blob") };
        assert!(hay_binarias(&mysql(), &[texto.clone(), blob.clone()]));
        assert!(!hay_binarias(&mysql(), &[texto]));
        assert!(!hay_binarias(&pg(), &[blob]));
    }

    #[test]
    fn lo_que_se_ofrece_en_cada_campo() {
        let nula = col("a", "INT");
        let obligatoria = Columna { nulo: false, ..col("a", "INT") };
        let calculada = Columna { solo_lectura: true, ..col("a", "INT") };
        assert_eq!(modos(&nula, false), [Modo::Valor, Modo::Nulo, Modo::Predeterminado]);
        assert_eq!(modos(&nula, true), [Modo::Valor, Modo::Nulo]);
        assert_eq!(modos(&obligatoria, false), [Modo::Valor, Modo::Predeterminado]);
        assert_eq!(modos(&obligatoria, true), [Modo::Valor]);
        assert_eq!(modos(&calculada, false), [Modo::Calculada]);

        assert_eq!(modo_inicial(&calculada, None), Modo::Calculada);
        assert_eq!(modo_inicial(&nula, Some(None)), Modo::Nulo);
        assert_eq!(modo_inicial(&nula, Some(Some("x"))), Modo::Valor);
        assert_eq!(modo_inicial(&nula, None), Modo::Predeterminado);
        assert_eq!(modo_inicial(&obligatoria, None), Modo::Valor);
        assert_eq!(modo_inicial(&Columna { auto: true, ..obligatoria.clone() }, None), Modo::Predeterminado);
        assert_eq!(modo_inicial(&Columna { pred_modo: Pred::Valor, ..obligatoria.clone() }, None), Modo::Predeterminado);
        assert_eq!(Modo::Valor.etiqueta(), "Valor escrito");
        assert_eq!(Modo::Nulo.etiqueta(), "NULL");
        assert_eq!(Modo::Predeterminado.etiqueta(), "Valor predeterminado");
        assert_eq!(Modo::Calculada.etiqueta(), "Lo calcula el motor");

        let lista = campos(&[nula.clone(), obligatoria.clone()], Some(&fila(&[None, Some("x\ny")])));
        assert_eq!(lista[0], Campo { nombre: "a".into(), tipo: "INT".into(), valor: None, largo: false, modos: vec![Modo::Valor, Modo::Nulo], modo: Modo::Nulo });
        assert_eq!((lista[1].valor.as_deref(), lista[1].largo, lista[1].modo), (Some("x\ny"), true, Modo::Valor));
        assert_eq!(campos(&[nula], None)[0].modo, Modo::Predeterminado);
    }

    #[test]
    fn lo_que_se_manda() {
        let columnas = [col("a", "INT"), col("b", "INT"), col("c", "INT"), col("d", "INT")];
        let entradas = [
            (Modo::Valor, "1".to_string()),
            (Modo::Nulo, "se ignora".to_string()),
            (Modo::Predeterminado, "x".to_string()),
            (Modo::Calculada, "x".to_string()),
        ];
        let nuevos = valores(&columnas, &entradas, None);
        assert_eq!(nuevos.len(), 2);
        assert_eq!(nuevos["a"].as_deref(), Some("1"));
        assert_eq!(nuevos["b"], None);

        // Al editar, solo lo que cambió.
        let actual = fila(&[Some("1"), Some("2"), Some("3"), Some("4")]);
        let cambios = valores(&columnas, &entradas, Some(&actual));
        assert_eq!(cambios.len(), 1);
        assert_eq!(cambios["b"], None);
        let igual = fila(&[Some("1"), None, Some("3"), Some("4")]);
        assert!(valores(&columnas, &entradas, Some(&igual)).is_empty());
        // El texto "NULL" no es un nulo.
        let texto = [(Modo::Valor, "NULL".to_string())];
        assert_eq!(valores(&columnas[..1], &texto, Some(&fila(&[None])))["a"].as_deref(), Some("NULL"));
    }

    #[test]
    fn textos() {
        let con_clave = [Columna { clave: true, ..col("id", "INT") }, col("n", "TEXT")];
        let una = fila(&[Some("7"), None]);
        assert_eq!(descripcion_fila(&con_clave, &una), "id = 7");
        let sin_clave = [col("a", "INT"), col("b", "INT"), col("c", "INT"), col("d", "INT")];
        assert_eq!(descripcion_fila(&sin_clave, &fila(&[Some("1"), None, Some("3"), Some("4")])), "a = 1, b = (NULL), c = 3");
        assert_eq!(
            pregunta_eliminar(&con_clave, &una),
            "¿Está seguro de que desea eliminar esta fila?\n\nid = 7\n\nEsta acción no se puede deshacer."
        );
        assert_eq!(resumen(&pg(), &sin_clave, 0, false, ""), "La tabla está vacía.");
        assert_eq!(resumen(&pg(), &sin_clave, 1, false, "Fila agregada."), "Fila agregada. 1 fila.");
        assert_eq!(resumen(&mysql(), &con_clave, 12, false, ""), "12 filas.");
        assert_eq!(resumen(&mysql(), &con_clave, 1000, true, ""), "Se muestran las primeras 1000 filas.");
        assert_eq!(
            resumen(&mysql(), &sin_clave, 2, false, ""),
            "2 filas. La tabla no tiene clave primaria: cada fila se identifica por el valor de todas sus columnas, y si hay filas idénticas se modificará solo una."
        );
    }
}
