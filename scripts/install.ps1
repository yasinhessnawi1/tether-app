# Puts Tether on this Windows computer, for this user only. No administrator needed.
#   irm https://.../install.ps1 | iex
# At the computer itself: the app. In a remote terminal (ssh), where there is no screen: the
# program for the terminal. A Tether that is online already is updated: its terminals run on.
#   $env:TETHER_KIND   'app' or 'terminal', to choose
#   $env:TETHER_FROM   where the files are (an address or a folder)
#   $env:TETHER_BIN    where the program for the terminal goes
& {
  $ErrorActionPreference = 'Stop'
  $ProgressPreference = 'SilentlyContinue'
  $from = $env:TETHER_FROM
  if (-not $from) { throw 'tether: set TETHER_FROM to the address of a release' }
  if (-not [Environment]::Is64BitOperatingSystem) { throw 'tether: no build for this kind of Windows yet' }
  $kind = $env:TETHER_KIND
  if (-not $kind) { $kind = if ((Get-Process -Id $PID).SessionId -eq 0 -or $env:SSH_CONNECTION) { 'terminal' } else { 'app' } }
  if ($kind -notin 'app', 'terminal') { throw "tether: TETHER_KIND is 'app' or 'terminal'" }
  $file = if ($kind -eq 'app') { 'tether-windows-x64-setup.exe' } else { 'tether-windows-x64.exe' }
  $app = Join-Path $env:LOCALAPPDATA 'Tether\tether.exe'
  if ($kind -eq 'app' -and (Test-Path -LiteralPath $app)) { Write-Host 'Tether is installed already; it updates itself.'; return }

  # Windows may refuse to start what no paid certificate vouches for. That is the owner's to decide.
  function Start-Or-Say([scriptblock]$start) {
    try { & $start } catch {
      $policy = Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\CI\Policy' -ErrorAction SilentlyContinue
      if ($policy.VerifiedAndReputablePolicyState -eq 1) {
        throw 'tether: Smart App Control is on, and Windows stopped Tether because it is not signed with a certificate. Nothing was installed.'
      }
      throw "tether: Windows did not start it, nothing was installed: $($_.Exception.Message)"
    }
  }

  $work = Join-Path ([IO.Path]::GetTempPath()) ('tether-' + [Guid]::NewGuid())
  New-Item -ItemType Directory $work | Out-Null
  try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    foreach ($f in $file, 'SHA256SUMS') {
      $to = Join-Path $work $f
      if ($from -like 'https://*') { Invoke-WebRequest -UseBasicParsing "$from/$f" -OutFile $to } else { Copy-Item -LiteralPath (Join-Path $from $f) $to }
    }
    $got = Join-Path $work $file
    # A cut or changed download is not installed.
    $want = Get-Content (Join-Path $work 'SHA256SUMS') | Where-Object { ($_ -split '\s+')[1] -eq $file } | ForEach-Object { ($_ -split '\s+')[0] }
    if (-not $want -or (Get-FileHash -Algorithm SHA256 -LiteralPath $got).Hash -ne $want) { throw 'tether: the download is damaged, nothing was installed' }

    if ($kind -eq 'app') {
      $p = Start-Or-Say { Start-Process -FilePath $got -ArgumentList '/S' -PassThru -Wait }
      if ($p.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $app)) { throw "tether: the installer ended with $($p.ExitCode)" }
      Start-Process -FilePath $app -WorkingDirectory $env:USERPROFILE
      Write-Host 'Tether is installed and open. From now on it updates itself.'
      return
    }
    $bin = if ($env:TETHER_BIN) { $env:TETHER_BIN } else { Join-Path $env:LOCALAPPDATA 'Programs\Tether' }
    Start-Or-Say { & $got place $bin }
    if ($LASTEXITCODE -ne 0) { throw 'tether: not installed' }
    # As it is written there: names like %USERPROFILE% stay names.
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    $path = [string]$k.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    if (($path -split ';') -notcontains $bin) { $k.SetValue('Path', (@($path.TrimEnd(';'), $bin) -ne '' -join ';'), 'ExpandString') }
    $k.Close()
    # Tells the programs that are open that the PATH changed.
    [Environment]::SetEnvironmentVariable('TETHER_NOTHING', $null, 'User')
    if (($env:Path -split ';') -notcontains $bin) { $env:Path += ";$bin" }
    Write-Host 'Next: tether pair'
  } finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
  }
}
