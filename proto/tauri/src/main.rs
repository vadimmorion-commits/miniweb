#![windows_subsystem = "windows"]
//! Оболочка на Tauri 2: окно без своего WebView, вкладки добавляются как дочерние.
use common::*;
use tauri::webview::WebviewBuilder;
use tauri::window::WindowBuilder;
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};

struct TauriShell {
    app: AppHandle,
    cfg: Config,
}

impl TauriShell {
    fn get(&self, id: u32) -> Option<tauri::Webview> {
        self.app.get_webview(&format!("v{id}"))
    }
}

impl Shell for TauriShell {
    fn create(&self, id: u32, kind: Kind) {
        let label = format!("v{id}");
        // Метка освобождается после close() не мгновенно.
        for _ in 0..100 {
            if self.get(id).is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let url = WebviewUrl::External("about:blank".parse().expect("url"));
        let ext = self.cfg.extension.is_some();
        let Some(window) = self.app.get_window("main") else { return };
        let result = if kind == Kind::Popup {
            let at = window.inner_position().unwrap_or_default();
            let scale = window.scale_factor().unwrap_or(1.0);
            let builder = WebviewWindowBuilder::new(&self.app, &label, url)
                .data_directory(self.cfg.profile.clone())
                .additional_browser_args(BROWSER_ARGS)
                .browser_extensions_enabled(ext)
                .decorations(false)
                .inner_size(320.0 / scale, 240.0 / scale)
                .position((at.x + 420) as f64 / scale, (at.y + 40) as f64 / scale);
            window.hwnd().map(|h| builder.owner_raw(h)).and_then(|b| b.build()).map(|_| ())
        } else {
            let (pos, size) = if kind == Kind::Overlay { ((40, 40), (320, 240)) } else { ((0, 0), (WIDTH, HEIGHT)) };
            let builder = WebviewBuilder::new(&label, url)
                .focused(false)
                .data_directory(self.cfg.profile.clone())
                .additional_browser_args(BROWSER_ARGS)
                .browser_extensions_enabled(ext);
            window.add_child(builder, PhysicalPosition::new(pos.0, pos.1), PhysicalSize::new(size.0, size.1)).map(|_| ())
        };
        if let Err(e) = result {
            eprintln!("create: {e}");
        }
    }
    fn with(&self, id: u32, job: Job) {
        if let Some(w) = self.get(id) {
            let _ = w.with_webview(move |p| job(&p.controller()));
        }
    }
    fn show(&self, id: u32, visible: bool) {
        if let Some(w) = self.get(id) {
            let _ = if visible { w.show() } else { w.hide() };
        }
    }
    fn destroy(&self, id: u32) {
        if let Some(w) = self.get(id) {
            let _ = w.close();
        }
    }
}

fn main() {
    let cfg = Config::from_args();
    tauri::Builder::default()
        .setup(move |app| {
            WindowBuilder::new(app, "main")
                .title("proto-tauri")
                .focused(false)
                .position(0.0, 0.0)
                .inner_size(WIDTH as f64, HEIGHT as f64)
                .build()?
                .set_size(PhysicalSize::new(WIDTH, HEIGHT))?;
            let shell = TauriShell { app: app.handle().clone(), cfg: cfg.clone() };
            let cfg = cfg.clone();
            std::thread::spawn(move || drive(shell, cfg));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("tauri");
}
