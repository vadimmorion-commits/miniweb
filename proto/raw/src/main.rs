#![windows_subsystem = "windows"]
//! Оболочка напрямую на WebView2: одно окно, на каждый WebView своё дочернее окно.
use common::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct View {
    host: HWND,
    ctrl: ICoreWebView2Controller,
}

struct Ui {
    main: HWND,
    env: ICoreWebView2Environment,
    views: HashMap<u32, View>,
}

thread_local!(static UI: RefCell<Option<Ui>> = const { RefCell::new(None) });

type Task = Box<dyn FnOnce() + Send>;
const WM_TASK: u32 = WM_APP + 1;

#[derive(Clone, Copy)]
struct Raw(isize);

impl Raw {
    fn post(&self, f: impl FnOnce() + Send + 'static) {
        let task: *mut Task = Box::into_raw(Box::new(Box::new(f)));
        unsafe {
            if PostMessageW(Some(HWND(self.0 as _)), WM_TASK, WPARAM(task as usize), LPARAM(0)).is_err() {
                drop(Box::from_raw(task));
            }
        }
    }
}

unsafe fn new_window(class: PCWSTR, style: WINDOW_STYLE, parent: Option<HWND>, x: i32, y: i32, w: i32, h: i32) -> HWND {
    let instance = GetModuleHandleW(None).expect("module");
    CreateWindowExW(WINDOW_EX_STYLE::default(), class, w!("proto-raw"), style, x, y, w, h, parent, None, Some(instance.into()), None).expect("window")
}

fn create_view(id: u32, kind: Kind, done: Sender<()>) {
    let Some((main, env)) = UI.with(|u| u.borrow().as_ref().map(|u| (u.main, u.env.clone()))) else { return };
    let (host, w, h) = unsafe {
        match kind {
            Kind::Tab => (new_window(w!("proto"), WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN, Some(main), 0, 0, WIDTH, HEIGHT), WIDTH, HEIGHT),
            Kind::Overlay => (new_window(w!("proto"), WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN, Some(main), 40, 40, 320, 240), 320, 240),
            Kind::Popup => {
                let mut p = POINT { x: 420, y: 40 };
                let _ = windows::Win32::Graphics::Gdi::ClientToScreen(main, &mut p);
                (new_window(w!("proto"), WS_POPUP | WS_VISIBLE, Some(main), p.x, p.y, 320, 240), 320, 240)
            }
        }
    };
    unsafe {
        let _ = SetWindowPos(host, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |code, ctrl| {
        code?;
        let Some(ctrl) = ctrl else { return Ok(()) };
        unsafe {
            ctrl.SetBounds(RECT { left: 0, top: 0, right: w, bottom: h })?;
            ctrl.SetIsVisible(true)?;
        }
        UI.with(|u| u.borrow_mut().as_mut().map(|u| u.views.insert(id, View { host, ctrl })));
        let _ = done.send(());
        Ok(())
    }));
    unsafe {
        env.CreateCoreWebView2Controller(host, &handler).expect("controller");
    }
}

impl Shell for Raw {
    fn create(&self, id: u32, kind: Kind) {
        let (tx, rx) = channel();
        self.post(move || create_view(id, kind, tx));
        let _ = rx.recv_timeout(std::time::Duration::from_secs(30));
    }
    fn with(&self, id: u32, job: Job) {
        self.post(move || {
            // Клонируем до вызова: job может крутить сообщения и снова войти сюда.
            if let Some(c) = UI.with(|u| u.borrow().as_ref().and_then(|u| u.views.get(&id).map(|v| v.ctrl.clone()))) {
                job(&c);
            }
        });
    }
    fn show(&self, id: u32, visible: bool) {
        self.post(move || {
            if let Some((host, c)) = UI.with(|u| u.borrow().as_ref().and_then(|u| u.views.get(&id).map(|v| (v.host, v.ctrl.clone())))) {
                unsafe {
                    let _ = ShowWindow(host, if visible { SW_SHOWNA } else { SW_HIDE });
                    let _ = c.SetIsVisible(visible);
                }
            }
        });
    }
    fn destroy(&self, id: u32) {
        self.post(move || {
            if let Some(v) = UI.with(|u| u.borrow_mut().as_mut().and_then(|u| u.views.remove(&id))) {
                unsafe {
                    let _ = v.ctrl.Close();
                    let _ = DestroyWindow(v.host);
                }
            }
        });
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_TASK => {
            (Box::from_raw(w.0 as *mut Task))();
            LRESULT(0)
        }
        WM_CLOSE => std::process::exit(1),
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

fn environment(cfg: &Config) -> ICoreWebView2Environment {
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_additional_browser_arguments(BROWSER_ARGS.into());
        options.set_are_browser_extensions_enabled(cfg.extension.is_some());
    }
    let (tx, rx) = channel();
    let profile = HSTRING::from(cfg.profile.as_os_str());
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |code, env| {
        code?;
        let _ = tx.send(env);
        Ok(())
    }));
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &profile, &ICoreWebView2EnvironmentOptions::from(options), &handler).expect("WebView2 Runtime");
    }
    wait_with_pump(rx).ok().flatten().expect("environment")
}

fn main() {
    let cfg = Config::from_args();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().expect("COM");
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: GetModuleHandleW(None).expect("module").into(),
            lpszClassName: w!("proto"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let mut r = RECT { left: 0, top: 0, right: WIDTH, bottom: HEIGHT };
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        let _ = AdjustWindowRect(&mut r, style, false);
        let main = new_window(w!("proto"), style, None, 0, 0, r.right - r.left, r.bottom - r.top);
        let _ = ShowWindow(main, SW_SHOWNOACTIVATE);
        let env = environment(&cfg);
        UI.with(|u| *u.borrow_mut() = Some(Ui { main, env, views: HashMap::new() }));
        let shell = Raw(main.0 as isize);
        std::thread::spawn(move || drive(shell, cfg));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
