[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot

Push-Location $repoRoot
try {
    npm --prefix ui test
    if ($LASTEXITCODE -ne 0) { throw "Frontend tests failed." }

    npm --prefix ui run typecheck
    if ($LASTEXITCODE -ne 0) { throw "Frontend typecheck failed." }

    npm --prefix ui run build
    if ($LASTEXITCODE -ne 0) { throw "Frontend build failed." }

    cargo build -p deveco-bridge-desktop --features custom-protocol
    if ($LASTEXITCODE -ne 0) { throw "Desktop debug build failed." }

    $exe = Join-Path $repoRoot "target\debug\deveco-bridge.exe"
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
        throw "Debug executable was not created: $exe"
    }
    & (Join-Path $PSScriptRoot "verify-windows-icon.ps1") -Executable $exe
    Write-Host "Debug executable: $exe"
}
finally {
    Pop-Location
}
