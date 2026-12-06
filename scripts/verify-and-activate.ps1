$ErrorActionPreference = 'Stop'
$data = Join-Path $env:LOCALAPPDATA 'LotusAir'
New-Item -ItemType Directory -Path $data -Force | Out-Null
Start-Transcript -Path (Join-Path $data 'activation.log') -Append | Out-Null
try {
    $exe = Join-Path $PSScriptRoot 'LotusAir.exe'
    $installed = Join-Path $data 'LotusAir.exe'
    # Both copies must release the exclusive Bluetooth interface during verification.
    Get-Process -ErrorAction SilentlyContinue | Where-Object {
        $_.Path -eq $installed -or $_.Path -eq $exe -or $_.Path -like "$env:LOCALAPPDATA\LotusAirPreview\*"
    } | ForEach-Object { Stop-Process -Id $_.Id; $_.WaitForExit(5000) | Out-Null }
    $ready = Join-Path $data 'readiness.json'
    if (Test-Path $ready) { Remove-Item -LiteralPath $ready }
    $process = Start-Process -FilePath $exe -ArgumentList '--verify-device' -PassThru
    if (-not $process.WaitForExit(150000)) { Stop-Process -Id $process.Id; throw 'Hardware verification timed out.' }
    if (-not (Test-Path $ready)) { throw 'Hardware verification did not produce a report.' }
    $report = Get-Content -LiteralPath $ready -Raw | ConvertFrom-Json
    if (-not $report.hardware_control_ready) { throw "Hardware verification failed: $($report.error)" }
    $backup = Join-Path $data ('backups\' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
    New-Item -ItemType Directory -Path $backup -Force | Out-Null
    if (Test-Path $installed) { Copy-Item -LiteralPath $installed -Destination (Join-Path $backup 'LotusAir.exe') }
    $run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    @{ startup = (Get-ItemPropertyValue $run LotusAir -ErrorAction SilentlyContinue) } | ConvertTo-Json | Set-Content (Join-Path $backup 'startup.json') -Encoding UTF8
    Copy-Item -LiteralPath $exe -Destination $installed -Force
    foreach ($name in @('LICENSE','THIRD_PARTY_NOTICES.md')) { Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination $data -Force }
    New-Item -Path $run -Force | Out-Null
    Set-ItemProperty -Path $run -Name LotusAir -Value ('"' + $installed + '" --background')
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'LotusAir.lnk'))
    $shortcut.TargetPath = $installed
    $shortcut.WorkingDirectory = $data
    $shortcut.Save()
    @{ phase = 'activated'; coreHardwareVerified = $true } | ConvertTo-Json | Set-Content (Join-Path $data 'activation.json') -Encoding UTF8
    Start-Process -FilePath $installed
} catch {
    @{ phase = 'blocked'; error = $_.Exception.Message } | ConvertTo-Json | Set-Content (Join-Path $data 'activation.json') -Encoding UTF8
    # Leave a visible, actionable report after logon rather than failing silently.
    Start-Process notepad.exe -ArgumentList ('"' + (Join-Path $data 'activation.json') + '"')
} finally { Stop-Transcript | Out-Null }
