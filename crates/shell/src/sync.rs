//! Синхронизация через обычную папку (например, Google Диска): каждый компьютер пишет свой
//! зашифрованный файл и читает чужие. Ключ случайный, на диске лежит под DPAPI.
use crate::app::App;
use crate::panel::PanelKind;
use crate::secrets::After;
use crate::vault;
use miniweb_core::settings::{Module, Settings};
use miniweb_core::sync::{self as core, Ledger};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Начало файла: вид и версия.
const MAGIC: &[u8] = b"MWS1";
/// Как часто сверяться, в тактах (секундах), и когда в первый раз.
const EVERY: u64 = 300;
const FIRST: u64 = 15;
const REVEAL: Duration = Duration::from_secs(120);
const FILE_LIMIT: u64 = 20 * 1024 * 1024;

enum Done {
    /// Чужие файлы и есть ли свой.
    Read(Result<(Vec<Vec<u8>>, bool), String>),
    Written(Result<(), String>),
}

#[derive(Default)]
pub struct Sync {
    waiting: Option<Receiver<Done>>,
    /// Что записано в свой файл в прошлый раз.
    written: Option<String>,
    status: String,
    reveal: Option<(Instant, String)>,
    folders: Vec<String>,
    /// Папка, выбранная в окне Windows.
    pub(crate) picked: String,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn clock() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:02}:{:02}", t.wHour, t.wMinute)
}

fn file_name(id: &str) -> String {
    format!("miniweb-{id}.sync")
}

/// Своя подпапка внутри выбранной.
fn inside(dir: &str) -> PathBuf {
    Path::new(dir).join("miniweb")
}

fn read_others(dir: &str, own: &str) -> Result<(Vec<Vec<u8>>, bool), String> {
    if !Path::new(dir).is_dir() {
        return Err("Папка недоступна. Запущен ли Google Диск?".into());
    }
    let mut others = Vec::new();
    let mut have_own = false;
    let Ok(entries) = std::fs::read_dir(inside(dir)) else { return Ok((others, false)) };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == own {
            have_own = true;
        } else if name.starts_with("miniweb-") && name.ends_with(".sync") && entry.metadata().is_ok_and(|m| m.len() <= FILE_LIMIT) {
            others.push(std::fs::read(entry.path()).map_err(|e| format!("Не читается {name}: {e}"))?);
        }
    }
    Ok((others, have_own))
}

/// Через временный файл: недописанного никто не увидит.
fn write_own(dir: &str, name: &str, data: &[u8]) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Не записать в папку: {e}");
    if !Path::new(dir).is_dir() {
        return Err("Папка недоступна. Запущен ли Google Диск?".into());
    }
    let folder = inside(dir);
    std::fs::create_dir_all(&folder).map_err(fail)?;
    let part = folder.join(format!("{name}.part"));
    std::fs::write(&part, data).map_err(fail)?;
    std::fs::rename(&part, folder.join(name)).map_err(fail)
}

fn encrypt(key: &[u8], text: &str) -> Option<Vec<u8>> {
    Some([MAGIC, &vault::aes_seal(key, text.as_bytes())?].concat())
}

fn decrypt(key: &[u8], file: &[u8]) -> Option<Ledger> {
    let text = vault::aes_open(key, file.strip_prefix(MAGIC)?)?;
    serde_json::from_slice(&text).ok()
}

/// Где обычно лежат Google Диск (отдельная буква или папка в профиле) и OneDrive: личный раньше рабочего.
fn drive_folders() -> Vec<String> {
    let names = ["My Drive", "Мой диск", "Мій диск"];
    let mut roots: Vec<String> = ('D'..='Z').map(|c| format!("{c}:\\")).collect();
    roots.extend(std::env::var("USERPROFILE").ok());
    let google = roots.iter().flat_map(|r| names.iter().map(move |n| Path::new(r).join(n)));
    let one = ["OneDriveConsumer", "OneDrive", "OneDriveCommercial"].into_iter().filter_map(|v| std::env::var(v).ok()).map(PathBuf::from);
    let mut found: Vec<String> = Vec::new();
    for dir in google.chain(one).filter(|p| p.is_dir()).map(|p| p.to_string_lossy().into_owned()) {
        if !found.contains(&dir) {
            found.push(dir);
        }
    }
    found
}

impl App {
    fn sync_dir(&self) -> Option<String> {
        self.storage.setting("sync_dir").ok().flatten().filter(|d| !d.is_empty())
    }

