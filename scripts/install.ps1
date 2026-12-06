param(
    [Parameter(Mandatory=$true)][string]$BinaryPath,
    [switch]$NoLaunch
)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$binary = (Resolve-Path -LiteralPath $BinaryPath).Path
$installDir = Join-Path $env:LOCALAPPDATA 'LotusAir'
$installedExe = Join-Path $installDir 'LotusAir.exe'
New-Item -ItemType Directory -Path $installDir -Force | Out-Null
$backupDir = Join-Path $installDir ('backups\' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path $backupDir -Force | Out-Null
if (Test-Path -LiteralPath $installedExe) {
    Copy-Item -LiteralPath $installedExe -Destination (Join-Path $backupDir 'LotusAir.exe')
}
$startupKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$oldStartup = Get-ItemPropertyValue -LiteralPath $startupKey -Name LotusAir -ErrorAction SilentlyContinue
@{ startup = $oldStartup } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $backupDir 'startup.json') -Encoding UTF8
# Stop only the installed copy, not unrelated processes with similar names.
Get-Process -Name LotusAir -ErrorAction SilentlyContinue | ForEach-Object {
    if ($_.Path -eq $installedExe) { Stop-Process -Id $_.Id -Force }
}
Copy-Item -LiteralPath $binary -Destination $installedExe -Force
$assetDir = Join-Path $installDir 'assets'
New-Item -ItemType Directory -Path $assetDir -Force | Out-Null
foreach ($asset in @('earbuds.png', 'case.png', 'left.png', 'right.png')) {
    Copy-Item -LiteralPath (Join-Path $projectRoot "crates\lotusair-app\assets\$asset") -Destination $assetDir -Force
}
foreach ($name in @('LICENSE', 'THIRD_PARTY_NOTICES.md')) {
    Copy-Item -LiteralPath (Join-Path $projectRoot $name) -Destination $installDir -Force
}
Set-ItemProperty -LiteralPath $startupKey -Name LotusAir -Value ('"' + $installedExe + '"')
Write-Output "Installed: $installedExe"
Write-Output "Previous binary: $backupDir"
if (-not $NoLaunch) { Start-Process -FilePath $installedExe -WindowStyle Hidden }
