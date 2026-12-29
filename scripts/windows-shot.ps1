# Development helper: drives and captures the rust-eq window without moving the
# user's cursor. Coordinates are client pixels.
#   windows-shot.ps1 -Out shot.png -Do "click 100 200; dbl 10 10; drag 1 2 3 4; wheel 5 5 120; key 0x20; text abc; wait 300"
param([string]$Out, [string]$Do = "", [int]$ProcessId = 0, [int]$W = 0, [int]$H = 0)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class U {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
  [StructLayout(LayoutKind.Sequential)] public struct P { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
}
"@
[void][U]::SetProcessDpiAwarenessContext([IntPtr](-4))
$p = if ($ProcessId) { Get-Process -Id $ProcessId } else { Get-Process rust-eq -ErrorAction Stop | Select-Object -First 1 }
$h = $p.MainWindowHandle
if ($h -eq [IntPtr]::Zero) { throw "no window" }
if ($W) { [void][U]::SetWindowPos($h, [IntPtr]::Zero, 0, 0, $W, $H, 0x16); Start-Sleep -Milliseconds 400 }
function L($x, $y) { [IntPtr](([int]$y -shl 16) -bor ([int]$x -band 0xffff)) }
function M($m, $w, $l) { [void][U]::PostMessage($h, $m, [IntPtr]$w, $l) }
foreach ($c in $Do.Split(';')) {
  $a = @($c.Trim() -split '\s+'); if (-not $a[0]) { continue }
  switch ($a[0]) {
    'move'  { M 0x200 0 (L $a[1] $a[2]) }
    'click' { M 0x200 0 (L $a[1] $a[2]); Start-Sleep -Milliseconds 60; M 0x201 1 (L $a[1] $a[2]); Start-Sleep -Milliseconds 60; M 0x202 0 (L $a[1] $a[2]) }
    'rclick' { M 0x200 0 (L $a[1] $a[2]); Start-Sleep -Milliseconds 60; M 0x204 2 (L $a[1] $a[2]); Start-Sleep -Milliseconds 60; M 0x205 0 (L $a[1] $a[2]) }
    'dbl'   { M 0x200 0 (L $a[1] $a[2]); 1..2 | % { Start-Sleep -Milliseconds 50; M 0x201 1 (L $a[1] $a[2]); Start-Sleep -Milliseconds 40; M 0x202 0 (L $a[1] $a[2]) } }
    'drag'  { M 0x200 0 (L $a[1] $a[2]); Start-Sleep -Milliseconds 60; M 0x201 1 (L $a[1] $a[2])
              1..10 | % { Start-Sleep -Milliseconds 25; M 0x200 1 (L ([int]$a[1] + ([int]$a[3] - [int]$a[1]) * $_ / 10) ([int]$a[2] + ([int]$a[4] - [int]$a[2]) * $_ / 10)) }
              Start-Sleep -Milliseconds 40; M 0x202 0 (L $a[3] $a[4]) }
    'wheel' { $q = New-Object U+P; $q.X = $a[1]; $q.Y = $a[2]; [void][U]::ClientToScreen($h, [ref]$q); M 0x200 0 (L $a[1] $a[2]); Start-Sleep -Milliseconds 60; M 0x20A ([int]$a[3] -shl 16) (L $q.X $q.Y) }
    'key'   { M 0x100 ([int]$a[1]) ([IntPtr]1); Start-Sleep -Milliseconds 40; M 0x101 ([int]$a[1]) ([IntPtr]0xC0000001L) }
    'text'  { foreach ($ch in $c.Trim().Substring(5).ToCharArray()) { M 0x102 ([int]$ch) ([IntPtr]1); Start-Sleep -Milliseconds 20 } }
    'wait'  { Start-Sleep -Milliseconds ([int]$a[1]) }
  }
  Start-Sleep -Milliseconds 120
}
Start-Sleep -Milliseconds 300
$r = New-Object U+R; [void][U]::GetWindowRect($h, [ref]$r)
$b = New-Object Drawing.Bitmap ($r.Rr - $r.L), ($r.B - $r.T)
$g = [Drawing.Graphics]::FromImage($b); $dc = $g.GetHdc()
[void][U]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc)
$b.Save($Out); "pid $($p.Id) dpi $([U]::GetDpiForWindow($h)) window $($b.Width)x$($b.Height)"
