@echo off
rem Double-click to rebuild Personal Assistant after code updates, then start it.
rem Close Jarvis first so the .exe can be replaced.
cd /d "%~dp0"
cargo build --release
if not errorlevel 1 goto run
echo.
echo First build attempt failed - retrying more slowly...
echo.
cargo build --release -j 2
if not errorlevel 1 goto run
echo.
echo Build failed - send Claude a screenshot of this window.
rustc --version
pause
exit /b 1
:run
start "" "%~dp0target\release\personal-assistant.exe"
