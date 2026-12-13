//! Recrear un contenedor de `docker run` con otra imagen.

use nucleo::contenedores::Motor;
use nucleo::shell::citar;
use serde_json::Value;

use super::{cierto, lista, nombre_contenedor, pares, suelto, texto};

/// Cuánto se espera tras arrancar el contenedor nuevo antes de mirar si
/// sigue en marcha: uno que falla al arrancar suele caerse enseguida.
pub const ESPERA_ARRANQUE: u64 = 5;

// Salidas del guion de recreación (ver `cmd_recrear`).
/// No se pudo detener: no se tocó nada.
pub const REC_SIN_DETENER: i32 = 10;
/// Falló, y el contenedor anterior quedó como estaba.
pub const REC_RESTAURADO: i32 = 11;
/// Falló, y tampoco se pudo restaurar el anterior.
pub const REC_SIN_RESTAURAR: i32 = 12;

/// El contenedor no se puede recrear sin perder algo importante.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoRecreable(pub String);

/// El `docker create` que hace otro contenedor igual.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Creacion {
    /// Los argumentos de `docker create`.
    pub crear: Vec<String>,
    /// Los argumentos de cada `docker network connect` posterior.
    pub conexiones: Vec<Vec<String>>,
    /// Lo que no se conserva.
    pub avisos: Vec<String>,
}

/// Un número como lo escribe `%g`: seis cifras significativas, sin ceros
/// de más.
pub fn formato_g(numero: f64) -> String {
    if numero == 0.0 {
        return "0".into();
    }
    let cientifica = format!("{numero:.5e}");
    let (mantisa, exponente) = cientifica.split_once('e').unwrap_or((&cientifica, "0"));
    let exponente: i32 = exponente.parse().unwrap_or(0);
    let sin_ceros = |texto: &str| {
        if texto.contains('.') { texto.trim_end_matches('0').trim_end_matches('.').to_string() } else { texto.to_string() }
    };
    if !(-4..6).contains(&exponente) {
        let signo = if exponente < 0 { '-' } else { '+' };
        return format!("{}e{signo}{:02}", sin_ceros(mantisa), exponente.abs());
    }
    sin_ceros(&format!("{numero:.*}", (5 - exponente) as usize))
}

fn segundos(nanos: &Value) -> String {
    format!("{}s", formato_g(nanos.as_f64().unwrap_or(0.0) / 1e9))
}

fn unir(palabras: &[String]) -> String {
    palabras.iter().map(|palabra| citar(palabra)).collect::<Vec<_>>().join(" ")
}

fn textos(valor: &Value, clave: &str) -> Vec<String> {
    lista(valor, clave).iter().map(suelto).collect()
}

fn puerto(del_contenedor: &str, enlace: &Value) -> String {
    let mut ip = texto(enlace, "HostIp").to_string();
    let host = texto(enlace, "HostPort");
    if ip == "0.0.0.0" || ip == "::" {
        ip.clear();
    }
    if ip.contains(':') {
        ip = format!("[{ip}]");
    }
    let mut partes: Vec<&str> = [ip.as_str(), host].into_iter().filter(|parte| !parte.is_empty()).collect();
    if host.is_empty() && !ip.is_empty() {
        partes.push("");
    }
    partes.push(del_contenedor);
    partes.join(":")
}

fn red_args(red: &Value, nombre: &str, id_corto: &str, para_conectar: bool) -> Vec<String> {
    let mut args = Vec::new();
    let ipam = &red["IPAMConfig"];
    for (opcion, clave) in [("--ip", "IPv4Address"), ("--ip6", "IPv6Address")] {
        if cierto(&ipam[clave]) {
            args.extend([opcion.to_string(), suelto(&ipam[clave])]);
        }
    }
    for alias in textos(red, "Aliases") {
        // Docker añade solo el nombre y el ID corto del contenedor.
        if alias != nombre && alias != id_corto {
            args.extend([if para_conectar { "--alias" } else { "--network-alias" }.to_string(), alias]);
        }
    }
    args
}

