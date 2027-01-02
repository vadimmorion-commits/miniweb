//! Настройка одной страницы: события WebView2, перехват запросов, горячие клавиши.
use crate::app::devtools_call;
use crate::app::{Msg, PageEvent, Pip};
use miniweb_core::keys::shortcut;
use crate::post;
use crate::filtering::Filtering;
use miniweb_core::address::{host_of, search_for, translate_url, SEARCH_ENGINES};
use miniweb_core::settings::{Search, Translate};
use miniweb_core::passwords::origin;
use miniweb_core::tabs::TabId;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, Result, BOOL, HSTRING, PWSTR};
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// То, что нужно перехватчику запросов прямо во время запроса.
#[derive(Default)]
pub struct Shared {
    pub url: RefCell<String>,
    pub blocked: Cell<u32>,
    /// Приватная вкладка: в список загрузок и в базу от неё ничего не идёт.
    pub private: Cell<bool>,
    /// Вкладка из скрытой группы: ей нельзя ни звучать, ни показывать уведомления.
    pub away: Cell<bool>,
    /// Жёсткая перезагрузка: 1 — ждём её переход, 2 — идёт страница с выключенным кэшем.
    pub fresh: Cell<u8>,
    /// Окно скрыто (проверки): меню не показываем, а называем его пункты странице.
    pub hidden: Cell<bool>,
    /// Когда на странице последний раз нажали среднюю кнопку.
    middle: Cell<Option<Instant>>,
    /// Скрипты, заранее заданные странице: по имени сайта, с номером регистрации. Нужные недавно — в конце.
    scripts: RefCell<Vec<(String, Option<String>)>>,
    scripts_version: Cell<u64>,
}

/// Сайты, чьи скрипты задаются сразу: проигрыватель YouTube бывает в рамках на других сайтах (только с этих
/// двух адресов). Остальные получают скрипты при переходе на них.
const PREPARED: [&str; 2] = ["www.youtube.com", "www.youtube-nocookie.com"];
/// Скрипты скольких прочих сайтов помнит вкладка: давние снимаются, чтобы не копились.
const KEPT: usize = 8;

type Then = Box<dyn FnOnce()>;

/// Сколько после нажатия средней кнопки новая вкладка считается открытой ею.
const MIDDLE_FOR: Duration = Duration::from_secs(2);

/// Задаёт скрипты для адреса и после этого вызывает `then` (обычно переход).
pub unsafe fn inject(core: &ICoreWebView2, shared: &Rc<Shared>, filtering: &SharedFiltering, url: &str, mut then: Option<Then>) {
    let version = filtering.borrow().version;
    if shared.scripts_version.replace(version) != version {
        for id in shared.scripts.borrow_mut().drain(..).filter_map(|(_, id)| id) {
            let _ = core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id));
        }
    }
    let new = host_of(url).filter(|host| {
        let mut scripts = shared.scripts.borrow_mut();
        let Some(at) = scripts.iter().position(|(h, _)| h == host) else { return true };
        let used = scripts.remove(at);
        scripts.push(used);
        false
    });
    let script = new.map(|host| {
        let page = format!("https://{host}/");
        let f = filtering.borrow();
        let mut body = f.blocker.as_ref().map(|b| b.scripts(&page, f.level(&page))).unwrap_or_default();
        if f.no_shorts && (host == "youtube.com" || host.ends_with(".youtube.com")) {
            body.push('\n');
            body.push_str(include_str!("noshorts.js"));
        }
        (host, body)
    });
    let registered = script.is_some_and(|(host, body)| {
        let old = {
            let mut scripts = shared.scripts.borrow_mut();
            scripts.push((host.clone(), None));
            let extra = scripts.len() > PREPARED.len() + KEPT;
            extra.then(|| scripts.iter().position(|(h, _)| !PREPARED.contains(&h.as_str()))).flatten().map(|at| scripts.remove(at))
        };
        if let Some((_, Some(id))) = old {
            let _ = core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id));
        }
        if body.is_empty() {
            return false;
        }
        let js = format!("(() => {{ if (location.hostname !== {}) return; const scriptletGlobals = {{}};\n{body}\n}})()", serde_json::json!(host));
        let (shared, page) = (shared.clone(), core.clone());
        let then = then.take();
        let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, id| {
            // Пока скрипт ставился, его могли вытеснить или списки сменились: тогда сразу снимаем.
            let kept = shared.scripts.borrow_mut().iter_mut().find(|(h, n)| *h == host && n.is_none()).map(|e| e.1 = Some(id.clone())).is_some();
            if !kept {
                let _ = page.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id));
            }
            if let Some(then) = then {
                then();
            }
            Ok(())
        }));
        core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(js), &handler).is_ok()
    });
    if let (false, Some(then)) = (registered, then) {
        then();
    }
}

