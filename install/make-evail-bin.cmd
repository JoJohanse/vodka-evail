@echo off
setlocal
rem Only for installing by hand: install.cmd does this for you.
rem Makes evail.bin from YOUR OWN game file: drag game_scarlett_master.exe (or the folder it is in)
rem onto this file, or start it and paste the path. evail.bin is written next to this file.
set "GAME=%~1"
if not defined GAME set /p "GAME=Path to your game_scarlett_master.exe (or its folder): "
if not defined GAME goto nogame
set "GAME=%GAME:"=%"
if not exist "%GAME%" goto notfound
"%~dp0evail-pack.exe" "%GAME%" "%~dp0evail.bin"
if errorlevel 1 goto failed
echo.
echo Done: evail.bin is next to this file. Copy it and vodka.exe into your vodka folder (see INSTALL.txt).
pause
exit /b 0
:nogame
echo No game file given.
pause
exit /b 1
:notfound
echo Not found: "%GAME%"
pause
exit /b 1
:failed
echo.
echo Failed: see the message above.
pause
exit /b 1
