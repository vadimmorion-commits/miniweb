//! Всё, что одинаково для обеих оболочек: перехват, блокировщик, асинхронные вызовы WebView2.
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::Engine;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Instant;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, HSTRING, PWSTR};

#[derive(Default)]
pub struct Stats {
    pub seen: AtomicU64,
    pub blocked: AtomicU64,
    pub nanos: AtomicU64,
}

pub struct Blocker {
    engine: Engine,
    pub stats: Stats,
    pub build_ms: f64,
}

impl Blocker {
    pub fn new() -> Arc<Self> {
        let t = Instant::now();
        let mut set = FilterSet::new(false);
        set.add_filter_list(include_str!("../../data/easylist.txt").to_string(), ParseOptions::default());
        set.add_filter_list(include_str!("../../data/easyprivacy.txt").to_string(), ParseOptions::default());
        let engine = Engine::new_with_filter_set(set);
        Arc::new(Self { engine, stats: Stats::default(), build_ms: t.elapsed().as_secs_f64() * 1000.0 })
    }
}

fn kind(c: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
    match c {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "subdocument",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xmlhttprequest",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
        _ => "other",
    }
}

unsafe fn text(f: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut p = PWSTR::null();
    if f(&mut p).is_err() {
        return String::new();
    }
    take_pwstr(p)
}

pub unsafe fn attach_blocker(core: &ICoreWebView2, blocker: Arc<Blocker>) -> windows::core::Result<()> {
    let all = HSTRING::from("*");
    match core.cast::<ICoreWebView2_22>() {
        // Ловим и запросы из рамок других сайтов и воркеров.
        Ok(c) => c.AddWebResourceRequestedFilterWithRequestSourceKinds(&all, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL)?,
        Err(_) => core.AddWebResourceRequestedFilter(&all, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?,
    }
    let env = core.cast::<ICoreWebView2_2>()?.Environment()?;
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
        let (Some(sender), Some(args)) = (sender, args) else { return Ok(()) };
        let t = Instant::now();
        let url = text(|p| args.Request()?.Uri(p));
        let source = text(|p| sender.Source(p));
        let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_OTHER;
        args.ResourceContext(&mut ctx)?;
        // Переход самой вкладки на новый адрес не блокируем.
        let top = ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT && (source == url || !source.starts_with("http"));
        let block = !top
            && Request::new(&url, &source, kind(ctx), "GET")
                .map(|r| { let m = blocker.engine.check_network_request(&r); m.filter.is_some() && (m.exception.is_none() || m.important) })
                .unwrap_or(false);
        blocker.stats.seen.fetch_add(1, Ordering::Relaxed);
        blocker.stats.nanos.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        if block {
            blocker.stats.blocked.fetch_add(1, Ordering::Relaxed);
            let resp = env.CreateWebResourceResponse(None, 403, &HSTRING::from("Blocked"), &HSTRING::new())?;
            args.SetResponse(&resp)?;
        }
        Ok(())
    }));
    let mut token = 0i64;
    core.add_WebResourceRequested(&handler, &mut token)
}

pub unsafe fn on_loaded(core: &ICoreWebView2, id: u32, tx: Sender<u32>) -> windows::core::Result<()> {
    let handler = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
        let _ = tx.send(id);
        Ok(())
    }));
    let mut token = 0i64;
    core.add_NavigationCompleted(&handler, &mut token)
}

/// Выполнить JS через CDP и дождаться промиса.
pub unsafe fn cdp_eval(core: &ICoreWebView2, js: &str, done: Sender<String>) -> windows::core::Result<()> {
    let params = serde_json::json!({ "expression": js, "awaitPromise": true, "returnByValue": true }).to_string();
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, result| {
        let _ = done.send(result);
        Ok(())
    }));
    core.CallDevToolsProtocolMethod(&HSTRING::from("Runtime.evaluate"), &HSTRING::from(params), &handler)
}

pub unsafe fn suspend(ctrl: &ICoreWebView2Controller, done: Sender<bool>) -> windows::core::Result<()> {
    ctrl.SetIsVisible(false)?;
    let core = ctrl.CoreWebView2()?;
    if let Ok(c) = core.cast::<ICoreWebView2_19>() {
        c.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW)?;
    }
    let handler = TrySuspendCompletedHandler::create(Box::new(move |_, ok| {
        let _ = done.send(ok);
        Ok(())
    }));
    core.cast::<ICoreWebView2_3>()?.TrySuspend(&handler)
}

pub unsafe fn resume(ctrl: &ICoreWebView2Controller) -> windows::core::Result<()> {
    let core = ctrl.CoreWebView2()?;
    core.cast::<ICoreWebView2_3>()?.Resume()?;
    if let Ok(c) = core.cast::<ICoreWebView2_19>() {
        c.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL)?;
    }
    Ok(())
}
