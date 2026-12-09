# Builds the app into dist\Peeping-Setup-<version>.exe. ffmpeg is not bundled.
# Requires: Inno Setup 6.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

$iscc = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 not found.' }

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'Build failed.' }
& $iscc /Qp "/DVersion=$version" installer\peeping.iss
if ($LASTEXITCODE -ne 0) { throw 'Installer build failed.' }
Get-Item "dist\Peeping-Setup-$version.exe"
