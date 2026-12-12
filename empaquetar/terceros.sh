#!/usr/bin/env bash
# Genera acerca/TERCEROS.md: avisos de las dependencias de Rust (cargo-about)
# más los de wxWidgets y las bibliotecas que incorpora.
# Se ejecuta desde la raíz del repositorio. Requiere cargo-about.
set -euo pipefail

SALIDA="${1:-acerca/TERCEROS.md}"
cargo about generate --locked acerca/terceros.hbs > "$SALIDA.tmp"
cat acerca/avisos-wxwidgets.md >> "$SALIDA.tmp"
mv "$SALIDA.tmp" "$SALIDA"
