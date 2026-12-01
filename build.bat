@echo off
setlocal
cd /d "%~dp0"
title Building Server Smithy (Rust)
echo.
echo  Server Smithy 3.0 (Rust) - build
echo  ================================
echo.

set "TC=stable-x86_64-pc-windows-gnu"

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
    "%TEMP%\rustup-init.exe" -y --profile minimal --default-toolchain %TC% || (echo Rust install failed. & pause & exit /b 1)
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
  )
)

rem The GNU toolchain ships its own linker, so Visual Studio isn't needed.
rustup toolchain list | findstr /c:"%TC%" >nul || rustup toolchain install %TC% --profile minimal || (echo Toolchain install failed. & pause & exit /b 1)

echo  Building (about a minute the first time)...
cargo +%TC% build --release
if errorlevel 1 (
  echo  Retrying without the built-in icon...
  set SMITHY_NO_ICON=1
  cargo +%TC% build --release || (echo. & echo  Build failed - see the messages above. & pause & exit /b 1)
)

copy /y "target\release\server-smithy.exe" "Server Smithy.exe" >nul
echo.
echo  Done! "Server Smithy.exe" is in this folder:
echo    %CD%
echo  Double-click it to open Server Smithy. You can pin it to Start or the taskbar.
echo.
if /i not "%~1"=="nopause" pause
