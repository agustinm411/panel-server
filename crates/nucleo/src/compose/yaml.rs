//! Escritura del archivo Compose y comprobaciones entre campos.
//!
//! El generador es propio y pequeño a propósito: el modelo solo tiene
//! mapas, listas, cadenas, números y booleanos. Todas las cadenas se
//! escriben entre comillas dobles. YAML interpreta a su manera muchos
//! valores sin comillas: `22:22` puede leerse como un número en base 60,
//! `yes` u `on` como true, `010` como octal. Con comillas, lo que se
//! escribió es lo que llega.

use super::{Valor, con_algo};

const SANGRIA: &str = "  ";

/// Palabras que YAML leería como booleanos o nulos.
const RESERVADAS: [&str; 10] = ["y", "n", "yes", "no", "true", "false", "on", "off", "null", "~"];

/// Una cadena entre comillas dobles, con los escapes de JSON, que YAML
/// también entiende.
pub fn entre_comillas(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len() + 2);
    salida.push('"');
    for letra in texto.chars() {
        match letra {
            '"' => salida.push_str("\\\""),
            '\\' => salida.push_str("\\\\"),
            '\n' => salida.push_str("\\n"),
            '\r' => salida.push_str("\\r"),
            '\t' => salida.push_str("\\t"),
            '\u{8}' => salida.push_str("\\b"),
            '\u{c}' => salida.push_str("\\f"),
            control if (control as u32) < 0x20 => salida.push_str(&format!("\\u{:04x}", control as u32)),
            otra => salida.push(otra),
        }
    }
    salida.push('"');
    salida
}

fn escalar(valor: &Valor) -> String {
    match valor {
        Valor::Logico(valor) => valor.to_string(),
        Valor::Entero(numero) => numero.to_string(),
        Valor::Decimal(numero) => format!("{numero:?}"),
        Valor::Texto(texto) => entre_comillas(texto),
        Valor::Mapa(_) => "{}".into(),
        Valor::Lista(_) => "[]".into(),
    }
}

/// Las claves sencillas van sin comillas.
fn clave(clave: &str) -> String {
    let mut letras = clave.chars();
    let simple = letras.next().is_some_and(|primera| primera.is_ascii_alphabetic() || primera == '_')
        && letras.all(|letra| letra.is_ascii_alphanumeric() || "_.-/".contains(letra));
    if simple && !RESERVADAS.contains(&clave.to_lowercase().as_str()) { clave.to_string() } else { entre_comillas(clave) }
}

fn es_coleccion(valor: &Valor) -> bool {
    matches!(valor, Valor::Mapa(_) | Valor::Lista(_))
}

fn lineas(valor: &Valor, nivel: usize, salida: &mut Vec<String>) {
    let sangria = SANGRIA.repeat(nivel);
    match valor {
        Valor::Mapa(pares) => {
            for (nombre, hijo) in pares {
                let prefijo = format!("{sangria}{}:", clave(nombre));
                if es_coleccion(hijo) && hijo.cierto() {
                    salida.push(prefijo);
                    lineas(hijo, nivel + 1, salida);
                } else {
                    salida.push(format!("{prefijo} {}", escalar(hijo)));
                }
            }
        }
        Valor::Lista(elementos) => {
            for hijo in elementos {
                if es_coleccion(hijo) && hijo.cierto() {
                    // El primer renglón del hijo va en la misma línea que
                    // el guion; "- " ocupa lo mismo que un nivel de sangría.
                    let primera = salida.len();
                    lineas(hijo, nivel + 1, salida);
                    salida[primera] = format!("{sangria}- {}", salida[primera].trim_start());
                } else {
                    salida.push(format!("{sangria}- {}", escalar(hijo)));
                }
            }
        }
        otro => salida.push(format!("{sangria}{}", escalar(otro))),
    }
}

/// El texto del archivo Compose.
pub fn a_yaml(modelo: &Valor) -> String {
    let mut salida = Vec::new();
    lineas(modelo, 0, &mut salida);
    salida.join("\n") + "\n"
}

// ---- Comprobaciones entre campos ----

fn declarados<'a>(modelo: &'a Valor, seccion: &str) -> Vec<&'a str> {
    modelo.obtener(seccion).map(|valor| valor.mapa().iter().map(|(nombre, _)| nombre.as_str()).collect()).unwrap_or_default()
}

fn hijos<'a>(valor: &'a Valor, clave: &str) -> &'a [Valor] {
    valor.obtener(clave).map(Valor::lista).unwrap_or_default()
}

fn pares<'a>(valor: &'a Valor, clave: &str) -> &'a [(String, Valor)] {
    valor.obtener(clave).map(Valor::mapa).unwrap_or_default()
}

fn texto_de<'a>(valor: &'a Valor, clave: &str) -> &'a str {
    valor.obtener(clave).and_then(Valor::como_texto).unwrap_or_default()
}

fn entero_de(valor: Option<&Valor>, clave: &str) -> i64 {
    valor.and_then(|valor| valor.obtener(clave)).and_then(Valor::como_entero).filter(|n| *n != 0).unwrap_or(1)
}