    /// Ключ, расшифрованный из настроек.
    fn sync_key(&self) -> Option<Vec<u8>> {
        vault::opened(&self.storage.setting("sync_key").ok().flatten()?).and_then(|hex| vault::unhex(&hex))
    }

    pub(crate) fn sync_state(&self) -> Value {
        let locked = self.secrets.logins.iter().filter(|l| l.locked).count();
        let reveal = self.sync.reveal.as_ref().filter(|r| r.0.elapsed() < REVEAL).map(|r| r.1.as_str());
        json!({ "dir": self.sync_dir(), "status": self.sync.status, "key": reveal, "folders": self.sync.folders, "picked": self.sync.picked, "locked": locked })
    }

    /// Раз в секунду: забрать ответ фонового потока или начать новую сверку.
    pub(crate) fn sync_tick(&mut self, ticks: u64) {
        if self.sync.reveal.as_ref().is_some_and(|r| r.0.elapsed() >= REVEAL) {
            self.sync.reveal = None;
            self.ui_changed = true;
        }
        if let Some(done) = self.sync.waiting.as_ref().and_then(|w| w.try_recv().ok()) {
            self.sync.waiting = None;
            self.ui_changed = true;
            match done {
                Done::Read(Ok((files, have_own))) => self.sync_merge(files, have_own),
                Done::Written(Ok(())) => self.sync.status = format!("Синхронизировано в {}", clock()),
                Done::Read(Err(why)) | Done::Written(Err(why)) => {
                    self.sync.written = None;
                    self.sync.status = why;
                }
            }
        } else if ticks % EVERY == FIRST {
            self.sync_start();
        }
    }

    fn sync_start(&mut self) {
        // Безопасный запуск ничего не меняет.
        if self.safe || self.sync.waiting.is_some() {
            return;
        }
        let (Some(dir), Ok(Some(id))) = (self.sync_dir(), self.storage.setting("sync_id")) else { return };
        let (tx, rx) = channel();
        self.sync.waiting = Some(rx);
        // Чтение из облачной папки может надолго задуматься: окно ждать не должно.
        std::thread::spawn(move || tx.send(Done::Read(read_others(&dir, &file_name(&id)))));
    }

    /// Всё переносимое здесь и то, что сейчас трогать нельзя.
    fn sync_local(&self) -> Option<(BTreeMap<String, String>, HashSet<String>)> {
        let mut local = self.storage.sync_snapshot().ok()?;
        // Пароли под мастер-паролем и те, что не расшифровались, остаются на своём компьютере.
        let mut hidden = HashSet::new();
        if self.settings.enabled(Module::Passwords) {
            for l in self.storage.logins().ok()? {
                let key = format!("p\t{}\t{}", l.origin, l.username);
                match Some(&l).filter(|l| !l.locked).and_then(|l| vault::unprotect(&self.storage.secret(l.id).ok()??, None)) {
                    Some(password) => {
                        local.insert(key, password);
                    }
                    None => {
                        hidden.insert(key);
                    }
                }
            }
        }
        Some((local, hidden))
    }

    /// Прошлое состояние. `None` внутри — сверки ещё не было.
    fn sync_ledger(&self) -> Option<Option<Ledger>> {
        match self.storage.setting("sync_ledger").ok()?.filter(|s| !s.is_empty()) {
            None => Some(None),
            Some(sealed) => serde_json::from_str(&vault::opened(&sealed)?).ok().map(Some),
        }
    }

    /// Отмечает свои правки, вбирает чужие и отдаёт то, что надо записать и применить.
    fn sync_collect(&self, others: &[Ledger]) -> Option<(String, BTreeMap<String, Option<String>>)> {
        let (local, unreadable) = self.sync_local()?;
        let passwords = self.settings.enabled(Module::Passwords);
        let hidden = |key: &str| match key.strip_prefix("p\t") {
            Some(rest) => !passwords || unreadable.contains(key) || rest.split_once('\t').is_some_and(|(site, _)| self.site_locked(site)),
            None => false,
        };
        let previous = self.sync_ledger()?;
        let first = previous.is_none().then(|| u64::from(self.storage.setting("sync_creator").ok().flatten().as_deref() == Some("1")));
        let mut ledger = previous.unwrap_or_default();
        core::stamp(&mut ledger, &local, hidden, now_ms(), first);
        let changes = core::merge(&mut ledger, others, hidden);
        Some((serde_json::to_string(&ledger).ok()?, changes))
    }

