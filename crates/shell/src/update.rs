//! Обновление с GitHub Releases: проверяем последний выпуск, а скачиваем и заменяем только по нажатию.
use crate::app::App;
use crate::panel::PanelKind;
use miniweb_core::settings::Switch;
use miniweb_core::update::{self as core, Release};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use windows::core::{w, HSTRING};
use windows::Win32::Networking::WinInet::*;
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};

const LATEST: &str = "https://api.github.com/repos/vadimmorion-commits/miniweb/releases/latest";
const DOWNLOADS: &str = "https://github.com/vadimmorion-commits/miniweb/releases/download/";
const ANSWER_LIMIT: usize = 1024 * 1024;
const FILE_LIMIT: usize = 100 * 1024 * 1024;
/// Сколько ждём очередную часть, в миллисекундах: антивирус придерживает конец программы, пока проверяет.
const WAIT: u32 = 3 * 60 * 1000;

enum Done {
    Checked(Result<Option<Release>, String>),
    /// Новый файл на месте: что запускать.
    Applied(Result<PathBuf, String>),
}

#[derive(Default)]
pub struct Update {
    job: Option<Receiver<Done>>,
    found: Option<Release>,
    /// Что запускать после перезапуска, когда обновление уже на месте.
    ready: Option<PathBuf>,
    status: String,
    /// Проверку попросил человек: тогда говорим и о неудаче.
    asked: bool,
}

/// `--update-url=http://127.0.0.1:…` — для проверок. Другие адреса не принимаются: подменить источник
/// обновления ярлыком нельзя.
fn source() -> (String, String) {
    let local = crate::launch().switches.iter().find_map(|a| a.strip_prefix("--update-url=").filter(|u| u.starts_with("http://127.0.0.1:")).map(str::to_string));
    match local {
        Some(url) => {
            let from = url[..url.rfind('/').map_or(url.len(), |i| i + 1)].to_string();
            (url, from)
        }
        None => (LATEST.into(), DOWNLOADS.into()),
    }
}

/// Код ответа и тело. Свой запрос вместо `URLDownloadToFile`: нужен код, чтобы отличить «выпусков нет».
pub(crate) fn get(url: &str, limit: usize) -> Option<(u32, Vec<u8>)> {
    unsafe {
        let session = InternetOpenW(w!("miniweb"), INTERNET_OPEN_TYPE_PRECONFIG.0, None, None, 0);
        if session.is_null() {
            return None;
        }
        let _ = InternetSetOptionW(Some(session), INTERNET_OPTION_RECEIVE_TIMEOUT, Some(&WAIT as *const u32 as _), 4);
        let flags = INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_NO_COOKIES | INTERNET_FLAG_NO_AUTH;
        let request = InternetOpenUrlW(session, &HSTRING::from(url), None, flags, None);
        let answer = (!request.is_null()).then(|| {
            let (mut status, mut size) = (0u32, 4u32);
            HttpQueryInfoW(request, HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER, Some(&mut status as *mut u32 as _), &mut size, None).ok()?;
            let (mut body, mut part) = (Vec::new(), [0u8; 16384]);
            loop {
                let mut read = 0;
                InternetReadFile(request, part.as_mut_ptr() as _, part.len() as u32, &mut read).ok()?;
                if read == 0 {
                    return Some((status, body));
                }
                body.extend_from_slice(&part[..read as usize]);
                if body.len() > limit {
                    return None;
                }
            }
        });
        if !request.is_null() {
            let _ = InternetCloseHandle(request);
        }
        let _ = InternetCloseHandle(session);
        answer.flatten()
    }
}

fn check() -> Result<Option<Release>, String> {
    let (url, from) = source();
    match get(&url, ANSWER_LIMIT) {
        // Выпусков ещё нет или репозиторий закрыт: это не ошибка.
        Some((404, _)) => Ok(None),
        Some((200, body)) => core::release(&String::from_utf8_lossy(&body), env!("CARGO_PKG_VERSION"), &from).map_err(str::to_string),
        Some((code, _)) => Err(format!("GitHub ответил {code}")),
        None => Err("нет связи с GitHub".into()),
    }
}

fn sha256(data: &[u8]) -> Option<String> {
    let mut hash = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) }.ok().ok()?;
    Some(crate::vault::hex(&hash))
}

/// Старый файл, отодвинутый при обновлении.
fn old(exe: &Path) -> PathBuf {
    exe.with_extension("old.exe")
}

pub fn tidy() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(old(&exe));
    }
}