/// Errores que un campo solo no puede ver. Vacío si no hay.
pub fn validar(modelo: &Valor) -> Vec<String> {
    let mut errores = Vec::new();
    let servicios = pares(modelo, "services");
    let es_servicio = |nombre: &str| servicios.iter().any(|(servicio, _)| servicio == nombre);
    let mut redes = declarados(modelo, "networks");
    redes.push("default");
    let volumenes = declarados(modelo, "volumes");
    let secretos = declarados(modelo, "secrets");
    let configs = declarados(modelo, "configs");

    if servicios.is_empty() {
        errores.push("El proyecto necesita al menos un servicio.".to_string());
    }

    for (nombre, s) in servicios {
        let donde = format!("Servicio «{nombre}»: ");
        let mut error = |texto: String| errores.push(format!("{donde}{texto}"));

        if !s.tiene("image") && !s.tiene("build") && !s.tiene("extends") {
            error("indique una imagen o una construcción (build).".into());
        }

        if con_algo(s, "network_mode").is_some() && con_algo(s, "networks").is_some() {
            error("no se puede usar un modo de red y a la vez elegir redes.".into());
        }

        if con_algo(s, "container_name").is_some()
            && (entero_de(Some(s), "scale") > 1 || entero_de(s.obtener("deploy"), "replicas") > 1)
        {
            error("con un nombre de contenedor fijo solo puede haber una réplica.".into());
        }

        for (red, _) in pares(s, "networks") {
            if !redes.contains(&red.as_str()) {
                error(format!("usa la red «{red}», que no está declarada en la pestaña Redes."));
            }
        }

        for montaje in hijos(s, "volumes") {
            let origen = texto_de(montaje, "source");
            let tipo = texto_de(montaje, "type");
            if tipo == "volume" && !origen.is_empty() && !volumenes.contains(&origen) {
                error(format!("usa el volumen «{origen}», que no está declarado en la pestaña Volúmenes."));
            }
            if matches!(tipo, "bind" | "npipe") && origen.is_empty() {
                error(format!("un montaje de tipo {tipo} necesita un origen."));
            }
        }

        for (seccion, declarados, pestana) in [("secrets", &secretos, "Secretos"), ("configs", &configs, "Configs")] {
            for referencia in hijos(s, seccion) {
                let origen = texto_de(referencia, "source");
                if !declarados.contains(&origen) {
                    error(format!("usa «{origen}», que no está declarado en la pestaña {pestana}."));
                }
            }
        }

        for secreto in s.obtener("build").map(|build| hijos(build, "secrets")).unwrap_or_default() {
            let secreto = secreto.como_texto().unwrap_or_default();
            if !secretos.contains(&secreto) {
                error(format!("la construcción usa el secreto «{secreto}», que no está declarado."));
            }
        }

        for (dependencia, _) in pares(s, "depends_on") {
            if dependencia == nombre {
                error("no puede depender de sí mismo.".into());
            } else if !es_servicio(dependencia) {
                error(format!("depende de «{dependencia}», que no es un servicio del proyecto."));
            }
        }

        for otro in hijos(s, "links").iter().chain(hijos(s, "volumes_from")) {
            let base = otro.como_texto().unwrap_or_default().split(':').next().unwrap_or_default();
            if !es_servicio(base) {
                error(format!("hace referencia a «{base}», que no es un servicio del proyecto."));
            }
        }

        if let Some(servicio) = texto_de(s, "network_mode").strip_prefix("service:")
            && !es_servicio(servicio)
        {
            error(format!("el modo de red usa «{servicio}», que no es un servicio del proyecto."));
        }

        let reservas = s.obtener("deploy").and_then(|d| d.obtener("resources")).and_then(|r| r.obtener("reservations"));
        for dispositivo in reservas.map(|reservas| hijos(reservas, "devices")).unwrap_or_default() {
            if dispositivo.tiene("count") && dispositivo.tiene("device_ids") {
                error("un dispositivo reservado lleva cantidad o IDs de dispositivo, no las dos cosas.".into());
            }
        }

        if let Some(salud) = con_algo(s, "healthcheck")
            && con_algo(salud, "test").is_none()
            && con_algo(salud, "disable").is_none()
        {
            error("la comprobación de salud necesita una prueba.".into());
        }
    }

    // Un recurso externo ya existe: Compose no admite que se lo configure.
    for (seccion, nombre_seccion, externo) in [
        ("networks", "La red", "externa"),
        ("volumes", "El volumen", "externo"),
        ("secrets", "El secreto", "externo"),
        ("configs", "El config", "externo"),
    ] {
        for (nombre, recurso) in pares(modelo, seccion) {
            let es_externo = con_algo(recurso, "external").is_some();
            if es_externo && recurso.mapa().iter().any(|(clave, _)| clave != "external" && clave != "name") {
                errores.push(format!("{nombre_seccion} «{nombre}» es {externo}: solo puede tener además un nombre."));
            }
            if matches!(seccion, "secrets" | "configs") && !es_externo {
                let origenes = ["file", "environment"].iter().filter(|clave| con_algo(recurso, clave).is_some()).count();
                if origenes != 1 {
                    errores.push(format!(
                        "{nombre_seccion} «{nombre}» necesita un archivo{}, o marcarse como externo.",
                        if seccion == "secrets" { " o una variable de entorno" } else { "" }
                    ));
                }
            }
        }
    }

    errores
}

#[cfg(test)]
#[path = "tests_yaml.rs"]
mod tests;
