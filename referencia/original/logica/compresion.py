"""Compresión y descompresión en el servidor: qué se ejecuta y cómo se sigue.

Lo que sabe cada motor (comandos, parámetros, extensiones) está en
`compresores`; este módulo arma la operación completa a partir de lo que
eligió el usuario, la valida, la ejecuta con la salida en vivo y lee el
avance.

La operación corre en una tarea del servidor web (`web.tareas`), en su
propio hilo; el avance se entrega con las funciones que recibe (`notificar`
y `al_medir`), que lo dejan donde la página lo va a leer.
"""

import posixpath
import re
import time

import command
import compresores

# La detección es un puñado de `command -v`, pero en un servidor cargado la
# primera orden de la sesión puede tardar.
TIMEOUT_DETECCION = 60

# Lo que se espera sin recibir una sola línea antes de dar la operación por
# colgada. No es la duración máxima: mientras el comando informe avance puede
# tardar lo que haga falta.
TIMEOUT_SIN_SALIDA = 4 * 3600

# Medir cuánto hay que comprimir es recorrer el árbol entero con `du`. En una
# carpeta con millones de archivos eso tarda, pero tiene un final.
TIMEOUT_MEDICION = 900


SIN_MOTORES = ("No hay ningún motor de compresión disponible en el "
               "servidor.\n\nPara usar esta característica instale alguno "
               "(tar con gzip, xz, zstd, 7-Zip o zip), por ejemplo desde el "
               "Administrador de programas.")

AVISO_CLAVE_VISIBLE = ("La contraseña viaja en la línea de comandos: "
                       "mientras dure la operación puede verse en la lista "
                       "de procesos del servidor.")


def detectar_entorno(ssh_client):
    """Motores, vCPU y memoria del servidor. Lanza SSHSessionError."""
    resultado = command.execute_command(ssh_client, compresores.CMD_DETECCION,
                                        timeout=TIMEOUT_DETECCION)
    return compresores.detectar(resultado.stdout)


# --- Formatos y parámetros ------------------------------------------------

def formatos(entorno, comprimiendo):
    if comprimiendo:
        return compresores.formatos_comprimir(entorno)
    return compresores.formatos_descomprimir(entorno)


def parametros(formato, entorno, comprimiendo):
    if comprimiendo:
        return formato.parametros(entorno)
    return formato.parametros_extraer(entorno)


def indice_opcion(parametro):
    """La opción que un parámetro de elección trae elegida de entrada."""
    valores = [v for _, v in parametro.opciones]
    return (valores.index(parametro.predeterminado)
            if parametro.predeterminado in valores else 0)


def valores_desde(parametros, crudos, cifrar=None):
    """Lo que dicen los controles, listo para `compresores`.

    `crudos` tiene, por clave de parámetro, lo que hay en su control: el
    índice de la opción elegida (o None) en una elección, el número en un
    entero, True o False en una casilla y el texto en uno libre. `cifrar`
    es la casilla de la contraseña, o None si el formato no la tiene.
    """
    valores = {}
    for parametro in parametros:
        crudo = crudos.get(parametro.clave)
        if parametro.tipo == compresores.ELECCION:
            valido = isinstance(crudo, int) and \
                0 <= crudo < len(parametro.opciones)
            valores[parametro.clave] = (parametro.opciones[crudo][1]
                                        if valido else None)
        elif parametro.tipo == compresores.ENTERO:
            try:
                numero = int(crudo)
            except (TypeError, ValueError):
                numero = parametro.predeterminado or parametro.minimo
            valores[parametro.clave] = min(max(numero, parametro.minimo),
                                           parametro.maximo)
        elif parametro.tipo == compresores.CASILLA:
            valores[parametro.clave] = bool(crudo)
        else:
            valores[parametro.clave] = str(crudo or "").strip()
    if cifrar is not None:
        valores["cifrar"] = bool(cifrar)
    return valores


# --- Elementos ------------------------------------------------------------

def carpeta_de(ruta):
    return posixpath.dirname(ruta) or "/"


def identificar(ssh_client, archivo, entorno):
    """El formato del archivo por su contenido, preguntándole al servidor.

    Lanza SSHSessionError.
    """
    resultado = command.execute_command(
        ssh_client, compresores.comando_identificar(archivo),
        timeout=TIMEOUT_DETECCION)
    return compresores.reconocer_por_tipo(resultado.stdout, entorno)


# --- Destino --------------------------------------------------------------

