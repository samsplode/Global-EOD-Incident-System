param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "Programs\Global EOD Incident System")
)

$ErrorActionPreference = "Stop"
$sourceDir = $PSScriptRoot
$requiredFiles = @("global-eod-incident-system.exe", "run.ps1", "uninstall.ps1", "INSTALL.txt")
foreach ($file in $requiredFiles) {
    if (-not (Test-Path -LiteralPath (Join-Path $sourceDir $file) -PathType Leaf)) {
        throw "Installer package is missing '$file'. Extract the complete package before installing."
    }
}
if (-not (Test-Path -LiteralPath (Join-Path $sourceDir "migrations\0001_platform_core.sql") -PathType Leaf)) {
    throw "Installer package is missing the database migration."
}

$InstallDir = [System.IO.Path]::GetFullPath($InstallDir)
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item -LiteralPath (Join-Path $sourceDir "global-eod-incident-system.exe") -Destination $InstallDir -Force
Copy-Item -LiteralPath (Join-Path $sourceDir "run.ps1") -Destination $InstallDir -Force
Copy-Item -LiteralPath (Join-Path $sourceDir "uninstall.ps1") -Destination $InstallDir -Force
Copy-Item -LiteralPath (Join-Path $sourceDir "INSTALL.txt") -Destination $InstallDir -Force
$installMigrations = Join-Path $InstallDir "migrations"
New-Item -ItemType Directory -Force -Path $installMigrations | Out-Null
Get-ChildItem -LiteralPath (Join-Path $sourceDir "migrations") -File |
    Copy-Item -Destination $installMigrations -Force

Write-Host "Installed Global EOD Incident System to $InstallDir"
Write-Host 'On first startup, set $env:BOOTSTRAP_ADMIN_USERNAME and $env:BOOTSTRAP_ADMIN_PASSWORD (12+ characters).'
Write-Host "Start the API with: $InstallDir\run.ps1"
