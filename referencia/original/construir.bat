@echo off
rem Genera dist\PanelAdmin.exe. Usa un entorno virtual propio (.venv-build)
rem para no tocar el Python del sistema.
setlocal
cd /d "%~dp0"

if not exist .venv-build\Scripts\python.exe (
    echo Creando entorno de construccion...
    py -3.14 -m venv .venv-build || goto :error
)

.venv-build\Scripts\python.exe -m pip install --upgrade pip >nul
.venv-build\Scripts\python.exe -m pip install -r requirements.txt pyinstaller || goto :error
.venv-build\Scripts\python.exe -m PyInstaller --noconfirm --clean PanelAdmin.spec || goto :error

echo.
echo Listo: %~dp0dist\PanelAdmin.exe
pause
exit /b 0

:error
echo.
echo La construccion fallo.
pause
exit /b 1
