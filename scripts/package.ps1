param([Parameter(Mandatory=$true)][string]$BinaryPath)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$package = Join-Path $root 'dist\LotusAir-windows-x64'
New-Item -ItemType Directory -Path (Join-Path $package 'driver') -Force | Out-Null
Copy-Item -LiteralPath $BinaryPath -Destination (Join-Path $package 'LotusAir.exe') -Force
foreach ($name in @('LICENSE', 'THIRD_PARTY_NOTICES.md')) { Copy-Item -LiteralPath (Join-Path $root $name) -Destination $package -Force }
foreach ($name in @('NTPodsAAP.sys','NTPodsAAP.inf','ntpodsaap.cat','LICENSE','ORIGIN.md')) { Copy-Item -LiteralPath (Join-Path $root "driver\ntpods\$name") -Destination (Join-Path $package 'driver') -Force }
foreach ($name in @('prepare-aap.ps1','verify-and-activate.ps1')) { Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination $package -Force }
@'
LotusAir / native Slint / Windows x64

LotusAir.exe contains all animation frames; no WebView2 or project directory is required.
First launch shows the panel; --background starts in the tray without a terminal.

Driver preparation (Administrator):
  powershell -ExecutionPolicy Bypass -File .\prepare-aap.ps1 -ReportDirectory "$env:LOCALAPPDATA\LotusAir"
Requires Secure Boot off, BitLocker protection off, a trusted local test certificate,
and Test Mode followed by a restart. This enables test-signed kernel code system-wide.
Does not disable Memory Integrity, Defender, or code-integrity policies.

After reboot, connect and wear both AirPods, close other AirPods controllers, then run:
  powershell -ExecutionPolicy Bypass -File .\verify-and-activate.ps1
Verification temporarily changes volume by 1% and cycles the four listening modes,
then restores both. Activation requires real AAP mode responses. Failures leave the
previous installed binary/startup entry intact. See %LOCALAPPDATA%\LotusAir\readiness.json
and activation.json. Other model-specific features still require manual testing.

Source: D:\MyProject\lotus-air (this build). GPL-3.0; see LICENSE and notices.
Driver provenance and upstream source are in driver\ORIGIN.md.
'@ | Set-Content -LiteralPath (Join-Path $package 'README.txt') -Encoding UTF8
Get-ChildItem $package -Recurse -File | Where-Object Name -ne 'SHA256SUMS.txt' | ForEach-Object {
    $hash = Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256
    $hash.Hash + '  ' + $_.FullName.Substring($package.Length + 1)
} | Set-Content (Join-Path $package 'SHA256SUMS.txt')
$zip = Join-Path $root 'dist\LotusAir-windows-x64.zip'
Compress-Archive -Path $package -DestinationPath $zip -Force
Write-Output $package
Write-Output $zip
