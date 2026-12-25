# The app on Windows: quits with a session running, is replaced by a newer version on the way,
# and shows the session again. For CI only. Needs C:\t\{old,new}\app.exe and the release key.
$ErrorActionPreference = 'Stop'
$t = 'C:\t'; $rel = "$t\apprel"; $dir = "$env:LOCALAPPDATA\Tether"; $app = "$dir\tether.exe"; $conf = "$env:APPDATA\tether"
New-Item -ItemType Directory -Force $rel, $dir | Out-Null
# What a check before this one left when it failed.
Get-Process | Where-Object { $_.Name -like 'holder-*' -or $_.Name -eq 'tether' } | Stop-Process -Force
Start-Sleep 1
Copy-Item "$t\old\app.exe" $app
Copy-Item "$t\new\app.exe" "$rel\app.exe"
$sum = (Get-FileHash "$rel\app.exe").Hash.ToLower()
[IO.File]::WriteAllText("$rel\latest.json", '{"version":"99.0.0","files":{"windows-x86_64-app":{"name":"app.exe","sha256":"' + $sum + '"}}}')
& "$t\release_key.exe" sign "$t\key" "$rel\latest.json"

$work = "$HOME\my project"
New-Item -ItemType Directory -Force $work | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class Win {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, uint m, IntPtr a, IntPtr b);
}
"@
$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
function Shot($name) {
  $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
  $i.Save("$t\app-$name.png")
}
function Fail($what) {
  Shot 'failed'
  Write-Host "FAIL: $what"
  Get-Content "$t\app*.log", "$conf\update\swap.log" -ErrorAction SilentlyContinue | Write-Host
  Get-ChildItem $dir, $conf, "$conf\update" -Force -ErrorAction SilentlyContinue | Out-String | Write-Host
  Get-CimInstance Win32_Process | Where-Object { $_.Name -match 'tether|holder' } | Select-Object ProcessId, ParentProcessId, CommandLine | Format-Table -Wrap | Out-String | Write-Host
  exit 1
}
function Open($log) {
  # Somebody is at the computer: otherwise Tether takes the new version at once.
  [Win]::mouse_event(1, 5, 5, 0, [IntPtr]::Zero)
  $p = Start-Process $app -WorkingDirectory $HOME -PassThru -RedirectStandardError "$t\app-$log.log" -RedirectStandardOutput "$t\app-$log-out.log"
  Start-Sleep 20
  if ($p.HasExited) { Fail "it ended with $($p.ExitCode)" }
  $p.Refresh()
  $p
}
$env:TETHER_UPDATE_FROM = $rel
$env:TETHER_UPDATE_FIRST_MS = '1000'
# Asked in a terminal while it is closed: it changes at once.
$said = & $app update | Out-String
if ($said -notmatch 'Updated to 99\.0\.0' -or (& $app version | Out-String).Trim() -ne 'tether 99.0.0') { Fail "tether update, closed: $said" }
Remove-Item "$conf\update" -Recurse -Force
Copy-Item "$t\old\app.exe" $app -Force
# What a session started before the last update runs on from the program that was moved away then.
Copy-Item "$env:SystemRoot\System32\PING.EXE" "$dir\tether.old" -Force
$left = Start-Process "$dir\tether.old" -ArgumentList '-n', '900', '127.0.0.1' -NoNewWindow -RedirectStandardOutput "$t\left.log" -PassThru
Start-Sleep 1
if ($left.HasExited) { Fail 'the helper of an old session does not run' }
$p = Open 'one'
[Win]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
# A terminal, with something in it.
[System.Windows.Forms.SendKeys]::SendWait('^`'); Start-Sleep 10
[System.Windows.Forms.SendKeys]::SendWait('echo kept-$PID{ENTER}'); Start-Sleep 5
Shot 'one'
$holders = @(Get-Process | Where-Object Name -like 'holder-*')
if ($holders.Count -ne 1) { Fail "$($holders.Count) terminals" }
$new = "$conf\update\new-99.0.0-windows-x86_64-app\tether.exe"
foreach ($i in 1..60) { if (Test-Path $new) { break }; Start-Sleep 1 }
if (-not (Test-Path $new)) { Fail 'the new version was not fetched' }
Start-Sleep 5

# Asked while it is open: the open one looks, and says what it found.
$said = & "$dir\bin\tether.cmd" update | Out-String
if ($said -notmatch 'Tether 99\.0\.0 is ready') { Fail "tether update, open: $said" }

# A second start shows the first.
$second = Start-Process $app -PassThru
if (-not $second.WaitForExit(15000)) { Fail 'two windows' }

