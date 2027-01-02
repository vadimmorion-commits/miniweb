//! Избранное, история, загрузки и поиск Ctrl+K.
use crate::app::{App, Command, Msg};
use crate::page::text;
use crate::panel::PanelKind;
use crate::post;
use miniweb_core::address;
use miniweb_core::bookmarks::{self, Imported};
use miniweb_core::search::{self, Item, Kind};
use miniweb_core::settings::Module;
use miniweb_core::sorting;
use miniweb_core::tabs::TabId;
use serde_json::{json, Value};
use std::io::Write;
use std::time::{Duration, Instant};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::Interface;

/// Столько адресов истории участвует в поиске.
const SEARCHED: usize = 20_000;
const HISTORY_SHOWN: usize = 500;
const IMPORT_LIMIT: usize = 10 * 1024 * 1024;
/// Такие файлы открываем по кнопке; остальное только показываем в папке.
const HARMLESS: [&str; 20] = ["pdf", "txt", "png", "jpg", "jpeg", "gif", "webp", "bmp", "mp3", "mp4", "mkv", "avi", "zip", "7z", "docx", "xlsx", "pptx", "odt", "csv", "epub"];

/// Команды, которые находятся поиском.
const COMMANDS: [(&str, Command); 18] = [
    ("Новая вкладка", Command::New),
    ("Новая приватная вкладка", Command::NewPrivate),
    ("Новая группа вкладок", Command::NewGroup),
    ("Обзор вкладок плитками", Command::Overview),
    ("Параллельный просмотр: несколько вкладок на экране", Command::Split),
    ("Обновить начисто, удалив кэш сайта", Command::HardReload),
    ("Полный экран (F11)", Command::FullScreen),
    ("Инструменты разработчика", Command::DevTools),
    ("Вернуть закрытую вкладку", Command::Reopen),
    ("Добавить в избранное", Command::Bookmark),
    ("Добавить в быстрый доступ", Command::Pin),
    ("Избранное", Command::Bookmarks),
    ("История", Command::History),
    ("Загрузки", Command::Downloads),
    ("Пароли", Command::Passwords),
    ("Настройки", Command::Settings),
    ("Печать", Command::Print),
    ("Справка", Command::Help),
];

pub(crate) fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Имя и пароль в самом адресе в историю и избранное не пишем.
pub(crate) fn public(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let start = rest[..end].rfind('@').map_or(0, |i| i + 1);
    Some(format!("{scheme}://{}", &rest[start..]))
}

fn download_state(op: &ICoreWebView2DownloadOperation) -> (String, i64, &'static str) {
    let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
    let mut received = 0i64;
    unsafe {
        let _ = op.State(&mut state);
        let _ = op.BytesReceived(&mut received);
    }
    let name = match state {
        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => "done",
        COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED => "failed",
        _ => "running",
    };
    (unsafe { text(|p| op.ResultFilePath(p)) }, received, name)
}

impl App {
    /// Пишет выгрузку в папку загрузок, не затирая прежние. Возвращает, что сказать человеку.
    pub(crate) fn export(&self, name: &str, kind: &str, content: &str) -> std::result::Result<String, String> {
        let folder = self.download_dir().map(PathBuf::from);
        // Скрытое окно проверок чужие папки не трогает.
        let folder = if self.hidden { Some(self.data_dir.clone()) } else { folder };
        let created = folder.and_then(|folder| {
            (1..100).find_map(|n| {
                let number = if n == 1 { String::new() } else { format!(" ({n})") };
                let path = folder.join(format!("{name}{number}.{kind}"));
                Some((std::fs::OpenOptions::new().write(true).create_new(true).open(&path).ok()?, path))
            })
        });
        let Some((mut file, path)) = created else { return Err("Не удалось записать файл".into()) };
        match file.write_all(content.as_bytes()).and_then(|()| file.sync_all()) {
            Ok(()) => Ok(format!("Сохранено: {}", path.display())),
            // Обрывок выглядел бы как готовая копия.
            Err(why) => {
                drop(file);
                let _ = std::fs::remove_file(&path);
                Err(format!("Не удалось записать файл: {why}"))
            }
        }
    }

