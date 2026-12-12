# -*- mode: python ; coding: utf-8 -*-
# Receta de PyInstaller para PanelAdmin.exe. Se construye con construir.bat.

from PyInstaller.utils.hooks import collect_submodules

# uvicorn elige su bucle, protocolo HTTP y websockets importándolos por
# nombre en tiempo de ejecución: PyInstaller no los ve solo. Tampoco
# sigue la importación de web.__main__ que hace el lanzador.
ocultos = collect_submodules("uvicorn") + ["web.__main__"]

a = Analysis(
    ["lanzador.py"],
    pathex=["."],
    datas=[("web/static", "web/static")],
    hiddenimports=ocultos,
    excludes=["tkinter"],
)
pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    a.binaries,
    a.datas,
    [],
    name="PanelAdmin",
    console=True,
    upx=False,
)
