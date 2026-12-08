# Personal Assistant setup: installs Ollama, downloads the model, builds the app.
# Run from this folder:  powershell -ExecutionPolicy Bypass -File .\setup.ps1
$ErrorActionPreference = "Stop"
$Model = "qwen3.5:27b"

function Refresh-Path {
    $env:Path = [Environment]::GetEnvironmentVariable("Path", "Machine") + ";" +
                [Environment]::GetEnvironmentVariable("Path", "User")
}

Write-Host "== 1/3 Ollama ==" -ForegroundColor Cyan
if (-not (Get-Command ollama -ErrorAction SilentlyContinue)) {
    winget install --id Ollama.Ollama -e --accept-source-agreements --accept-package-agreements
    Refresh-Path
} else {
    Write-Host "Ollama already installed."
}

# Make sure the Ollama server is running before pulling the model.
try {
    Invoke-WebRequest -UseBasicParsing http://localhost:11434/api/tags -TimeoutSec 3 | Out-Null
} catch {
    Write-Host "Starting Ollama server..."
    Start-Process ollama -ArgumentList "serve" -WindowStyle Hidden
    Start-Sleep -Seconds 8
}

Write-Host "== 2/3 Model $Model (about 17 GB) ==" -ForegroundColor Cyan
ollama pull $Model

# Voice input builds whisper.cpp from source, which needs CMake.
if (-not (Get-Command cmake -ErrorAction SilentlyContinue)) {
    winget install --id Kitware.CMake -e --accept-source-agreements --accept-package-agreements
    Refresh-Path
    if (-not (Get-Command cmake -ErrorAction SilentlyContinue)) { $env:Path += ";C:\Program Files\CMake\bin" }
}

Write-Host "== 3/3 Building the app ==" -ForegroundColor Cyan
# ...and LLVM (libclang) to generate its C bindings.
if (-not (Test-Path "C:\Program Files\LLVM\bin\libclang.dll")) {
    winget install --id LLVM.LLVM -e --accept-source-agreements --accept-package-agreements
}
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
cargo build --release

Write-Host ""
Write-Host "Done. Start it with: .\target\release\personal-assistant.exe" -ForegroundColor Green
