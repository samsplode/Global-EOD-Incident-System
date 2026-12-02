$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$desktopDir = Join-Path $repoRoot "desktop"
if (-not (Test-Path (Join-Path $desktopDir "node_modules\@tauri-apps\cli"))) {
    throw "Desktop dependencies are missing. Run 'npm.cmd install' from the desktop directory first."
}
if (-not (Get-Command link.exe -ErrorAction SilentlyContinue)) {
    throw "The MSVC linker is not available. Run this from a Visual Studio Developer PowerShell or use build-desktop-windows.cmd."
}

Push-Location $desktopDir
try {
    & npm.cmd run tauri:build
    if ($LASTEXITCODE -ne 0) {
        throw "Tauri build failed with exit code $LASTEXITCODE."
    }
}
finally {
    Pop-Location
}

$bundleDir = Join-Path $desktopDir "src-tauri\target\release\bundle\nsis"
$installer = Get-ChildItem -LiteralPath $bundleDir -Filter "*-setup.exe" -File |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1
if (-not $installer) {
    throw "Tauri completed without producing an NSIS setup executable in $bundleDir."
}

$distDir = Join-Path $repoRoot "dist"
New-Item -ItemType Directory -Force -Path $distDir | Out-Null
$artifactPath = Join-Path $distDir $installer.Name
Copy-Item -LiteralPath $installer.FullName -Destination $artifactPath -Force
Write-Host "Created $artifactPath"
