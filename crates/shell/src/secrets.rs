//! Команды паролей: импорт, заполнение, показ и копирование.
use crate::app::{App, Msg};
use crate::panel::PanelKind;
use crate::vault::{self, Key};
use crate::{post, WM_MASTER, WM_VERIFIED};
use miniweb_core::passwords::{account_name, export_csv, fits, origin, parse_csv, related, safe_without_click, same_account};
use miniweb_core::settings::{Autofill, Module, Switch};
use miniweb_core::storage::Login;
use miniweb_core::tabs::TabId;
use serde_json::{json, Value};
use std::collections::hash_map::{Entry, HashMap};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use webview2_com::ExecuteScriptCompletedHandler;
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer};

/// Самый большой CSV, который берём.
const CSV_LIMIT: usize = 5 * 1024 * 1024;
const CLIPBOARD_SECONDS: u32 = 30;
const MASTER_MIN: usize = 6;
/// Ключ в настройках: соль и отпечаток мастер-пароля.
const MASTER: &str = "master_password";

/// Ключ мастер-пароля держим в памяти столько после ввода.
const KEY_LIFE: Duration = Duration::from_secs(5 * 60);
const NOTICE_LIFE: Duration = Duration::from_secs(6);
const KEY_SALT: &str = "master_key_salt";

/// Что сделать, когда хозяин подтверждён.
pub enum After {
    Show(i64),
    Copy(i64),
    /// Изменить запись: номер, имя, новый пароль (пусто — прежний).
    Edit(i64, String, String),
    /// Все пароли в файл.
    Export,
    Fill(i64),
    /// Показать ключ синхронизации.
    SyncKey,
    /// Включить синхронизацию: папка и, на втором компьютере, ключ.
    SyncSetup(String, Option<String>),
    /// Включить или снять защиту мастер-паролем для сайта.
    Protect(String, bool),
    /// Сохранить на защищённый сайт: сайт, имена, пароль.
    Save(String, Vec<String>, String),
    /// Копия всех данных под этим паролем.
    Backup(String),
    /// Восстановить копию, в которой есть пароли под мастер-паролем.
    Restore(crate::backup::Contents, bool),
    /// Загрузить пароли из CSV: без Windows Hello сначала заводим мастер-пароль.
    Import(String),
}

/// Что посчитано в стороне по введённому мастер-паролю.
struct Checked {
    /// Новый отпечаток, если его надо записать.
    verifier: Option<String>,
    /// Новая соль, если прежней не было.
    salt: Option<String>,
    key: Key,
}

/// Что предложено сохранить после входа на сайт.
pub struct Offer {
    /// Где вошли: из скрытой группы предложение не показываем.
    tab: TabId,
    origin: String,
    username: String,
    password: String,
    update: bool,
}

#[derive(Default)]
pub struct Secrets {
    offer: Option<Offer>,
    /// Имя с первого шага входа: вкладка, сайт, имя.
    typed: Option<(TabId, String, String)>,
    /// Записи без паролей.
    pub logins: Vec<Login>,
    pub status: String,
    waiting: Option<(usize, After)>,
    serial: usize,
    /// Номер пароля в буфере обмена, чтобы потом убрать.
    copied: Option<u32>,
    /// Мастер-пароль недавно введён: ключ и когда.
    key: Option<(Key, Instant)>,
    flashed: Option<(Instant, String)>,
    /// Что ждёт мастер-пароля.
    pending: Option<After>,
    /// Идёт проверка мастер-пароля.
    checking: Option<Receiver<Result<Checked, &'static str>>>,
}

impl Secrets {
    /// Панель закрылась: незаконченное отменяется. Ключ живёт свой срок.
    pub fn dismiss(&mut self) {
        self.pending = None;
        self.checking = None;
        self.status.clear();
    }

    pub(crate) fn key(&self) -> Option<Key> {
        self.key.filter(|(_, at)| at.elapsed() < KEY_LIFE).map(|(k, _)| k)
    }