    pub(crate) fn profile(&self) -> Option<ICoreWebView2Profile> {
        let core = unsafe { self.ui.as_ref()?.CoreWebView2() }.ok()?.cast::<ICoreWebView2_13>().ok()?;
        unsafe { core.Profile() }.ok()
    }

    /// Папка загрузок: её помнит сам профиль WebView2.
    pub(crate) fn download_dir(&self) -> Option<String> {
        let profile = self.profile()?;
        Some(unsafe { text(|p| profile.DefaultDownloadFolderPath(p)) }).filter(|d| !d.is_empty())
    }

    pub(crate) fn set_download_dir(&mut self, path: &str) {
        let path = path.trim();
        let dir = std::path::Path::new(path);
        let done = dir.is_absolute() && dir.is_dir() && self.profile().is_some_and(|p| unsafe { p.SetDefaultDownloadFolderPath(&windows::core::HSTRING::from(path)) }.is_ok());
        self.flash(if done { "Папка загрузок изменена" } else { "Такой папки нет" });
    }

    pub(crate) fn load_library(&self) {
        let _ = self.storage.interrupt_downloads();
        let _ = self.storage.forget_before(now() - miniweb_core::history::KEEP);
    }

    pub(crate) fn remember_visit(&self, url: &str, title: &str) {
        if let Some(url) = public(url).filter(|_| self.settings.enabled(Module::History)) {
            let _ = self.storage.visit(&url, title, now());
        }
    }

    /// Мигающий заголовок мессенджера меняется раз в секунду: на диск пишем не чаще раза в пять.
    pub(crate) fn remember_title(&mut self, url: &str, title: &str) {
        let Some(url) = public(url).filter(|_| self.settings.enabled(Module::History)) else { return };
        match self.titles.get_mut(url.as_str()) {
            Some((_, waiting)) => *waiting = Some(title.to_string()),
            None => {
                let _ = self.storage.retitle(&url, title);
                self.titles.insert(url.to_string(), (Instant::now(), None));
            }
        }
    }

    /// Дописывает отложенные названия; `all` — не дожидаясь срока.
    pub(crate) fn write_titles(&mut self, all: bool) {
        let storage = &self.storage;
        self.titles.retain(|url, (at, waiting)| {
            if !all && at.elapsed() < Duration::from_secs(5) {
                return true;
            }
            if let Some(title) = waiting.take() {
                let _ = storage.retitle(url, &title);
            }
            false
        });
    }

    pub(crate) fn is_bookmarked(&self, url: &str) -> bool {
        public(url).is_some_and(|u| self.storage.bookmarked(&u).ok().flatten().is_some())
    }

    /// Адрес и название открытой страницы, если её можно положить в избранное.
    fn current_page(&self) -> Option<(String, String)> {
        let tab = self.tabs.get(self.tabs.active())?;
        Some((public(self.shown_url(tab.id))?, tab.title.clone()))
    }

    /// Кладёт открытую страницу в папку; уже лежащую в избранном переносит.
    fn keep_page(&mut self, folder: Option<&str>) -> Option<i64> {
        let (url, title) = self.current_page()?;
        if self.storage.bookmarked(&url).ok()?.is_none() {
            self.storage.add_bookmarks(&[Imported { url: url.clone(), title, folder: String::new(), tags: String::new() }], now()).ok()?;
        }
        let id = self.storage.bookmarked(&url).ok()??;
        if let Some(folder) = folder {
            self.storage.move_bookmark(id, folder).ok()?;
        }
        self.ui_changed = true;
        Some(id)
    }

    /// Звёздочка: добавляет страницу и сразу открывает её название и папку.
    pub(crate) fn bookmark_page(&mut self) {
        let Some(id) = self.keep_page(None) else { return };
        self.editing = Some(id);
        if self.panel == Some(PanelKind::Bookmarks) {
            self.send_bookmarks(None);
        } else {
            // Панель спросит список сама, когда будет готова.
            self.toggle_panel(PanelKind::Bookmarks);
        }
    }

