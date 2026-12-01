@echo off
rem Removes the Server Smithy program. Your servers, worlds and backups in
rem Documents\Server Smithy are NOT touched.
setlocal
title Uninstall Server Smithy
set "DEST=%LOCALAPPDATA%\Programs\Server Smithy"
echo.
echo  This removes the Server Smithy program.
echo  Your servers, worlds and backups in Documents\Server Smithy are kept.
echo.
choice /m "  Uninstall Server Smithy"
if errorlevel 2 exit /b 0

echo  Stopping servers safely...
if exist "%DEST%\Server Smithy.exe" "%DEST%\Server Smithy.exe" --quit

del "%USERPROFILE%\Desktop\Server Smithy.lnk" 2>nul
for /f "usebackq delims=" %%D in (`powershell -NoProfile -Command "[Environment]::GetFolderPath('Desktop')"`) do del "%%D\Server Smithy.lnk" 2>nul
del "%APPDATA%\Microsoft\Windows\Start Menu\Programs\Server Smithy.lnk" 2>nul
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\ServerSmithy" /f >nul 2>nul

echo  Removed. You can close this window.
rem This script lives in the folder being deleted, so delete it from a separate process.
cd /d "%TEMP%"
start "" /min cmd /c "timeout /t 2 /nobreak >nul & rmdir /s /q "%DEST%""
exit /b 0
