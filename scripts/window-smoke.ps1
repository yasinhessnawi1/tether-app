# The checks inside the real window (src/smoke.ts) on Windows, as window-smoke.sh does them on a Mac.
#   window-smoke.ps1 <tether.exe> <stand-in for claude, an .exe> <new folder for logs and pictures> [runs]
# Runs: ui look-hands look-pictures look-page. For CI only: it makes its home in the profile of whoever runs it, for
# Windows gives a program no other one, and takes away what Claude and Tether have there.
param([string]$app, [string]$claude, [string]$out, [string]$runs = 'ui look-hands look-pictures look-page')
$ErrorActionPreference = 'Stop'
if (-not $env:GITHUB_ACTIONS) { throw 'It would take away the sessions in your home. Only on GitHub.' }
$app = (Resolve-Path $app).Path; $claude = (Resolve-Path $claude).Path
New-Item -ItemType Directory -Force "$out\pictures" | Out-Null
$out = (Resolve-Path $out).Path
$home_ = $env:USERPROFILE; $own = "$env:APPDATA\tether"
$fx = "$env:RUNNER_TEMP\tw"; $new = "$fx\new"
Get-Process tether, app -ErrorAction SilentlyContinue | Stop-Process -Force
New-Item -ItemType Directory -Force "$fx\bin", "$fx\web", "$fx\scratch", "$fx\hand", $new | Out-Null
Copy-Item $claude "$fx\bin\claude.exe"
$bins = "$PSScriptRoot\..\src-tauri\tests\fixtures\bin"
Copy-Item "$bins\gh" "$fx\bin\gh-stand-in"
Set-Content "$fx\bin\gh.cmd" "@`"$env:ProgramFiles\Git\bin\sh.exe`" `"%~dp0gh-stand-in`" %*"
[IO.File]::WriteAllText("$fx\web\index.html", '<!doctype html><title>page</title><body style="font:16px sans-serif"><h1>A page of the garden</h1><p>Beans, kale and herbs.</p><script>const say = () => (document.title = "inside " + innerWidth); addEventListener("resize", say); say();</script>')

