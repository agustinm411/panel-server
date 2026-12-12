#!/usr/bin/env bash
# Une los binarios de Apple Silicon e Intel en una aplicación universal,
# la firma ad-hoc y la comprime. Se ejecuta desde la raíz del repositorio,
# después de compilar los dos destinos en modo release.
set -euo pipefail

APP="target/Panel de Administración.app"
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

lipo -create -output "$APP/Contents/MacOS/panel-admin" \
    target/aarch64-apple-darwin/release/panel-admin \
    target/x86_64-apple-darwin/release/panel-admin

cp acerca/TERCEROS.md LICENSE "$APP/Contents/Resources/"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Panel de Administración</string>
    <key>CFBundleDisplayName</key><string>Panel de Administración</string>
    <key>CFBundleIdentifier</key><string>app.paneladmin.escritorio</string>
    <key>CFBundleExecutable</key><string>panel-admin</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${VERSION}</string>
    <key>CFBundleVersion</key><string>${VERSION}</string>
    <key>CFBundleDevelopmentRegion</key><string>es</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

codesign --force --deep -s - "$APP"
ditto -c -k --keepParent "$APP" target/Panel-de-Administracion-macos.zip
