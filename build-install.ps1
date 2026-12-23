#Requires -Version 5.1
<#
.SYNOPSIS
Build the release version and install CLAP and VST3 system-wide on Windows.
.EXAMPLE
.\build-install.ps1
.EXAMPLE
.\build-install.ps1 -WhatIf
#>
[CmdletBinding(SupportsShouldProcess = $true)]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ($env:OS -ne 'Windows_NT') {
    throw 'This installer requires Windows.'
}

$clapDirectory = 'C:\Program Files\Common Files\CLAP'
$vst3Directory = 'C:\Program Files\Common Files\VST3'

if (-not $PSCmdlet.ShouldProcess(
    "$clapDirectory and $vst3Directory",
    'Build the release version and overwrite the installed Spectrata plugins'
)) {
    return
}

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($identity)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run PowerShell as Administrator, then run this script again.'
}

Get-Command rustup -ErrorAction Stop | Out-Null
$targetDirectory = Join-Path $PSScriptRoot 'target'
$previousTargetDirectory = [Environment]::GetEnvironmentVariable('CARGO_TARGET_DIR', 'Process')

Push-Location -LiteralPath $PSScriptRoot
try {
    # Keep cargo metadata, the bundler and installation sources on the same path.
    [Environment]::SetEnvironmentVariable('CARGO_TARGET_DIR', $targetDirectory, 'Process')
    Write-Host 'Building the release version. Close DAWs and the standalone before installation.'
    & rustup run stable cargo xtask bundle polarity_spectrata --release
    if ($LASTEXITCODE -ne 0) {
        throw "Release build failed (exit code $LASTEXITCODE). Nothing was installed."
    }

    $bundleDirectory = Join-Path $targetDirectory 'bundled'
    $clapSource = Join-Path $bundleDirectory 'Spectrata.clap'
    $vst3Source = Join-Path $bundleDirectory 'Spectrata.vst3'
    $vst3Binary = 'Contents\x86_64-win\Spectrata.vst3'

    foreach ($source in @($clapSource, (Join-Path $vst3Source $vst3Binary))) {
        if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
            throw "Expected build artifact is missing: $source. Nothing was installed."
        }
    }

    New-Item -ItemType Directory -Force -Path $clapDirectory, $vst3Directory | Out-Null
    Copy-Item -LiteralPath $clapSource -Destination $clapDirectory -Force
    Copy-Item -LiteralPath $vst3Source -Destination $vst3Directory -Recurse -Force

    $clapDestination = Join-Path $clapDirectory 'Spectrata.clap'
    $vst3Destination = Join-Path $vst3Directory "Spectrata.vst3\$vst3Binary"
    foreach ($pair in @(
        @{ Source = $clapSource; Destination = $clapDestination },
        @{ Source = (Join-Path $vst3Source $vst3Binary); Destination = $vst3Destination }
    )) {
        if ((Get-FileHash -LiteralPath $pair.Source -Algorithm SHA256).Hash -ne
            (Get-FileHash -LiteralPath $pair.Destination -Algorithm SHA256).Hash) {
            throw "Installed binary verification failed: $($pair.Destination)"
        }
    }

    Write-Host "Installed and verified CLAP: $clapDestination"
    Write-Host "Installed and verified VST3: $(Join-Path $vst3Directory 'Spectrata.vst3')"
    Write-Host 'Restart your DAW to load the new version.'
}
finally {
    [Environment]::SetEnvironmentVariable('CARGO_TARGET_DIR', $previousTargetDirectory, 'Process')
    Pop-Location
}
