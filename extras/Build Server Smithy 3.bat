@echo off
rem Builds Server Smithy 3.0 (Rust) from the "rust" folder and puts
rem "Server Smithy.exe" here, next to the old app's settings so it can import them.
rem Nothing of the old Java app or your servers is removed.
setlocal
cd /d "%~dp0rust"
call build.bat nopause || exit /b 1
cd /d "%~dp0"
copy /y "rust\assets\anvil.ico" "anvil.ico" >nul
copy /y "rust\assets\anvil.png" "anvil.png" >nul
copy /y "rust\target\release\server-smithy.exe" "Server Smithy.exe" >nul || (echo Copy failed - is Server Smithy 3 open? Close it and try again. & pause & exit /b 1)
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$w=New-Object -ComObject WScript.Shell;" ^
  "foreach($p in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))){" ^
  " $s=$w.CreateShortcut($p+'\Server Smithy 3.lnk'); $s.TargetPath='%~dp0Server Smithy.exe'; $s.WorkingDirectory='%~dp0'; $s.IconLocation='%~dp0Server Smithy.exe,0'; $s.Save() }"
rem Make Windows redraw shortcut icons right away.
ie4uinit.exe -show >nul 2>nul
echo.
echo  Server Smithy 3 is ready: "%~dp0Server Smithy.exe"
echo  Shortcuts "Server Smithy 3" were added to your Desktop and Start menu.
echo.
echo  IMPORTANT: close the old Server Smithy (and stop its servers) before
echo  opening the new one, so two apps don't run the same servers.
echo.
pause
