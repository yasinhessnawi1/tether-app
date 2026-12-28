# Real keys and clicks for the window run on Windows, as window-hand.js makes them on a Mac.
#   window-hand.ps1 <folder> <file with the process id of the app>
# The page puts <n>.do there, one line for each thing; <n>.end says "ok", or what went wrong.
#   key <code of a Mac> [control,shift,...]   type <text>   size <width> <height>   front
#   click <x> <y> <height> [right]   a point of the page      down <x> <y>   up <x> <y>   the button is held in between
#   hold <code> <ms>   a key held for so long, which comes again and again
param([string]$folder, [string]$pidFile)
$ErrorActionPreference = 'Stop'
Add-Type @"
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text; using System.Threading;
public static class Hand {
  [StructLayout(LayoutKind.Sequential)] struct Mouse { public int x, y; public uint data, flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] struct Key { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] struct Either { [FieldOffset(0)] public Mouse m; [FieldOffset(0)] public Key k; }
  [StructLayout(LayoutKind.Sequential)] struct Input { public uint type; public Either u; }
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int left, top, right, bottom; }
  [StructLayout(LayoutKind.Sequential)] struct Point { public int x, y; }
  delegate bool Each(IntPtr w, IntPtr p);
  [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint n, Input[] all, int size);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr w);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint pid);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each f, IntPtr p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr w, ref Point p);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr w, out Rect r);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr w, out Rect r);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr w, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32.dll")] static extern short VkKeyScan(char c);
  [DllImport("user32.dll")] static extern uint MapVirtualKey(uint c, uint how);
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr w, StringBuilder s, int n);
  static Hand() { SetProcessDPIAware(); }
  static void Send(Input i) { if (SendInput(1, new[] { i }, Marshal.SizeOf(typeof(Input))) != 1) throw new Exception("Windows took no input: " + Marshal.GetLastWin32Error()); }
  static readonly HashSet<ushort> Far = new HashSet<ushort> { 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2E };
  public static void Press(ushort vk, bool down) {
    var i = new Input { type = 1 };
    i.u.k = new Key { vk = vk, scan = (ushort)MapVirtualKey(vk, 0), flags = (down ? 0u : 2u) | (Far.Contains(vk) ? 1u : 0u) };
    Send(i);
  }
  public static void Tap(ushort vk, ushort[] mods) {
    foreach (var m in mods) Press(m, true);
    Press(vk, true); Press(vk, false);
    for (int i = mods.Length - 1; i >= 0; i--) Press(mods[i], false);
  }
  public static void Type(string text) {
    foreach (char c in text) {
      short k = VkKeyScan(c);
      if (k == -1) throw new Exception("no key for " + c);
      var mods = new List<ushort>();
      if ((k & 0x100) != 0) mods.Add(0x10); if ((k & 0x200) != 0) mods.Add(0x11); if ((k & 0x400) != 0) mods.Add(0x12);
      Tap((ushort)(k & 0xff), mods.ToArray()); Thread.Sleep(5);
    }
  }
  static void Button(uint flags) { var i = new Input { type = 0 }; i.u.m = new Mouse { flags = flags }; Send(i); Thread.Sleep(50); }
  public static IntPtr Main(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((w, p) => { uint of; GetWindowThreadProcessId(w, out of); Rect r; GetWindowRect(w, out r);
      if (of == pid && IsWindowVisible(w) && r.right - r.left > 300 && r.bottom - r.top > 200) { found = w; return false; } return true; }, IntPtr.Zero);
    if (found == IntPtr.Zero) throw new Exception("no window of " + pid);
    return found;
  }
  public static string Front() { var w = GetForegroundWindow(); uint pid; GetWindowThreadProcessId(w, out pid); var s = new StringBuilder(200); GetWindowText(w, s, 200); return pid + " " + s; }
  public static void Bring(IntPtr w) {
    // Only who had the last input may bring a window to the front.
    for (int i = 0; i < 20 && GetForegroundWindow() != w; i++) { Press(0x87, true); Press(0x87, false); SetForegroundWindow(w); Thread.Sleep(100); }
    if (GetForegroundWindow() != w) throw new Exception("it did not come to the front; there is " + Front());
  }
  static void To(IntPtr w, int x, int y) { var p = new Point { x = x, y = y }; ClientToScreen(w, ref p); SetCursorPos(p.x, p.y); Button(1); }
  public static void Click(IntPtr w, int x, int y, bool right) { To(w, x, y); Button(right ? 8u : 2u); Button(right ? 16u : 4u); }
  public static void Hold(IntPtr w, int x, int y, bool down) { To(w, x, y); Button(down ? 2u : 4u); }
  /// The page gets as much room as in a window of this size on a Mac, whose title takes 28.
  public static void Size(IntPtr w, int wide, int high) {
    for (int i = 0; i < 2; i++) { Rect o, c; GetWindowRect(w, out o); GetClientRect(w, out c);
      SetWindowPos(w, IntPtr.Zero, 0, 0, wide + (o.right - o.left) - c.right, high - 28 + (o.bottom - o.top) - c.bottom, 0x14); Thread.Sleep(100); }
  }
  public static string Where(IntPtr w) { Rect o, c; GetWindowRect(w, out o); GetClientRect(w, out c); return "window at " + o.left + "," + o.top + ", inside " + c.right + "," + c.bottom; }
}
"@
# The keys by their code on a Mac, which src/smoke-look.ts has.
$keys = @{ 0 = 0x41; 15 = 0x52; 48 = 0x09; 53 = 0x1B; 36 = 0x0D; 50 = 0xC0; 11 = 0x42; 16 = 0x59; 14 = 0x45; 37 = 0x4C; 17 = 0x54; 18 = 0x31; 19 = 0x32; 25 = 0x39; 45 = 0x4E; 13 = 0x57; 38 = 0x4A; 24 = 0xBB; 27 = 0xBD
  29 = 0x30; 125 = 0x28; 126 = 0x26; 115 = 0x24; 119 = 0x23; 12 = 0x51; 3 = 0x46; 35 = 0x50; 51 = 0x08; 43 = 0xBC; 123 = 0x25; 124 = 0x27; 109 = 0x79; 49 = 0x20; 1 = 0x53; 9 = 0x56; 8 = 0x43 }
