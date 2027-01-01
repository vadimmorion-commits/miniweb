#![windows_subsystem = "windows"]
//! Окно, очередь событий и запуск. Вся логика в `app`, связь со страницей в `page`.
mod app;
mod backup;
mod devtools;
mod dial;
mod filtering;
mod install;
mod journal;
mod kids;
mod library;
mod menu;
mod page;
mod panel;
mod permissions;
mod secrets;
mod subs;
mod split;
mod icons;
mod picker;
mod sync;
mod tabmenu;
mod update;
mod vault;
mod video;
mod view;

use app::{App, Msg};
use miniweb_core::launch::{parse, Launch};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, ScreenToClient, HDC};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Msg>> = const { RefCell::new(VecDeque::new()) };
    static MAIN: Cell<isize> = const { Cell::new(0) };
    /// Цвета поверхности и рамки текущей темы (COLORREF: синий, зелёный, красный).
    static COLORS: Cell<(u32, u32)> = const { Cell::new((0x00f9_f7f6, 0x00e5_e1df)) };
    /// Своё оформление вместо заголовка Windows и высота полоски сверху для изменения размера.
    static FRAMELESS: Cell<bool> = const { Cell::new(false) };
    static EDGE: Cell<i32> = const { Cell::new(0) };
    /// Вкладки сверху: полоска того же цвета, что их ряд.
    static TOP_TABS: Cell<bool> = const { Cell::new(true) };
    /// Скрытые вкладки: ширина полоски у левого края, которая ждёт мышь, и идёт ли уже задержка.
    static HOVER: Cell<i32> = const { Cell::new(0) };
    static HOVERING: Cell<bool> = const { Cell::new(false) };
    /// Открыта боковая панель или список вкладок: тогда Esc на странице закрывает их.
    static PANEL_OPEN: Cell<bool> = const { Cell::new(false) };
    /// Что запустить после выхода: обновлённую программу.
    static RESTART: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

const WM_WAKE: u32 = WM_APP + 1;
/// Ответ Windows Hello: приходит из другого потока.
pub const WM_VERIFIED: u32 = WM_APP + 2;
/// Выбрана папка: приходит из потока с окном выбора.
pub const WM_PICKED: u32 = WM_APP + 3;
/// Проверен мастер-пароль: из своего потока.
pub const WM_MASTER: u32 = WM_APP + 4;
pub const CLIPBOARD_TIMER: usize = 4;
/// Спрятанному списку вкладок пора отдать память.
pub const SIDE_TIMER: usize = 5;
const TICK_TIMER: usize = 1;
const EDGE_TIMER: usize = 2;
pub const HOVER_TIMER: usize = 3;

/// События WebView2 и окна не трогают состояние напрямую, а встают в очередь:
/// так обработчик не может войти в программу, пока она занята другим событием.
pub fn post(msg: Msg) {
    QUEUE.with(|q| q.borrow_mut().push_back(msg));
    let main = HWND(MAIN.get() as _);
    unsafe {
        let _ = PostMessageW(Some(main), WM_WAKE, WPARAM(0), LPARAM(0));
    }
}

pub fn set_colors(surface: [u8; 3], frame: [u8; 3]) {
    let reference = |[r, g, b]: [u8; 3]| u32::from_le_bytes([r, g, b, 0]);
    COLORS.set((reference(surface), reference(frame)));
}

pub fn set_frame(frameless: bool, edge: i32, top_tabs: bool) {
    FRAMELESS.set(frameless);
    EDGE.set(edge);
    TOP_TABS.set(top_tabs);
}

pub fn set_panel_open(open: bool) {
    PANEL_OPEN.set(open);
}

pub fn panel_open() -> bool {
    PANEL_OPEN.get()
}

/// Чем нас запустили.
pub fn launch() -> Launch {
    // `args_os`: на имени файла с оборванной парой `args` останавливает программу.
    parse(std::env::args_os().skip(1).map(|w| w.to_string_lossy().into_owned()))
}

/// Выйти, сохранив всё, и запустить `exe` с теми же ключами запуска.
pub fn restart(exe: PathBuf) {
    RESTART.set(Some(exe));
    post(Msg::Quit);
}

pub fn set_hover(width: i32) {
    HOVER.set(width);
}

