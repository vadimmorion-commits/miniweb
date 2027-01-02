//! Команды интерфейса и боковая панель: настройки и блокировщик.
use crate::picker::Folder;
use crate::app::{App, Command, From, Msg};
use crate::filtering;
use crate::post;
use miniweb_core::address::host_of;
use miniweb_core::blocker::{Level, Rules, LISTS, RULES_LIMIT};
use miniweb_core::policy::site_key;
use miniweb_core::settings::{Touch, Module, Switch, TabsAt, MODULES, Wide};
use miniweb_core::tabs::TabId;
use serde_json::{json, Value};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{w, Interface, HSTRING};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Ширина боковой панели в CSS-пикселях; столько же оставляет под неё верхняя панель.
const SIDE_WIDTH: i32 = 264;
const SIDE_KEPT_MS: u32 = 120_000;
const TABS_WIDTH: i32 = 300;
/// Список одними значками.
const TABS_COMPACT: i32 = 48;
const SEARCH_WIDTH: i32 = 620;
const SEARCH_HEIGHT: i32 = 440;

#[derive(Clone, Copy, PartialEq)]
pub enum PanelKind {
    Settings,
    Blocker,
    /// Список вкладок, выезжающий поверх страницы.
    Tabs,
    Passwords,
    Search,
    Bookmarks,
    History,
    Downloads,
    Subscriptions,
    /// Вкладки плитками поверх страницы.
    Overview,
    /// Справка на всю страницу.
    Help,
}

impl PanelKind {
    pub fn module(self) -> Option<Module> {
        match self {
            PanelKind::Passwords => Some(Module::Passwords),
            PanelKind::History => Some(Module::History),
            PanelKind::Downloads => Some(Module::Downloads),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            PanelKind::Settings => "settings",
            PanelKind::Blocker => "blocker",
            PanelKind::Tabs => "tabs",
            PanelKind::Passwords => "passwords",
            PanelKind::Search => "search",
            PanelKind::Bookmarks => "bookmarks",
            PanelKind::History => "history",
            PanelKind::Downloads => "downloads",
            PanelKind::Subscriptions => "subs",
            PanelKind::Overview => "overview",
            PanelKind::Help => "help",
        }
    }
}

/// Отдельный WebView боковой панели. Уничтожается при закрытии, чтобы вернуть память.
pub struct Side {
    host: HWND,
    pub ctrl: Option<ICoreWebView2Controller>,
    gen: u32,
    ready: bool,
}

impl App {
    pub(crate) fn toggle_panel(&mut self, kind: PanelKind) {
        if kind.module().is_some_and(|m| !self.settings.enabled(m)) {
            return;
        }
        self.ui_changed = true;
        self.panel_hover = self.by_mouse;
        // Ушли из настроек — кнопки снова нажимаются, а не перетаскиваются.
        if self.panel == Some(PanelKind::Settings) {
            self.look.editing = false;
        }
        if self.panel == Some(kind) {
            self.panel = None;
            // Список вкладок открывают часто: заново создавать его долго и рвано. Пока вкладки
            // скрытые, любая закрытая панель снова становится этим списком.
            if kind == PanelKind::Tabs || self.settings.tabs == TabsAt::Hidden {
                self.park_side();
            } else {
                self.destroy_side();
            }
            self.focus_page();
            return;
        }
        self.panel = Some(kind);
        unsafe {
            let _ = KillTimer(Some(self.main), crate::SIDE_TIMER);
        }
        if self.side.is_none() {
            self.create_side();
            return;
        }
        self.layout();
        if let Some(c) = self.side.as_ref().and_then(|s| s.ctrl.as_ref()).filter(|_| !self.panel_hover) {
            self.take_focus(c);
        }
    }

    /// Заранее готовит спрятанный список, чтобы первое открытие у края не ждало новую страницу.
    pub(crate) fn warm_side(&mut self) {
        if self.settings.tabs == TabsAt::Hidden && self.side.is_none() && self.panel.is_none() && self.kids.is_none() {
            self.panel_hover = true;
            self.create_side();
        }
    }

