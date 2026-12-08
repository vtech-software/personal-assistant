@echo off
rem Double-click to rebuild Personal Assistant after code updates, then start it.
rem Close Jarvis first so the .exe can be replaced.
cd /d "%~dp0"
rem Voice input builds whisper.cpp, which needs CMake and LLVM (installed once).
where cmake >nul 2>nul
if not errorlevel 1 goto have_cmake
echo Installing CMake - needed once for voice input...
winget install --id Kitware.CMake -e --accept-source-agreements --accept-package-agreements
set "PATH=%PATH%;C:\Program Files\CMake\bin"
:have_cmake
if exist "C:\Program Files\LLVM\bin\libclang.dll" goto have_llvm
echo Installing LLVM - needed once for voice input...
winget install --id LLVM.LLVM -e --accept-source-agreements --accept-package-agreements
:have_llvm
set "LIBCLANG_PATH=C:\Program Files\LLVM\bin"
set WHISPER_DONT_GENERATE_BINDINGS=
rem Build the speech engine with the fast AVX2 instructions every modern CPU has.
set GGML_NATIVE=OFF
set GGML_AVX=ON
set GGML_AVX2=ON
set GGML_FMA=ON
set GGML_F16C=ON
rem One time: rebuild the speech library with these settings.
if exist "target\release\.voice-ok2" goto build
cargo clean -p whisper-rs-sys --release
:build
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
type nul > "target\release\.voice-ok2"
start "" "%~dp0target\release\personal-assistant.exe"