/// Мышь у края над самой панелью (параллельный просмотр, новая вкладка, панель снизу): окно
/// её движений там не получает, поэтому о них говорит панель. Дальше всё как обычно.
pub unsafe fn edge_moved(hwnd: HWND) {
    if HOVER.get() > 0 && !HOVERING.get() {
        HOVERING.set(true);
        SetTimer(Some(hwnd), EDGE_TIMER, 150, None);
    }
}

/// Мышь задержалась у края: не просто проехала мимо.
unsafe fn still_at_edge(hwnd: HWND) -> bool {
    let mut p = POINT::default();
    GetCursorPos(&mut p).is_ok() && ScreenToClient(hwnd, &mut p).as_bool() && p.x >= 0 && p.x < HOVER.get() && p.y >= 0
}

/// Убирает заголовок Windows, оставляя боковые рамки, тень и прилипание к краям.
unsafe fn client_area(hwnd: HWND, w: WPARAM, l: LPARAM) -> LRESULT {
    let params = &mut *(l.0 as *mut NCCALCSIZE_PARAMS);
    let top = params.rgrc[0].top;
    let result = DefWindowProcW(hwnd, WM_NCCALCSIZE, w, l);
    // Развёрнутое окно выходит за экран на толщину рамки.
    let hidden = if IsZoomed(hwnd).as_bool() {
        let dpi = GetDpiForWindow(hwnd);
        GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    } else {
        0
    };
    params.rgrc[0].top = top + hidden;
    result
}

/// Полоска над панелью принадлежит окну: за неё тянут верхний край.
unsafe fn hit_test(hwnd: HWND, w: WPARAM, l: LPARAM) -> LRESULT {
    let result = DefWindowProcW(hwnd, WM_NCHITTEST, w, l);
    if !FRAMELESS.get() || result.0 != HTCLIENT as isize || IsZoomed(hwnd).as_bool() {
        return result;
    }
    let mut r = RECT::default();
    let _ = GetWindowRect(hwnd, &mut r);
    let (x, y) = ((l.0 & 0xffff) as i16 as i32, ((l.0 >> 16) & 0xffff) as i16 as i32);
    let corner = EDGE.get() * 4;
    if y - r.top >= EDGE.get() {
        result
    } else if x - r.left < corner {
        LRESULT(HTTOPLEFT as isize)
    } else if r.right - x < corner {
        LRESULT(HTTOPRIGHT as isize)
    } else {
        LRESULT(HTTOP as isize)
    }
}

/// Цвет `--surface` из темы панели.
unsafe fn erase(hwnd: HWND, dc: HDC) {
    let (surface, frame) = COLORS.get();
    let brush = CreateSolidBrush(COLORREF(surface));
    let mut r = RECT::default();
    let _ = GetClientRect(hwnd, &mut r);
    FillRect(dc, &r, brush);
    let _ = DeleteObject(brush.into());
    if FRAMELESS.get() && TOP_TABS.get() {
        // `--frame` из темы панели.
        let brush = CreateSolidBrush(COLORREF(frame));
        r.bottom = EDGE.get();
        FillRect(dc, &r, brush);
        let _ = DeleteObject(brush.into());
    }
}

