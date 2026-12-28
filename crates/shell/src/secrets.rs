//! Команды паролей: импорт, заполнение, показ и копирование.
use crate::app::{App, Msg};
use crate::panel::PanelKind;
use crate::{post, vault, WM_VERIFIED};
use miniweb_core::passwords::{fits, origin, parse_csv};
use miniweb_core::storage::Login;
use serde_json::{json, Value};
use std::collections::hash_map::{Entry, HashMap};
use webview2_com::ExecuteScriptCompletedHandler;
use windows::core::HSTRING;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// Самый большой CSV, который берём.
const CSV_LIMIT: usize = 5 * 1024 * 1024;
const CLIPBOARD_SECONDS: u32 = 30;
const MASTER_MIN: usize = 6;
/// Ключ в настройках: соль и отпечаток мастер-пароля.
const MASTER: &str = "master_password";

/// Что сделать, когда Windows Hello подтвердит хозяина.
#[derive(Clone, Copy)]
pub enum After {
    Show(i64),
    Copy(i64),
}

#[derive(Default)]
pub struct Secrets {
    /// Записи без паролей.
    pub logins: Vec<Login>,
    pub status: String,
    waiting: Option<(usize, After)>,
    serial: usize,
    /// Номер пароля в буфере обмена, чтобы потом убрать.
    copied: Option<u32>,
    /// Мастер-пароль уже введён: до закрытия панели повторно не спрашиваем.
    unlocked: bool,
    /// Что ждёт мастер-пароля.
    pending: Option<After>,
}

impl Secrets {
    /// Панель закрылась: всё снова заперто.
    pub fn lock(&mut self) {
        self.unlocked = false;
        self.pending = None;
        self.status.clear();
    }
}

impl App {
    /// Адрес открытой страницы, как его видит сам WebView2.
    fn page_origin(&self) -> Option<String> {
        let core = self.active_core()?;
        origin(&unsafe { crate::page::text(|p| core.Source(p)) })
    }

    /// Сколько записей подходит открытой вкладке.
    pub(crate) fn keys_for(&self, url: &str) -> usize {
        let Some(page) = origin(url) else { return 0 };
        self.secrets.logins.iter().filter(|l| fits(&l.origin, &page)).count()
    }

    /// Состояние панели паролей: только сайты и имена.
    pub(crate) fn password_state(&self) -> Value {
        let page = self.tabs.get(self.tabs.active()).and_then(|t| origin(&t.url));
        let logins: Vec<Value> = self
            .secrets
            .logins
            .iter()
            .map(|l| json!({ "id": l.id, "origin": l.origin, "username": l.username, "here": page.as_deref().is_some_and(|p| fits(&l.origin, p)) }))
            .collect();
        let need = self.secrets.pending.map(|_| if self.master().is_some() { "enter" } else { "new" });
        json!({ "logins": logins, "pageOrigin": page, "status": self.secrets.status, "need": need })
    }

    fn reload_logins(&mut self) {
        match self.storage.logins() {
            Ok(logins) => self.secrets.logins = logins,
            Err(_) => self.secrets.status = "Не удалось прочитать пароли".into(),
        }
        self.ui_changed = true;
    }

    /// Шифрует и сохраняет; возвращает число записей.
    fn keep(&mut self, list: Vec<(String, String, String)>) -> Option<usize> {
        let sealed: Option<Vec<_>> = list.into_iter().map(|(o, u, p)| Some((o, u, vault::protect(&p)?))).collect();
        let sealed = sealed?;
        self.storage.save_logins(&sealed).ok()?;
        Some(sealed.len())
    }

