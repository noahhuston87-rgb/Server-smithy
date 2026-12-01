@echo off
rem Downloads the newest Server Smithy from GitHub and swaps it in next to this file.
rem Your servers, worlds and settings are not touched. The old version is kept as
rem "Server Smithy-previous.exe".
setlocal
cd /d "%~dp0"
title Updating Server Smithy
set "URL=https://github.com/noahhuston87-rgb/Server-smithy/releases/latest/download/Server-Smithy.exe"
set "EXE=%~dp0Server Smithy.exe"
set "NEW=%~dp0Server Smithy.new.exe"

echo.
echo  Server Smithy updater
echo  =====================
echo  Downloading the newest version from GitHub...
curl -fL --retry 2 -o "%NEW%" "%URL%"
if errorlevel 1 (
  echo.
  echo  Download failed. Check your internet connection, or that a release exists at:
  echo    https://github.com/noahhuston87-rgb/Server-smithy/releases
  del "%NEW%" >nul 2>nul
  pause
  exit /b 1
)

if exist "%EXE%" (
  echo  Stopping running servers safely and closing Server Smithy...
  "%EXE%" --quit >nul 2>nul
  timeout /t 3 /nobreak >nul
  copy /y "%EXE%" "%~dp0Server Smithy-previous.exe" >nul
)

set tries=0
:retry
move /y "%NEW%" "%EXE%" >nul && goto ok
set /a tries+=1
if %tries% gtr 20 (
  echo  Couldn't replace Server Smithy.exe - close it and run this again.
  pause
  exit /b 1
)
timeout /t 2 /nobreak >nul
goto retry

:ok
echo.
echo  Updated! Starting Server Smithy...
start "" "%EXE%"
timeout /t 2 /nobreak >nul
