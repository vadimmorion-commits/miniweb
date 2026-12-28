//! Состояние браузера и всё, что в нём происходит.
use crate::page::{self, text, Exceptions, Shared};
use crate::post;
use base64::Engine as _;
use miniweb_core::address::{self, host_of};
use miniweb_core::blocker::Blocker;
use miniweb_core::lifecycle::{self, Action, Candidate, Limits, State};
use miniweb_core::settings::{Settings, TabsAt, Theme};
use miniweb_core::storage::Storage;
use miniweb_core::tabs::{TabId, Tabs};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{w, Interface, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

const UI_HTML: &str = include_str!("../../../ui/dist/index.html");
/// Место под верхней панелью, пока интерфейс не сообщил свои размеры (CSS-пиксели).
const DEFAULT_TOP: f64 = 72.0;
// SmartScreen не выключаем: это защита от опасных сайтов.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI";

#[derive(Debug)]
pub enum Command {
    New,
    CloseActive,
    Reopen,
    Step(isize),
    Nth(usize),
    FocusAddress,
    Reload,
    Print,
    Downloads,
    Settings,
}

pub enum PageEvent {
    Loading(bool),
    Url(String),
    Title(String),
    History(bool, bool),
    Zoom(u32),
    Icon(Vec<u8>),
    Download(bool),
    CloseRequested,
    Crashed,
}

pub enum Msg {
    EnvReady(Option<ICoreWebView2Environment>),
    UiReady(Option<ICoreWebView2Controller>),
    Created(TabId, u32, Option<ICoreWebView2Controller>),
    Page(TabId, u32, PageEvent),
    NewWindow {
        opener: TabId,
        url: String,
        background: bool,
        args: ICoreWebView2NewWindowRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
    },
    /// Ответ «есть ли несохранённый ввод» перед засыпанием.
    FormChecked(TabId, u32, bool),
    Command(Command),
    FromUi(Value),
    External(String),
    Layout,
    Moved,
    Focused,
    SystemTheme,
    Tick,
    EngineDied,
    Quit,
}

type Popup = (ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2Deferral);

struct View {
    gen: u32,
    /// Пусто, пока WebView2 создаёт страницу.
    ctrl: Option<(ICoreWebView2Controller, ICoreWebView2)>,
    popup: Option<Popup>,
    shared: Rc<Shared>,
    state: State,
    loading: bool,
    back: bool,
    forward: bool,
    zoom: u32,
    downloads: u32,
    dirty_form: bool,
}

pub struct App {
    main: HWND,
    data_dir: PathBuf,
    hidden: bool,
    storage: Storage,
    tabs: Tabs,
    views: HashMap<TabId, View>,
    /// Когда вкладку последний раз видели.
    seen: HashMap<TabId, Instant>,
    env: Option<ICoreWebView2Environment>,
    /// Окно панели: лежит под страницами и занимает всё окно.
    ui_host: HWND,
    ui: Option<ICoreWebView2Controller>,
    /// Сколько панель занимает слева, сверху, справа и снизу, в пикселях экрана.
    insets: Option<[i32; 4]>,
    settings: Settings,
    settings_open: bool,
    /// Панель сейчас на всё окно, а не полоской сверху.
    ui_whole: bool,
    ui_ready: bool,
    blocker: Option<Rc<Blocker>>,
    loading_blocker: Option<std::thread::JoinHandle<Blocker>>,
    exceptions: Exceptions,
    limits: Limits,
    notice: String,
    /// После сбоя активная вкладка ждёт щелчка, чтобы не падать по кругу.
    hold: bool,
    session_changed: bool,
    ui_changed: bool,
    shown_blocked: u32,
    ticks: u64,
    generation: u32,
}

fn memory_mb() -> u64 {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    match unsafe { GlobalMemoryStatusEx(&mut m) } {
        Ok(()) => m.ullTotalPhys / (1024 * 1024),
        Err(_) => u64::MAX,
    }
}

impl App {
    pub fn new(main: HWND, data_dir: PathBuf, url: Option<String>, hidden: bool, timers: Option<(u64, u64)>) -> std::result::Result<Self, String> {
        let db = |e| format!("Ошибка базы данных: {e}");
        let storage = Storage::open(&data_dir.join("miniweb.db")).map_err(db)?;
        let mut tabs = storage.load_session().map_err(db)?;
        let crashed = storage.setting("clean_exit").map_err(db)?.as_deref() == Some("0");
        storage.set_setting("clean_exit", "0").map_err(db)?;
        let exceptions = storage.exceptions().map_err(db)?;
        let settings = Settings::load(&storage).map_err(db)?;
        let mut hold = crashed && tabs.get(tabs.active()).is_some_and(|t| !t.url.is_empty());
        let mut session_changed = false;
        if let Some(url) = url.and_then(|u| address::resolve(&u, address::DEFAULT_SEARCH)) {
            open_external(&mut tabs, &url);
            hold = false;
            session_changed = true;
        }
        let mut limits = Limits::for_memory(memory_mb());
        if let Some((sleep, unload)) = timers {
            limits.sleep_after = Duration::from_secs(sleep);
            limits.unload_after = Duration::from_secs(unload);
        }
        // Списки разбираются, пока запускается WebView2.
        let loading_blocker = std::thread::spawn(|| {
            Blocker::new([include_str!("../../../data/easylist.txt"), include_str!("../../../data/easyprivacy.txt")])
        });
        Ok(Self {
            main,
            data_dir,
            hidden,
            storage,
            tabs,
            views: HashMap::new(),
            seen: HashMap::new(),
            env: None,
            ui_host: HWND::default(),
            ui: None,
            insets: None,
            settings,
            settings_open: false,
            ui_whole: false,
            ui_ready: false,
            blocker: None,
            loading_blocker: Some(loading_blocker),
            exceptions: Rc::new(std::cell::RefCell::new(exceptions)),
            limits,
            notice: if hold { "Был сбой. Нажмите на вкладку, чтобы загрузить".into() } else { String::new() },
            hold,
            session_changed,
            ui_changed: false,
            shown_blocked: 0,
            ticks: 0,
            generation: 0,
        })
    }

    pub fn start(&mut self) {
        self.restore_window();
        self.apply_title_bar();
        // Окно панели должно лежать под всеми страницами: см. keep_ui_below.
        unsafe {
            let style = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN;
            match CreateWindowExW(Default::default(), w!("STATIC"), None, style, 0, 0, 0, 0, Some(self.main), None, None, None) {
                Ok(host) => self.ui_host = host,
                Err(_) => return self.fail("Не удалось создать панель"),
            }
        }
        let options = CoreWebView2EnvironmentOptions::default();
        unsafe { options.set_additional_browser_arguments(BROWSER_ARGS.into()) };
        let profile = HSTRING::from(self.data_dir.join("webview").as_os_str());
        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(|code, env| {
            post(Msg::EnvReady(code.ok().and(env)));
            Ok(())
        }));
        let options = ICoreWebView2EnvironmentOptions::from(options);
        if unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &profile, &options, &handler) }.is_err() {
            post(Msg::EnvReady(None));
        }
    }

    fn fail(&mut self, message: &str) {
        if !self.hidden {
            unsafe {
                MessageBoxW(Some(self.main), &HSTRING::from(message), w!("miniweb"), MB_ICONERROR);
            }
        }
        post(Msg::Quit);
    }

    pub fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::EnvReady(Some(env)) => {
                self.env = Some(env.clone());
                self.blocker = self.loading_blocker.take().and_then(|t| t.join().ok()).map(Rc::new);
                let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(|code, ctrl| {
                    post(Msg::UiReady(code.ok().and(ctrl)));
                    Ok(())
                }));
                if unsafe { env.CreateCoreWebView2Controller(self.ui_host, &handler) }.is_err() {
                    self.fail("Не удалось создать панель");
                }
            }
            Msg::EnvReady(None) => self.fail("Не найден или не запустился WebView2 Runtime"),
            Msg::UiReady(Some(ctrl)) => {
                if unsafe { self.setup_ui(&ctrl) }.is_err() {
                    return self.fail("Не удалось создать панель");
                }
                self.ui = Some(ctrl);
                self.apply_theme();
                self.layout();
                if !self.hold {
                    self.show_active();
                } else {
                    self.focus_page();
                }
                if self.tabs.get(self.tabs.active()).is_some_and(|t| t.url.is_empty()) {
                    self.focus_address();
                }
            }
            Msg::UiReady(None) => self.fail("Не удалось создать панель"),
            Msg::Created(id, gen, ctrl) => self.created(id, gen, ctrl),
            Msg::Page(id, gen, event) => {
                if self.views.get(&id).is_some_and(|v| v.gen == gen) {
                    self.page_event(id, event);
                }
            }
            Msg::NewWindow { opener, url, background, args, deferral } => self.new_window(opener, url, background, (args, deferral)),
            Msg::FormChecked(id, gen, dirty) => self.sleep(id, gen, dirty),
            Msg::Command(c) => self.command(c),
            Msg::FromUi(v) => self.from_ui(&v),
            Msg::External(url) => {
                if let Some(url) = address::resolve(&url, address::DEFAULT_SEARCH) {
                    self.leave_active();
                    open_external(&mut self.tabs, &url);
                    self.switched();
                }
                unsafe {
                    if IsIconic(self.main).as_bool() {
                        let _ = ShowWindow(self.main, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(self.main);
                }
            }
            Msg::Layout => self.layout(),
            Msg::Moved => {
                for c in self.controllers() {
                    unsafe {
                        let _ = c.NotifyParentWindowPositionChanged();
                    }
                }
            }
            Msg::Focused => self.focus_page(),
            Msg::SystemTheme => self.apply_title_bar(),
            Msg::Tick => self.tick(),
            Msg::EngineDied => self.fail("WebView2 остановился. Вкладки сохранены, запустите браузер снова."),
            Msg::Quit => {
                self.save_on_exit();
                for c in self.controllers() {
                    unsafe {
                        let _ = c.Close();
                    }
                }
                self.views.clear();
                unsafe {
                    let _ = DestroyWindow(self.main);
                }
            }
        }
        if self.needs_whole_window() != self.ui_whole {
            self.layout();
        }
        self.flush_ui();
    }

    /// Панель растягивается на всё окно только ради боковых вкладок и настроек: её площадь стоит
    /// видеопамяти, и WebView2 не возвращает её после сжатия. Пустую вкладку закрашивает само окно.
    fn needs_whole_window(&self) -> bool {
        self.settings.tabs != TabsAt::Top || self.settings_open
    }

    fn controllers(&self) -> Vec<ICoreWebView2Controller> {
        self.views.values().filter_map(|v| v.ctrl.as_ref().map(|c| c.0.clone())).chain(self.ui.clone()).collect()
    }

    unsafe fn setup_ui(&self, ctrl: &ICoreWebView2Controller) -> windows::core::Result<()> {
        let core = ctrl.CoreWebView2()?;
        let settings = core.Settings()?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetIsZoomControlEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false)?;
        page::hotkeys(ctrl, true)?;
        let mut token = 0;
        core.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    if let Ok(v) = serde_json::from_str(&text(|p| args.WebMessageAsJson(p))) {
                        post(Msg::FromUi(v));
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        // Панель никуда не уходит: только вшитая страница.
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    let url = text(|p| args.Uri(p));
                    if !url.starts_with("data:") && url != "about:blank" {
                        args.SetCancel(true)?;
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
        core.NavigateToString(&HSTRING::from(UI_HTML))
    }

    /// Всё окно и место для страницы. Страница занимает то, что интерфейс оставил свободным.
    fn areas(&self) -> (RECT, RECT) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.main, &mut r);
        }
        let dpi = unsafe { GetDpiForWindow(self.main) }.max(96) as f64;
        let [left, top, right, bottom] = self.insets.unwrap_or([0, (DEFAULT_TOP * dpi / 96.0).round() as i32, 0, 0]);
        let page = RECT {
            left: left.min(r.right),
            top: top.min(r.bottom),
            right: (r.right - right).max(left.min(r.right)),
            bottom: (r.bottom - bottom).max(top.min(r.bottom)),
        };
        (r, page)
    }

    fn layout(&mut self) {
        // В свёрнутом виде ничего не рисуем: WebView2 тогда тратит меньше.
        let shown = !unsafe { IsIconic(self.main) }.as_bool();
        let (all, rest) = self.areas();
        self.ui_whole = self.needs_whole_window();
        let ui = if self.ui_whole { all } else { RECT { bottom: rest.top, ..all } };
        if shown {
            unsafe {
                let _ = SetWindowPos(self.ui_host, None, 0, 0, ui.right, ui.bottom, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        let page = self.views.get(&self.tabs.active()).and_then(|v| v.ctrl.as_ref()).map(|c| &c.0);
        for (ctrl, area) in [(self.ui.as_ref(), ui), (page, rest)] {
            let Some(ctrl) = ctrl else { continue };
            unsafe {
                if shown {
                    let _ = ctrl.SetBounds(area);
                }
                let _ = ctrl.SetIsVisible(shown);
            }
        }
    }

    /// WebView2 кладёт окно новой страницы под уже созданные, поэтому панель опускаем обратно.
    fn keep_ui_below(&self) {
        unsafe {
            let _ = SetWindowPos(self.ui_host, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    fn dark(&self) -> bool {
        match self.settings.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => system_is_dark(),
        }
    }

    /// Заголовок окна и фон под пустой вкладкой в цвет темы.
    fn apply_title_bar(&self) {
        crate::set_dark(self.dark());
        let dark = BOOL::from(self.dark());
        unsafe {
            let _ = InvalidateRect(Some(self.main), None, true);
            let _ = DwmSetWindowAttribute(self.main, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, std::mem::size_of::<BOOL>() as u32);
        }
    }

    /// Тема общая для профиля: её видят и панель, и сайты (prefers-color-scheme).
    fn apply_theme(&self) {
        self.apply_title_bar();
        let scheme = match self.settings.theme {
            Theme::System => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
            Theme::Light => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
            Theme::Dark => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
        };
        let profile = self.ui.as_ref().and_then(|u| unsafe { u.CoreWebView2().ok()?.cast::<ICoreWebView2_13>().ok()?.Profile().ok() });
        if let Some(profile) = profile {
            unsafe {
                let _ = profile.SetPreferredColorScheme(scheme);
            }
        }
    }

    fn set_setting(&mut self, key: &str, value: &str) {
        match self.settings.set(&self.storage, key, value) {
            Ok(true) => self.apply_theme(),
            Ok(false) => {}
            Err(_) => self.notice = "Не удалось сохранить настройку".into(),
        }
        self.ui_changed = true;
    }

    fn toggle_settings(&mut self) {
        self.settings_open = !self.settings_open;
        self.ui_changed = true;
        if self.settings_open {
            if let Some(ui) = &self.ui {
                unsafe {
                    let _ = ui.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
        } else {
            self.focus_page();
        }
    }

    /// Показывает активную вкладку, создавая или будя страницу, и прячет остальные.
    fn show_active(&mut self) {
        let id = self.tabs.active();
        let (_, rest) = self.areas();
        for (&other, v) in &self.views {
            if let Some((c, _)) = v.ctrl.as_ref().filter(|_| other != id) {
                unsafe {
                    let _ = c.SetIsVisible(false);
                }
            }
        }
        self.seen.insert(id, Instant::now());
        match self.views.get_mut(&id) {
            Some(v) => {
                if let Some((c, core)) = &v.ctrl {
                    unsafe {
                        if v.state == State::Sleeping {
                            if let Ok(c) = core.cast::<ICoreWebView2_3>() {
                                let _ = c.Resume();
                            }
                            set_memory_low(core, false);
                        }
                        let _ = c.SetBounds(rest);
                        let _ = c.SetIsVisible(true);
                    }
                    v.state = State::Live;
                }
            }
            None => {
                if self.tabs.get(id).is_some_and(|t| !t.url.is_empty()) {
                    self.create(id, None);
                }
            }
        }
    }

    fn create(&mut self, id: TabId, popup: Option<Popup>) {
        let Some(env) = self.env.clone() else { return };
        self.generation += 1;
        let gen = self.generation;
        self.views.insert(
            id,
            View {
                gen,
                ctrl: None,
                popup,
                shared: Rc::new(Shared::default()),
                state: State::Live,
                loading: true,
                back: false,
                forward: false,
                zoom: 100,
                downloads: 0,
                dirty_form: false,
            },
        );
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |code, ctrl| {
            post(Msg::Created(id, gen, code.ok().and(ctrl)));
            Ok(())
        }));
        if unsafe { env.CreateCoreWebView2Controller(self.main, &handler) }.is_err() {
            post(Msg::Created(id, gen, None));
        }
        self.ui_changed = true;
    }

    fn created(&mut self, id: TabId, gen: u32, ctrl: Option<ICoreWebView2Controller>) {
        let current = self.views.get(&id).is_some_and(|v| v.gen == gen);
        let (Some(env), Some(blocker)) = (self.env.clone(), self.blocker.clone()) else { return };
        if !current {
            // Вкладку закрыли, пока страница создавалась.
            if let Some(c) = ctrl {
                unsafe {
                    let _ = c.Close();
                }
            }
            return;
        }
        let exceptions = self.exceptions.clone();
        let active = self.tabs.active() == id;
        let (_, rest) = self.areas();
        let url = self.tabs.get(id).map(|t| t.url.clone()).unwrap_or_default();
        let Some(view) = self.views.get_mut(&id) else { return };
        let popup = view.popup.take();
        let shared = view.shared.clone();
        let result = ctrl.ok_or_else(windows::core::Error::empty).and_then(|ctrl| unsafe {
            let core = ctrl.CoreWebView2()?;
            page::wire(&ctrl, &core, &env, id, gen, blocker, shared, exceptions)?;
            ctrl.SetBounds(rest)?;
            ctrl.SetIsVisible(active)?;
            Ok((ctrl, core))
        });
        match result {
            Ok((ctrl, core)) => {
                unsafe {
                    match &popup {
                        // Окно, открытое сайтом: отдаём ему эту страницу, связь с открывшим остаётся.
                        Some((args, _)) => {
                            let _ = args.SetNewWindow(&core);
                        }
                        None => {
                            if core.Navigate(&HSTRING::from(url)).is_err() {
                                view.loading = false;
                            }
                        }
                    }
                }
                view.ctrl = Some((ctrl, core));
                self.keep_ui_below();
                if active {
                    self.focus_page();
                }
            }
            Err(_) => {
                self.views.remove(&id);
                self.notice = "Не удалось открыть страницу".into();
            }
        }
        if let Some((_, deferral)) = popup {
            unsafe {
                let _ = deferral.Complete();
            }
        }
        self.ui_changed = true;
    }

    fn destroy(&mut self, id: TabId) {
        if let Some(v) = self.views.remove(&id) {
            unsafe {
                if let Some((c, _)) = v.ctrl {
                    let _ = c.Close();
                }
                if let Some((_, deferral)) = v.popup {
                    let _ = deferral.Complete();
                }
            }
        }
    }

    fn page_event(&mut self, id: TabId, event: PageEvent) {
        let Some(view) = self.views.get_mut(&id) else { return };
        self.ui_changed = true;
        match event {
            PageEvent::Loading(on) => {
                view.loading = on;
                if on {
                    view.dirty_form = false;
                }
            }
            PageEvent::Url(url) => {
                if let Some(t) = self.tabs.get_mut(id).filter(|_| url != "about:blank") {
                    if host_of(&t.url) != host_of(&url) {
                        t.icon.clear();
                    }
                    t.url = url;
                    self.session_changed = true;
                }
            }
            PageEvent::Title(title) => {
                if let Some(t) = self.tabs.get_mut(id) {
                    t.title = title;
                    self.session_changed = true;
                }
            }
            PageEvent::Icon(png) => {
                if let Some(t) = self.tabs.get_mut(id) {
                    t.icon = if png.is_empty() {
                        String::new()
                    } else {
                        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
                    };
                    self.session_changed = true;
                }
            }
            PageEvent::History(back, forward) => (view.back, view.forward) = (back, forward),
            PageEvent::Zoom(zoom) => view.zoom = zoom,
            PageEvent::Download(true) => view.downloads += 1,
            PageEvent::Download(false) => view.downloads = view.downloads.saturating_sub(1),
            PageEvent::CloseRequested => self.close(id),
            PageEvent::Crashed => {
                self.destroy(id);
                self.notice = "Страница упала. Нажмите ⟳".into();
            }
        }
    }

    fn new_window(&mut self, opener: TabId, url: String, background: bool, popup: Popup) {
        if self.tabs.get(opener).is_none() || self.env.is_none() {
            unsafe {
                let _ = popup.1.Complete();
            }
            return;
        }
        if !background {
            self.leave_active();
        }
        let id = self.tabs.open(&url, Some(opener), !background);
        self.seen.insert(id, Instant::now());
        self.create(id, Some(popup));
        self.session_changed = true;
        if !background {
            self.show_active();
        }
    }

    fn leave_active(&mut self) {
        self.seen.insert(self.tabs.active(), Instant::now());
    }

    /// Активная вкладка сменилась.
    fn switched(&mut self) {
        self.hold = false;
        self.notice.clear();
        self.session_changed = true;
        self.ui_changed = true;
        self.show_active();
        if self.tabs.get(self.tabs.active()).is_some_and(|t| t.url.is_empty()) {
            self.focus_address();
        } else {
            self.focus_page();
        }
    }

    fn activate(&mut self, id: TabId) {
        self.leave_active();
        if self.tabs.activate(id) {
            self.switched();
        }
    }

    fn close(&mut self, id: TabId) {
        let was_active = self.tabs.active() == id;
        if self.tabs.close(id) {
            self.destroy(id);
            self.seen.remove(&id);
            if was_active {
                self.switched();
            }
            self.session_changed = true;
            self.ui_changed = true;
        }
    }

    fn navigate(&mut self, input: &str) {
        let Some(url) = address::resolve(input, address::DEFAULT_SEARCH) else { return };
        let id = self.tabs.active();
        if let Some(t) = self.tabs.get_mut(id) {
            t.url.clone_from(&url);
        }
        self.hold = false;
        self.notice.clear();
        self.session_changed = true;
        self.ui_changed = true;
        match self.views.get(&id).map(|v| v.ctrl.as_ref().map(|c| c.1.clone())) {
            Some(Some(core)) => unsafe {
                let _ = core.Navigate(&HSTRING::from(url));
            },
            // Страница ещё создаётся и возьмёт новый адрес из вкладки.
            Some(None) => {}
            None => self.create(id, None),
        }
        self.focus_page();
    }

    fn active_core(&self) -> Option<ICoreWebView2> {
        self.views.get(&self.tabs.active())?.ctrl.as_ref().map(|c| c.1.clone())
    }

    fn command(&mut self, c: Command) {
        match c {
            Command::New => {
                self.leave_active();
                self.tabs.open("", None, true);
                self.switched();
            }
            Command::CloseActive => self.close(self.tabs.active()),
            Command::Reopen => {
                self.leave_active();
                if self.tabs.reopen().is_some() {
                    self.switched();
                }
            }
            Command::Step(n) => self.activate(self.tabs.neighbour(n)),
            Command::Nth(n) => {
                let list = self.tabs.list();
                // Ctrl+9 всегда последняя.
                if let Some(t) = if n == 8 { list.last() } else { list.get(n) } {
                    let id = t.id;
                    self.activate(id);
                }
            }
            Command::FocusAddress => self.focus_address(),
            Command::Reload => match self.active_core() {
                Some(core) => unsafe {
                    let _ = core.Reload();
                },
                None => self.switched(),
            },
            Command::Print => {
                if let Some(c) = self.active_core().and_then(|c| c.cast::<ICoreWebView2_16>().ok()) {
                    unsafe {
                        let _ = c.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER);
                    }
                }
            }
            Command::Settings => self.toggle_settings(),
            Command::Downloads => {
                if let Some(c) = self.active_core().and_then(|c| c.cast::<ICoreWebView2_9>().ok()) {
                    unsafe {
                        let _ = c.OpenDefaultDownloadDialog();
                    }
                }
            }
        }
    }

    fn from_ui(&mut self, v: &Value) {
        let id = v["id"].as_u64().unwrap_or(0) as TabId;
        match v["cmd"].as_str().unwrap_or("") {
            "ready" => {
                self.ui_ready = true;
                self.ui_changed = true;
                if self.tabs.get(self.tabs.active()).is_some_and(|t| t.url.is_empty()) {
                    self.focus_address();
                }
            }
            "activate" => self.activate(id),
            "close" => self.close(id),
            "new" => self.command(Command::New),
            "navigate" => self.navigate(v["text"].as_str().unwrap_or("")),
            "reload" => self.command(Command::Reload),
            "print" => self.command(Command::Print),
            "downloads" => self.command(Command::Downloads),
            "focusPage" => self.focus_page(),
            "settings" => self.toggle_settings(),
            "set" => self.set_setting(v["key"].as_str().unwrap_or(""), v["value"].as_str().unwrap_or("")),
            "insets" => {
                // Размеры приходят в CSS-пикселях вместе с их масштабом.
                let scale = v["scale"].as_f64().filter(|s| (0.5..=8.0).contains(s)).unwrap_or(1.0);
                let side = |i: usize| (v["sides"][i].as_f64().unwrap_or(0.0).max(0.0) * scale).round() as i32;
                self.insets = Some([side(0), side(1), side(2), side(3)]);
                self.layout();
            }
            "toggleBlocker" => self.toggle_blocker(),
            cmd => {
                let Some(core) = self.active_core() else { return };
                unsafe {
                    let _ = match cmd {
                        "back" => core.GoBack(),
                        "forward" => core.GoForward(),
                        "stop" => core.Stop(),
                        "zoomReset" => match self.views.get(&self.tabs.active()).and_then(|v| v.ctrl.as_ref()) {
                            Some((c, _)) => c.SetZoomFactor(1.0),
                            None => Ok(()),
                        },
                        _ => Ok(()),
                    };
                }
            }
        }
    }

    fn toggle_blocker(&mut self) {
        let Some(host) = self.tabs.get(self.tabs.active()).and_then(|t| host_of(&t.url)) else { return };
        let off = !self.exceptions.borrow().contains(&host);
        if self.storage.set_exception(&host, off).is_err() {
            self.notice = "Не удалось сохранить настройку".into();
        }
        if off {
            self.exceptions.borrow_mut().insert(host);
        } else {
            self.exceptions.borrow_mut().remove(&host);
        }
        self.ui_changed = true;
        self.command(Command::Reload);
    }

    fn focus_page(&mut self) {
        // Без страницы фокус берёт панель, иначе горячие клавиши не работают.
        let page = self.views.get(&self.tabs.active()).and_then(|v| v.ctrl.as_ref()).map(|c| &c.0);
        if let Some(c) = page.or(self.ui.as_ref()) {
            unsafe {
                let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
    }

    fn focus_address(&mut self) {
        let Some(ui) = self.ui.clone().filter(|_| self.ui_ready) else { return };
        // Сначала состояние, чтобы в поле уже был адрес этой вкладки.
        self.ui_changed = true;
        self.flush_ui();
        unsafe {
            let _ = ui.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            if let Ok(core) = ui.CoreWebView2() {
                let _ = core.PostWebMessageAsJson(w!(r#"{"focusAddress":true}"#));
            }
        }
    }

    fn flush_ui(&mut self) {
        if !self.ui_changed || !self.ui_ready {
            return;
        }
        self.ui_changed = false;
        let active = self.tabs.active();
        let tabs: Vec<Value> = self
            .tabs
            .list()
            .iter()
            .map(|t| {
                let v = self.views.get(&t.id);
                let state = match v.map(|v| v.state) {
                    Some(State::Live) => "live",
                    Some(State::Sleeping) => "sleeping",
                    _ => "unloaded",
                };
                json!({ "id": t.id, "title": t.title, "url": t.url, "icon": t.icon, "state": state, "loading": v.is_some_and(|v| v.loading) })
            })
            .collect();
        let view = self.views.get(&active);
        let tab = self.tabs.get(active);
        self.shown_blocked = view.map_or(0, |v| v.shared.blocked.get());
        let protected = tab.and_then(|t| host_of(&t.url)).map(|h| !self.exceptions.borrow().contains(&h));
        let state = json!({
            "tabs": tabs,
            "active": active,
            "back": view.is_some_and(|v| v.back),
            "forward": view.is_some_and(|v| v.forward),
            "zoom": view.map_or(100, |v| v.zoom),
            "blocked": self.shown_blocked,
            "protected": protected,
            "notice": self.notice,
            "tabsAt": self.settings.tabs.name(),
            "theme": self.settings.theme.name(),
            "settingsOpen": self.settings_open,
        });
        let title = tab.map(|t| t.title.as_str()).filter(|t| !t.is_empty());
        unsafe {
            if let Some(core) = self.ui.as_ref().and_then(|u| u.CoreWebView2().ok()) {
                let _ = core.PostWebMessageAsJson(&HSTRING::from(state.to_string()));
            }
            let _ = SetWindowTextW(self.main, &HSTRING::from(title.map_or("miniweb".into(), |t| format!("{t} — miniweb"))));
        }
    }

    fn tick(&mut self) {
        self.ticks += 1;
        if self.views.get(&self.tabs.active()).is_some_and(|v| v.shared.blocked.get() != self.shown_blocked) {
            self.ui_changed = true;
        }
        if self.session_changed {
            // Не чаще раза в секунду; при ошибке повторим на следующем такте.
            match self.storage.save_session(&self.tabs) {
                Ok(()) => self.session_changed = false,
                Err(e) => {
                    self.notice = format!("Сессия не сохраняется: {e}");
                    self.ui_changed = true;
                }
            }
        }
        if self.ticks % 10 == 0 {
            self.manage_memory();
        }
    }

    fn manage_memory(&mut self) {
        let active = self.tabs.active();
        self.seen.insert(active, Instant::now());
        let tabs: Vec<Candidate> = self
            .views
            .iter()
            .map(|(&id, v)| {
                let mut audio = BOOL::default();
                if let Some(c) = v.ctrl.as_ref().and_then(|c| c.1.cast::<ICoreWebView2_8>().ok()) {
                    unsafe {
                        let _ = c.IsDocumentPlayingAudio(&mut audio);
                    }
                }
                Candidate {
                    id,
                    state: v.state,
                    idle: self.seen.get(&id).map(|t| t.elapsed()).unwrap_or_default(),
                    busy: id == active || v.ctrl.is_none() || v.loading || v.downloads > 0 || audio.as_bool(),
                }
            })
            .collect();
        for action in lifecycle::plan(&tabs, self.limits) {
            let (id, unload) = match action {
                Action::Sleep(id) => (id, false),
                Action::Unload(id) => (id, true),
            };
            let Some(v) = self.views.get(&id) else { continue };
            match (v.state, unload) {
                (State::Sleeping, true) if !v.dirty_form => {
                    self.destroy(id);
                    self.ui_changed = true;
                }
                // Выгрузить можно только уснувшую: перед сном проверяется форма.
                (State::Live, _) => self.check_form(id),
                _ => {}
            }
        }
    }

    /// Есть ли в полях набранное и не отправленное. Рамки внутри страницы не проверяются.
    fn check_form(&self, id: TabId) {
        let Some(v) = self.views.get(&id) else { return };
        let Some((_, core)) = &v.ctrl else { return };
        let gen = v.gen;
        let js = w!("[...document.querySelectorAll('input,textarea')].some(e => !['hidden','submit','button','checkbox','radio','image','reset'].includes(e.type) && e.value !== e.defaultValue)");
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_, result| {
            post(Msg::FormChecked(id, gen, result == "true"));
            Ok(())
        }));
        unsafe {
            let _ = core.ExecuteScript(js, &handler);
        }
    }

    fn sleep(&mut self, id: TabId, gen: u32, dirty: bool) {
        if self.tabs.active() == id {
            return;
        }
        let Some(v) = self.views.get_mut(&id).filter(|v| v.gen == gen && v.state == State::Live) else { return };
        v.dirty_form = dirty;
        let Some((ctrl, core)) = &v.ctrl else { return };
        unsafe {
            let _ = ctrl.SetIsVisible(false);
            set_memory_low(core, true);
            if let Ok(c) = core.cast::<ICoreWebView2_3>() {
                let _ = c.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(()))));
            }
        }
        v.state = State::Sleeping;
        self.ui_changed = true;
    }

    pub fn save_on_exit(&mut self) {
        let saved = self.storage.save_session(&self.tabs);
        // Отметку о чистом выходе ставим, только если сессия записана.
        if saved.is_ok() {
            let _ = self.storage.set_setting("clean_exit", "1");
        }
        self.save_window();
    }

    fn save_window(&self) {
        let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if self.hidden || unsafe { GetWindowPlacement(self.main, &mut p) }.is_err() {
            return;
        }
        let r = p.rcNormalPosition;
        let max = u8::from(p.showCmd == SW_SHOWMAXIMIZED.0 as u32);
        let _ = self.storage.set_setting("window", &format!("{},{},{},{},{max}", r.left, r.top, r.right, r.bottom));
    }

    fn restore_window(&self) {
        if self.hidden {
            unsafe {
                let _ = SetWindowPos(self.main, None, 0, 0, 1280, 800, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE);
            }
            return;
        }
        let saved = self.storage.setting("window").ok().flatten();
        let parts: Vec<i32> = saved.iter().flat_map(|s| s.split(',')).filter_map(|n| n.parse().ok()).collect();
        unsafe {
            if let [left, top, right, bottom, max] = parts[..] {
                let p = WINDOWPLACEMENT {
                    length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                    showCmd: if max == 1 { SW_SHOWMAXIMIZED.0 as u32 } else { SW_SHOWNORMAL.0 as u32 },
                    rcNormalPosition: RECT { left, top, right, bottom },
                    ..Default::default()
                };
                let _ = SetWindowPlacement(self.main, &p);
            } else {
                let _ = ShowWindow(self.main, SW_SHOWDEFAULT);
            }
        }
    }
}

fn system_is_dark() -> bool {
    let mut light = 1u32;
    let mut size = 4u32;
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    unsafe {
        let _ = RegGetValueW(HKEY_CURRENT_USER, key, w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut light as *mut _ as _), Some(&mut size));
    }
    light == 0
}

/// Адрес извне занимает пустую активную вкладку или открывается в новой.
fn open_external(tabs: &mut Tabs, url: &str) {
    match tabs.get_mut(tabs.active()) {
        Some(t) if t.url.is_empty() => t.url = url.to_string(),
        _ => {
            tabs.open(url, None, true);
        }
    }
}

unsafe fn set_memory_low(core: &ICoreWebView2, low: bool) {
    if let Ok(c) = core.cast::<ICoreWebView2_19>() {
        let level = if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
        let _ = c.SetMemoryUsageTargetLevel(level);
    }
}
