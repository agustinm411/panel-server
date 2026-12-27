//! Comprobación de permisos antes de empezar una operación.
//!
//! Si falta un permiso, el servidor lo dice cuando el comando llega al
//! archivo que no puede tocar: en una compresión de una hora, al final.
//! Por eso, antes de lanzar la operación, se recorre lo que va a usar y se
//! mira si la cuenta con que va a correr puede hacerlo.
//!
//! La comprobación corre en el servidor, con la misma identidad que la
//! operación: `test -r`, `find -readable` y compañía preguntan al sistema,
//! así que cuentan los grupos y las ACL.
//!
//! No es infalible, así que la detección al final sigue estando. Y hay un
//! tiempo límite: si se agota, la operación sigue sin la comprobación
//! completa en lugar de quedar bloqueada.

use crate::rutas;
use crate::shell::citar;

/// Qué se comprueba de una ruta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    /// Se puede leer el archivo.
    Leer,
    /// Se puede leer todo lo que hay dentro.
    LeerArbol,
    /// Se puede crear algo dentro de la carpeta.
    EscribirEn,
    /// Se puede escribir la ruta (exista o no).
    Escribir,
    /// Se puede borrar la ruta con lo que tenga.
    QuitarArbol,
    /// Se puede mover la ruta a la de `Hacia`.
    Mover,
    /// El destino de los `Mover` que siguen.
    Hacia,
    /// La ruta es del usuario (para chmod).
    Propio,
    /// Todo lo de dentro es del usuario.
    PropioArbol,
}

impl Tipo {
    /// El nombre con que el guion conoce la comprobación.
    pub fn clave(self) -> &'static str {
        match self {
            Tipo::Leer => "leer",
            Tipo::LeerArbol => "leer_arbol",
            Tipo::EscribirEn => "escribir_en",
            Tipo::Escribir => "escribir",
            Tipo::QuitarArbol => "quitar_arbol",
            Tipo::Mover => "mover",
            Tipo::Hacia => "hacia",
            Tipo::Propio => "propio",
            Tipo::PropioArbol => "propio_arbol",
        }
    }
}

pub type Comprobacion = (Tipo, String);

/// Para operaciones largas (comprimir, descargar) vale la pena esperar más;
/// para un `rm` o un `cp` no.
pub const LIMITE_LARGA: u64 = 120;
pub const LIMITE_CORTA: u64 = 25;

/// Cuántas rutas se informan como mucho: las primeras ya dicen qué pasa.
pub const MAXIMO: usize = 10;

/// El guion recibe las comprobaciones como argumentos: tipo, ruta, tipo,
/// ruta… Así las rutas nunca se interpretan como código.
///
/// `find -readable` es de GNU; donde no está (busybox) se hace lo mismo
/// archivo por archivo con `test`. Los enlaces simbólicos se saltan: tar y
/// rm trabajan sobre el enlace, no sobre a dónde apunta.
pub const SCRIPT: &str = r##"
M=$1; L=$2; shift 2
T=
if timeout 1 true 2>/dev/null; then T="timeout $L"; fi
G=
if find / -maxdepth 0 -readable -writable -executable >/dev/null 2>&1; then G=1; fi
U=$(id -u)
D=.

aviso() { printf '%s\t%s\n' "$1" "$2"; }

avisos() {
  head -n "$M" | while IFS= read -r l; do
    if [ "$l" = "//agotado//" ]; then echo agotado; else aviso "$1" "$l"; fi
  done
}

arbol() {
  if [ -n "$G" ]; then
    if [ "$2" = leer ]; then
      $T find "$1" ! -type l \( -type d \( ! -readable -o ! -executable \) -o ! -type d ! -readable \) -print 2>/dev/null
    else
      $T find "$1" -type d \( ! -readable -o ! -writable -o ! -executable \) -print 2>/dev/null
    fi
  else
    $T find "$1" ! -type l -exec sh -c '
      for f; do
        if [ -d "$f" ]; then
          if [ "$0" = leer ]; then [ -r "$f" ] && [ -x "$f" ] || echo "$f"
          else [ -r "$f" ] && [ -w "$f" ] && [ -x "$f" ] || echo "$f"; fi
        elif [ "$0" = leer ] && [ ! -r "$f" ]; then echo "$f"; fi
      done' "$2" {} + 2>/dev/null
  fi
  [ $? -eq 124 ] && echo "//agotado//"
}

