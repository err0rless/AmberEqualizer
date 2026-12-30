# Development helper: drives and captures the AmberEQ window without moving the
# user's cursor. Coordinates are client pixels. Every button message directly
# follows a move because Windows reports the pointer as gone in between, which
# also cancels a click, so all messages of a click are posted at once.
#   windows-shot.ps1 -Out shot.png -Do "click 100 200; dbl 10 10; drag 1 2 3 4; wheel 5 5 120; key 0x20; focus; text abc; wait 300"
param([string]$Out, [string]$Do = "", [int]$ProcessId = 0, [int]$Width = 0, [int]$Height = 0)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class U {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
  [StructLayout(LayoutKind.Sequential)] public struct P { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static void Click(IntPtr h, uint down, IntPtr held, IntPtr at) { PostMessage(h, 0x200, IntPtr.Zero, at); PostMessage(h, down, held, at); PostMessage(h, down + 1, IntPtr.Zero, at); }
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint id);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  // MainWindowHandle is a helper window while the real one is behind others.
  public static IntPtr Find(int process) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint id; GetWindowThreadProcessId(h, out id);
      var name = new StringBuilder(64); GetClassName(h, name, 64);
      if (id == process && name.ToString() == "Window Class") { found = h; }
      return found == IntPtr.Zero;
    }, IntPtr.Zero);
    return found;
  }
}
"@
[void][U]::SetProcessDpiAwarenessContext([IntPtr](-4))
$p = if ($ProcessId) { Get-Process -Id $ProcessId } else { Get-Process amber-eq -ErrorAction Stop | Where-Object { $_.Path -like "*\rust-eq-dev\*" } | Select-Object -First 1 }
if (-not $p) { throw "the development instance is not running" }
$h = [U]::Find($p.Id)
if ($h -eq [IntPtr]::Zero) { throw "no window" }
if ($Width) { [void][U]::SetWindowPos($h, [IntPtr]::Zero, 0, 0, $Width, $Height, 0x16); Start-Sleep -Milliseconds 400 }
function L($x, $y) { [IntPtr](([int]$y -shl 16) -bor ([int]$x -band 0xffff)) }
# A move to the same place is ignored, hence the first one.
function Approach($x, $y) { M 0x200 0 (L ([int]$x + 1) $y); Start-Sleep -Milliseconds 40 }
function M($m, $w, $l) { [void][U]::PostMessage($h, $m, [IntPtr]$w, $l) }
function B($m, $w, $x, $y) { M 0x200 $w (L $x $y); M $m $w (L $x $y) }
foreach ($c in $Do.Split(';')) {
  $a = @($c.Trim() -split '\s+'); if (-not $a[0]) { continue }
  switch ($a[0]) {
    'move'  { M 0x200 0 (L $a[1] $a[2]) }
    'click' { Approach $a[1] $a[2]; [U]::Click($h, 0x201, [IntPtr]1, (L $a[1] $a[2])) }
    'rclick' { Approach $a[1] $a[2]; [U]::Click($h, 0x204, [IntPtr]2, (L $a[1] $a[2])) }
    'dbl'   { 1..2 | % { [U]::Click($h, 0x201, [IntPtr]1, (L ([int]$a[1] + $_) $a[2])); Start-Sleep -Milliseconds 60 } }
    'drag'  { B 0x201 1 $a[1] $a[2]
              1..10 | % { Start-Sleep -Milliseconds 25; M 0x200 1 (L ([int]$a[1] + ([int]$a[3] - [int]$a[1]) * $_ / 10) ([int]$a[2] + ([int]$a[4] - [int]$a[2]) * $_ / 10)) }
              Start-Sleep -Milliseconds 40; B 0x202 0 $a[3] $a[4] }
    'wheel' { $q = New-Object U+P; $q.X = $a[1]; $q.Y = $a[2]; [void][U]::ClientToScreen($h, [ref]$q); M 0x200 0 (L $a[1] $a[2]); M 0x20A ([int]$a[3] -shl 16) (L $q.X $q.Y) }
    'key'   { M 0x100 ([int]$a[1]) ([IntPtr]1); Start-Sleep -Milliseconds 40; M 0x101 ([int]$a[1]) ([IntPtr]0xC0000001L) }
    # Shows the keyboard focus without taking it from the user's window.
    'focus' { M 0x86 1 ([IntPtr]0); M 0x7 0 ([IntPtr]0) }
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
