//! Память и CPU дерева процессов. Работает и на Windows 10: частный рабочий набор
//! считается постранично через QueryWorkingSet.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Крупные видимые окна процесса.
pub fn windows_of(pid: u32) -> Vec<HWND> {
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> BOOL {
        let data = &mut *(l.0 as *mut (u32, Vec<HWND>));
        let mut owner = 0;
        GetWindowThreadProcessId(w, Some(&mut owner));
        let mut r = Default::default();
        if owner == data.0 && IsWindowVisible(w).as_bool() && GetWindowRect(w, &mut r).is_ok() && r.right - r.left > 150 {
            data.1.push(w);
        }
        true.into()
    }
    let mut data = (pid, Vec::new());
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&mut data as *mut _ as isize)); }
    data.1
}

/// Убрать окна процесса под окна пользователя, не забирая фокус.
pub fn lower(pid: u32) {
    for w in windows_of(pid) {
        unsafe { let _ = SetWindowPos(w, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Usage {
    pub shell_mb: f64,
    pub web_mb: f64,
    pub total_mb: f64,
    pub commit_mb: f64,
    pub processes: u32,
    pub cpu_percent: f64,
    /// Процессы, память которых прочитать не удалось (в сумме их нет).
    pub unread: u32,
    /// Окно было свёрнуто во время замера: цифрам доверять нельзя.
    pub minimized: bool,
}

struct Proc {
    pid: u32,
    handle: HANDLE,
    name: String,
}

impl Drop for Proc {
    fn drop(&mut self) {
        unsafe { let _ = CloseHandle(self.handle); }
    }
}

fn times(h: HANDLE) -> (u64, u64) {
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    unsafe { let _ = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u); }
    (t(c), t(k) + t(u))
}

/// root и все его потомки.
fn tree(root: u32) -> (Vec<Proc>, u32) {
    let mut all: HashMap<u32, (u32, String)> = HashMap::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return (vec![], 0) };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            all.insert(e.th32ProcessID, (e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..len])));
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    let open = |pid: u32| unsafe {
        OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid)
            .ok()
            .map(|handle| Proc { pid, handle, name: all.get(&pid).map(|p| p.1.clone()).unwrap_or_default() })
    };
    let mut out: Vec<Proc> = open(root).into_iter().collect();
    let mut unread = 0;
    let mut i = 0;
    while i < out.len() {
        let parent = out[i].pid;
        let born = times(out[i].handle).0;
        for (&pid, (ppid, _)) in &all {
            if *ppid != parent || pid == parent || out.iter().any(|p| p.pid == pid) {
                continue;
            }
            match open(pid) {
                // PID могли переиспользовать: потомок не может быть старше родителя.
                Some(p) if times(p.handle).0 >= born => out.push(p),
                Some(_) => {}
                None => unread += 1,
            }
        }
        i += 1;
    }
    (out, unread)
}

fn private_ws(h: HANDLE) -> Option<u64> {
    let mut buf: Vec<usize> = vec![0; 1 << 16];
    loop {
        let bytes = (buf.len() * size_of::<usize>()) as u32;
        if unsafe { QueryWorkingSet(h, buf.as_mut_ptr().cast(), bytes) }.is_ok() {
            let n = buf[0].min(buf.len() - 1);
            let private = buf[1..=n].iter().filter(|&&e| e & 0x100 == 0).count();
            return Some(private as u64 * 4096);
        }
        let need = buf[0] + buf[0] / 4 + 1024;
        if need <= buf.len() || need > (1 << 24) {
            return None;
        }
        buf = vec![0; need];
    }
}

/// Память сейчас и средняя загрузка CPU (в % всей машины) за `window`.
pub fn measure(root: u32, window: Duration) -> Usage {
    let cpu = |ps: &[Proc]| ps.iter().map(|p| (p.pid, times(p.handle).1)).collect::<HashMap<_, _>>();
    let before = cpu(&tree(root).0);
    std::thread::sleep(window);
    let (procs, unread) = tree(root);
    let after = cpu(&procs);
    let spent: u64 = after.iter().map(|(pid, t)| t.saturating_sub(*before.get(pid).unwrap_or(t))).sum();
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
    let mut u = Usage { unread, processes: procs.len() as u32, ..Default::default() };
    u.cpu_percent = spent as f64 / 1e7 / window.as_secs_f64().max(0.001) / cores * 100.0;
    for p in &procs {
        let mb = |v: u64| v as f64 / 1048576.0;
        let Some(ws) = private_ws(p.handle) else {
            u.unread += 1;
            continue;
        };
        if p.name.eq_ignore_ascii_case("msedgewebview2.exe") {
            u.web_mb += mb(ws);
        } else {
            u.shell_mb += mb(ws);
        }
        let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        if unsafe { GetProcessMemoryInfo(p.handle, (&mut c as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), size) }.is_ok() {
            u.commit_mb += mb(c.PrivateUsage as u64);
        }
    }
    u.total_mb = u.shell_mb + u.web_mb;
    u.minimized = windows_of(root).iter().any(|&w| unsafe { IsIconic(w).as_bool() });
    u
}
