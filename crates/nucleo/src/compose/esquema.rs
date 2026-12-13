//! Descripción de los campos de un archivo Docker Compose.
//!
//! Aquí no hay interfaz: solo tablas. Cada campo dice su clave en el YAML,
//! su etiqueta y de qué tipo es; la interfaz mira el tipo y arma el control
//! que corresponde. Así, cubrir la referencia completa de Compose es
//! escribir tablas y no programar cien controles a mano.
//!
//! Las opciones de un combo pueden ser fijas o salir de una `Fuente`: los
//! servicios, redes o volúmenes del propio proyecto, o lo que ya hay en el
//! servidor. Las fuentes las resuelve la interfaz.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::OnceLock;

/// Devuelve el mensaje de error, o nada si el texto vale.
pub type Validar = fn(&str) -> Option<String>;

/// De dónde salen las opciones que no son fijas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fuente {
    Servicios,
    Redes,
    Volumenes,
    Secretos,
    Configs,
    ModosRed,
    RedesServidor,
    VolumenesServidor,
}

#[derive(Debug, Clone)]
pub struct Campo {
    /// La clave en el YAML; vacía en las pestañas, que no añaden nivel.
    pub clave: &'static str,
    pub etiqueta: &'static str,
    pub requerido: bool,
    pub validar: Option<Validar>,
    pub tipo: Tipo,
}

#[derive(Debug, Clone)]
pub enum Tipo {
    /// Lo que depende del usuario: nombres, rutas, comandos.
    Texto,
    Entero { minimo: Option<i64>, maximo: Option<i64> },
    /// Número con decimales (p. ej. `cpus: 0.5`).
    Decimal { minimo: f64 },
    /// Número más unidad (ms, s, m, h): `30s`.
    Duracion,
    /// Número más unidad (b, k, m, g): `512m`.
    Tamano,
    /// Cuadro combinado; `editable` si admite valores propios. Con
    /// `entero`, «3» se escribe como 3 y «all» se queda como texto. Con
    /// `octal`, permisos como «0440», que Compose quiere como número.
    Opcion { opciones: Vec<&'static str>, fuente: Option<Fuente>, editable: bool, entero: bool, octal: bool },
    /// Casilla; solo escribe `true` si está marcada.
    SiNo,
    /// (por defecto) / Sí / No, para cuando «sin especificar» y «false» no
    /// significan lo mismo.
    Tri,
    /// Lista con casillas.
    Multiple { opciones: Vec<&'static str>, fuente: Option<Fuente> },
    /// Lista de valores sueltos.
    ListaTexto { sugerencias: Vec<&'static str>, fuente: Option<Fuente> },
    /// Pares nombre = valor.
    Mapa {
        claves: Vec<&'static str>,
        etiqueta_clave: &'static str,
        etiqueta_valor: &'static str,
        validar_clave: Option<Validar>,
        validar_valor: Option<Validar>,
    },
    /// Un objeto anidado.
    Grupo(Vec<Campo>),
    /// Lista de objetos. `columnas` son las claves que se ven en la lista
    /// (admiten «a.b»). Con `como_dispositivo` cada elemento se escribe en
    /// el archivo como una cadena `origen:destino:permisos`.
    ListaObjetos { campos: Vec<Campo>, columnas: Vec<&'static str>, elemento: &'static str, como_dispositivo: bool },
    /// Objetos con nombre. `campo_nombre` da la clave del objeto.
    MapaObjetos { campo_nombre: Box<Campo>, campos: Vec<Campo>, columnas: Vec<&'static str>, elemento: &'static str },
    /// Campos del mismo objeto repartidos en pestañas; no añade nivel.
    Pestanas(Vec<(&'static str, Vec<Campo>)>),
    /// El `test` de un healthcheck.
    PruebaSalud,
    /// Imagen más versión: `nginx:1.27`.
    Imagen,
}

pub const UNIDADES_DURACION: [&str; 4] = ["ms", "s", "m", "h"];
pub const UNIDADES_TAMANO: [&str; 4] = ["b", "k", "m", "g"];
pub const TIPOS_PRUEBA: [&str; 3] = ["CMD", "CMD-SHELL", "NONE"];

impl Tipo {
    /// Las unidades de un número con unidad y la que se usa por defecto.
    pub fn unidades(&self) -> Option<(&'static [&'static str], &'static str)> {
        match self {
            Tipo::Duracion => Some((&UNIDADES_DURACION, "s")),
            Tipo::Tamano => Some((&UNIDADES_TAMANO, "m")),
            _ => None,
        }
    }

    pub fn es_coleccion(&self) -> bool {
        matches!(self, Tipo::ListaTexto { .. } | Tipo::Mapa { .. } | Tipo::ListaObjetos { .. } | Tipo::MapaObjetos { .. })
    }
}

// ---- Constructores, para que las tablas se lean como tablas ----

impl Campo {
    pub fn nuevo(clave: &'static str, etiqueta: &'static str, tipo: Tipo) -> Campo {
        Campo { clave, etiqueta, requerido: false, validar: None, tipo }
    }

    pub fn req(mut self) -> Campo {
        self.requerido = true;
        self
    }

    pub fn val(mut self, validar: Validar) -> Campo {
        self.validar = Some(validar);
        self
    }

    pub fn min(mut self, valor: i64) -> Campo {
        match &mut self.tipo {
            Tipo::Entero { minimo, .. } => *minimo = Some(valor),
            Tipo::Decimal { minimo } => *minimo = valor as f64,
            _ => {}
        }
        self
    }

    pub fn max(mut self, valor: i64) -> Campo {
        if let Tipo::Entero { maximo, .. } = &mut self.tipo {
            *maximo = Some(valor);
        }
        self
    }

    pub fn fuente(mut self, nueva: Fuente) -> Campo {
        match &mut self.tipo {
            Tipo::Opcion { fuente, .. } | Tipo::Multiple { fuente, .. } | Tipo::ListaTexto { fuente, .. } => *fuente = Some(nueva),
            _ => {}
        }
        self
    }

    pub fn editable(mut self) -> Campo {
        if let Tipo::Opcion { editable, .. } = &mut self.tipo {
            *editable = true;
        }
        self
    }

    pub fn entero(mut self) -> Campo {
        if let Tipo::Opcion { entero, .. } = &mut self.tipo {
            *entero = true;
        }
        self
    }

    pub fn octal(mut self) -> Campo {
        if let Tipo::Opcion { octal, .. } = &mut self.tipo {
            *octal = true;
        }
        self
    }

    pub fn sugerencias(mut self, lista: &[&'static str]) -> Campo {
        if let Tipo::ListaTexto { sugerencias, .. } = &mut self.tipo {
            *sugerencias = lista.to_vec();
        }
        self
    }

    pub fn claves(mut self, lista: &[&'static str]) -> Campo {
        if let Tipo::Mapa { claves, .. } = &mut self.tipo {
            *claves = lista.to_vec();
        }
        self
    }

    /// Un mapa de hosts: «Host» = «IP».
    pub fn hosts(mut self) -> Campo {
        if let Tipo::Mapa { etiqueta_clave, etiqueta_valor, validar_valor, .. } = &mut self.tipo {
            (*etiqueta_clave, *etiqueta_valor, *validar_valor) = ("Host", "IP", Some(ip as Validar));
        }
        self
    }

    pub fn val_clave(mut self, validar: Validar) -> Campo {
        if let Tipo::Mapa { validar_clave, .. } = &mut self.tipo {
            *validar_clave = Some(validar);
        }
        self
    }

    pub fn como_dispositivo(mut self) -> Campo {
        if let Tipo::ListaObjetos { como_dispositivo, .. } = &mut self.tipo {
            *como_dispositivo = true;
        }
        self
    }
}

pub fn texto(clave: &'static str, etiqueta: &'static str) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Texto)
}

pub fn entero(clave: &'static str, etiqueta: &'static str) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Entero { minimo: None, maximo: None })
}

pub fn decimal(clave: &'static str, etiqueta: &'static str) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Decimal { minimo: 0.0 })
}

