//! Один exe для замеров: распаковывает обе оболочки, гоняет их и Edge/Chrome, пишет отчёт рядом с собой.
mod cdp;

use common::measure::{lower, measure, Usage};
use common::{server, BROWSER_ARGS};
use serde_json::Value;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::*;

const RAW: &[u8] = include_bytes!("../../target/release/proto-raw.exe");
const TAURI: &[u8] = include_bytes!("../../target/release/proto-tauri.exe");

const SITES: [&str; 10] = [
    "https://uk.wikipedia.org/",
    "https://www.pravda.com.ua/",
    "https://github.com/",
    "https://www.bbc.com/",
    "https://www.youtube.com/",
    "https://developer.mozilla.org/",
    "https://www.ukr.net/",
    "https://stackoverflow.com/questions",
    "https://www.openstreetmap.org/",
    "https://rozetka.com.ua/",
];

fn registry(key: PCWSTR, value: PCWSTR, hive: HKEY) -> String {
    let mut buf = [0u16; 256];
    let mut size = 512u32;
    let ok = unsafe { RegGetValueW(hive, key, value, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
    if ok.is_ok() { String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]) } else { String::new() }
}

fn machine() -> (String, f64) {
    let nt = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let mut mem = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { let _ = GlobalMemoryStatusEx(&mut mem); }
    let gb = mem.ullTotalPhys as f64 / 1073741824.0;
    let mut p = windows::core::PWSTR::null();
    let version = unsafe {
        match webview2_com::Microsoft::Web::WebView2::Win32::GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut p) {
            Ok(()) => webview2_com::take_pwstr(p),
            Err(e) => format!("не найден ({e})"),
        }
    };
    let cpu = registry(w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"), w!("ProcessorNameString"), HKEY_LOCAL_MACHINE);
    let text = format!(
        "Windows сборка {}\nПроцессор: {}\nПамять: {gb:.1} ГБ, занято перед замером {}%\nWebView2: {version}\n",
        registry(nt, w!("CurrentBuildNumber"), HKEY_LOCAL_MACHINE),
        cpu.trim(),
        mem.dwMemoryLoad
    );
    (text, gb)
}

