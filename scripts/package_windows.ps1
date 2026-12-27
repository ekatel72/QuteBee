Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent $PSScriptRoot
Push-Location $RootDir
try {
    $Version = (Select-String -Path "Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
    $Arch = if ([Environment]::Is64BitOperatingSystem) { "x86_64" } else { "x86" }
    $DistDir = Join-Path $RootDir "dist"
    $StageDir = Join-Path $DistDir "QuteBee-$Version-windows-$Arch"
    $ZipPath = "$StageDir.zip"

    cargo build --release -p qutebee-gui

    if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
    if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

    Copy-Item "target\release\qutebee.exe" -Destination $StageDir
    Copy-Item "README.md", "LICENSE", "THIRD_PARTY_LICENSES.md" -Destination $StageDir
    Copy-Item "qb-bios" -Destination $StageDir -Recurse

    Compress-Archive -Path "$StageDir\*" -DestinationPath $ZipPath
    Write-Host "Built archive: $ZipPath"
} finally {
    Pop-Location
}