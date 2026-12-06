@echo off
rem Double-click to install Ollama, download the model, and build Personal Assistant.
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0setup.ps1"
echo.
pause