    fn import(&mut self, text: &str) {
        let parsed = (text.len() <= CSV_LIMIT).then(|| parse_csv(text)).flatten();
        self.secrets.status = match parsed {
            None => "Это не файл паролей из Chrome, Edge или Firefox".into(),
            Some((list, skipped)) => {
                // Старая выгрузка не должна вернуть старый пароль: имеющиеся записи не трогаем.
                let mut known: HashMap<(String, String), String> =
                    self.secrets.logins.iter().filter_map(|l| Some(((l.origin.clone(), l.username.clone()), self.password(l.id)?))).collect();
                let (mut fresh, mut kept) = (Vec::new(), 0);
                for i in list {
                    match known.entry((i.origin.clone(), i.username.clone())) {
                        Entry::Vacant(free) => {
                            free.insert(i.password.clone());
                            fresh.push((i.origin, i.username, i.password));
                        }
                        Entry::Occupied(old) => kept += usize::from(*old.get() != i.password),
                    }
                }
                match self.keep(fresh) {
                    Some(count) => {
                        let differ = if kept > 0 { format!(" С другим паролем уже есть: {kept}, оставлены прежние.") } else { String::new() };
                        format!("Загружено: {count}, пропущено: {skipped}.{differ} Теперь удалите CSV-файл: пароли в нём открытым текстом.")
                    }
                    None => "Не удалось сохранить пароли".into(),
                }
            }
        };
        self.reload_logins();
    }

    fn add(&mut self, url: &str, username: &str, password: &str) {
        let url = url.trim();
        let url = if url.contains("://") { url.to_string() } else { format!("https://{url}") };
        self.secrets.status = match origin(&url).filter(|_| !password.is_empty()) {
            None => "Нужны адрес сайта и пароль".into(),
            Some(site) => match self.keep(vec![(site.clone(), username.to_string(), password.to_string())]) {
                Some(_) => format!("Сохранено для {site}"),
                None => "Не удалось сохранить пароль".into(),
            },
        };
        self.reload_logins();
    }

    fn password(&self, id: i64) -> Option<String> {
        vault::unprotect(&self.storage.secret(id).ok()??)
    }

