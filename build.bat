@echo off
setlocal
cd /d "%~dp0"
title Building Server Smithy
echo.
echo  Server Smithy - build
echo  =====================
echo.

where rustup >nul 2>nul
if errorlevel 1 (
  if exist "%USERPROFILE%\.cargo\bin\rustup.exe" (
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
  ) else (
    echo  Rust isn't installed yet. This will download the official Rust installer
    echo  from https://win.rustup.rs and install Rust for your user account.
    echo.
    choice /m "  Install Rust now"
    if errorlevel 2 exit /b 1
    curl -fsSL -o "%TEMP%\rustup-init.exe" https://win.rustup.rs/x86_64 || (echo Download failed. & pause & exit /b 1)
    "%TEMP%\rustup-init.exe" -y --profile minimal || (echo Rust install failed. & pause & exit /b 1)
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
  )
)

rem Any Windows toolchain works. The MSVC one needs the free "Desktop development with C++" build tools.
echo  Building (a few minutes the first time)...
cargo build --release || (echo. & echo  Build failed - see the messages above. & pause & exit /b 1)

copy /y "target\release\server-smithy.exe" "Server Smithy.exe" >nul
echo.
echo  Done! "Server Smithy.exe" is in this folder:
echo    %CD%
echo  Double-click it to open Server Smithy. You can pin it to Start or the taskbar.
echo.
if /i not "%~1"=="nopause" pause