[Win]::PostMessage($p.MainWindowHandle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
Start-Sleep 4
Shot 'question'
[Win]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
[System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
if (-not $p.WaitForExit(20000)) { Fail 'it does not quit' }
foreach ($i in 1..40) { if ((& $app version | Out-String).Trim() -eq 'tether 99.0.0') { break }; Start-Sleep -Milliseconds 500 }
if ((& $app version | Out-String).Trim() -ne 'tether 99.0.0') { Fail 'not replaced' }
if ($holders[0].HasExited) { Fail 'the terminal ended' }
if ($left.HasExited) { Fail 'the helper of an old session ended' }
Stop-Process -Id $left.Id

$q = Open 'two'
Shot 'two'
if (-not (Select-String -Path "$t\app-two.log" -Pattern '1 terminals are back' -Quiet)) { Fail 'the terminal is not back' }
# A thread that dies does not end the app.
if (Select-String -Path "$t\app-one.log", "$t\app-two.log" -Pattern 'panicked at' -Quiet) { Fail 'something broke down in the background' }
Stop-Process -Id $q.Id
Start-Sleep 2
if ($holders[0].HasExited) { Fail 'the terminal ended with a crash' }
Stop-Process -Id $holders[0].Id

# The way back, once the new version had taken over with nobody watching: its first start is gone
# before there is a page.
# For a moment there is no file by that name.
function Version { try { (& $app version | Out-String).Trim() } catch { '' } }
function Window { Get-CimInstance Win32_Process -Filter "Name='tether.exe'" | Where-Object { $_.CommandLine -notmatch '--swap| version' } }
$was = (& "$t\old\app.exe" version | Out-String).Trim()
function Back($what) {
  foreach ($i in 1..90) { if ((Version) -eq $was) { break }; Start-Sleep 1 }
  if ((Version) -ne $was) { Fail "${what}: the bad version is still there" }
  foreach ($i in 1..20) { if (Window) { break }; Start-Sleep 1 }
  if (-not (Window)) { Fail "${what}: the version before is not open" }
  if ((Get-Content "$conf\update\refused-app" -ErrorAction SilentlyContinue) -notcontains '99.0.0') { Fail "${what}: it would be tried again" }
  Get-Process tether | Stop-Process -Force
  Start-Sleep 1
  Remove-Item "$conf\update" -Recurse -Force
}
function Fresh {
  Get-Process tether -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep 1
  Remove-Item "$conf\update" -Recurse -Force
  Copy-Item "$t\old\app.exe" $app -Force
  & $app update | Out-Null
  if ((Version) -ne 'tether 99.0.0') { Fail 'tether update, before the way back' }
}
# A person who quits it at once is no crash: it stays, nothing opens again, and its next start is watched.
Fresh
$quick = Start-Process $app -PassThru -RedirectStandardError "$t\app-quick.log"
# By its title: before it there is a window without one, which only passes on messages and nobody can close.
foreach ($i in 1..800) { $quick.Refresh(); if ($quick.HasExited -or $quick.MainWindowTitle) { break }; Start-Sleep -Milliseconds 25 }
[Win]::PostMessage($quick.MainWindowHandle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
foreach ($i in 1..15) {
  if ($quick.WaitForExit(3000)) { break }
  # It may ask first.
  [Win]::SetForegroundWindow($quick.MainWindowHandle) | Out-Null
  [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
}
if (-not $quick.HasExited) { Fail 'it does not quit at once' }
$shown = Test-Path "$conf\update\shown"
Write-Host "quit at once, before its page was there: $(-not $shown)"
Start-Sleep 3
if ((Version) -ne 'tether 99.0.0' -or (Test-Path "$conf\update\refused-app") -or (Window)) { Fail 'quit at once, it is taken for a bad version' }
if (-not $shown -and -not (Test-Path "$conf\update\trial")) { Fail 'quit at once, its next start is not watched' }
Fresh
$bad = Start-Process $app -PassThru -RedirectStandardError "$t\app-bad.log"
foreach ($i in 1..200) { if ((Test-Path "$conf\update\running") -or $bad.HasExited) { break }; Start-Sleep -Milliseconds 25 }
Stop-Process -Id $bad.Id -Force
Back 'first start'
# And when a helper opened it: this one names its version, and has no window.
New-Item -ItemType Directory -Force "$conf\update" | Out-Null
Copy-Item "$t\new\tether.exe" "$conf\update\bad.exe"
Start-Process $app -ArgumentList '--swap', '1', $app, "$conf\update\bad.exe", '99.0.0', 'front' -RedirectStandardError "$t\app-swap.log"
foreach ($i in 1..20) { if ((Version) -ne $was) { break }; Start-Sleep -Milliseconds 500 }
if ((Version) -ne 'tether 99.0.0') { Fail 'the helper did nothing' }
Back 'restart'
Write-Host 'windows app smoke: ok'
exit 0
