#Requires -Version 5.1
<#
.SYNOPSIS
Build a local Windows x64 release and package it with FFmpeg DLLs.
.EXAMPLE
.\scripts\build-windows.ps1
.EXAMPLE
.\scripts\build-windows.ps1 -FfmpegDir C:\tools\ffmpeg -Capnp C:\tools\capnp\capnp.exe -Offline
.NOTES
Requires Rust (MSVC), Visual Studio C++ Build Tools and Windows SDK, CMake,
LLVM, Cap'n Proto, and an FFmpeg shared distribution with include/lib/bin.
No GitHub credentials are required. Nothing is uploaded or published.
#>
[CmdletBinding()]
param(
    [string]$FfmpegDir = $env:FFMPEG_DIR,
    [string]$Capnp = $env:CAPNP,
    [string]$OutputDir,
    [switch]$Offline
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ($env:OS -ne 'Windows_NT') {
    throw 'Run this script on Windows.'
}

$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not $OutputDir) { $OutputDir = Join-Path $repoRoot 'dist' }
if (-not $FfmpegDir) {
    # Matches the local default in .cargo/config.toml.
    $FfmpegDir = 'C:\Distrib\ffmpeg-n8.1-latest-win64-gpl-shared-8.1'
}

foreach ($tool in @('cargo', 'cmake', 'clang')) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        throw "Required tool '$tool' was not found in PATH."
    }
}

$FfmpegDir = (Resolve-Path -LiteralPath $FfmpegDir).Path
foreach ($folder in @('include', 'lib', 'bin')) {
    if (-not (Test-Path -LiteralPath (Join-Path $FfmpegDir $folder) -PathType Container)) {
        throw "FFmpeg directory is missing '$folder': $FfmpegDir. Use -FfmpegDir with a shared development distribution."
    }
}
$dlls = @(Get-ChildItem -LiteralPath (Join-Path $FfmpegDir 'bin') -Filter '*.dll' -File)
if ($dlls.Count -eq 0) { throw "No FFmpeg DLLs found in $FfmpegDir\bin." }

if (-not $Capnp) { $Capnp = $env:CAPNP_PATH }
if (-not $Capnp) {
    $capnpCommand = Get-Command capnp.exe -ErrorAction SilentlyContinue
    if ($capnpCommand) { $Capnp = $capnpCommand.Source }
    elseif (Test-Path -LiteralPath 'C:\Distrib\capnp\capnp.exe') {
        $Capnp = 'C:\Distrib\capnp\capnp.exe'
    }
}
if (-not $Capnp -or -not (Test-Path -LiteralPath $Capnp -PathType Leaf)) {
    throw "Cap'n Proto compiler not found. Pass -Capnp with the full path to capnp.exe."
}
$Capnp = (Resolve-Path -LiteralPath $Capnp).Path
$OutputDir = [System.IO.Path]::GetFullPath($OutputDir)

$savedEnvironment = @{}
foreach ($name in @('FFMPEG_DIR', 'CAPNP', 'PATH')) {
    $savedEnvironment[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}

Push-Location $repoRoot
try {
    $env:FFMPEG_DIR = $FfmpegDir
    $env:CAPNP = $Capnp
    $env:PATH = "$(Join-Path $FfmpegDir 'bin');$env:PATH"

    $targetDir = Join-Path $repoRoot 'target'
    $target = 'x86_64-pc-windows-msvc'
    $cargoArgs = @('build', '--release', '-p', 'glyph-messenger', '--locked', '--target', $target, '--target-dir', $targetDir)
    if ($Offline) { $cargoArgs += '--offline' }

    Write-Host 'Building Glyph for Windows x64...'
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw "Cargo build failed (exit code $LASTEXITCODE)." }

    $binary = Join-Path $targetDir "$target\release\glyph-messenger.exe"
    if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) {
        throw "Build output not found: $binary"
    }

    # A fresh staging directory avoids mixing files from previous builds.
    $buildId = '{0}-{1}' -f (Get-Date -Format 'yyyyMMdd-HHmmss'), ([guid]::NewGuid().ToString('N').Substring(0, 8))
    $packageName = "glyph-windows-x86_64-$buildId"
    $stage = Join-Path $OutputDir $packageName
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    Copy-Item -LiteralPath $binary -Destination $stage
    foreach ($dll in $dlls) {
        Copy-Item -LiteralPath $dll.FullName -Destination $stage
    }

    $archive = Join-Path $OutputDir "$packageName.zip"
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $archive
    $hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $packageName.zip" | Set-Content -LiteralPath "$archive.sha256" -Encoding ascii

    Write-Host "Portable folder: $stage"
    Write-Host "Archive: $archive"
    Write-Host "Checksum: $archive.sha256"
}
finally {
    foreach ($name in $savedEnvironment.Keys) {
        [Environment]::SetEnvironmentVariable($name, $savedEnvironment[$name], 'Process')
    }
    Pop-Location
}