# ---------------------------------------------------------------- the made-up home
$parts = [ordered]@{ '.claude' = "$home_\.claude"; '.accountdeck' = "$home_\.accountdeck"; '.fake-logins' = "$home_\.fake-logins"; 'code' = "$home_\code"; 'tether' = $own }
foreach ($p in $parts.Values) { if (Test-Path $p) { Remove-Item $p -Recurse -Force } }
$n = python "$PSScriptRoot\window-home.py" $home_.Replace('\', '/') $own.Replace('\', '/') "$fx\alive"
if ($LASTEXITCODE) { throw 'the home was not made' }
Write-Host "made-up home: $n sessions"
foreach ($k in $parts.Keys) { Copy-Item $parts[$k] "$new\$k" -Recurse -Force }
function As-New {
  foreach ($k in $parts.Keys) {
    if (Test-Path $parts[$k]) { Remove-Item $parts[$k] -Recurse -Force }
    # It keeps the times, by which the sessions are in order.
    robocopy "$new\$k" $parts[$k] /E /COPY:DAT /DCOPY:T /NFL /NDL /NJH /NJS | Out-Null
  }
  Remove-Item "$fx\hand\*", "$fx\scratch\*" -Recurse -Force
}

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
try { Set-DisplayResolution -Width 1920 -Height 1080 -Force } catch { Write-Host "the screen keeps its size: $_" }
$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
Write-Host "the screen is $($b.Width) x $($b.Height)"
$shot = { param($to)
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  for ($i = 1; ; $i++) {
    Start-Sleep 10
    try {
      $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
      $s = New-Object System.Drawing.Bitmap $b.Width, $b.Height
      [System.Drawing.Graphics]::FromImage($s).CopyFromScreen(0, 0, 0, 0, $s.Size)
      $s.Save("$to\screen-$i.png"); $s.Dispose()
    } catch { }
  }
}
$beside = @(Start-Process python -ArgumentList '-m', 'http.server', 8140, '--bind', '127.0.0.1', '--directory', "$fx\web" -PassThru -WindowStyle Hidden -RedirectStandardError "$out\web.log")
$beside += Start-Process pwsh -ArgumentList '-NoProfile', '-File', "$PSScriptRoot\window-hand.ps1", "$fx\hand", "$fx\pid" -PassThru -WindowStyle Hidden -RedirectStandardError "$out\hand.log" -RedirectStandardOutput "$out\hand-out.log"
$job = Start-ThreadJob $shot -ArgumentList $out

$script:bad = 0
# What cannot be looked at here; each says its reason in the log. Any other check that is left out is a failure.
$may = 'terminal takes status', 'limit ends', 'a program hears of the theme', 'the one to talk to, awake', 'the agents', 'the notch', 'the notch on the screen'
function Run-Window($name, $checks, $more) {
  Write-Host "--- $name"
  $set = @{
    TETHER_SMOKE = $checks; TETHER_CLAUDE_BIN = "$fx\bin\claude.exe".Replace('\', '/'); TETHER_SMOKE_CLAUDE_MARK = 'FAKE CLAUDE ready'; TETHER_SMOKE_EXPECT_SESSIONS = "$n"
    TETHER_SMOKE_CWD = "$home_\code\garden-map".Replace('\', '/'); TETHER_SMOKE_FILE = "$home_\code\garden-map\README.md".Replace('\', '/'); TETHER_SMOKE_FILE_TEXT = 'Garden map'
    TETHER_SMOKE_SCRATCH = "$fx\scratch".Replace('\', '/'); TETHER_SMOKE_APP = $app.Replace('\', '/'); TETHER_SMOKE_TIMEOUT_MS = '240000'; PATH = "$fx\bin;$env:PATH"
  }
  foreach ($k in $more.Keys) { $set[$k] = $more[$k] }
  $was = @{}
  foreach ($k in $set.Keys) { $was[$k] = [Environment]::GetEnvironmentVariable($k); [Environment]::SetEnvironmentVariable($k, $set[$k]) }
  $p = Start-Process $app -PassThru -RedirectStandardError "$out\$name.log" -RedirectStandardOutput "$out\$name-out.log"
  $null = $p.Handle
  Set-Content "$fx\pid" $p.Id
  $ended = $p.WaitForExit([int]$set.TETHER_SMOKE_TIMEOUT_MS + 30000)
  if (-not $ended) { $p.Kill() }
  foreach ($k in $set.Keys) { [Environment]::SetEnvironmentVariable($k, $was[$k]) }
  $log = @(Get-Content "$out\$name.log", "$out\$name-out.log" -Encoding utf8)
  $log | Write-Host
  if (-not $ended -or $p.ExitCode) { Write-Host "${name}: ended $ended, with $($p.ExitCode)"; $script:bad = 1 }
  if (-not ($log -match 'smoke: done, 0 failed')) { Write-Host "${name}: it did not get to the end"; $script:bad = 1 }
  if ($log -match 'panicked at') { Write-Host "${name}: something broke down in the background"; $script:bad = 1 }
  $made = 0
  foreach ($f in Get-ChildItem "$fx\scratch\*.b64" -ErrorAction SilentlyContinue) { [IO.File]::WriteAllBytes("$out\pictures\$($f.BaseName).png", [Convert]::FromBase64String([IO.File]::ReadAllText($f.FullName))); $made++ }
  if ($made) { Write-Host "${name}: $made pictures" }
  foreach ($l in $log) { if ($l -match 'smoke: (.+?) skipped \(' -and $Matches[1] -notin $may) { Write-Host "${name}: $($Matches[1]) was left out"; $script:bad = 1 } }
  if ($name -like 'look-*' -and -not ($log -match "smoke: every picture ok \($made\)")) { Write-Host "${name}: $made pictures are here, the page made another number"; $script:bad = 1 }
}
try {
  foreach ($r in $runs -split ' ') {
    As-New
    New-Item -ItemType Directory -Force "$fx\scratch\frames\.docs\dashboard", "$fx\scratch\frames\held\.docs\dashboard", "$fx\scratch\frames\more-pk\.docs\dashboard", "$fx\scratch\frames\more-pn\.docs\dashboard" | Out-Null
    if ($r -eq 'ui') { Run-Window ui 'ui,viewer,hostile' @{ TETHER_SMOKE_HAND = "$fx\hand".Replace('\', '/'); TETHER_SMOKE_TIMEOUT_MS = '600000' } }
    elseif ($r -match '^look-(hands|pictures|page)$') {
      Run-Window $r look @{ TETHER_SMOKE_PART = $Matches[1]; TETHER_SMOKE_SCREEN = '1'; TETHER_SMOKE_PAGE = 'http://127.0.0.1:8140/'; TETHER_SMOKE_HAND = "$fx\hand".Replace('\', '/'); TETHER_SMOKE_PICTURES = "$fx\scratch".Replace('\', '/'); TETHER_SMOKE_TIMEOUT_MS = '600000' }
    } else { throw "unknown run: $r" }
  }
} finally {
  $beside | Stop-Process -Force -ErrorAction SilentlyContinue
  Get-Content "$fx\alive" | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
  Stop-Job $job
  Get-Content "$out\hand.log", "$out\hand-out.log" -ErrorAction SilentlyContinue | Write-Host
}
if ($bad) { exit 1 }
Write-Host 'window smoke: ok'
exit 0
