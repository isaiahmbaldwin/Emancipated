@echo off
rem Double-click to install Emancipated for your Windows account.
setlocal
title Emancipated setup
cd /d "%~dp0"
echo.
echo  Emancipated setup
echo.
echo  A  Everything: 8 local models and the voices (about 32 GB to download)
echo  B  Small: 1 local model and the voices (about 7 GB)
echo  C  The app only, to use with Claude or ChatGPT. Add models later (about 1.5 GB)
echo.
rem Set before asking: in a .cmd file, "set" clears the answer.
set MODELS=all
choice /C ABC /N /M " Press A, B or C: "
if errorlevel 3 (set MODELS=none) else if errorlevel 2 (set MODELS=one)
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" -Models %MODELS%
set RESULT=%errorlevel%
echo.
if not %RESULT%==0 (
  echo  Setup did not finish. The reason is above. Run it again to continue.
  pause
  exit /b %RESULT%
)
echo  Done. Emancipated opens now, and is in the Start menu and on the desktop.
start "" "%APPDATA%\Microsoft\Windows\Start Menu\Programs\Emancipated.lnk"
"%SystemRoot%\System32\timeout.exe" /t 5 >nul
exit /b 0