    pub(crate) fn send_bookmarks(&mut self, status: Option<String>) {
        let (Ok(list), Ok(folders)) = (self.storage.bookmarks(), self.storage.folders()) else { return };
        let items: Vec<Value> = list.iter().map(|b| json!({ "id": b.id, "url": b.url, "title": b.title, "folder": b.folder, "tags": b.tags })).collect();
        let edit = self.editing.take();
        let unsort = self.storage.can_unsort().unwrap_or(false);
        self.post_side_message(json!({ "reply": "bookmarks", "items": items, "folders": folders, "status": status, "edit": edit, "unsort": unsort }));
    }

    /// Что куда переедет и какие ссылки похожи: только показать, ничего не меняя.
    fn send_proposal(&self, everything: bool) {
        let Ok(list) = self.storage.bookmarks() else { return };
        let moves: Vec<Value> = sorting::propose(&list, everything).iter().map(|m| json!({ "id": m.id, "to": m.to, "why": m.why })).collect();
        self.post_side_message(json!({ "reply": "proposal", "moves": moves }));
    }

    fn send_similar(&self) {
        let Ok(list) = self.storage.bookmarks() else { return };
        self.post_side_message(json!({ "reply": "similar", "groups": sorting::similar(&list) }));
    }

    fn send_history(&mut self, query: &str) {
        // Без запроса хватает последних; для поиска список собирается один раз, пока открыта панель.
        let items: Vec<Value> = if query.trim().is_empty() {
            let Ok(list) = self.storage.history(HISTORY_SHOWN) else { return };
            list.iter().map(|v| json!({ "url": v.url, "title": v.title, "time": v.time })).collect()
        } else {
            let storage = &self.storage;
            let all = self.past.get_or_insert_with(|| storage.history(SEARCHED).unwrap_or_default().iter().map(|v| Item::new(Kind::History, &v.title, &v.url, v.time, 0)).collect());
            search::find(all, query, HISTORY_SHOWN).iter().map(|i| json!({ "url": i.url, "title": i.title, "time": i.id })).collect()
        };
        self.post_side_message(json!({ "reply": "history", "items": items }));
    }

    pub(crate) fn send_downloads(&self) {
        let Ok(list) = self.storage.downloads(100) else { return };
        let items: Vec<Value> = list
            .iter()
            .map(|d| {
                let path = std::path::Path::new(&d.path);
                let (mut size, mut total) = (d.size, d.size);
                if let Some(op) = self.running.get(&d.id) {
                    unsafe {
                        let _ = op.BytesReceived(&mut size);
                        let _ = op.TotalBytesToReceive(&mut total);
                    }
                }
                let open = d.state == "done" && path.extension().and_then(|e| e.to_str()).is_some_and(|e| HARMLESS.contains(&e.to_ascii_lowercase().as_str()));
                json!({ "id": d.id, "name": path.file_name().map(|n| n.to_string_lossy()), "from": address::host_of(&d.url), "time": d.time, "size": size, "total": total, "state": d.state, "exists": path.exists(), "open": open })
            })
            .collect();
        self.post_side_message(json!({ "reply": "downloads", "items": items }));
    }

    pub(crate) fn download_started(&mut self, op: ICoreWebView2DownloadOperation) {
        if !self.settings.enabled(Module::Downloads) {
            return;
        }
        let mut url = unsafe { text(|p| op.Uri(p)) };
        url = public(&url).unwrap_or(url).chars().take(500).collect();
        let (path, ..) = download_state(&op);
        let Ok(id) = self.storage.add_download(&url, &path, now()) else { return };
        let handler = StateChangedEventHandler::create(Box::new(move |_, _| {
            post(Msg::DownloadState(id));
            Ok(())
        }));
        let mut token = 0;
        let _ = unsafe { op.add_StateChanged(&handler, &mut token) };
        self.running.insert(id, op);
        // Успело кончиться раньше, чем мы подписались.
        self.download_changed(id);
    }

    pub(crate) fn download_changed(&mut self, id: i64) {
        let Some(op) = self.running.get(&id) else { return };
        let (path, size, state) = download_state(op);
        let _ = self.storage.finish_download(id, &path, size, state);
        if state != "running" {
            self.running.remove(&id);
        }
        self.ui_changed = true;
    }

