# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Wouter Gritter

<#
.SYNOPSIS
    Builds asus-fan-broker.msi.

.DESCRIPTION
    1. Compiles the service in release mode (native MSVC target).
    2. Stages the exe + AsusWinIO64.dll into installer\target\dist\.
    3. Runs `wix build` to produce the MSI.

.PREREQUISITES
    * Rust toolchain (stable-x86_64-pc-windows-msvc recommended).
    * WiX toolset v4+:  dotnet tool install --global wix
    * vendor\AsusWinIO64.dll present (see vendor\NOTICE.md).

.EXAMPLE
    pwsh installer\build-msi.ps1
#>

[CmdletBinding()]
param(
    [string]$Version = "0.1.0"
)

$ErrorActionPreference = "Stop"

# Resolve paths relative to this script (installer\) and the repo root, which
# holds the Cargo project itself.
$InstallerDir = $PSScriptRoot
$RepoRoot     = Split-Path -Parent $InstallerDir
$TargetDir    = Join-Path $InstallerDir "target"
$DistDir      = Join-Path $TargetDir "dist"
$Dll          = Join-Path $RepoRoot "vendor\AsusWinIO64.dll"

Write-Host "==> Building asus-fan-broker (release, MSVC)..."
Push-Location $RepoRoot
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}
finally {
    Pop-Location
}

$Exe = Join-Path $RepoRoot "target\release\asus-fan-broker.exe"
if (-not (Test-Path $Exe)) { throw "service exe not found at $Exe" }
if (-not (Test-Path $Dll)) { throw "AsusWinIO64.dll not found at $Dll" }

Write-Host "==> Staging payload into $DistDir ..."
New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
Copy-Item $Exe -Destination (Join-Path $DistDir "asus-fan-broker.exe") -Force
Copy-Item $Dll -Destination (Join-Path $DistDir "AsusWinIO64.dll")     -Force

$Wxs = Join-Path $InstallerDir "asus-fan-broker.wxs"
$Msi = Join-Path $TargetDir "asus-fan-broker-$Version.msi"

Write-Host "==> Building MSI -> $Msi"
& wix build $Wxs -b $DistDir -arch x64 -d Version=$Version -o $Msi
if ($LASTEXITCODE -ne 0) { throw "wix build failed" }

Write-Host "==> Done: $Msi"
