param([switch]$EnableTestSigning)
$ErrorActionPreference = 'Stop'
if (-not $EnableTestSigning) {
    Write-Output 'No changes made. -EnableTestSigning explicitly allows test-signed kernel drivers after the next restart.'
    exit 0
}
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) { throw 'Run this script from an Administrator PowerShell.' }
$result = & bcdedit.exe /set testsigning on 2>&1
$resultText = $result | Out-String
$status = $LASTEXITCODE
$reportDir = Join-Path $env:LOCALAPPDATA 'LotusAir'
New-Item -ItemType Directory -Path $reportDir -Force | Out-Null
@{ exitCode = $status; output = $resultText; restartRequired = ($status -eq 0) } |
    ConvertTo-Json | Set-Content -LiteralPath (Join-Path $reportDir 'driver-testmode-result.json') -Encoding UTF8
if ($status -ne 0) { throw "BCDEdit failed: $resultText" }
Write-Output 'Test signing enabled for the next boot. Restart Windows manually when convenient.'
# Deliberately do not restart Windows, disable security features, or load the
# driver before the user has restarted into the selected boot configuration.