/// Скачивает, проверяет и кладёт на место работающей программы: её саму можно только отодвинуть.
fn apply(release: &Release, exe: &Path) -> Result<(), String> {
    let Some((200, data)) = get(&release.url, FILE_LIMIT) else { return Err("файл не скачался: связь оборвалась или его задержал антивирус".into()) };
    core::verify(release, &data, &sha256(&data).unwrap_or_default()).map_err(str::to_string)?;
    let fail = |e: std::io::Error| format!("не удалось заменить файл программы: {e}");
    let new = exe.with_extension("new.exe");
    let aside = old(exe);
    // Сначала целиком на диск: после обрыва питания на месте программы не должно оказаться пустого файла.
    std::fs::File::create(&new)
        .and_then(|mut file| file.write_all(&data).and_then(|()| file.sync_all()))
        .and_then(|()| {
            let _ = std::fs::remove_file(&aside);
            std::fs::rename(exe, &aside)
        })
        .and_then(|()| {
            std::fs::rename(&new, exe).inspect_err(|_| {
                let _ = std::fs::rename(&aside, exe);
            })
        })
        .map_err(|e| {
            let _ = std::fs::remove_file(&new);
            fail(e)
        })
}

impl App {
    fn update_job(&mut self, job: impl FnOnce() -> Done + Send + 'static) {
        let (tx, rx) = channel();
        self.update.job = Some(rx);
        std::thread::spawn(move || tx.send(job()));
        self.ui_changed = true;
    }

    /// Раз в секунду: забрать ответ; раз в сутки, начиная со второй минуты, спросить самим.
    pub(crate) fn update_tick(&mut self, ticks: u64) {
        if let Some(done) = self.update.job.as_ref().and_then(|j| j.try_recv().ok()) {
            self.update.job = None;
            self.update_done(done);
        } else if ticks % 86_400 == 90 && !self.hidden && !self.safe && self.settings.auto_update == Switch::On && self.update.job.is_none() && self.update.ready.is_none() {
            self.update.asked = false;
            self.update_job(|| Done::Checked(check()));
        }
    }

    fn update_done(&mut self, done: Done) {
        self.ui_changed = true;
        match done {
            Done::Checked(Ok(found)) => {
                self.update.status = match &found {
                    Some(release) => format!("Вышла версия {}", release.version),
                    None => "Новых версий нет".into(),
                };
                self.update.found = found;
            }
            // Сами о неудачах не рассказываем.
            Done::Checked(Err(why)) => {
                crate::journal::note(&format!("Проверка обновления: {why}"));
                self.update.status = if self.update.asked { format!("Не удалось проверить: {why}") } else { String::new() };
            }
            Done::Applied(Ok(exe)) => {
                (self.update.found, self.update.ready) = (None, Some(exe));
                self.update.status = "Новая версия на месте. Перезапустите браузер".into();
            }
            Done::Applied(Err(why)) => {
                self.update.status = format!("Не обновлено: {why}");
                crate::journal::note(&self.update.status);
            }
        }
    }

    pub(crate) fn update_command(&mut self, cmd: &str) {
        if self.update.job.is_some() {
            return;
        }
        match cmd {
            "appCheck" if self.update.ready.is_none() => {
                (self.update.asked, self.update.status) = (true, "Проверяю…".into());
                self.update_job(|| Done::Checked(check()));
            }
            "appApply" => {
                let (Some(release), Ok(exe)) = (self.update.found.clone(), std::env::current_exe()) else { return };
                self.update.status = "Скачиваю…".into();
                self.update_job(move || Done::Applied(apply(&release, &exe).map(|()| exe)));
            }
            "appRestart" => {
                let Some(exe) = self.update.ready.clone() else { return };
                if !self.downloading() {
                    crate::restart(exe);
                } else {
                    self.update.status = "Дождитесь конца загрузок, потом перезапустите".into();
                    self.ui_changed = true;
                }
            }
            _ => {}
        }
    }

    /// Для панелей: есть ли что ставить.
    pub(crate) fn update_state(&self) -> Value {
        let found = self.update.found.as_ref();
        if self.update.ready.is_some() || found.is_some() || self.panel == Some(PanelKind::Settings) {
            json!({ "current": env!("CARGO_PKG_VERSION"), "found": found.map(|r| &r.version), "notes": found.map(|r| &r.notes), "ready": self.update.ready.is_some(), "status": self.update.status, "busy": self.update.job.is_some() })
        } else {
            Value::Null
        }
    }
}
