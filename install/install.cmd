@echo off
rem Puts Evail's DriveHUD in the mods folder of vodka or larp-more-better (or updates it). Double-click it and follow the text.
if not exist "%~dp0files\setup.ps1" goto unzip
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0files\setup.ps1" install %*
set "CODE=%ERRORLEVEL%"
echo.
pause
exit /b %CODE%
:unzip
echo Unzip the whole download to a folder first, then start install.cmd from there.
pause
exit /b 1
