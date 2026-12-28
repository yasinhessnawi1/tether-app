# A web page in a tab on Windows, and what of this computer it gets (src/smoke-tab.ts).
# For CI only: it trusts a made-up certificate. Needs C:\t\new\app.exe.
$ErrorActionPreference = 'Stop'
$t = 'C:\t'; $own = "$env:APPDATA\tether"; $web = "$t\tab"; $folder = "$t\garden map"
Get-Process tether, app -ErrorAction SilentlyContinue | Stop-Process -Force
New-Item -ItemType Directory -Force $own, $web, $folder | Out-Null
Copy-Item "$PSScriptRoot\page\*" $web
Copy-Item "$PSScriptRoot\page\seen.*" $own
Copy-Item "$PSScriptRoot\page\seen.*" $folder
$openssl = "$env:ProgramFiles\Git\usr\bin\openssl.exe"
Start-Process $openssl -ArgumentList 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '30', '-keyout', "$t\key.pem", '-out', "$t\cert.pem", '-config', "`"$PSScriptRoot\page-cert.cnf`"" -Wait -NoNewWindow -RedirectStandardError "$t\openssl.log"
Import-Certificate -FilePath "$t\cert.pem" -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
$server = Start-Process python -ArgumentList "`"$PSScriptRoot\page-server.py`"", $web, 8130, 8131, "$t\cert.pem", "$t\key.pem" -PassThru -WindowStyle Hidden -RedirectStandardError "$t\tab-web.log"
Start-Sleep 2
$env:TETHER_SMOKE = 'tab'
$env:TETHER_SMOKE_TIMEOUT_MS = '330000'
$env:TETHER_SMOKE_PAGE = 'http://localhost:8130/'
$env:TETHER_SMOKE_PAGE_TLS = 'https://localhost:8131/'
$env:TETHER_SMOKE_CWD = $folder.Replace('\', '/')
$env:TETHER_SMOKE_OWN = $own.Replace('\', '/')
$p = Start-Process "$t\new\app.exe" -PassThru -RedirectStandardError "$t\tab.log" -RedirectStandardOutput "$t\tab-out.log"
$null = $p.Handle
$ended = $p.WaitForExit(345000)
if (-not $ended) { $p.Kill() }
Stop-Process -Id $server.Id
Remove-Item "$own\seen.*"
Get-Content "$t\tab.log", "$t\tab-out.log" | Write-Host
if (-not $ended -or $p.ExitCode -ne 0) { Write-Host "FAIL: ended $ended, with $($p.ExitCode)"; exit 1 }
if (-not (Select-String -Path "$t\tab.log", "$t\tab-out.log" -SimpleMatch 'smoke: done, 0 failed' -Quiet)) { Write-Host 'FAIL: it did not get to the end'; exit 1 }
Write-Host 'windows tab smoke: ok'
exit 0
