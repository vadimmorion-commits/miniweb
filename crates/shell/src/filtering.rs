//! Блокировщик внутри программы: загрузка и обновление списков, журнал в памяти.
use miniweb_core::address::host_of;
use miniweb_core::blocker::{valid_list, Blocker, Level, Rules, LISTS};
use miniweb_core::policy::Policy;
use miniweb_core::settings::{Settings, Switch};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::core::HSTRING;
use windows::Win32::Networking::WinInet::DeleteUrlCacheEntryW;
use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;

/// Списки, вшитые в exe: работают без интернета и до первого обновления.
const BUNDLED: [&str; LISTS.len()] = [
    include_str!("../../../data/easylist.txt"),
    include_str!("../../../data/ruadlist.txt"),
    include_str!("../../../data/ublock.txt"),
    include_str!("../../../data/easyprivacy.txt"),
    include_str!("../../../data/annoyance.txt"),
];
/// Скриптлеты uBlock Origin (GPL-3.0).
const SCRIPTLETS: &str = include_str!("../../../data/scriptlets.json");
const LOG_LIMIT: usize = 500;

pub struct Entry {
    pub time: u64,
    pub site: String,
    pub domain: String,
    pub kind: &'static str,
    pub list: &'static str,
}

#[derive(Default)]
pub struct Filtering {
    pub policy: Policy,
    pub blocker: Option<Blocker>,
    pub mine: Option<Rules>,
    /// Только в памяти: на диск адреса не пишем.
    pub log: VecDeque<Entry>,
    pub log_version: u64,
    /// Растёт при любом изменении защиты: страницы перерегистрируют свои скрипты.
    pub version: u64,
    /// «Не показывать Shorts»: не зависит от уровня блокировки.
    pub no_shorts: bool,
}

impl Filtering {
    /// Надо ли отменить запрос. Заблокированное попадает в журнал, кроме приватного: журнал остаётся
    /// на виду и после закрытия вкладки.
    pub fn check(&mut self, url: &str, source: &str, kind: &'static str, private: bool) -> bool {
        let Some(blocker) = &self.blocker else { return false };
        let site = host_of(source).unwrap_or_default();
        let level = self.policy.level(&site);
        let Some(list) = blocker.check(self.mine.as_ref(), url, source, kind, level) else { return false };
        if private {
            return true;
        }
        if self.log.len() == LOG_LIMIT {
            self.log.pop_front();
        }
        let time = millis(SystemTime::now());
        self.log.push_back(Entry { time, site, domain: host_of(url).unwrap_or_default(), kind, list });
        self.log_version += 1;
        true
    }

    pub fn level(&self, url: &str) -> Level {
        self.policy.level(&host_of(url).unwrap_or_default())
    }
}

fn millis(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Какие списки держать в памяти: включённые и нужные хотя бы на одном сайте.
pub fn wanted(settings: &Settings, policy: &Policy) -> Vec<usize> {
    (0..LISTS.len()).filter(|&i| settings.lists[i] == Switch::On && policy.uses(LISTS[i].from)).collect()
}

fn file(data_dir: &Path, i: usize) -> PathBuf {
    data_dir.join("lists").join(format!("{}.txt", LISTS[i].id))
}

fn current(data_dir: &Path, i: usize) -> std::borrow::Cow<'static, str> {
    match std::fs::read_to_string(file(data_dir, i)) {
        Ok(text) if valid_list(&text, BUNDLED[i]) => text.into(),
        _ => BUNDLED[i].into(),
    }
}

/// Дата скачанного списка; `None` — пока вшитый.
pub fn updated_at(data_dir: &Path, i: usize) -> Option<u64> {
    std::fs::metadata(file(data_dir, i)).and_then(|m| m.modified()).ok().map(millis)
}

pub fn stale(data_dir: &Path, lists: &[usize]) -> bool {
    lists.iter().any(|&i| {
        let age = std::fs::metadata(file(data_dir, i)).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        age.is_none_or(|a| a > Duration::from_secs(LISTS[i].days * 24 * 3600))
    })
}

pub fn load(data_dir: &Path, lists: &[usize]) -> Blocker {
    let texts: Vec<_> = lists.iter().map(|&i| current(data_dir, i)).collect();
    Blocker::cached(lists.iter().zip(&texts).map(|(&i, t)| (&LISTS[i], t.as_ref())), SCRIPTLETS, Some(&data_dir.join("cache")))
}

fn fetch(url: &str, tmp: &Path) -> Option<String> {
    let url = HSTRING::from(url);
    let downloaded = unsafe {
        let _ = DeleteUrlCacheEntryW(&url);
        URLDownloadToFileW(None, &url, &HSTRING::from(tmp.as_os_str()), 0, None)
    };
    let text = downloaded.ok().and_then(|()| std::fs::read_to_string(tmp).ok());
    let _ = std::fs::remove_file(tmp);
    text.filter(|t| t.trim_start_matches('\u{feff}').starts_with(['!', '[']))
}

/// Скачивает все части и заменяет рабочий список, только если новое похоже на него.
fn download(data_dir: &Path, i: usize) -> Result<(), &'static str> {
    let path = file(data_dir, i);
    let tmp = path.with_extension("tmp");
    let parts: Option<Vec<String>> = LISTS[i].urls.iter().map(|url| fetch(url, &tmp)).collect();
    let text = parts.ok_or("не скачался")?.join("\n");
    if !valid_list(&text, &current(data_dir, i)) {
        return Err("получен не список");
    }
    std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &path)).map_err(|_| "не удалось записать")
}

/// Обновляет списки. Возвращает сообщение для человека.
pub fn update(data_dir: &Path, lists: &[usize]) -> String {
    let _ = std::fs::create_dir_all(data_dir.join("lists"));
    let errors: Vec<String> = lists.iter().filter_map(|&i| download(data_dir, i).err().map(|e| format!("{}: {e}", LISTS[i].id))).collect();
    if errors.is_empty() {
        "Списки обновлены".into()
    } else {
        format!("Ошибка, работают прежние списки ({})", errors.join("; "))
    }
}
