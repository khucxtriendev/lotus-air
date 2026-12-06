param([Parameter(Mandatory=$true)][string]$ReportDirectory)
$ErrorActionPreference = 'Stop'
$report = @{ phase = 'starting'; restartRequired = $false }
New-Item -ItemType Directory -Path $ReportDirectory -Force | Out-Null
Start-Transcript -Path (Join-Path $ReportDirectory 'driver-setup.log') -Append | Out-Null
try {
    $admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if (-not $admin) { throw 'Administrator access is required.' }
    $protection = Get-BitLockerVolume -MountPoint $env:SystemDrive
    if ($protection.ProtectionStatus -ne 'Off') {
        throw 'BitLocker protection is active. Boot configuration was not changed; recovery readiness must be handled first.'
    }
    $secureBoot = Get-ItemPropertyValue 'HKLM:\SYSTEM\CurrentControlSet\Control\SecureBoot\State' UEFISecureBootEnabled
    if ($secureBoot -ne 0) { throw 'Secure Boot is enabled. No boot security settings were changed.' }
    $driver = Join-Path $PSScriptRoot 'driver'
    $legacy = Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Services\LotusAirL2CAP' -ErrorAction SilentlyContinue
    @{ legacyStart = $legacy.Start; legacyImagePath = $legacy.ImagePath } | ConvertTo-Json |
        Set-Content (Join-Path $ReportDirectory 'previous-driver.json') -Encoding UTF8
    & bcdedit.exe /enum '{current}' | Out-File (Join-Path $ReportDirectory 'previous-boot.txt') -Encoding UTF8
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read the current boot configuration.' }
    $cert = Get-ChildItem Cert:\LocalMachine\My -CodeSigningCert |
        Where-Object { $_.Subject -eq 'CN=LotusAir AAP Test Driver' -and $_.HasPrivateKey -and $_.NotAfter -gt (Get-Date).AddDays(7) } |
        Select-Object -First 1
    if (-not $cert) {
        $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=LotusAir AAP Test Driver' -CertStoreLocation Cert:\LocalMachine\My -HashAlgorithm SHA256 -KeyAlgorithm RSA -KeyLength 3072
    }
    $cer = Join-Path $ReportDirectory 'aap-test-driver.cer'
    Export-Certificate -Cert $cert -FilePath $cer -Force | Out-Null
    Import-Certificate -FilePath $cer -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
    Import-Certificate -FilePath $cer -CertStoreLocation Cert:\LocalMachine\TrustedPublisher | Out-Null
    foreach ($name in @('NTPodsAAP.sys', 'ntpodsaap.cat')) {
        $signature = Set-AuthenticodeSignature -FilePath (Join-Path $driver $name) -Certificate $cert -HashAlgorithm SHA256
        if ($signature.Status -ne 'Valid') { throw "Signature verification failed for ${name}: $($signature.StatusMessage)" }
    }
    $signtool = Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe' | Sort-Object FullName -Descending | Select-Object -First 1
    if (-not $signtool) { throw 'Windows SDK signtool is required to validate the catalog.' }
    & $signtool.FullName verify /pa /c (Join-Path $driver 'ntpodsaap.cat') (Join-Path $driver 'NTPodsAAP.sys')
    if ($LASTEXITCODE -ne 0) { throw 'The SYS file does not match the signed catalog.' }
    & pnputil.exe /add-driver (Join-Path $driver 'NTPodsAAP.inf') /install
    if ($LASTEXITCODE -notin @(0,259,3010)) { throw "Driver installation failed: $LASTEXITCODE" }
    # Prevent the obsolete hand-written driver from loading after Test Mode begins.
    if ($legacy) {
        & sc.exe config LotusAirL2CAP start= disabled
        if ($LASTEXITCODE -ne 0) { throw 'Could not disable the obsolete driver.' }
    }
    & bcdedit.exe /set '{current}' testsigning on
    if ($LASTEXITCODE -ne 0) { throw 'Could not enable Test Mode.' }
    $report.phase = 'prepared'
    $report.restartRequired = $true
    $report.certificate = $cert.Thumbprint
} catch {
    $report.phase = 'blocked'
    $report.error = $_.Exception.Message
} finally {
    $report | ConvertTo-Json | Set-Content (Join-Path $ReportDirectory 'driver-setup.json') -Encoding UTF8
    Stop-Transcript | Out-Null
}
if ($report.phase -ne 'prepared') { exit 1 }
