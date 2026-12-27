# The program for the terminal on Windows, for real and over ssh: installed with one command,
# paired, updated with an open terminal, and uninstalled. For CI only: it changes the machine.
# Needs C:\t\{old,new}\tether.exe, C:\t\release_key.exe, C:\t\key, C:\t\left_terminal.exe.
# Usage: windows-smoke.ps1 admin|plain
param([string]$who)
$ErrorActionPreference = 'Stop'
$t = 'C:\t'
$work = "$t\$who"
New-Item -ItemType Directory -Force $work | Out-Null
$user = if ($who -eq 'plain') { 'plain' } else { $env:USERNAME }
$log = @()
$conf = $null
function Fail($what) {
  Write-Host "FAIL: $what"
  Get-ChildItem $work -Filter *.log | ForEach-Object { Write-Host "--- $($_.Name)"; Get-Content $_ | Write-Host }
  if (-not $conf) { exit 1 }
  Write-Host '--- serve.log'; Get-Content "$conf\serve.log" -ErrorAction SilentlyContinue | Write-Host
  Get-ChildItem $conf -Force -ErrorAction SilentlyContinue | Out-String | Write-Host
  Get-CimInstance Win32_Process | Where-Object { $_.Name -match 'tether|holder' } | Select-Object ProcessId, ParentProcessId, SessionId, CommandLine | Format-Table -Wrap | Out-String | Write-Host
  exit 1
}

# A command that said nothing leaves no file.
function Said($file, $what) { (Test-Path $file) -and (Select-String -Path $file -Pattern $what -Quiet) }

# An ssh server, a key, and a person who may use it.
if ($who -eq 'plain') {
  $pw = ConvertTo-SecureString ([Guid]::NewGuid().ToString() + 'Aa1!') -AsPlainText -Force
  New-LocalUser plain -Password $pw | Out-Null
  Add-LocalGroupMember -SID 'S-1-5-32-545' -Member plain -ErrorAction SilentlyContinue
}
if (-not (Get-Service sshd -ErrorAction SilentlyContinue)) { Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0 | Out-Null }
Start-Service sshd
$PSNativeCommandArgumentPassing = 'Standard'
if (-not (Test-Path "$t\id")) { ssh-keygen -q -t ed25519 -N '' -f "$t\id" }
$cfg = "$env:ProgramData\ssh\sshd_config"
$text = (Get-Content $cfg -Raw) -replace '(?mi)^\s*(Allow|Deny)(Groups|Users).*$', ''
if ($who -eq 'plain') {
  # Its home does not exist before the first sign-in: the key is somewhere else.
  $keys = "$env:ProgramData\ssh\plain_keys"
  $text += "`r`nMatch User plain`r`n  AuthorizedKeysFile __PROGRAMDATA__/ssh/plain_keys`r`n"
} else {
  $keys = "$env:ProgramData\ssh\administrators_authorized_keys"
}
Set-Content $cfg $text
Copy-Item "$t\id.pub" $keys
icacls $keys /inheritance:r /grant '*S-1-5-32-544:F' /grant '*S-1-5-18:F' | Out-Null
icacls $keys /setowner '*S-1-5-32-544' | Out-Null
Restart-Service sshd
$ssh = @('-i', "$t\id", '-o', 'StrictHostKeyChecking=no', '-o', "UserKnownHostsFile=$t\known", '-o', 'BatchMode=yes', "$user@127.0.0.1")
function Remote($script) {
  $code = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes("`$ProgressPreference='SilentlyContinue'; $script"))
  # Its errors are text here, not a reason to stop.
  $ErrorActionPreference = 'Continue'
  Write-Host "[$(Get-Date -Format T)] $script"
  ssh @ssh "powershell -NoProfile -EncodedCommand $code" 2>&1 | ForEach-Object { "$_" }
}
icacls "$t\id" /inheritance:r /grant "${env:USERNAME}:F" | Out-Null
$home1 = (Remote '$env:USERPROFILE' | Select-Object -Last 1)
if ($home1 -notlike 'C:\Users\*') {
  Get-WinEvent -LogName OpenSSH/Operational -MaxEvents 20 -ErrorAction SilentlyContinue | ForEach-Object Message | Write-Host
  Get-Content $cfg | Where-Object { $_ -and $_ -notmatch '^#' } | Write-Host
  Fail "ssh does not work: $home1"
}
$conf = (Remote '$env:APPDATA' | Select-Object -Last 1) + '\tether'
$bin = "$home1\AppData\Local\Programs\Tether"
Write-Host "ssh as $user, $home1"

