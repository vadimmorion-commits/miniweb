//! Копия своих данных в один файл под своим паролем и восстановление из неё. Восстановление ничего не
//! удаляет и не затирает пароли: то же, что подключение второго компьютера.
use crate::app::App;
use crate::panel::PanelKind;
use crate::secrets::After;
use crate::vault;
use base64::Engine as _;
use miniweb_core::passwords::SECOND;
use miniweb_core::settings::{Module, Settings};
use miniweb_core::sync::{self as core, Entry, Ledger, Start};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Начало файла: вид и версия. Дальше соль и шифртекст, всё строками — панель читает файл как текст.
const MAGIC: &str = "MWB1";
const MIN_PASSWORD: usize = 8;
const LIMIT: usize = 20 * 1024 * 1024;

/// Что лежит в копии: переносимые записи и пароли, защищённые мастер-паролем.
#[derive(Clone, Default)]
pub struct Contents {
    data: BTreeMap<String, String>,
    locked: Vec<(String, String, String)>,
}

fn close(password: &str, contents: &Contents) -> Option<String> {
    let salt = vault::salt()?;
    let text = json!({ "data": contents.data, "locked": contents.locked }).to_string();
    let sealed = vault::aes_seal(&vault::master_key(password, &salt)?, text.as_bytes())?;
    Some(format!("{MAGIC}\n{salt}\n{}\n", base64::engine::general_purpose::STANDARD.encode(sealed)))
}

fn open(password: &str, file: &str) -> Result<Contents, &'static str> {
    const NOT_OURS: &str = "Это не файл копии miniweb";
    let mut lines = file.lines();
    let (Some(MAGIC), Some(salt), Some(sealed)) = (lines.next(), lines.next(), lines.next()) else { return Err(NOT_OURS) };
    let sealed = base64::engine::general_purpose::STANDARD.decode(sealed).map_err(|_| NOT_OURS)?;
    let key = vault::master_key(password, salt).ok_or(NOT_OURS)?;
    let text = vault::aes_open(&key, &sealed).ok_or("Пароль копии не подходит (или файл повреждён)")?;
    let mut value: Value = serde_json::from_slice(&text).map_err(|_| NOT_OURS)?;
    Ok(Contents {
        data: serde_json::from_value(value["data"].take()).map_err(|_| NOT_OURS)?,
        locked: serde_json::from_value(value["locked"].take()).map_err(|_| NOT_OURS)?,
    })
}

/// Имя записи для второго пароля: «имя (второй пароль)», дальше с номером.
fn second(name: &str, n: usize) -> String {
    let number = if n == 1 { String::new() } else { format!(" {n}") };
    format!("{name}{SECOND}{number})")
}

/// Свой пароль остаётся главным: другой из копии ложится рядом, а не поверх.
fn keep_mine(data: &mut BTreeMap<String, String>, local: &BTreeMap<String, String>) {
    let clashes: Vec<String> = data.iter().filter(|(k, v)| k.starts_with("p\t") && local.get(*k).is_some_and(|mine| mine != *v)).map(|(k, _)| k.clone()).collect();
    for key in clashes {
        let Some(value) = data.remove(&key) else { continue };
        if let Some(name) = (1..).map(|n| second(&key, n)).find(|name| local.get(name).or_else(|| data.get(name)).is_none_or(|held| *held == value)) {
            data.insert(name, value);
        }
    }
}

impl App {
    pub(crate) fn backup_command(&mut self, cmd: &str, v: &Value) {
        let word = |key: &str| v[key].as_str().unwrap_or("");
        self.ui_changed = true;
        self.backup_status.clear();
        let password = word("password");
        match cmd {
            "bkSave" if password.chars().count() < MIN_PASSWORD => self.backup_status = format!("Пароль копии — не меньше {MIN_PASSWORD} знаков"),
            "bkSave" => {
                // Пароли уходят из программы: как и при выгрузке, сначала спрашиваем хозяина.
                // Есть ли они, говорит база: список в памяти пуст и тогда, когда при запуске не прочитался.
                let Ok(logins) = self.storage.logins() else { return self.backup_status = "Не удалось прочитать свои данные".into() };
                if logins.is_empty() || !self.settings.enabled(Module::Passwords) {
                    self.backup_save(password);
                } else {
                    let locked = logins.iter().any(|l| l.locked);
                    self.ask(After::Backup(password.to_string()), locked);
                }
            }
            "bkLoad" => {
                let replace = v["replace"].as_bool().unwrap_or(false);
                let file = word("text");
                match open(password, if file.len() <= LIMIT { file } else { "" }) {
                    // Защищённые пароли лягут обратно только под мастер-пароль этого компьютера.
                    Ok(contents) if !contents.locked.is_empty() && self.settings.enabled(Module::Passwords) => self.ask(After::Restore(contents, replace), true),
                    Ok(contents) => self.restore(contents, replace),
                    Err(why) => self.backup_status = why.into(),
                }
            }
            _ => {}
        }
    }

