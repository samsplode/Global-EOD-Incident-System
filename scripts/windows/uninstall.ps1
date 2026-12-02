param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "Programs\Global EOD Incident System")
)

$ErrorActionPreference = "Stop"
$InstallDir = [System.IO.Path]::GetFullPath($InstallDir)
$expectedDir = [System.IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA "Programs\Global EOD Incident System"))
if ($InstallDir -ne $expectedDir) {
    throw "Uninstall is limited to the default per-user installation directory: $expectedDir"
}
if (Test-Path -LiteralPath $InstallDir) {
    Remove-Item -LiteralPath $InstallDir -Recurse -Force
    Write-Host "Removed $InstallDir"
}
