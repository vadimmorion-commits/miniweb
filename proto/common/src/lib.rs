//! Общий сценарий замеров. Оболочка только создаёт, показывает и уничтожает WebView.
pub mod engine;
pub mod measure;
pub mod server;

use engine::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, HSTRING};

/// Те же флаги, что wry ставит по умолчанию, чтобы сравнение было честным.
pub const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion";
pub const WIDTH: i32 = 1280;
pub const HEIGHT: i32 = 800;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Tab,
    Overlay,
    Popup,
}

pub type Job = Box<dyn FnOnce(&ICoreWebView2Controller) + Send>;

pub trait Shell: Send + 'static {
    /// Создаёт пустой WebView и возвращается, когда он готов.
    fn create(&self, id: u32, kind: Kind);
    fn with(&self, id: u32, job: Job);
    fn show(&self, id: u32, visible: bool);
    fn destroy(&self, id: u32);
}

#[derive(Clone)]
pub struct Config {
    pub mode: String,
    pub urls: Vec<String>,
    pub blocker: bool,
    pub settle: u64,
    pub out: PathBuf,
    pub profile: PathBuf,
    pub extension: Option<PathBuf>,
}

impl Config {
    pub fn from_args() -> Self {
        let args: HashMap<String, String> = std::env::args()
            .skip(1)
            .filter_map(|a| a.strip_prefix("--").and_then(|a| a.split_once('=')).map(|(k, v)| (k.into(), v.into())))
            .collect();
        let get = |k: &str, d: &str| args.get(k).cloned().unwrap_or_else(|| d.into());
        Self {
            mode: get("mode", "run"),
            urls: get("urls", "https://example.com/").split(' ').filter(|s| !s.is_empty()).map(Into::into).collect(),
            blocker: get("blocker", "1") == "1",
            settle: get("settle", "20").parse().unwrap_or(20),
            out: get("out", "result.json").into(),
            profile: std::path::absolute(get("profile", "profile")).expect("profile path"),
            extension: args.get("ext").map(Into::into),
        }
    }
}

struct Driver<S: Shell> {
    shell: S,
    loaded_tx: Sender<u32>,
    loaded: Receiver<u32>,
    blocker: Option<Arc<Blocker>>,
    errors: Vec<String>,
}

const WAIT: Duration = Duration::from_secs(30);
const PAINT: &str = "new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>r(1))))";

