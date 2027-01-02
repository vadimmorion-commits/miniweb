//! Состояние браузера и всё, что в нём происходит.
use crate::filtering::{self, Filtering};
use crate::journal;
use crate::permissions::{Permissions, Saved, Waiting};
use crate::page::{self, text, Shared, SharedFiltering};
use crate::panel::{PanelKind, Side};
use crate::post;
use crate::icons;
use crate::secrets::Secrets;
use crate::view::Look;
use base64::Engine as _;
use miniweb_core::address::{self, host_of};
pub use miniweb_core::keys::Command;
use miniweb_core::blocker::Level;
use miniweb_core::blocker::{Blocker, Cosmetic, Rules};
use miniweb_core::look;
use miniweb_core::lifecycle::{self, Action, Candidate, Limits, State};
use miniweb_core::policy::Policy;
use miniweb_core::settings::{BarAt, Effects, Touch, Wide, Frame, Module, Settings, Switch, TabsAt, Theme, MODULES, VideoResume};
use miniweb_core::storage::Storage;
use miniweb_core::tabs::{GroupId, TabId, Tabs, GROUP_LIMIT};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{w, Interface, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, PtInRect, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::*;

const UI_HTML: &str = include_str!("../../../ui/dist/index.html");
/// Место под верхней панелью, пока интерфейс не сообщил свои размеры (CSS-пиксели).
const DEFAULT_TOP: f64 = 72.0;
// SmartScreen не выключаем: это защита от опасных сайтов.
/// Сколько должен постоять адрес, сменившийся без загрузки страницы.
const SETTLE: Duration = Duration::from_secs(3);

const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI";

/// Кто прислал сообщение интерфейса.
#[derive(Clone, Copy, PartialEq)]
pub enum From {
    Strip,
    Side,
}

/// Что страница сказала о видео.
pub enum Pip {
    Video,
    On,
    Off,
}

pub enum PageEvent {
    Loading(bool),
    Content,
    Parsed,
    /// Новый адрес и новый ли это документ.
    Url(String, bool),
    /// Переход не удался; вот что на самом деле открыто.
    Stayed(String),
    /// Переход оказался файлом; вот что осталось на экране.
    File(String),
    Title(String),
    History(bool, bool),
    Zoom(u32),
    FullScreen(bool),
    /// Заиграл звук или стих.
    Audio(bool),
    Pip(Pip),
    Icon(Vec<u8>),
    Download(bool),
    CloseRequested,
    Crashed,
}

pub enum Msg {
    KidsReady(Option<ICoreWebView2Controller>),
    Kids(Value),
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
    FromUi(From, Value),
    SideReady(u32, Option<ICoreWebView2Controller>),
    /// Классы и идентификаторы страницы для общих косметических правил.
    Classes(TabId, u32, String),
    External(String),
    Layout,
    Moved,
    Focused,
    /// Щёлкнули по странице этой вкладки.
    PageFocused(TabId),
    ClosePanel,
    Verified(usize, isize),
    /// Данные сайтов стёрты (или не вышло).
    DataCleared(bool),
    FolderPicked,
    /// Экран Windows заблокирован.
    ScreenLocked,
    /// Получилось ли усыпить страницу.
    Suspended(TabId, u32, bool),
    ClearClipboard,
    /// Что ответил скрипт заполнения формы.
    Filled(String),
    /// Страница сообщает о форме входа: вкладка, поколение, адрес отправителя, сообщение.
    PageForm(TabId, u32, String, String),
    /// Сообщение о видео: адрес страницы и что она сказала.
    PageVideo(TabId, String, String),
    DownloadStarted(ICoreWebView2DownloadOperation),
    /// Загрузка с этим номером изменила состояние.
    DownloadState(i64),
    EdgeHover,
    DropSide,
    HoverCheck,
    SystemTheme,
    Tick,
    EngineDied,
    Quit,
    /// Страница просит камеру, место и тому подобное.
    Permission(TabId, u32, String, COREWEBVIEW2_PERMISSION_KIND, Waiting),
    /// «Открыть в новой вкладке» из меню страницы.
    OpenLink(TabId, String),
    /// Из меню выделенного текста: вкладка сразу на виду.
    OpenFront(TabId, String),
    Permissions(Saved),
    PermissionsChanged,
    MasterChecked,
    /// Событие с окном движка: появилось, пропало, его подвинули.
    DevtoolsWindow(u32, isize),
    /// Что ответила страница на «вынести видео»: вкладка, поколение, ответ.
    PipDone(TabId, u32, Option<String>),
}

type Popup = (ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2Deferral);

pub(crate) struct View {
    gen: u32,
    /// Пусто, пока WebView2 создаёт страницу.
    pub(crate) ctrl: Option<(ICoreWebView2Controller, ICoreWebView2)>,
    popup: Option<Popup>,
    /// На экране пустой документ, а не адрес вкладки: в нём может рисовать открывшая страница.
    blank: bool,
    pub(crate) shared: Rc<Shared>,
    state: State,
    loading: bool,
    back: bool,
    forward: bool,
    zoom: u32,
    downloads: u32,
    /// Страница сейчас звучит (в том числе выключенная человеком).
    pub(crate) audio: bool,
    /// Есть ли на странице видео и вынесено ли оно в маленькое окно.
    pub(crate) video: bool,
    pub(crate) pip: bool,
    dirty_form: bool,
    /// Видео или блок на странице просит весь экран.
    fullscreen: bool,
    /// Косметика этой страницы, если нужно искать общие правила по её классам.
    generic: Option<Cosmetic>,
    /// Адрес, сменившийся внутри страницы и ещё не записанный в историю.
    pending_visit: Option<(Instant, String)>,
    /// Куда вернуться в видео (ключ и секунды) и с какого часа страница молчит ради этого.
    pub(crate) resume: Option<(String, u32)>,
    pub(crate) quiet: Option<Instant>,
}

pub struct App {
    pub(crate) main: HWND,
    pub(crate) data_dir: PathBuf,
    pub(crate) hidden: bool,
    pub(crate) storage: Storage,
    pub(crate) tabs: Tabs,
    pub(crate) views: HashMap<TabId, View>,
    /// Вкладки, которым человек выключил звук. Держится и после выгрузки, до закрытия вкладки.
    pub(crate) muted: HashSet<TabId>,
    /// Когда вкладку последний раз видели.
    seen: HashMap<TabId, Instant>,
    /// Вкладки, чьей страницы сейчас нет: выгружены или ещё не открывались после запуска.
    pub(crate) gone: HashSet<TabId>,
    pub(crate) env: Option<ICoreWebView2Environment>,
    /// Окно панели: лежит под страницами и занимает всё окно.
    pub(crate) ui_host: HWND,
    pub(crate) ui: Option<ICoreWebView2Controller>,
    /// Сколько панель занимает слева, сверху, справа и снизу, в пикселях экрана.
    pub(crate) insets: Option<[i32; 4]>,
    pub(crate) settings: Settings,
    pub(crate) look: Look,
    pub(crate) sync: crate::sync::Sync,
    pub(crate) permissions: Permissions,
    /// Что вышло из копии или восстановления.
    pub(crate) backup_status: String,
    pub(crate) update: crate::update::Update,
    /// Что вышло из нажатия «Установить».
    pub(crate) install_status: String,
    /// Открыто окно выбора папки.
    pub(crate) picking: Option<crate::picker::Picking>,
    /// Метки значков, уже отданных верхней и боковой панелям.
    pub(crate) strip_icons: HashSet<String>,
    pub(crate) side_icons: HashSet<String>,
    /// Безопасный запуск.
    pub(crate) safe: bool,
    /// Боковая панель: настройки или блокировщик. Живёт, только пока открыта.
    pub(crate) panel: Option<PanelKind>,
    pub(crate) side: Option<Side>,
    /// Панель сейчас на всё окно, а не полоской сверху.
    ui_whole: bool,
    /// Развёрнуто ли окно: от этого зависит кнопка в панели.
    maximized: bool,
    /// Стиль и положение окна до перехода на весь экран.
    fullscreen: Option<(isize, WINDOWPLACEMENT)>,
    /// Весь экран по F11: держится, пока не нажмут ещё раз.
    full_key: bool,
    /// Список вкладок сейчас открывает мышь у края: клавиатура остаётся странице.
    pub(crate) by_mouse: bool,
    /// Список вкладок открыт мышью у края и закроется, когда она уйдёт.
    pub(crate) panel_hover: bool,
    /// Когда список «⋯» закрыли нажатием на саму «⋯».
    pub(crate) more_closed: Option<std::time::Instant>,
    away: u8,
    pub(crate) ui_ready: bool,
    pub(crate) secrets: Secrets,
    /// Идущие загрузки: по номеру записи.
    pub(crate) running: HashMap<i64, ICoreWebView2DownloadOperation>,
    /// В чём ищет Ctrl+K; есть, только пока поиск открыт.
    pub(crate) index: Option<Vec<miniweb_core::search::Item>>,
    /// История для поиска в её панели.
    pub(crate) past: Option<Vec<miniweb_core::search::Item>>,
    /// Запись избранного, которую панель должна открыть на правку.
    pub(crate) editing: Option<i64>,
    pub(crate) filtering: SharedFiltering,
    /// Списки разбираются и обновляются в отдельном потоке.
    pub(crate) building: Option<std::thread::JoinHandle<(Blocker, String)>>,
    /// Идущая проверка каналов и что о ней сказать.
    pub(crate) subs_work: Option<std::thread::JoinHandle<crate::subs::Found>>,
    pub(crate) subs_status: String,
    /// Детский режим: пока он есть, всё остальное окно не работает.
    pub(crate) kids: Option<crate::kids::Kids>,
    pub(crate) loaded_lists: Vec<usize>,
    pub(crate) update_status: String,
    pub(crate) custom_rules: String,
    pub(crate) reload_after_build: bool,
    pub(crate) shown_log: u64,
    pub(crate) limits: Limits,
    /// Узкий вид: решается по ширине окна при каждой раскладке.
    pub(crate) narrow: bool,
    /// Ширина панели справа при прошлой раскладке: у расширенной она зависит от окна.
    side_was: i32,
    /// Действующий масштаб оболочки, который панель уже знает.
    scale_was: i32,
    pub(crate) notice: String,
    /// После сбоя активная вкладка ждёт щелчка, чтобы не падать по кругу.
    hold: bool,
    pub(crate) session_changed: bool,
    /// Сменились только названия и значки: страницы меняют их часто, пишем реже.
    titles_changed: bool,
    /// Названия для истории: когда писали и что ещё ждёт записи.
    pub(crate) titles: HashMap<String, (Instant, Option<String>)>,
    pub(crate) ui_changed: bool,
    shown_blocked: u32,
    /// Места частей, о которых панель уже знает (или вот-вот узнает).
    split_sent: Value,
    pub(crate) devtools: crate::devtools::Devtools,
    /// Какое окно инструментов разработчика стоит справа при последней расстановке.
    devtools_seen: Option<isize>,
    ticks: u64,
    pub(crate) generation: u32,
}

/// Память занята настолько — спящие вкладки выгружаем, не дожидаясь срока.
const TIGHT_PERCENT: u32 = 85;

fn memory() -> Option<MEMORYSTATUSEX> {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok().map(|()| m)
}

impl App {
    pub fn new(main: HWND, data_dir: PathBuf, url: Option<String>, hidden: bool, timers: Option<(u64, u64)>, safe: bool) -> std::result::Result<Self, String> {
        let db = |e| format!("Ошибка базы данных: {e}");
        let storage = Storage::open(&data_dir.join("miniweb.db")).map_err(db)?;
        let mut tabs = storage.load_session().map_err(db)?;
        let crashed = storage.setting("clean_exit").map_err(db)?.as_deref() == Some("0");
        storage.set_setting("clean_exit", "0").map_err(db)?;
        let sites = storage.site_levels().map_err(db)?;
        let custom_rules = storage.setting("custom_rules").map_err(db)?.unwrap_or_default();
        let mut settings = Settings::load(&storage).map_err(db)?;
        if safe {
            let plain = Settings::default();
            (settings.theme, settings.tabs, settings.frame, settings.bar, settings.tabs_width) = (plain.theme, plain.tabs, plain.frame, plain.bar, plain.tabs_width);
            settings.effects = plain.effects;
        }
        let look = Look::load(&storage, safe);
        let mut hold = crashed && tabs.get(tabs.active()).is_some_and(|t| !t.url.is_empty());
        let mut session_changed = false;
        if let Some(url) = url.and_then(|u| address::resolve(&u, address::SEARCH_ENGINES[settings.search as usize].2)) {
            open_external(&mut tabs, &url);
            hold = false;
            session_changed = true;
        }
        let mut limits = Limits::for_memory(memory().map_or(u64::MAX, |m| m.ullTotalPhys / (1024 * 1024)));
        if let Some((sleep, unload)) = timers {
            limits.sleep_after = Duration::from_secs(sleep);
            limits.unload_after = Duration::from_secs(unload);
        }
        let filtering = Filtering {
            policy: Policy::new(settings.level, sites),
            mine: Rules::new(&custom_rules),
            no_shorts: settings.no_shorts == miniweb_core::settings::NoShorts::On,
            ..Filtering::default()
        };
        // Списки разбираются, пока запускается WebView2.
        let loaded_lists = filtering::wanted(&settings, &filtering.policy);
        let (dir, lists) = (data_dir.clone(), loaded_lists.clone());
        let building = std::thread::spawn(move || (filtering::load(&dir, &lists), String::new()));
        let gone = tabs.list().iter().map(|t| t.id).collect();
        Ok(Self {
            gone,
            main,
            data_dir,
            hidden,
            storage,
            tabs,
            views: HashMap::new(),
            muted: HashSet::new(),
            seen: HashMap::new(),
            env: None,
            ui_host: HWND::default(),
            ui: None,
            insets: None,
            narrow: false,
            side_was: 0,
            scale_was: 100,
            settings,
            look,
            sync: Default::default(),
            permissions: Default::default(),
            backup_status: String::new(),
            update: Default::default(),
            install_status: String::new(),
            picking: None,
            strip_icons: HashSet::new(),
            side_icons: HashSet::new(),
            safe,
            panel: None,
            side: None,
            ui_whole: false,
            maximized: false,
            fullscreen: None,
            full_key: false,
            by_mouse: false,
            panel_hover: false,
            more_closed: None,
            away: 0,
            ui_ready: false,
            secrets: Secrets::default(),
            running: HashMap::new(),
            index: None,
            past: None,
            editing: None,
            filtering: Rc::new(std::cell::RefCell::new(filtering)),
            building: Some(building),
            subs_work: None,
            subs_status: String::new(),
            kids: None,
            loaded_lists,
            update_status: String::new(),
            custom_rules,
            reload_after_build: false,
            shown_log: 0,
            limits,
            notice: if hold { "Был сбой. Нажмите на вкладку, чтобы загрузить".into() } else { String::new() },
            hold,
            session_changed,
            titles_changed: false,
            titles: HashMap::new(),
            ui_changed: false,
            shown_blocked: 0,
            split_sent: Value::Null,
            devtools: Default::default(),
            devtools_seen: None,
            ticks: 0,
            generation: 0,
        })
    }

    pub fn start(&mut self) {
        self.load_logins();
        self.load_library();
        self.apply_frame();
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
        journal::note(message);
        if !self.hidden {
            unsafe {
                MessageBoxW(Some(self.main), &HSTRING::from(message), w!("miniweb"), MB_ICONERROR);
            }
        }
        post(Msg::Quit);
    }

    pub fn handle(&mut self, msg: Msg) {
        // Из детского режима не выйти ни клавишами, ни ссылкой извне, ни тем, что осталось от обычного окна.
        if self.kids.is_some() && matches!(msg, Msg::Command(_) | Msg::External(_) | Msg::FromUi(..) | Msg::EdgeHover | Msg::PageFocused(_) | Msg::NewWindow { .. } | Msg::OpenLink(..) | Msg::OpenFront(..)) {
            return;
        }
        match msg {
            Msg::EnvReady(Some(env)) => {
                self.env = Some(env.clone());
                self.finish_build();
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
                // Перетаскивание окна за панель (CSS app-region).
                unsafe {
                    if let Ok(s) = ctrl.CoreWebView2().and_then(|c| c.Settings()?.cast::<ICoreWebView2Settings9>()) {
                        let _ = s.SetIsNonClientRegionSupportEnabled(true);
                    }
                }
                if unsafe { self.setup_view(&ctrl, From::Strip) }.is_err() {
                    return self.fail("Не удалось создать панель");
                }
                self.ui = Some(ctrl);
                self.apply_theme();
                self.layout();
                if self.kids_wanted() {
                    self.kids_open();
                } else if !self.hold {
                    self.show_active();
                } else {
                    self.focus_page();
                }
                if self.tabs.get(self.tabs.active()).is_some_and(|t| t.url.is_empty()) {
                    self.focus_address();
                }
            }
            Msg::UiReady(None) => self.fail("Не удалось создать панель"),
            Msg::KidsReady(ctrl) => self.kids_ready(ctrl),
            Msg::Kids(v) => self.kids_message(&v),
            Msg::Created(id, gen, ctrl) => self.created(id, gen, ctrl),
            Msg::Page(id, gen, event) => {
                if self.views.get(&id).is_some_and(|v| v.gen == gen) {
                    self.page_event(id, event);
                }
            }
            Msg::NewWindow { opener, url, background, args, deferral } => self.new_window(opener, url, background, (args, deferral)),
            Msg::FormChecked(id, gen, dirty) => self.sleep(id, gen, dirty),
            Msg::Permission(id, gen, site, kind, waiting) => {
                // Опоздавший вопрос закрытой страницы отпадает вместе с ней.
                if self.views.get(&id).is_some_and(|v| v.gen == gen) {
                    self.permission_asked(id, site, kind, waiting);
                }
            }
            Msg::OpenLink(opener, url) => self.open_link(opener, url),
            Msg::OpenFront(opener, url) => self.open_front(opener, url),
            Msg::Permissions(saved) => self.permissions_read(saved),
            Msg::PermissionsChanged => self.permissions_changed(),
            Msg::MasterChecked => self.master_checked(),
            Msg::Command(c) => self.command(c),
            Msg::PipDone(id, gen, answer) => self.pip_done(id, gen, answer),
            Msg::DevtoolsWindow(event, window) => self.devtools_event(event, window),
            Msg::FromUi(from, v) => self.from_ui(from, &v),
            Msg::SideReady(gen, ctrl) => self.side_ready(gen, ctrl),
            Msg::Classes(id, gen, json) => self.hide_generic(id, gen, &json),
            Msg::External(url) => {
                if let Some(url) = address::resolve(&url, self.search_url()) {
                    // Пустая вкладка бывает и с живой страницей (прежняя ссылка оказалась файлом): просто
                    // вписать адрес мало, туда надо перейти. В приватную ссылка извне не попадает.
                    if self.tabs.get(self.tabs.active()).is_some_and(|t| t.url.is_empty() && !t.private) {
                        self.navigate(&url);
                    } else {
                        self.leave_active();
                        self.tabs.open(&url, None, true);
                        self.switched();
                    }
                }
                // Скрытое окно не поднимаем и не делаем активным.
                if self.hidden {
                    return self.flush_ui();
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
            // Щелчок по странице закрывает выехавший список вкладок.
            Msg::PageFocused(id) => {
                if let Some(kind @ (PanelKind::Tabs | PanelKind::Search | PanelKind::Overview | PanelKind::Help)) = self.panel {
                    self.toggle_panel(kind);
                }
                // Щелчок по другой части делает её главной.
                if id != self.tabs.active() && self.tabs.shown().contains(&id) {
                    self.leave_active();
                    self.tabs.activate(id);
                    self.hold = false;
                    (self.session_changed, self.ui_changed) = (true, true);
                }
            }
            Msg::DownloadStarted(op) => self.download_started(op),
            Msg::DownloadState(id) => self.download_changed(id),
            Msg::EdgeHover => self.edge_hover(),
            Msg::DropSide => self.drop_parked_side(),
            Msg::Verified(serial, answer) => self.verified(serial, answer),
            Msg::ClearClipboard => self.clear_clipboard(),
            Msg::FolderPicked => self.folder_picked(),
            Msg::ScreenLocked => self.lock_secrets(),
            Msg::DataCleared(ok) => {
                self.flash(if ok { "Данные сайтов очищены" } else { "Не удалось очистить данные сайтов" });
                self.command(Command::Reload);
            }
            // Отказ: на странице что-то идёт (отправка файла, звонок), выгружать её нельзя.
            Msg::Suspended(id, gen, false) => {
                if let Some(v) = self.views.get_mut(&id).filter(|v| v.gen == gen && v.state == State::Sleeping) {
                    v.state = State::Live;
                    self.ui_changed = true;
                }
            }
            Msg::Suspended(..) => {}
            Msg::Filled(result) => self.filled(&result),
            Msg::PageForm(id, gen, source, json) => {
                if self.views.get(&id).is_some_and(|v| v.gen == gen) {
                    self.page_form(id, &source, &json);
                }
            }
            Msg::PageVideo(id, source, json) => self.page_video(id, &source, &json),
            Msg::ClosePanel => {
                if let Some(kind) = self.panel {
                    self.toggle_panel(kind);
                }
            }
            Msg::HoverCheck => self.hover_check(),
            Msg::SystemTheme => self.apply_title_bar(),
            Msg::Tick => self.tick(),
            Msg::EngineDied => self.fail("WebView2 остановился. Вкладки сохранены, запустите браузер снова."),
            Msg::Quit => {
                // Сначала своё: буфер и сессия не должны ждать облачную папку.
                self.clear_clipboard();
                self.save_on_exit();
                if !self.hidden {
                    unsafe {
                        let _ = ShowWindow(self.main, SW_HIDE);
                    }
                }
                self.sync_flush();
                self.destroy_side();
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
        self.sync_fullscreen();
        crate::set_panel_open(self.panel.is_some());
        if self.needs_whole_window() != self.ui_whole || self.displayed_devtools() != self.devtools_seen {
            self.layout();
        }
        self.flush_ui();
    }

    /// Панель растягивается на всё окно только ради боковых вкладок и пустой вкладки: её площадь стоит
    /// видеопамяти, и WebView2 не возвращает её после сжатия. Пустую вкладку закрашивает само окно.
    fn needs_whole_window(&self) -> bool {
        // И ради быстрого доступа на пустой вкладке: его рисует сама панель. И ради рамок параллельного просмотра.
        matches!(self.settings.tabs, TabsAt::Left | TabsAt::Right) || self.settings.bar == BarAt::Bottom || self.dial_shown() || self.tabs.shown().len() > 1 || self.narrow
    }

    pub(crate) fn has_view(&self, id: TabId) -> bool {
        self.views.contains_key(&id)
    }

    fn controllers(&self) -> Vec<ICoreWebView2Controller> {
        self.views.values().filter_map(|v| v.ctrl.as_ref().map(|c| c.0.clone())).chain(self.ui.clone()).chain(self.side.as_ref().and_then(|s| s.ctrl.clone())).collect()
    }

    pub(crate) unsafe fn setup_view(&self, ctrl: &ICoreWebView2Controller, from: From) -> windows::core::Result<()> {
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
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    if let Ok(v) = serde_json::from_str(&text(|p| args.WebMessageAsJson(p))) {
                        post(Msg::FromUi(from, v));
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        // Перетащенная ссылка или файл не должны занять место интерфейса: у него есть доступ к паролям.
        if let Ok(c) = ctrl.cast::<ICoreWebView2Controller4>() {
            c.SetAllowExternalDrop(false)?;
        }
        // Интерфейс никуда не уходит: пускаем только первый переход, на вшитую страницу.
        let loaded = std::cell::Cell::new(false);
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let url = text(|p| args.Uri(p));
                    if url != "about:blank" && (!url.starts_with("data:") || loaded.replace(true)) {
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
        let html = match from {
            From::Strip => UI_HTML.to_string(),
            From::Side => UI_HTML.replacen("<html lang=\"ru\"", "<html lang=\"ru\" data-view=\"side\"", 1),
        };
        core.NavigateToString(&HSTRING::from(html))
    }

    /// Всё окно и место для страницы: то, что оставил свободным интерфейс, без инструментов разработчика.
    pub(crate) fn areas(&self) -> (RECT, RECT) {
        let (all, mut page) = self.room();
        page.right -= self.devtools_width(page.right - page.left);
        (all, page)
    }

    pub(crate) fn is_fullscreen(&self) -> bool {
        self.fullscreen.is_some()
    }

    /// Всё окно и всё свободное от интерфейса место.
    pub(crate) fn room(&self) -> (RECT, RECT) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.main, &mut r);
        }
        if self.fullscreen.is_some() {
            return (r, r);
        }
        let dpi = unsafe { GetDpiForWindow(self.main) }.max(96) as f64;
        let [left, top, right, bottom] = self.insets.unwrap_or([0, (DEFAULT_TOP * dpi / 96.0).round() as i32, 0, 0]);
        // Панель начинается под полоской для изменения размера.
        r.top = self.edge().min(r.bottom);
        let top = (r.top + top).min(r.bottom);
        let page = RECT {
            left: left.min(r.right),
            top,
            right: (r.right - right).max(left.min(r.right)),
            bottom: (r.bottom - bottom).max(top),
        };
        (r, page)
    }

    pub(crate) fn layout(&mut self) {
        // В свёрнутом виде ничего не рисуем: WebView2 тогда тратит меньше.
        let shown = !unsafe { IsIconic(self.main) }.as_bool();
        if shown {
            let mut r = RECT::default();
            unsafe {
                let _ = GetClientRect(self.main, &mut r);
            }
            let width = r.right * 96 / unsafe { GetDpiForWindow(self.main) }.max(96) as i32;
            let narrow = self.settings.narrow.applies(width);
            if narrow != self.narrow {
                self.narrow = narrow;
                self.ui_changed = true;
            }
        }
        if self.kids.is_some() {
            return self.layout_kids(shown);
        }
        let scale = self.scale_pct();
        if shown && scale != self.scale_was {
            self.scale_was = scale;
            self.ui_changed = true;
        }
        let side = self.side_width();
        if shown && side != self.side_was {
            self.side_was = side;
            self.ui_changed = true;
        }
        let (all, rest) = self.areas();
        self.ui_whole = self.needs_whole_window();
        let ui = if self.ui_whole { all } else { RECT { bottom: rest.top, ..all } };
        // Внутри своего окна панель всегда с нуля.
        let inner = RECT { left: 0, top: 0, right: ui.right, bottom: ui.bottom - ui.top };
        if shown {
            unsafe {
                let _ = SetWindowPos(self.ui_host, None, 0, ui.top, ui.right, inner.bottom, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        let bars = self.fullscreen.is_none();
        if let Some(ctrl) = &self.ui {
            unsafe {
                if shown {
                    let _ = ctrl.SetBounds(inner);
                }
                let _ = ctrl.SetIsVisible(shown && bars);
            }
        }
        self.place_pages(shown);
        self.devtools_seen = self.displayed_devtools();
        self.place_devtools(shown);
        // Размеры частей знает только программа: изменились — панели нужно новое состояние.
        let split = self.split_state();
        if split != self.split_sent {
            self.split_sent = split;
            self.ui_changed = true;
        }
        self.layout_side(shown);
        crate::set_hover(if bars && self.settings.tabs == TabsAt::Hidden { rest.left } else { 0 });
        if shown && self.maximized != unsafe { IsZoomed(self.main) }.as_bool() {
            self.maximized = !self.maximized;
            self.ui_changed = true;
        }
    }

    /// Ставит страницы по местам; не показанные прячет.
    fn place_pages(&self, shown: bool) {
        let panes = self.panes();
        for (id, v) in &self.views {
            let Some((ctrl, _)) = &v.ctrl else { continue };
            let place = panes.iter().find(|p| p.0 == *id);
            unsafe {
                if let Some(p) = place.filter(|_| shown) {
                    let _ = ctrl.SetBounds(p.2);
                }
                let _ = ctrl.SetIsVisible(shown && place.is_some());
            }
        }
    }

    pub(crate) fn fullscreen_wanted(&self, id: TabId) -> bool {
        self.views.get(&id).is_some_and(|v| v.fullscreen)
    }

    fn frameless(&self) -> bool {
        self.settings.frame == Frame::Tabs && self.fullscreen.is_none() && self.kids.is_none()
    }

    /// Высота полоски, за которую меняют размер сверху; у развёрнутого окна её нет.
    fn edge(&self) -> i32 {
        if !self.frameless() || unsafe { IsZoomed(self.main) }.as_bool() {
            return 0;
        }
        4 * unsafe { GetDpiForWindow(self.main) }.max(96) as i32 / 96
    }

    /// Сообщает окну, рисовать ли заголовок Windows, и перестраивает рамку.
    pub(crate) fn apply_frame(&self) {
        let edge = 4 * unsafe { GetDpiForWindow(self.main) }.max(96) as i32 / 96;
        crate::set_frame(self.frameless(), edge, self.settings.tabs == TabsAt::Top || self.settings.bar == BarAt::Bottom);
        unsafe {
            let _ = SetWindowPos(self.main, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = InvalidateRect(Some(self.main), None, true);
        }
    }

    pub(crate) fn window_button(&mut self, action: &str) {
        // Свернуть и развернуть показали бы скрытое окно и сделали его активным.
        if self.hidden && action != "close" {
            return;
        }
        unsafe {
            match action {
                "min" => {
                    let _ = ShowWindow(self.main, SW_MINIMIZE);
                }
                "max" => {
                    let show = if IsZoomed(self.main).as_bool() { SW_RESTORE } else { SW_MAXIMIZE };
                    let _ = ShowWindow(self.main, show);
                }
                "close" => post(Msg::Quit),
                // Потянули за кнопку панели: дальше Windows двигает окно сама. Просьбу ставим в очередь,
                // чтобы её цикл перетаскивания не начался, пока программа занята.
                "drag" => {
                    let _ = ReleaseCapture();
                    let _ = PostMessageW(Some(self.main), WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
                }
                _ => {}
            }
        }
    }

    /// Для проверок: страница без фокуса весь экран не получит, поэтому просьбу изображает панель.
    pub(crate) fn pretend_fullscreen(&mut self, on: bool) {
        if !self.hidden {
            return;
        }
        if let Some(v) = self.views.get_mut(&self.tabs.active()) {
            v.fullscreen = on;
        }
    }

    /// Весь экран нужен, пока его просит активная вкладка.
    fn sync_fullscreen(&mut self) {
        let want = self.full_key || self.full().is_some();
        match (want, self.fullscreen.is_some()) {
            (true, false) => self.enter_fullscreen(),
            (false, true) => self.leave_fullscreen(),
            _ => {}
        }
    }

    fn enter_fullscreen(&mut self) {
        let mut placement = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let mut screen = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            let monitor = MonitorFromWindow(self.main, MONITOR_DEFAULTTONEAREST);
            if GetWindowPlacement(self.main, &mut placement).is_err() || !GetMonitorInfoW(monitor, &mut screen).as_bool() {
                return;
            }
        }
        self.dismiss_panel();
        let style = unsafe { GetWindowLongPtrW(self.main, GWL_STYLE) };
        self.fullscreen = Some((style, placement));
        self.apply_frame();
        let r = screen.rcMonitor;
        unsafe {
            SetWindowLongPtrW(self.main, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW.0 as isize));
            let _ = SetWindowPos(self.main, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOOWNERZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE);
        }
        self.layout();
    }

    pub(crate) fn leave_fullscreen(&mut self) {
        let Some((style, mut placement)) = self.fullscreen.take() else { return };
        // Окно проверок остаётся скрытым (или показанным на виртуальном мониторе) и не берёт клавиатуру.
        if self.hidden {
            let visible = unsafe { IsWindowVisible(self.main) }.as_bool();
            placement.showCmd = if visible { SW_SHOWNOACTIVATE.0 } else { SW_HIDE.0 } as u32;
        }
        unsafe {
            SetWindowLongPtrW(self.main, GWL_STYLE, style);
            let _ = SetWindowPlacement(self.main, &placement);
        }
        self.apply_frame();
        self.layout();
    }

    fn edge_hover(&mut self) {
        if self.narrow || self.settings.tabs != TabsAt::Hidden || self.panel == Some(PanelKind::Tabs) || self.fullscreen.is_some() {
            return;
        }
        self.by_mouse = true;
        self.toggle_panel(PanelKind::Tabs);
        self.by_mouse = false;
        self.away = 0;
        unsafe {
            SetTimer(Some(self.main), crate::HOVER_TIMER, 300, None);
        }
    }

    /// Список, открытый мышью, закрывается, когда она ушла с него.
    fn hover_check(&mut self) {
        let open = self.panel == Some(PanelKind::Tabs) && self.panel_hover;
        if open {
            let mut p = POINT::default();
            let over = self.side_rect().is_some_and(|r| unsafe { GetCursorPos(&mut p).is_ok() && PtInRect(&r, p).as_bool() });
            self.away = if over { 0 } else { self.away + 1 };
            if self.away < 2 {
                return;
            }
            self.toggle_panel(PanelKind::Tabs);
        }
        unsafe {
            let _ = KillTimer(Some(self.main), crate::HOVER_TIMER);
        }
    }

    /// WebView2 кладёт окно новой страницы под уже созданные, поэтому панель опускаем обратно.
    fn keep_ui_below(&self) {
        unsafe {
            let _ = SetWindowPos(self.ui_host, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    pub(crate) fn dark(&self) -> bool {
        match self.settings.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => system_is_dark(),
        }
    }

    /// Заголовок окна и фон под пустой вкладкой в цвет темы.
    fn apply_title_bar(&self) {
        let colors = if self.dark() { &self.look.palette.dark } else { &self.look.palette.light };
        crate::set_colors(colors[look::SURFACE], colors[look::FRAME]);
        let dark = BOOL::from(self.dark());
        unsafe {
            let _ = InvalidateRect(Some(self.main), None, true);
            let _ = DwmSetWindowAttribute(self.main, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, std::mem::size_of::<BOOL>() as u32);
        }
    }

    /// Тема общая для профиля: её видят и панель, и сайты (prefers-color-scheme).
    pub(crate) fn apply_theme(&self) {
        self.apply_title_bar();
        let scheme = self.color_scheme();
        // Приватные вкладки живут в отдельном профиле.
        let private = self.views.iter().find(|(_, v)| v.shared.private.get()).and_then(|(_, v)| v.ctrl.as_ref()).map(|c| &c.0);
        for ctrl in self.ui.as_ref().into_iter().chain(private) {
            let profile = unsafe { ctrl.CoreWebView2().and_then(|c| c.cast::<ICoreWebView2_13>()?.Profile()) };
            if let Ok(profile) = profile {
                unsafe {
                    let _ = profile.SetPreferredColorScheme(scheme);
                }
            }
        }
        self.repaint_side();
    }

    fn color_scheme(&self) -> COREWEBVIEW2_PREFERRED_COLOR_SCHEME {
        match self.settings.theme {
            Theme::System => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
            Theme::Light => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
            Theme::Dark => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
        }
    }

    /// Показывает то, что должно быть на экране (активную вкладку или части параллельного просмотра),
    /// создавая или будя страницы, и прячет остальные.
    pub(crate) fn show_active(&mut self) {
        for id in self.tabs.shown() {
            self.seen.insert(id, Instant::now());
            match self.views.get_mut(&id) {
                Some(v) => {
                    if let Some((_, core)) = &v.ctrl {
                        if v.state == State::Sleeping {
                            unsafe {
                                if let Ok(c) = core.cast::<ICoreWebView2_3>() {
                                    let _ = c.Resume();
                                }
                                set_memory_low(core, false);
                            }
                        }
                        v.state = State::Live;
                    }
                }
                None => {
                    if self.tabs.get(id).is_some_and(|t| !t.url.is_empty()) {
                        self.create(id, None);
                        self.plan_resume(id);
                    }
                }
            }
        }
        // Не только страницы: у другой вкладки и рамки другие, и инструменты разработчика свои.
        self.layout();
    }

    fn create(&mut self, id: TabId, popup: Option<Popup>) {
        let Some(env) = self.env.clone() else { return };
        self.generation += 1;
        let gen = self.generation;
        let private = self.tabs.is_private(id);
        let shared = Rc::new(Shared::default());
        shared.private.set(private);
        shared.away.set(self.tabs.is_away(id));
        shared.hidden.set(self.hidden);
        self.views.insert(
            id,
            View {
                gen,
                ctrl: None,
                blank: popup.is_some(),
                popup,
                shared,
                state: State::Live,
                loading: true,
                back: false,
                forward: false,
                zoom: 100,
                downloads: 0,
                audio: false,
                video: false,
                pip: false,
                dirty_form: false,
                fullscreen: false,
                generic: None,
                pending_visit: None,
                resume: None,
                quiet: None,
            },
        );
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |code, ctrl| {
            post(Msg::Created(id, gen, code.ok().and(ctrl)));
            Ok(())
        }));
        // Приватная не открывается обычной ни при какой ошибке: лучше не открыться вовсе.
        let started = unsafe {
            if private {
                env.cast::<ICoreWebView2Environment10>().and_then(|env| {
                    let options = env.CreateCoreWebView2ControllerOptions()?;
                    options.SetIsInPrivateModeEnabled(true)?;
                    env.CreateCoreWebView2ControllerWithOptions(self.main, &options, &handler)
                })
            } else {
                env.CreateCoreWebView2Controller(self.main, &handler)
            }
        };
        if started.is_err() {
            post(Msg::Created(id, gen, None));
        }
        self.ui_changed = true;
    }

    fn created(&mut self, id: TabId, gen: u32, ctrl: Option<ICoreWebView2Controller>) {
        let current = self.views.get(&id).is_some_and(|v| v.gen == gen);
        let Some(env) = self.env.clone() else { return };
        if !current {
            // Вкладку закрыли, пока страница создавалась.
            if let Some(c) = ctrl {
                unsafe {
                    let _ = c.Close();
                }
            }
            return;
        }
        let filtering = self.filtering.clone();
        let active = self.tabs.active() == id;
        let place = self.place_of(id);
        let rest = place.unwrap_or_else(|| self.areas().1);
        let url = self.tabs.get(id).map(|t| t.url.clone()).unwrap_or_default();
        let private = self.tabs.is_private(id);
        // У приватного профиля свои настройки: тема и папка загрузок берутся заново.
        let download_dir = private.then(|| self.download_dir()).flatten();
        let scheme = self.color_scheme();
        let Some(view) = self.views.get_mut(&id) else { return };
        let popup = view.popup.take();
        let shared = view.shared.clone();
        let result = ctrl.ok_or_else(windows::core::Error::empty).and_then(|ctrl| unsafe {
            let core = ctrl.CoreWebView2()?;
            page::wire(&ctrl, &core, &env, id, gen, shared, filtering)?;
            if private {
                if let Ok(profile) = core.cast::<ICoreWebView2_13>().and_then(|c| c.Profile()) {
                    let _ = profile.SetPreferredColorScheme(scheme);
                    if let Some(dir) = &download_dir {
                        let _ = profile.SetDefaultDownloadFolderPath(&HSTRING::from(dir.as_str()));
                    }
                }
            }
            ctrl.SetBounds(rest)?;
            ctrl.SetIsVisible(place.is_some())?;
            Ok((ctrl, core))
        });
        match result {
            Ok((ctrl, core)) => {
                let page = core.clone();
                let target = url.clone();
                // Вкладка скрытой группы молчит с самого начала.
                // И та, что возвращается на место в видео: сама она звучать не должна.
                let mute = view.shared.away.get() || view.quiet.is_some() || self.muted.contains(&id);
                if mute || self.hidden && silent() {
                    unsafe { set_muted(&core, mute, self.hidden) };
                }
                // Скрипты блокировщика должны встать раньше, чем страница начнёт грузиться.
                let go: Box<dyn FnOnce()> = Box::new(move || unsafe {
                    match popup {
                        // Окно, открытое сайтом: отдаём ему эту страницу, связь с открывшим остаётся.
                        Some((args, deferral)) => {
                            let _ = args.SetNewWindow(&page);
                            let _ = deferral.Complete();
                        }
                        None => {
                            let _ = page.Navigate(&HSTRING::from(target));
                        }
                    }
                });
                // В приватной вход на сайт не отслеживается и сохранить пароль не предлагают.
                let forms = self.settings.enabled(Module::Passwords) && !private;
                let video = self.settings.video_resume == VideoResume::On && !private;
                unsafe { page::prepare(&core, &view.shared, &self.filtering, &url, forms, video, go) };
                let engine = core.clone();
                view.ctrl = Some((ctrl, core));
                self.watch_devtools(&engine);
                self.keep_ui_below();
                if active {
                    self.focus_page();
                }
            }
            Err(_) => {
                self.views.remove(&id);
                journal::note("Не удалось открыть страницу: WebView2 не создал вкладку");
                self.notice = "Не удалось открыть страницу".into();
                if let Some((_, deferral)) = popup {
                    unsafe {
                        let _ = deferral.Complete();
                    }
                }
            }
        }
        self.ui_changed = true;
    }

    /// Выгружает все вкладки: в детском режиме они не должны ни играть, ни занимать память.
    pub(crate) fn close_views(&mut self) {
        for id in self.views.keys().copied().collect::<Vec<_>>() {
            self.destroy(id);
        }
    }

    fn destroy(&mut self, id: TabId) {
        self.drop_asks(id);
        self.drop_devtools(id);
        if let Some(v) = self.views.remove(&id) {
            self.gone.insert(id);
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
        match event {
            PageEvent::Content => {
                // Новый документ: вопросы прежнего больше некому задавать.
                self.drop_asks(id);
                // И видео прежнего тоже нет.
                if let Some(v) = self.views.get_mut(&id) {
                    self.ui_changed |= v.video || v.pip;
                    (v.video, v.pip) = (false, false);
                }
                return self.hide_specific(id);
            }
            PageEvent::Parsed => return self.collect_classes(id),
            _ => {}
        }
        let private = self.tabs.is_private(id);
        let Some(view) = self.views.get_mut(&id) else { return };
        let blank = view.blank;
        self.ui_changed = true;
        match event {
            PageEvent::Content | PageEvent::Parsed => {}
            PageEvent::Loading(on) => {
                view.loading = on;
                if on {
                    view.dirty_form = false;
                } else {
                    // Страница загрузилась: её название и значок пишем сразу, а не через 10 секунд.
                    self.session_changed |= self.titles_changed;
                }
            }
            PageEvent::Url(url, new_document) => {
                view.pending_visit = None;
                view.blank = url == "about:blank";
                let mut later = None;
                if let Some(t) = self.tabs.get_mut(id).filter(|_| url != "about:blank") {
                    if host_of(&t.url) != host_of(&url) {
                        t.icon.clear();
                    }
                    t.url = url.clone();
                    self.session_changed = true;
                    let title = t.title.clone();
                    if private {
                        // История приватную не видит.
                    } else if new_document {
                        self.remember_visit(&url, &title);
                    } else {
                        later = Some((Instant::now(), url));
                    }
                }
                if let Some(view) = self.views.get_mut(&id) {
                    view.pending_visit = later;
                }
            }
            PageEvent::Stayed(url) => {
                if let Some(t) = self.tabs.get_mut(id).filter(|t| !url.is_empty() && url != "about:blank" && t.url != url) {
                    t.url = url;
                    self.session_changed = true;
                }
            }
            // Иначе после перезапуска файл скачался бы ещё раз.
            PageEvent::File(shown) => {
                if let Some(t) = self.tabs.get_mut(id) {
                    let shown = if shown == "about:blank" { String::new() } else { shown };
                    if t.url != shown {
                        t.url = shown;
                        self.session_changed = true;
                    }
                }
            }
            PageEvent::Title(title) => {
                if let Some(t) = self.tabs.get_mut(id) {
                    t.title = title.clone();
                    self.titles_changed = true;
                    let url = t.url.clone();
                    if !private && !blank {
                        self.remember_title(&url, &title);
                    }
                }
            }
            PageEvent::Icon(png) => {
                if let Some(t) = self.tabs.get_mut(id) {
                    t.icon = if png.is_empty() {
                        String::new()
                    } else {
                        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
                    };
                    self.titles_changed = true;
                    // Значок сайта достаётся и его плитке в быстром доступе.
                    if !private && !t.icon.is_empty() {
                        let _ = self.storage.set_tile_icon(&t.url, &t.icon);
                    }
                }
            }
            PageEvent::History(back, forward) => (view.back, view.forward) = (back, forward),
            PageEvent::Zoom(zoom) => view.zoom = zoom,
            PageEvent::FullScreen(on) => view.fullscreen = on,
            PageEvent::Audio(on) => view.audio = on,
            PageEvent::Pip(Pip::Video) => view.video = true,
            PageEvent::Pip(what) => view.pip = matches!(what, Pip::On),
            PageEvent::Download(true) => view.downloads += 1,
            PageEvent::Download(false) => view.downloads = view.downloads.saturating_sub(1),
            PageEvent::CloseRequested => self.close(id),
            PageEvent::Crashed => {
                self.destroy(id);
                journal::note("Страница упала (процесс отрисовки завершился)");
                self.notice = "Страница упала. Нажмите ⟳".into();
            }
        }
    }

    /// Скрывает рекламные блоки по правилам, написанным для этого сайта.
    fn hide_specific(&mut self, id: TabId) {
        let Some(view) = self.views.get_mut(&id) else { return };
        view.generic = None;
        let url = view.shared.url.borrow().clone();
        let filtering = self.filtering.borrow();
        let Some(blocker) = &filtering.blocker else { return };
        let cosmetic = blocker.cosmetic(filtering.mine.as_ref(), &url, filtering.level(&url));
        if let Some((_, core)) = &view.ctrl {
            hide(core, &cosmetic.selectors);
        }
        view.generic = cosmetic.generic.then_some(cosmetic);
    }

    /// Максимальный уровень: общие правила подбираются по тому, что есть на странице.
    fn collect_classes(&self, id: TabId) {
        let Some(view) = self.views.get(&id).filter(|v| v.generic.is_some()) else { return };
        let Some((_, core)) = &view.ctrl else { return };
        let gen = view.gen;
        let js = w!("(() => { const c = new Set(), i = new Set(); for (const e of document.querySelectorAll('[class],[id]')) { e.classList.forEach(x => c.add(x)); if (e.id) i.add(e.id) } return [[...c].slice(0, 5000), [...i].slice(0, 5000)] })()");
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_, result| {
            post(Msg::Classes(id, gen, result));
            Ok(())
        }));
        unsafe {
            let _ = core.ExecuteScript(js, &handler);
        }
    }

    fn hide_generic(&mut self, id: TabId, gen: u32, json: &str) {
        let Some(view) = self.views.get(&id).filter(|v| v.gen == gen) else { return };
        let (Some((_, core)), Some(cosmetic)) = (&view.ctrl, &view.generic) else { return };
        let Ok((classes, ids)) = serde_json::from_str::<(Vec<String>, Vec<String>)>(json) else { return };
        let filtering = self.filtering.borrow();
        let Some(blocker) = &filtering.blocker else { return };
        let level = filtering.level(&view.shared.url.borrow());
        hide(core, &blocker.generic(filtering.mine.as_ref(), &classes, &ids, cosmetic, level));
    }

    fn new_window(&mut self, opener: TabId, url: String, background: bool, popup: Popup) {
        let source = self.tabs.get(opener).map(|t| t.url.clone()).unwrap_or_default();
        // Рекламное всплывающее окно не открываем вовсе.
        let private = self.tabs.is_private(opener);
        let blocked = self.filtering.borrow_mut().check(&url, &source, "subdocument", private);
        if blocked || self.tabs.get(opener).is_none() || self.env.is_none() {
            unsafe {
                let _ = popup.1.Complete();
            }
            return;
        }
        // Из скрытой группы на экран ничего не выходит.
        let background = background || self.tabs.is_away(opener);
        if !background {
            self.leave_active();
        }
        // Окно из приватной вкладки тоже приватное: иначе WebView2 не примет его и следы останутся.
        let id = if private {
            self.tabs.open_private(&url, Some(opener), !background)
        } else {
            self.tabs.open(&url, Some(opener), !background)
        };
        self.seen.insert(id, Instant::now());
        self.create(id, Some(popup));
        self.session_changed = true;
        if !background {
            self.show_active();
        }
    }

    /// Ссылка из меню открывается в фоне, как в других браузерах; из приватной — приватной.
    pub(crate) fn open_link(&mut self, opener: TabId, url: String) {
        if self.tabs.get(opener).is_none() {
            return;
        }
        let id = if self.tabs.is_private(opener) {
            self.tabs.open_private(&url, Some(opener), false)
        } else {
            self.tabs.open(&url, Some(opener), false)
        };
        self.seen.insert(id, Instant::now());
        self.create(id, None);
        (self.session_changed, self.ui_changed) = (true, true);
    }

    /// То же, но сразу переходим на новую вкладку: человек ждёт ответ.
    fn open_front(&mut self, opener: TabId, url: String) {
        if self.tabs.get(opener).is_none() {
            return;
        }
        self.leave_active();
        if self.tabs.is_private(opener) {
            self.tabs.open_private(&url, Some(opener), true);
        } else {
            self.tabs.open(&url, Some(opener), true);
        }
        self.switched();
    }

    pub(crate) fn leave_active(&mut self) {
        self.seen.insert(self.tabs.active(), Instant::now());
    }

    /// Своя ссылка из панели: в новой вкладке, сразу на виду.
    pub(crate) fn open_in_new_tab(&mut self, url: &str) {
        self.leave_active();
        self.tabs.open(url, None, true);
        self.switched();
    }

    /// Активная вкладка сменилась.
    pub(crate) fn switched(&mut self) {
        self.hold = false;
        self.notice.clear();
        self.session_changed = true;
        self.ui_changed = true;
        self.apply_groups();
        self.show_active();
        // Открытый список вкладок держит клавиатуру у себя.
        if self.tabs.get(self.tabs.active()).is_some_and(|t| t.url.is_empty()) && !self.list_open() {
            self.focus_address();
        } else {
            self.focus_page();
        }
    }

    /// Открыто то, где вкладки выбирают: клавиатура нужна ему.
    fn list_open(&self) -> bool {
        matches!(self.panel, Some(PanelKind::Tabs | PanelKind::Search | PanelKind::Overview | PanelKind::Help)) && self.side.is_some()
    }

    /// Группа сменилась или вкладку унесли: скрытые замолкают и выгружаются, вернувшиеся снова со звуком.
    fn apply_groups(&mut self) {
        let ids: Vec<TabId> = self.views.keys().copied().collect();
        for id in ids {
            let away = self.tabs.is_away(id);
            let Some(v) = self.views.get(&id) else { continue };
            if v.shared.away.replace(away) == away {
                continue;
            }
            if let Some((ctrl, core)) = &v.ctrl {
                unsafe {
                    // Выключенный человеком звук вместе с группой не возвращается.
                    set_muted(core, away || self.muted.contains(&id), self.hidden);
                    if away {
                        let _ = ctrl.SetIsVisible(false);
                    }
                }
            }
            if away {
                self.leave(id);
            }
        }
    }

    /// Вкладка скрытой группы выгружается сразу, если в ней нечего беречь.
    fn leave(&mut self, id: TabId) {
        let Some(v) = self.views.get(&id) else { return };
        if self.must_stay(id) {
            return;
        }
        let private = v.shared.private.get();
        match (v.ctrl.is_some(), v.state) {
            // Страница ещё создаётся: не нужна.
            (false, _) if !private => self.destroy(id),
            (true, State::Sleeping) if !v.dirty_form && !private => self.destroy(id),
            // Сначала спросим, нет ли набранного: ответ придёт в `sleep`.
            (true, State::Live) => return self.check_form(id),
            _ => return,
        }
        self.ui_changed = true;
    }

    /// Идёт загрузка или сайт просили не усыплять: такая работает и в скрытой группе, только без звука.
    fn must_stay(&self, id: TabId) -> bool {
        self.views.get(&id).is_some_and(|v| v.downloads > 0) || self.kept_awake(id) || self.inspected(id)
    }

    pub(crate) fn switch_group(&mut self, group: GroupId) {
        self.leave_active();
        if self.tabs.switch_group(group) {
            self.switched();
        }
    }

    pub(crate) fn new_group(&mut self) {
        match self.tabs.add_group() {
            Some(group) => self.switch_group(group),
            None => self.flash(&format!("Групп может быть не больше {GROUP_LIMIT}")),
        }
    }

    /// Переносит вкладку в другую группу (`None` — в новую). Сами остаёмся, где были.
    pub(crate) fn move_to_group(&mut self, id: TabId, group: Option<GroupId>) {
        let Some(group) = group.or_else(|| self.tabs.add_group()) else {
            return self.flash(&format!("Групп может быть не больше {GROUP_LIMIT}"));
        };
        let was_active = self.tabs.active() == id;
        if !self.tabs.move_to_group(id, group) {
            return;
        }
        if was_active {
            self.switched();
        } else {
            self.apply_groups();
            self.show_active();
        }
        if let Some(name) = self.tabs.groups().iter().find(|g| g.id == group).map(|g| g.name.clone()) {
            self.flash(&format!("Вкладка перенесена в «{name}»"));
        }
        (self.session_changed, self.ui_changed) = (true, true);
    }

    pub(crate) fn rename_group(&mut self, group: GroupId, name: &str) {
        if self.tabs.rename_group(group, name) {
            self.session_changed = true;
        }
        self.ui_changed = true;
    }

    /// `into` — куда перенести вкладки; `None` — закрыть их вместе с группой.
    pub(crate) fn remove_group(&mut self, group: GroupId, into: Option<GroupId>) {
        let doomed: Vec<TabId> = self.tabs.list().iter().filter(|t| into.is_none() && t.group == group).map(|t| t.id).collect();
        self.leave_active();
        if self.tabs.remove_group(group, into) {
            for id in doomed {
                self.destroy(id);
                self.seen.remove(&id);
            }
            self.switched();
        }
    }

    /// Пункт меню вкладки: закрепить значком или открепить.
    pub(crate) fn toggle_pinned(&mut self, id: TabId) {
        let on = !self.tabs.is_pinned(id);
        if self.tabs.is_away(id) || on && self.tabs.get(id).is_none_or(|t| t.url.is_empty() || t.private) {
            return;
        }
        if self.tabs.set_pinned(id, on) {
            (self.session_changed, self.ui_changed) = (true, true);
        }
    }

    /// Значок звука на вкладке и пункт её меню: выключить или вернуть.
    pub(crate) fn toggle_sound(&mut self, id: TabId) {
        if self.tabs.get(id).is_none() || self.tabs.is_away(id) {
            return;
        }
        let off = !self.muted.remove(&id);
        if off {
            self.muted.insert(id);
        }
        if let Some(v) = self.views.get(&id) {
            if let Some((_, core)) = &v.ctrl {
                // Пока видео возвращается на место, звук вернёт `video.rs`.
                unsafe { set_muted(core, off || v.quiet.is_some(), self.hidden) };
            }
        }
        self.ui_changed = true;
    }

    /// Что показать значком: выключен человеком, играет или ничего.
    fn sound(&self, id: TabId) -> Option<&'static str> {
        if self.muted.contains(&id) {
            Some("muted")
        } else {
            self.views.get(&id).filter(|v| v.audio).map(|_| "playing")
        }
    }

    pub(crate) fn activate(&mut self, id: TabId) {
        self.leave_active();
        if self.tabs.activate(id) {
            self.switched();
        }
    }

    pub(crate) fn close(&mut self, id: TabId) {
        // Закреплённую случайно не закрыть: ни клавишами, ни средней кнопкой, ни самой странице.
        if self.tabs.is_pinned(id) {
            self.flash("Вкладка закреплена: сначала открепите её (правая кнопка по вкладке)");
            return;
        }
        let was_active = self.tabs.active() == id;
        let was_shown = self.tabs.shown().contains(&id);
        if self.tabs.close(id) {
            self.destroy(id);
            self.seen.remove(&id);
            self.muted.remove(&id);
            if was_active {
                self.switched();
            } else if was_shown {
                self.show_active();
            }
            self.session_changed = true;
            self.ui_changed = true;
        }
    }

    fn search_url(&self) -> &'static str {
        address::SEARCH_ENGINES[self.settings.search as usize].2
    }

    pub(crate) fn navigate(&mut self, input: &str) {
        let Some(url) = address::resolve(input, self.search_url()) else { return };
        let id = self.tabs.active();
        if let Some(t) = self.tabs.get_mut(id) {
            t.url.clone_from(&url);
        }
        self.hold = false;
        self.notice.clear();
        self.session_changed = true;
        self.ui_changed = true;
        match self.views.get(&id).map(|v| v.ctrl.as_ref().map(|c| (c.1.clone(), v.shared.clone()))) {
            Some(Some((core, shared))) => {
                let (page, target) = (core.clone(), url.clone());
                let go = Box::new(move || unsafe {
                    let _ = page.Navigate(&HSTRING::from(target));
                });
                unsafe { page::inject(&core, &shared, &self.filtering, &url, Some(go)) };
            }
            // Страница ещё создаётся и возьмёт новый адрес из вкладки.
            Some(None) => {}
            None => self.create(id, None),
        }
        self.focus_page();
    }

    /// Идёт ли хоть одна загрузка, в том числе приватная и при выключенном списке загрузок.
    pub(crate) fn downloading(&self) -> bool {
        !self.running.is_empty() || self.views.values().any(|v| v.downloads > 0)
    }

    /// Адрес того, что действительно на экране. Пока у открытого сайтом окна страницы нет (или его вернули
    /// на about:blank), содержимое рисует открывший: чужой адрес над ним выдал бы подделку за настоящий сайт.
    pub(crate) fn shown_url(&self, id: TabId) -> &str {
        match self.tabs.get(id) {
            Some(t) if !t.url.is_empty() && self.views.get(&id).is_some_and(|v| v.blank) => "about:blank",
            Some(t) => &t.url,
            None => "",
        }
    }

    pub(crate) fn active_core(&self) -> Option<ICoreWebView2> {
        self.core_of(self.tabs.active())
    }

    pub(crate) fn core_of(&self, id: TabId) -> Option<ICoreWebView2> {
        self.views.get(&id)?.ctrl.as_ref().map(|c| c.1.clone())
    }

    pub(crate) fn command(&mut self, c: Command) {
        if c.module().is_some_and(|m| !self.settings.enabled(m)) {
            return;
        }
        match c {
            Command::New => {
                self.leave_active();
                self.tabs.open("", None, true);
                self.switched();
            }
            Command::NewPrivate => {
                self.leave_active();
                self.tabs.open_private("", None, true);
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
            Command::Group(n) => {
                if let Some(id) = self.tabs.groups().get(n).map(|g| g.id) {
                    self.switch_group(id);
                }
            }
            Command::NewGroup => self.new_group(),
            Command::Nth(n) => {
                let list: Vec<_> = self.tabs.visible().collect();
                // Alt+9 всегда последняя.
                if let Some(t) = if n == 8 { list.last() } else { list.get(n) } {
                    let id = t.id;
                    self.activate(id);
                }
            }
            Command::FocusAddress => self.focus_address(),
            Command::Reload => match self.views.get(&self.tabs.active()).and_then(|v| Some((v.ctrl.as_ref()?.1.clone(), v.shared.clone()))) {
                Some((core, shared)) => {
                    let page = core.clone();
                    let go = Box::new(move || unsafe {
                        let _ = page.Reload();
                    });
                    let url = shared.url.borrow().clone();
                    unsafe { page::inject(&core, &shared, &self.filtering, &url, Some(go)) };
                }
                None => self.switched(),
            },
            Command::Print => {
                if let Some(c) = self.active_core().and_then(|c| c.cast::<ICoreWebView2_16>().ok()) {
                    unsafe {
                        let _ = c.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER);
                    }
                }
            }
            Command::Settings => self.toggle_panel(PanelKind::Settings),
            Command::TabList => self.toggle_panel(PanelKind::Tabs),
            Command::Overview => self.toggle_panel(PanelKind::Overview),
            Command::Help => self.toggle_panel(PanelKind::Help),
            Command::Fill => self.fill_here(),
            Command::Downloads => self.toggle_panel(PanelKind::Downloads),
            Command::Search => self.toggle_panel(PanelKind::Search),
            Command::Bookmark => self.bookmark_page(),
            Command::Bookmarks => self.toggle_panel(PanelKind::Bookmarks),
            Command::History => self.toggle_panel(PanelKind::History),
            Command::Passwords => self.toggle_panel(PanelKind::Passwords),
            Command::Pin => self.pin_tab(self.tabs.active()),
            Command::Split => self.split_menu(),
            Command::HardReload => self.hard_reload(),
            Command::FullScreen => {
                self.full_key = !self.full_key;
                self.focus_page();
            }
            Command::DevTools => self.toggle_devtools(),
        }
    }

    /// Кнопка «Картинка в картинке»: вынести самое большое видео страницы в маленькое окно или вернуть.
    /// Просить это можно только «из нажатия», поэтому команда идёт через протокол DevTools самой странице.
    pub(crate) fn toggle_pip(&mut self) {
        let id = self.tabs.active();
        let Some((core, gen)) = self.views.get(&id).and_then(|v| Some((v.ctrl.as_ref()?.1.clone(), v.gen))) else { return };
        // В проверках окно скрыто: маленькое окно легло бы на чужой экран, поэтому только отмечаем видео.
        let act = if self.hidden { "v.dataset.miniwebPip = '1'; return 'test'" } else { "await v.requestPictureInPicture(); return 'on'" };
        let js = format!("(async () => {{ if (document.pictureInPictureElement) {{ await document.exitPictureInPicture(); return 'off' }} const v = [...document.querySelectorAll('video')].filter(v => v.videoWidth && !v.disablePictureInPicture).sort((a, b) => b.clientWidth * b.clientHeight - a.clientWidth * a.clientHeight)[0]; if (!v) return 'none'; {act} }})()");
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |code, result| {
            let answer = serde_json::from_str::<Value>(&result).ok().filter(|r| code.is_ok() && r.get("exceptionDetails").is_none());
            post(Msg::PipDone(id, gen, answer.and_then(|r| r["result"]["value"].as_str().map(str::to_string))));
            Ok(())
        }));
        let params = json!({ "expression": js, "awaitPromise": true, "returnByValue": true, "userGesture": true });
        if unsafe { core.CallDevToolsProtocolMethod(w!("Runtime.evaluate"), &HSTRING::from(params.to_string()), &handler) }.is_err() {
            self.flash("Не удалось вынести видео");
        }
    }

    fn pip_done(&mut self, id: TabId, gen: u32, answer: Option<String>) {
        let Some(v) = self.views.get_mut(&id).filter(|v| v.gen == gen) else { return };
        match answer.as_deref() {
            Some("none") => {
                v.video = false;
                self.flash("На странице уже нет видео");
            }
            Some(_) => {}
            None => self.flash("Сайт не разрешает вынести это видео"),
        }
        self.ui_changed = true;
    }

    /// Жёсткая перезагрузка: всё, что нужно этой странице, берётся из сети заново (и то, что она просит позже),
    /// кэш сайта (cache storage, service worker) удаляется. Кэш остальных сайтов не трогается, cookies и данные
    /// сайта остаются — вход не теряется.
    fn hard_reload(&mut self) {
        let view = self.views.get(&self.tabs.active()).and_then(|v| Some((v.ctrl.as_ref()?.1.clone(), v.shared.clone())));
        // Страницы нет (выгружена или упала): она и так загрузится заново.
        let Some((core, shared)) = view else { return self.switched() };
        let url = shared.url.borrow().clone();
        let filtering = self.filtering.clone();
        let page = core.clone();
        let reload: Box<dyn FnOnce()> = Box::new(move || {
            let target = page.clone();
            let go = Box::new(move || devtools_call(&target, "Page.reload", json!({ "ignoreCache": true }), Box::new(|| {})));
            unsafe { page::inject(&page, &shared, &filtering, &url, Some(go)) };
        });
        let origin = miniweb_core::passwords::origin(self.shown_url(self.tabs.active()));
        let page = core.clone();
        // Кэш выключается только этой странице; обратно его включает следующий переход (`page.rs`).
        let nocache = self.views.get(&self.tabs.active()).map(|v| v.shared.clone());
        let http: Box<dyn FnOnce()> = Box::new(move || {
            if let Some(shared) = nocache {
                shared.fresh.set(1);
            }
            let target = page.clone();
            let off = Box::new(move || devtools_call(&target, "Network.setCacheDisabled", json!({ "cacheDisabled": true }), reload));
            devtools_call(&page, "Network.enable", json!({}), off);
        });
        match origin {
            Some(origin) => devtools_call(&core, "Storage.clearDataForOrigin", json!({ "origin": origin, "storageTypes": "cache_storage,service_workers" }), http),
            None => http(),
        }
        self.flash("Страница загружается заново, мимо кэша");
    }

    pub(crate) fn reset_zoom(&self) -> windows::core::Result<()> {
        match self.views.get(&self.tabs.active()).and_then(|v| v.ctrl.as_ref()) {
            Some((c, _)) => unsafe { c.SetZoomFactor(1.0) },
            None => Ok(()),
        }
    }

    /// Скрытое окно проверок не берёт клавиатуру: иначе она уходит у того, кто сейчас работает.
    pub(crate) fn take_focus(&self, ctrl: &ICoreWebView2Controller) {
        if !self.hidden {
            unsafe {
                let _ = ctrl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
    }

    pub(crate) fn focus_page(&mut self) {
        // Открытый список вкладок держит фокус: закрытие вкладки из него не должно его прятать.
        if self.list_open() {
            return;
        }
        // Без страницы фокус берёт панель, иначе горячие клавиши не работают.
        let page = self.views.get(&self.tabs.active()).and_then(|v| v.ctrl.as_ref()).map(|c| &c.0);
        if let Some(c) = page.or(self.ui.as_ref()) {
            self.take_focus(c);
        }
    }

    pub(crate) fn focus_address(&mut self) {
        let Some(ui) = self.ui.clone().filter(|_| self.ui_ready) else { return };
        // Сначала состояние, чтобы в поле уже был адрес этой вкладки.
        self.ui_changed = true;
        self.flush_ui();
        unsafe {
            self.take_focus(&ui);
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
        // Только текущая группа: о вкладках остальных интерфейсу знать незачем.
        let tabs: Vec<Value> = self
            .tabs
            .visible()
            .map(|t| {
                let v = self.views.get(&t.id);
                let state = match v.map(|v| v.state) {
                    Some(State::Live) => "live",
                    Some(State::Sleeping) => "sleeping",
                    _ => "unloaded",
                };
                json!({ "id": t.id, "title": t.title, "url": self.shown_url(t.id), "icon": icons::key(&t.icon), "state": state, "loading": v.is_some_and(|v| v.loading), "private": t.private, "split": self.tabs.split_of(t.id).is_some(), "sound": self.sound(t.id), "pinned": t.pinned })
            })
            .collect();
        let view = self.views.get(&active);
        let tab = self.tabs.get(active);
        self.shown_blocked = view.map_or(0, |v| v.shared.blocked.get());
        let url = self.shown_url(active);
        let protected = host_of(url).map(|h| self.filtering.borrow().policy.level(&h) != Level::Off);
        let mut state = json!({
            "tabs": tabs,
            "active": active,
            "private": self.tabs.is_private(active),
            "bookmarked": self.is_bookmarked(url),
            "back": view.is_some_and(|v| v.back),
            "forward": view.is_some_and(|v| v.forward),
            "zoom": view.map_or(100, |v| v.zoom),
            "blocked": self.shown_blocked,
            "protected": protected,
            "notice": self.notice,
            "tabsAt": self.settings.tabs.name(),
            "theme": self.settings.theme.name(),
            "dialLayout": self.settings.dial_layout.name(),
            "overviewLayout": self.settings.overview_layout.name(),
            "fx": { "on": self.settings.effects == Effects::On, "glass": self.settings.glass.0, "sheen": self.settings.sheen.0, "speed": self.settings.speed.name(), "blur": self.settings.blur.0, "sat": self.settings.sat.0, "rim": self.settings.rim.0, "shadow": self.settings.shadow.0 },
            "style": self.settings.style.name(),
            "iconSet": self.settings.icon_set.name(),
            "narrow": self.narrow,
            "panelWidth": self.side_width(),
            "panelWide": self.settings.panel_wide == Wide::On,
            "tabsCompact": self.settings.tabs_compact == Wide::On,
            "narrowMode": self.settings.narrow.name(),
            "touch": self.settings.touch == Touch::On,
            "frame": self.settings.frame.name(),
            "maximized": self.maximized,
            "tabsWidth": self.settings.tabs_width.0,
            "keys": self.keys_offered(url),
            "offer": self.offer_state(),
            "ask": self.permission_state(),
            "update": self.update_state(),
            "panel": self.panel.map(PanelKind::name),
            "off": MODULES.iter().filter(|m| !self.settings.enabled(m.0)).map(|m| m.1).collect::<Vec<_>>(),
            "bar": self.settings.bar.name(),
            "awake": self.kept_awake(active),
            "pinned": self.pinned(url),
            "groups": self.tabs.groups().iter().map(|g| json!([g.id, g.name])).collect::<Vec<_>>(),
            "group": self.tabs.current(),
            "split": self.split_state(),
            "inspecting": self.inspected(active),
            "video": view.is_some_and(|v| v.video),
            "pip": view.is_some_and(|v| v.pip),
        });
        self.look.state(&mut state);
        self.subs_state(&mut state, self.panel == Some(PanelKind::Subscriptions));
        // Отдельно: в одном `json!` больше полей компилятор уже не разворачивает.
        state["uiScale"] = json!(self.settings.ui_scale.name());
        state["scale"] = json!(self.scale_pct());
        state["noShorts"] = json!(self.settings.no_shorts == miniweb_core::settings::NoShorts::On);
        // Плитки нужны только пустой вкладке.
        let tiles = if self.dial_shown() { self.storage.tiles().unwrap_or_default() } else { Vec::new() };
        state["dial"] = if self.dial_shown() {
            tiles.iter().map(|t| json!({ "url": t.url, "title": t.title, "icon": icons::key(&t.icon) })).collect()
        } else {
            Value::Null
        };
        let title = tab.map(|t| t.title.as_str()).filter(|t| !t.is_empty());
        unsafe {
            if let Some(core) = self.ui.as_ref().and_then(|u| u.CoreWebView2().ok()) {
                let used = self.tabs.visible().map(|t| t.icon.as_str()).chain(tiles.iter().map(|t| t.icon.as_str()));
                state["icons"] = icons::fresh(used, &mut self.strip_icons);
                let _ = core.PostWebMessageAsJson(&HSTRING::from(state.to_string()));
            }
            let mark = if self.tabs.is_private(active) { " (приватно)" } else { "" };
            let _ = SetWindowTextW(self.main, &HSTRING::from(title.map_or(format!("miniweb{mark}"), |t| format!("{t} — miniweb{mark}"))));
        }
        crate::page::set_menu(self.settings.search, self.settings.translate);
        self.post_side(state);
    }

    /// Сайты меняют адрес на ходу (карта, прокрутка, фильтры): в историю попадает тот, что постоял.
    fn settled_visits(&mut self) {
        let due: Vec<(TabId, String)> = self
            .views
            .iter_mut()
            .filter_map(|(&id, v)| v.pending_visit.take_if(|p| p.0.elapsed() >= SETTLE).map(|p| (id, p.1)))
            .collect();
        for (id, url) in due {
            if let Some(t) = self.tabs.get(id) {
                self.remember_visit(&url, &t.title);
            }
        }
    }

    fn tick(&mut self) {
        self.ticks += 1;
        // Первая проверка каналов — когда браузер уже открылся и осмотрелся.
        if self.ticks % 3600 == 3 {
            self.subs_daily();
        }
        self.subs_finish();
        self.write_titles(false);
        if self.ticks % 10 == 2 {
            self.warm_side();
        }
        self.settled_visits();
        if self.secrets.expire() {
            self.ui_changed = true;
        }
        if self.secrets.stale_notice().is_some_and(|text| text == self.notice) {
            self.notice.clear();
            self.ui_changed = true;
        }
        // Ход загрузок виден, пока открыт их список.
        if self.panel == Some(PanelKind::Downloads) && !self.running.is_empty() {
            self.ui_changed = true;
        }
        if self.views.get(&self.tabs.active()).is_some_and(|v| v.shared.blocked.get() != self.shown_blocked) {
            self.ui_changed = true;
        }
        if self.session_changed || (self.titles_changed && self.ticks % 10 == 0) {
            // Не чаще раза в секунду; при ошибке повторим на следующем такте.
            match self.storage.save_session(&self.tabs) {
                Ok(()) => (self.session_changed, self.titles_changed) = (false, false),
                Err(e) => {
                    let notice = format!("Сессия не сохраняется: {e}");
                    // Повторяется каждую секунду: в журнал — один раз.
                    if self.notice != notice {
                        journal::note(&notice);
                    }
                    self.notice = notice;
                    self.ui_changed = true;
                }
            }
        }
        if self.building.as_ref().is_some_and(|b| b.is_finished()) {
            self.finish_build();
        }
        if self.panel == Some(PanelKind::Blocker) && self.filtering.borrow().log_version != self.shown_log {
            self.ui_changed = true;
        }
        // Списки обновляются тихо: через минуту после запуска и раз в час проверяем возраст.
        if !self.hidden && self.settings.auto_update == Switch::On && self.ticks % 3600 == 60 && filtering::stale(&self.data_dir, &self.loaded_lists) {
            self.rebuild(true);
        }
        self.video_tick();
        self.devtools_tick();
        self.sync_tick(self.ticks);
        self.update_tick(self.ticks);
        if self.ticks % 10 == 0 {
            self.manage_memory();
        }
    }

    /// Сайт вкладки, которую просили не усыплять (мессенджер, почта).
    pub(crate) fn kept_awake(&self, id: TabId) -> bool {
        self.tabs.get(id).and_then(|t| host_of(&t.url)).is_some_and(|h| self.storage.setting(&format!("awake:{h}")).ok().flatten().as_deref() == Some("1"))
    }

    fn manage_memory(&mut self) {
        let shown = self.tabs.shown();
        for &id in &shown {
            self.seen.insert(id, Instant::now());
        }
        // Скрытые группы живут по своим правилам: выгружаются, как только отпустит причина их держать.
        let away: Vec<TabId> = self.views.keys().copied().filter(|&id| self.tabs.is_away(id)).collect();
        for &id in &away {
            self.leave(id);
        }
        let tabs: Vec<Candidate> = self
            .views
            .iter()
            .filter(|(id, _)| !away.contains(id))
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
                    busy: shown.contains(&id) || self.tabs.is_pinned(id) || self.inspected(id) || v.ctrl.is_none() || v.loading || v.downloads > 0 || audio.as_bool() || self.kept_awake(id) || v.dirty_form && v.state == State::Sleeping,
                }
            })
            .collect();
        for action in lifecycle::plan(&tabs, self.limits.chosen(self.settings.sleep_after), memory().is_some_and(|m| m.dwMemoryLoad >= TIGHT_PERCENT)) {
            let (id, unload) = match action {
                Action::Sleep(id) => (id, false),
                Action::Unload(id) => (id, true),
            };
            let Some(v) = self.views.get(&id) else { continue };
            match (v.state, unload) {
                // Приватную не выгружаем: вместе с ней пропали бы вход на сайт и путь «назад».
                (State::Sleeping, true) if !v.dirty_form && !v.shared.private.get() => {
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
        // Редакторы писем и сообщений — не поля ввода, а редактируемые блоки: непустой тоже черновик.
        let js = w!("[...document.querySelectorAll('input,textarea')].some(e => !['hidden','submit','button','checkbox','radio','image','reset'].includes(e.type) && e.value !== e.defaultValue) || document.designMode === 'on' || [...document.querySelectorAll('[contenteditable]:not([contenteditable=false])')].some(e => e.textContent.trim() !== '')");
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_, result| {
            post(Msg::FormChecked(id, gen, result == "true"));
            Ok(())
        }));
        unsafe {
            let _ = core.ExecuteScript(js, &handler);
        }
    }

    fn sleep(&mut self, id: TabId, gen: u32, dirty: bool) {
        // Показанные и открытые в инструментах разработчика не засыпают.
        if self.tabs.shown().contains(&id) || self.inspected(id) {
            return;
        }
        let away = self.tabs.is_away(id);
        let keep = away && self.must_stay(id);
        let Some(v) = self.views.get_mut(&id).filter(|v| v.gen == gen && v.state == State::Live) else { return };
        v.dirty_form = dirty;
        if keep {
            return;
        }
        // В скрытой группе без набранного страница не нужна вовсе.
        if away && !dirty && !v.shared.private.get() {
            self.destroy(id);
            self.ui_changed = true;
            return;
        }
        let Some((ctrl, core)) = &v.ctrl else { return };
        unsafe {
            let _ = ctrl.SetIsVisible(false);
            set_memory_low(core, true);
            if let Ok(c) = core.cast::<ICoreWebView2_3>() {
                let _ = c.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(move |code, done| {
                    post(Msg::Suspended(id, gen, code.is_ok() && done));
                    Ok(())
                })));
            }
        }
        v.state = State::Sleeping;
        self.ui_changed = true;
    }

    pub fn save_on_exit(&mut self) {
        self.leave_fullscreen();
        self.write_titles(true);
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

/// Команда протокола DevTools самой странице (порт при этом не открывается). `then` — после ответа, любого.
pub(crate) fn devtools_call(core: &ICoreWebView2, method: &str, params: Value, then: Box<dyn FnOnce()>) {
    let then = Rc::new(std::cell::Cell::new(Some(then)));
    let after = then.clone();
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, _| {
        if let Some(then) = after.take() {
            then();
        }
        Ok(())
    }));
    if unsafe { core.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params.to_string()), &handler) }.is_err() {
        if let Some(then) = then.take() {
            then();
        }
    }
}