# A release.
$rel = "$work\rel"
New-Item -ItemType Directory -Force $rel | Out-Null
function Release($from) {
  Copy-Item "$t\$from\tether.exe" "$rel\tether-windows-x64.exe" -Force
  $sum = (Get-FileHash "$rel\tether-windows-x64.exe").Hash.ToLower()
  Set-Content "$rel\SHA256SUMS" "$sum  tether-windows-x64.exe"
  [IO.File]::WriteAllText("$rel\latest.json", '{"version":"99.0.0","files":{"windows-x86_64":{"name":"tether-windows-x64.exe","sha256":"' + $sum + '"}}}')
}
Release old
Copy-Item "$PSScriptRoot\install.ps1" $rel
icacls $t /grant '*S-1-5-32-545:(OI)(CI)RX' | Out-Null
$install = "`$env:TETHER_FROM='$rel'; Get-Content -Raw '$rel\install.ps1' | iex"

Add-Content "$rel\tether-windows-x64.exe" 'x'
$said = Remote $install
if ("$said" -notmatch 'damaged' -or (Test-Path "$bin\tether.exe")) { Fail "a damaged download: $said" }
Release old
Remote $install | Tee-Object "$work\install.log" | Write-Host
if (-not (Test-Path "$bin\tether.exe")) { Fail 'not installed' }
$v1 = & "$bin\tether.exe" version
# A new session finds it by its name.
if ((Remote 'tether version' | Select-Object -Last 1) -ne $v1) { Fail 'not in the PATH' }

# A terminal that runs, as a Tether that quits leaves it.
$shell = [int](Remote "& '$t\left_terminal.exe' '$bin\tether.exe'" | Select-Object -Last 1)
Start-Sleep 2
if (-not (Get-Process -Id $shell -ErrorAction SilentlyContinue)) { Fail 'the terminal ended with the ssh session' }

# Paired, and online after the ssh session has ended.
$code = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes("`$ProgressPreference='SilentlyContinue'; tether pair"))
$pairing = Start-Process ssh -ArgumentList ($ssh + "powershell -NoProfile -EncodedCommand $code") -RedirectStandardOutput "$work\pair.log" -RedirectStandardError "$work\pair-err.log" -PassThru -WindowStyle Hidden
$c = $null
foreach ($i in 1..120) {
  $c = Select-String -Path "$work\pair.log" -Pattern 'Pairing code:\s+(.*\S)' -ErrorAction SilentlyContinue | ForEach-Object { $_.Matches[0].Groups[1].Value }
  if ($c -or $pairing.HasExited) { break }
  Start-Sleep -Milliseconds 500
}
if (-not $c) { Fail 'no code' }
# The program of the app: this one is the person's own computer, not a server.
function B { $env:TETHER_CONFIG_DIR = "$work\b"; try { $input | & "$t\old\app.exe" @args } finally { $env:TETHER_CONFIG_DIR = $null } }
foreach ($i in 1..5) {
  'y' | B join $c | Tee-Object "$work\join.log" | Write-Host
  if (Said "$work\join.log" '^Paired with') { break }
  Start-Sleep 1
}
if (-not $pairing.WaitForExit(30000)) { Fail 'the pairing does not end' }
Get-Content "$work\pair.log" | Write-Host
Start-Sleep 3
if ("$(Remote 'tether status')" -notmatch 'online for paired') { Fail 'not online after the ssh session' }
$again = "$(Get-Content "$conf\autostart.txt" -ErrorAction SilentlyContinue)"
Write-Host "starts again: $again"
if ($who -eq 'admin' -and $again -ne 'task' -or $who -eq 'plain' -and $again -notlike 'signin*') { Fail 'it does not come back after a restart' }
$entry = "(Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue).TetherService"
if ($who -eq 'plain' -and "$(Remote $entry)" -notmatch [regex]::Escape("$bin\tether.exe")) { Fail 'nothing starts it when the person signs in' }
$name = (B status | Select-String '^  (.*)  \(').Matches[0].Groups[1].Value
B check $name | Tee-Object "$work\check.log" | Write-Host
if (-not (Said "$work\check.log" 'Connected in')) { Fail 'no answer' }
# Its settings from there: changed, said, and noted here. Nothing goes the other way.
$said = "$(B settings --on $name session-pages on 2>&1)"
Write-Host $said
if ($said -notmatch 'is now: on\. Before: off') { Fail 'the settings were not changed from there' }
$said = "$(Remote 'tether settings; tether settings session-pages')"
Write-Host $said
if ($said -notmatch 'Sessions as pages changed to on from' -or $said -notmatch '\* on') { Fail 'nothing says here who changed the settings' }
if ("$(B settings --on $name version)" -notmatch 'Version: ') { Fail 'the settings there are not shown' }
# It would not be reached after a restart: said, and only done with a yes.
if ("$(B settings --on $name starts-with-computer off 2>&1)" -notmatch 'cannot be reached.*--yes' -or "$(Get-Content "$conf\autostart.txt")" -ne $again) { Fail 'nobody was asked' }
$said = "$(B settings --on $name starts-with-computer off --yes 2>&1)"
Write-Host $said
if ($said -notmatch 'is now: off' -or "$(Get-Content "$conf\autostart.txt")" -ne "off-$again") { Fail 'it still starts with the computer' }
if ($again -eq 'task' -and (Get-ScheduledTask -TaskName Tether).State -ne 'Disabled') { Fail 'the task is not off' }
if ($who -eq 'plain' -and "$(Remote $entry)" -match 'tether') { Fail 'the entry is still there' }
if ("$(Remote 'tether status')" -notmatch 'online for paired') { Fail 'it stopped' }
Remote 'tether settings starts-with-computer on' | Write-Host
if ("$(Get-Content "$conf\autostart.txt")" -ne $again) { Fail 'it does not start with the computer again' }
if ($again -eq 'task' -and (Get-ScheduledTask -TaskName Tether).State -eq 'Disabled') { Fail 'the task is still off' }
if ($who -eq 'plain' -and "$(Remote $entry)" -notmatch [regex]::Escape("$bin\tether.exe")) { Fail 'the entry did not come back' }
# From this side, asked of the service. The other one is not online, so that is no fault here.
$said = "$(Remote 'tether check')"
Write-Host $said
foreach ($want in 'on Windows is online in the background', 'The name service answers', 'A relay answers') { if ($said -notmatch $want) { Fail "check: no '$want'" } }
if ($said -match '[0-9a-f]{64}') { Fail 'a key in the check' }
function Service { [int]((Get-Content "$conf\online.txt" -ErrorAction SilentlyContinue) -split ' ')[0] }
function Online($not) {
  foreach ($i in 1..100) {
    $now = Get-Content "$conf\online.txt" -ErrorAction SilentlyContinue
    if ($now -match ' online' -and [int]($now -split ' ')[0] -ne $not) { return $true }
    Start-Sleep -Milliseconds 300
  }
  return $false
}
$one = Service