fn drain() {
    APP.with(|app| {
        // Уже заняты (вложенный цикл сообщений): очередь разберёт внешний вызов.
        let Ok(mut app) = app.try_borrow_mut() else { return };
        let Some(app) = app.as_mut() else { return };
        while let Some(msg) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
            app.handle(msg);
        }
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_WAKE => drain(),
        // Пункты списка «⋯» рисуем сами.
        WM_MEASUREITEM if menu::measure(hwnd, l) => return LRESULT(1),
        WM_DRAWITEM if menu::draw(l) => return LRESULT(1),
        WM_VERIFIED => post(Msg::Verified(w.0, l.0)),
        WM_PICKED => post(Msg::FolderPicked),
        WM_MASTER => post(Msg::MasterChecked),
        WM_WTSSESSION_CHANGE if w.0 as u32 == WTS_SESSION_LOCK => post(Msg::ScreenLocked),
        WM_NCCALCSIZE if w.0 != 0 && FRAMELESS.get() => return client_area(hwnd, w, l),
        WM_NCHITTEST => return hit_test(hwnd, w, l),
        WM_ERASEBKGND => {
            erase(hwnd, HDC(w.0 as _));
            return LRESULT(1);
        }
        WM_SIZE => post(Msg::Layout),
        WM_MOVE => post(Msg::Moved),
        // Приставленные инструменты разработчика едут вместе с окном, не дожидаясь очереди.
        WM_WINDOWPOSCHANGED => {
            devtools::follow(hwnd);
            return DefWindowProcW(hwnd, msg, w, l);
        }
        WM_SETFOCUS => post(Msg::Focused),
        WM_TIMER => match w.0 {
            TICK_TIMER => post(Msg::Tick),
            EDGE_TIMER => {
                let _ = KillTimer(Some(hwnd), EDGE_TIMER);
                HOVERING.set(false);
                if still_at_edge(hwnd) {
                    post(Msg::EdgeHover);
                }
            }
            HOVER_TIMER => post(Msg::HoverCheck),
            CLIPBOARD_TIMER => post(Msg::ClearClipboard),
            SIDE_TIMER => post(Msg::DropSide),
            _ => {}
        },
        WM_MOUSEMOVE if ((l.0 & 0xffff) as i16 as i32) < HOVER.get() && !HOVERING.get() => {
            edge_moved(hwnd);
        }
        WM_SETTINGCHANGE => {
            post(Msg::SystemTheme);
            return DefWindowProcW(hwnd, msg, w, l);
        }
        WM_CLOSE => post(Msg::Quit),
        WM_DESTROY => PostQuitMessage(0),
        WM_DPICHANGED => {
            let r = *(l.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        // Выключение Windows: сохраняем сразу, очередь уже не разберётся.
        WM_ENDSESSION if w.0 != 0 => APP.with(|app| {
            if let Ok(mut app) = app.try_borrow_mut() {
                if let Some(app) = app.as_mut() {
                    app.save_on_exit();
                    app.sync_note();
                }
            }
        }),
        WM_COPYDATA => {
            let data = &*(l.0 as *const COPYDATASTRUCT);
            if !data.lpData.is_null() {
                let bytes = std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize);
                if let Ok(url) = std::str::from_utf8(bytes) {
                    post(Msg::External(url.to_string()));
                }
            }
            return LRESULT(1);
        }
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    LRESULT(0)
}

struct Args {
    url: Option<String>,
    data_dir: PathBuf,
    hidden: bool,
    /// Сроки сна и выгрузки в секундах, для проверок.
    timers: Option<(u64, u64)>,
    /// Для проверок на виртуальном мониторе: показать окно там, не делая его активным.
    at: Option<(i32, i32)>,
    /// Безопасный вид: на этот запуск всё оформление обычное, сохранённое не трогается.
    safe: bool,
    /// Запущено из списка программ Windows ради удаления.
    uninstall: bool,
}

fn args() -> Args {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let mut a = Args { url: None, data_dir: local.join("miniweb"), hidden: false, timers: None, at: None, safe: false, uninstall: false };
    let Launch { target, switches } = launch();
    // Браузеру по умолчанию Windows передаёт путь к файлу, а не адрес.
    a.url = target.map(|t| {
        let path = std::path::Path::new(&t);
        if path.is_absolute() && path.is_file() { miniweb_core::address::file_url(&t) } else { t }
    });
    for arg in switches {
        if let Some(dir) = arg.strip_prefix("--data-dir=") {
            a.data_dir = PathBuf::from(dir);
        } else if arg == "--hidden" {
            // Для проверок: окно не показывается и не мешает работать.
            a.hidden = true;
        } else if let Some(t) = arg.strip_prefix("--timers=") {
            a.timers = t.split_once(',').and_then(|(s, u)| Some((s.parse().ok()?, u.parse().ok()?)));
        } else if let Some(at) = arg.strip_prefix("--at=") {
            a.at = at.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)));
        } else if arg == "--safe" {
            a.safe = true;
        } else if arg == "--uninstall" {
            a.uninstall = true;
        }
    }
    a
}

