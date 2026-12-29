//! Разрешения сайтов: камера, микрофон, место, уведомления. Спрашиваем в своей панели, а ответы помнит
//! сам профиль WebView2: обычный — на диске, приватный — пока открыты приватные вкладки.
use crate::app::{App, Msg};
use crate::panel::PanelKind;
use crate::post;
use miniweb_core::tabs::TabId;
use serde_json::{json, Value};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, HSTRING};

/// Вопрос страницы: само событие и отсрочка ответа на него.
pub type Waiting = (ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2Deferral);

/// Запомненные ответы: вид, сайт, разрешено ли.
pub type Saved = Vec<(i32, String, bool)>;

struct Ask {
    /// По номеру ответ не достанется вопросу, который успел смениться под мышью.
    id: u32,
    tab: TabId,
    site: String,
    kind: COREWEBVIEW2_PERMISSION_KIND,
    waiting: Vec<Waiting>,
}

#[derive(Default)]
pub struct Permissions {
    asks: Vec<Ask>,
    last: u32,
    saved: Saved,
}

/// Что спрашиваем сами; остальное WebView2 решает, как раньше.
pub fn ours(kind: COREWEBVIEW2_PERMISSION_KIND) -> bool {
    [COREWEBVIEW2_PERMISSION_KIND_CAMERA, COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS].contains(&kind)
}

fn what(kind: COREWEBVIEW2_PERMISSION_KIND) -> &'static str {
    match kind {
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => "использовать камеру",
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => "использовать микрофон",
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => "узнать, где вы находитесь",
        _ => "присылать уведомления",
    }
}

fn name(kind: COREWEBVIEW2_PERMISSION_KIND) -> &'static str {
    match kind {
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => "камера",
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => "микрофон",
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => "местоположение",
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => "уведомления",
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => "чтение буфера обмена",
        _ => "другое",
    }
}

/// `remember: false` — только на этот раз.
fn reply((args, deferral): Waiting, allow: bool, remember: bool) {
    unsafe {
        // Не вышло сказать «не запоминать» — не отвечаем за человека, пусть спросит сам WebView2.
        if remember || args.cast::<ICoreWebView2PermissionRequestedEventArgs3>().and_then(|a| a.SetSavesInProfile(false)).is_ok() {
            let _ = args.SetState(if allow { COREWEBVIEW2_PERMISSION_STATE_ALLOW } else { COREWEBVIEW2_PERMISSION_STATE_DENY });
        }
        let _ = deferral.Complete();
    }
}

impl App {
    pub(crate) fn permission_asked(&mut self, tab: TabId, site: String, kind: COREWEBVIEW2_PERMISSION_KIND, waiting: Waiting) {
        let asks = &mut self.permissions.asks;
        match asks.iter_mut().find(|a| a.tab == tab && a.kind == kind && a.site == site) {
            Some(ask) => ask.waiting.push(waiting),
            None => {
                self.permissions.last += 1;
                asks.push(Ask { id: self.permissions.last, tab, site, kind, waiting: vec![waiting] });
            }
        }
        self.ui_changed = true;
    }

    /// Вопрос открытой вкладки для верхней панели.
    pub(crate) fn permission_state(&self) -> Value {
        match self.permissions.asks.iter().find(|a| a.tab == self.tabs.active()) {
            Some(a) => json!({ "id": a.id, "site": a.site.trim_start_matches("https://"), "what": what(a.kind) }),
            None => Value::Null,
        }
    }

    /// Ответ человека: `allow`, `deny` или `later` — отказать только сейчас.
    pub(crate) fn permit(&mut self, id: u32, answer: &str) {
        let Some(at) = self.permissions.asks.iter().position(|a| a.id == id) else { return };
        for waiting in self.permissions.asks.remove(at).waiting {
            reply(waiting, answer == "allow", answer != "later");
        }
        self.ui_changed = true;
    }

    /// Страница сменилась или закрывается: её вопросы снимаются.
    pub(crate) fn drop_asks(&mut self, tab: TabId) {
        let (gone, left) = std::mem::take(&mut self.permissions.asks).into_iter().partition::<Vec<_>, _>(|a| a.tab == tab);
        self.permissions.asks = left;
        for waiting in gone.into_iter().flat_map(|a| a.waiting) {
            self.ui_changed = true;
            reply(waiting, false, false);
        }
    }

    pub(crate) fn permission_list(&self) -> Value {
        self.permissions.saved.iter().map(|(kind, site, allowed)| json!([kind, site, name(COREWEBVIEW2_PERMISSION_KIND(*kind)), allowed])).collect()
    }

    pub(crate) fn permissions_read(&mut self, saved: Saved) {
        self.permissions.saved = saved;
        self.ui_changed = true;
    }

    /// Профиль панели — тот же, что у обычных вкладок.
    fn permission_profile(&self) -> Option<ICoreWebView2Profile4> {
        self.profile()?.cast().ok()
    }

    fn read_permissions(&self) {
        let Some(profile) = self.permission_profile() else { return };
        let handler = GetNonDefaultPermissionSettingsCompletedHandler::create(Box::new(|_, list| {
            let mut saved = Saved::new();
            if let Some(list) = list {
                unsafe {
                    let mut count = 0;
                    list.Count(&mut count)?;
                    for i in 0..count {
                        let item = list.GetValueAtIndex(i)?;
                        let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                        let mut state = COREWEBVIEW2_PERMISSION_STATE::default();
                        item.PermissionKind(&mut kind)?;
                        item.PermissionState(&mut state)?;
                        saved.push((kind.0, crate::page::text(|p| item.PermissionOrigin(p)), state == COREWEBVIEW2_PERMISSION_STATE_ALLOW));
                    }
                }
            }
            post(Msg::Permissions(saved));
            Ok(())
        }));
        let _ = unsafe { profile.GetNonDefaultPermissionSettings(&handler) };
    }

    pub(crate) fn permissions_command(&mut self, cmd: &str, v: &Value) {
        match cmd {
            "permList" => self.read_permissions(),
            "permForget" => {
                let (Some(profile), Some(kind), Some(site)) = (self.permission_profile(), v["kind"].as_i64(), v["site"].as_str()) else { return };
                let handler = SetPermissionStateCompletedHandler::create(Box::new(|_| {
                    post(Msg::PermissionsChanged);
                    Ok(())
                }));
                let _ = unsafe { profile.SetPermissionState(COREWEBVIEW2_PERMISSION_KIND(kind as i32), &HSTRING::from(site), COREWEBVIEW2_PERMISSION_STATE_DEFAULT, &handler) };
            }
            _ => {}
        }
    }

    pub(crate) fn permissions_changed(&self) {
        if self.panel == Some(PanelKind::Settings) {
            self.read_permissions();
        }
    }
}