    /// Сообщение, которое пора убрать из верхней панели.
    pub fn stale_notice(&mut self) -> Option<String> {
        self.flashed.take_if(|(at, _)| at.elapsed() >= NOTICE_LIFE).map(|(_, text)| text)
    }

    /// Забывает ключ; `true`, если он был и срок вышел.
    pub fn expire(&mut self) -> bool {
        let old = self.key.is_some() && self.key().is_none();
        if old {
            self.key = None;
        }
        old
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

    /// Число на кнопке с ключом: записи этого сайта, а если их нет — соседних адресов.
    pub(crate) fn keys_offered(&self, url: &str) -> usize {
        let Some(page) = origin(url) else { return 0 };
        match self.keys_for(url) {
            0 => self.secrets.logins.iter().filter(|l| related(&l.origin, &page)).count(),
            n => n,
        }
    }

    /// Состояние панели паролей: только сайты и имена.
    pub(crate) fn password_state(&self) -> Value {
        let page = origin(self.shown_url(self.tabs.active()));
        let logins: Vec<Value> = self
            .secrets
            .logins
            .iter()
            .map(|l| json!({ "id": l.id, "origin": l.origin, "username": l.username, "locked": l.locked, "here": page.as_deref().is_some_and(|p| fits(&l.origin, p)), "near": page.as_deref().is_some_and(|p| related(&l.origin, p)) }))
            .collect();
        let need = self.secrets.pending.as_ref().map(|_| if self.has_master() { "enter" } else { "new" });
        let site = page.as_deref().map(|p| self.stored(&format!("autofill:{p}"))).unwrap_or_default();
        let no_save = page.as_deref().is_some_and(|p| self.stored(&format!("nosave:{p}")) == "1");
        let locked = page.as_deref().is_some_and(|p| self.site_locked(p));
        let open = self.secrets.key().is_some();
        json!({ "logins": logins, "pageOrigin": page, "status": self.secrets.status, "need": need, "siteAutofill": site, "noSave": no_save, "siteLocked": locked, "unlocked": open })
    }

    /// Короткое сообщение в верхней панели: само пропадает.
    pub(crate) fn flash(&mut self, text: &str) {
        self.notice = text.to_string();
        self.secrets.flashed = Some((Instant::now(), text.to_string()));
        self.ui_changed = true;
    }

    fn stored(&self, key: &str) -> String {
        self.storage.setting(key).ok().flatten().unwrap_or_default()
    }

    fn store(&mut self, key: &str, value: &str) {
        if self.storage.set_setting(key, value).is_err() {
            self.secrets.status = "Не удалось сохранить настройку".into();
        }
        self.ui_changed = true;
    }

    /// Предложение сохранить пароль для верхней панели: без самого пароля.
    pub(crate) fn offer_state(&self) -> Value {
        match self.secrets.offer.as_ref().filter(|o| !self.tabs.is_away(o.tab)) {
            Some(o) => json!({ "site": o.origin.replace("https://", ""), "username": o.username, "update": o.update }),
            None => Value::Null,
        }
    }

    /// Сообщение страницы о форме входа. Сайт берётся из адреса отправителя.
    pub(crate) fn page_form(&mut self, id: TabId, source: &str, json: &str) {
        let (Some(site), Ok(v)) = (origin(source), serde_json::from_str::<Value>(json)) else { return };
        if !self.settings.enabled(Module::Passwords) || self.tabs.is_private(id) {
            return;
        }
        match v["miniweb"].as_str() {
            Some("form") => self.fill_by_itself(id, &site),
            Some("login") => self.offer(id, site, v["u"].as_str().unwrap_or(""), v["p"].as_str().unwrap_or("")),
            _ => {}
        }
    }

    /// Подставляет без нажатия, только когда это включено и запись для сайта ровно одна.
    fn fill_by_itself(&mut self, id: TabId, site: &str) {
        let enabled = match self.stored(&format!("autofill:{site}")).as_str() {
            "on" => true,
            "off" => false,
            _ => self.settings.autofill == Autofill::On,
        };
        let mut fitting = self.secrets.logins.iter().filter(|l| fits(&l.origin, site));
        let (true, Some(login), None) = (enabled, fitting.next(), fitting.next()) else { return };
        // Защищённые мастер-паролем сами не подставляются никогда, и на незашифрованных сайтах тоже.
        if login.locked || !safe_without_click(site) {
            return;
        }
        let (Some(core), Some(password)) = (self.core_of(id), self.password(login.id)) else { return };
        let script = vault::fill_script(site, account_name(&login.username), &password, true);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe {
            let _ = core.ExecuteScript(&HSTRING::from(script), &handler);
        }
    }

    fn offer(&mut self, id: TabId, site: String, username: &str, password: &str) {
        if self.settings.offer_save != Switch::On || self.stored(&format!("nosave:{site}")) == "1" {
            return;
        }
        if password.is_empty() {
            self.secrets.typed = Some((id, site, username.to_string()));
            return;
        }
        let same_site: Vec<Login> = self.secrets.logins.iter().filter(|l| fits(&l.origin, &site)).cloned().collect();
        let username = match (&self.secrets.typed, &same_site[..]) {
            _ if !username.is_empty() => username.to_string(),
            (Some((tab, s, name)), _) if *tab == id && *s == site => name.clone(),
            (_, [only]) => account_name(&only.username).to_string(),
            _ => String::new(),
        };
        // Одна учётная запись может лежать дважды под разными именами: сверяем все.
        let mine: Vec<&Login> = same_site.iter().filter(|l| same_account(&site, account_name(&l.username), &username)).collect();
        // Паролей два после расхождения компьютеров, и вошли с одним из них: переспрашивать нечего.
        if mine.iter().any(|l| account_name(&l.username) != l.username) && mine.iter().any(|l| self.password(l.id).is_some_and(|p| p == password)) {
            return;
        }
        let outdated = mine.iter().find(|l| match self.password(l.id) {
            Some(old) => old != password,
            // Защищённую запись без ключа не сравнить: не переспрашиваем при каждом входе.
            None => !l.locked,
        });
        if !mine.is_empty() && outdated.is_none() {
            return;
        }
        // Тот же пароль уже лежит на соседнем адресе — вторая запись не нужна. Про запись под
        // мастер-паролем не спрашиваем вовсе: копия легла бы здесь без него.
        if mine.is_empty() {
            let near = |l: &&Login| related(&l.origin, &site) && (username.is_empty() || account_name(&l.username) == username);
            if self.secrets.logins.iter().filter(near).any(|l| l.locked || self.password(l.id).is_some_and(|p| p == password)) {
                return;
            }
        }
        let known = outdated;
        self.secrets.offer = Some(Offer {
            tab: id,
            origin: known.map_or(site, |l| l.origin.clone()),
            update: known.is_some(),
            username,
            password: password.to_string(),
        });
        self.ui_changed = true;
    }

    /// Ответ на предложение из верхней панели.
    pub(crate) fn answer_offer(&mut self, answer: &str) {
        let Some(o) = self.secrets.offer.take() else { return };
        self.ui_changed = true;
        match answer {
            "save" => {
                let mut names: Vec<String> = self.secrets.logins.iter().filter(|l| l.origin == o.origin && same_account(&o.origin, account_name(&l.username), &o.username)).map(|l| l.username.clone()).collect();
                if names.is_empty() {
                    names.push(o.username);
                }
                self.save_one(o.origin, names, o.password)
            }
            "never" => self.store(&format!("nosave:{}", o.origin), "1"),
            _ => {}
        }
    }

    pub(crate) fn reload_logins(&mut self) {
        // Выключенный модуль записей в памяти не держит.
        let logins = if self.settings.enabled(Module::Passwords) { self.storage.logins() } else { Ok(Vec::new()) };
        match logins {
            Ok(logins) => self.secrets.logins = logins,
            Err(_) => self.secrets.status = "Не удалось прочитать пароли".into(),
        }
        self.ui_changed = true;
    }

    /// Сайт, пароли которого шифруются и мастер-паролем.
    pub(crate) fn site_locked(&self, site: &str) -> bool {
        self.stored(&format!("lock:{site}")) == "1" || self.secrets.logins.iter().any(|l| l.locked && fits(&l.origin, site))
    }

    /// Шифрует и сохраняет записи обычных сайтов; защищённые сюда не попадают.
    fn keep(&mut self, list: Vec<(String, String, String)>) -> Option<usize> {
        let list: Vec<_> = list.into_iter().filter(|(o, ..)| !self.site_locked(o)).collect();
        let sealed: Option<Vec<_>> = list.into_iter().map(|(o, u, p)| Some((o, u, vault::protect(&p, None)?))).collect();
        let sealed = sealed?;
        self.storage.save_logins(&sealed, false).ok()?;
        Some(sealed.len())
    }

    /// Сохраняет одну запись; на защищённый сайт — только с мастер-паролем, и тогда сначала спросит его.
    fn save_one(&mut self, site: String, usernames: Vec<String>, password: String) {
        if !self.site_locked(&site) {
            let list = usernames.into_iter().map(|u| (site.clone(), u, password.clone())).collect();
            let saved = self.keep(list).is_some();
            self.secrets.status = if saved { format!("Сохранено для {site}") } else { "Не удалось сохранить пароль".into() };
            return self.reload_logins();
        }
        let Some(key) = self.secrets.key() else { return self.require(After::Save(site, usernames, password)) };
        let sealed: Option<Vec<_>> = usernames.into_iter().map(|u| Some((site.clone(), u, vault::protect(&password, Some(&key))?))).collect();
        let saved = sealed.is_some_and(|s| self.storage.save_logins(&s, true).is_ok());
        self.secrets.status = if saved { format!("Сохранено под мастер-паролем для {site}") } else { "Не удалось сохранить пароль".into() };
        self.reload_logins();
        self.sync_forget_locked();
    }

    /// Открывает панель и спрашивает мастер-пароль (или предлагает придумать).
    fn require(&mut self, after: After) {
        if self.panel != Some(PanelKind::Passwords) {
            self.toggle_panel(PanelKind::Passwords);
        }
        self.secrets.status.clear();
        if matches!(after, After::Import(_)) {
            self.secrets.status = "Придумайте мастер-пароль: без него загруженные пароли сможет посмотреть любой, кто сядет за компьютер".into();
        }
        self.secrets.pending = Some(after);
        self.ui_changed = true;
    }

    fn import(&mut self, text: &str) {
        let parsed = (text.len() <= CSV_LIMIT).then(|| parse_csv(text)).flatten();
        self.secrets.status = match parsed {
            None => "Это не файл паролей из Chrome, Edge или Firefox".into(),
            Some((list, skipped)) => {
                // Старая выгрузка не должна вернуть старый пароль: имеющиеся записи не трогаем.
                // Защищённые прочитать без мастер-пароля нельзя: они тоже «уже есть».
                let mut known: HashMap<(String, String), String> =
                    self.secrets.logins.iter().map(|l| ((l.origin.clone(), l.username.clone()), self.password(l.id).unwrap_or_default())).collect();
                let mut guarded = 0;
                let (mut fresh, mut kept) = (Vec::new(), 0);
                for i in list {
                    // На защищённый сайт импорт ничего не пишет без мастер-пароля.
                    if self.site_locked(&i.origin) && !known.contains_key(&(i.origin.clone(), i.username.clone())) {
                        guarded += 1;
                        continue;
                    }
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
                        let mut differ = if kept > 0 { format!(" С другим паролем уже есть: {kept}, оставлены прежние.") } else { String::new() };
                        if guarded > 0 {
                            differ += &format!(" Для защищённых сайтов не записано: {guarded}.");
                        }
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
        match origin(&url).filter(|_| !password.is_empty()) {
            None => {
                self.secrets.status = "Нужны адрес сайта и пароль".into();
                self.ui_changed = true;
            }
            Some(site) => self.save_one(site, vec![username.to_string()], password.to_string()),
        }
    }

    fn locked(&self, id: i64) -> bool {
        self.secrets.logins.iter().any(|l| l.id == id && l.locked)
    }

    /// `None` и тогда, когда запись под мастер-паролем, а он не введён.
    pub(crate) fn password(&self, id: i64) -> Option<String> {
        let key = if self.locked(id) { Some(self.secrets.key()?) } else { None };
        vault::unprotect(&self.storage.secret(id).ok()??, key.as_ref())
    }

    /// Заполняет форму на открытой странице записью этого сайта или соседнего его адреса.
    pub(crate) fn fill(&mut self, id: i64) {
        self.ui_changed = true;
        let Some(login) = self.secrets.logins.iter().find(|l| l.id == id).cloned() else { return };
        let Some(page) = self.page_origin().filter(|p| fits(&login.origin, p) || related(&login.origin, p)) else {
            self.flash("Этот пароль от другого сайта");
            return;
        };
        if login.locked && self.secrets.key().is_none() {
            return self.require(After::Fill(id));
        }
        let (Some(core), Some(password)) = (self.active_core(), self.password(id)) else {
            self.flash("Не удалось расшифровать пароль");
            return;
        };
        let script = vault::fill_script(&page, account_name(&login.username), &password, false);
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
        let text = match result {
            "\"ok\"" => String::new(),
            "\"user\"" => "Заполнено имя; нажмите ещё раз, когда появится поле пароля".into(),
            _ => "Форма входа на странице не найдена".into(),
        };
        self.flash(&text);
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

    /// Не прочиталось — считаем, что задан: иначе предложили бы придумать новый поверх прежнего.
    fn has_master(&self) -> bool {
        !matches!(self.storage.setting(MASTER), Ok(None))
    }

    /// Показ и копирование.
    pub(crate) fn ask(&mut self, after: After, locked: bool) {
        self.ui_changed = true;
        self.secrets.status.clear();
        if self.secrets.key().is_some() {
            return self.open(after);
        }
        // Заданный мастер-пароль заменяет Windows Hello; защищённой записи нужен именно он.
        if locked || self.has_master() {
            return self.require(after);
        }
        self.secrets.serial += 1;
        let serial = self.secrets.serial;
        let import = matches!(after, After::Import(_));
        self.secrets.waiting = Some((serial, after));
        // Скрытому окну проверок спрашивать некого: показа и копирования там нет.
        if self.hidden {
            self.verified(serial, vault::NO_HELLO);
        } else if !(if import { vault::available(self.main, WM_VERIFIED, serial) } else { vault::verify(self.main, WM_VERIFIED, serial) }) {
            self.verified(serial, vault::DENIED);
        }
    }

    /// Ответ Windows Hello (см. `vault`).
    pub(crate) fn verified(&mut self, serial: usize, answer: isize) {
        if !self.secrets.waiting.as_ref().is_some_and(|(s, _)| *s == serial) {
            return;
        }
        let Some((_, after)) = self.secrets.waiting.take() else { return };
        self.ui_changed = true;
        match answer {
            vault::OWNER => self.open(after),
            vault::CANCELED => self.secrets.status = "Отменено".into(),
            // Windows Hello на компьютере не настроен: предлагаем мастер-пароль.
            vault::NO_HELLO => self.require(after),
            _ => self.secrets.status = "Windows Hello не подтвердил. Попробуйте позже".into(),
        }
    }

    /// Ввод мастер-пароля, а в первый раз его создание. Подсчёт нарочно долгий: окно его не ждёт.
    fn enter_master(&mut self, password: &str) {
        self.ui_changed = true;
        if self.secrets.pending.is_none() || self.secrets.checking.is_some() {
            return;
        }
        // Ошибка чтения — не «ещё не задан»: новая соль или отпечаток поверх прежних навсегда заперли бы пароли.
        let (Ok(stored), Ok(salt)) = (self.storage.setting(MASTER), self.storage.setting(KEY_SALT)) else {
            self.secrets.status = "Не удалось прочитать мастер-пароль, попробуйте ещё раз".into();
            return;
        };
        if stored.is_none() && password.chars().count() < MASTER_MIN {
            self.secrets.status = format!("Нужно не меньше {MASTER_MIN} знаков");
            return;
        }
        let salt = salt.filter(|s| !s.is_empty());
        let new_salt = if salt.is_none() { vault::salt() } else { None };
        let Some(salt) = salt.or_else(|| new_salt.clone()) else {
            self.secrets.status = "Не удалось сохранить мастер-пароль".into();
            return;
        };
        let (tx, rx) = channel();
        self.secrets.checking = Some(rx);
        self.secrets.status = "Проверяю…".into();
        let (password, main) = (password.to_string(), self.main.0 as isize);
        std::thread::spawn(move || {
            let check = || {
                let verifier = match &stored {
                    Some(stored) if !vault::check_master(stored, &password) => return Err("Неверный мастер-пароль"),
                    // Запись прежнего вида заодно прячем под DPAPI.
                    Some(stored) if !stored.starts_with("v2:") => vault::seal(stored),
                    Some(_) => None,
                    None => Some(vault::seal_master(&password).ok_or("Не удалось сохранить мастер-пароль")?),
                };
                let key = vault::master_key(&password, &salt).ok_or("Не удалось сохранить мастер-пароль")?;
                Ok(Checked { verifier, salt: new_salt, key })
            };
            let _ = tx.send(check());
            unsafe {
                let _ = PostMessageW(Some(HWND(main as _)), WM_MASTER, WPARAM(0), LPARAM(0));
            }
        });
    }

    /// Ответ из потока. Если пока считали всё заперли или панель закрыли, он пропадает.
    pub(crate) fn master_checked(&mut self) {
        let Some(answer) = self.secrets.checking.as_ref().and_then(|c| c.try_recv().ok()) else { return };
        self.secrets.checking = None;
        self.ui_changed = true;
        let checked = match answer {
            Ok(checked) => checked,
            Err(why) => return self.secrets.status = why.into(),
        };
        // Соль раньше отпечатка: оборвись запись посередине, пароль просто зададут заново.
        let write = |name: &str, value: Option<String>| value.is_none_or(|v| self.storage.set_setting(name, &v).is_ok());
        if !write(KEY_SALT, checked.salt) || !write(MASTER, checked.verifier) {
            return self.secrets.status = "Не удалось сохранить мастер-пароль".into();
        }
        self.secrets.key = Some((checked.key, Instant::now()));
        self.secrets.status.clear();
        if let Some(after) = self.secrets.pending.take() {
            self.open(after);
        }
    }

    /// Перешифровывает все записи сайта: с мастер-паролем или без него.
    fn protect_site(&mut self, site: &str, on: bool) {
        let Some(key) = self.secrets.key() else { return self.require(After::Protect(site.to_string(), on)) };
        let records: Vec<Login> = self.secrets.logins.iter().filter(|l| fits(&l.origin, site)).cloned().collect();
        let mut origins = vec![site.to_string()];
        let mut done = true;
        for l in &records {
            origins.push(l.origin.clone());
            if l.locked == on {
                continue;
            }
            let sealed = self.password(l.id).and_then(|p| vault::protect(&p, on.then_some(&key)));
            done &= sealed.is_some_and(|s| self.storage.save_logins(&[(l.origin.clone(), l.username.clone(), s)], on).is_ok());
        }
        for o in origins {
            self.store(&format!("lock:{o}"), if on { "1" } else { "0" });
        }
        done &= self.storage.scrub().is_ok();
        self.secrets.status = match (done, on) {
            (false, _) => "Не все записи удалось перешифровать".into(),
            (true, true) => "Пароли сайта теперь под мастер-паролем".into(),
            (true, false) => "Защита мастер-паролем снята".into(),
        };
        self.reload_logins();
        if on && self.sync_forget_locked() {
            self.secrets.status += ". Из синхронизации убраны; на других компьютерах они остались — там тоже включите защиту или смените пароль";
        }
    }

    /// Показывает или копирует пароль: хозяин уже проверен.
    fn open(&mut self, after: After) {
        match after {
            After::Export => self.export_passwords(),
            After::Backup(password) => self.backup_save(&password),
            After::Restore(contents, replace) => self.restore(contents, replace),
            After::Import(text) => self.import(&text),
            after @ (After::SyncKey | After::SyncSetup(..)) => self.sync_allowed(after),
            After::Fill(id) => self.fill(id),
            After::Edit(id, username, password) => self.edit(id, username, password),
            After::Protect(site, on) => self.protect_site(&site, on),
            After::Save(site, usernames, password) => self.save_one(site, usernames, password),
            After::Show(id) => {
                if let Some(password) = self.password(id) {
                    self.post_side_message(json!({ "reveal": { "id": id, "password": password } }));
                }
            }
            After::Copy(id) => {
                if let Some(password) = self.password(id) {
                    if self.copy_for_a_while(&password) {
                        self.secrets.status = format!("Скопировано, через {CLIPBOARD_SECONDS} с буфер очистится");
                    }
                }
            }
        }
    }

    /// Новое имя или пароль у записи. Защита мастер-паролем остаётся той же.
    fn edit(&mut self, id: i64, username: String, password: String) {
        let Some(login) = self.secrets.logins.iter().find(|l| l.id == id).cloned() else { return };
        let key = if login.locked {
            match self.secrets.key() {
                Some(key) => Some(key),
                None => return self.require(After::Edit(id, username, password)),
            }
        } else {
            None
        };
        let renamed = username != login.username;
        if renamed && self.secrets.logins.iter().any(|l| l.origin == login.origin && l.username == username) {
            self.secrets.status = "Запись с таким именем на этом сайте уже есть".into();
            self.ui_changed = true;
            return;
        }
        let secret = Some(password)
            .filter(|p| !p.is_empty())
            .or_else(|| self.password(id))
            .and_then(|p| vault::protect(&p, key.as_ref()));
        let saved = secret.is_some_and(|secret| {
            self.storage.begin().is_ok() && {
                let done = (!renamed || self.storage.delete_login(id).is_ok()) && self.storage.save_logins(&[(login.origin.clone(), username, secret)], login.locked).is_ok();
                self.storage.commit().is_ok() && done
            }
        });
        self.secrets.status = if saved { "Запись изменена".into() } else { "Не удалось изменить запись".into() };
        self.reload_logins();
        // Прежнее имя и старый пароль не должны ждать следующей сверки и лежать в журнале базы.
        self.sync_note();
        let _ = self.storage.scrub();
    }

    /// Кладёт секрет в буфер обмена и заводит его очистку.
    fn copy_for_a_while(&mut self, text: &str) -> bool {
        let Some(number) = vault::copy(self.main, text) else { return false };
        self.secrets.copied = Some(number);
        unsafe {
            SetTimer(Some(self.main), crate::CLIPBOARD_TIMER, CLIPBOARD_SECONDS * 1000, None);
        }
        true
    }

    pub(crate) fn copy_secret(&mut self, text: &str, done: &str) {
        if self.copy_for_a_while(text) {
            self.flash(done);
        }
    }

    /// Хозяин уже проверен. В файле пароли открытым текстом — об этом говорим.
    fn export_passwords(&mut self) {
        let logins = self.secrets.logins.clone();
        let list: Vec<_> = logins.iter().filter_map(|l| Some((l.origin.clone(), l.username.clone(), self.password(l.id)?))).collect();
        let done = match self.export("miniweb-passwords", "csv", &export_csv(&list)) {
            Ok(done) => done,
            Err(why) => return self.secrets.status = why,
        };
        let lost = logins.len() - list.len();
        let lost = if lost > 0 { format!(" Не расшифрованы: {lost}.") } else { String::new() };
        self.secrets.status = format!("{done}. Записей: {}.{lost} Пароли в файле открытым текстом — после переноса удалите его.", list.len());
    }

    pub(crate) fn clear_clipboard(&mut self) {
        // Буфер может держать другая программа: тогда повторим по тому же таймеру.
        if self.secrets.copied.is_some_and(|number| !vault::clear(self.main, number)) {
            return;
        }
        self.secrets.copied = None;
        if self.secrets.status.starts_with("Скопировано") {
            self.secrets.status.clear();
            self.ui_changed = true;
        }
        unsafe {
            let _ = KillTimer(Some(self.main), crate::CLIPBOARD_TIMER);
        }
    }

    /// Команды паролей принимаются только от боковой панели.
    pub(crate) fn password_command(&mut self, cmd: &str, v: &Value) {
        let id = v["id"].as_i64().unwrap_or(0);
        let word = |key: &str| v[key].as_str().unwrap_or("");
        // Настройки сайта из приватной вкладки не запоминаются: это след на диске.
        if matches!(cmd, "pwSite" | "pwNoSave") && self.tabs.is_private(self.tabs.active()) {
            return;
        }
        match cmd {
            "pwImport" if self.has_master() => self.import(word("text")),
            "pwImport" => self.ask(After::Import(word("text").to_string()), false),
            "pwExport" => self.ask(After::Export, self.secrets.logins.iter().any(|l| l.locked)),
            "pwAdd" => self.add(word("url"), word("username"), word("password")),
            "pwFill" => self.fill(id),
            "pwEdit" => self.edit(id, word("username").to_string(), word("password").to_string()),
            "pwSite" | "pwNoSave" => {
                let Some(site) = origin(self.shown_url(self.tabs.active())) else { return };
                if cmd == "pwSite" {
                    let value = Some(word("autofill")).filter(|a| ["on", "off"].contains(a)).unwrap_or("");
                    self.store(&format!("autofill:{site}"), value);
                } else {
                    self.store(&format!("nosave:{site}"), if v["on"].as_bool().unwrap_or(false) { "1" } else { "0" });
                }
            }
            "pwShow" => self.ask(After::Show(id), self.locked(id)),
            "pwMaster" => self.enter_master(word("password")),
            "pwCancel" => {
                self.secrets.dismiss();
                self.ui_changed = true;
            }
            "pwLockNow" => {
                self.secrets.key = None;
                self.secrets.dismiss();
                self.ui_changed = true;
            }
            "pwProtect" => {
                // Без своих записей на сайте защищать нечего, а имя сайта из приватной вкладки осталось бы на диске.
                let trace = self.tabs.is_private(self.tabs.active());
                if let Some(site) = origin(self.shown_url(self.tabs.active())).filter(|s| !trace || self.keys_for(s) > 0) {
                    self.protect_site(&site, v["on"].as_bool().unwrap_or(false));
                }
            }
            "pwCopy" => self.ask(After::Copy(id), self.locked(id)),
            "pwDelete" => {
                let deleted = self.storage.delete_login(id);
                self.reload_logins();
                // Из журнала сверки пароль уходит сразу, а не при следующей сверке.
                self.sync_note();
                if deleted.and_then(|()| self.storage.scrub()).is_err() {
                    self.secrets.status = "Не удалось удалить".into();
                }
            }
            _ => {}
        }
    }

    /// Экран Windows заблокирован: мастер-пароль спросим заново.
    pub(crate) fn lock_secrets(&mut self) {
        self.secrets.key = None;
        self.secrets.dismiss();
        self.ui_changed = true;
    }

    /// Модуль включили или выключили.
    pub(crate) fn passwords_switched(&mut self) {
        self.lock_secrets();
        self.secrets.offer = None;
        self.secrets.typed = None;
        self.reload_logins();
    }

    pub(crate) fn load_logins(&mut self) {
        self.reload_logins();
    }
}