/// Второй запуск с тем же профилем передаёт адрес первому и выходит.
unsafe fn hand_over(class: &HSTRING, url: Option<&str>) {
    for _ in 0..50 {
        if let Ok(other) = FindWindowW(class, PCWSTR::null()) {
            let url = url.unwrap_or("");
            let data = COPYDATASTRUCT { dwData: 0, cbData: url.len() as u32, lpData: url.as_ptr() as _ };
            let mut pid = 0;
            GetWindowThreadProcessId(other, Some(&mut pid));
            let _ = AllowSetForegroundWindow(pid);
            // Зависший браузер не должен копить запуски, которые вечно ждут его ответа.
            SendMessageTimeoutW(other, WM_COPYDATA, WPARAM(0), LPARAM(&data as *const _ as isize), SMTO_ABORTIFHUNG, 10_000, None);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Удаление: спрашиваем человека (в проверках окно скрыто) и не трогаем работающий браузер.
unsafe fn uninstall(class: &HSTRING, hidden: bool) {
    let ask = |text: PCWSTR, buttons| hidden || MessageBoxW(None, text, w!("miniweb"), buttons) != IDNO;
    if FindWindowW(class, PCWSTR::null()).is_ok() {
        ask(w!("Сначала закройте miniweb, потом удалите его ещё раз."), MB_ICONWARNING);
        return;
    }
    let Some(places) = install::Places::new() else { return };
    if ask(w!("Удалить miniweb с этого компьютера?\n\nИзбранное, пароли и настройки останутся."), MB_YESNO | MB_ICONQUESTION) {
        places.uninstall();
        ask(w!("miniweb удалён."), MB_ICONINFORMATION);
        // Только теперь: пока открыто сообщение, программа работает и её файл не удалить.
        places.remove_program();
    }
}

fn fatal(text: &str) -> ! {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("miniweb"), MB_ICONERROR);
    }
    std::process::exit(1)
}

fn main() {
    let args = args();
    if let Err(e) = std::fs::create_dir_all(&args.data_dir) {
        fatal(&format!("Не удалось создать папку данных: {e}"));
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    args.data_dir.to_string_lossy().to_lowercase().hash(&mut hasher);
    let class = HSTRING::from(format!("miniweb-{:x}", hasher.finish()));
    unsafe {
        if args.uninstall {
            return uninstall(&class, args.hidden);
        }
        let mutex = CreateMutexW(None, false, &class);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            hand_over(&class, args.url.as_deref());
            return;
        }
        update::tidy();
        journal::start(&args.data_dir);
        if let Some(places) = install::Places::new().filter(|p| p.running_installed()) {
            places.refresh();
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            fatal("Не удалось запустить COM");
        }
        let instance: HINSTANCE = GetModuleHandleW(None).map(Into::into).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: PCWSTR(class.as_ptr()),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            // Значок из icon.res под номером 1.
            hIcon: LoadIconW(Some(instance), PCWSTR(1 as _)).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(main) = CreateWindowExW(if args.hidden { WS_EX_NOACTIVATE } else { Default::default() }, &class, w!("miniweb"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, None, None, Some(instance), None) else {
            fatal("Не удалось создать окно")
        };
        // Чтобы узнать о блокировке экрана: тогда забываем мастер-пароль.
        let _ = WTSRegisterSessionNotification(main, NOTIFY_FOR_THIS_SESSION);
        MAIN.set(main.0 as isize);
        let app = match App::new(main, args.data_dir, args.url, args.hidden, args.timers, args.safe) {
            Ok(app) => app,
            Err(e) => fatal(&e),
        };
        APP.with(|a| *a.borrow_mut() = Some(app));
        APP.with(|a| {
            if let Some(app) = a.borrow_mut().as_mut() {
                app.start();
                if let Some((x, y)) = args.at.filter(|_| args.hidden) {
                    let _ = SetWindowPos(main, None, x, y, 1280, 800, SWP_NOZORDER | SWP_NOACTIVATE);
                    let _ = ShowWindow(main, SW_SHOWNOACTIVATE);
                }
            }
        });
        SetTimer(Some(main), TICK_TIMER, 1000, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with(|a| a.borrow_mut().take());
        // Новый запуск не должен принять нас за работающий браузер.
        if let Ok(mutex) = mutex {
            let _ = CloseHandle(mutex);
        }
        if let Some(exe) = RESTART.take() {
            let _ = std::process::Command::new(exe).args(launch().switches).spawn();
        }
    }
}