existente() {
  d=$1
  while [ ! -e "$d" ] && [ ! -L "$d" ]; do
    p=$(dirname -- "$d"); [ "$p" = "$d" ] && break; d=$p
  done
  printf '%s' "$d"
}

escribir_en() {
  d=$(existente "$1")
  [ -d "$d" ] && [ -w "$d" ] && [ -x "$d" ] || aviso escritura "$d"
}

duenio() { stat -c %u -- "$1" 2>/dev/null; }

quitar() {
  p=$(dirname -- "$1")
  if ! { [ -w "$p" ] && [ -x "$p" ]; }; then aviso quitar "$1"
  elif [ -k "$p" ] && [ "$(duenio "$1")" != "$U" ] && [ "$(duenio "$p")" != "$U" ]; then
    aviso quitar "$1"
  fi
}

while [ $# -ge 2 ]; do
  t=$1; r=$2; shift 2
  [ -e "$r" ] || [ -L "$r" ] || case $t in escribir|escribir_en|hacia) ;; *) continue ;; esac
  case $t in
    leer) [ -r "$r" ] || aviso lectura "$r" ;;
    leer_arbol)
      if [ -d "$r" ] && [ ! -L "$r" ]; then arbol "$r" leer | avisos lectura
      elif [ ! -r "$r" ]; then aviso lectura "$r"; fi ;;
    escribir_en) escribir_en "$r" ;;
    escribir)
      if [ -e "$r" ]; then [ -w "$r" ] || aviso escritura "$r"
      else escribir_en "$(dirname -- "$r")"; fi ;;
    quitar_arbol)
      quitar "$r"
      if [ -d "$r" ] && [ ! -L "$r" ]; then arbol "$r" vaciar | avisos quitar; fi ;;
    hacia) D=$r ;;
    mover)
      quitar "$r"
      if [ -d "$r" ] && [ ! -L "$r" ]; then
        # Una carpeta que cambia de carpeta reescribe su "..".
        [ -w "$r" ] || aviso escritura "$r"
        # Entre sistemas de archivos, mv copia y después borra.
        if [ "$(stat -c %d -- "$r" 2>/dev/null)" != "$(stat -c %d -- "$(existente "$D")" 2>/dev/null)" ]; then
          arbol "$r" leer | avisos lectura
          arbol "$r" vaciar | avisos quitar
        fi
      fi ;;
    propio) [ "$(duenio "$r")" = "$U" ] || aviso propietario "$r" ;;
    propio_arbol)
      if [ -d "$r" ] && [ ! -L "$r" ]; then
        { $T find "$r" ! -type l ! -user "$U" -print 2>/dev/null
          [ $? -eq 124 ] && echo "//agotado//"; } | avisos propietario
      else [ "$(duenio "$r")" = "$U" ] || aviso propietario "$r"; fi ;;
  esac
done
"##;

#[cfg(test)]
const LARGO_ORIGINAL: usize = 3041;

pub fn comando(comprobaciones: &[Comprobacion], limite: u64) -> String {
    let mut argumentos = vec![MAXIMO.to_string(), limite.to_string()];
    for (tipo, ruta) in comprobaciones {
        argumentos.push(tipo.clave().to_owned());
        argumentos.push(ruta.clone());
    }
    let citados: Vec<String> = argumentos.iter().map(|a| citar(a)).collect();
    format!("sh -c {} sh {}", citar(SCRIPT), citados.join(" "))
}

/// Lo que falta para hacer la operación sin root.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Resultado {
    /// `(código, ruta)`.
    pub problemas: Vec<(String, String)>,
    /// No se llegó a revisar todo.
    pub agotado: bool,
}

impl Resultado {
    pub fn ok(&self) -> bool {
        self.problemas.is_empty()
    }

    /// Las rutas problemáticas, una por línea.
    pub fn texto(&self) -> String {
        let mut lineas: Vec<String> = self
            .problemas
            .iter()
            .take(MAXIMO)
            .map(|(codigo, ruta)| {
                let que = match codigo.as_str() {
                    "lectura" => "leer",
                    "escritura" => "escribir en",
                    "quitar" => "quitar o mover",
                    "propietario" => "cambiar (no es suyo)",
                    otro => otro,
                };
                format!("- {que}: {ruta}")
            })
            .collect();
        if self.problemas.len() > MAXIMO {
            lineas.push(format!("- y {} más", self.problemas.len() - MAXIMO));
        }
        if self.agotado {
            lineas.push("(Había demasiado para revisarlo todo: puede haber más.)".to_owned());
        }
        format!("No tiene permiso para:\n{}", lineas.join("\n"))
    }
}