def destino_propuesto(elementos, formato, entorno, comprimiendo):
    """El archivo de salida (al comprimir) o la carpeta (al extraer)."""
    if comprimiendo:
        base = compresores.carpeta_comun(elementos)
        nombre = compresores.nombre_propuesto(elementos, formato, entorno)
        return posixpath.join(base, nombre)
    return compresores.carpeta_propuesta(elementos[0])


def partes_guardar_como(actual, ultima_carpeta, elementos, formato, entorno):
    """Carpeta y nombre con que abrir el selector de guardar."""
    carpeta = posixpath.dirname(actual) or ultima_carpeta
    nombre = posixpath.basename(actual) or compresores.nombre_propuesto(
        elementos, formato, entorno)
    return carpeta, nombre


def destino_existe(ssh_client, destino):
    """True si ya hay algo en `destino`. Lanza SSHSessionError."""
    resultado = command.execute_command(ssh_client,
                                        compresores.comando_existe(destino))
    return "existe" in resultado.stdout


# --- Comando y memoria ----------------------------------------------------

def construir_comando(entorno, formato, comprimiendo, elementos, destino,
                      valores, clave):
    """El comando a ejecutar, o "" si todavía falta algo."""
    if formato is None or not elementos or not destino:
        return ""
    try:
        if comprimiendo:
            base = compresores.carpeta_comun(elementos)
            nombres = compresores.nombres_relativos(elementos, base)
            return formato.comando(entorno, base, nombres, destino, valores,
                                   clave)
        return formato.comando_extraer(entorno, elementos[0], destino,
                                       valores, clave)
    except NotImplementedError:
        return ""


def texto_memoria(entorno, formato, comprimiendo, valores):
    """Cuánta memoria va a necesitar la compresión, o "" si no aplica."""
    if not comprimiendo or formato is None:
        return ""
    estimada = formato.memoria_estimada(valores, entorno)
    if not estimada:
        return ""

    disponible = entorno.memoria_util
    texto = ("Memoria estimada para comprimir: "
             + compresores.tamano_legible(estimada))
    if disponible:
        texto += (" de " + compresores.tamano_legible(disponible)
                  + " disponibles en el servidor")
    if disponible and estimada > disponible:
        texto += ". Con estos parámetros la compresión puede quedarse sin " \
                 "memoria: baje el diccionario o la cantidad de hilos."
    return texto


def aviso_memoria(entorno, formato, comprimiendo, valores):
    """La pregunta si la compresión no cabe en memoria, o None si cabe."""
    if not comprimiendo:
        return None
    estimada = formato.memoria_estimada(valores, entorno)
    disponible = entorno.memoria_util
    if not estimada or not disponible or estimada <= disponible:
        return None
    return ("Con estos parámetros la compresión necesita alrededor de "
            + compresores.tamano_legible(estimada) + " y el servidor tiene "
            + compresores.tamano_legible(disponible) + " disponibles.\n\n"
            "Es probable que el sistema corte el proceso por falta de "
            "memoria.\n\n¿Desea ejecutarla igual?")


def validar(formato, comprimiendo, destino, valores, cifrar, clave, repetida):
    """Texto del error, o None si se puede ejecutar.

    `repetida` es la contraseña repetida, o None si no se pide repetirla.
    """
    if comprimiendo and destino.endswith("/"):
        return "El destino tiene que ser un archivo, no una carpeta."
    if cifrar:
        if not clave:
            return "Escriba la contraseña."
        if repetida is not None and clave != repetida:
            return ("Las dos contraseñas no coinciden. Si se escribe mal, "
                    "el archivo queda cifrado con una clave que usted no "
                    "conoce.")
    return formato.validar(valores, clave)


def mensaje_exito(comprimiendo, destino):
    if comprimiendo:
        return "Se creó '" + destino + "'."
    return "Se extrajo el contenido en '" + destino + "'."


# --- Avance ---------------------------------------------------------------

def medicion(entorno, formato, comprimiendo, elementos, clave):
    """Cómo se va a medir el avance de lo que está por ejecutarse."""
    if formato is None:
        return None
    if comprimiendo:
        base = compresores.carpeta_comun(elementos)
        nombres = compresores.nombres_relativos(elementos, base)
        return formato.medicion(entorno, base, nombres, clave)
    return formato.medicion_extraer(entorno, elementos[0], clave)


def leer_total(resultado):
    """El número que devolvió el comando de medición, o 0 si no hubo."""
    if resultado is None or not resultado.ok:
        return 0
    for linea in reversed(resultado.stdout.splitlines()):
        texto = linea.strip()
        if texto.isdigit():
            return int(texto)
    return 0