    pub(crate) fn backup_save(&mut self, password: &str) {
        let Some((data, broken)) = self.sync_local() else { return self.backup_status = "Не удалось прочитать свои данные".into() };
        let mut contents = Contents { data, locked: Vec::new() };
        let mut lost = broken.len();
        for l in self.secrets.logins.clone().into_iter().filter(|l| l.locked && self.settings.enabled(Module::Passwords)) {
            match self.password(l.id) {
                Some(password) => contents.locked.push((l.origin, l.username, password)),
                None => lost += 1,
            }
        }
        let passwords = contents.data.keys().filter(|k| k.starts_with("p\t")).count() + contents.locked.len();
        let bookmarks = contents.data.keys().filter(|k| k.starts_with("b\t")).count();
        let Some(file) = close(password, &contents) else { return self.backup_status = "Не удалось зашифровать копию".into() };
        let done = match self.export("miniweb-copy", "mwb", &file) {
            Ok(done) => done,
            Err(why) => {
                self.backup_status = format!("Копия не сохранена. {why}");
                return self.backup_back();
            }
        };
        let mut status = format!("{done}. Избранное: {bookmarks}, паролей: {passwords}.");
        if lost > 0 {
            status += &format!(" Не расшифрованы: {lost}.");
        }
        if !self.settings.enabled(Module::Passwords) && !self.secrets.logins.is_empty() {
            status += " Пароли не вошли: модуль «Пароли» выключен.";
        }
        self.backup_status = status;
        self.backup_back();
    }

    /// Спрашивали в панели паролей — возвращаемся в настройки, где начали.
    fn backup_back(&mut self) {
        if self.panel == Some(PanelKind::Passwords) {
            self.toggle_panel(PanelKind::Settings);
        }
        self.ui_changed = true;
    }

    /// `replace` — значения из копии заменяют и нынешние; иначе добавляется только то, чего нет.
    pub(crate) fn restore(&mut self, contents: Contents, replace: bool) {
        if self.safe {
            return self.backup_status = "В безопасном запуске не восстанавливаем".into();
        }
        let (Some((local, broken)), Some(locked)) = (self.sync_local(), self.locked_keys()) else { return self.backup_status = "Не удалось прочитать свои данные".into() };
        let passwords = self.settings.enabled(Module::Passwords);
        let skipped = if passwords { 0 } else { contents.data.keys().filter(|k| k.starts_with("p\t")).count() + contents.locked.len() };
        let mut data = contents.data;
        keep_mine(&mut data, &local);
        if !replace {
            // Настройку, которую не меняли, считаем отсутствующей: на новом компьютере она придёт из копии.
            let defaults = Settings::defaults();
            data.retain(|key, _| local.get(key).is_none_or(|mine| key.strip_prefix("s\t").is_some_and(|n| defaults.iter().any(|(k, v)| k == n && v == mine))));
        }
        let hidden = |key: &str| key.starts_with("p\t") && (!passwords || self.under_master(key, &locked));
        // Незащищённый пароль из копии на защищённый здесь сайт без мастер-пароля не пишем.
        let guarded = if passwords { data.keys().filter(|k| hidden(k) && !locked.contains(*k)).count() } else { 0 };
        // Записи новее нашей версии применить нельзя: скажем о них, а не промолчим.
        let unknown = data.iter().filter(|(k, v)| !hidden(k) && !core::readable(k, Some(v))).count();
        let theirs: Ledger = data.into_iter().map(|(key, value)| (key, Entry { v: Some(value), t: 1, held: false })).collect();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let changes = core::reconcile(&mut Ledger::new(), &local, std::slice::from_ref(&theirs), hidden, |key| broken.contains(key), now, Start::Joined);
        if self.storage.begin().is_err() {
            return self.backup_status = "Не удалось записать".into();
        }
        let failed = self.sync_write_changes(&changes);
        if self.storage.commit().is_err() {
            return self.backup_status = "Не удалось записать".into();
        }
        self.sync_applied(&changes);
        let mut done = changes.len() - failed.len();
        let mut lost = failed.len();
        if passwords {
            for (site, user, password) in contents.locked {
                match self.restore_locked(&site, &user, &password) {
                    Some(added) => done += usize::from(added),
                    None => lost += 1,
                }
            }
            self.reload_logins();
            self.sync_forget_locked();
        }
        let how = if replace { "Добавлено или заменено" } else { "Добавлено" };
        let mut status = format!("Восстановлено. {how} записей: {done}. Своё не удалялось.");
        if lost > 0 {
            status += &format!(" Не записано: {lost}.");
        }
        if unknown > 0 {
            status += &format!(" Не понято записей: {unknown} — копия из более новой версии.");
        }
        if guarded > 0 {
            status += &format!(" Для защищённых здесь сайтов не записано паролей: {guarded}.");
        }
        if skipped > 0 {
            status += &format!(" Пароли ({skipped}) пропущены: модуль «Пароли» выключен.");
        }
        self.backup_status = status;
        self.backup_back();
    }

    /// Пароль под мастер-паролем. Другой уже имеющийся не затирается: этот ляжет рядом, с пометкой.
    /// `Some(false)` — такой уже есть.
    fn restore_locked(&mut self, site: &str, user: &str, password: &str) -> Option<bool> {
        self.reload_logins();
        let mut name = user.to_string();
        for n in 1.. {
            match self.secrets.logins.iter().find(|l| l.origin == site && l.username == name) {
                Some(l) if self.password(l.id).as_deref() != Some(password) => name = second(user, n),
                Some(l) if l.locked => return Some(false),
                _ => break,
            }
        }
        let secret = vault::protect(password, Some(&self.secrets.key()?))?;
        self.storage.save_logins(&[(site.to_string(), name, secret)], true).ok()?;
        Some(true)
    }
}