pub fn leer(salida: &str) -> Resultado {
    let mut resultado = Resultado::default();
    for linea in salida.lines() {
        if linea == "agotado" {
            resultado.agotado = true;
        } else if let Some((codigo, ruta)) = linea.split_once('\t') {
            let problema = (codigo.to_owned(), ruta.to_owned());
            if !resultado.problemas.contains(&problema) {
                resultado.problemas.push(problema);
            }
        }
    }
    resultado
}

// --- Lo que necesita cada operación ----------------------------------------------

fn cada(tipo: Tipo, rutas: &[String]) -> impl Iterator<Item = Comprobacion> + '_ {
    rutas.iter().map(move |ruta| (tipo, ruta.clone()))
}

pub fn para_comprimir(elementos: &[String], destino: &str) -> Vec<Comprobacion> {
    let carpeta = match rutas::carpeta_de(destino) {
        "" => "/",
        carpeta => carpeta,
    };
    let mut lista: Vec<Comprobacion> = cada(Tipo::LeerArbol, elementos).collect();
    lista.push((Tipo::EscribirEn, carpeta.to_owned()));
    lista.push((Tipo::Escribir, destino.to_owned()));
    lista
}

pub fn para_descomprimir(archivo: &str, carpeta: &str) -> Vec<Comprobacion> {
    vec![(Tipo::Leer, archivo.to_owned()), (Tipo::EscribirEn, carpeta.to_owned())]
}

/// Dónde queda `origen` al pegarlo en `destino`.
pub fn destino_de(origen: &str, destino: &str) -> String {
    rutas::unir(destino, rutas::nombre(origen))
}

pub fn para_pegar(origenes: &[String], destino: &str, cortar: bool) -> Vec<Comprobacion> {
    let mut lista = vec![(Tipo::EscribirEn, destino.to_owned())];
    if cortar {
        lista.push((Tipo::Hacia, destino.to_owned()));
        lista.extend(cada(Tipo::Mover, origenes));
    } else {
        lista.extend(cada(Tipo::LeerArbol, origenes));
        lista.extend(origenes.iter().map(|o| (Tipo::Escribir, destino_de(o, destino))));
    }
    lista
}

/// Renombrar solo cambia la carpeta que lo contiene. No va `Mover`: pide
/// poder escribir en una carpeta que se mueve, y sin cambiarla de lugar no
/// hace falta.
pub fn para_renombrar(origen: &str) -> Vec<Comprobacion> {
    vec![(Tipo::EscribirEn, rutas::padre(origen))]
}

pub fn para_eliminar(rutas: &[String]) -> Vec<Comprobacion> {
    cada(Tipo::QuitarArbol, rutas).collect()
}

pub fn para_cambiar_modo(rutas: &[String], recursivo: bool) -> Vec<Comprobacion> {
    cada(if recursivo { Tipo::PropioArbol } else { Tipo::Propio }, rutas).collect()
}

pub fn para_descargar(rutas: &[String]) -> Vec<Comprobacion> {
    cada(Tipo::LeerArbol, rutas).collect()
}

pub fn para_subir(destino: &str, nombres: &[String]) -> Vec<Comprobacion> {
    let mut lista = vec![(Tipo::EscribirEn, destino.to_owned())];
    lista.extend(nombres.iter().map(|n| (Tipo::Escribir, rutas::unir(destino, n))));
    lista
}