/// Готовит новую страницу и переходит по адресу, когда скрипты уже на месте.
/// `forms`: следить за формой входа (модуль паролей включён). `video`: запоминать место в видео.
pub unsafe fn prepare(core: &ICoreWebView2, shared: &Rc<Shared>, filtering: &SharedFiltering, url: &str, forms: bool, video: bool, then: Then) {
    let (page, shared, filtering, url) = (core.clone(), shared.clone(), filtering.clone(), url.to_string());
    let next = move || unsafe {
        for host in PREPARED {
            inject(&page, &shared, &filtering, &format!("https://{host}/"), None);
        }
        inject(&page, &shared, &filtering, &url, Some(then));
    };
    // Слежение за формой входа и средней кнопкой должно стоять до первого перехода.
    let mut script = if forms { concat!(include_str!("capture.js"), "\n;", include_str!("middle.js"), "\n;", include_str!("pip.js")) } else { concat!(include_str!("middle.js"), "\n;", include_str!("pip.js")) }.to_string();
    if video {
        script += "\n;";
        script += VIDEO_SCRIPT;
    }
    let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, _| {
        next();
        Ok(())
    }));
    let _ = core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script), &handler);
}

pub const VIDEO_SCRIPT: &str = include_str!("video.js");

pub type SharedFiltering = Rc<RefCell<Filtering>>;

pub unsafe fn text(f: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut p = PWSTR::null();
    if f(&mut p).is_err() {
        return String::new();
    }
    take_pwstr(p)
}

fn down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key.0 as i32) < 0 }
}

pub unsafe fn hotkeys(ctrl: &ICoreWebView2Controller, in_ui: bool) -> Result<()> {
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP;
        args.KeyEventKind(&mut kind)?;
        if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
            return Ok(());
        }
        let mut vk = 0;
        args.VirtualKey(&mut vk)?;
        // Пока панель не открыта, Esc остаётся у страницы. Свой интерфейс ловит его сам.
        if !in_ui && VIRTUAL_KEY(vk as u16) == VK_ESCAPE && crate::panel_open() {
            args.SetHandled(true)?;
            post(Msg::ClosePanel);
            return Ok(());
        }
        if let Some(cmd) = shortcut(vk as u16, down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU), in_ui) {
            args.SetHandled(true)?;
            post(Msg::Command(cmd));
        }
        Ok(())
    }));
    let mut token = 0;
    ctrl.add_AcceleratorKeyPressed(&handler, &mut token)
}

fn kind(c: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
    match c {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "subdocument",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xmlhttprequest",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
        _ => "other",
    }
}

fn without_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

pub(crate) unsafe fn attach_blocker(core: &ICoreWebView2, env: &ICoreWebView2Environment, shared: Rc<Shared>, filtering: SharedFiltering) -> Result<()> {
    let all = HSTRING::from("*");
    match core.cast::<ICoreWebView2_22>() {
        // Ловим и запросы из рамок других сайтов и воркеров.
        Ok(c) => c.AddWebResourceRequestedFilterWithRequestSourceKinds(&all, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL)?,
        Err(_) => core.AddWebResourceRequestedFilter(&all, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?,
    }
    let env = env.clone();
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let url = text(|p| args.Request()?.Uri(p));
        let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_OTHER;
        args.ResourceContext(&mut ctx)?;
        let source = shared.url.borrow().clone();
        // Переход самой вкладки на новый адрес не блокируем.
        if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT && without_fragment(&url) == without_fragment(&source) {
            return Ok(());
        }
        if filtering.borrow_mut().check(&url, &source, kind(ctx), shared.private.get()) {
            shared.blocked.set(shared.blocked.get() + 1);
            let resp = env.CreateWebResourceResponse(None, 403, &HSTRING::from("Blocked"), &HSTRING::new())?;
            args.SetResponse(&resp)?;
        }
        Ok(())
    }));
    let mut token = 0;
    core.add_WebResourceRequested(&handler, &mut token)
}

