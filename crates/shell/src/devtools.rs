//! Инструменты разработчика. Встроить их в окно WebView2 не позволяет: он открывает только отдельное окно.
//! Поэтому это окно приставляется вплотную справа от страницы: ловим его появление, делаем его принадлежащим
//! нашему (всегда над ним, не над чужими, без кнопки на панели задач, сворачивается вместе), ставим на место,
//! двигаем вместе с главным, а страницу сужаем. Трогаются только окна процесса WebView2 этого браузера.
//! Отладочный порт не открывается.
use crate::app::{App, Msg};
use crate::panel::PanelKind;
use crate::post;
use miniweb_core::settings::DevtoolsAt;
use miniweb_core::tabs::TabId;
use std::cell::Cell;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Сколько ждать окна после просьбы открыть: в это время оно узнаётся сразу, ещё без заголовка.
const WAIT: Duration = Duration::from_secs(10);
/// Ширина в CSS-пикселях: уже этого окно DevTools не бывает, и странице оставляем не меньше.
const NARROWEST: i32 = 320;
const PAGE_LEFT: i32 = 240;

/// Где стоит приставленное окно относительно главного: отступы от его краёв, чтобы двигать, не дожидаясь разбора
/// очереди (во время перетаскивания и изменения размера главного окна).
#[derive(Clone, Copy)]
struct Docked {
    window: isize,
    width: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

thread_local! {
    static DOCKED: Cell<Option<Docked>> = const { Cell::new(None) };
}

fn handle(window: isize) -> HWND {
    HWND(window as _)
}

/// Переставляет приставленное окно вслед за главным. Зовётся прямо из обработчика окна.
pub fn follow(main: HWND) {
    let Some(d) = DOCKED.get() else { return };
    let window = handle(d.window);
    unsafe {
        let mut client = RECT::default();
        if GetClientRect(main, &mut client).is_err() || IsIconic(main).as_bool() {
            return;
        }
        let mut corner = POINT { x: client.right - d.right - d.width, y: d.top };
        if !ClientToScreen(main, &mut corner).as_bool() {
            return;
        }
        // У окна невидимые поля для изменения размера: видимый край должен встать вплотную к странице.
        let (mut outer, mut seen) = (RECT::default(), RECT::default());
        let _ = GetWindowRect(window, &mut outer);
        if DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, &mut seen as *mut _ as _, std::mem::size_of::<RECT>() as u32).is_err() || seen.right <= seen.left {
            seen = outer;
        }
        let (left, top) = ((seen.left - outer.left).clamp(0, 32), (seen.top - outer.top).clamp(0, 32));
        let (right, bottom) = ((outer.right - seen.right).clamp(0, 32), (outer.bottom - seen.bottom).clamp(0, 32));
        let height = client.bottom - d.bottom - d.top;
        let _ = SetWindowPos(window, None, corner.x - left, corner.y - top, d.width + left + right, height + top + bottom, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    }
}

struct Window {
    tab: TabId,
    window: isize,
}

#[derive(Default)]
pub struct Devtools {
    windows: Vec<Window>,
    /// Для какой вкладки ждём окно и до какого времени.
    wanted: Option<(TabId, Instant)>,
    /// Окна WebView2, бывшие до просьбы открыть.
    before: HashSet<isize>,
    /// Процесс движка, за окнами которого следим.
    process: u32,
    hook: Option<(HWINEVENTHOOK, HWINEVENTHOOK)>,
}

unsafe extern "system" fn event(_: HWINEVENTHOOK, event: u32, window: HWND, object: i32, child: i32, _: u32, _: u32) {
    let ours = matches!(event, EVENT_OBJECT_CREATE | EVENT_OBJECT_DESTROY | EVENT_OBJECT_SHOW | EVENT_OBJECT_NAMECHANGE | EVENT_SYSTEM_MOVESIZEEND);
    if ours && object == OBJID_WINDOW.0 && child == 0 && !window.is_invalid() {
        post(Msg::DevtoolsWindow(event, window.0 as isize));
    }
}

/// Все окна верхнего уровня одного процесса.
fn windows_of(process: u32) -> Vec<isize> {
    unsafe extern "system" fn each(window: HWND, l: LPARAM) -> BOOL {
        let (process, found) = &mut *(l.0 as *mut (u32, Vec<isize>));
        let mut owner = 0;
        GetWindowThreadProcessId(window, Some(&mut owner));
        if owner == *process {
            found.push(window.0 as isize);
        }
        true.into()
    }
    let mut data = (process, Vec::new());
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut data as *mut _ as isize));
    }
    data.1
}

fn title(window: isize) -> String {
    let mut text = [0u16; 16];
    let n = unsafe { GetWindowTextW(handle(window), &mut text) }.max(0) as usize;
    String::from_utf16_lossy(&text[..n])
}

