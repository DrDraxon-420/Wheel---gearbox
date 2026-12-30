# Builds Wheel + Gearbox and makes the zip to share: the DLL, the readme, changelog and license, and the source
# (GPL: whoever passes the DLL on passes the source with it).
#
#   powershell -ExecutionPolicy Bypass -File make-release.ps1
#
# Leaves dist\wheel-gearbox-<version>.zip. jaxe: copy the DLL from it into bin\mods\. WingVIn: copy the folder WingVIn\wheel_gearbox
# from it into its mods folder (the same DLL, with the info file WingVIn reads).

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

# WingVIn's package: a folder of its own with the same DLL. Plain ASCII, so no byte order mark can trip its reader.
$wing = Join-Path $stage 'WingVIn\wheel_gearbox'
New-Item -ItemType Directory -Path $wing | Out-Null
Copy-Item 'target\release\wheel_gearbox.dll' $wing
Copy-Item 'wingvin\README.md' $wing
(Get-Content 'wingvin\mod.toml') -replace '^version = .*', "version = `"$version`"" | Set-Content -Path (Join-Path $wing 'mod.toml') -Encoding Ascii

# The source, as it was built.
$src = Join-Path $stage 'source'
New-Item -ItemType Directory -Path $src | Out-Null
Copy-Item Cargo.toml, Cargo.lock, README.md, INSTALL.md, FFB-TUNING.md, CREDITS.md, NOTES.md, CHANGELOG.md, LICENSE, make-release.ps1, BUILD-TEST.cmd, SIMHUB-HANDOFF.md, radio-names.ini.example, TEST-RESULTS.txt $src
Copy-Item src, licenses, wingvin -Destination $src -Recurse

$zip = Join-Path 'dist' "wheel-gearbox-$version.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
Write-Host "Made $zip"
