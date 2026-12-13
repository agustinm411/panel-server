//! Operaciones largas en segundo plano, con su salida en vivo.
//!
//! Instalar un paquete puede tardar minutos. La operación corre en un hilo
//! propio; quien la pide recibe la tarea enseguida y se entera de cada
//! novedad (una línea de salida, un cambio de avance, el final) por el aviso
//! que entregó al crear el gestor.
//!
//! La tarea no depende de la pantalla que la lanzó: si se cambia de sección,
//! sigue corriendo, y al volver se retoma con [`Tareas::del_grupo`].
//!
//! Cada tarea pertenece a un grupo ("paquetes", por ejemplo). En un grupo
//! corre una sola tarea a la vez.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::cancelacion::Cancelacion;

/// Las líneas se guardan hasta este tope; las más viejas se descartan. Es de
/// sobra para seguir una instalación y para leer por qué falló.
pub const MAXIMO_LINEAS: usize = 5000;

/// Segundos que se conserva una tarea terminada, para poder leer su
/// resultado al volver a la pantalla que la lanzó.
pub const CONSERVAR_TERMINADA: u64 = 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    Corriendo,
    Terminada,
    Fallida,
    Cancelada,
}

/// Por qué no terminó bien el trabajo de una tarea.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorTarea {
    /// El usuario la canceló.
    Cancelada(String),
    /// Se cortó la conexión con el servidor.
    ConexionPerdida(String),
    Otro(String),
}

/// Avance que la tarea informa por su cuenta, aparte de las líneas.
#[derive(Debug, Clone, PartialEq)]
pub struct Progreso {
    pub porcentaje: Option<f64>,
    pub detalle: String,
}

/// Ya hay una tarea en curso en ese grupo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TareaOcupada {
    pub titulo: String,
}

impl fmt::Display for TareaOcupada {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Hay una operación en curso: {}", self.titulo)
    }
}

impl std::error::Error for TareaOcupada {}

type Aviso = Arc<dyn Fn(u64) + Send + Sync>;

struct Interno {
    estado: Estado,
    resultado: Option<Value>,
    progreso: Option<Progreso>,
    error: Option<String>,
    conexion_perdida: bool,
    terminada_en: Option<Instant>,
    /// Número de la primera línea que sigue guardada y de la próxima.
    primera: usize,
    siguiente: usize,
    lineas: VecDeque<String>,
}

pub struct Tarea {
    id: u64,
    grupo: String,
    titulo: String,
    cancelacion: Option<Cancelacion>,
    creada: Instant,
    avisar: Aviso,
    interno: Mutex<Interno>,
}

impl Tarea {
    fn interno(&self) -> MutexGuard<'_, Interno> {
        // Un pánico con el candado tomado no puede dejar la tarea ilegible.
        self.interno.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn grupo(&self) -> &str {
        &self.grupo
    }

    pub fn titulo(&self) -> &str {
        &self.titulo
    }

    pub fn estado(&self) -> Estado {
        self.interno().estado
    }

    /// Se puede cancelar ahora: admite cancelación y sigue corriendo.
    pub fn cancelable(&self) -> bool {
        self.cancelacion.is_some() && self.estado() == Estado::Corriendo
    }

    /// El pedido de cancelación que el trabajo tiene que mirar.
    pub fn cancelacion(&self) -> Option<Cancelacion> {
        self.cancelacion.clone()
    }

    pub fn cancelar(&self) {
        if let Some(cancelacion) = &self.cancelacion {
            cancelacion.cancelar();
        }
    }

    /// Anota una línea de salida. Se llama desde el hilo de la tarea.
    pub fn agregar(&self, linea: &str) {
        {
            let mut interno = self.interno();
            if interno.lineas.len() == MAXIMO_LINEAS {
                interno.lineas.pop_front();
                interno.primera += 1;
            }
            interno.lineas.push_back(linea.to_string());
            interno.siguiente += 1;
        }
        (self.avisar)(self.id);
    }

    pub fn fijar_progreso(&self, progreso: Progreso) {
        self.interno().progreso = Some(progreso);
        (self.avisar)(self.id);
    }

    pub fn progreso(&self) -> Option<Progreso> {
        self.interno().progreso.clone()
    }

