@echo off
rem Takes Evail's DriveHUD out of the mods folder of vodka or larp-more-better.
if not exist "%~dp0files\setup.ps1" goto unzip
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0files\setup.ps1" uninstall %*
set "CODE=%ERRORLEVEL%"
echo.
pause
exit /b %CODE%
:unzip
echo Unzip the whole download to a folder first, then start uninstall.cmd from there.
pause
exit /b 1
