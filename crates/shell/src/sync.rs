//! Синхронизация через обычную папку (например, Google Диска): каждый компьютер пишет свой
//! зашифрованный файл и читает чужие; история идёт вторым файлом (`core::history`). Ключ случайный, на диске лежит под DPAPI.
use crate::app::App;
use crate::panel::PanelKind;
use crate::secrets::After;
use crate::vault;
use miniweb_core::blocker::Level;
use miniweb_core::history::History;
use miniweb_core::settings::{Module, Settings};
use miniweb_core::sync::{self as core, Ledger, Start};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Начало файла: вид и версия.
const MAGIC: &[u8] = b"MWS1";
/// То же для файла истории. Незнакомое начало (версия новее) пропускается.
const HISTORY_MAGIC: &[u8] = b"MWH1";
/// Как часто сверяться, в тактах (секундах), и когда в первый раз.
const EVERY: u64 = 300;
const FIRST: u64 = 15;
/// Как часто отмечать свои правки на месте, без папки.
const NOTE: u64 = 60;
const REVEAL: Duration = Duration::from_secs(120);
/// Столько ждём облачную папку, прежде чем сказать, что она не отвечает.
const SLOW: Duration = Duration::from_secs(90);
/// И столько — при выходе: окно не должно висеть из-за Диска.
const AT_EXIT: Duration = Duration::from_secs(3);
const FILE_LIMIT: u64 = 20 * 1024 * 1024;
/// Что зашифровано в `sync_check`: по нему узнаём прежний ключ, не храня его.
const CHECK: &[u8] = b"miniweb";

enum Done {
    Read(Result<Files, String>),
    Written(Result<(), String>),
    /// Папка и ключ проверены: папка, ключ, создаём ли новый.
    Checked(String, Vec<u8>, bool, Result<(), String>),
}

#[derive(Default)]
struct Files {
    others: Vec<Vec<u8>>,
    own: Option<Vec<u8>>,
    history: Vec<Vec<u8>>,
    own_history: Option<Vec<u8>>,
}

#[derive(Default)]
pub struct Sync {
    waiting: Option<(Receiver<Done>, Instant)>,
    /// Идёт поиск папок Диска.
    finding: Option<Receiver<Vec<String>>>,
    /// Отпечаток того, что записано в свой файл. Сам журнал с паролями в памяти не держим.
    written: Option<u64>,
    /// То же для файла истории, и отпечаток прочитанных файлов истории.
    history_written: Option<u64>,
    history_seen: Option<u64>,
    /// Пока писали, появилось что переписать.
    again: bool,
    /// Отпечатки своих данных и чужих файлов при прошлой сверке: без перемен не расшифровываем.
    seen: Option<(u64, u64)>,
    /// Отпечаток своих данных, когда их в последний раз отметили в журнале.
    noted: u64,
    status: String,
    /// Предупреждение прошлой сверки, чтобы запись своего файла его не затёрла.
    note: String,
    reveal: Option<(Instant, String)>,
    folders: Vec<String>,
    /// Папка, выбранная в окне Windows, и который это выбор.
    pub(crate) picked: String,
    pub(crate) picks: u32,
}

/// Что получилось при сверке, ещё не записанное.
struct Collected {
    ledger: Ledger,
    previous: Ledger,
    first: bool,
    changes: BTreeMap<String, Option<String>>,
}

fn fingerprint(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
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

fn history_name(id: &str) -> String {
    format!("miniweb-{id}.history")
}

/// Своя подпапка внутри выбранной.
fn inside(dir: &str) -> PathBuf {
    Path::new(dir).join("miniweb")
}

fn read_files(dir: &str, own: &str) -> Result<Files, String> {
    if !Path::new(dir).is_dir() {
        return Err("Папка недоступна. Запущен ли Google Диск?".into());
    }
    let mut files = Files::default();
    let own_history = Path::new(own).with_extension("history");
    let Ok(entries) = std::fs::read_dir(inside(dir)) else { return Ok(files) };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let history = name.ends_with(".history");
        if name.starts_with("miniweb-") && (history || name.ends_with(".sync")) && entry.metadata().is_ok_and(|m| m.len() <= FILE_LIMIT) {
            let data = std::fs::read(entry.path()).map_err(|e| format!("Не читается {name}: {e}"))?;
            if name == own {
                files.own = Some(data);
            } else if own_history.as_os_str() == name.as_str() {
                files.own_history = Some(data);
            } else if history {
                files.history.push(data);
            } else {
                files.others.push(data);
            }
        }
    }
    Ok(files)
}