    /// Las líneas nuevas a partir de `desde`, y el número de la siguiente.
    pub fn lineas_desde(&self, desde: usize) -> (Vec<String>, usize) {
        let interno = self.interno();
        let saltar = desde.max(interno.primera) - interno.primera;
        (interno.lineas.iter().skip(saltar).cloned().collect(), interno.siguiente)
    }

    pub fn resultado(&self) -> Option<Value> {
        self.interno().resultado.clone()
    }

    pub fn error(&self) -> Option<String> {
        self.interno().error.clone()
    }

    /// Falló porque se cortó la conexión con el servidor.
    pub fn conexion_perdida(&self) -> bool {
        self.interno().conexion_perdida
    }

    /// Segundos que lleva corriendo, o que tardó si ya terminó.
    pub fn segundos(&self) -> u64 {
        let fin = self.interno().terminada_en.unwrap_or_else(Instant::now);
        fin.duration_since(self.creada).as_secs()
    }

    fn terminar(&self, salida: Result<Value, ErrorTarea>) {
        {
            let mut interno = self.interno();
            match salida {
                Ok(valor) => {
                    interno.resultado = Some(valor);
                    interno.estado = Estado::Terminada;
                }
                Err(ErrorTarea::Cancelada(texto)) => {
                    interno.error = Some(texto);
                    interno.estado = Estado::Cancelada;
                }
                Err(ErrorTarea::ConexionPerdida(texto)) => {
                    interno.error = Some(texto);
                    interno.conexion_perdida = true;
                    interno.estado = Estado::Fallida;
                }
                Err(ErrorTarea::Otro(texto)) => {
                    interno.error = Some(texto);
                    interno.estado = Estado::Fallida;
                }
            }
            interno.terminada_en = Some(Instant::now());
        }
        (self.avisar)(self.id);
    }
}

/// Las tareas de la aplicación.
pub struct Tareas {
    tareas: Mutex<HashMap<u64, Arc<Tarea>>>,
    proximo_id: AtomicU64,
    avisar: Aviso,
}

impl Tareas {
    /// `avisar(id)` se llama desde el hilo de la tarea en cada línea nueva,
    /// en cada cambio de avance y al terminar.
    pub fn nuevas(avisar: impl Fn(u64) + Send + Sync + 'static) -> Self {
        Self {
            tareas: Mutex::new(HashMap::new()),
            proximo_id: AtomicU64::new(1),
            avisar: Arc::new(avisar),
        }
    }

    fn mapa(&self) -> MutexGuard<'_, HashMap<u64, Arc<Tarea>>> {
        self.tareas.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Arranca `trabajo` en un hilo y devuelve la tarea.
    ///
    /// Lo que `trabajo` devuelva queda como resultado. Si devuelve un error
    /// o entra en pánico, su texto queda como error: la tarea nunca se queda
    /// corriendo para siempre.
    pub fn lanzar(
        &self,
        grupo: &str,
        titulo: &str,
        cancelable: bool,
        trabajo: impl FnOnce(&Tarea) -> Result<Value, ErrorTarea> + Send + 'static,
    ) -> Result<Arc<Tarea>, TareaOcupada> {
        let tarea = {
            let mut mapa = self.mapa();
            Self::olvidar_viejas(&mut mapa, Instant::now());
            if let Some(en_curso) = Self::en_curso_de(&mapa, grupo) {
                return Err(TareaOcupada { titulo: en_curso.titulo.clone() });
            }
            let tarea = Arc::new(Tarea {
                id: self.proximo_id.fetch_add(1, Ordering::SeqCst),
                grupo: grupo.to_string(),
                titulo: titulo.to_string(),
                cancelacion: cancelable.then(Cancelacion::nueva),
                creada: Instant::now(),
                avisar: self.avisar.clone(),
                interno: Mutex::new(Interno {
                    estado: Estado::Corriendo,
                    resultado: None,
                    progreso: None,
                    error: None,
                    conexion_perdida: false,
                    terminada_en: None,
                    primera: 0,
                    siguiente: 0,
                    lineas: VecDeque::new(),
                }),
            });
            mapa.insert(tarea.id, tarea.clone());
            tarea
        };

        let del_hilo = tarea.clone();
        let hilo = std::thread::Builder::new().name(format!("tarea-{grupo}"));
        let arranque = hilo.spawn(move || {
            let salida = panic::catch_unwind(AssertUnwindSafe(|| trabajo(&del_hilo)))
                .unwrap_or_else(|panico| Err(ErrorTarea::Otro(texto_panico(panico.as_ref()))));
            del_hilo.terminar(salida);
        });
        if let Err(e) = arranque {
            tarea.terminar(Err(ErrorTarea::Otro(format!("No se pudo iniciar la operación: {e}"))));
        }
        Ok(tarea)
    }