    /// Заполняет форму на открытой странице, только если запись принадлежит именно этому сайту.
    pub(crate) fn fill(&mut self, id: i64) {
        self.ui_changed = true;
        let Some(login) = self.secrets.logins.iter().find(|l| l.id == id).cloned() else { return };
        let Some(page) = self.page_origin().filter(|p| fits(&login.origin, p)) else {
            self.notice = "Этот пароль от другого сайта".into();
            return;
        };
        let (Some(core), Some(password)) = (self.active_core(), self.password(id)) else {
            self.notice = "Не удалось расшифровать пароль".into();
            return;
        };
        let script = vault::fill_script(&page, &login.username, &password);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_, result| {
            post(Msg::Filled(result));
            Ok(())
        }));
        unsafe {
            let _ = core.ExecuteScript(&HSTRING::from(script), &handler);
        }
        self.focus_page();
    }

    pub(crate) fn filled(&mut self, result: &str) {
        self.notice = match result {
            "\"ok\"" => String::new(),
            "\"user\"" => "Заполнено имя; нажмите ещё раз, когда появится поле пароля".into(),
            _ => "Форма входа на странице не найдена".into(),
        };
        self.ui_changed = true;
    }

    /// По горячей клавише: одна запись заполняется сразу, иначе открывается список.
    pub(crate) fn fill_here(&mut self) {
        let Some(page) = self.page_origin() else { return };
        let ids: Vec<i64> = self.secrets.logins.iter().filter(|l| fits(&l.origin, &page)).map(|l| l.id).collect();
        match ids[..] {
            [id] => self.fill(id),
            _ if self.panel != Some(PanelKind::Passwords) => self.toggle_panel(PanelKind::Passwords),
            _ => {}
        }
    }

    fn master(&self) -> Option<String> {
        self.storage.setting(MASTER).ok().flatten()
    }

    fn ask(&mut self, after: After) {
        self.ui_changed = true;
        self.secrets.status.clear();
        if self.secrets.unlocked {
            return self.open(after);
        }
        // Заданный мастер-пароль заменяет Windows Hello.
        if self.master().is_some() {
            self.secrets.pending = Some(after);
            return;
        }
        self.secrets.serial += 1;
        let serial = self.secrets.serial;
        self.secrets.waiting = Some((serial, after));
        // Скрытому окну проверок спрашивать некого: показа и копирования там нет.
        if self.hidden || !vault::verify(self.main, WM_VERIFIED, serial) {
            self.verified(serial, 2);
        }
    }

    /// Ответ Windows Hello: 1 — хозяин, 0 — отмена, иначе проверить нельзя.
    pub(crate) fn verified(&mut self, serial: usize, answer: isize) {
        let Some((_, after)) = self.secrets.waiting.take_if(|(s, _)| *s == serial) else { return };
        self.ui_changed = true;
        match answer {
            1 => self.open(after),
            0 => self.secrets.status = "Отменено".into(),
            // Windows Hello на компьютере не настроен: предлагаем мастер-пароль.
            _ => self.secrets.pending = Some(after),
        }
    }

    /// Ввод мастер-пароля, а в первый раз его создание.
    fn enter_master(&mut self, password: &str) {
        self.ui_changed = true;
        let Some(after) = self.secrets.pending else { return };
        match self.master() {
            Some(stored) if !vault::check_master(&stored, password) => {
                self.secrets.status = "Неверный мастер-пароль".into();
                return;
            }
            Some(_) => {}
            None if password.chars().count() < MASTER_MIN => {
                self.secrets.status = format!("Нужно не меньше {MASTER_MIN} знаков");
                return;
            }
            None => {
                let saved = vault::seal_master(password).is_some_and(|sealed| self.storage.set_setting(MASTER, &sealed).is_ok());
                if !saved {
                    self.secrets.status = "Не удалось сохранить мастер-пароль".into();
                    return;
                }
            }
        }
        self.secrets.unlocked = true;
        self.secrets.pending = None;
        self.secrets.status.clear();
        self.open(after);
    }

    /// Показывает или копирует пароль: хозяин уже проверен.
    fn open(&mut self, after: After) {
        match after {
            After::Show(id) => {
                if let Some(password) = self.password(id) {
                    self.post_side_message(json!({ "reveal": { "id": id, "password": password } }));
                }
            }
            After::Copy(id) => {
                if let Some(number) = self.password(id).and_then(|p| vault::copy(self.main, &p)) {
                    self.secrets.copied = Some(number);
                    self.secrets.status = format!("Скопировано, через {CLIPBOARD_SECONDS} с буфер очистится");
                    unsafe {
                        SetTimer(Some(self.main), crate::CLIPBOARD_TIMER, CLIPBOARD_SECONDS * 1000, None);
                    }
                }
            }
        }
    }

    pub(crate) fn clear_clipboard(&mut self) {
        // Буфер может держать другая программа: тогда повторим по тому же таймеру.
        if self.secrets.copied.is_some_and(|number| !vault::clear(self.main, number)) {
            return;
        }
        self.secrets.copied = None;
        unsafe {
            let _ = KillTimer(Some(self.main), crate::CLIPBOARD_TIMER);
        }
    }

    /// Команды паролей принимаются только от боковой панели.
    pub(crate) fn password_command(&mut self, cmd: &str, v: &Value) {
        let id = v["id"].as_i64().unwrap_or(0);
        let word = |key: &str| v[key].as_str().unwrap_or("");
        match cmd {
            "pwImport" => self.import(word("text")),
            "pwAdd" => self.add(word("url"), word("username"), word("password")),
            "pwFill" => self.fill(id),
            "pwShow" => self.ask(After::Show(id)),
            "pwMaster" => self.enter_master(word("password")),
            "pwCancel" => {
                self.secrets.lock();
                self.ui_changed = true;
            }
            "pwCopy" => self.ask(After::Copy(id)),
            "pwDelete" => {
                if self.storage.delete_login(id).is_err() {
                    self.secrets.status = "Не удалось удалить".into();
                }
                self.reload_logins();
            }
            _ => {}
        }
    }

    pub(crate) fn load_logins(&mut self) {
        self.reload_logins();
    }
}