impl<S: Shell> Driver<S> {
    fn call<T: Send + 'static>(&self, id: u32, f: impl FnOnce(&ICoreWebView2Controller) -> T + Send + 'static) -> Option<T> {
        let (tx, rx) = channel();
        self.shell.with(id, Box::new(move |c| { let _ = tx.send(f(c)); }));
        rx.recv_timeout(WAIT).ok()
    }

    fn note<T>(&mut self, what: &str, r: Option<windows::core::Result<T>>) -> Option<T> {
        match r {
            Some(Ok(v)) => Some(v),
            Some(Err(e)) => { self.errors.push(format!("{what}: {e}")); None }
            None => { self.errors.push(format!("{what}: нет ответа")); None }
        }
    }

    fn open(&mut self, id: u32, kind: Kind) {
        self.shell.create(id, kind);
        let (tx, blocker) = (self.loaded_tx.clone(), self.blocker.clone());
        let r = self.call(id, move |c| unsafe {
            let core = c.CoreWebView2()?;
            if let (Kind::Tab, Some(b)) = (kind, blocker) {
                attach_blocker(&core, b)?;
            }
            on_loaded(&core, id, tx)
        });
        self.note("создание WebView", r);
    }

    fn wait_load(&mut self, id: u32) -> bool {
        let end = Instant::now() + WAIT;
        while let Ok(done) = self.loaded.recv_timeout(end.saturating_duration_since(Instant::now())) {
            if done == id {
                return true;
            }
        }
        self.errors.push(format!("вкладка {id}: страница не загрузилась за 30 с"));
        false
    }

    fn navigate(&mut self, id: u32, url: &str) -> bool {
        while self.loaded.try_recv().is_ok() {}
        let url = HSTRING::from(url);
        let r = self.call(id, move |c| unsafe { c.CoreWebView2()?.Navigate(&url) });
        self.note("переход", r);
        self.wait_load(id)
    }

    fn eval(&mut self, id: u32, js: &str) -> Option<String> {
        let (tx, rx) = channel();
        let js = js.to_string();
        let r = self.call(id, move |c| unsafe { cdp_eval(&c.CoreWebView2()?, &js, tx) });
        self.note("CDP", r)?;
        rx.recv_timeout(WAIT).ok()
    }

    /// Миллисекунды от выбора вкладки до отрисованного кадра.
    fn switch(&mut self, from: u32, to: u32, wake: bool) -> f64 {
        let t = Instant::now();
        if wake {
            let r = self.call(to, |c| unsafe { resume(c) });
            self.note("пробуждение", r);
        }
        self.shell.show(to, true);
        self.shell.show(from, false);
        self.eval(to, PAINT);
        t.elapsed().as_secs_f64() * 1000.0
    }

    fn measure(&self, settle: u64) -> Value {
        std::thread::sleep(Duration::from_secs(settle));
        json!(measure::measure(std::process::id(), Duration::from_secs(5)))
    }

    fn run(&mut self, cfg: &Config) -> Value {
        let n = cfg.urls.len() as u32;
        for (i, url) in cfg.urls.iter().enumerate() {
            let id = i as u32;
            self.open(id, Kind::Tab);
            if id > 0 {
                self.shell.show(id - 1, false);
            }
            self.navigate(id, url);
        }
        self.shell.show(n - 1, false);
        self.shell.show(0, true);
        let mut out = json!({ "live": self.measure(cfg.settle) });

        let sample: Vec<u32> = (1..n).take(3).collect();
        let mut live_ms = vec![];
        for &i in &sample {
            live_ms.push(self.switch(0, i, false));
            self.switch(i, 0, false);
        }

        let mut slept = 0;
        for i in 1..n {
            let (tx, rx) = channel();
            let r = self.call(i, move |c| unsafe { suspend(c, tx) });
            if self.note("усыпление", r).is_some() && rx.recv_timeout(WAIT) == Ok(true) {
                slept += 1;
            }
        }
        if n > 1 {
            out["suspended"] = self.measure(cfg.settle);
            out["suspended_ok"] = json!(slept);
        }
        let mut wake_ms = vec![];
        for &i in &sample {
            wake_ms.push(self.switch(0, i, true));
            self.switch(i, 0, false);
        }

        for i in 1..n {
            self.shell.destroy(i);
        }
        if n > 1 {
            out["discarded"] = self.measure(cfg.settle);
            let t = Instant::now();
            self.open(1, Kind::Tab);
            self.navigate(1, &cfg.urls[1]);
            out["restore_ms"] = json!(t.elapsed().as_secs_f64() * 1000.0);
        }
        out["switch_ms"] = json!(median(live_ms));
        out["wake_ms"] = json!(median(wake_ms));
        out
    }

    /// Меню поверх страницы: отдельный WebView, всплывающее окно, снимок страницы.
    fn menu(&mut self, cfg: &Config) -> Value {
        self.open(0, Kind::Tab);
        self.navigate(0, &cfg.urls[0]);
        std::thread::sleep(Duration::from_secs(3));
        let mut out = json!({ "before": json!(measure::measure(std::process::id(), Duration::from_secs(1))) });
        for (id, kind, key, color) in [(100, Kind::Overlay, "overlay", "#2d6cdf"), (101, Kind::Popup, "popup", "#1f9d55")] {
            let t = Instant::now();
            self.open(id, kind);
            let html = format!("<body style='margin:0;background:{color};color:#fff;font:20px sans-serif;padding:16px'>Меню: {key}<p>Новая вкладка<p>Настройки");
            while self.loaded.try_recv().is_ok() {}
            let r = self.call(id, move |c| unsafe { c.CoreWebView2()?.NavigateToString(&HSTRING::from(html)) });
            self.note("меню", r);
            self.wait_load(id);
            self.eval(id, PAINT);
            out[format!("{key}_first_ms")] = json!(t.elapsed().as_secs_f64() * 1000.0);
            self.shell.show(id, false);
            let t = Instant::now();
            self.shell.show(id, true);
            self.eval(id, PAINT);
            out[format!("{key}_again_ms")] = json!(t.elapsed().as_secs_f64() * 1000.0);
        }
        out["with_menus"] = json!(measure::measure(std::process::id(), Duration::from_secs(1)));
        let t = Instant::now();
        let shot = self.eval_snapshot(0);
        out["snapshot_ms"] = json!(t.elapsed().as_secs_f64() * 1000.0);
        out["snapshot_kb"] = json!(shot.map(|s| s.len() / 1024));
        out
    }

    fn eval_snapshot(&mut self, id: u32) -> Option<String> {
        let (tx, rx) = channel();
        let r = self.call(id, move |c| unsafe {
            let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, result| {
                let _ = tx.send(result);
                Ok(())
            }));
            c.CoreWebView2()?.CallDevToolsProtocolMethod(&HSTRING::from("Page.captureScreenshot"), &HSTRING::from("{\"format\":\"jpeg\",\"quality\":80}"), &handler)
        });
        self.note("снимок", r)?;
        rx.recv_timeout(WAIT).ok()
    }

    fn checks(&mut self, cfg: &Config) -> Value {
        let mut out = json!({});
        let (port, _rx) = server::start().expect("server");
        self.open(0, Kind::Tab);
        out["load"] = json!(self.navigate(0, &format!("http://127.0.0.1:{port}/")));
        out["cdp"] = json!(self.eval(0, "1+1").map(|s| s.contains("\"value\":2")));

        let pdf = cfg.out.with_extension("pdf");
        let _ = std::fs::remove_file(&pdf);
        let (tx, rx) = channel();
        let path = HSTRING::from(pdf.as_os_str());
        let r = self.call(0, move |c| unsafe {
            let h = PrintToPdfCompletedHandler::create(Box::new(move |_, ok| { let _ = tx.send(ok); Ok(()) }));
            c.CoreWebView2()?.cast::<ICoreWebView2_7>()?.PrintToPdf(&path, None, &h)
        });
        self.note("печать", r);
        out["print_pdf"] = json!(rx.recv_timeout(WAIT) == Ok(true) && pdf.exists());
        let _ = std::fs::remove_file(&pdf);

        let r = self.call(0, |c| unsafe { c.CoreWebView2()?.OpenDevToolsWindow() });
        out["devtools"] = json!(self.note("DevTools", r).is_some());

        let file = cfg.profile.join("test.bin");
        let (tx, rx) = channel();
        let target = HSTRING::from(file.as_os_str());
        let url = HSTRING::from(format!("http://127.0.0.1:{port}/file"));
        let r = self.call(0, move |c| unsafe {
            let core = c.CoreWebView2()?;
            let h = DownloadStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    a.SetResultFilePath(&target)?;
                    a.SetHandled(true)?;
                    let _ = tx.send(());
                }
                Ok(())
            }));
            let mut token = 0i64;
            core.cast::<ICoreWebView2_4>()?.add_DownloadStarting(&h, &mut token)?;
            core.Navigate(&url)
        });
        self.note("загрузка", r);
        let started = rx.recv_timeout(WAIT).is_ok();
        std::thread::sleep(Duration::from_secs(2));
        out["download"] = json!(started && std::fs::read_to_string(&file).is_ok_and(|s| s == "download-ok"));

        if let Some(dir) = &cfg.extension {
            let (tx, rx) = channel();
            let dir = HSTRING::from(dir.as_os_str());
            let r = self.call(0, move |c| unsafe {
                let h = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |code, ext| {
                    let id = ext.and_then(|e| {
                        let mut p = windows::core::PWSTR::null();
                        e.Id(&mut p).ok().map(|_| take_pwstr(p))
                    });
                    let _ = tx.send(id.ok_or_else(|| format!("{code:?}")));
                    Ok(())
                }));
                c.CoreWebView2()?.cast::<ICoreWebView2_13>()?.Profile()?.cast::<ICoreWebView2Profile7>()?.AddBrowserExtension(&dir, &h)
            });
            self.note("расширение", r);
            match rx.recv_timeout(WAIT) {
                Ok(Ok(id)) => {
                    let ok = self.navigate(0, &format!("chrome-extension://{id}/popup/index.html"));
                    std::thread::sleep(Duration::from_secs(5));
                    out["extension"] = json!({ "loaded": true, "popup": ok, "popup_text": self.eval(0, "document.body.innerText.slice(0,200)") });
                }
                other => out["extension"] = json!({ "loaded": false, "error": format!("{other:?}") }),
            }
        }
        out
    }
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied()
}