/// Обычное окно с заголовком от движка: из всех окон WebView2 такими бывают только DevTools
/// (свои окна сайтов мы открываем вкладками).
fn framed(window: isize) -> bool {
    let window = handle(window);
    let mut class = [0u16; 32];
    unsafe {
        let n = GetClassNameW(window, &mut class).max(0) as usize;
        String::from_utf16_lossy(&class[..n]) == "Chrome_WidgetWin_1" && GetAncestor(window, GA_ROOT) == window && GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0
    }
}

impl App {
    fn docked_mode(&self) -> bool {
        self.settings.devtools == DevtoolsAt::Right
    }

    pub(crate) fn inspected(&self, id: TabId) -> bool {
        self.devtools.windows.iter().any(|w| w.tab == id)
    }

    /// F12, Ctrl+Shift+I и кнопка: открыть для активной вкладки или закрыть.
    pub(crate) fn toggle_devtools(&mut self) {
        let id = self.tabs.active();
        if let Some(w) = self.devtools.windows.iter().find(|w| w.tab == id) {
            unsafe {
                let _ = PostMessageW(Some(handle(w.window)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return;
        }
        let Some(core) = self.active_core() else { return self.flash("Сначала откройте сайт") };
        // Скрытые проверки не открывают окон: оно показалось бы на экране.
        if self.hidden {
            return;
        }
        self.devtools.before = windows_of(self.devtools.process).into_iter().collect();
        self.devtools.wanted = Some((id, Instant::now() + WAIT));
        unsafe {
            let _ = core.OpenDevToolsWindow();
        }
    }

    /// Следим за окнами движка всё время: DevTools открывают не только нашей кнопкой, но и «Проверить» в меню
    /// страницы, а F12 движок иногда разбирает сам. Отбор событий дешёвый.
    pub(crate) fn watch_devtools(&mut self, core: &ICoreWebView2) {
        let mut process = 0;
        if unsafe { core.BrowserProcessId(&mut process) }.is_err() || process == 0 || self.devtools.process == process {
            return;
        }
        if let Some((a, b)) = self.devtools.hook.take() {
            unsafe {
                let _ = UnhookWinEvent(a);
                let _ = UnhookWinEvent(b);
            }
        }
        self.devtools.process = process;
        let set = |from, to| unsafe { SetWinEventHook(from, to, None, Some(event), process, 0, WINEVENT_OUTOFCONTEXT) };
        self.devtools.hook = Some((set(EVENT_OBJECT_CREATE, EVENT_OBJECT_NAMECHANGE), set(EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND)));
    }

    pub(crate) fn devtools_event(&mut self, event: u32, window: isize) {
        let known = self.devtools.windows.iter().any(|w| w.window == window);
        if event == EVENT_OBJECT_DESTROY {
            if known {
                self.devtools.windows.retain(|w| w.window != window);
                self.devtools_changed();
            }
            return;
        }
        if event == EVENT_SYSTEM_MOVESIZEEND {
            if known && self.docked_mode() {
                self.devtools_resized(window);
            }
            return;
        }
        if known {
            // Показавшись, движок мог поставить окно по-своему: возвращаем.
            follow(self.main);
            return;
        }
        self.adopt_devtools(window);
    }

    /// Берёт новое окно DevTools: за той вкладкой, для которой просили, иначе за активной.
    fn adopt_devtools(&mut self, window: isize) {
        if !framed(window) {
            return;
        }
        let wanted = self.devtools.wanted.filter(|w| Instant::now() <= w.1).map(|w| w.0);
        // Только что попрошенное узнаём по самому появлению, остальные — по заголовку.
        let ours = wanted.is_some() && !self.devtools.before.contains(&window) || title(window).starts_with("DevTools");
        let tab = wanted.unwrap_or(self.tabs.active());
        if !ours || !self.has_view(tab) {
            return;
        }
        self.devtools.wanted = None;
        self.devtools.windows.push(Window { tab, window });
        if self.docked_mode() {
            self.own_devtools(window, true);
        }
        self.devtools_changed();
    }

    /// Делает окно принадлежащим главному (или снова самостоятельным).
    fn own_devtools(&self, window: isize, owned: bool) {
        let window = handle(window);
        unsafe {
            let shown = IsWindowVisible(window).as_bool();
            // Уже показанное прячем на миг: иначе его кнопка осталась бы на панели задач.
            if shown {
                let _ = ShowWindow(window, SW_HIDE);
            }
            SetWindowLongPtrW(window, GWLP_HWNDPARENT, if owned { self.main.0 as isize } else { 0 });
            if owned && IsZoomed(window).as_bool() {
                let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            }
            if shown {
                let _ = ShowWindow(window, SW_SHOWNA);
            }
        }
    }

    fn devtools_changed(&mut self) {
        self.ui_changed = true;
        self.layout();
    }

    /// Выбрали в настройках «справа» или «отдельным окном»: открытые переезжают сразу.
    pub(crate) fn devtools_moved_setting(&mut self) {
        let docked = self.docked_mode();
        for w in &self.devtools.windows {
            self.own_devtools(w.window, docked);
            if !docked {
                unsafe {
                    let _ = ShowWindow(handle(w.window), SW_SHOWNA);
                }
            }
        }
        self.devtools_changed();
    }

    /// Человек потянул край окна DevTools: запоминаем ширину и возвращаем окно на место.
    fn devtools_resized(&mut self, window: isize) {
        let mut seen = RECT::default();
        let size = std::mem::size_of::<RECT>() as u32;
        if unsafe { DwmGetWindowAttribute(handle(window), DWMWA_EXTENDED_FRAME_BOUNDS, &mut seen as *mut _ as _, size) }.is_ok() {
            let width = (seen.right - seen.left) * 96 / self.dpi();
            let _ = self.storage.set_setting("devtools_width", &width.to_string());
        }
        self.layout();
    }

    fn dpi(&self) -> i32 {
        unsafe { GetDpiForWindow(self.main) }.max(96) as i32
    }

    /// Окно, которое сейчас должно стоять справа: у активной вкладки, иначе у другой показанной части.
    /// Под списком вкладок, поиском и обзором, и на весь экран его не видно.
    pub(crate) fn displayed_devtools(&self) -> Option<isize> {
        if !self.docked_mode() || self.is_fullscreen() || matches!(self.panel, Some(PanelKind::Tabs | PanelKind::Search | PanelKind::Overview)) {
            return None;
        }
        let of = |tab: TabId| self.devtools.windows.iter().find(|w| w.tab == tab).map(|w| w.window);
        of(self.tabs.active()).or_else(|| self.tabs.shown().into_iter().find_map(of))
    }

    /// Сколько места справа от страницы (из `width`) занимают инструменты разработчика.
    pub(crate) fn devtools_width(&self, width: i32) -> i32 {
        if self.displayed_devtools().is_none() {
            return 0;
        }
        let dpi = self.dpi();
        let saved = self.storage.setting("devtools_width").ok().flatten().and_then(|w| w.parse::<i32>().ok());
        let wanted = saved.map_or(width * 2 / 5, |w| w * dpi / 96);
        wanted.max(NARROWEST * dpi / 96).min(width - PAGE_LEFT * dpi / 96).max(0)
    }

    /// Ставит окна по местам: нужное — рядом со страницей, остальные прячет.
    pub(crate) fn place_devtools(&self, shown: bool) {
        if !self.docked_mode() {
            DOCKED.set(None);
            return;
        }
        let active = self.displayed_devtools();
        // Свёрнутое главное окно прячет принадлежащие ему не всегда: прячем сами.
        if !shown {
            for w in &self.devtools.windows {
                unsafe {
                    if IsWindowVisible(handle(w.window)).as_bool() {
                        let _ = ShowWindow(handle(w.window), SW_HIDE);
                    }
                }
            }
            return;
        }
        let docked = active.map(|window| {
            let (all, page) = self.room();
            Docked { window, width: self.devtools_width(page.right - page.left), top: page.top, right: all.right - page.right, bottom: all.bottom - page.bottom }
        });
        DOCKED.set(docked);
        follow(self.main);
        for w in &self.devtools.windows {
            let show = active == Some(w.window);
            unsafe {
                if IsWindowVisible(handle(w.window)).as_bool() != show {
                    let _ = ShowWindow(handle(w.window), if show { SW_SHOWNA } else { SW_HIDE });
                }
            }
        }
    }

    pub(crate) fn drop_devtools(&mut self, tab: TabId) {
        // Само окно закрывается вместе со страницей.
        self.devtools.windows.retain(|w| w.tab != tab);
    }

    /// Раз в секунду: пропавшие окна и пропущенные события.
    pub(crate) fn devtools_tick(&mut self) {
        let count = self.devtools.windows.len();
        self.devtools.windows.retain(|w| unsafe { IsWindow(Some(handle(w.window))) }.as_bool());
        if self.devtools.windows.len() != count {
            self.devtools_changed();
        }
        if self.devtools.wanted.is_some_and(|w| Instant::now() <= w.1) {
            for window in windows_of(self.devtools.process) {
                if !self.devtools.windows.iter().any(|w| w.window == window) {
                    self.adopt_devtools(window);
                }
            }
        }
    }
}