fn remove(dir: &Path) {
    for _ in 0..40 {
        if std::fs::remove_dir_all(dir).is_ok() || !dir.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn wait(mut child: Child, limit: Duration) {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    kill(child);
}

/// Завершает только то дерево процессов, которое запустили сами.
fn kill(mut child: Child) {
    let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).output();
    let _ = child.wait();
}

struct Bench {
    work: PathBuf,
    settle: u64,
    run_id: u32,
    /// Только для проверки кода: браузеры без окон.
    headless: bool,
}

impl Bench {
    fn profile(&mut self) -> PathBuf {
        self.run_id += 1;
        self.work.join(format!("p{}", self.run_id))
    }

    fn shell(&mut self, name: &str, mode: &str, urls: &str, blocker: bool) -> Value {
        let profile = self.profile();
        let out = profile.with_extension("json");
        let child = Command::new(self.work.join(format!("proto-{name}.exe")))
            .arg(format!("--mode={mode}"))
            .arg(format!("--urls={urls}"))
            .arg(format!("--blocker={}", blocker as u8))
            .arg(format!("--settle={}", self.settle))
            .arg(format!("--out={}", out.display()))
            .arg(format!("--profile={}", profile.display()))
            .spawn();
        match child {
            Ok(c) => wait(c, Duration::from_secs(900)),
            Err(e) => println!("  не запустился: {e}"),
        }
        let v = std::fs::read_to_string(&out).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
        remove(&profile);
        v
    }

    fn browser(&mut self, exe: &Path, urls: &[&str], profile: &Path) -> std::io::Result<Child> {
        Command::new(exe)
            .arg(format!("--user-data-dir={}", profile.display()))
            .args(["--no-first-run", "--no-default-browser-check", "--disable-sync", "--window-size=1280,800", "--window-position=0,0"])
            .arg(format!("{BROWSER_ARGS},msImplicitSignin"))
            .args(urls)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    }

    /// Миллисекунды от запуска процесса до загруженной локальной страницы, медиана из трёх.
    fn start_time(&mut self, target: &Result<&str, &Path>, port: u16, loaded: &Receiver<()>) -> Option<f64> {
        let url = format!("http://127.0.0.1:{port}/");
        let mut times = vec![];
        for _ in 0..3 {
            while loaded.try_recv().is_ok() {}
            let profile = self.profile();
            let started = Instant::now();
            let child = match target {
                Ok(shell) => Command::new(self.work.join(format!("proto-{shell}.exe")))
                    .args(["--mode=start", "--blocker=0"])
                    .arg(format!("--urls={url}"))
                    .arg(format!("--out={}", profile.with_extension("json").display()))
                    .arg(format!("--profile={}", profile.display()))
                    .spawn(),
                Err(exe) => self.browser(exe, &[&url], &profile),
            };
            let Ok(child) = child else { continue };
            if loaded.recv_timeout(Duration::from_secs(60)).is_ok() {
                times.push(started.elapsed().as_secs_f64() * 1000.0);
            }
            std::thread::sleep(Duration::from_secs(1));
            if target.is_ok() { wait(child, Duration::from_secs(20)) } else { kill(child) }
            remove(&profile);
        }
        times.sort_by(f64::total_cmp);
        times.get(times.len() / 2).copied()
    }

    /// Открывает вкладки по одной и каждую показывает до конца загрузки, как наши оболочки.
    fn browser_memory(&mut self, exe: &Path, urls: &[&str]) -> (Usage, usize) {
        let profile = self.profile();
        let mut first = vec!["--remote-debugging-port=0"];
        if self.headless {
            first.push("--headless=new");
        }
        first.push("about:blank");
        let Ok(child) = self.browser(exe, &first, &profile) else { return (Usage::default(), 0) };
        let loaded = cdp::open_tabs(&profile, urls, || lower(child.id()));
        std::thread::sleep(Duration::from_secs(self.settle));
        let u = measure(child.id(), Duration::from_secs(5));
        kill(child);
        remove(&profile);
        (u, loaded)
    }

    /// Обе оболочки (с блокировщиком и без) и браузеры на одном наборе адресов.
    fn section(&mut self, title: &str, prefix: &str, urls: &[&str], browsers: &[(&str, PathBuf)], report: &mut String, raw: &mut serde_json::Map<String, Value>, save: &dyn Fn(&str, &serde_json::Map<String, Value>)) {
        let n = urls.len();
        let joined = urls.join(" ");
        let _ = writeln!(report, "\n===== {title} =====");
        for (name, shell) in [("Tauri", "tauri"), ("WebView2 напрямую", "raw")] {
            for blocker in [false, true] {
                let title = format!("{name}, блокировщик {}", if blocker { "вкл" } else { "выкл" });
                println!("{n} вкладок: {title}...");
                let v = self.shell(shell, "run", &joined, blocker);
                let _ = writeln!(report, "\n{title}:");
                if v.is_null() {
                    report.push_str("  ЗАПУСК НЕ УДАЛСЯ\n");
                }
                row(report, "живые", &v["live"]);
                row(report, "спят все, кроме одной", &v["suspended"]);
                row(report, "выгружены", &v["discarded"]);
                let ms = |k: &str| v[k].as_f64().map_or("-".into(), |m| format!("{m:.0} мс"));
                if n > 1 {
                    let _ = writeln!(report, "  переключение {}, пробуждение {}, восстановление выгруженной {}, уснуло {} из {}", ms("switch_ms"), ms("wake_ms"), ms("restore_ms"), v["suspended_ok"], n - 1);
                }
                if let Some(bl) = v.get("blocker") {
                    let _ = writeln!(report, "  блокировщик: запросов {}, заблокировано {}, на запрос {:.0} мкс, загрузка списков {:.0} мс", bl["requests"], bl["blocked"], bl["avg_us"].as_f64().unwrap_or(0.0), bl["build_ms"].as_f64().unwrap_or(0.0));
                }
                for e in v["errors"].as_array().into_iter().flatten() {
                    let _ = writeln!(report, "  ошибка: {}", e.as_str().unwrap_or(""));
                }
                raw.insert(format!("{prefix}{shell}-{n}-{}", blocker as u8), v);
                save(report, raw);
            }
        }
        self.browsers_section(prefix, urls, browsers, report, raw, save);
    }

    fn browsers_section(&mut self, prefix: &str, urls: &[&str], browsers: &[(&str, PathBuf)], report: &mut String, raw: &mut serde_json::Map<String, Value>, save: &dyn Fn(&str, &serde_json::Map<String, Value>)) {
        let n = urls.len();
        for (name, exe) in browsers {
            println!("{n} вкладок: {name}...");
            let (usage, loaded) = self.browser_memory(exe, urls);
            let u = serde_json::to_value(usage).unwrap_or(Value::Null);
            let _ = writeln!(report, "\n{name} (новый профиль, без блокировщика):");
            let f = |k: &str| u[k].as_f64().unwrap_or(0.0);
            let flag = if u["minimized"] == true { " !окно было свёрнуто" } else { "" };
            let _ = writeln!(report, "  живые                  всего {:>7.0} МБ, commit {:>7.0}, CPU {:>4.1}%, процессов {}, загружено {loaded} из {n}{flag}", f("total_mb"), f("commit_mb"), f("cpu_percent"), f("processes"));
            raw.insert(format!("{prefix}{name}-{n}"), u);
            save(report, raw);
        }
    }
}

fn row(out: &mut String, label: &str, u: &Value) {
    if u.is_null() {
        return;
    }
    let f = |k: &str| u[k].as_f64().unwrap_or(0.0);
    let flags = format!(
        "{}{}",
        if u["minimized"] == true { " !окно было свёрнуто" } else { "" },
        if f("unread") > 0.0 { " !не все процессы прочитаны" } else { "" }
    );
    let _ = writeln!(
        out,
        "  {label:<22} всего {:>7.0} МБ (оболочка {:>5.0}, движок {:>7.0}), commit {:>7.0}, CPU {:>4.1}%, процессов {}{flags}",
        f("total_mb"), f("shell_mb"), f("web_mb"), f("commit_mb"), f("cpu_percent"), f("processes")
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let quick = args.iter().any(|a| a == "--quick");
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) };
    let (info, gb) = machine();
    let counts: &[usize] = if quick { &[3] } else if gb < 8.0 { &[1, 5, 10] } else { &[1, 5, 10, 20] };
    let work = std::env::temp_dir().join(format!("miniweb-bench-{}", std::process::id()));
    std::fs::create_dir_all(&work).expect("temp");
    std::fs::write(work.join("proto-raw.exe"), RAW).expect("unpack");
    std::fs::write(work.join("proto-tauri.exe"), TAURI).expect("unpack");
    let mut b = Bench { work: work.clone(), settle: if quick { 3 } else { 20 }, run_id: 0, headless: args.iter().any(|a| a == "--check-browsers") };

    let browsers: Vec<(&str, PathBuf)> = [("Edge", "msedge.exe"), ("Chrome", "chrome.exe")]
        .into_iter()
        .filter_map(|(name, exe)| {
            let key: Vec<u16> = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}").encode_utf16().chain([0]).collect();
            [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
                .into_iter()
                .map(|h| registry(PCWSTR(key.as_ptr()), PCWSTR::null(), h))
                .find(|p| !p.is_empty())
                .map(|p| (name, PathBuf::from(p.trim_matches('"'))))
        })
        .collect();

    let report_path = std::env::current_exe().expect("exe").with_file_name("miniweb-report.txt");
    let mut report = format!("Замеры miniweb, этап 0\n{info}");
    let mut raw_json = serde_json::Map::new();
    println!("{report}\nЗамер идёт {} минут. Окна будут открываться сами.\nНе закрывайте и не сворачивайте их, компьютер лучше не трогать.\n", if quick { "2–3" } else { "45–60" });
    let save = |text: &str, raw: &serde_json::Map<String, Value>| {
        let _ = std::fs::write(&report_path, format!("\u{feff}{text}\n--- подробные данные ---\n{}\n", serde_json::to_string(raw).unwrap_or_default()));
    };

    if b.headless {
        let (port, _rx) = server::start().expect("server");
        let local: Vec<String> = (1..=3).map(|k| format!("http://127.0.0.1:{port}/tab{k}.html")).collect();
        let urls: Vec<&str> = local.iter().map(String::as_str).collect();
        b.browsers_section("check-", &urls, &browsers, &mut report, &mut raw_json, &|_, _| {});
        println!("{report}");
        remove(&work);
        return;
    }

    println!("Время запуска...");
    let (port, loaded) = server::start().expect("server");
    report.push_str("\nЗапуск до загруженной локальной страницы (медиана из 3, новый профиль):\n");
    let targets: Vec<(&str, Result<&str, &Path>)> = [("Tauri", Ok("tauri")), ("WebView2 напрямую", Ok("raw"))]
        .into_iter()
        .chain(browsers.iter().map(|(n, p)| (*n, Err(p.as_path()))))
        .collect();
    for (name, target) in &targets {
        let ms = b.start_time(target, port, &loaded);
        let _ = writeln!(report, "  {name:<22} {}", ms.map_or("не удалось".into(), |m| format!("{m:.0} мс")));
        save(&report, &raw_json);
    }

    // Те же страницы, тот же порядок вкладок и пауза 10 с, что в замере Gunwale.
    let local: Vec<String> = (0..10).map(|k| format!("http://127.0.0.1:{port}/tab{}.html?t={}", k % 5 + 1, k + 1)).collect();
    let full_settle = b.settle;
    b.settle = if quick { 3 } else { 10 };
    for &n in if quick { &[3][..] } else { &[5, 10][..] } {
        let urls: Vec<&str> = local[..n].iter().map(String::as_str).collect();
        b.section(&format!("Локальные страницы из замера Gunwale, вкладок: {n}"), "local-", &urls, &browsers, &mut report, &mut raw_json, &save);
    }
    b.settle = full_settle;

    for &n in counts {
        let urls: Vec<&str> = SITES.iter().copied().cycle().take(n).collect();
        b.section(&format!("Настоящие сайты, вкладок: {n}"), "", &urls, &browsers, &mut report, &mut raw_json, &save);
    }

    println!("Меню поверх страницы...");
    report.push_str("\n===== Меню поверх страницы =====\n");
    for (name, shell) in [("Tauri", "tauri"), ("WebView2 напрямую", "raw")] {
        let v = b.shell(shell, "menu", SITES[0], false);
        let ms = |k: &str| v[k].as_f64().unwrap_or(0.0);
        let extra = v["with_menus"]["total_mb"].as_f64().unwrap_or(0.0) - v["before"]["total_mb"].as_f64().unwrap_or(0.0);
        let _ = writeln!(
            report,
            "{name}: отдельный WebView {:.0} мс (повторно {:.0}), всплывающее окно {:.0} мс (повторно {:.0}), оба добавили {extra:.0} МБ, снимок страницы {:.0} мс",
            ms("overlay_first_ms"), ms("overlay_again_ms"), ms("popup_first_ms"), ms("popup_again_ms"), ms("snapshot_ms")
        );
        raw_json.insert(format!("{shell}-menu"), v);
        save(&report, &raw_json);
    }

    remove(&work);
    println!("\nГотово. Пришлите файл:\n{}", report_path.display());
    if !args.iter().any(|a| a == "--no-pause") {
        println!("Нажмите Enter, чтобы закрыть окно.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
}