thread_local! {
    /// Поисковик и языки перевода для меню выделенного текста.
    static MENU: Cell<(Search, Translate)> = Cell::new(Default::default());
}

pub(crate) fn set_menu(search: Search, translate: Translate) {
    MENU.set((search, translate));
}

/// «Найти» и «Перевести» для выделенного текста: подпись и адрес, который откроется.
fn for_selection(text: &str) -> Vec<(String, String)> {
    let (search, translate) = MENU.get();
    let (_, name, template) = SEARCH_ENGINES[search as usize];
    let mut out = vec![(format!("Найти в {name}"), search_for(text, template))];
    let languages: &[(&str, &str)] = match translate {
        Translate::Both => &[("ru", "русский"), ("uk", "украинский")],
        Translate::Ru => &[("ru", "русский")],
        Translate::Uk => &[("uk", "украинский")],
        Translate::En => &[("en", "английский")],
    };
    out.extend(languages.iter().map(|(code, word)| (format!("Перевести на {word}"), translate_url(text, code))));
    out
}

/// Меню страницы остаётся от WebView2 (копировать, вставить, сохранить картинку, печать), но вместо
/// «открыть в новом окне» — своё «в новой вкладке»: окон у нас нет.
unsafe fn attach_menu(core: &ICoreWebView2, env: &ICoreWebView2Environment, id: TabId, shared: Rc<Shared>) -> Result<()> {
    let (Ok(core), Ok(env)) = (core.cast::<ICoreWebView2_11>(), env.cast::<ICoreWebView2Environment9>()) else { return Ok(()) };
    let handler = ContextMenuRequestedEventHandler::create(Box::new(move |page, args| {
        let Some(args) = args else { return Ok(()) };
        let target = args.ContextMenuTarget()?;
        let items = args.MenuItems()?;
        let mut count = 0;
        items.Count(&mut count)?;
        let mut has_link = BOOL::default();
        target.HasLinkUri(&mut has_link)?;
        let url = if has_link.as_bool() { text(|p| target.LinkUri(p)) } else { String::new() };
        let mut ours = None;
        // Ссылку на файл принимаем только со страницы, которая сама файл: сайту браузеры такие переходы
        // запрещают, а `file://чужой-сервер` выдал бы ему отпечаток пароля Windows.
        let local = shared.url.borrow().starts_with("file:");
        if ["http://", "https://"].iter().any(|s| url.starts_with(s)) || local && url.starts_with("file:") {
            for i in 0..count {
                let item = items.GetValueAtIndex(i)?;
                if text(|p| item.Name(p)) == "openLinkInNewWindow" {
                    items.RemoveValueAtIndex(i)?;
                    break;
                }
            }
            let open = env.CreateContextMenuItem(&HSTRING::from("Открыть в новой вкладке"), None, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND)?;
            let link = url.clone();
            let mut token = 0;
            open.add_CustomItemSelected(
                &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                    post(Msg::OpenLink(id, link.clone()));
                    Ok(())
                })),
                &mut token,
            )?;
            items.InsertValueAtIndex(0, &open)?;
            ours = Some(open);
        }
        let selected = text(|p| target.SelectionText(p));
        if !selected.trim().is_empty() {
            // Сразу после «Копировать», а без него — первыми.
            let mut at = 0;
            items.Count(&mut count)?;
            for i in 0..count {
                if text(|p| items.GetValueAtIndex(i)?.Name(p)) == "copy" {
                    at = i + 1;
                    break;
                }
            }
            for (label, address) in for_selection(&selected) {
                let item = env.CreateContextMenuItem(&HSTRING::from(label), None, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND)?;
                let mut token = 0;
                item.add_CustomItemSelected(
                    &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                        post(Msg::OpenFront(id, address.clone()));
                        Ok(())
                    })),
                    &mut token,
                )?;
                items.InsertValueAtIndex(at, &item)?;
                at += 1;
            }
        }
        if shared.hidden.get() {
            args.SetHandled(true)?;
            items.Count(&mut count)?;
            let mut names = Vec::new();
            for i in 0..count {
                let item = items.GetValueAtIndex(i)?;
                names.push(text(|p| item.Name(p)));
            }
            // Проверка «выбирает» наш пункт особым концом адреса.
            if let Some(open) = ours.filter(|_| url.ends_with("#e2e-tab")) {
                let mut command = 0;
                open.CommandId(&mut command)?;
                args.SetSelectedCommandId(command)?;
            }
            let mut labels = Vec::new();
            for i in 0..count {
                let item = items.GetValueAtIndex(i)?;
                labels.push(text(|p| item.Label(p)));
            }
            if let Some(page) = page {
                let script = format!("window.__labels = {}; window.__menu = {}", serde_json::json!(labels), serde_json::json!(names));
                page.ExecuteScript(&HSTRING::from(script), &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))))?;
            }
        }
        Ok(())
    }));
    let mut token = 0;
    core.add_ContextMenuRequested(&handler, &mut token)
}

