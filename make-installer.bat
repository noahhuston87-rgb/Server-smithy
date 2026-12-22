@echo off
rem Builds Server Smithy and packs it into ServerSmithy-Setup.exe (needs Rust and Inno Setup 6).
setlocal
cd /d "%~dp0"
call build.bat nopause || exit /b 1
set "ISCC=%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe"
if not exist "%ISCC%" set "ISCC=%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe"
if not exist "%ISCC%" (
  echo Inno Setup 6 isn't installed. Get it free from https://jrsoftware.org/isdl.php
  if /i not "%~1"=="nopause" pause
  exit /b 1
)
"%ISCC%" /Qp installer\server-smithy.iss || exit /b 1
echo.
echo  Installer ready: %CD%\ServerSmithy-Setup.exe
if /i not "%~1"=="nopause" pause
