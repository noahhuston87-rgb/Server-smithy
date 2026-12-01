@echo off
rem Builds Server Smithy and packs it into one ServerSmithy-Setup.exe
rem using IExpress, which comes with Windows (nothing extra to install).
setlocal
cd /d "%~dp0"
title Making the Server Smithy installer

call build.bat nopause || exit /b 1

set "STAGE=%CD%\installer\stage"
set "OUT=%CD%\ServerSmithy-Setup.exe"
set "SED=%CD%\installer\smithy.sed"
if exist "%STAGE%" rmdir /s /q "%STAGE%"
mkdir "%STAGE%"
copy /y "target\release\server-smithy.exe" "%STAGE%\ServerSmithy.exe" >nul || goto :fail
copy /y "installer\install.cmd" "%STAGE%\install.cmd" >nul || goto :fail
copy /y "installer\uninstall.cmd" "%STAGE%\uninstall.cmd" >nul || goto :fail
copy /y "README.txt" "%STAGE%\README.txt" >nul || goto :fail
copy /y "assets\anvil.ico" "%STAGE%\anvil.ico" >nul || goto :fail
if exist "%OUT%" del "%OUT%"

type nul > "%SED%"
>>"%SED%" echo [Version]
>>"%SED%" echo Class=IEXPRESS
>>"%SED%" echo SEDVersion=3
>>"%SED%" echo [Options]
>>"%SED%" echo PackagePurpose=InstallApp
>>"%SED%" echo ShowInstallProgramWindow=0
>>"%SED%" echo HideExtractAnimation=1
>>"%SED%" echo UseLongFileName=1
>>"%SED%" echo InsideCompressed=0
>>"%SED%" echo CAB_FixedSize=0
>>"%SED%" echo CAB_ResvCodeSigning=0
>>"%SED%" echo RebootMode=N
>>"%SED%" echo InstallPrompt=%%InstallPrompt%%
>>"%SED%" echo DisplayLicense=%%DisplayLicense%%
>>"%SED%" echo FinishMessage=%%FinishMessage%%
>>"%SED%" echo TargetName=%%TargetName%%
>>"%SED%" echo FriendlyName=%%FriendlyName%%
>>"%SED%" echo AppLaunched=%%AppLaunched%%
>>"%SED%" echo PostInstallCmd=%%PostInstallCmd%%
>>"%SED%" echo AdminQuietInstCmd=%%AdminQuietInstCmd%%
>>"%SED%" echo UserQuietInstCmd=%%UserQuietInstCmd%%
>>"%SED%" echo SourceFiles=SourceFiles
>>"%SED%" echo [Strings]
>>"%SED%" echo InstallPrompt=Install Server Smithy?
>>"%SED%" echo DisplayLicense=
>>"%SED%" echo FinishMessage=
>>"%SED%" echo TargetName=%OUT%
>>"%SED%" echo FriendlyName=Server Smithy Setup
>>"%SED%" echo AppLaunched=cmd.exe /c install.cmd
>>"%SED%" echo PostInstallCmd=^<None^>
>>"%SED%" echo AdminQuietInstCmd=
>>"%SED%" echo UserQuietInstCmd=
>>"%SED%" echo FILE0="install.cmd"
>>"%SED%" echo FILE1="ServerSmithy.exe"
>>"%SED%" echo FILE2="uninstall.cmd"
>>"%SED%" echo FILE3="README.txt"
>>"%SED%" echo FILE4="anvil.ico"
>>"%SED%" echo [SourceFiles]
>>"%SED%" echo SourceFiles0=%STAGE%\
>>"%SED%" echo [SourceFiles0]
>>"%SED%" echo %%FILE0%%=
>>"%SED%" echo %%FILE1%%=
>>"%SED%" echo %%FILE2%%=
>>"%SED%" echo %%FILE3%%=
>>"%SED%" echo %%FILE4%%=

echo  Packing the installer...
"%SystemRoot%\System32\iexpress.exe" /N /Q "%SED%"
if not exist "%OUT%" goto :fail

rmdir /s /q "%STAGE%"
echo.
echo  Installer ready:
echo    %OUT%
echo.
echo  Upload that one file anywhere (Google Drive, Discord, a USB stick...).
echo  On any Windows PC, download it and double-click to install.
echo  Windows may say "Windows protected your PC" because it isn't signed:
echo  click "More info" then "Run anyway".
echo.
if /i not "%~1"=="nopause" pause
exit /b 0

:fail
echo.
echo  Making the installer failed - see the messages above.
pause
exit /b 1