class Seguidor:
    """Lee el avance de la salida del comando y se lo pasa a `notificar`.

    Corre en el hilo de la tarea: un `tar -v` sobre una carpeta grande
    escupe miles de líneas por segundo, y no tiene sentido actualizar el
    avance por cada una. Por eso avisa como mucho tres veces por segundo, con
    lo último que haya leído.

    De dónde sale el porcentaje lo dice la `Medicion` del formato: unos
    motores lo imprimen, de otros hay que contar bytes o archivos contra un
    total que se averiguó antes.

    `notificar(porcentaje, detalle, ultima)` se llama desde el hilo de la
    tarea.
    """

    INTERVALO = 0.3      # segundos entre avisos de avance

    # Cuántos mensajes de problema se guardan. Con uno por archivo de una
    # carpeta entera no se gana nada: los primeros ya dicen qué pasó.
    MAX_DIAGNOSTICOS = 50

    def __init__(self, notificar, medicion=None, total=0):
        self.notificar = notificar
        self.medicion = medicion
        self.total = total
        self.patron = re.compile(medicion.patron) if medicion else None
        self.diagnostico = re.compile(compresores.PATRON_DIAGNOSTICO)

        # Los avisos y errores se guardan aparte del avance. Si no, en una
        # compresión de miles de archivos quedarían sepultados bajo el
        # listado y el usuario vería "hubo errores" sin saber cuáles.
        self.diagnosticos = []
        self.lineas = 0
        self.hechas = 0          # bytes o archivos, según la medición
        self.porcentaje = None
        self.ultima = ""
        self.ultimo_aviso = 0.0
        self.comienzo = time.monotonic()

    def __call__(self, linea):
        texto = linea.strip()
        if texto:
            self.lineas += 1
            self.ultima = texto
            # La línea va sin recortar: en zip y unzip la sangría es lo que
            # distingue una entrada del encabezado.
            if not self.leer(linea):
                self.anotar(texto)

        ahora = time.monotonic()
        if ahora - self.ultimo_aviso < self.INTERVALO:
            return
        self.ultimo_aviso = ahora
        self.notificar(self.porcentaje, self.detalle(), self.ultima)

    def leer(self, linea):
        """Actualiza lo hecho con lo que diga esta línea.

        Devuelve True si la línea era avance: lo que no lo es puede ser un
        aviso, y hay que mirarlo.
        """
        if self.patron is None:
            return False
        encontrado = self.patron.search(linea)

        if self.medicion.tipo == compresores.PORCENTAJE:
            if encontrado:
                self.porcentaje = min(100, int(encontrado.group(1)))
            return bool(encontrado)

        if self.medicion.tipo == compresores.ENTRADAS:
            if encontrado:
                self.hechas += 1
        elif encontrado:
            # Los bytes son acumulados: si una línea llegara cortada y diera
            # un número menor, retroceder el avance sería peor que ignorarlo.
            self.hechas = max(self.hechas, int(encontrado.group(1)))

        if self.total > 0:
            self.porcentaje = min(100, int(self.hechas * 100 / self.total))
        return bool(encontrado)

    def anotar(self, linea):
        """Guarda la línea si es un aviso o un error de la herramienta."""
        if len(self.diagnosticos) >= self.MAX_DIAGNOSTICOS:
            return
        if self.diagnostico.search(linea) and compresores.parece_problema(linea):
            self.diagnosticos.append(linea)

    @property
    def problemas(self):
        return "\n".join(self.diagnosticos)

    def detalle(self):
        """El avance en palabras, que es lo que lee el lector de pantalla."""
        if self.porcentaje is None:
            plural = "" if self.lineas == 1 else "s"
            return f"{self.lineas} línea{plural} de avance"

        partes = [f"{self.porcentaje} %"]
        if self.total > 0 and self.medicion is not None:
            if self.medicion.unidad == "bytes":
                partes.append(compresores.tamano_legible(self.hechas) + " de "
                              + compresores.tamano_legible(self.total))
            else:
                # Alguna línea suelta puede parecerse a una entrada; lo que
                # se muestra no puede pasarse del total.
                partes.append(f"{min(self.hechas, self.total)} de "
                              f"{self.total} " + self.medicion.unidad)

        restante = self.restante()
        if restante:
            partes.append(restante)
        return " — ".join(partes)

    def restante(self):
        """Cuánto falta, calculado con el ritmo que lleva hasta ahora."""
        if not self.porcentaje or self.porcentaje >= 100:
            return ""
        transcurrido = time.monotonic() - self.comienzo
        if transcurrido < 5:
            # Los primeros segundos no dicen nada del ritmo real.
            return ""

        segundos = int(transcurrido * (100 - self.porcentaje) / self.porcentaje)
        if segundos < 60:
            return "queda menos de un minuto"
        if segundos < 3600:
            return f"quedan unos {segundos // 60} min"
        horas, minutos = divmod(segundos // 60, 60)
        return f"quedan unas {horas} h {minutos} min"


# --- Ejecución ------------------------------------------------------------

# Cómo terminó una operación, según `Ejecucion.desenlace`.
EXITO = "exito"
CON_AVISOS = "avisos"
SIN_PERMISO = "sin_permiso"
FALLO = "fallo"

_PISTAS_PERMISO = ("permission denied", "permiso denegado",
                   "operation not permitted", "operación no permitida")


class Ejecucion:
    """Una pasada de la operación: medir, ejecutar y leer cómo terminó.

    Se llama (sin argumentos) desde el hilo de la tarea y devuelve el
    CommandResult del comando. `clave_sudo` se toma antes de lanzar la
    tarea: desde su hilo no se le puede preguntar nada a la página.

    `al_medir()` avisa que se está calculando el total y `notificar` recibe
    el avance (ver `Seguidor`). Los dos se llaman desde el hilo de la tarea.
    """

    def __init__(self, ssh_client, cmd, as_root, clave_sudo, medicion,
                 notificar, al_medir=None):
        self.ssh_client = ssh_client
        self.cmd = cmd
        self.as_root = as_root
        self.clave_sudo = clave_sudo
        self.medicion = medicion
        self.notificar = notificar
        self.al_medir = al_medir
        self.cancelacion = command.Cancelacion()
        # El seguidor queda a mano: además del avance junta los avisos, que
        # son los que explican cómo terminó la operación.
        self.seguidor = None

    def correr(self, orden, al_llegar=None, timeout=TIMEOUT_SIN_SALIDA):
        if self.as_root:
            return command.execute_sudo_stream(
                self.ssh_client, orden, self.clave_sudo, al_llegar=al_llegar,
                timeout=timeout, cancelacion=self.cancelacion)
        return command.execute_stream(
            self.ssh_client, orden, al_llegar=al_llegar, timeout=timeout,
            cancelacion=self.cancelacion)

    def __call__(self):
        # Antes de empezar hay que saber contra qué se compara el avance:
        # cuántos bytes o cuántos archivos son en total. Va en el hilo
        # porque recorrer una carpeta grande con `du` no es instantáneo.
        medicion = self.medicion
        total = 0
        if medicion is not None and medicion.comando_total:
            if self.al_medir is not None:
                self.al_medir()
            cuenta = self.correr(medicion.comando_total,
                                 timeout=TIMEOUT_MEDICION)
            total = leer_total(cuenta)

        self.seguidor = Seguidor(self.notificar, medicion, total)
        return self.correr(self.cmd, al_llegar=self.seguidor)

    def cancelar(self):
        self.cancelacion.cancelar()

    def problemas(self, resultado):
        """Qué salió mal, en palabras de la herramienta.

        Los avisos que juntó el seguidor valen más que las últimas líneas de
        la salida: con `tar -v` esas últimas líneas son siempre nombres de
        archivo, y el error quedó miles de líneas atrás.
        """
        if self.seguidor is not None and self.seguidor.diagnosticos:
            return self.seguidor.problemas
        return resultado.message

    def falta_permiso(self, resultado):
        texto = self.problemas(resultado).lower()
        return any(pista in texto for pista in _PISTAS_PERMISO)

    def desenlace(self, resultado, formato):
        """EXITO, CON_AVISOS, SIN_PERMISO (y se puede reintentar como root)
        o FALLO."""
        if resultado.ok:
            return EXITO
        # Terminar con avisos no es fracasar: tar devuelve 1 cuando algún
        # archivo cambió mientras lo leía, y 7-Zip y rar cuando alguno quedó
        # afuera. El archivo está hecho; lo que hay que decir es qué faltó.
        if resultado.exit_status in formato.CODIGOS_AVISO:
            return CON_AVISOS
        if not self.as_root and self.falta_permiso(resultado):
            return SIN_PERMISO
        return FALLO
