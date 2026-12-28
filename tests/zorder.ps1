# Дочерние окна браузера сверху вниз. Панель (Static) должна быть последней, иначе она закрывает страницу.
param($ProcId)
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class W {
  public delegate bool E(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(E e, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h, uint c);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
}
'@
$script:main = [IntPtr]::Zero
[W]::EnumWindows({ param($h, $l) $p = 0; [void][W]::GetWindowThreadProcessId($h, [ref]$p); $c = [Text.StringBuilder]::new(200); [void][W]::GetClassName($h, $c, 200); if ($p -eq $ProcId -and "$c" -like 'miniweb-*') { $script:main = $h }; $true }, [IntPtr]::Zero) | Out-Null
$h = [W]::GetWindow($script:main, 5)
while ($h -ne [IntPtr]::Zero) { $c = [Text.StringBuilder]::new(200); [void][W]::GetClassName($h, $c, 200); "$c"; $h = [W]::GetWindow($h, 2) }