    pub fn obtener(&self, id: u64) -> Option<Arc<Tarea>> {
        self.mapa().get(&id).cloned()
    }

    /// La tarea más reciente del grupo, o `None`.
    pub fn del_grupo(&self, grupo: &str) -> Option<Arc<Tarea>> {
        self.mapa().values().filter(|t| t.grupo == grupo).max_by_key(|t| t.id).cloned()
    }

    /// Espera a que no quede ninguna tarea corriendo, como mucho `plazo`.
    /// Dice si quedaron todas terminadas.
    pub fn esperar_libre(&self, plazo: Duration) -> bool {
        let limite = Instant::now() + plazo;
        while self.hay_en_curso() {
            if Instant::now() >= limite {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    pub fn hay_en_curso(&self) -> bool {
        !self.en_curso().is_empty()
    }

    /// Las tareas que están corriendo, de la más vieja a la más nueva.
    pub fn en_curso(&self) -> Vec<Arc<Tarea>> {
        let mut corriendo: Vec<_> =
            self.mapa().values().filter(|t| t.estado() == Estado::Corriendo).cloned().collect();
        corriendo.sort_by_key(|t| t.id);
        corriendo
    }

    /// Falla si hay una tarea en curso en el grupo.
    pub fn exigir_libre(&self, grupo: &str) -> Result<(), TareaOcupada> {
        match Self::en_curso_de(&self.mapa(), grupo) {
            Some(tarea) => Err(TareaOcupada { titulo: tarea.titulo.clone() }),
            None => Ok(()),
        }
    }

    /// Olvida las tareas que terminaron hace más de [`CONSERVAR_TERMINADA`]
    /// respecto de `ahora`.
    pub fn limpiar(&self, ahora: Instant) {
        Self::olvidar_viejas(&mut self.mapa(), ahora);
    }

    fn en_curso_de<'a>(mapa: &'a HashMap<u64, Arc<Tarea>>, grupo: &str) -> Option<&'a Arc<Tarea>> {
        mapa.values().find(|t| t.grupo == grupo && t.estado() == Estado::Corriendo)
    }

    fn olvidar_viejas(mapa: &mut HashMap<u64, Arc<Tarea>>, ahora: Instant) {
        let plazo = Duration::from_secs(CONSERVAR_TERMINADA);
        mapa.retain(|_, tarea| match tarea.interno().terminada_en {
            Some(fin) => ahora.saturating_duration_since(fin) <= plazo,
            None => true,
        });
    }
}

fn texto_panico(panico: &(dyn std::any::Any + Send)) -> String {
    let detalle = panico
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| panico.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "sin detalle".to_string());
    format!("Error interno: {detalle}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn tareas() -> Tareas {
        Tareas::nuevas(|_| {})
    }