$held = @{ control = 0x11; shift = 0x10; option = 0x12 }
function Code($c) { if (-not $keys.ContainsKey([int]$c)) { throw "no key $c here" }; [uint16]$keys[[int]$c] }
function Do-Line($line) {
  $w = [Hand]::Main([uint32](Get-Content $pidFile))
  $verb, $rest = $line -split ' '
  $rest = @($rest)
  if ($verb -in 'key', 'type', 'click', 'down', 'hold' -and -not [Hand]::Front().StartsWith("$(Get-Content $pidFile) ")) { throw "another app is in front, so nothing was pressed: $([Hand]::Front())" }
  switch ($verb) {
    'key' { $mods = @(if ($rest.Count -gt 1) { $rest[1] -split ',' | ForEach-Object { if (-not $held[$_]) { throw "no $_ here" }; [uint16]$held[$_] } }); [Hand]::Tap((Code $rest[0]), [uint16[]]$mods) }
    'type' { [Hand]::Type($line.Substring(5)) }
    'click' { [Hand]::Click($w, $rest[0], $rest[1], $rest[3] -eq 'right') }
    'down' { [Hand]::Hold($w, $rest[0], $rest[1], $true) }
    'up' { [Hand]::Hold($w, $rest[0], $rest[1], $false) }
    'hold' {
      $k = Code $rest[0]; $end = (Get-Date).AddMilliseconds([int]$rest[1])
      [Hand]::Press($k, $true); Start-Sleep -Milliseconds 300
      while ((Get-Date) -lt $end) { [Hand]::Press($k, $true); Start-Sleep -Milliseconds 50 }
      [Hand]::Press($k, $false)
    }
    'front' { [Hand]::Bring($w) }
    'size' { [Hand]::Size($w, $rest[0], $rest[1]) }
    default { throw "nobody can do this here: $line" }
  }
  Start-Sleep -Milliseconds 50
  $script:where = [Hand]::Where($w)
}
Set-Content "$folder\ready" 'ok'
while ($true) {
  foreach ($f in Get-ChildItem "$folder\*.do" -ErrorAction SilentlyContinue | Sort-Object Name) {
    if (-not $f.Length) { continue }
    Start-Sleep -Milliseconds 5
    $said = try { foreach ($l in [IO.File]::ReadAllText($f.FullName) -split "`n") { if ($l) { Do-Line $l } }; "ok $where" } catch { "$_" }
    Remove-Item $f.FullName
    [IO.File]::WriteAllText("$($f.FullName).tmp", $said)
    Move-Item "$($f.FullName).tmp" ($f.FullName -replace '\.do$', '.end')
  }
  Start-Sleep -Milliseconds 30
}