# It updates itself, only to what is signed, and the terminal lives on.
Release new
Set-Content "$rel\latest.json.sig" ('0' * 128)
Remote "`$env:TETHER_UPDATE_FROM='$rel'; tether update" | Tee-Object "$work\forged.log" | Write-Host
if ((& "$bin\tether.exe" version) -ne $v1) { Fail 'took an update that nobody signed' }
& "$t\release_key.exe" sign "$t\key" "$rel\latest.json"
Remote "`$env:TETHER_UPDATE_FROM='$rel'; tether update" | Tee-Object "$work\update.log" | Write-Host
if ((& "$bin\tether.exe" version) -ne 'tether 99.0.0') { Fail 'not updated' }
if (-not (Online $one)) { Fail 'not online again after the update' }
$two = Service
if (-not (Said "$conf\serve.log" 'with 1 terminals from before')) { Fail 'the new one does not have the terminal' }
if (-not (Get-Process -Id $shell -ErrorAction SilentlyContinue)) { Fail 'the terminal ended with the update' }
if ((Get-Process -Id $two).Path -ne "$bin\tether.exe") { Fail 'the old program is online' }

# The installer over a running one.
Remote $install | Tee-Object "$work\again.log" | Write-Host
if (-not (Said "$work\again.log" 'Online again')) { Fail 'the installer does not start it again' }
if (-not (Get-Process -Id $shell -ErrorAction SilentlyContinue)) { Fail 'the terminal ended with the installer' }

# As after a restart of the computer.
if ($again -eq 'task') {
  $three = Service
  # While the window was open there was no service, and it may have ended with a sign-out.
  if (@((Get-ScheduledTask -TaskName Tether).Triggers | Where-Object { $_.Repetition.Interval -eq 'PT5M' }).Count -ne 1) { Fail 'the task does not look again' }
  # One that comes while there is a service leaves it alone.
  & "$bin\tether.exe" serve --log
  if ($LASTEXITCODE -ne 0 -or (Service) -ne $three) { Fail 'a second one is in the way' }
  Stop-Process -Id $three -Force
  Start-ScheduledTask -TaskName Tether
  if (-not (Online $three)) { Fail 'the task does not start it' }
}

Remote 'tether uninstall --yes' | Tee-Object "$work\uninstall.log" | Write-Host
foreach ($want in 'Ended 1 terminals', 'The paired machines know', 'Tether is gone') {
  # The other side only hears it while it is online itself; it is not here.
  if ($want -ne 'The paired machines know' -and -not (Said "$work\uninstall.log" $want)) { Fail "uninstall: no '$want'" }
}
foreach ($i in 1..40) { if (-not (Test-Path $bin) -and -not (Get-Process -Id $shell -ErrorAction SilentlyContinue)) { break }; Start-Sleep -Milliseconds 500 }
if (Test-Path $bin) { Fail 'the program is still there' }
if (Get-Process -Id $shell -ErrorAction SilentlyContinue) { Fail 'the terminal is still there' }
if (Test-Path $conf) { Fail 'files are left' }
if ("$(Remote $entry)" -match 'tether') { Fail 'still starts when the person signs in' }
if (Get-ScheduledTask -TaskName Tether -ErrorAction SilentlyContinue) { Fail 'the task is still there' }
if ("$(Remote '[Environment]::GetEnvironmentVariable(''Path'', ''User'')')" -match 'Programs\\Tether') { Fail 'still in the PATH' }
Write-Host "windows smoke: ok ($who)"
exit 0