/// Через временный файл: недописанного никто не увидит. Имя у каждой записи своё.
fn write_own(dir: &str, name: &str, data: &[u8]) -> Result<(), String> {
    static WRITES: AtomicU32 = AtomicU32::new(0);
    let fail = |e: std::io::Error| format!("Не записать в папку: {e}");
    if !Path::new(dir).is_dir() {
        return Err("Папка недоступна. Запущен ли Google Диск?".into());
    }
    let folder = inside(dir);
    std::fs::create_dir_all(&folder).map_err(fail)?;
    let part = folder.join(format!("{name}.{}-{}.part", std::process::id(), WRITES.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&part, data).and_then(|()| std::fs::rename(&part, folder.join(name))).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        fail(e)
    })
}

/// Годится ли папка, а для подключения — и ключ: опечатка не должна завести вторую, отдельную копию.
fn check_folder(dir: &str, key: &[u8], creating: bool) -> Result<(), String> {
    if !Path::new(dir).is_dir() {
        return Err("Такой папки нет".into());
    }
    if creating {
        return Ok(());
    }
    let files = read_files(dir, "")?.others;
    if files.iter().any(|f| decrypt(key, f).is_some()) {
        Ok(())
    } else if files.is_empty() {
        Err("В папке пока нет файла первого компьютера. Подождите, пока Диск его скачает".into())
    } else {
        Err("Ключ не подходит к файлам в этой папке".into())
    }
}

fn encrypt(key: &[u8], text: &str) -> Option<Vec<u8>> {
    seal_file(MAGIC, key, text)
}

fn seal_file(magic: &[u8], key: &[u8], text: &str) -> Option<Vec<u8>> {
    Some([magic, &vault::aes_seal(key, text.as_bytes())?].concat())
}

