//! Детский режим: на всё окно один отдельный WebView со списком роликов с выбранных каналов. Открыть в нём
//! можно только их; ни вкладок, ни адресной строки, ни меню. Выход — по паролю взрослого.
use crate::app::{App, Msg};
use crate::page::{self, Shared};
use crate::post;
use crate::vault;
use miniweb_core::blocker::Level;
use miniweb_core::subs::{self, Channel};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{w, Interface, HSTRING};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::*;

const SCRIPT: &str = include_str!("kids.js");
/// Короче пароль ребёнок подберёт перебором.
const PASSWORD_MIN: usize = 4;

pub struct Kids {
    host: HWND,
    ctrl: Option<ICoreWebView2Controller>,
    shared: Rc<Shared>,
    /// Ролики, которые можно открыть.
    allowed: Rc<RefCell<HashSet<String>>>,
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Страница со списком. Своя и маленькая: интерфейс браузера ребёнку не нужен.
fn list_page(channels: &[Channel], wrong: bool) -> String {
    let mut body = String::new();
    for c in channels.iter().filter(|c| c.kids && !c.videos.is_empty()) {
        body.push_str(&format!("<h2>{}</h2><div class=row>", escape(&c.title)));
        for (v, fresh) in &c.videos {
            let mark = if *fresh { "<b>новое</b>" } else { "" };
            body.push_str(&format!("<button data-id=\"{}\"><img src=\"https://i.ytimg.com/vi/{}/mqdefault.jpg\" alt=\"\" loading=lazy>{mark}<span>{}</span></button>", v.id, v.id, escape(&v.title)));
        }
        body.push_str("</div>");
    }
    if body.is_empty() {
        body = "<h2>Здесь пока нет мультиков</h2><p>Взрослым: выйдите и отметьте в «Подписках» каналы «Для детей».</p>".into();
    }
    let error = if wrong { "<p class=wrong>Неверный пароль</p>" } else { "" };
    let open = if wrong { " open" } else { "" };
    format!(
        "<!DOCTYPE html><html lang=ru><meta charset=utf-8><title>Мультики</title><style>\
        body{{margin:0;padding:16px 24px 80px;background:#14161a;color:#f2f2f2;font:18px system-ui}}\
        h2{{margin:18px 0 10px}} .row{{display:grid;grid-template-columns:repeat(auto-fill,minmax(240px,1fr));gap:16px}}\
        .row button{{position:relative;padding:0;border:0;border-radius:14px;overflow:hidden;background:#242830;color:inherit;font:inherit;text-align:left;cursor:pointer}}\
        img{{display:block;width:100%;aspect-ratio:16/9;object-fit:cover}} span{{display:block;padding:10px 12px}}\
        b{{position:absolute;top:8px;left:8px;padding:2px 10px;border-radius:10px;background:#e0483c}}\
        details{{position:fixed;right:16px;bottom:12px;padding:8px 12px;border-radius:12px;background:#242830;font-size:14px}}\
        input,form button{{font:inherit;padding:6px 10px}} .wrong{{color:#ff8a80;margin:6px 0 0}}\
        </style><body>{body}<details{open}><summary>Взрослым: выйти</summary><form><input type=password placeholder=Пароль autocomplete=off> <button>Выйти</button></form>{error}</details>\
        <script>const send = (m) => chrome.webview.postMessage(m)\n\
        for (const b of document.querySelectorAll('[data-id]')) b.onclick = () => send({{ cmd: 'play', id: b.dataset.id }})\n\
        document.querySelector('form').onsubmit = (e) => {{ e.preventDefault(); send({{ cmd: 'exit', password: document.querySelector('input').value }}) }}</script>"
    )
}

/// Можно ли перейти по адресу в детском окне.
fn permitted(url: &str, allowed: &HashSet<String>) -> bool {
    url == "about:blank" || url.starts_with("data:") || subs::watched(url).is_some_and(|id| allowed.contains(id))
}

unsafe fn setup(ctrl: &ICoreWebView2Controller, core: &ICoreWebView2, allowed: Rc<RefCell<HashSet<String>>>) -> windows::core::Result<()> {
    let settings = core.Settings()?;
    settings.SetAreDefaultContextMenusEnabled(false)?;
    settings.SetAreDevToolsEnabled(false)?;
    settings.SetIsZoomControlEnabled(false)?;
    settings.SetIsStatusBarEnabled(false)?;
    settings.SetAreHostObjectsAllowed(false)?;
    settings.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false)?;
    if let Ok(s) = settings.cast::<ICoreWebView2Settings4>() {
        s.SetIsPasswordAutosaveEnabled(false)?;
        s.SetIsGeneralAutofillEnabled(false)?;
    }
    if let Ok(c) = ctrl.cast::<ICoreWebView2Controller4>() {
        c.SetAllowExternalDrop(false)?;
    }
    let mut token = 0;
    let list = allowed.clone();
    core.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                if !permitted(&page::text(|p| args.Uri(p)), &list.borrow()) {
                    args.SetCancel(true)?;
                }
            }
            Ok(())
        })),
        &mut token,
    )?;
    // YouTube меняет адрес и без перехода: ушли на чужой ролик — возвращаем к списку.
    core.add_SourceChanged(
        &SourceChangedEventHandler::create(Box::new(move |core, _| {
            if let Some(core) = core {
                if !permitted(&page::text(|p| core.Source(p)), &allowed.borrow()) {
                    post(Msg::Kids(serde_json::json!({ "cmd": "back" })));
                }
            }
            Ok(())
        })),
        &mut token,
    )?;
    core.add_WebMessageReceived(
        &WebMessageReceivedEventHandler::create(Box::new(|_, args| {
            if let Some(args) = args {
                // Свой список лежит не на сайте: адрес у него `about:blank` или `data:`.
                let own = !page::text(|p| args.Source(p)).starts_with("http");
                if let Ok(v) = serde_json::from_str::<Value>(&page::text(|p| args.WebMessageAsJson(p))) {
                    // Со страницы сайта принимаем только «назад»: пароль и выбор ролика — лишь из своего списка.
                    if own || v["cmd"] == "back" {
                        post(Msg::Kids(v));
                    }
                }
            }
            Ok(())
        })),
        &mut token,
    )?;
    core.add_NewWindowRequested(
        &NewWindowRequestedEventHandler::create(Box::new(|_, args| match args {
            Some(args) => args.SetHandled(true),
            None => Ok(()),
        })),
        &mut token,
    )?;
    core.add_PermissionRequested(
        &PermissionRequestedEventHandler::create(Box::new(|_, args| match args {
            Some(args) => args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY),
            None => Ok(()),
        })),
        &mut token,
    )?;
    if let Ok(c) = core.cast::<ICoreWebView2_4>() {
        c.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, args| match args {
                Some(args) => args.SetCancel(true),
                None => Ok(()),
            })),
            &mut token,
        )?;
    }
    Ok(())
}

