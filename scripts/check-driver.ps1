# Read-only diagnosis. This script does not change Secure Boot, Test Mode,
# certificates, memory integrity, or the driver's service configuration.
$ErrorActionPreference = 'Continue'
sc.exe query LotusAirL2CAP
sc.exe qc LotusAirL2CAP
$driver = Join-Path (Split-Path -Parent $PSScriptRoot) 'driver\LotusAirDriver.sys'
Get-AuthenticodeSignature -LiteralPath $driver | Format-List Status, StatusMessage, SignerCertificate
Write-Output 'Error 577 means Windows refused the kernel driver signature. A valid Authenticode test signature alone does not mean Windows will load a kernel driver.'
Write-Output 'Use a Microsoft-accepted signed driver, or explicitly configure a test machine for this test-signed driver. Installing the Slint UI cannot change this requirement.'