/// Вызывается оболочкой в отдельном потоке, пока UI-поток крутит сообщения. Завершает процесс.
pub fn drive<S: Shell>(shell: S, cfg: Config) -> ! {
    measure::lower(std::process::id());
    let (loaded_tx, loaded) = channel();
    let blocker = cfg.blocker.then(Blocker::new);
    let mut d = Driver { shell, loaded_tx, loaded, blocker, errors: vec![] };
    let mut out = match cfg.mode.as_str() {
        "menu" => d.menu(&cfg),
        "checks" => d.checks(&cfg),
        "start" => {
            d.open(0, Kind::Tab);
            d.navigate(0, &cfg.urls[0]);
            std::thread::sleep(Duration::from_secs(2));
            json!({})
        }
        _ => d.run(&cfg),
    };
    if let Some(b) = &d.blocker {
        let seen = b.stats.seen.load(Ordering::Relaxed);
        out["blocker"] = json!({
            "build_ms": b.build_ms,
            "requests": seen,
            "blocked": b.stats.blocked.load(Ordering::Relaxed),
            "avg_us": b.stats.nanos.load(Ordering::Relaxed) as f64 / 1000.0 / seen.max(1) as f64,
        });
    }
    out["errors"] = json!(d.errors);
    // Для снимка экрана: держать окно открытым.
    let hold = std::env::args().find_map(|a| a.strip_prefix("--hold=").and_then(|v| v.parse().ok())).unwrap_or(0);
    std::thread::sleep(Duration::from_secs(hold));
    let _ = std::fs::write(&cfg.out, serde_json::to_string_pretty(&out).unwrap_or_default());
    std::process::exit(0)
}