    /// Убирает открытую панель: при скрытых вкладках оставляет её готовым списком, иначе отдаёт память.
    pub(crate) fn dismiss_panel(&mut self) {
        if self.panel.take().is_none() {
            return;
        }
        self.ui_changed = true;
        if self.settings.tabs == TabsAt::Hidden {
            self.park_side();
        } else {
            self.destroy_side();
        }
    }

    /// Прячет панель, но держит её готовой ещё две минуты, потом отдаёт память.
    fn park_side(&mut self) {
        self.secrets.dismiss();
        self.index = None;
        self.past = None;
        self.layout();
        // Пока вкладки скрытые, список — главный способ их видеть: держим всегда.
        if self.settings.tabs != TabsAt::Hidden {
            unsafe {
                SetTimer(Some(self.main), crate::SIDE_TIMER, SIDE_KEPT_MS, None);
            }
        }
    }

    pub(crate) fn drop_parked_side(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.main), crate::SIDE_TIMER);
        }
        if self.panel.is_none() {
            self.destroy_side();
        }
    }

    fn create_side(&mut self) {
        let Some(env) = self.env.clone() else { return };
        let style = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN;
        let Ok(host) = (unsafe { CreateWindowExW(Default::default(), w!("STATIC"), None, style, 0, 0, 0, 0, Some(self.main), None, None, None) }) else { return };
        self.generation += 1;
        let gen = self.generation;
        self.side = Some(Side { host, ctrl: None, gen, ready: false });
        self.layout();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |code, ctrl| {
            post(Msg::SideReady(gen, code.ok().and(ctrl)));
            Ok(())
        }));
        if unsafe { env.CreateCoreWebView2Controller(host, &handler) }.is_err() {
            post(Msg::SideReady(gen, None));
        }
    }

    pub(crate) fn side_ready(&mut self, gen: u32, ctrl: Option<ICoreWebView2Controller>) {
        let current = self.side.as_ref().is_some_and(|s| s.gen == gen);
        let ready = ctrl.filter(|c| current && unsafe { self.setup_view(c, From::Side) }.is_ok());
        match ready {
            Some(ctrl) => {
                self.side_background(&ctrl);
                // Открытое мышью и приготовленное заранее не отнимает клавиатуру у страницы.
                if !self.panel_hover && self.panel.is_some() {
                    self.take_focus(&ctrl);
                }
                if let Some(side) = &mut self.side {
                    side.ctrl = Some(ctrl);
                }
                self.layout();
            }
            None if current => {
                let asked = self.panel.take().is_some();
                self.destroy_side();
                if !asked {
                    return;
                }
                self.notice = "Не удалось открыть панель".into();
                self.ui_changed = true;
            }
            None => {}
        }
    }

    /// Пока страница панели не нарисована, виден этот фон: без него — белая вспышка в тёмной теме.
    fn side_background(&self, ctrl: &ICoreWebView2Controller) {
        let colors = if self.dark() { &self.look.palette.dark } else { &self.look.palette.light };
        let [r, g, b] = colors[miniweb_core::look::SURFACE];
        if let Ok(ctrl) = ctrl.cast::<ICoreWebView2Controller2>() {
            unsafe {
                let _ = ctrl.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: r, G: g, B: b });
            }
        }
    }

    pub(crate) fn repaint_side(&self) {
        if let Some(ctrl) = self.side.as_ref().and_then(|s| s.ctrl.as_ref()) {
            self.side_background(ctrl);
        }
    }

    pub(crate) fn destroy_side(&mut self) {
        self.secrets.dismiss();
        self.index = None;
        self.past = None;
        if let Some(side) = self.side.take() {
            unsafe {
                if let Some(c) = side.ctrl {
                    let _ = c.Close();
                }
                let _ = DestroyWindow(side.host);
            }
        }
    }

    /// Ширина панели справа, в точках без учёта масштаба.
    pub(crate) fn side_width(&self) -> i32 {
        // Крупнее масштаб — шире панель, чтобы подписи не теснились.
        let base = match (self.settings.touch, self.scale_pct()) {
            (Touch::On, 125) => 320,
            (Touch::On, _) => 296,
            (Touch::Off, 125) => 312,
            (Touch::Off, 115) => 288,
            _ => SIDE_WIDTH,
        };
        if self.settings.panel_wide == Wide::Off {
            return base;
        }
        (base * 3 / 2).min((self.window_width() * 6 / 10).max(base))
    }

    /// Ширина окна в точках без учёта масштаба Windows.
    fn window_width(&self) -> i32 {
        let dpi = unsafe { GetDpiForWindow(self.main) }.max(96) as i32;
        self.room().0.right * 96 / dpi
    }

    /// Действующий масштаб оболочки, в процентах.
    pub(crate) fn scale_pct(&self) -> i32 {
        self.settings.ui_scale.percent(self.settings.touch, self.window_width())
    }

    pub(crate) fn layout_side(&self, shown: bool) {
        let Some(side) = &self.side else { return };
        // Спрятанный список остаётся нарисованным, но за краем окна: вернуть его — один сдвиг без перерисовки.
        let kind = self.panel.unwrap_or(PanelKind::Tabs);
        let (all, page) = self.areas();
        let dpi = unsafe { GetDpiForWindow(self.main) }.max(96) as i32;
        let below = (page.bottom - page.top).max(0);
        // Список вкладок слева, поиск посередине, остальное справа.
        let (width, height) = match Some(kind) {
            Some(PanelKind::Tabs) if self.settings.tabs_compact == Wide::On => (TABS_COMPACT, below),
            Some(PanelKind::Tabs) => (TABS_WIDTH, below),
            // Обзор плитками и справка — на всю страницу.
            Some(PanelKind::Overview | PanelKind::Help) => (all.right, below),
            Some(PanelKind::Search) => (SEARCH_WIDTH, (SEARCH_HEIGHT * dpi / 96).min(below)),
            _ => (self.side_width(), below),
        };
        // В узком окне любая панель — на всю ширину.
        let width = if self.narrow && Some(kind) != Some(PanelKind::Search) { all.right } else { width };
        let width = (width * dpi / 96).min(all.right);
        let x = match Some(kind) {
            Some(PanelKind::Tabs | PanelKind::Overview | PanelKind::Help) => 0,
            Some(PanelKind::Search) => (all.right - width) / 2,
            _ if self.narrow => 0,
            _ => all.right - width,
        };
        // За краем и пока страница не загрузилась: пустое окно поверх сайта не показываем.
        let x = if self.panel.is_none() || !side.ready { -width } else { x };
        unsafe {
            if shown {
                let _ = SetWindowPos(side.host, Some(HWND_TOP), x, page.top, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
            if let Some(c) = &side.ctrl {
                if shown {
                    let _ = c.SetBounds(RECT { left: 0, top: 0, right: width, bottom: height });
                }
                let _ = c.SetIsVisible(shown);
            }
        }
    }

    /// Где боковая панель на экране.
    pub(crate) fn side_rect(&self) -> Option<RECT> {
        let mut r = RECT::default();
        unsafe { GetWindowRect(self.side.as_ref()?.host, &mut r) }.ok()?;
        Some(r)
    }

    /// Боковой панели нужно всё общее состояние и ещё списки, правила и журнал.
    pub(crate) fn post_side(&mut self, mut state: Value) {
        let Some(core) = self.side.as_ref().filter(|s| s.ready).and_then(|s| s.ctrl.as_ref()).and_then(|c| unsafe { c.CoreWebView2() }.ok()) else {
            return;
        };
        // Спрятанный список остаётся нарисованным и свежим, но настроек ему не нужно:
        // их сбор читает диск и спрашивает WebView2 при каждой смене заголовка.
        if self.panel.is_none() {
            state["panel"] = json!("tabs");
            state["parked"] = json!(true);
            state["icons"] = crate::icons::fresh(self.tabs.visible().map(|t| t.icon.as_str()), &mut self.side_icons);
            unsafe {
                let _ = core.PostWebMessageAsJson(&HSTRING::from(state.to_string()));
            }
            return;
        }
        let host = host_of(self.shown_url(self.tabs.active()));
        // До `borrow`: вызов WebView2 может впустить перехват запроса, а ему нужен тот же список.
        let download_dir = self.download_dir();
        let filtering = self.filtering.borrow();
        let rule = host.as_deref().and_then(|h| filtering.policy.rule_for(h));
        let log: Vec<Value> = match self.panel {
            Some(PanelKind::Blocker) => filtering.log.iter().rev().take(200).map(|e| json!([e.time, e.site, e.domain, e.kind, e.list])).collect(),
            _ => Vec::new(),
        };
        let lists: Vec<Value> = LISTS
            .iter()
            .enumerate()
            .map(|(i, l)| json!({ "id": l.id, "title": l.title, "on": self.settings.lists[i] == Switch::On, "date": filtering::updated_at(&self.data_dir, i) }))
            .collect();
        state["level"] = json!(self.settings.level.name());
        state["autoUpdate"] = json!(self.settings.auto_update == Switch::On);
        state["autofill"] = json!(self.settings.autofill.name() == "on");
        state["offerSave"] = json!(self.settings.offer_save == Switch::On);
        state["sleepAfter"] = json!(self.settings.sleep_after.name());
        // Что значит «как сейчас» на этом компьютере: минуты до сна и до выгрузки.
        state["sleepUsual"] = json!([self.limits.sleep_after.as_secs() / 60, self.limits.unload_after.as_secs() / 60]);
        state["videoResume"] = json!(self.settings.video_resume.name() == "on");
        state["journal"] = json!(crate::journal::path(&self.data_dir).is_file());
        state["backup"] = json!(self.backup_status);
        if let Some(places) = crate::install::Places::new().filter(|_| self.panel == Some(PanelKind::Settings)) {
            state["install"] = json!({ "here": places.running_installed(), "present": places.exe().is_file(), "status": self.install_status });
        }
        if self.panel == Some(PanelKind::Settings) {
            state["permissions"] = self.permission_list();
        }
        state["sync"] = self.sync_state();
        state["downloadDir"] = json!(download_dir);
        state["search"] = json!(self.settings.search.name());
        state["translate"] = json!(self.settings.translate.name());
        state["devtoolsAt"] = json!(self.settings.devtools.name());
        state["searches"] = json!(miniweb_core::address::SEARCH_ENGINES.iter().map(|e| (e.0, e.1)).collect::<Vec<_>>());
        state["modules"] = json!(MODULES.iter().map(|m| json!([m.1, m.2, self.settings.enabled(m.0)])).collect::<Vec<_>>());
        state["lists"] = json!(lists);
        state["status"] = json!(self.update_status);
        state["building"] = json!(self.building.is_some());
        state["rules"] = json!(self.custom_rules);
        state["site"] = json!(host.as_deref().map(site_key));
        state["siteRule"] = json!(rule.map(|(domain, level)| (domain, level.name())));
        state["paused"] = json!(host.as_deref().is_some_and(|h| filtering.policy.paused(h)));
        state["log"] = json!(log);
        self.shown_log = filtering.log_version;
        drop(filtering);
        if self.panel == Some(PanelKind::Passwords) {
            state["passwords"] = self.password_state();
        }
        if self.panel == Some(PanelKind::Downloads) {
            self.send_downloads();
        }
        // Текст справки — данные: его разбирают только для открытой справки.
        if self.panel == Some(PanelKind::Help) {
            state["help"] = serde_json::from_str(include_str!("help.json")).unwrap_or_default();
        }
        state["icons"] = crate::icons::fresh(self.tabs.visible().map(|t| t.icon.as_str()), &mut self.side_icons);
        unsafe {
            let _ = core.PostWebMessageAsJson(&HSTRING::from(state.to_string()));
        }
    }

    /// Разовое сообщение боковой панели: не входит в состояние.
    pub(crate) fn post_side_message(&self, message: Value) {
        let core = self.side.as_ref().filter(|s| s.ready).and_then(|s| s.ctrl.as_ref()).and_then(|c| unsafe { c.CoreWebView2() }.ok());
        if let Some(core) = core {
            unsafe {
                let _ = core.PostWebMessageAsJson(&HSTRING::from(message.to_string()));
            }
        }
    }

    /// Забирает разобранные списки, если поток закончил.
    pub(crate) fn finish_build(&mut self) {
        let Some(thread) = self.building.take() else { return };
        if let Ok((blocker, status)) = thread.join() {
            let mut filtering = self.filtering.borrow_mut();
            filtering.blocker = Some(blocker);
            filtering.version += 1;
            if !status.is_empty() {
                self.update_status = status;
            }
        }
        self.ui_changed = true;
        // Пока разбирали, настройки могли измениться.
        if filtering::wanted(&self.settings, &self.filtering.borrow().policy) != self.loaded_lists {
            self.rebuild(false);
        } else if std::mem::take(&mut self.reload_after_build) {
            self.command(Command::Reload);
        }
    }

    pub(crate) fn rebuild(&mut self, download: bool) {
        if self.building.is_some() {
            return;
        }
        let lists = filtering::wanted(&self.settings, &self.filtering.borrow().policy);
        self.loaded_lists.clone_from(&lists);
        let dir = self.data_dir.clone();
        if download {
            self.update_status = "Обновляю списки…".into();
        }
        self.building = Some(std::thread::spawn(move || {
            let status = if download { filtering::update(&dir, &lists) } else { String::new() };
            (filtering::load(&dir, &lists), status)
        }));
        self.ui_changed = true;
    }

    /// Защита изменилась: подгружаем нужные списки и перезагружаем страницу.
    /// То же без перезагрузки страницы: правка пришла с другого компьютера, человек может печатать.
    pub(crate) fn refresh_protection(&mut self) {
        let mut filtering = self.filtering.borrow_mut();
        filtering.policy.global = self.settings.level;
        filtering.version += 1;
        let stale = filtering::wanted(&self.settings, &filtering.policy) != self.loaded_lists;
        drop(filtering);
        if stale {
            self.rebuild(false);
        }
        self.ui_changed = true;
    }

    fn protection_changed(&mut self) {
        self.ui_changed = true;
        self.filtering.borrow_mut().version += 1;
        if filtering::wanted(&self.settings, &self.filtering.borrow().policy) == self.loaded_lists {
            self.command(Command::Reload);
        } else {
            self.reload_after_build = true;
            self.rebuild(false);
        }
    }

    pub(crate) fn set_setting(&mut self, key: &str, value: &str) {
        match self.settings.set(&self.storage, key, value) {
            Ok(true) => {
                self.filtering.borrow_mut().policy.global = self.settings.level;
                match key {
                    // Значки меняются вместе со стилем; потом набор можно выбрать отдельно.
                    "style" if self.settings.set(&self.storage, "icon_set", value).is_err() => self.notice = "Не удалось сохранить настройку".into(),
                    "theme" => self.apply_theme(),
                    "devtools" => self.devtools_moved_setting(),
                    "video_resume" => self.video_switched(),
                    // Ряд вкладок вернулся: спрятанный список больше не нужен.
                    "tabs" if self.panel.is_none() && self.side.is_some() => {
                        self.destroy_side();
                        self.apply_frame();
                        self.layout();
                    }
                    "frame" | "tabs" | "bar" | "narrow" | "touch" | "panel_wide" | "tabs_compact" | "ui_scale" => {
                        self.apply_frame();
                        self.layout();
                    }
                    "level" => self.protection_changed(),
                    "no_shorts" => {
                        self.filtering.borrow_mut().no_shorts = self.settings.no_shorts == miniweb_core::settings::NoShorts::On;
                        self.protection_changed();
                    }
                    // Открытые страницы получат или потеряют скрипт при следующей загрузке вкладки.
                    "mod_passwords" => self.passwords_switched(),
                    _ if LISTS.iter().any(|l| l.id == key) => self.protection_changed(),
                    _ => {}
                }
            }
            Ok(false) => {}
            Err(_) => self.notice = "Не удалось сохранить настройку".into(),
        }
        self.ui_changed = true;
    }

    /// Уровень для текущего сайта; `None` — как в настройках.
    fn set_site_level(&mut self, level: Option<Level>) {
        let Some(host) = self.tabs.get(self.tabs.active()).filter(|t| !t.private).and_then(|t| host_of(&t.url)) else { return };
        let domain = {
            let filtering = self.filtering.borrow();
            match (level, filtering.policy.rule_for(&host)) {
                // Убираем то правило, которое действует, даже если оно на родительском домене.
                (None, Some((domain, _))) => domain.to_string(),
                _ => site_key(&host).to_string(),
            }
        };
        if self.storage.set_site_level(&domain, level).is_err() {
            self.notice = "Не удалось сохранить настройку".into();
        }
        self.filtering.borrow_mut().policy.set(&domain, level);
        self.protection_changed();
    }

    fn set_rules(&mut self, rules: &str) {
        if rules.len() > RULES_LIMIT {
            self.update_status = "Свои правила: слишком много, не сохранено".into();
        } else if self.storage.set_setting("custom_rules", rules).is_err() {
            self.notice = "Не удалось сохранить настройку".into();
        } else {
            self.custom_rules = rules.to_string();
            let mut filtering = self.filtering.borrow_mut();
            filtering.mine = Rules::new(rules);
            filtering.version += 1;
            drop(filtering);
            self.command(Command::Reload);
        }
        self.ui_changed = true;
    }

    fn install(&mut self) {
        let Some(places) = crate::install::Places::new() else { return };
        self.install_status = match places.install() {
            Ok(()) => {
                places.open_default_apps();
                "Установлено: miniweb есть в меню «Пуск».".into()
            }
            Err(why) => why,
        };
        self.ui_changed = true;
    }

    /// Cookies, кэш и хранилища сайтов. Свои пароли, избранное и история остаются.
    fn clear_site_data(&mut self) {
        let profile = self.ui.as_ref().and_then(|u| unsafe { u.CoreWebView2().ok()?.cast::<ICoreWebView2_13>().ok()?.Profile().ok()?.cast::<ICoreWebView2Profile2>().ok() });
        let started = profile.is_some_and(|p| {
            let done = ClearBrowsingDataCompletedHandler::create(Box::new(|code| {
                post(Msg::DataCleared(code.is_ok()));
                Ok(())
            }));
            let kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE.0 | COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0);
            unsafe { p.ClearBrowsingData(kinds, &done) }.is_ok()
        });
        let _ = self.storage.clear_videos();
        if !started {
            self.flash("Не удалось очистить данные сайтов");
        }
    }

    pub(crate) fn from_ui(&mut self, from: From, v: &Value) {
        let id = v["id"].as_u64().unwrap_or(0) as TabId;
        let word = |key: &str| v[key].as_str().unwrap_or("");
        match word("cmd") {
            "ready" if from == From::Strip => {
                self.strip_icons.clear();
                self.ui_ready = true;
                self.ui_changed = true;
                if self.tabs.get(self.tabs.active()).is_some_and(|t| t.url.is_empty()) {
                    self.focus_address();
                }
            }
            "ready" => {
                if let Some(side) = &mut self.side {
                    side.ready = true;
                }
                self.side_icons.clear();
                self.ui_changed = true;
                self.layout();
            }
            "activate" => self.activate(id),
            "mute" => self.toggle_sound(id),
            "pip" if from == From::Strip => self.toggle_pip(),
            "moveTab" => {
                if self.tabs.move_to(id, v["to"].as_u64().unwrap_or(0) as usize) {
                    (self.session_changed, self.ui_changed) = (true, true);
                }
            }
            "tabMenu" => self.tab_menu(id),
            "group" => match word("action") {
                "switch" => self.switch_group(id),
                "add" => self.new_group(),
                "rename" => self.rename_group(id, word("name")),
                "remove" => self.remove_group(id, v["into"].as_u64().map(|g| g as u32)),
                "menu" => self.group_menu(id, from),
                "ask" => self.ask_group_name(id, from),
                _ => {}
            },
            "tabAction" => self.tab_action(id, word("action")),
            "split" if from == From::Strip => self.split_command(id, v),
            "downloadDir" if from == From::Side => self.set_download_dir(word("path")),
            "pickDownloads" if from == From::Side => self.pick_folder(Folder::Downloads, self.download_dir().unwrap_or_default()),
            "close" => self.close(id),
            "new" => self.command(Command::New),
            "newPrivate" => self.command(Command::NewPrivate),
            "edge" if from == From::Strip => unsafe { crate::edge_moved(self.main) },
            "moreMenu" if from == From::Strip => self.more_menu(v),
            "navigate" => self.navigate(word("text")),
            "reload" => self.command(Command::Reload),
            "hardReload" => self.command(Command::HardReload),
            "devtools" => self.command(Command::DevTools),
            "print" => self.command(Command::Print),
            "bookmark" => self.command(Command::Bookmark),
            cmd if cmd.starts_with("lib") => {
                if from == From::Side {
                    self.library_command(cmd, v);
                }
            }
            "focusPage" => self.focus_page(),
            "window" => self.window_button(word("action")),
            "testFullscreen" => self.pretend_fullscreen(v["on"].as_bool().unwrap_or(false)),
            // Так скрытая проверка «щёлкает» по странице: настоящего фокуса у неё нет.
            "testFocus" if self.hidden => post(Msg::PageFocused(id)),
            "panel" => match word("kind") {
                "settings" => self.toggle_panel(PanelKind::Settings),
                "blocker" => self.toggle_panel(PanelKind::Blocker),
                "subs" => self.toggle_panel(PanelKind::Subscriptions),
                "tabs" => self.toggle_panel(PanelKind::Tabs),
                "passwords" => self.toggle_panel(PanelKind::Passwords),
                "search" => self.toggle_panel(PanelKind::Search),
                "bookmarks" => self.toggle_panel(PanelKind::Bookmarks),
                "history" => self.toggle_panel(PanelKind::History),
                "downloads" => self.toggle_panel(PanelKind::Downloads),
                "overview" => self.toggle_panel(PanelKind::Overview),
                "help" => self.toggle_panel(PanelKind::Help),
                _ => {
                    if let Some(kind) = self.panel {
                        self.toggle_panel(kind);
                    }
                }
            },
            cmd if cmd.starts_with("dial") => {
                if from == From::Strip {
                    self.dial_command(cmd, v);
                }
            }
            "pin" => self.command(Command::Pin),
            // Ответ на «сохранить пароль?» приходит из верхней панели.
            "offer" if from == From::Strip => self.answer_offer(word("answer")),
            // И на «разрешить ли камеру?» отвечают только там.
            "permit" if from == From::Strip => self.permit(id as u32, word("answer")),
            cmd if cmd.starts_with("perm") => {
                if from == From::Side {
                    self.permissions_command(cmd, v);
                }
            }
            cmd if cmd.starts_with("pw") => {
                if from == From::Side {
                    self.password_command(cmd, v);
                }
            }
            "set" => self.set_setting(word("key"), word("value")),
            cmd if cmd.starts_with("sync") => {
                if from == From::Side {
                    self.sync_command(cmd, v);
                }
            }
            "viewEdit" | "toolbar" | "toolPlace" | "palette" | "themeImport" | "lookReset" => self.look_command(word("cmd"), v),
            "siteLevel" => self.set_site_level(Level::parse(word("level"))),
            "pause" => {
                if let Some(host) = self.tabs.get(self.tabs.active()).and_then(|t| host_of(&t.url)) {
                    self.filtering.borrow_mut().policy.pause(&host, v["on"].as_bool().unwrap_or(false));
                    self.protection_changed();
                }
            }
            "awake" => {
                if let Some(host) = self.tabs.get(self.tabs.active()).filter(|t| !t.private).and_then(|t| host_of(&t.url)) {
                    let value = if v["on"].as_bool().unwrap_or(false) { "1" } else { "0" };
                    if self.storage.set_setting(&format!("awake:{host}"), value).is_err() {
                        self.notice = "Не удалось сохранить настройку".into();
                    }
                    self.ui_changed = true;
                }
            }
            "clearData" if from == From::Side => self.clear_site_data(),
            "journal" if from == From::Side && !self.hidden => {
                let file = HSTRING::from(crate::journal::path(&self.data_dir).as_os_str());
                let notepad = HSTRING::from(crate::install::system_dir().join("notepad.exe").as_os_str());
                unsafe {
                    ShellExecuteW(None, w!("open"), &notepad, &HSTRING::from(format!("\"{file}\"")), None, SW_SHOWNORMAL);
                }
            }
            "bkSave" | "bkLoad" if from == From::Side => self.backup_command(word("cmd"), v),
            "appCheck" | "appApply" | "appRestart" if from == From::Side => self.update_command(word("cmd")),
            "install" if from == From::Side => self.install(),
            "defaultApp" if from == From::Side => {
                if let Some(places) = crate::install::Places::new() {
                    places.open_default_apps();
                }
            }
            "allow" => {
                let domain = word("domain");
                if !domain.is_empty() && domain.chars().all(|c| c.is_alphanumeric() || ".-_".contains(c)) {
                    let rules = format!("{}\n@@||{domain}^\n", self.custom_rules.trim_end());
                    self.set_rules(rules.trim_start());
                }
            }
            "rules" => self.set_rules(word("text")),
            "update" => self.rebuild(true),
            c @ ("subsFollow" | "subsCheck" | "subsRemove" | "subsKids" | "subsSeen" | "subsOpen") => self.subs_command(c, v),
            "kidsStart" => self.kids_start(v["password"].as_str().unwrap_or("")),
            "clearLog" => {
                let mut filtering = self.filtering.borrow_mut();
                filtering.log.clear();
                filtering.log_version += 1;
                drop(filtering);
                self.ui_changed = true;
            }
            "insets" => {
                // Размеры приходят в CSS-пикселях вместе с их масштабом.
                let scale = v["scale"].as_f64().filter(|s| (0.5..=8.0).contains(s)).unwrap_or(1.0);
                let side = |i: usize| (v["sides"][i].as_f64().unwrap_or(0.0).max(0.0) * scale).round() as i32;
                self.insets = Some([side(0), side(1), side(2), side(3)]);
                self.layout();
            }
            cmd => {
                let Some(core) = self.active_core() else { return };
                unsafe {
                    let _ = match cmd {
                        "back" => core.GoBack(),
                        "forward" => core.GoForward(),
                        "stop" => core.Stop(),
                        "zoomReset" => self.reset_zoom(),
                        _ => Ok(()),
                    };
                }
            }
        }
    }
}
