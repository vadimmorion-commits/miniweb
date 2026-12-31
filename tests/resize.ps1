# Меняет размер скрытого окна проверок: не показывает его и не делает активным.
param([int]$Id, [int]$Width, [int]$Height)
Add-Type -TypeDefinition @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class Win {
  public delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(Each f, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint id);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
}
"@
# Без этого Windows умножит размер на свой масштаб ещё раз.
[void][Win]::SetThreadDpiAwarenessContext([IntPtr]-4)
$found = @()
[Win]::EnumWindows({ param($h, $l)
  $owner = 0
  [void][Win]::GetWindowThreadProcessId($h, [ref]$owner)
  $name = [System.Text.StringBuilder]::new(256)
  [void][Win]::GetClassName($h, $name, 256)
  if ($owner -eq $Id -and $name.ToString() -like 'miniweb*') { $script:found += $h }
  $true
}, [IntPtr]::Zero) | Out-Null
foreach ($h in $found) {
  $scale = [Win]::GetDpiForWindow($h) / 96
  # SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE
  [void][Win]::SetWindowPos($h, [IntPtr]::Zero, 0, 0, [int]($Width * $scale), [int]($Height * $scale), 0x16)
}
$found.Count
