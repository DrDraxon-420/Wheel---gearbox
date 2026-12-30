# Builds Wheel + Gearbox and makes the zip to share: the DLL, the readme, changelog and license, and the source
# (GPL: whoever passes the DLL on passes the source with it).
#
#   powershell -ExecutionPolicy Bypass -File make-release.ps1
#
# Leaves dist\wheel-gearbox-<version>.zip. Copy the DLL from it into jaxe's bin\mods\ to install.

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
Write-Host "Wheel + Gearbox $version"

cargo build --locked --release
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$stage = Join-Path 'dist' "wheel-gearbox-$version"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Path $stage | Out-Null

Copy-Item 'target\release\wheel_gearbox.dll' $stage
if (Test-Path 'target\release\wheel-setup.exe') { Copy-Item 'target\release\wheel-setup.exe' $stage }
Copy-Item README.md, INSTALL.md, FFB-TUNING.md, CREDITS.md, NOTES.md, CHANGELOG.md, LICENSE, SIMHUB-HANDOFF.md, radio-names.ini.example, TEST-RESULTS.txt $stage
Copy-Item licenses -Destination $stage -Recurse

# The source, as it was built.
$src = Join-Path $stage 'source'
New-Item -ItemType Directory -Path $src | Out-Null
Copy-Item Cargo.toml, Cargo.lock, README.md, INSTALL.md, FFB-TUNING.md, CREDITS.md, NOTES.md, CHANGELOG.md, LICENSE, make-release.ps1, BUILD-TEST.cmd, SIMHUB-HANDOFF.md, radio-names.ini.example, TEST-RESULTS.txt $src
Copy-Item src -Destination $src -Recurse

$zip = Join-Path 'dist' "wheel-gearbox-$version.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
Write-Host "Made $zip"