pub fn duracion(clave: &'static str, etiqueta: &'static str) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Duracion)
}

pub fn tamano(clave: &'static str, etiqueta: &'static str) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Tamano)
}

pub fn opcion(clave: &'static str, etiqueta: &'static str, opciones: &[&'static str]) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Opcion { opciones: opciones.to_vec(), fuente: None, editable: false, entero: false, octal: false })
}

pub fn si_no(clave: &'static str, etiqueta: &'static str) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::SiNo)
}

pub fn tri(clave: &'static str, etiqueta: &'static str) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Tri)
}

pub fn multiple(clave: &'static str, etiqueta: &'static str, opciones: &[&'static str]) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Multiple { opciones: opciones.to_vec(), fuente: None })
}

pub fn lista_texto(clave: &'static str, etiqueta: &'static str) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::ListaTexto { sugerencias: Vec::new(), fuente: None })
}

pub fn mapa(clave: &'static str, etiqueta: &'static str) -> Campo {
    Campo::nuevo(
        clave,
        etiqueta,
        Tipo::Mapa { claves: Vec::new(), etiqueta_clave: "Nombre", etiqueta_valor: "Valor", validar_clave: None, validar_valor: None },
    )
}

pub fn grupo(clave: &'static str, etiqueta: &'static str, campos: Vec<Campo>) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::Grupo(campos))
}

pub fn lista_objetos(
    clave: &'static str,
    etiqueta: &'static str,
    campos: Vec<Campo>,
    columnas: &[&'static str],
    elemento: &'static str,
) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::ListaObjetos { campos, columnas: columnas.to_vec(), elemento, como_dispositivo: false })
}