unsafe fn read_stream(s: &IStream) -> Vec<u8> {
    let _ = s.Seek(0, STREAM_SEEK_SET, None);
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    // Значок крупнее 64 КБ не берём: он уезжает в базу и в панель.
    while out.len() <= 64 * 1024 {
        let mut n = 0u32;
        if s.Read(buf.as_mut_ptr() as _, buf.len() as u32, Some(&mut n)).is_err() || n == 0 {
            return out;
        }
        out.extend_from_slice(&buf[..n as usize]);
    }
    Vec::new()
}

/// Подписывается на события страницы. Каждое уходит в очередь с номером вкладки и поколением.
pub unsafe fn wire(
    ctrl: &ICoreWebView2Controller,
    core: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    id: TabId,
    gen: u32,
    shared: Rc<Shared>,
    filtering: SharedFiltering,
) -> Result<()> {
    let send = move |e: PageEvent| post(Msg::Page(id, gen, e));
    let settings = core.Settings()?;
    // От сайта принимаются только сведения о форме входа: отдельный обработчик ниже, команд он не выполняет.
    settings.SetIsWebMessageEnabled(true)?;
    settings.SetAreHostObjectsAllowed(false)?;
    // Пароли храним и подставляем только сами.
    if let Ok(s) = settings.cast::<ICoreWebView2Settings4>() {
        s.SetIsPasswordAutosaveEnabled(false)?;
        // Адреса и телефоны из форм WebView2 тоже не копит.
        s.SetIsGeneralAutofillEnabled(false)?;
    }
    hotkeys(ctrl, false)?;
    let mut message = 0;
    let s = shared.clone();
    core.add_WebMessageReceived(
        &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let json = text(|p| args.WebMessageAsJson(p));
            if json == "\"miniweb-middle\"" {
                s.middle.set(Some(Instant::now()));
            } else if json.starts_with("{\"pip\"") {
                post(Msg::Page(id, gen, PageEvent::Pip(match json.as_str() {
                    "{\"pip\":\"video\"}" => Pip::Video,
                    "{\"pip\":\"on\"}" => Pip::On,
                    _ => Pip::Off,
                })));
            } else if json.starts_with("{\"video\"") {
                if json.len() <= 4096 && !s.private.get() {
                    post(Msg::PageVideo(id, text(|p| args.Source(p)), json));
                }
            } else if json.len() <= 4096 {
                post(Msg::PageForm(id, gen, text(|p| args.Source(p)), json));
            }
            Ok(())
        })),
        &mut message,
    )?;
    let mut focus = 0;
    ctrl.add_GotFocus(
        &FocusChangedEventHandler::create(Box::new(move |_, _| {
            post(Msg::PageFocused(id));
            Ok(())
        })),
        &mut focus,
    )?;
    attach_blocker(core, env, shared.clone(), filtering.clone())?;

    let mut token = 0;
    let s = shared.clone();
    core.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |core, args| {
            if let Some(args) = args {
                let url = text(|p| args.Uri(p));
                if let Some(core) = core {
                    match s.fresh.get() {
                        1 => s.fresh.set(2),
                        2 => {
                            s.fresh.set(0);
                            devtools_call(&core, "Network.disable", serde_json::json!({}), Box::new(|| {}));
                        }
                        _ => {}
                    }
                    inject(&core, &s, &filtering, &url, None);
                }
                *s.url.borrow_mut() = url;
                s.blocked.set(0);
                send(PageEvent::Loading(true));
            }
            Ok(())
        })),
        &mut token,
    )?;
    let s = shared.clone();
    core.add_SourceChanged(
        &SourceChangedEventHandler::create(Box::new(move |core, args| {
            if let Some(core) = core {
                let url = text(|p| core.Source(p));
                s.url.borrow_mut().clone_from(&url);
                let mut new_document = BOOL(1);
                if let Some(args) = args {
                    let _ = args.IsNewDocument(&mut new_document);
                }
                send(PageEvent::Url(url, new_document.as_bool()));
            }
            Ok(())
        })),
        &mut token,
    )?;
    // Косметика: как только появился документ и когда он разобран.
    core.add_ContentLoading(
        &ContentLoadingEventHandler::create(Box::new(move |_, _| {
            send(PageEvent::Content);
            Ok(())
        })),
        &mut token,
    )?;
    if let Ok(c) = core.cast::<ICoreWebView2_2>() {
        c.add_DOMContentLoaded(
            &DOMContentLoadedEventHandler::create(Box::new(move |_, _| {
                send(PageEvent::Parsed);
                Ok(())
            })),
            &mut token,
        )?;
    }
    core.add_NavigationCompleted(
        &NavigationCompletedEventHandler::create(Box::new(move |core, args| {
            if let (Some(core), Some(args)) = (core, args) {
                let mut ok = BOOL::default();
                args.IsSuccess(&mut ok)?;
                if !ok.as_bool() {
                    send(PageEvent::Stayed(text(|p| core.Source(p))));
                }
            }
            send(PageEvent::Loading(false));
            Ok(())
        })),
        &mut token,
    )?;
    core.add_DocumentTitleChanged(
        &DocumentTitleChangedEventHandler::create(Box::new(move |core, _| {
            if let Some(core) = core {
                send(PageEvent::Title(text(|p| core.DocumentTitle(p))));
            }
            Ok(())
        })),
        &mut token,
    )?;
    core.add_HistoryChanged(
        &HistoryChangedEventHandler::create(Box::new(move |core, _| {
            if let Some(core) = core {
                let (mut back, mut forward) = (BOOL::default(), BOOL::default());
                core.CanGoBack(&mut back)?;
                core.CanGoForward(&mut forward)?;
                send(PageEvent::History(back.as_bool(), forward.as_bool()));
            }
            Ok(())
        })),
        &mut token,
    )?;
    attach_menu(core, env, id, shared.clone())?;
    let s = shared.clone();
    core.add_NewWindowRequested(
        &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            args.SetHandled(true)?;
            let mut by_user = BOOL::default();
            args.IsUserInitiated(&mut by_user)?;
            // Окна, открытые страницей без щелчка пользователя, не открываем.
            if by_user.as_bool() {
                let background = down(VK_CONTROL) || down(VK_MBUTTON) || s.middle.take().is_some_and(|t| t.elapsed() < MIDDLE_FOR);
                let url = text(|p| args.Uri(p));
                // То же, что в меню: сайт файлы не открывает.
                if url.starts_with("file:") && !s.url.borrow().starts_with("file:") {
                    return Ok(());
                }
                post(Msg::NewWindow { opener: id, url, background, deferral: args.GetDeferral()?, args });
            }
            Ok(())
        })),
        &mut token,
    )?;
    // Всплывающее уведомление звучит и показывает текст: из скрытой группы его не пускаем.
    if let Ok(c) = core.cast::<ICoreWebView2_24>() {
        let shared = shared.clone();
        c.add_NotificationReceived(
            &NotificationReceivedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args.filter(|_| shared.away.get()) {
                    args.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    core.add_PermissionRequested(
        &PermissionRequestedEventHandler::create(Box::new(move |core, args| {
            let (Some(core), Some(args)) = (core, args) else { return Ok(()) };
            let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
            args.PermissionKind(&mut kind)?;
            // Адрес самой страницы, а не рамки: переданное рамке разрешение относится к странице.
            let site = origin(&text(|p| core.Source(p))).filter(|_| crate::permissions::ours(kind));
            if let Some(site) = site {
                let deferral = args.GetDeferral()?;
                post(Msg::Permission(id, gen, site, kind, (args, deferral)));
            }
            Ok(())
        })),
        &mut token,
    )?;
    // Заиграл или замолчал: значок звука на вкладке. Событие, а не опрос.
    if let Ok(c) = core.cast::<ICoreWebView2_8>() {
        c.add_IsDocumentPlayingAudioChanged(
            &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |core, _| {
                if let Some(c) = core.and_then(|c| c.cast::<ICoreWebView2_8>().ok()) {
                    let mut on = BOOL::default();
                    c.IsDocumentPlayingAudio(&mut on)?;
                    send(PageEvent::Audio(on.as_bool()));
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    core.add_ContainsFullScreenElementChanged(
        &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |core, _| {
            if let Some(core) = core {
                let mut on = BOOL::default();
                core.ContainsFullScreenElement(&mut on)?;
                send(PageEvent::FullScreen(on.as_bool()));
            }
            Ok(())
        })),
        &mut token,
    )?;
    core.add_WindowCloseRequested(
        &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            send(PageEvent::CloseRequested);
            Ok(())
        })),
        &mut token,
    )?;
    core.add_ProcessFailed(
        &ProcessFailedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            args.ProcessFailedKind(&mut kind)?;
            // Сбои помощников (видеокарта, служебные) WebView2 чинит сам, но в журнале они нужны.
            if kind != COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                crate::journal::note(&format!("Сбой процесса WebView2, вид {}", kind.0));
            }
            if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                post(Msg::EngineDied);
            } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                send(PageEvent::Crashed);
            }
            Ok(())
        })),
        &mut token,
    )?;
    ctrl.add_ZoomFactorChanged(
        &ZoomFactorChangedEventHandler::create(Box::new(move |ctrl, _| {
            if let Some(ctrl) = ctrl {
                let mut zoom = 1.0;
                ctrl.ZoomFactor(&mut zoom)?;
                send(PageEvent::Zoom((zoom * 100.0).round() as u32));
            }
            Ok(())
        })),
        &mut token,
    )?;
    if let Ok(c) = core.cast::<ICoreWebView2_4>() {
        let shared = shared.clone();
        c.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |core, args| {
                let Some(args) = args else { return Ok(()) };
                if let Some(core) = core {
                    send(PageEvent::File(text(|p| core.Source(p))));
                }
                let op = args.DownloadOperation()?;
                send(PageEvent::Download(true));
                // Окошко загрузок WebView2 у скрытого окна проверок становится активным и отнимает клавиатуру.
                if shared.hidden.get() {
                    args.SetHandled(true)?;
                }
                // Из приватной вкладки в наш список не пишем: файл в папке, ход виден в окошке WebView2.
                if !shared.private.get() {
                    post(Msg::DownloadStarted(op.clone()));
                }
                let mut token = 0;
                op.add_StateChanged(
                    &StateChangedEventHandler::create(Box::new(move |op, _| {
                        if let Some(op) = op {
                            let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                            op.State(&mut state)?;
                            if state != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                                send(PageEvent::Download(false));
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )
            })),
            &mut token,
        )?;
    }
    if let Ok(c) = core.cast::<ICoreWebView2_15>() {
        c.add_FaviconChanged(
            &FaviconChangedEventHandler::create(Box::new(move |core, _| {
                let Some(core) = core else { return Ok(()) };
                core.cast::<ICoreWebView2_15>()?.GetFavicon(
                    COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
                    &GetFaviconCompletedHandler::create(Box::new(move |code, stream| {
                        let bytes = match (code, stream) {
                            (Ok(()), Some(s)) => read_stream(&s),
                            _ => Vec::new(),
                        };
                        send(PageEvent::Icon(bytes));
                        Ok(())
                    })),
                )
            })),
            &mut token,
        )?;
    }
    Ok(())
}