fn salud(propia: &Value, de_imagen: &Value, avisos: &mut Vec<String>) -> Vec<String> {
    if !cierto(propia) || propia == de_imagen {
        return Vec::new();
    }
    let prueba = textos(propia, "Test");
    let mut args = match prueba.first().map(String::as_str) {
        Some("NONE") => return vec!["--no-healthcheck".into()],
        Some("CMD-SHELL") if prueba.len() == 2 => vec!["--health-cmd".to_string(), prueba[1].clone()],
        Some("CMD") => vec!["--health-cmd".to_string(), unir(&prueba[1..])],
        _ => {
            avisos.push("La comprobación de salud propia del contenedor no se conserva.".into());
            return Vec::new();
        }
    };
    for (opcion, clave) in
        [("--health-interval", "Interval"), ("--health-timeout", "Timeout"), ("--health-start-period", "StartPeriod")]
    {
        if cierto(&propia[clave]) {
            args.extend([opcion.to_string(), segundos(&propia[clave])]);
        }
    }
    if cierto(&propia["Retries"]) {
        args.extend(["--health-retries".to_string(), suelto(&propia["Retries"])]);
    }
    args
}

/// El `docker create` que hace otro contenedor igual con `imagen_nueva`.
///
/// `imagen_vieja` es el inspect de la imagen que usa ahora: lo que el
/// contenedor tiene igual que ella (variables, comando, etiquetas...) vino
/// de la imagen y no se repite, así la imagen nueva pone sus propios
/// valores.
pub fn argumentos_crear(contenedor: &Value, imagen_vieja: Option<&Value>, imagen_nueva: &str) -> Result<Creacion, NoRecreable> {
    let nulo = Value::Null;
    let config = &contenedor["Config"];
    let host = &contenedor["HostConfig"];
    let base = imagen_vieja.map_or(&nulo, |imagen| &imagen["Config"]);
    let nombre = nombre_contenedor(contenedor);
    let id_corto: String = texto(contenedor, "Id").chars().take(12).collect();
    let mut args = vec!["--name".to_string(), nombre.clone()];
    let mut avisos = Vec::new();
    let con = |args: &mut Vec<String>, opcion: &str, valor: String| args.extend([opcion.to_string(), valor]);

    if cierto(&host["AutoRemove"]) {
        return Err(NoRecreable(
            "El contenedor se creó con --rm: al detenerlo, Docker lo borra, así que no se puede recrear de forma segura."
                .into(),
        ));
    }

    // ---- Config
    let modo_red = texto(host, "NetworkMode");
    if cierto(&config["Hostname"]) && texto(config, "Hostname") != id_corto && !modo_red.starts_with("container:") {
        con(&mut args, "--hostname", suelto(&config["Hostname"]));
    }
    if cierto(&config["Domainname"]) {
        con(&mut args, "--domainname", suelto(&config["Domainname"]));
    }
    if cierto(&config["User"]) && texto(config, "User") != texto(base, "User") {
        con(&mut args, "--user", suelto(&config["User"]));
    }
    if cierto(&config["WorkingDir"]) && texto(config, "WorkingDir") != texto(base, "WorkingDir") {
        con(&mut args, "--workdir", suelto(&config["WorkingDir"]));
    }
    let entorno_base = textos(base, "Env");
    for variable in textos(config, "Env") {
        if !entorno_base.contains(&variable) {
            con(&mut args, "--env", variable);
        }
    }
    for (clave, valor) in pares(config, "Labels") {
        if base["Labels"].get(clave) != Some(valor) {
            con(&mut args, "--label", format!("{clave}={}", suelto(valor)));
        }
    }
    for (expuesto, _) in pares(config, "ExposedPorts") {
        if base["ExposedPorts"].get(expuesto).is_none() {
            con(&mut args, "--expose", expuesto.to_string());
        }
    }
    if cierto(&config["Tty"]) {
        args.push("--tty".into());
    }
    if cierto(&config["OpenStdin"]) {
        args.push("--interactive".into());
    }
    if cierto(&config["StopSignal"]) && config["StopSignal"] != base["StopSignal"] {
        con(&mut args, "--stop-signal", suelto(&config["StopSignal"]));
    }
    if !config["StopTimeout"].is_null() {
        con(&mut args, "--stop-timeout", suelto(&config["StopTimeout"]));
    }
    args.extend(salud(&config["Healthcheck"], &base["Healthcheck"], &mut avisos));

    // ---- Almacenamiento: primero lo de -v, después lo de --mount y los
    // volúmenes anónimos, que se montan por su nombre para no perderlos.
    let mut destinos = Vec::new();
    for bind in textos(host, "Binds") {
        if let Some(destino) = bind.split(':').nth(1) {
            destinos.push(destino.to_string());
        }
        con(&mut args, "--volume", bind);
    }
    for montaje in lista(contenedor, "Mounts") {
        let destino = texto(montaje, "Destination");
        if destinos.iter().any(|visto| visto == destino) {
            continue;
        }
        let solo_lectura = if montaje.get("RW").is_none_or(cierto) { "" } else { ":ro" };
        match texto(montaje, "Type") {
            "volume" => con(&mut args, "--volume", format!("{}:{destino}{solo_lectura}", texto(montaje, "Name"))),
            "bind" => con(&mut args, "--volume", format!("{}:{destino}{solo_lectura}", texto(montaje, "Source"))),
            "tmpfs" => {}
            otro => avisos.push(format!("El montaje de tipo {otro} en {destino} no se conserva.")),
        }
    }
    for (destino, opciones) in pares(host, "Tmpfs") {
        let opciones = opciones.as_str().unwrap_or_default();
        con(&mut args, "--tmpfs", if opciones.is_empty() { destino.to_string() } else { format!("{destino}:{opciones}") });
    }
    for origen in textos(host, "VolumesFrom") {
        con(&mut args, "--volumes-from", origen);
    }

    // ---- Puertos
    for (del_contenedor, enlaces) in pares(host, "PortBindings") {
        match enlaces.as_array().filter(|enlaces| !enlaces.is_empty()) {
            Some(enlaces) => enlaces.iter().for_each(|enlace| con(&mut args, "--publish", puerto(del_contenedor, enlace))),
            None => con(&mut args, "--publish", puerto(del_contenedor, &nulo)),
        }
    }
    if cierto(&host["PublishAllPorts"]) {
        args.push("--publish-all".into());
    }

    // ---- Redes: la primera va en create; las demás se conectan después.
    let modo = if modo_red.is_empty() { "default" } else { modo_red };
    let redes = &contenedor["NetworkSettings"];
    let mut conexiones = Vec::new();
    if matches!(modo, "host" | "none") || modo.starts_with("container:") {
        con(&mut args, "--network", modo.to_string());
    } else {
        let principal = if modo == "default" { "bridge" } else { modo };
        let todas = pares(redes, "Networks");
        if principal != "bridge" || todas.len() > 1 {
            con(&mut args, "--network", principal.to_string());
        }
        if let Some((_, red)) = todas.iter().find(|(nombre_red, _)| *nombre_red == principal) {
            args.extend(red_args(red, &nombre, &id_corto, false));
        }
        for (nombre_red, red) in todas {
            if nombre_red != principal {
                let mut conexion = red_args(red, &nombre, &id_corto, true);
                conexion.extend([nombre_red.to_string(), nombre.clone()]);
                conexiones.push(conexion);
            }
        }
    }
    for (opcion, clave) in [("--dns", "Dns"), ("--dns-search", "DnsSearch"), ("--dns-option", "DnsOptions"), ("--add-host", "ExtraHosts")] {
        for valor in textos(host, clave) {
            con(&mut args, opcion, valor);
        }
    }
    if cierto(&host["Links"]) {
        avisos.push("Los enlaces antiguos (--link) no se conservan; use una red propia.".into());
    }

    // ---- Reinicio, seguridad y recursos
    let reinicio = &host["RestartPolicy"];
    if !matches!(texto(reinicio, "Name"), "" | "no") {
        let mut politica = texto(reinicio, "Name").to_string();
        if politica == "on-failure" && cierto(&reinicio["MaximumRetryCount"]) {
            politica += &format!(":{}", suelto(&reinicio["MaximumRetryCount"]));
        }
        con(&mut args, "--restart", politica);
    }
    if cierto(&host["Privileged"]) {
        args.push("--privileged".into());
    }
    for (opcion, clave) in [("--cap-add", "CapAdd"), ("--cap-drop", "CapDrop"), ("--security-opt", "SecurityOpt")] {
        for valor in textos(host, clave) {
            con(&mut args, opcion, valor);
        }
    }
    for dispositivo in lista(host, "Devices") {
        let permisos = match texto(dispositivo, "CgroupPermissions") {
            "" => "rwm",
            permisos => permisos,
        };
        con(
            &mut args,
            "--device",
            format!("{}:{}:{permisos}", texto(dispositivo, "PathOnHost"), texto(dispositivo, "PathInContainer")),
        );
    }
    if cierto(&host["DeviceRequests"]) {
        avisos.push("El acceso a GPU (--gpus) no se conserva.".into());
    }
    for grupo in textos(host, "GroupAdd") {
        con(&mut args, "--group-add", grupo);
    }
    for (clave, valor) in pares(host, "Sysctls") {
        con(&mut args, "--sysctl", format!("{clave}={}", suelto(valor)));
    }
    for limite in lista(host, "Ulimits") {
        con(
            &mut args,
            "--ulimit",
            format!("{}={}:{}", suelto(&limite["Name"]), suelto(&limite["Soft"]), suelto(&limite["Hard"])),
        );
    }
    for (opcion, clave) in [("--pid", "PidMode"), ("--uts", "UTSMode"), ("--userns", "UsernsMode"), ("--cgroup-parent", "CgroupParent")] {
        if cierto(&host[clave]) {
            con(&mut args, opcion, suelto(&host[clave]));
        }
    }
    let ipc = texto(host, "IpcMode");
    if ipc == "host" || ipc.starts_with("container:") {
        con(&mut args, "--ipc", ipc.to_string());
    }
    for (opcion, clave) in [("--init", "Init"), ("--read-only", "ReadonlyRootfs"), ("--oom-kill-disable", "OomKillDisable")] {
        if cierto(&host[clave]) {
            args.push(opcion.into());
        }
    }
    if cierto(&host["Runtime"]) && texto(host, "Runtime") != "runc" {
        con(&mut args, "--runtime", suelto(&host["Runtime"]));
    }
    for (opcion, clave) in [
        ("--memory", "Memory"),
        ("--memory-reservation", "MemoryReservation"),
        ("--cpu-shares", "CpuShares"),
        ("--cpu-period", "CpuPeriod"),
        ("--cpu-quota", "CpuQuota"),
    ] {
        if cierto(&host[clave]) {
            con(&mut args, opcion, suelto(&host[clave]));
        }
    }
    if cierto(&host["MemorySwap"]) && cierto(&host["Memory"]) {
        con(&mut args, "--memory-swap", suelto(&host["MemorySwap"]));
    }
    if cierto(&host["NanoCpus"]) {
        con(&mut args, "--cpus", formato_g(host["NanoCpus"].as_f64().unwrap_or(0.0) / 1e9));
    }
    if cierto(&host["CpusetCpus"]) {
        con(&mut args, "--cpuset-cpus", suelto(&host["CpusetCpus"]));
    }
    if host["PidsLimit"].as_f64().is_some_and(|limite| limite > 0.0) {
        con(&mut args, "--pids-limit", suelto(&host["PidsLimit"]));
    }
    if cierto(&host["ShmSize"]) && host["ShmSize"].as_i64() != Some(64 * 1024 * 1024) {
        con(&mut args, "--shm-size", suelto(&host["ShmSize"]));
    }
    let registro = &host["LogConfig"];
    if cierto(&registro["Type"]) {
        con(&mut args, "--log-driver", suelto(&registro["Type"]));
        for (clave, valor) in pares(registro, "Config") {
            con(&mut args, "--log-opt", format!("{clave}={}", suelto(valor)));
        }
    }

    // ---- Imagen, entrypoint y comando. Si se cambió el entrypoint, Docker
    // olvida el comando de la imagen, así que entonces se pasa siempre.
    let entrypoint = textos(config, "Entrypoint");
    let mut comando = textos(config, "Cmd");
    if entrypoint != textos(base, "Entrypoint") {
        con(&mut args, "--entrypoint", entrypoint.first().cloned().unwrap_or_default());
        comando = entrypoint.iter().skip(1).cloned().chain(comando).collect();
    } else if comando == textos(base, "Cmd") {
        comando.clear();
    }
    args.push(imagen_nueva.to_string());
    args.extend(comando);
    Ok(Creacion { crear: args, conexiones, avisos })
}