pub fn mapa_objetos(
    clave: &'static str,
    etiqueta: &'static str,
    campo_nombre: Campo,
    campos: Vec<Campo>,
    columnas: &[&'static str],
    elemento: &'static str,
) -> Campo {
    Campo::nuevo(clave, etiqueta, Tipo::MapaObjetos { campo_nombre: Box::new(campo_nombre), campos, columnas: columnas.to_vec(), elemento })
}

pub fn pestanas(paginas: Vec<(&'static str, Vec<Campo>)>) -> Campo {
    Campo::nuevo("", "", Tipo::Pestanas(paginas))
}

// ---- Validaciones ----

fn con(letras: &str, primera: fn(char) -> bool, resto: fn(char) -> bool) -> bool {
    let mut letras = letras.chars();
    letras.next().is_some_and(primera) && letras.all(resto)
}

pub fn nombre_proyecto(texto: &str) -> Option<String> {
    let minuscula = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    (!con(texto, minuscula, |c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')).then(|| {
        "Solo minúsculas, dígitos, guiones y guiones bajos, empezando por una letra o un dígito.".to_string()
    })
}

pub fn nombre_servicio(texto: &str) -> Option<String> {
    (!con(texto, |c| c.is_ascii_alphanumeric(), |c| c.is_ascii_alphanumeric() || "_.-".contains(c))).then(|| {
        "Solo letras, dígitos, puntos, guiones y guiones bajos, empezando por una letra o un dígito.".to_string()
    })
}

pub fn nombre_recurso(texto: &str) -> Option<String> {
    nombre_servicio(texto)
}

pub fn nombre_variable(texto: &str) -> Option<String> {
    (!con(texto, |c| c.is_ascii_alphabetic() || c == '_', |c| c.is_ascii_alphanumeric() || "_.-".contains(c))).then(|| {
        "Debe empezar por una letra o guion bajo y contener solo letras, dígitos, puntos, guiones y guiones bajos."
            .to_string()
    })
}

pub fn mac(texto: &str) -> Option<String> {
    let bytes = texto.as_bytes();
    let bien = bytes.len() == 17
        && bytes.iter().enumerate().all(|(i, byte)| if i % 3 == 2 { matches!(byte, b':' | b'-') } else { byte.is_ascii_hexdigit() });
    (!bien).then(|| "No es una dirección MAC válida (p. ej. 02:42:ac:11:00:02).".to_string())
}

pub fn ruta_absoluta(texto: &str) -> Option<String> {
    (!texto.starts_with('/')).then(|| "Debe ser una ruta absoluta (empezar por /).".to_string())
}

pub fn ip(texto: &str) -> Option<String> {
    texto.parse::<IpAddr>().is_err().then(|| "No es una dirección IP válida.".to_string())
}

pub fn ipv4(texto: &str) -> Option<String> {
    texto.parse::<Ipv4Addr>().is_err().then(|| "No es una dirección IPv4 válida.".to_string())
}

pub fn ipv6(texto: &str) -> Option<String> {
    texto.parse::<Ipv6Addr>().is_err().then(|| "No es una dirección IPv6 válida.".to_string())
}

pub fn cidr(texto: &str) -> Option<String> {
    let invalida = || Some("No es una subred válida (p. ej. 172.28.0.0/16).".to_string());
    let (direccion, prefijo) = match texto.split_once('/') {
        Some((direccion, prefijo)) => (direccion, Some(prefijo)),
        None => (texto, None),
    };
    let Ok(direccion) = direccion.parse::<IpAddr>() else {
        return invalida();
    };
    let Some(prefijo) = prefijo else {
        return Some("Falta el prefijo de la subred (p. ej. /16).".to_string());
    };
    let maximo = if direccion.is_ipv4() { 32 } else { 128 };
    let bien = !prefijo.is_empty()
        && prefijo.bytes().all(|byte| byte.is_ascii_digit())
        && prefijo.parse::<u32>().is_ok_and(|bits| bits <= maximo);
    if bien { None } else { invalida() }
}

fn numero_de_puerto(texto: &str) -> Option<u32> {
    let bien = !texto.is_empty() && texto.bytes().all(|byte| byte.is_ascii_digit());
    texto.parse::<u32>().ok().filter(|numero| bien && (1..=65535).contains(numero))
}

pub fn puerto(texto: &str) -> Option<String> {
    numero_de_puerto(texto).is_none().then(|| "El puerto debe ser un número entre 1 y 65535.".to_string())
}

pub fn puerto_o_rango(texto: &str) -> Option<String> {
    let partes: Vec<&str> = texto.split('-').collect();
    if partes.len() > 2 {
        return Some("Escriba un puerto (8080) o un rango (8000-8010).".to_string());
    }
    if let Some(error) = partes.iter().find_map(|parte| puerto(parte)) {
        return Some(error);
    }
    if partes.len() == 2 && numero_de_puerto(partes[0]) > numero_de_puerto(partes[1]) {
        return Some("El rango de puertos está al revés.".to_string());
    }
    None
}

/// Un puerto o rango, con protocolo opcional: `3000`, `3000-3005/udp`.
pub fn expose(texto: &str) -> Option<String> {
    let (base, protocolo) = texto.split_once('/').unwrap_or((texto, ""));
    if !protocolo.is_empty() && !matches!(protocolo, "tcp" | "udp" | "sctp") {
        return Some("El protocolo debe ser tcp, udp o sctp.".to_string());
    }
    puerto_o_rango(base)
}

// ---- Listas de opciones ----

const CAPACIDADES: [&str; 42] = [
    "ALL", "AUDIT_CONTROL", "AUDIT_READ", "AUDIT_WRITE", "BLOCK_SUSPEND", "BPF", "CHECKPOINT_RESTORE", "CHOWN",
    "DAC_OVERRIDE", "DAC_READ_SEARCH", "FOWNER", "FSETID", "IPC_LOCK", "IPC_OWNER", "KILL", "LEASE", "LINUX_IMMUTABLE",
    "MAC_ADMIN", "MAC_OVERRIDE", "MKNOD", "NET_ADMIN", "NET_BIND_SERVICE", "NET_BROADCAST", "NET_RAW", "PERFMON",
    "SETFCAP", "SETGID", "SETPCAP", "SETUID", "SYS_ADMIN", "SYS_BOOT", "SYS_CHROOT", "SYS_MODULE", "SYS_NICE",
    "SYS_PACCT", "SYS_PTRACE", "SYS_RAWIO", "SYS_RESOURCE", "SYS_TIME", "SYS_TTY_CONFIG", "SYSLOG", "WAKE_ALARM",
];

const SENALES: [&str; 9] = ["SIGTERM", "SIGINT", "SIGQUIT", "SIGKILL", "SIGHUP", "SIGUSR1", "SIGUSR2", "SIGWINCH", "SIGSTOP"];

const PLATAFORMAS: [&str; 9] = [
    "linux/amd64", "linux/arm64", "linux/arm/v7", "linux/arm/v6", "linux/386", "linux/ppc64le", "linux/s390x",
    "linux/riscv64", "windows/amd64",
];

const DRIVERS_LOG: [&str; 11] =
    ["json-file", "local", "syslog", "journald", "gelf", "fluentd", "awslogs", "splunk", "etwlogs", "gcplogs", "none"];

const OPCIONES_LOG: [&str; 15] = [
    "max-size", "max-file", "compress", "mode", "max-buffer-size", "tag", "labels", "env", "env-regex",
    "syslog-address", "syslog-facility", "gelf-address", "fluentd-address", "awslogs-region", "awslogs-group",
];

const ULIMITS: [&str; 16] = [
    "nofile", "nproc", "core", "memlock", "stack", "cpu", "fsize", "locks", "msgqueue", "nice", "rtprio", "sigpending",
    "as", "data", "rss", "rttime",
];

const SYSCTLS: [&str; 9] = [
    "net.core.somaxconn", "net.ipv4.ip_forward", "net.ipv4.tcp_syncookies", "net.ipv4.ip_unprivileged_port_start",
    "net.ipv4.ip_local_port_range", "net.ipv4.tcp_keepalive_time", "net.ipv6.conf.all.disable_ipv6", "kernel.shmmax",
    "kernel.msgmax",
];

const SECURITY_OPT: [&str; 6] = [
    "no-new-privileges:true", "apparmor=unconfined", "seccomp=unconfined", "label=disable",
    "label=type:svirt_apache_t", "systempaths=unconfined",
];

const DNS_OPT: [&str; 10] = [
    "ndots:1", "ndots:5", "timeout:2", "attempts:3", "rotate", "edns0", "use-vc", "single-request",
    "single-request-reopen", "no-tld-query",
];

const DRIVERS_RED: [&str; 6] = ["bridge", "overlay", "host", "none", "macvlan", "ipvlan"];

const OPCIONES_RED: [&str; 8] = [
    "com.docker.network.bridge.name", "com.docker.network.bridge.enable_icc",
    "com.docker.network.bridge.enable_ip_masquerade", "com.docker.network.bridge.host_binding_ipv4",
    "com.docker.network.driver.mtu", "parent", "ipvlan_mode", "macvlan_mode",
];

const OPCIONES_VOLUMEN: [&str; 3] = ["type", "o", "device"];

const PERMISOS: [&str; 7] = ["0400", "0440", "0444", "0600", "0640", "0644", "0755"];

// ---- Servicio ----

fn actualizacion(clave: &'static str, etiqueta: &'static str, acciones: &[&'static str]) -> Campo {
    grupo(clave, etiqueta, vec![
        entero("parallelism", "Contenedores a la vez").min(0),
        duracion("delay", "Espera entre lotes"),
        opcion("failure_action", "Si falla", acciones),
        duracion("monitor", "Tiempo de vigilancia"),
        decimal("max_failure_ratio", "Proporción de fallos tolerada"),
        opcion("order", "Orden", &["stop-first", "start-first"]),
    ])
}

fn recursos(clave: &'static str, etiqueta: &'static str, reservas: bool) -> Campo {
    let mut campos = vec![decimal("cpus", "CPU"), tamano("memory", "Memoria")];
    if !reservas {
        // Compose solo admite pids en los límites.
        campos.push(entero("pids", "Máximo de procesos").min(-1));
    } else {
        campos.push(lista_objetos(
            "devices",
            "Dispositivos (GPU…)",
            vec![
                multiple("capabilities", "Capacidades", &["gpu", "compute", "utility", "graphics", "video", "display", "compat32"])
                    .req(),
                opcion("driver", "Driver", &["nvidia"]).editable(),
                opcion("count", "Cantidad", &["all", "1", "2", "4"]).editable().entero(),
                lista_texto("device_ids", "IDs de dispositivo"),
                mapa("options", "Opciones del driver"),
            ],
            &["capabilities", "driver", "count"],
            "dispositivo",
        ));
    }
    grupo(clave, etiqueta, campos)
}

fn pagina_imagen() -> (&'static str, Vec<Campo>) {
    ("Imagen y build", vec![
        Campo::nuevo("image", "Imagen", Tipo::Imagen),
        opcion("pull_policy", "Política de descarga", &["always", "never", "missing", "build", "daily", "weekly"]),
        grupo("build", "Construcción", vec![
            texto("context", "Contexto"),
            texto("dockerfile", "Dockerfile"),
            mapa("args", "Argumentos").val_clave(nombre_variable),
            texto("target", "Etapa objetivo"),
            lista_texto("cache_from", "Caché desde"),
            lista_texto("cache_to", "Caché hacia"),
            mapa("labels", "Etiquetas"),
            opcion("network", "Red durante la construcción", &["default", "host", "none"]).editable(),
            multiple("platforms", "Plataformas", &PLATAFORMAS),
            multiple("secrets", "Secretos", &[]).fuente(Fuente::Secretos),
            lista_texto("ssh", "SSH").sugerencias(&["default"]),
            tamano("shm_size", "Memoria compartida"),
            mapa("extra_hosts", "Hosts adicionales").hosts(),
            lista_texto("tags", "Etiquetas de imagen"),
            si_no("no_cache", "Sin caché"),
            si_no("pull", "Descargar siempre la imagen base"),
        ]),
    ])
}

fn pagina_ejecucion() -> (&'static str, Vec<Campo>) {
    ("Ejecución", vec![
        texto("command", "Comando"),
        texto("entrypoint", "Punto de entrada"),
        texto("working_dir", "Directorio de trabajo").val(ruta_absoluta),
        texto("user", "Usuario"),
        texto("hostname", "Nombre del host"),
        texto("domainname", "Dominio"),
        texto("mac_address", "Dirección MAC").val(mac),
        opcion("platform", "Plataforma", &PLATAFORMAS),
        si_no("init", "Usar un proceso init"),
        si_no("tty", "Asignar terminal"),
        si_no("stdin_open", "Mantener la entrada abierta"),
        si_no("privileged", "Privilegiado"),
        si_no("read_only", "Sistema de archivos de solo lectura"),
        opcion("stop_signal", "Señal para detener", &SENALES),
        duracion("stop_grace_period", "Espera antes de forzar la detención"),
        opcion("pid", "Espacio de procesos", &["host"]).editable(),
        opcion("ipc", "Espacio IPC", &["host", "private", "shareable", "none"]).editable(),
        opcion("uts", "Espacio UTS", &["host"]),
    ])
}

fn pagina_variables() -> (&'static str, Vec<Campo>) {
    ("Variables", vec![
        mapa("environment", "Variables de entorno").val_clave(nombre_variable),
        lista_texto("env_file", "Archivos de variables").sugerencias(&[".env"]),
        mapa("labels", "Etiquetas"),
        mapa("annotations", "Anotaciones"),
    ])
}

fn pagina_redes() -> (&'static str, Vec<Campo>) {
    ("Redes", vec![
        lista_objetos(
            "ports",
            "Puertos",
            vec![
                entero("target", "Puerto del contenedor").min(1).max(65535).req(),
                texto("published", "Puerto publicado en el host").val(puerto_o_rango),
                texto("host_ip", "IP del host").val(ip),
                opcion("protocol", "Protocolo", &["tcp", "udp", "sctp"]),
                opcion("mode", "Modo", &["host", "ingress"]),
                opcion("app_protocol", "Protocolo de aplicación", &["http", "https", "http2", "grpc", "tcp"]).editable(),
                texto("name", "Nombre"),
            ],
            &["published", "target", "protocol", "host_ip"],
            "puerto",
        ),
        lista_texto("expose", "Puertos expuestos (solo entre contenedores)").val(expose),
        mapa_objetos(
            "networks",
            "Redes del servicio",
            opcion("_nombre", "Red", &[]).fuente(Fuente::Redes).editable().req().val(nombre_recurso),
            vec![
                lista_texto("aliases", "Alias").val(nombre_servicio),
                texto("ipv4_address", "Dirección IPv4").val(ipv4),
                texto("ipv6_address", "Dirección IPv6").val(ipv6),
                entero("priority", "Prioridad"),
                texto("mac_address", "Dirección MAC").val(mac),
            ],
            &["aliases", "ipv4_address"],
            "red",
        ),
        opcion("network_mode", "Modo de red", &[]).fuente(Fuente::ModosRed).editable(),
        lista_texto("dns", "Servidores DNS").sugerencias(&["1.1.1.1", "8.8.8.8"]).val(ip),
        lista_texto("dns_search", "Dominios de búsqueda DNS"),
        lista_texto("dns_opt", "Opciones DNS").sugerencias(&DNS_OPT),
        mapa("extra_hosts", "Hosts adicionales").hosts(),
        lista_texto("links", "Enlaces (heredado)").fuente(Fuente::Servicios),
        lista_texto("external_links", "Enlaces externos"),
    ])
}

fn pagina_almacenamiento() -> (&'static str, Vec<Campo>) {
    ("Almacenamiento", vec![
        lista_objetos(
            "volumes",
            "Volúmenes y montajes",
            vec![
                opcion("type", "Tipo", &["volume", "bind", "tmpfs", "npipe", "cluster", "image"]).req(),
                opcion("source", "Origen", &[]).fuente(Fuente::Volumenes).editable(),
                texto("target", "Ruta en el contenedor").req().val(ruta_absoluta),
                si_no("read_only", "Solo lectura"),
                opcion("consistency", "Consistencia", &["consistent", "cached", "delegated"]),
                grupo("bind", "Opciones de bind", vec![
                    opcion("propagation", "Propagación", &["rprivate", "private", "rshared", "shared", "rslave", "slave"]),
                    tri("create_host_path", "Crear la ruta en el host"),
                    opcion("selinux", "Etiqueta SELinux", &["z", "Z"]),
                ]),
                grupo("volume", "Opciones de volumen", vec![
                    si_no("nocopy", "No copiar el contenido de la imagen"),
                    texto("subpath", "Subruta"),
                ]),
                grupo("tmpfs", "Opciones de tmpfs", vec![
                    tamano("size", "Tamaño"),
                    opcion("mode", "Permisos", &["1777", "0755", "0700"]).editable().octal(),
                ]),
            ],
            &["type", "source", "target", "read_only"],
            "montaje",
        ),
        lista_texto("volumes_from", "Volúmenes de otro servicio").fuente(Fuente::Servicios),
        lista_texto("tmpfs", "Montajes tmpfs").val(ruta_absoluta),
        mapa("storage_opt", "Opciones de almacenamiento").claves(&["size"]),
    ])
}

fn pagina_dependencias() -> (&'static str, Vec<Campo>) {
    ("Dependencias", vec![
        mapa_objetos(
            "depends_on",
            "Depende de",
            opcion("_nombre", "Servicio", &[]).fuente(Fuente::Servicios).editable().req().val(nombre_servicio),
            vec![
                opcion("condition", "Condición", &["service_started", "service_healthy", "service_completed_successfully"])
                    .req(),
                si_no("restart", "Reiniciar si se reinicia la dependencia"),
                tri("required", "Obligatoria"),
            ],
            &["condition", "restart"],
            "dependencia",
        ),
        opcion("restart", "Reinicio", &["no", "always", "on-failure", "unless-stopped"]).editable(),
        grupo("healthcheck", "Comprobación de salud", vec![
            Campo::nuevo("test", "Prueba", Tipo::PruebaSalud),
            duracion("interval", "Intervalo"),
            duracion("timeout", "Tiempo máximo"),
            entero("retries", "Reintentos").min(0),
            duracion("start_period", "Periodo de arranque"),
            duracion("start_interval", "Intervalo durante el arranque"),
            si_no("disable", "Desactivar"),
        ]),
    ])
}

fn pagina_seguridad() -> (&'static str, Vec<Campo>) {
    ("Seguridad", vec![
        multiple("cap_add", "Añadir capacidades", &CAPACIDADES),
        multiple("cap_drop", "Quitar capacidades", &CAPACIDADES),
        lista_texto("security_opt", "Opciones de seguridad").sugerencias(&SECURITY_OPT),
        opcion("userns_mode", "Espacio de usuarios", &["host"]),
        lista_texto("group_add", "Grupos adicionales"),
        lista_objetos(
            "devices",
            "Dispositivos",
            vec![
                texto("source", "Dispositivo del host").req().val(ruta_absoluta),
                texto("target", "Ruta en el contenedor").val(ruta_absoluta),
                opcion("permissions", "Permisos", &["rwm", "rw", "r"]),
            ],
            &["source", "target", "permissions"],
            "dispositivo",
        )
        .como_dispositivo(),
        lista_texto("device_cgroup_rules", "Reglas de cgroup").sugerencias(&["c 1:3 mr", "a *:* rwm"]),
    ])
}

fn pagina_recursos() -> (&'static str, Vec<Campo>) {
    let mut disco = vec![
        entero("weight", "Peso (10-1000)").min(10).max(1000),
        lista_objetos(
            "weight_device",
            "Peso por dispositivo",
            vec![
                texto("path", "Dispositivo").req().val(ruta_absoluta),
                entero("weight", "Peso (10-1000)").min(10).max(1000).req(),
            ],
            &["path", "weight"],
            "dispositivo",
        ),
    ];
    for (clave, etiqueta) in [
        ("device_read_bps", "Lectura (bytes/s, p. ej. 20mb)"),
        ("device_write_bps", "Escritura (bytes/s, p. ej. 20mb)"),
        ("device_read_iops", "Lectura (operaciones/s)"),
        ("device_write_iops", "Escritura (operaciones/s)"),
    ] {
        disco.push(lista_objetos(
            clave,
            etiqueta,
            vec![texto("path", "Dispositivo").req().val(ruta_absoluta), texto("rate", "Límite").req()],
            &["path", "rate"],
            "dispositivo",
        ));
    }
    ("Recursos", vec![
        grupo("deploy", "Despliegue", vec![
            entero("replicas", "Réplicas").min(0),
            opcion("mode", "Modo", &["replicated", "global", "replicated-job", "global-job"]),
            opcion("endpoint_mode", "Modo de acceso", &["vip", "dnsrr"]),
            mapa("labels", "Etiquetas"),
            grupo("resources", "Recursos", vec![recursos("limits", "Límites", false), recursos("reservations", "Reservas", true)]),
            grupo("restart_policy", "Política de reinicio", vec![
                opcion("condition", "Condición", &["none", "on-failure", "any"]),
                duracion("delay", "Espera"),
                entero("max_attempts", "Máximo de intentos").min(0),
                duracion("window", "Ventana"),
            ]),
            grupo("placement", "Ubicación", vec![
                lista_texto("constraints", "Restricciones").sugerencias(&["node.role==manager", "node.role==worker"]),
                lista_objetos("preferences", "Preferencias", vec![texto("spread", "Repartir según").req()], &["spread"], "preferencia"),
                entero("max_replicas_per_node", "Máximo de réplicas por nodo").min(1),
            ]),
            actualizacion("update_config", "Actualización", &["continue", "rollback", "pause"]),
            actualizacion("rollback_config", "Reversión", &["continue", "pause"]),
        ]),
        tamano("mem_limit", "Límite de memoria"),
        tamano("mem_reservation", "Reserva de memoria"),
        tamano("memswap_limit", "Límite de memoria más swap"),
        entero("mem_swappiness", "Uso de swap (0-100)").min(0).max(100),
        decimal("cpus", "CPU"),
        entero("cpu_shares", "Peso de CPU").min(2),
        entero("cpu_quota", "Cuota de CPU (µs)").min(1000),
        entero("cpu_period", "Periodo de CPU (µs)").min(1000),
        texto("cpuset", "CPU permitidas (p. ej. 0-3)"),
        si_no("oom_kill_disable", "No matar por falta de memoria"),
        entero("oom_score_adj", "Ajuste de prioridad OOM").min(-1000).max(1000),
        entero("pids_limit", "Máximo de procesos").min(-1),
        mapa_objetos(
            "ulimits",
            "Límites del sistema",
            opcion("_nombre", "Límite", &ULIMITS).editable().req(),
            vec![entero("soft", "Suave").min(-1).req(), entero("hard", "Duro").min(-1).req()],
            &["soft", "hard"],
            "límite",
        ),
        tamano("shm_size", "Memoria compartida"),
        grupo("blkio_config", "Entrada/salida de disco", disco),
    ])
}

fn pagina_logging() -> (&'static str, Vec<Campo>) {
    ("Logging", vec![grupo("logging", "Registro", vec![
        opcion("driver", "Driver", &DRIVERS_LOG),
        mapa("options", "Opciones").claves(&OPCIONES_LOG),
    ])])
}

/// Los secretos o configs que usa el servicio.
fn referencias(clave: &'static str, etiqueta: &'static str, fuente: Fuente) -> Campo {
    lista_objetos(
        clave,
        etiqueta,
        vec![
            opcion("source", "Nombre", &[]).fuente(fuente).editable().req().val(nombre_recurso),
            texto("target", "Destino en el contenedor"),
            texto("uid", "UID"),
            texto("gid", "GID"),
            opcion("mode", "Permisos", &PERMISOS).editable().octal(),
        ],
        &["source", "target", "mode"],
        "referencia",
    )
}

fn pagina_otros() -> (&'static str, Vec<Campo>) {
    ("Otros", vec![
        texto("container_name", "Nombre del contenedor").val(nombre_servicio),
        lista_texto("profiles", "Perfiles").val(nombre_servicio),
        mapa("sysctls", "Parámetros del kernel").claves(&SYSCTLS),
        referencias("secrets", "Secretos", Fuente::Secretos),
        referencias("configs", "Configs", Fuente::Configs),
        opcion("isolation", "Aislamiento", &["default", "process", "hyperv"]),
        opcion("runtime", "Runtime", &["runc", "crun", "runsc", "kata", "nvidia"]).editable(),
        entero("scale", "Escala").min(0),
        grupo("credential_spec", "Credenciales (solo Windows)", vec![
            texto("file", "Archivo"),
            texto("registry", "Registro"),
            texto("config", "Config"),
        ]),
        grupo("develop", "Desarrollo (watch)", vec![lista_objetos(
            "watch",
            "Vigilar cambios",
            vec![
                opcion("action", "Acción", &["sync", "rebuild", "restart", "sync+restart", "sync+exec"]).req(),
                texto("path", "Ruta en el host").req(),
                texto("target", "Ruta en el contenedor"),
                lista_texto("ignore", "Ignorar"),
                si_no("initial_sync", "Sincronizar al empezar"),
            ],
            &["action", "path", "target"],
            "regla",
        )]),
        grupo("extends", "Extender otro servicio", vec![
            texto("file", "Archivo"),
            opcion("service", "Servicio", &[]).fuente(Fuente::Servicios).editable(),
        ]),
    ])
}

fn servicio() -> Campo {
    pestanas(vec![
        pagina_imagen(),
        pagina_ejecucion(),
        pagina_variables(),
        pagina_redes(),
        pagina_almacenamiento(),
        pagina_dependencias(),
        pagina_seguridad(),
        pagina_recursos(),
        pagina_logging(),
        pagina_otros(),
    ])
}

// ---- Nivel raíz ----

fn red() -> Vec<Campo> {
    vec![
        opcion("driver", "Driver", &DRIVERS_RED).editable(),
        mapa("driver_opts", "Opciones del driver").claves(&OPCIONES_RED),
        grupo("ipam", "Direcciones IP", vec![
            opcion("driver", "Driver", &["default"]).editable(),
            lista_objetos(
                "config",
                "Subredes",
                vec![
                    texto("subnet", "Subred").req().val(cidr),
                    texto("gateway", "Puerta de enlace").val(ip),
                    texto("ip_range", "Rango de IP").val(cidr),
                    mapa("aux_addresses", "Direcciones reservadas").hosts(),
                ],
                &["subnet", "gateway", "ip_range"],
                "subred",
            ),
        ]),
        tri("external", "Externa (ya existe en el servidor)"),
        si_no("internal", "Interna (sin salida al exterior)"),
        tri("attachable", "Conectable"),
        tri("enable_ipv6", "Habilitar IPv6"),
        mapa("labels", "Etiquetas"),
        opcion("name", "Nombre real en Docker", &[]).fuente(Fuente::RedesServidor).editable().val(nombre_recurso),
    ]
}

fn volumen() -> Vec<Campo> {
    vec![
        opcion("driver", "Driver", &["local"]).editable(),
        mapa("driver_opts", "Opciones del driver").claves(&OPCIONES_VOLUMEN),
        tri("external", "Externo (ya existe en el servidor)"),
        mapa("labels", "Etiquetas"),
        opcion("name", "Nombre real en Docker", &[]).fuente(Fuente::VolumenesServidor).editable().val(nombre_recurso),
    ]
}

fn config() -> Vec<Campo> {
    vec![
        texto("file", "Archivo"),
        tri("external", "Externo (ya existe en el servidor)"),
        texto("name", "Nombre real en Docker").val(nombre_recurso),
        mapa("labels", "Etiquetas"),
    ]
}

fn secreto() -> Vec<Campo> {
    let mut campos = config();
    campos.insert(1, texto("environment", "Variable de entorno").val(nombre_variable));
    campos
}

fn recursos_raiz(clave: &'static str, etiqueta: &'static str, campos: Vec<Campo>, elemento: &'static str) -> Campo {
    let columnas: &[&str] =
        if campos.iter().any(|campo| campo.clave == "driver") { &["driver", "external"] } else { &["file", "external"] };
    mapa_objetos(clave, etiqueta, texto("_nombre", "Nombre").req().val(nombre_recurso), campos, columnas, elemento)
}

/// El esquema entero de un proyecto.
pub fn proyecto() -> &'static Campo {
    static PROYECTO: OnceLock<Campo> = OnceLock::new();
    PROYECTO.get_or_init(|| {
        pestanas(vec![
            ("Proyecto", vec![
                texto("name", "Nombre del proyecto").req().val(nombre_proyecto),
                lista_objetos(
                    "include",
                    "Incluir otros archivos Compose",
                    vec![
                        texto("path", "Archivo").req(),
                        texto("project_directory", "Directorio del proyecto"),
                        texto("env_file", "Archivo de variables"),
                    ],
                    &["path", "project_directory"],
                    "archivo",
                ),
            ]),
            ("Servicios", vec![
                mapa_objetos(
                    "services",
                    "Servicios",
                    texto("_nombre", "Nombre del servicio").req().val(nombre_servicio),
                    vec![servicio()],
                    &["image", "build.context", "restart"],
                    "servicio",
                )
                .req(),
            ]),
            ("Redes", vec![recursos_raiz("networks", "Redes", red(), "red")]),
            ("Volúmenes", vec![recursos_raiz("volumes", "Volúmenes", volumen(), "volumen")]),
            ("Configs", vec![recursos_raiz("configs", "Configs", config(), "config")]),
            ("Secretos", vec![recursos_raiz("secrets", "Secretos", secreto(), "secreto")]),
        ])
    })
}

#[cfg(test)]
#[path = "tests_esquema.rs"]
mod tests;