pub fn para_guardar(ruta: &str) -> Vec<Comprobacion> {
    vec![(Tipo::Escribir, ruta.to_owned())]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(lista: &[&str]) -> Vec<String> {
        lista.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn el_comando_pasa_las_rutas_como_argumentos() {
        let cmd = comando(&[(Tipo::LeerArbol, "/a b".into()), (Tipo::EscribirEn, "/dst".into())], LIMITE_CORTA);
        assert!(cmd.starts_with("sh -c '\nM=$1; L=$2; shift 2\n"), "{cmd}");
        assert!(cmd.ends_with("\n' sh 10 25 leer_arbol '/a b' escribir_en /dst"), "{cmd}");
        assert!(cmd.contains("aviso() { printf '\"'\"'%s\\t%s\\n'\"'\"' \"$1\" \"$2\"; }"));
        assert!(comando(&[(Tipo::Leer, "/x".into())], LIMITE_LARGA).ends_with(" sh 10 120 leer /x"));
    }

    #[test]
    fn el_guion_es_el_del_original() {
        assert_eq!(SCRIPT.len(), LARGO_ORIGINAL);
        assert!(SCRIPT.contains("propio_arbol)"));
        assert!(SCRIPT.ends_with("  esac\ndone\n"));
    }

    #[test]
    fn lee_los_problemas_sin_repetir() {
        let leido = leer("lectura\t/a\nlectura\t/a\nquitar\t/b c\nagotado\nruido\n");
        assert_eq!(leido.problemas, [("lectura".to_owned(), "/a".to_owned()), ("quitar".to_owned(), "/b c".to_owned())]);
        assert!(leido.agotado);
        assert!(!leido.ok());
        assert!(leer("").ok());
    }

    #[test]
    fn el_texto_dice_que_falta() {
        let leido = leer("lectura\t/a\nescritura\t/b\nquitar\t/c\npropietario\t/d\notro\t/e\n");
        assert_eq!(
            leido.texto(),
            "No tiene permiso para:\n- leer: /a\n- escribir en: /b\n- quitar o mover: /c\n- cambiar (no es suyo): \
             /d\n- otro: /e"
        );
        let muchos: String = (0..12).map(|i| format!("lectura\t/f{i}\n")).collect::<String>() + "agotado\n";
        let texto = leer(&muchos).texto();
        assert!(texto.contains("- leer: /f9\n- y 2 más\n(Había demasiado para revisarlo todo: puede haber más.)"));
        assert!(!texto.contains("/f10"));
    }

    #[test]
    fn lo_que_necesita_cada_operacion() {
        assert_eq!(
            para_pegar(&r(&["/o/a", "/o/b/"]), "/dst", false),
            [
                (Tipo::EscribirEn, "/dst".to_owned()),
                (Tipo::LeerArbol, "/o/a".to_owned()),
                (Tipo::LeerArbol, "/o/b/".to_owned()),
                (Tipo::Escribir, "/dst/a".to_owned()),
                (Tipo::Escribir, "/dst/b".to_owned()),
            ]
        );
        assert_eq!(
            para_pegar(&r(&["/o/a"]), "/dst", true),
            [(Tipo::EscribirEn, "/dst".to_owned()), (Tipo::Hacia, "/dst".to_owned()), (Tipo::Mover, "/o/a".to_owned())]
        );
        assert_eq!(para_eliminar(&r(&["/a"])), [(Tipo::QuitarArbol, "/a".to_owned())]);
        assert_eq!(para_cambiar_modo(&r(&["/a"]), true), [(Tipo::PropioArbol, "/a".to_owned())]);
        assert_eq!(para_cambiar_modo(&r(&["/a"]), false), [(Tipo::Propio, "/a".to_owned())]);
        assert_eq!(para_descargar(&r(&["/a"])), [(Tipo::LeerArbol, "/a".to_owned())]);
        assert_eq!(
            para_subir("/dst", &r(&["x", "y z"])),
            [
                (Tipo::EscribirEn, "/dst".to_owned()),
                (Tipo::Escribir, "/dst/x".to_owned()),
                (Tipo::Escribir, "/dst/y z".to_owned())
            ]
        );
        assert_eq!(para_guardar("/etc/x"), [(Tipo::Escribir, "/etc/x".to_owned())]);
        assert_eq!(
            para_comprimir(&r(&["/a"]), "/dst/p.zip"),
            [
                (Tipo::LeerArbol, "/a".to_owned()),
                (Tipo::EscribirEn, "/dst".to_owned()),
                (Tipo::Escribir, "/dst/p.zip".to_owned())
            ]
        );
        assert_eq!(para_comprimir(&r(&[]), "p.zip")[0], (Tipo::EscribirEn, "/".to_owned()));
        assert_eq!(
            para_descomprimir("/a.zip", "/dst"),
            [(Tipo::Leer, "/a.zip".to_owned()), (Tipo::EscribirEn, "/dst".to_owned())]
        );
        assert_eq!(Tipo::QuitarArbol.clave(), "quitar_arbol");
    }
}