    fn sync_merge(&mut self, files: Vec<Vec<u8>>, have_own: bool) {
        let Some(key) = self.sync_key() else { return self.sync.status = "Ключ не читается: отключите и подключите заново".into() };
        let others: Vec<Ledger> = files.iter().filter_map(|f| decrypt(&key, f)).collect();
        let foreign = files.len() - others.len();
        let Some((ledger, changes)) = self.sync_collect(&others) else { return self.sync.status = "Не удалось прочитать свои данные".into() };
        if !changes.is_empty() && !self.sync_apply(&changes) {
            // Прошлое состояние не меняем: в следующий раз попробуем снова.
            return self.sync.status = "Не всё удалось записать у себя".into();
        }
        let Some(sealed) = vault::seal(&ledger) else { return };
        if self.storage.set_setting("sync_ledger", &sealed).is_err() {
            return self.sync.status = "Не удалось сохранить настройку".into();
        }
        let note = if foreign > 0 { format!(" Файлов с другим ключом: {foreign}.") } else { String::new() };
        if have_own && self.sync.written.as_deref() == Some(&ledger) {
            self.sync.status = format!("Синхронизировано в {}.{note}", clock());
            return;
        }
        let (Some(dir), Ok(Some(id)), Some(data)) = (self.sync_dir(), self.storage.setting("sync_id"), encrypt(&key, &ledger)) else { return };
        self.sync.written = Some(ledger);
        self.sync.status = format!("Записываю…{note}");
        let (tx, rx) = channel();
        self.sync.waiting = Some(rx);
        std::thread::spawn(move || tx.send(Done::Written(write_own(&dir, &file_name(&id), &data))));
    }

    fn sync_apply(&mut self, changes: &BTreeMap<String, Option<String>>) -> bool {
        let mut ok = true;
        let (mut settings, mut sites, mut logins) = (false, false, false);
        for (key, value) in changes {
            let value = value.as_deref();
            let done = match key.split_once('\t') {
                Some(("b" | "f", _)) => self.storage.apply_bookmark_change(key, value, (now_ms() / 1000) as i64).is_ok(),
                Some(("s", name)) if core::synced_setting(name) => {
                    settings = true;
                    value.is_none_or(|v| self.storage.set_setting(name, v).is_ok())
                }
                Some(("l", host)) => {
                    sites = true;
                    let level = value.and_then(miniweb_core::blocker::Level::parse);
                    self.filtering.borrow_mut().policy.set(host, level);
                    self.storage.set_site_level(host, level).is_ok()
                }
                Some(("p", rest)) => {
                    logins = true;
                    rest.split_once('\t').is_none_or(|(site, user)| match value {
                        Some(password) => vault::protect(password, None).is_some_and(|secret| self.storage.save_logins(&[(site.to_string(), user.to_string(), secret)], false).is_ok()),
                        None => self.storage.logins().is_ok_and(|all| all.iter().filter(|l| l.origin == site && l.username == user).all(|l| self.storage.delete_login(l.id).is_ok())),
                    })
                }
                _ => true,
            };
            ok &= done;
        }
        if logins {
            ok &= self.storage.scrub().is_ok();
            self.reload_logins();
        }
        if settings {
            self.reread_settings();
        }
        if settings || sites {
            self.refresh_protection();
        }
        self.load_library();
        ok
    }

    /// Настройки поменялись не руками: перечитываем и применяем, страницы не перезагружаем.
    fn reread_settings(&mut self) {
        let Ok(fresh) = Settings::load(&self.storage) else { return };
        let passwords = fresh.enabled(Module::Passwords) != self.settings.enabled(Module::Passwords);
        self.settings = fresh;
        let editing = self.look.editing;
        self.look = crate::view::Look::load(&self.storage, false);
        self.look.editing = editing;
        self.apply_theme();
        self.apply_frame();
        self.layout();
        if passwords {
            self.passwords_switched();
        }
        let rules = self.storage.setting("custom_rules").ok().flatten().unwrap_or_default();
        if rules != self.custom_rules {
            self.filtering.borrow_mut().mine = miniweb_core::blocker::Rules::new(&rules);
            self.custom_rules = rules;
        }
    }