fn open_history(key: &[u8], file: &[u8]) -> Option<History> {
    let text = vault::aes_open(key, file.strip_prefix(HISTORY_MAGIC)?)?;
    serde_json::from_slice(&text).ok()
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
        json!({ "dir": self.sync_dir(), "status": self.sync.status, "key": reveal, "folders": self.sync.folders, "picked": self.sync.picked, "picks": self.sync.picks, "locked": locked })
    }

    fn sync_start_job(&mut self, job: impl FnOnce() -> Done + Send + 'static) {
        let (tx, rx) = channel();
        self.sync.waiting = Some((rx, Instant::now()));
        std::thread::spawn(move || tx.send(job()));
    }

    /// Раз в секунду: забрать ответ фонового потока или начать новую сверку.
    pub(crate) fn sync_tick(&mut self, ticks: u64) {
        if self.sync.reveal.as_ref().is_some_and(|r| r.0.elapsed() >= REVEAL) {
            self.sync.reveal = None;
            self.ui_changed = true;
        }
        if let Some(found) = self.sync.finding.as_ref().and_then(|f| f.try_recv().ok()) {
            (self.sync.finding, self.sync.folders) = (None, found);
            self.ui_changed = true;
        }
        if ticks % NOTE == NOTE / 2 && self.sync_dir().is_some() {
            let now = self.sync_fingerprint();
            if now.is_some_and(|f| f != self.sync.noted) {
                self.sync_note();
            }
        }
        if let Some((waiting, since)) = &self.sync.waiting {
            let slow = since.elapsed() >= SLOW;
            match waiting.try_recv() {
                Ok(done) => self.sync_done(done),
                // Второй поток не заводим: тот, что завис, ещё может дождаться.
                Err(_) if slow && self.sync.status != "Диск не отвечает" => {
                    self.sync.status = "Диск не отвечает".into();
                    self.ui_changed = true;
                }
                Err(_) => {}
            }
        } else if ticks % EVERY == FIRST {
            self.sync_start();
        }
    }

    fn sync_done(&mut self, done: Done) {
        self.sync.waiting = None;
        self.ui_changed = true;
        match done {
            Done::Read(Ok(files)) => self.sync_merge(files),
            Done::Written(Ok(())) => {
                self.sync.status = format!("Синхронизировано в {}.{}", clock(), self.sync.note);
                // Пока писали, что-то велели переписать.
                if std::mem::take(&mut self.sync.again) {
                    self.sync_start();
                }
            }
            Done::Checked(dir, key, creating, Ok(())) => self.sync_connect(&dir, &key, creating),
            Done::Read(Err(why)) | Done::Written(Err(why)) | Done::Checked(.., Err(why)) => {
                // Одна и та же беда каждые пять минут — одна строка.
                if self.sync.status != why {
                    crate::journal::note(&format!("Синхронизация: {why}"));
                }
                (self.sync.written, self.sync.history_written) = (None, None);
                self.sync.status = why;
            }
        }
    }

    /// Что-то надо переписать в папке, не дожидаясь срока.
    pub(crate) fn sync_soon(&mut self) {
        self.sync.again = self.sync.waiting.is_some();
        self.sync_start();
    }

    /// Вбирает чужую историю и возвращает свой файл, если его пора переписать. Выключенный модуль
    /// «История» не читает и не пишет ничего.
    fn sync_history(&mut self, key: &[u8], files: &Files) -> Option<Vec<u8>> {
        if !self.settings.enabled(Module::History) {
            return None;
        }
        let now = crate::library::now();
        let incoming = fingerprint((&files.history, &files.own_history));
        if self.sync.history_seen != Some(incoming) {
            let mut others: Vec<History> = files.history.iter().filter_map(|f| open_history(key, f)).collect();
            // Из своего файла берём только отметки об очистке: базу могли вернуть из старой копии.
            others.extend(files.own_history.as_deref().and_then(|f| open_history(key, f)).map(|h| History { visits: Vec::new(), ..h }));
            let since = self.storage.setting("sync_since").ok().flatten().and_then(|s| s.parse().ok()).unwrap_or(0);
            match self.storage.history_import(&others, since, now) {
                Ok(changed) => {
                    self.sync.history_seen = Some(incoming);
                    if changed {
                        (self.past, self.index) = (None, None);
                        if self.panel == Some(PanelKind::History) {
                            self.post_side_message(json!({ "reply": "historyChanged" }));
                        }
                    }
                }
                Err(e) => crate::journal::note(&format!("Синхронизация истории: {e}")),
            }
        }
        self.sync_history_file(key, files.own_history.is_some())
    }

    fn sync_history_file(&mut self, key: &[u8], have_own: bool) -> Option<Vec<u8>> {
        if !self.settings.enabled(Module::History) {
            return None;
        }
        let text = serde_json::to_string(&self.storage.history_export(crate::library::now()).ok()?).ok()?;
        let print = fingerprint(&text);
        if have_own && self.sync.history_written == Some(print) {
            return None;
        }
        let data = seal_file(HISTORY_MAGIC, key, &text)?;
        self.sync.history_written = Some(print);
        Some(data)
    }

    fn sync_start(&mut self) {
        // Безопасный запуск ничего не меняет.
        if self.safe || self.sync.waiting.is_some() {
            return;
        }
        let (Some(dir), Ok(Some(id))) = (self.sync_dir(), self.storage.setting("sync_id")) else { return };
        // Чтение из облачной папки может надолго задуматься: окно ждать не должно.
        self.sync_start_job(move || Done::Read(read_files(&dir, &file_name(&id))));
    }

    /// Отпечаток всего переносимого, без расшифровки паролей: изменилось ли что-то.
    fn sync_fingerprint(&self) -> Option<u64> {
        let mut logins = Vec::new();
        for l in self.storage.logins().ok()? {
            logins.push((self.storage.secret(l.id).ok()?, l.origin, l.username, l.locked));
        }
        Some(fingerprint((self.storage.sync_snapshot().ok()?, logins)))
    }

    /// Ключи паролей, которые сейчас под мастер-паролем.
    pub(crate) fn locked_keys(&self) -> Option<HashSet<String>> {
        Some(self.storage.logins().ok()?.into_iter().filter(|l| l.locked).map(|l| format!("p\t{}\t{}", l.origin, l.username)).collect())
    }

    pub(crate) fn under_master(&self, key: &str, locked: &HashSet<String>) -> bool {
        key.strip_prefix("p\t").and_then(|r| r.split_once('\t')).is_some_and(|(site, _)| locked.contains(key) || self.site_locked(site))
    }

    /// Всё переносимое здесь и пароли, которые есть, но не расшифровались.
    pub(crate) fn sync_local(&self) -> Option<(BTreeMap<String, String>, HashSet<String>)> {
        let mut local = self.storage.sync_snapshot().ok()?;
        let mut broken = HashSet::new();
        if self.settings.enabled(Module::Passwords) {
            for l in self.storage.logins().ok()?.into_iter().filter(|l| !l.locked) {
                let key = format!("p\t{}\t{}", l.origin, l.username);
                match self.storage.secret(l.id).ok().flatten().and_then(|s| vault::unprotect(&s, None)) {
                    Some(password) => {
                        local.insert(key, password);
                    }
                    None => {
                        broken.insert(key);
                    }
                }
            }
        }
        Some((local, broken))
    }

    /// Прошлое состояние. `None` внутри — сверки ещё не было.
    fn sync_ledger(&self) -> Option<Option<Ledger>> {
        match self.storage.setting("sync_ledger").ok()?.filter(|s| !s.is_empty()) {
            None => Some(None),
            Some(sealed) => serde_json::from_str(&vault::opened(&sealed)?).ok().map(Some),
        }
    }

    fn save_ledger(&self, ledger: &Ledger) -> bool {
        serde_json::to_string(ledger).ok().and_then(|text| vault::seal(&text)).is_some_and(|sealed| self.storage.set_setting("sync_ledger", &sealed).is_ok())
    }

    fn sync_start_kind(&self, previous: &Option<Ledger>) -> Start {
        match previous {
            Some(_) => Start::Later,
            None if self.storage.setting("sync_creator").ok().flatten().as_deref() == Some("1") => Start::Created,
            None => Start::Joined,
        }
    }

    /// Отмечает свои правки и вбирает чужие; ничего не записывает.
    fn sync_collect(&self, others: &[Ledger]) -> Option<Collected> {
        let (local, broken) = self.sync_local()?;
        let locked = self.locked_keys()?;
        let passwords = self.settings.enabled(Module::Passwords);
        let hidden = |key: &str| key.starts_with("p\t") && (!passwords || self.under_master(key, &locked));
        let previous = self.sync_ledger()?;
        let start = self.sync_start_kind(&previous);
        let previous = previous.unwrap_or_default();
        let mut ledger = previous.clone();
        core::forget(&mut ledger, |key| self.under_master(key, &locked));
        let changes = core::reconcile(&mut ledger, &local, others, hidden, |key| broken.contains(key), now_ms(), start);
        Some(Collected { ledger, previous, first: start != Start::Later, changes })
    }

    /// Отмечает свои правки в журнале на месте: временем правки должно стать время правки, а не тот час,
    /// когда дошли до Диска. До первой сверки отмечать нечего.
    pub(crate) fn sync_note(&mut self) {
        if self.safe || !matches!(self.sync_ledger(), Some(Some(_))) {
            return;
        }
        let Some(now) = self.sync_fingerprint() else { return };
        let Some(got) = self.sync_collect(&[]) else { return };
        if got.ledger == got.previous || self.save_ledger(&got.ledger) {
            self.sync.noted = now;
        }
    }

    /// Пароль ушёл под мастер-пароль: убираем его из журнала и переписываем свой файл. Отметку «удалено»
    /// не ставим — иначе он стёрся бы и на других компьютерах. `true`: он уже мог уйти в папку.
    pub(crate) fn sync_forget_locked(&mut self) -> bool {
        let (Some(Some(mut ledger)), Some(locked)) = (self.sync_ledger(), self.locked_keys()) else { return false };
        if !core::forget(&mut ledger, |key| self.under_master(key, &locked)) || !self.save_ledger(&ledger) {
            return false;
        }
        let _ = self.storage.scrub();
        (self.sync.written, self.sync.seen) = (None, None);
        self.sync_soon();
        true
    }

    fn sync_merge(&mut self, files: Files) {
        let Some(key) = self.sync_key() else { return self.sync.status = "Ключ не читается: отключите и подключите заново".into() };
        let history = self.sync_history(&key, &files);
        let main = self.sync_records(&key, files);
        let (Some(dir), Ok(Some(id))) = (self.sync_dir(), self.storage.setting("sync_id")) else { return };
        let writes: Vec<(String, Vec<u8>)> = main.map(|d| (file_name(&id), d)).into_iter().chain(history.map(|d| (history_name(&id), d))).collect();
        if !writes.is_empty() {
            self.sync.status = format!("Записываю…{}", self.sync.note);
            self.sync_start_job(move || Done::Written(writes.iter().try_for_each(|(name, data)| write_own(&dir, name, data))));
        }
    }

    /// Всё, кроме истории. Возвращает свой файл, если его пора переписать.
    fn sync_records(&mut self, key: &[u8], files: Files) -> Option<Vec<u8>> {
        let have_own = files.own.is_some();
        let incoming = fingerprint((&files.others, &files.own));
        if have_own && self.sync.written.is_some() && self.sync_fingerprint().map(|local| (local, incoming)) == self.sync.seen {
            self.sync.status = format!("Синхронизировано в {}.{}", clock(), self.sync.note);
            return None;
        }
        let mut others: Vec<Ledger> = files.others.iter().filter_map(|f| decrypt(key, f)).collect();
        let unread = files.others.len() - others.len();
        self.sync.note = if unread > 0 { format!(" Не прочитано файлов: {unread} (не докачан или другой ключ).") } else { String::new() };
        // Свой файл тоже читаем: базу могли вернуть из старой копии, и новое осталось только там.
        others.extend(files.own.as_deref().and_then(|f| decrypt(key, f)));
        let Some(previous) = self.sync_ledger() else { return self.sync_failed("Не удалось прочитать свои данные") };
        // Без чужого файла подключившемуся сверять не с чем: ждём, ничего не отмечая.
        if others.is_empty() && self.sync_start_kind(&previous) == Start::Joined {
            return self.sync_failed(&format!("Жду файл первого компьютера.{}", self.sync.note));
        }
        let Some(mut got) = self.sync_collect(&others) else { return self.sync_failed("Не удалось прочитать свои данные") };
        // Изменения и журнал пишутся разом: иначе после сбоя чужое сочлось бы своей свежей правкой.
        if !got.changes.is_empty() || got.first || got.ledger != got.previous {
            if self.storage.begin().is_err() {
                return self.sync_failed("Не удалось сохранить настройку");
            }
            let failed = self.sync_write_changes(&got.changes);
            // Что не записалось, в журнале остаётся прежним: попробуем в следующий раз, остальное не ждёт.
            for key in &failed {
                match got.previous.get(key) {
                    Some(old) => got.ledger.insert(key.clone(), old.clone()),
                    None => got.ledger.remove(key),
                };
            }
            let saved = self.save_ledger(&got.ledger);
            if self.storage.commit().is_err() || !saved {
                return self.sync_failed("Не удалось сохранить настройку");
            }
            if !failed.is_empty() {
                self.sync.note += &format!(" Не записано у себя: {}.", failed.len());
            }
            self.sync_applied(&got.changes);
        }
        let text = serde_json::to_string(&got.ledger).ok()?;
        let print = fingerprint(&text);
        let local = self.sync_fingerprint();
        self.sync.seen = local.map(|local| (local, incoming));
        self.sync.noted = local.unwrap_or_default();
        if have_own && self.sync.written == Some(print) {
            self.sync.status = format!("Синхронизировано в {}.{}", clock(), self.sync.note);
            return None;
        }
        let data = encrypt(key, &text)?;
        self.sync.written = Some(print);
        Some(data)
    }

    fn sync_failed(&mut self, why: &str) -> Option<Vec<u8>> {
        self.sync.status = why.into();
        None
    }

    /// Пишет чужие изменения в базу. Возвращает ключи тех, что не записались.
    pub(crate) fn sync_write_changes(&mut self, changes: &BTreeMap<String, Option<String>>) -> Vec<String> {
        let mut failed = Vec::new();
        for (key, value) in changes {
            let value = value.as_deref();
            let done = match key.split_once('\t') {
                Some(("b" | "d" | "f" | "c", _)) => self.storage.apply_bookmark_change(key, value, (now_ms() / 1000) as i64).is_ok(),
                Some(("s", name)) if core::synced_setting(name) => value.is_none_or(|v| self.storage.set_setting(name, v).is_ok()),
                Some(("l", host)) => self.storage.set_site_level(host, value.and_then(Level::parse)).is_ok(),
                Some(("p", rest)) => rest.split_once('\t').is_none_or(|(site, user)| match value {
                    Some(password) => vault::protect(password, None).is_some_and(|secret| self.storage.save_logins(&[(site.to_string(), user.to_string(), secret)], false).is_ok()),
                    None => self.storage.logins().is_ok_and(|all| all.iter().filter(|l| l.origin == site && l.username == user).all(|l| self.storage.delete_login(l.id).is_ok())),
                }),
                _ => true,
            };
            if !done {
                failed.push(key.clone());
            }
        }
        failed
    }

    /// Записанное в базу доводим до программы.
    pub(crate) fn sync_applied(&mut self, changes: &BTreeMap<String, Option<String>>) {
        let any = |kind: &str| changes.keys().any(|k| k.starts_with(kind));
        if any("p\t") {
            let _ = self.storage.scrub();
            self.reload_logins();
        }
        if any("s\t") {
            self.reread_settings();
        }
        if any("l\t") {
            for (key, value) in changes {
                if let Some(host) = key.strip_prefix("l\t") {
                    self.filtering.borrow_mut().policy.set(host, value.as_deref().and_then(Level::parse));
                }
            }
        }
        if any("s\t") || any("l\t") {
            self.refresh_protection();
        }
        if any("d\t") {
            self.ui_changed = true;
        }
        if any("c\t") {
            self.ui_changed = true;
            // Ролики пришедшего канала проверяем сразу, а не через сутки.
            self.subs_check();
        }
        if any("b\t") || any("f\t") {
            if self.panel == Some(PanelKind::Bookmarks) {
                self.send_bookmarks(None);
            }
            self.ui_changed = true;
        }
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
            "syncFolders" => {
                // Отключённый сетевой диск отвечает долго: ищем в стороне.
                let (tx, rx) = channel();
                self.sync.finding = Some(rx);
                std::thread::spawn(move || tx.send(drive_folders()));
            }
            "syncPick" => self.pick_folder(crate::picker::Folder::Sync, word("dir")),
            "syncNow" => {
                (self.sync.written, self.sync.seen) = (None, None);
                (self.sync.history_written, self.sync.history_seen) = (None, None);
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
                self.sync_note();
                // Журнал и номер остаются: при подключении тем же ключом продолжим, а не начнём заново.
                if let Some(check) = self.sync_key().and_then(|key| vault::aes_seal(&key, CHECK)) {
                    let _ = self.storage.set_setting("sync_check", &vault::hex(&check));
                }
                for key in ["sync_dir", "sync_key"] {
                    let _ = self.storage.set_setting(key, "");
                }
                let _ = self.storage.scrub();
                self.sync = Sync { folders: std::mem::take(&mut self.sync.folders), status: "Отключено. Файлы в папке остались".into(), ..Sync::default() };
            }
            _ => {}
        }
    }

    /// Синхронизация уносит пароли из компьютера, а ключ открывает и уже записанные в папку, поэтому,
    /// когда они есть, сначала спрашиваем хозяина. Есть ли они, говорят база и журнал, а не модуль.
    fn sync_guarded(&mut self, after: After) {
        let none_here = self.storage.logins().is_ok_and(|l| l.is_empty());
        let none_sent = self.sync_ledger().is_some_and(|l| l.is_none_or(|l| !l.iter().any(|(k, e)| k.starts_with("p\t") && e.v.is_some())));
        if none_here && none_sent {
            self.sync_allowed(after);
        } else if !self.settings.enabled(Module::Passwords) {
            // Без модуля спросить мастер-пароль негде.
            self.sync.status = "Есть сохранённые пароли, а модуль «Пароли» выключен. Включите его, чтобы получить ключ или подключить папку".into();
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
        if !Path::new(dir).is_absolute() {
            return self.sync.status = "Такой папки нет".into();
        }
        let key = match code {
            None => vault::random::<16>().map(|k| k.to_vec()),
            Some(code) => miniweb_core::sync::decode(code),
        };
        let Some(key) = key else { return self.sync.status = "Это не ключ: нужно 26 букв и цифр".into() };
        let (dir, creating) = (dir.to_string(), code.is_none());
        self.sync.status = "Проверяю папку…".into();
        // Папка облачная: проверяем тоже в стороне.
        self.sync_start_job(move || {
            let checked = check_folder(&dir, &key, creating);
            Done::Checked(dir, key, creating, checked)
        });
    }

    fn sync_connect(&mut self, dir: &str, key: &[u8], creating: bool) {
        let stored = |name: &str| self.storage.setting(name).ok().flatten().unwrap_or_default();
        // Тот же ключ, что был до отключения: продолжаем с прежним журналом и своим файлом.
        let same = vault::unhex(&stored("sync_check")).is_some_and(|check| vault::aes_open(key, &check).is_some())
            && !stored("sync_id").is_empty()
            && matches!(self.sync_ledger(), Some(Some(_)));
        let Some(sealed) = vault::seal(&vault::hex(key)) else { return };
        let mut values = vec![("sync_dir", dir.to_string()), ("sync_key", sealed)];
        if !same {
            let (Some(id), Some(check)) = (vault::random::<8>(), vault::aes_seal(key, CHECK)) else { return };
            // Очистки истории, сделанные раньше этого часа, свою историю здесь не тронут.
            let _ = self.storage.reset_history_sync();
            values.push(("sync_since", crate::library::now().to_string()));
            values.extend([("sync_id", vault::hex(&id)), ("sync_ledger", String::new()), ("sync_creator", u8::from(creating).to_string()), ("sync_check", vault::hex(&check))]);
        }
        if values.iter().any(|(k, v)| self.storage.set_setting(k, v).is_err()) {
            return self.sync.status = "Не удалось сохранить настройку".into();
        }
        (self.sync.written, self.sync.seen) = (None, None);
        (self.sync.history_written, self.sync.history_seen) = (None, None);
        if creating {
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
        self.sync_note();
        let (Some(dir), Ok(Some(id)), Some(key)) = (self.sync_dir(), self.storage.setting("sync_id"), self.sync_key()) else { return };
        let mut writes = Vec::new();
        if let Some(Some(ledger)) = self.sync_ledger() {
            let Ok(text) = serde_json::to_string(&ledger) else { return };
            if self.sync.written != Some(fingerprint(&text)) {
                writes.extend(encrypt(&key, &text).map(|d| (file_name(&id), d)));
            }
        }
        writes.extend(self.sync_history_file(&key, true).map(|d| (history_name(&id), d)));
        if writes.is_empty() {
            return;
        }
        let running = self.sync.waiting.take();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // Начатую запись пропускаем вперёд: более старое не должно лечь поверх.
            if let Some((running, _)) = running {
                let _ = running.recv();
            }
            tx.send(writes.iter().try_for_each(|(name, data)| write_own(&dir, name, data)))
        });
        // Диск завис — не держим окно: допишем при следующем запуске.
        let _ = rx.recv_timeout(AT_EXIT);
    }
}