impl App {
    /// Включает режим из настроек: пароль задают здесь же, в первый раз или заново.
    pub(crate) fn kids_start(&mut self, password: &str) {
        if !password.is_empty() {
            if password.chars().count() < PASSWORD_MIN {
                return self.flash("Пароль детского режима — не короче четырёх знаков");
            }
            let saved = vault::seal_master(password).and_then(|v| self.storage.set_setting("kids_pass", &v).ok());
            if saved.is_none() {
                return self.flash("Не удалось сохранить пароль");
            }
        }
        if !matches!(self.storage.setting("kids_pass"), Ok(Some(_))) {
            return self.flash("Сначала задайте пароль: без него из режима не выйти");
        }
        if self.storage.set_setting("kids_on", "1").is_err() {
            return self.flash("Не удалось включить детский режим");
        }
        self.kids_open();
    }

    pub(crate) fn kids_wanted(&self) -> bool {
        self.storage.setting("kids_on").ok().flatten().is_some_and(|v| v == "1")
    }

    /// Убирает вкладки и панели и ставит на всё окно детский WebView.
    pub(crate) fn kids_open(&mut self) {
        let Some(env) = self.env.clone() else { return };
        if self.kids.is_some() {
            return;
        }
        self.leave_fullscreen();
        self.panel = None;
        self.destroy_side();
        self.close_views();
        // Реклама режется, даже если защиту в настройках выключили.
        self.kids_floor(Some(Level::Standard));
        let style = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN;
        let Ok(host) = (unsafe { CreateWindowExW(Default::default(), w!("STATIC"), None, style, 0, 0, 0, 0, Some(self.main), None, None, None) }) else { return };
        self.kids = Some(Kids { host, ctrl: None, shared: Rc::default(), allowed: Rc::default() });
        self.apply_frame();
        self.layout();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(|code, ctrl| {
            post(Msg::KidsReady(code.ok().and(ctrl)));
            Ok(())
        }));
        if unsafe { env.CreateCoreWebView2Controller(host, &handler) }.is_err() {
            post(Msg::KidsReady(None));
        }
    }

    pub(crate) fn kids_ready(&mut self, ctrl: Option<ICoreWebView2Controller>) {
        let Some(kids) = &self.kids else { return };
        let (allowed, shared, env, filtering) = (kids.allowed.clone(), kids.shared.clone(), self.env.clone(), self.filtering.clone());
        let ready = ctrl.zip(env).and_then(|(ctrl, env)| unsafe {
            let core = ctrl.CoreWebView2().ok()?;
            setup(&ctrl, &core, allowed).ok()?;
            // Реклама режется и здесь.
            page::attach_blocker(&core, &env, shared.clone(), filtering).ok()?;
            let done = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(())));
            core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(SCRIPT), &done).ok()?;
            Some(ctrl)
        });
        // Без своего окна не держим человека в пустоте.
        let Some(ctrl) = ready else {
            self.kids_close();
            return self.flash("Не удалось открыть детский режим");
        };
        if let Some(kids) = &mut self.kids {
            kids.ctrl = Some(ctrl);
        }
        self.layout();
        self.kids_list(false);
    }

    fn kids_floor(&mut self, level: Option<Level>) {
        {
            let mut filtering = self.filtering.borrow_mut();
            filtering.policy.floor = level;
            filtering.version += 1;
        }
        if crate::filtering::wanted(&self.settings, &self.filtering.borrow().policy) != self.loaded_lists {
            self.rebuild(false);
        }
    }

    fn kids_core(&self) -> Option<ICoreWebView2> {
        unsafe { self.kids.as_ref()?.ctrl.as_ref()?.CoreWebView2().ok() }
    }

    pub(crate) fn kids_list(&mut self, wrong: bool) {
        let channels = self.storage.channels().unwrap_or_default();
        if let Some(kids) = &self.kids {
            *kids.allowed.borrow_mut() = channels.iter().filter(|c| c.kids).flat_map(|c| c.videos.iter().map(|v| v.0.id.clone())).collect();
        }
        if let Some(core) = self.kids_core() {
            unsafe {
                let _ = core.NavigateToString(&HSTRING::from(list_page(&channels, wrong)));
            }
        }
    }

    pub(crate) fn kids_message(&mut self, v: &Value) {
        match v["cmd"].as_str().unwrap_or("") {
            "back" => self.kids_list(false),
            "play" => {
                let id = v["id"].as_str().unwrap_or("");
                let (Some(kids), Some(core)) = (&self.kids, self.kids_core()) else { return };
                if !kids.allowed.borrow().contains(id) {
                    return;
                }
                let _ = self.storage.seen(Some(id));
                let url = format!("https://www.youtube.com/watch?v={id}");
                kids.shared.url.borrow_mut().clone_from(&url);
                let (shared, page_core) = (kids.shared.clone(), core.clone());
                let go: Box<dyn FnOnce()> = Box::new(move || unsafe {
                    let _ = page_core.Navigate(&HSTRING::from(url.as_str()));
                });
                let target = format!("https://www.youtube.com/watch?v={id}");
                unsafe { page::inject(&core, &shared, &self.filtering, &target, Some(go)) };
            }
            "exit" => {
                let stored = self.storage.setting("kids_pass").ok().flatten().unwrap_or_default();
                if vault::check_master(&stored, v["password"].as_str().unwrap_or("")) {
                    self.kids_close();
                } else {
                    self.kids_list(true);
                }
            }
            _ => {}
        }
    }

    fn kids_close(&mut self) {
        let _ = self.storage.set_setting("kids_on", "0");
        let Some(kids) = self.kids.take() else { return };
        unsafe {
            if let Some(c) = kids.ctrl {
                let _ = c.Close();
            }
            let _ = DestroyWindow(kids.host);
        }
        self.kids_floor(None);
        self.apply_frame();
        self.ui_changed = true;
        self.layout();
        self.show_active();
    }

    /// Окно в детском режиме занято одним WebView целиком.
    pub(crate) fn layout_kids(&self, shown: bool) {
        let Some(kids) = &self.kids else { return };
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.main, &mut r);
            if shown {
                // Сверху остаётся полоска, за которую окно растягивают.
                let _ = SetWindowPos(kids.host, Some(HWND_TOP), 0, 0, r.right, r.bottom, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
            if let Some(c) = &kids.ctrl {
                if shown {
                    let _ = c.SetBounds(r);
                }
                let _ = c.SetIsVisible(shown);
            }
            if let Some(ui) = &self.ui {
                let _ = ui.SetIsVisible(false);
            }
        }
    }
}
