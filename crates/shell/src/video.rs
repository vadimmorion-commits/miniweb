//! «Запоминать место в видео»: сообщения страницы, возврат на место без звука.
use crate::app::App;
use crate::page;
use miniweb_core::passwords::origin;
use miniweb_core::settings::VideoResume;
use miniweb_core::tabs::TabId;
use miniweb_core::video::key;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
use webview2_com::{AddScriptToExecuteOnDocumentCreatedCompletedHandler, ExecuteScriptCompletedHandler};
use windows::core::{Interface, HSTRING};

/// Дольше страницу без звука не держим: видео на ней могло не оказаться.
const QUIET: Duration = Duration::from_secs(20);

impl App {
    /// Страница вкладки создаётся заново после выгрузки или перезапуска: есть ли куда вернуться.
    pub(crate) fn plan_resume(&mut self, id: TabId) {
        if !self.gone.remove(&id) || self.settings.video_resume == VideoResume::Off || self.tabs.is_private(id) {
            return;
        }
        let Some(url) = self.tabs.get(id).map(|t| t.url.clone()) else { return };
        let Ok(Some(pos)) = self.storage.video_resume(&url, crate::library::now()) else { return };
        if let Some(v) = self.views.get_mut(&id) {
            v.resume = key(&url).map(|k| (k, pos));
            v.quiet = v.resume.is_some().then(Instant::now);
        }
    }

    pub(crate) fn page_video(&mut self, id: TabId, source: &str, json: &str) {
        if self.settings.video_resume == VideoResume::Off || self.tabs.is_private(id) || self.tabs.get(id).is_none() {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(json) else { return };
        // Адрес называет сама страница; чужой сайт под своим именем записать нельзя.
        let Some(url) = v["u"].as_str().filter(|u| origin(u).is_some() && origin(u) == origin(source)) else { return };
        match v["video"].as_str() {
            Some("at") => {
                if let (Some(t), Some(d)) = (v["t"].as_f64(), v["d"].as_f64()) {
                    let _ = self.storage.video_at(url, t, d, crate::library::now());
                }
            }
            Some("ask") => {
                let Some(view) = self.views.get_mut(&id) else { return };
                if let Some((_, pos)) = view.resume.take_if(|r| key(url).as_ref() == Some(&r.0)) {
                    if let Some((_, core)) = &view.ctrl {
                        let _ = unsafe { core.PostWebMessageAsJson(&HSTRING::from(json!({ "miniwebResume": pos }).to_string())) };
                    }
                }
            }
            Some("restored") => self.let_sound(id),
            _ => {}
        }
    }

    fn let_sound(&mut self, id: TabId) {
        let Some(v) = self.views.get_mut(&id) else { return };
        if v.quiet.take().is_none() || v.shared.away.get() {
            return;
        }
        if let Some(c) = v.ctrl.as_ref().and_then(|c| c.1.cast::<ICoreWebView2_8>().ok()) {
            let _ = unsafe { c.SetIsMuted(false) };
        }
    }

    pub(crate) fn video_tick(&mut self) {
        let late: Vec<TabId> = self.views.iter().filter(|(_, v)| v.quiet.is_some_and(|q| q.elapsed() >= QUIET)).map(|(&id, _)| id).collect();
        for id in late {
            if let Some(v) = self.views.get_mut(&id) {
                v.resume = None;
            }
            self.let_sound(id);
        }
    }

    /// Настройку переключили: открытые страницы получают скрипт сразу, при выключении записанное стирается.
    pub(crate) fn video_switched(&mut self) {
        if self.settings.video_resume == VideoResume::Off {
            let _ = self.storage.clear_videos();
            return;
        }
        for v in self.views.values().filter(|v| !v.shared.private.get()) {
            let Some((_, core)) = &v.ctrl else { continue };
            let script = HSTRING::from(page::VIDEO_SCRIPT);
            unsafe {
                let _ = core.AddScriptToExecuteOnDocumentCreated(&script, &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))));
                let _ = core.ExecuteScript(&script, &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))));
            }
        }
    }
}
