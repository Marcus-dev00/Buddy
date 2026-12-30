$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
$TargetRoot = Join-Path $env:LOCALAPPDATA "BuddyBuildTarget"
$ReleaseExe = Join-Path $TargetRoot "release\buddy.exe"
$DistRoot = Join-Path $TargetRoot "dist"
$CargoToml = Get-Content (Join-Path $RepoRoot "Cargo.toml") -Raw
if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    throw "Could not parse version from Cargo.toml"
}
$StageName = "Buddy-v$Version-win64-portable"
$StageDir = Join-Path $DistRoot $StageName
$ZipPath = Join-Path $DistRoot "$StageName.zip"

Write-Host "[1/4] Building Buddy v$Version release binary..." -ForegroundColor Cyan
powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "cargo.ps1") build --release
if ($LASTEXITCODE -ne 0) {
    throw "cargo build --release failed with exit code $LASTEXITCODE"
}

Write-Host "[2/4] Staging portable package at $StageDir..." -ForegroundColor Cyan
if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

Copy-Item $ReleaseExe (Join-Path $StageDir "buddy.exe") -Force
if (Test-Path (Join-Path $RepoRoot "README.md")) {
    Copy-Item (Join-Path $RepoRoot "README.md") (Join-Path $StageDir "README.md") -Force
}
if (Test-Path (Join-Path $RepoRoot "README.zh-CN.md")) {
    Copy-Item (Join-Path $RepoRoot "README.zh-CN.md") (Join-Path $StageDir "README.zh-CN.md") -Force
}
if (Test-Path (Join-Path $RepoRoot "LICENSE")) {
    Copy-Item (Join-Path $RepoRoot "LICENSE") (Join-Path $StageDir "LICENSE") -Force
}

$Launcher = @"
@echo off
start "" "%~dp0buddy.exe" --portable
"@
Set-Content -Path (Join-Path $StageDir "START_PORTABLE.cmd") -Value $Launcher -Encoding ASCII

Write-Host "[3/4] Creating zip archive..." -ForegroundColor Cyan
Compress-Archive -Path "$StageDir\*" -DestinationPath $ZipPath -Force

Write-Host "[4/4] Computing checksums..." -ForegroundColor Cyan
$ExeInfo = Get-Item $ReleaseExe
$ZipInfo = Get-Item $ZipPath
$ZipHash = (Get-FileHash $ZipPath -Algorithm SHA256).Hash

Write-Host ""
Write-Host ("EXE : {0} ({1:N0} bytes / {2:N2} MB)" -f $ExeInfo.FullName, $ExeInfo.Length, ($ExeInfo.Length / 1MB)) -ForegroundColor Green
Write-Host ("ZIP : {0} ({1:N0} bytes / {2:N2} MB)" -f $ZipInfo.FullName, $ZipInfo.Length, ($ZipInfo.Length / 1MB)) -ForegroundColor Green
Write-Host ("SHA256: {0}" -f $ZipHash) -ForegroundColor Green
