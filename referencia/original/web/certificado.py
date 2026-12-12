"""Certificado autofirmado para servir la web por HTTPS.

Cuando la web escucha en la red, las contraseñas SSH y de sudo viajan del
navegador al servidor: sin cifrado, cualquiera en el camino las leería. El
certificado se genera una sola vez y se reutiliza, para que los navegadores
que ya lo aceptaron no vuelvan a avisar.

Como no lo firma ninguna autoridad, el navegador avisa la primera vez. Para
saber que se está aceptando el certificado propio y no el de un intruso, se
compara la huella SHA-256 que muestra el navegador con la que imprime el
servidor al arrancar.
"""

import datetime
import ipaddress
import os
import socket

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.x509.oid import NameOID

from web import config

VALIDEZ_DIAS = 825      # lo máximo que aceptan los navegadores de Apple


def direcciones_propias():
    """Nombres y direcciones con los que otros equipos pueden llegar aquí."""
    nombres = {"localhost", socket.gethostname()}
    direcciones = {ipaddress.ip_address("127.0.0.1"),
                   ipaddress.ip_address("::1")}
    try:
        for info in socket.getaddrinfo(socket.gethostname(), None):
            direcciones.add(ipaddress.ip_address(info[4][0].split("%")[0]))
    except (socket.gaierror, ValueError):
        pass
    return nombres, direcciones


def generar(ruta_cert, ruta_llave):
    llave = ec.generate_private_key(ec.SECP256R1())
    nombres, direcciones = direcciones_propias()
    sujeto = x509.Name([
        x509.NameAttribute(NameOID.COMMON_NAME, socket.gethostname()),
        x509.NameAttribute(NameOID.ORGANIZATION_NAME,
                           "Panel de Administración (autofirmado)"),
    ])
    ahora = datetime.datetime.now(datetime.timezone.utc)
    alternativos = ([x509.DNSName(n) for n in sorted(nombres)]
                    + [x509.IPAddress(d) for d in sorted(direcciones, key=str)])
    certificado = (
        x509.CertificateBuilder()
        .subject_name(sujeto)
        .issuer_name(sujeto)
        .public_key(llave.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(ahora - datetime.timedelta(minutes=5))
        .not_valid_after(ahora + datetime.timedelta(days=VALIDEZ_DIAS))
        .add_extension(x509.SubjectAlternativeName(alternativos), critical=False)
        .add_extension(x509.BasicConstraints(ca=False, path_length=None),
                       critical=True)
        .add_extension(x509.ExtendedKeyUsage(
            [x509.oid.ExtendedKeyUsageOID.SERVER_AUTH]), critical=False)
        .sign(llave, hashes.SHA256())
    )

    # La llave privada se escribe con permisos restringidos desde el primer
    # momento, no después de crearla.
    descriptor = os.open(ruta_llave, os.O_WRONLY | os.O_CREAT | os.O_TRUNC,
                         0o600)
    with os.fdopen(descriptor, "wb") as archivo:
        archivo.write(llave.private_bytes(
            serialization.Encoding.PEM,
            serialization.PrivateFormat.PKCS8,
            serialization.NoEncryption()))
    with open(ruta_cert, "wb") as archivo:
        archivo.write(certificado.public_bytes(serialization.Encoding.PEM))


def asegurar(ruta_cert=None, ruta_llave=None):
    """Rutas del certificado y su llave; los genera si no hay propios.

    Devuelve (certificado, llave, recién_generado).
    """
    if ruta_cert or ruta_llave:
        if not (ruta_cert and ruta_llave):
            raise SystemExit("Indique a la vez --cert y --llave-cert")
        return ruta_cert, ruta_llave, False

    ruta_cert = config.ruta_certificado()
    ruta_llave = config.ruta_llave_certificado()
    if os.path.exists(ruta_cert) and os.path.exists(ruta_llave):
        return ruta_cert, ruta_llave, False
    generar(ruta_cert, ruta_llave)
    return ruta_cert, ruta_llave, True


def huella(ruta_cert):
    """La huella SHA-256 como la muestran los navegadores: AB:CD:..."""
    with open(ruta_cert, "rb") as archivo:
        certificado = x509.load_pem_x509_certificate(archivo.read())
    return ":".join(f"{b:02X}" for b in certificado.fingerprint(hashes.SHA256()))