    fn show_download(&self, id: i64, open: bool) {
        let Some(d) = self.storage.downloads(100).ok().and_then(|l| l.into_iter().find(|d| d.id == id)) else { return };
        let path = std::path::Path::new(&d.path);
        let harmless = path.extension().and_then(|e| e.to_str()).is_some_and(|e| HARMLESS.contains(&e.to_ascii_lowercase().as_str()));
        // Скрытое окно проверок чужих окон не открывает. Кавычек в путях Windows не бывает.
        if self.hidden || !path.exists() || (open && !harmless) {
            return;
        }
        let select = if open { "" } else { "/select," };
        let _ = std::process::Command::new("explorer.exe").raw_arg(format!("{select}\"{}\"", d.path)).spawn();
    }

    /// Всё, в чём ищет Ctrl+K. Собирается при первом запросе и живёт, пока открыт поиск.
    fn search_index(&self) -> Vec<Item> {
        let mut all: Vec<Item> = self.tabs.visible().filter(|t| !t.url.is_empty()).map(|t| Item::new(Kind::Tab, &t.title, &t.url, t.id as i64, 0)).collect();
        let history = if self.settings.enabled(Module::History) { self.storage.history(SEARCHED).unwrap_or_default() } else { Vec::new() };
        let visits: std::collections::HashMap<&str, u32> = history.iter().map(|v| (v.url.as_str(), v.visits)).collect();
        all.extend(self.storage.bookmarks().unwrap_or_default().iter().map(|b| Item::new(Kind::Bookmark, &b.title, &b.url, 0, visits.get(b.url.as_str()).copied().unwrap_or(0)).tagged(&b.tags)));
        all.extend(history.iter().map(|v| Item::new(Kind::History, &v.title, &v.url, 0, v.visits)));
        all.extend(COMMANDS.iter().enumerate().filter(|(_, (_, c))| c.module().is_none_or(|m| self.settings.enabled(m))).map(|(i, (title, _))| Item::new(Kind::Command, title, "", i as i64, 0)));
        all
    }

    fn send_results(&mut self, query: &str, n: i64) {
        if self.index.is_none() {
            self.index = Some(self.search_index());
        }
        let Some(index) = &self.index else { return };
        let items: Vec<Value> = search::find(index, query, 30).iter().map(|i| json!({ "kind": i.kind.name(), "title": i.title, "url": i.url, "id": i.id })).collect();
        self.post_side_message(json!({ "reply": "results", "n": n, "items": items }));
    }

    /// Выбор в поиске, избранном или истории: сначала закрываем панель, потом делаем.
    fn pick(&mut self, v: &Value) {
        let kind = v["kind"].as_str().unwrap_or("");
        let id = v["id"].as_i64().unwrap_or(-1);
        let target = v["url"].as_str().unwrap_or("").to_string();
        if let Some(panel) = self.panel {
            self.toggle_panel(panel);
        }
        match kind {
            "tab" => self.activate(id as TabId),
            "command" => {
                if let Some((_, c)) = usize::try_from(id).ok().and_then(|i| COMMANDS.get(i)) {
                    self.command(*c);
                }
            }
            _ => {
                if v["newTab"].as_bool().unwrap_or(false) {
                    self.command(Command::New);
                }
                self.navigate(&target);
            }
        }
    }

