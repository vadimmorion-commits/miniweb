# Отдельный рабочий стол Windows для проверок с настоящими окнами: на экране его не видно, клавиатуру у людей
# он не отнимает. Нужен инструментам разработчика — они открываются только настоящим окном.
# Команды построчно на входе, на каждую — строка JSON на выходе.
Add-Type -ReferencedAssemblies System.Collections, System.Threading.Thread @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text; using System.Threading;
public static class Desk {
  delegate bool Each(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int left, top, right, bottom; }
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] struct STARTUPINFO {
    public int cb; public string reserved, desktop, title; public int x, y, w, h, cx, cy, fill, flags; public short show, reserved2;
    public IntPtr reserved3, stdin, stdout, stderr; }
  [StructLayout(LayoutKind.Sequential)] struct PROCESS_INFORMATION { public IntPtr process, thread; public int pid, tid; }
  [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern IntPtr CreateDesktopW(string name, IntPtr device, IntPtr mode, int flags, uint access, IntPtr security);
  [DllImport("user32.dll")] static extern bool SetThreadDesktop(IntPtr d);
  [DllImport("user32.dll")] static extern bool EnumDesktopWindows(IntPtr d, Each e, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h, Each e, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref RECT r);
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int n);
  [DllImport("user32.dll")] static extern long GetWindowLongPtrW(IntPtr h, int i);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint c);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint flags);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool CreateProcessW(string app, StringBuilder cmd, IntPtr pa, IntPtr ta, bool inherit, int flags, IntPtr env, string dir, ref STARTUPINFO si, out PROCESS_INFORMATION pi);

  static IntPtr desk;
  static string name;

  [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);

  public static bool Open(string n) {
    SetProcessDpiAwarenessContext(new IntPtr(-4));
    name = n;
    desk = CreateDesktopW(n, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero);
    return desk != IntPtr.Zero;
  }

  public static int Run(string line) {
    var si = new STARTUPINFO { desktop = "winsta0\\" + name };
    si.cb = Marshal.SizeOf(si);
    PROCESS_INFORMATION pi;
    return CreateProcessW(null, new StringBuilder(line), IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, null, ref si, out pi) ? pi.pid : -Marshal.GetLastWin32Error();
  }

  static void There(Action a) {
    var t = new Thread(() => { SetThreadDesktop(desk); a(); });
    t.Start(); t.Join();
  }

  static string Quote(string s) {
    var b = new StringBuilder("\"");
    foreach (var c in s) { if (c == '"' || c == '\\') b.Append('\\'); if (c >= ' ') b.Append(c); }
    return b.Append('"').ToString();
  }

  static string Box(RECT r) { return "[" + r.left + "," + r.top + "," + r.right + "," + r.bottom + "]"; }

  static string One(IntPtr h) {
    uint pid; GetWindowThreadProcessId(h, out pid);
    var cls = new StringBuilder(200); GetClassName(h, cls, 200);
    var title = new StringBuilder(300); GetWindowText(h, title, 300);
    RECT r, frame, client; GetWindowRect(h, out r);
    if (DwmGetWindowAttribute(h, 9, out frame, 16) != 0) frame = r;
    GetClientRect(h, out client); ClientToScreen(h, ref client);
    return "{\"h\":" + h.ToInt64() + ",\"pid\":" + pid + ",\"cls\":" + Quote(cls.ToString()) + ",\"title\":" + Quote(title.ToString()) +
      ",\"visible\":" + (IsWindowVisible(h) ? "true" : "false") + ",\"iconic\":" + (IsIconic(h) ? "true" : "false") +
      ",\"style\":" + GetWindowLongPtrW(h, -16) + ",\"ex\":" + GetWindowLongPtrW(h, -20) + ",\"owner\":" + GetWindow(h, 4).ToInt64() +
      ",\"rect\":" + Box(r) + ",\"frame\":" + Box(frame) + "}";
  }

  // Окна этого рабочего стола; с номером окна — его дочерние.
  public static string List(long parent) {
    var all = new List<string>();
    There(() => {
      Each add = (h, l) => { all.Add(One(h)); return true; };
      if (parent == 0) EnumDesktopWindows(desk, add, IntPtr.Zero); else EnumChildWindows(new IntPtr(parent), add, IntPtr.Zero);
    });
    return "[" + string.Join(",", all) + "]";
  }

  public static void Place(long h, int x, int y, int w, int hh) { There(() => SetWindowPos(new IntPtr(h), IntPtr.Zero, x, y, w, hh, 0x14)); }
  public static void Show(long h, int cmd) { There(() => ShowWindow(new IntPtr(h), cmd)); }
  public static void Post(long h, uint msg, long w, long l) { There(() => PostMessageW(new IntPtr(h), msg, new IntPtr(w), new IntPtr(l))); }
}
'@
if (-not [Desk]::Open("miniweb-test-$PID")) { 'нет'; exit 1 }
'ready'
while ($null -ne ($line = [Console]::In.ReadLine())) {
    $verb, $rest = $line -split ' ', 2
    $n = if ($verb -ne 'run') { @($rest -split ' ' | Where-Object { $_ } | ForEach-Object { [long]$_ }) }
    switch ($verb) {
        'run' { [Desk]::Run($rest) }
        'list' { [Desk]::List($(if ($n.Count) { $n[0] } else { 0 })) }
        'place' { [Desk]::Place($n[0], $n[1], $n[2], $n[3], $n[4]); '{}' }
        'show' { [Desk]::Show($n[0], $n[1]); '{}' }
        'post' { [Desk]::Post($n[0], $n[1], $n[2], $n[3]); '{}' }
        'exit' { exit 0 }
    }
}
