[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string] $Executable,

    [string] $Icon = (Join-Path $PSScriptRoot "..\src-tauri\icons\icon.ico")
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

function Get-IconPixelHash {
    param(
        [Parameter(Mandatory)]
        [System.Drawing.Icon] $IconData
    )

    $bitmap = $IconData.ToBitmap()
    try {
        if ($bitmap.Width -ne 32 -or $bitmap.Height -ne 32) {
            throw "Expected a 32x32 icon, got $($bitmap.Width)x$($bitmap.Height)."
        }

        $pixels = [byte[]]::new($bitmap.Width * $bitmap.Height * 4)
        $offset = 0
        for ($y = 0; $y -lt $bitmap.Height; $y++) {
            for ($x = 0; $x -lt $bitmap.Width; $x++) {
                $color = $bitmap.GetPixel($x, $y)
                $pixels[$offset++] = $color.A
                $pixels[$offset++] = $color.R
                $pixels[$offset++] = $color.G
                $pixels[$offset++] = $color.B
            }
        }

        $sha256 = [System.Security.Cryptography.SHA256]::Create()
        try {
            return [Convert]::ToHexString($sha256.ComputeHash($pixels))
        }
        finally {
            $sha256.Dispose()
        }
    }
    finally {
        $bitmap.Dispose()
    }
}

$executablePath = (Resolve-Path -LiteralPath $Executable).Path
$iconPath = (Resolve-Path -LiteralPath $Icon).Path
$actualIcon = [System.Drawing.Icon]::ExtractAssociatedIcon($executablePath)
if ($null -eq $actualIcon) {
    throw "Executable has no associated icon: $executablePath"
}
$expectedIcon = [System.Drawing.Icon]::new($iconPath, 32, 32)

try {
    $actualHash = Get-IconPixelHash -IconData $actualIcon
    $expectedHash = Get-IconPixelHash -IconData $expectedIcon
    if ($actualHash -ne $expectedHash) {
        throw @"
Executable icon does not match $iconPath.
Actual:   $actualHash
Expected: $expectedHash
"@
    }
}
finally {
    $actualIcon.Dispose()
    $expectedIcon.Dispose()
}

Write-Host "Verified Windows executable icon: $executablePath"