    pub(crate) fn library_command(&mut self, cmd: &str, v: &Value) {
        let id = v["id"].as_i64().unwrap_or(0);
        let word = |key: &str| v[key].as_str().unwrap_or("");
        let failed = |r: miniweb_core::storage::StorageResult<()>| r.err().map(|_| "Не удалось сохранить".to_string());
        match cmd {
            "libSearch" => self.send_results(word("text"), v["n"].as_i64().unwrap_or(0)),
            "libPick" => self.pick(v),
            "libList" => match self.panel {
                Some(PanelKind::Bookmarks) => self.send_bookmarks(None),
                Some(PanelKind::History) => self.send_history(word("text")),
                Some(PanelKind::Downloads) => self.send_downloads(),
                _ => {}
            },
            "libEdit" => {
                let status = failed(self.storage.edit_bookmark(id, word("title"), word("folder"), word("tags")));
                self.send_bookmarks(status);
            }
            "libDelete" => {
                let status = failed(self.storage.delete_bookmark(id));
                self.send_bookmarks(status);
                self.ui_changed = true;
            }
            "libFolderNew" => {
                let status = failed(self.storage.add_folder(word("folder")));
                self.send_bookmarks(status);
            }
            "libFolderDelete" => {
                let status = failed(self.storage.delete_folder(word("folder")));
                self.send_bookmarks(status);
            }
            "libHere" => {
                let status = match self.keep_page(Some(word("folder"))) {
                    Some(_) => None,
                    None => Some("Эту страницу в избранное не добавить".to_string()),
                };
                self.send_bookmarks(status);
            }
            "libMove" => {
                let status = failed(self.storage.move_bookmark(id, word("folder")));
                self.send_bookmarks(status);
            }
            "libPropose" => self.send_proposal(v["all"].as_bool().unwrap_or(false)),
            "libSimilar" => self.send_similar(),
            "libSort" => {
                // Правила считаем заново: панель присылает только, что из предложенного отмечено.
                let chosen: Vec<i64> = v["ids"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
                let mut moves = sorting::propose(&self.storage.bookmarks().unwrap_or_default(), v["all"].as_bool().unwrap_or(false));
                moves.retain(|m| chosen.contains(&m.id));
                let status = match self.storage.sort_bookmarks(&moves) {
                    Ok(n) => format!("Переложено: {n}"),
                    Err(_) => "Не удалось сохранить".to_string(),
                };
                self.send_bookmarks(Some(status));
            }
            "libUnsort" => {
                let status = failed(self.storage.unsort_bookmarks()).unwrap_or_else(|| "Возвращено как было".to_string());
                self.send_bookmarks(Some(status));
            }
            "libExport" => {
                let list = self.storage.bookmarks().unwrap_or_default();
                let html = bookmarks::export(list.iter().map(|b| (b.url.as_str(), b.title.as_str(), b.folder.as_str(), b.tags.as_str())));
                let status = self.export("miniweb-bookmarks", "html", &html).unwrap_or_else(|why| why);
                self.send_bookmarks(Some(status));
            }
            "libImport" => {
                let html = word("text");
                let list = if html.len() > IMPORT_LIMIT { Vec::new() } else { bookmarks::parse(html) };
                let status = match self.storage.add_bookmarks(&list, now()) {
                    _ if list.is_empty() => "В файле нет ссылок или он слишком большой".to_string(),
                    Ok(n) => format!("Добавлено: {n}, уже были: {}", list.len() - n),
                    Err(_) => "Не удалось сохранить".to_string(),
                };
                self.send_bookmarks(Some(status));
                self.ui_changed = true;
            }
            "libForget" => {
                let _ = self.storage.forget(word("url"), now());
                (self.past, self.index) = (None, None);
                self.sync_soon();
                self.send_history(word("text"));
            }
            "libClear" => {
                let since = match word("period") {
                    "day" => now() - 24 * 3600,
                    "week" => now() - 7 * 24 * 3600,
                    "all" => 0,
                    _ => return,
                };
                let _ = self.storage.forget_since(since, now());
                (self.past, self.index) = (None, None);
                self.sync_soon();
                self.send_history("");
            }
            "libCancel" => {
                if let Some(op) = self.running.get(&id) {
                    let _ = unsafe { op.Cancel() };
                }
            }
            "libFolder" => self.show_download(id, false),
            "libOpen" => self.show_download(id, true),
            "libWipe" => {
                let _ = self.storage.clear_downloads();
                self.send_downloads();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::public;

    #[test]
    fn credentials_are_not_stored() {
        assert_eq!(public("https://me:pw@a.test/x@y").as_deref(), Some("https://a.test/x@y"));
        assert_eq!(public("https://a.test?u=a@b").as_deref(), Some("https://a.test?u=a@b"));
        assert_eq!(public("data:text/html,x"), None);
    }
}
