@echo off
rem Server Smithy installer step (runs from inside ServerSmithy-Setup.exe).
setlocal
title Installing Server Smithy
set "SRC=%~dp0"
set "DEST=%LOCALAPPDATA%\Programs\Server Smithy"
set "EXE=%DEST%\Server Smithy.exe"
set "STARTMENU=%APPDATA%\Microsoft\Windows\Start Menu\Programs"
set "KEY=HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\ServerSmithy"

echo.
echo  Installing Server Smithy ...
echo.

rem If an older copy is running, stop its servers safely and close it first.
if exist "%EXE%" (
  echo  Closing the running copy and stopping its servers safely...
  "%EXE%" --quit
)

if not exist "%DEST%" mkdir "%DEST%"
copy /y "%SRC%ServerSmithy.exe" "%EXE%" >nul || goto :fail
copy /y "%SRC%uninstall.cmd" "%DEST%\uninstall.cmd" >nul
copy /y "%SRC%README.txt" "%DEST%\README.txt" >nul
copy /y "%SRC%anvil.ico" "%DEST%\anvil.ico" >nul

echo  Making shortcuts...
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$w=New-Object -ComObject WScript.Shell;" ^
  "foreach($p in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))){" ^
  " $s=$w.CreateShortcut($p+'\Server Smithy.lnk'); $s.TargetPath=$env:LOCALAPPDATA+'\Programs\Server Smithy\Server Smithy.exe';" ^
  " $s.WorkingDirectory=$env:LOCALAPPDATA+'\Programs\Server Smithy'; $s.Description='Minecraft server manager'; $s.IconLocation=$env:LOCALAPPDATA+'\Programs\Server Smithy\Server Smithy.exe,0'; $s.Save() }"

rem Show up in Settings > Apps so it can be uninstalled normally.
ie4uinit.exe -show >nul 2>nul
reg add "%KEY%" /v DisplayName /d "Server Smithy" /f >nul
reg add "%KEY%" /v DisplayVersion /d "3.1.1" /f >nul
reg add "%KEY%" /v Publisher /d "Server Smithy" /f >nul
reg add "%KEY%" /v DisplayIcon /d "\"%EXE%\"" /f >nul
reg add "%KEY%" /v InstallLocation /d "%DEST%" /f >nul
reg add "%KEY%" /v UninstallString /d "\"%SystemRoot%\System32\cmd.exe\" /c \"%DEST%\uninstall.cmd\"" /f >nul
reg add "%KEY%" /v NoModify /t REG_DWORD /d 1 /f >nul
reg add "%KEY%" /v NoRepair /t REG_DWORD /d 1 /f >nul

echo.
echo  Done. Starting Server Smithy...
start "" "%EXE%"
exit /b 0

:fail
echo.
echo  Couldn't copy Server Smithy into %DEST%.
echo  Close Server Smithy if it's open and run the installer again.
pause
exit /b 1
