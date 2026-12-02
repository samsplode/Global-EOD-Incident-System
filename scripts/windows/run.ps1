$ErrorActionPreference = "Stop"

$binary = Join-Path $PSScriptRoot "global-eod-incident-system.exe"
if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) {
    throw "Global EOD Incident System executable not found: $binary"
}

& $binary
exit $LASTEXITCODE
