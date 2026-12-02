$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$manifest = Get-Content (Join-Path $repoRoot "Cargo.toml") -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    throw "Could not read the package version from Cargo.toml."
}
$version = $Matches[1]

$rustHost = (& rustc -vV | Select-String '^host: ').ToString().Substring(6)
if ($LASTEXITCODE -ne 0 -or $rustHost -notmatch '^x86_64-pc-windows-') {
    throw "A 64-bit Windows Rust toolchain is required; detected '$rustHost'."
}

Push-Location $repoRoot
try {
    & cargo build --locked --release
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE."
    }
}
finally {
    Pop-Location
}

$distDir = Join-Path $repoRoot "dist"
New-Item -ItemType Directory -Force -Path $distDir | Out-Null
$artifactName = "global-eod-incident-system-$version-$rustHost"
$stageDir = Join-Path $distDir $artifactName
$archivePath = Join-Path $distDir "$artifactName.zip"

if (Test-Path $stageDir) {
    Remove-Item -LiteralPath $stageDir -Recurse -Force
}
if (Test-Path $archivePath) {
    Remove-Item -LiteralPath $archivePath -Force
}

New-Item -ItemType Directory -Force -Path (Join-Path $stageDir "migrations") | Out-Null
Copy-Item (Join-Path $repoRoot "target\release\global-eod-incident-system.exe") $stageDir
Copy-Item (Join-Path $repoRoot "migrations\0001_platform_core.sql") (Join-Path $stageDir "migrations")
Copy-Item (Join-Path $repoRoot "scripts\windows\install.ps1") $stageDir
Copy-Item (Join-Path $repoRoot "scripts\windows\uninstall.ps1") $stageDir
Copy-Item (Join-Path $repoRoot "scripts\windows\run.ps1") $stageDir
Copy-Item (Join-Path $repoRoot "packaging\INSTALL.txt") $stageDir

Compress-Archive -Path (Join-Path $stageDir "*") -DestinationPath $archivePath
Write-Host "Created $archivePath"