/// El nombre que lleva el contenedor anterior mientras se prueba el nuevo.
pub fn nombre_anterior(nombre: &str, segundos: u64) -> String {
    format!("{nombre}-anterior-{segundos}")
}

/// Cambia el contenedor por uno nuevo, volviendo atrás si algo falla.
///
/// Se detiene y se renombra el actual a `anterior`; se crea el nuevo con el
/// nombre original y, si estaba en marcha, se arranca y se comprueba que
/// siga en marcha unos segundos después. Solo entonces se borra el anterior
/// (sin `-v`: sus volúmenes los usa el nuevo). Si algo falla, se borra el
/// nuevo y el anterior recupera su nombre y su estado.
pub fn cmd_recrear(motor: &Motor, nombre: &str, anterior: &str, creacion: &Creacion, arrancar: bool) -> String {
    let (d, n, v) = (citar(&motor.binario), citar(nombre), citar(anterior));
    let volver = if arrancar { format!("{d} start {n} >/dev/null") } else { "true".to_string() };
    let mut lineas = vec![
        "restaurar() {".to_string(),
        "  echo \"Restaurando el contenedor anterior...\"".into(),
        format!("  {d} rm -f {n} >/dev/null 2>&1"),
        format!("  if {d} rename {v} {n} && {volver}; then"),
        "    echo \"El contenedor anterior quedó como estaba.\"".into(),
        format!("    exit {REC_RESTAURADO}"),
        "  fi".into(),
        format!("  echo \"No se pudo restaurar: el contenedor anterior se llama \"{v}"),
        format!("  exit {REC_SIN_RESTAURAR}"),
        "}".into(),
        format!("echo \"Deteniendo el contenedor \"{n}\"...\""),
        format!("{d} stop {n} >/dev/null || exit {REC_SIN_DETENER}"),
        format!("{d} rename {n} {v} || {{ {volver}; exit {REC_SIN_DETENER}; }}"),
        "echo \"Creando el contenedor nuevo...\"".into(),
        format!("{d} create {} >/dev/null || restaurar", unir(&creacion.crear)),
    ];
    for conexion in &creacion.conexiones {
        lineas.push(format!("{d} network connect {} || restaurar", unir(conexion)));
    }
    if arrancar {
        lineas.extend([
            format!("{d} start {n} >/dev/null || restaurar"),
            format!("echo \"Comprobando que siga en marcha ({ESPERA_ARRANQUE} s)...\""),
            format!("sleep {ESPERA_ARRANQUE}"),
            format!("estado=$({d} inspect -f '{{{{.State.Running}}}} {{{{.State.Restarting}}}}' {n})"),
            "[ \"$estado\" = \"true false\" ] || {".into(),
            "  echo \"El contenedor nuevo no se quedó en marcha. Últimas líneas de su registro:\"".into(),
            format!("  {d} logs --tail 30 {n} 2>&1"),
            "  restaurar".into(),
            "}".into(),
        ]);
    }
    lineas.extend([format!("{d} rm {v} >/dev/null && echo \"Contenedor anterior eliminado.\""), "true".into()]);
    format!("sh -c {}", citar(&lineas.join("\n")))
}
