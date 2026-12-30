# Следит за активным окном, пока идут проверки. Свой браузер пользователя не считается:
# ищем только процессы, в командной строке которых есть папка данных проверок.
param($DataDir)
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class F {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
}
'@
'ready'
$seen = @{}
while ($true) {
    $p = [uint32]0
    [void][F]::GetWindowThreadProcessId([F]::GetForegroundWindow(), [ref]$p)
    if ($p -and -not $seen.ContainsKey($p)) {
        $process = Get-CimInstance Win32_Process -Filter "ProcessId=$p"
        $seen[$p] = [bool]($process.CommandLine -like "*$DataDir*")
    }
    if ($seen[$p]) { "stolen $p $((Get-CimInstance Win32_Process -Filter "ProcessId=$p").Name)"; break }
    Start-Sleep -Milliseconds 30
}