/// Прячет элементы отдельной таблицей стилей: её не запрещает CSP сайта.
fn hide(core: &ICoreWebView2, selectors: &[String]) {
    if selectors.is_empty() {
        return;
    }
    let js = format!(
        "(() => {{ const s = new CSSStyleSheet(); for (const x of {}) {{ try {{ s.insertRule(x + '{{display:none!important}}', s.cssRules.length) }} catch {{}} }} document.adoptedStyleSheets = [...document.adoptedStyleSheets, s] }})()",
        json!(selectors)
    );
    unsafe {
        let _ = core.ExecuteScript(&HSTRING::from(js), &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))));
    }
}

/// Адрес извне занимает пустую активную вкладку или открывается в новой.
fn open_external(tabs: &mut Tabs, url: &str) {
    match tabs.get_mut(tabs.active()) {
        // Ссылка извне в приватную не попадает.
        Some(t) if t.url.is_empty() && !t.private => t.url = url.to_string(),
        _ => {
            tabs.open(url, None, true);
        }
    }
}

/// Только для проверки значка звука: движок молчит всегда. С ключом `--mute-audio` он не сообщает, что вкладка играет,
/// а без него тест не должен быть слышен.
fn silent() -> bool {
    std::env::var_os("MINIWEB_SILENT").is_some()
}

/// `report`: в проверках (окно скрыто) страница получает то, что ответил сам WebView2.
pub(crate) unsafe fn set_muted(core: &ICoreWebView2, muted: bool, report: bool) {
    let Ok(c) = core.cast::<ICoreWebView2_8>() else { return };
    let silent = report && silent();
    let _ = c.SetIsMuted(muted || silent);
    if report {
        let mut now = BOOL::default();
        if c.IsMuted(&mut now).is_ok() {
            // При вечной немоте движка странице сообщается то, что решила программа.
            let js = HSTRING::from(format!("window.__muted = {}", if silent { muted } else { now.as_bool() }));
            let _ = core.ExecuteScript(&js, &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))));
        }
    }
}

unsafe fn set_memory_low(core: &ICoreWebView2, low: bool) {
    if let Ok(c) = core.cast::<ICoreWebView2_19>() {
        let level = if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
        let _ = c.SetMemoryUsageTargetLevel(level);
    }
}