    fn esperar(t: &Tarea) {
        let limite = Instant::now() + Duration::from_secs(5);
        while t.estado() == Estado::Corriendo {
            assert!(Instant::now() < limite, "la tarea no terminó");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn termina_y_guarda_el_resultado() {
        let ts = tareas();
        let t = ts.lanzar("g", "Copia", false, |_| Ok(json!({"n": 3}))).unwrap();
        esperar(&t);
        assert_eq!(t.estado(), Estado::Terminada);
        assert_eq!(t.resultado(), Some(json!({"n": 3})));
        assert_eq!(t.error(), None);
        assert_eq!((t.grupo(), t.titulo()), ("g", "Copia"));
    }

    #[test]
    fn un_error_la_deja_fallida() {
        let ts = tareas();
        let t = ts.lanzar("g", "t", false, |_| Err(ErrorTarea::Otro("x".into()))).unwrap();
        esperar(&t);
        assert_eq!(t.estado(), Estado::Fallida);
        assert_eq!(t.error().as_deref(), Some("x"));
        assert!(!t.conexion_perdida());
    }

    #[test]
    fn conexion_perdida_queda_marcada() {
        let ts = tareas();
        let t = ts
            .lanzar("g", "t", false, |_| Err(ErrorTarea::ConexionPerdida("se cortó".into())))
            .unwrap();
        esperar(&t);
        assert_eq!(t.estado(), Estado::Fallida);
        assert!(t.conexion_perdida());
        assert_eq!(t.error().as_deref(), Some("se cortó"));
    }

    #[test]
    fn cancelada_no_es_fallida() {
        let ts = tareas();
        let t = ts.lanzar("g", "t", true, |_| Err(ErrorTarea::Cancelada("c".into()))).unwrap();
        esperar(&t);
        assert_eq!(t.estado(), Estado::Cancelada);
        assert_eq!(t.error().as_deref(), Some("c"));
    }

    #[test]
    fn un_grupo_admite_una_sola_tarea_a_la_vez() {
        let ts = tareas();
        let (soltar, espera) = mpsc::channel::<()>();
        let t = ts
            .lanzar("paquetes", "Instalar nginx", false, move |_| {
                espera.recv().ok();
                Ok(json!(null))
            })
            .unwrap();
        let ocupada = ts.lanzar("paquetes", "otra", false, |_| Ok(json!(null))).err().unwrap();
        assert_eq!(ocupada.to_string(), "Hay una operación en curso: Instalar nginx");
        assert!(ts.exigir_libre("paquetes").is_err());
        assert!(ts.exigir_libre("discos").is_ok());
        assert!(ts.hay_en_curso());
        assert_eq!(ts.en_curso().len(), 1);

        let otra = ts.lanzar("discos", "Formatear", false, |_| Ok(json!(null))).unwrap();
        esperar(&otra);

        soltar.send(()).unwrap();
        esperar(&t);
        assert!(!ts.hay_en_curso());
        assert!(ts.lanzar("paquetes", "de nuevo", false, |_| Ok(json!(null))).is_ok());
    }

    #[test]
    fn cancelar_avisa_al_trabajo() {
        let ts = tareas();
        let t = ts
            .lanzar("g", "t", true, |tarea| {
                let c = tarea.cancelacion().unwrap();
                while !c.cancelada() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(ErrorTarea::Cancelada("Operación cancelada".into()))
            })
            .unwrap();
        assert!(t.cancelable());
        t.cancelar();
        esperar(&t);
        assert_eq!(t.estado(), Estado::Cancelada);
        assert!(!t.cancelable(), "una tarea terminada ya no se cancela");
    }

    #[test]
    fn cancelar_una_no_cancelable_no_hace_nada() {
        let ts = tareas();
        let (soltar, espera) = mpsc::channel::<()>();
        let t = ts
            .lanzar("g", "t", false, move |_| {
                espera.recv().ok();
                Ok(json!(1))
            })
            .unwrap();
        assert!(!t.cancelable());
        assert!(t.cancelacion().is_none());
        t.cancelar();
        soltar.send(()).unwrap();
        esperar(&t);
        assert_eq!(t.estado(), Estado::Terminada);
    }

    #[test]
    fn se_descartan_las_lineas_mas_viejas_y_la_numeracion_sigue() {
        let ts = tareas();
        let t = ts
            .lanzar("g", "t", false, |tarea| {
                for i in 0..5003 {
                    tarea.agregar(&format!("l{i}"));
                }
                Ok(json!(null))
            })
            .unwrap();
        esperar(&t);
        let (l, sig) = t.lineas_desde(0);
        assert_eq!((l.len(), sig), (MAXIMO_LINEAS, 5003));
        assert_eq!(l[0], "l3");
        let (l, sig) = t.lineas_desde(5001);
        assert_eq!((l, sig), (vec!["l5001".to_string(), "l5002".to_string()], 5003));
        assert!(t.lineas_desde(9999).0.is_empty());
        assert!(t.lineas_desde(5003).0.is_empty());
    }

    #[test]
    fn avisa_por_cada_linea_por_el_progreso_y_al_terminar() {
        let avisos = Arc::new(AtomicUsize::new(0));
        let cuenta = avisos.clone();
        let ts = Tareas::nuevas(move |_| {
            cuenta.fetch_add(1, Ordering::SeqCst);
        });
        let t = ts
            .lanzar("g", "t", false, |tarea| {
                tarea.agregar("a");
                tarea.agregar("b");
                tarea.fijar_progreso(Progreso { porcentaje: Some(50.0), detalle: "mitad".into() });
                Ok(json!(null))
            })
            .unwrap();
        esperar(&t);
        // El aviso final llega después de cambiar el estado.
        let limite = Instant::now() + Duration::from_secs(5);
        while avisos.load(Ordering::SeqCst) < 4 {
            assert!(Instant::now() < limite);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(avisos.load(Ordering::SeqCst), 4);
        assert_eq!(
            t.progreso(),
            Some(Progreso { porcentaje: Some(50.0), detalle: "mitad".into() })
        );
    }

    #[test]
    fn el_aviso_final_ve_la_tarea_ya_terminada() {
        let (tx, rx) = mpsc::channel();
        // El aviso consulta el estado a través del propio gestor.
        let visto = Arc::new(std::sync::Mutex::new(Vec::new()));
        let visto2 = visto.clone();
        let ts2: Arc<std::sync::Mutex<Option<Arc<Tareas>>>> = Arc::new(std::sync::Mutex::new(None));
        let ts3 = ts2.clone();
        let gestor = Arc::new(Tareas::nuevas(move |id| {
            if let Some(g) = ts3.lock().unwrap().as_ref()
                && let Some(t) = g.obtener(id)
            {
                visto2.lock().unwrap().push(t.estado());
                if t.estado() != Estado::Corriendo {
                    tx.send(()).ok();
                }
            }
        }));
        *ts2.lock().unwrap() = Some(gestor.clone());
        gestor.lanzar("g", "t", false, |_| Ok(json!(null))).unwrap();
        rx.recv_timeout(Duration::from_secs(5)).expect("no llegó el aviso final");
        assert_eq!(visto.lock().unwrap().last(), Some(&Estado::Terminada));
    }

    #[test]
    fn un_panico_la_deja_fallida_y_no_colgada() {
        let ts = tareas();
        let t = ts
            .lanzar("g", "t", false, |_| -> Result<serde_json::Value, ErrorTarea> {
                panic!("se rompió")
            })
            .unwrap();
        esperar(&t);
        assert_eq!(t.estado(), Estado::Fallida);
        assert!(t.error().unwrap().contains("se rompió"));
        assert!(ts.lanzar("g", "otra", false, |_| Ok(json!(null))).is_ok());
    }

    #[test]
    fn esperar_libre_vuelve_cuando_terminan_o_se_acaba_el_plazo() {
        let tareas = Tareas::nuevas(|_| {});
        assert!(tareas.esperar_libre(Duration::from_millis(1)));
        let t = tareas.lanzar("g", "corta", true, |t| {
            while !t.cancelacion().is_some_and(|c| c.cancelada()) {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(60));
            Ok(Value::Null)
        });
        let t = t.unwrap();
        assert!(!tareas.esperar_libre(Duration::from_millis(30)));
        t.cancelar();
        assert!(tareas.esperar_libre(Duration::from_secs(5)));
        assert!(!tareas.hay_en_curso());
    }

    #[test]
    fn del_grupo_da_la_mas_reciente() {
        let ts = tareas();
        assert!(ts.del_grupo("g").is_none());
        let a = ts.lanzar("g", "primera", false, |_| Ok(json!(null))).unwrap();
        esperar(&a);
        let b = ts.lanzar("g", "segunda", false, |_| Ok(json!(null))).unwrap();
        esperar(&b);
        assert_eq!(ts.del_grupo("g").unwrap().titulo(), "segunda");
        assert_eq!(ts.obtener(a.id()).unwrap().titulo(), "primera");
        assert!(ts.obtener(u64::MAX).is_none());
    }

    #[test]
    fn las_terminadas_viejas_se_olvidan() {
        let ts = tareas();
        let a = ts.lanzar("g", "vieja", false, |_| Ok(json!(null))).unwrap();
        esperar(&a);
        ts.limpiar(Instant::now() + Duration::from_secs(CONSERVAR_TERMINADA + 1));
        assert!(ts.obtener(a.id()).is_none());
    }

    #[test]
    fn las_que_corren_no_se_olvidan() {
        let ts = tareas();
        let (soltar, espera) = mpsc::channel::<()>();
        let a = ts
            .lanzar("g", "larga", false, move |_| {
                espera.recv().ok();
                Ok(json!(null))
            })
            .unwrap();
        ts.limpiar(Instant::now() + Duration::from_secs(CONSERVAR_TERMINADA * 10));
        assert!(ts.obtener(a.id()).is_some());
        soltar.send(()).unwrap();
        esperar(&a);
    }
}