    pub(crate) fn sync_command(&mut self, cmd: &str, v: &Value) {
        let word = |key: &str| v[key].as_str().unwrap_or("").trim().to_string();
        self.ui_changed = true;
        match cmd {
            "syncFolders" => self.sync.folders = drive_folders(),
            "syncPick" => self.pick_folder(crate::picker::Folder::Sync, word("dir")),
            "syncNow" => {
                self.sync.written = None;
                self.sync_start();
            }
            "syncShowKey" => self.sync_guarded(After::SyncKey),
            "syncCopyKey" => {
                if let Some(code) = self.sync.reveal.as_ref().map(|r| r.1.clone()) {
                    self.copy_secret(&code, "Ключ скопирован; через 30 секунд буфер очистится");
                }
            }
            "syncCreate" => self.sync_guarded(After::SyncSetup(word("dir"), None)),
            "syncJoin" => self.sync_guarded(After::SyncSetup(word("dir"), Some(word("key")))),
            "syncOff" => {
                for key in ["sync_dir", "sync_key", "sync_id", "sync_ledger", "sync_creator"] {
                    let _ = self.storage.set_setting(key, "");
                }
                let _ = self.storage.scrub();
                self.sync = Sync { folders: std::mem::take(&mut self.sync.folders), status: "Отключено. Файлы в папке остались".into(), ..Sync::default() };
            }
            _ => {}
        }
    }

    /// Синхронизация уносит пароли из компьютера, поэтому, когда они есть, сначала спрашиваем хозяина.
    fn sync_guarded(&mut self, after: After) {
        if self.secrets.logins.is_empty() {
            self.sync_allowed(after);
        } else {
            self.ask(after, false);
        }
    }

    /// Хозяин подтверждён (или прятать нечего).
    pub(crate) fn sync_allowed(&mut self, after: After) {
        match after {
            After::SyncKey => self.sync_reveal(),
            After::SyncSetup(dir, code) => self.sync_setup(&dir, code.as_deref()),
            _ => {}
        }
        // Спрашивали в панели паролей — возвращаемся туда, откуда начали.
        if self.panel == Some(PanelKind::Passwords) {
            self.toggle_panel(PanelKind::Settings);
        }
        self.ui_changed = true;
    }

    fn sync_reveal(&mut self) {
        if let Some(key) = self.sync_key() {
            self.sync.reveal = Some((Instant::now(), miniweb_core::sync::code(&key)));
        }
    }

    fn sync_setup(&mut self, dir: &str, code: Option<&str>) {
        if !Path::new(dir).is_absolute() || !Path::new(dir).is_dir() {
            return self.sync.status = "Такой папки нет".into();
        }
        let key = match code {
            None => vault::random::<16>().map(|k| k.to_vec()),
            Some(code) => miniweb_core::sync::decode(code),
        };
        let Some(key) = key else { return self.sync.status = "Это не ключ: нужно 26 букв и цифр".into() };
        if code.is_some() {
            // Проверяем ключ на уже лежащих файлах, чтобы опечатка не завела вторую, отдельную копию.
            match read_others(dir, "") {
                Ok((files, _)) if files.iter().any(|f| decrypt(&key, f).is_some()) => {}
                Ok((files, _)) if files.is_empty() => return self.sync.status = "В папке пока нет файла первого компьютера. Подождите, пока Диск его скачает".into(),
                Ok(_) => return self.sync.status = "Ключ не подходит к файлам в этой папке".into(),
                Err(why) => return self.sync.status = why,
            }
        }
        let (Some(sealed), Some(id)) = (vault::seal(&vault::hex(&key)), vault::random::<8>()) else { return };
        let values = [("sync_dir", dir.to_string()), ("sync_key", sealed), ("sync_id", vault::hex(&id)), ("sync_ledger", String::new()), ("sync_creator", u8::from(code.is_none()).to_string())];
        if values.iter().any(|(k, v)| self.storage.set_setting(k, v).is_err()) {
            return self.sync.status = "Не удалось сохранить настройку".into();
        }
        self.sync.written = None;
        self.sync.waiting = None;
        if code.is_none() {
            self.sync_reveal();
        }
        self.sync.status = "Синхронизирую…".into();
        self.sync_start();
    }

    /// При выходе дописываем свои последние правки; чужие заберём при следующем запуске.
    pub(crate) fn sync_flush(&mut self) {
        if self.safe {
            return;
        }
        let (Some(dir), Ok(Some(id)), Some(key), Some(Some(_))) = (self.sync_dir(), self.storage.setting("sync_id"), self.sync_key(), self.sync_ledger()) else { return };
        let Some((ledger, _)) = self.sync_collect(&[]) else { return };
        if self.sync.written.as_deref() == Some(&ledger) {
            return;
        }
        if let (Some(sealed), Some(data)) = (vault::seal(&ledger), encrypt(&key, &ledger)) {
            if self.storage.set_setting("sync_ledger", &sealed).is_ok() {
                let _ = write_own(&dir, &file_name(&id), &data);
            }
        }
    }
}
