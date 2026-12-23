# Capture the real CLAP editor twice without using an audio device.
param([switch]$Check)
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    cargo build --locked --release -p polarity_spectrata --lib --features screenshot
    if ($LASTEXITCODE) { throw 'CLAP build failed' }
    $output = 'target/screenshots'
    $baseline = 'screenshots/spectrata_active_windows.png'
    New-Item -ItemType Directory -Force -Path $output | Out-Null
    foreach ($pass in 1, 2) {
        for ($attempt = 0; $attempt -lt 3; $attempt++) {
            python scripts/capture_clap.py "$output/$pass.png"
            if ($LASTEXITCODE -ne 8) { break }
        }
        if ($LASTEXITCODE) { throw "Capture $pass failed" }
    }
    $hash = (Get-FileHash "$output/1.png").Hash
    if ($hash -ne (Get-FileHash "$output/2.png").Hash) {
        throw 'Captures differ. Check the visible editor and pointer position.'
    }
    if ($Check) {
        if ($hash -ne (Get-FileHash $baseline).Hash) { throw 'Screenshot differs from baseline' }
    } else {
        New-Item -ItemType Directory -Force -Path screenshots | Out-Null
        Copy-Item "$output/1.png" $baseline
    }
    Write-Output "$hash  $baseline"
} finally {
    Pop-Location
}
