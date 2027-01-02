//! Синхронизация своих компьютеров: что переносится и как сходятся правки. Файлы и шифр — в оболочке.
//!
//! У каждой записи есть значение (или пометка об удалении) и время. Из двух версий берётся более поздняя,
//! поэтому удалённое на одном компьютере не «воскресает» с другого.
use crate::blocker::{Level, LISTS};
use crate::passwords::SECOND;
use crate::settings::Settings;
use crate::storage::{Result, Storage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// `None` — удалено.
    pub v: Option<String>,
    /// Миллисекунды с 1970 года по часам компьютера, где меняли.
    pub t: u64,
    /// Принято от более новой версии и здесь не записано: после обновления записать, а не считать удалённым.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

/// Ключи: `d\tадрес` — плитка быстрого доступа, `b\tадрес` — ссылка, `f\tпапка`, `p\tсайт\tимя` — пароль, `s\tнастройка`, `l\tсайт` — уровень защиты, `c\tканал` — подписка (сами ролики каждый проверяет у себя).
pub type Ledger = BTreeMap<String, Entry>;

/// Настройки, общие для всех компьютеров.
pub fn synced_setting(key: &str) -> bool {
    const KEYS: [&str; 22] = ["dial_layout", "overview_layout", "style", "icon_set", "theme", "tabs", "tabs_width", "bar", "frame", "search", "level", "auto_update", "autofill", "offer_save", "toolbar", "toolbar_extra", "palette", "custom_theme", "custom_rules", "mod_passwords", "no_shorts", "translate"];
    KEYS.contains(&key) || ["mod_history", "mod_downloads"].contains(&key) || LISTS.iter().any(|l| l.id == key) || ["awake:", "nosave:", "autofill:"].iter().any(|p| key.starts_with(p))
}

/// Понимает ли эта версия запись целиком. Непонятную храним и передаём как есть: не применяем,
/// не переписываем своей и удалённой не считаем — иначе старая версия испортит данные новой.
pub fn readable(key: &str, value: Option<&str>) -> bool {
    match (key.split_once('\t'), value) {
        (Some(("s", name)), _) => synced_setting(name),
        (Some(("b", _)), Some(v)) => bookmark_fields(v).is_some(),
        (Some(("d", _)), Some(v)) => tile_fields(v).is_some(),
        (Some(("f", _)), Some(v)) => v.is_empty(),
        (Some(("l", _)), Some(v)) => Level::parse(v).is_some(),
        (Some(("c", _)), Some(v)) => channel_fields(v).is_some(),
        (Some(("b" | "d" | "f" | "l" | "p" | "c", _)), _) => true,
        _ => false,
    }
}

/// Название, папка и, если они есть, метки. `None` — значение от версии новее нашей.
/// Одно на приём и на запись: разойдись они, ссылки с метками не переносились бы.
fn bookmark_fields(value: &str) -> Option<(String, String, String)> {
    match <[String; 3]>::try_from(serde_json::from_str::<Vec<String>>(value).ok()?) {
        Ok([title, folder, tags]) => Some((title, folder, tags)),
        Err(fields) => <[String; 2]>::try_from(fields).ok().map(|[title, folder]| (title, folder, String::new())),
    }
}

/// Название и место плитки быстрого доступа.
fn tile_fields(value: &str) -> Option<(String, i64)> {
    serde_json::from_str(value).ok()
}

/// Название канала и отметка «для детей».
fn channel_fields(value: &str) -> Option<(String, bool)> {
    serde_json::from_str(value).ok()
}

/// Какая это сверка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Start {
    /// Первая у того, кто создал ключ.
    Created,
    /// Первая у подключившегося по ключу: ничего своего не удаляется и не затирается молча.
    Joined,
    Later,
}

/// Отмечает свои правки и вбирает чужие. Возвращает то, что надо изменить у себя.
/// `hidden` — записи, которые сейчас нельзя ни читать, ни менять (модуль выключен, мастер-пароль).
/// `broken` — есть у себя, но не расшифровались: удалёнными не считаем и восстанавливаем из журнала.
#[allow(clippy::too_many_arguments)]
pub fn reconcile(
    ledger: &mut Ledger,
    local: &BTreeMap<String, String>,
    others: &[Ledger],
    hidden: impl Fn(&str) -> bool,
    broken: impl Fn(&str) -> bool,
    now: u64,
    start: Start,
) -> BTreeMap<String, Option<String>> {
    // Из чужих файлов по каждой записи берём самую позднюю.
    let mut theirs: BTreeMap<&str, &Entry> = BTreeMap::new();
    for (key, entry) in others.iter().flatten().filter(|(k, _)| !hidden(k)) {
        if theirs.get(key.as_str()).is_none_or(|old| (entry.t, &entry.v) > (old.t, &old.v)) {
            theirs.insert(key, entry);
        }
    }
    let defaults = Settings::defaults();
    let mut changes = BTreeMap::new();
    // Принятое раньше «на потом», что теперь понятно.
    for (key, entry) in ledger.iter_mut().filter(|(k, e)| e.held && !hidden(k)) {
        if readable(key, entry.v.as_deref()) {
            entry.held = false;
            changes.insert(key.clone(), entry.v.clone());
        }
    }
    for (key, value) in local.iter().filter(|(k, _)| !hidden(k)) {
        let old = ledger.get(key);
        if changes.contains_key(key) || old.is_some_and(|e| e.held) || old.and_then(|e| e.v.as_ref()) == Some(value) {
            continue;
        }
        // Правка поверх полученной «из будущего» всё равно должна победить.
        let mine = now.max(old.map_or(0, |e| e.t + 1));
        if let Some(&other) = theirs.get(key.as_str()).filter(|_| start != Start::Created) {
            // Пароль поменяли и тут, и там (или он с самого начала разный): ни один не теряем.
            let both = start == Start::Joined || old.is_none_or(|o| other.t > o.t && other.v != o.v);
            if both && key.starts_with("p\t") && other.v.as_ref().is_some_and(|v| v != value) {
                keep_second(ledger, local, &theirs, key, value, now, &mut changes);
                changes.insert(key.clone(), other.v.clone());
                ledger.insert(key.clone(), other.clone());
                continue;
            }
            if start == Start::Joined {
                match &other.v {
                    // Удалённое там, но имеющееся здесь остаётся и вернётся на первый компьютер.
                    None => {
                        ledger.insert(key.clone(), Entry { v: Some(value.clone()), t: now.max(other.t + 1), held: false });
                    }
                    Some(v) => {
                        let known = readable(key, Some(v));
                        if v != value && known {
                            changes.insert(key.clone(), Some(v.clone()));
                        }
                        ledger.insert(key.clone(), Entry { held: !known, ..other.clone() });
                    }
                }
                continue;
            }
        }
        // Значение по умолчанию, которое никто не выбирал, уступает любому выбранному.
        let untouched = old.is_none() && key.strip_prefix("s\t").is_some_and(|n| defaults.iter().any(|(k, v)| k == n && v == value));
        let t = if untouched { 0 } else if start == Start::Created { 1 } else { mine };
        ledger.insert(key.clone(), Entry { v: Some(value.clone()), t, held: false });
    }
    for (key, entry) in ledger.iter_mut() {
        let gone = entry.v.is_some() && !entry.held && !local.contains_key(key) && !changes.contains_key(key);
        if gone && !hidden(key) && !broken(key) && readable(key, entry.v.as_deref()) {
            *entry = Entry { v: None, t: now.max(entry.t + 1), held: false };
        }
    }
    for (key, theirs) in theirs {
        let mine = ledger.get(key);
        if mine.is_none_or(|mine| (theirs.t, &theirs.v) > (mine.t, &mine.v)) {
            let known = readable(key, theirs.v.as_deref());
            if known && mine.and_then(|e| e.v.as_ref()) != theirs.v.as_ref() {
                changes.insert(key.to_string(), theirs.v.clone());
            }
            ledger.insert(key.to_string(), Entry { held: !known, ..theirs.clone() });
        }
    }
    for (key, entry) in ledger.iter().filter(|(k, e)| e.v.is_some() && !hidden(k) && broken(k)) {
        changes.insert(key.clone(), entry.v.clone());
    }
    changes
}

/// Здешний пароль, уступивший чужому, остаётся отдельной записью с пометкой в имени.
fn keep_second(
    ledger: &mut Ledger,
    local: &BTreeMap<String, String>,
    theirs: &BTreeMap<&str, &Entry>,
    key: &str,
    value: &String,
    now: u64,
    changes: &mut BTreeMap<String, Option<String>>,
) {
    for n in 1.. {
        let number = if n == 1 { String::new() } else { format!(" {n}") };
        let second = format!("{key}{SECOND}{number})");
        match local.get(&second).or_else(|| theirs.get(second.as_str()).and_then(|e| e.v.as_ref())) {
            Some(held) if held == value => return,
            Some(_) => continue,
            None => {}
        }
        let t = now.max(ledger.get(&second).map_or(0, |e| e.t + 1));
        ledger.insert(second.clone(), Entry { v: Some(value.clone()), t, held: false });
        changes.insert(second, Some(value.clone()));
        return;
    }
}

/// Убирает записи из журнала совсем — не отметкой «удалено»: на других компьютерах они остаются.
pub fn forget(ledger: &mut Ledger, secret: impl Fn(&str) -> bool) -> bool {
    let before = ledger.len();
    ledger.retain(|key, entry| entry.v.is_none() || !secret(key));
    ledger.len() != before
}

/// Буквы и цифры ключа: без 0, 1, 8 и 9, которые путают с буквами.
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Ключ для переписывания руками: группы по четыре.
pub fn code(key: &[u8]) -> String {
    let (mut bits, mut have, mut out) = (0u32, 0, Vec::new());
    for &b in key {
        bits = (bits << 8) | u32::from(b);
        have += 8;
        while have >= 5 {
            have -= 5;
            out.push(ALPHABET[(bits >> have) as usize & 31] as char);
        }
    }
    if have > 0 {
        out.push(ALPHABET[(bits << (5 - have)) as usize & 31] as char);
    }
    out.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// Обратно; чёрточки, пробелы и регистр не важны. `None` — это не ключ.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let (mut bits, mut have, mut out, mut letters) = (0u32, 0, Vec::new(), 0);
    for c in text.chars().filter(|c| *c != '-' && !c.is_whitespace()) {
        let value = ALPHABET.iter().position(|&a| a as char == c.to_ascii_uppercase())?;
        bits = (bits << 5) | value as u32;
        have += 5;
        letters += 1;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
        }
    }
    (letters == 26).then_some(out)
}

impl Storage {
    /// Всё переносимое, кроме паролей: их расшифровывает оболочка.
    pub fn sync_snapshot(&self) -> Result<BTreeMap<String, String>> {
        let mut out = BTreeMap::new();
        for b in self.bookmarks()? {
            // Без меток запись та же, что раньше: чтобы не переписывать всё избранное.
            let mut value = vec![b.title, b.folder];
            value.extend(Some(b.tags).filter(|t| !t.is_empty()));
            out.insert(format!("b\t{}", b.url), serde_json::json!(value).to_string());
        }
        for (url, title, pos) in self.tile_places()? {
            out.insert(format!("d\t{url}"), serde_json::json!((title, pos)).to_string());
        }
        for folder in self.folders()? {
            out.insert(format!("f\t{folder}"), String::new());
        }
        for c in self.channels()? {
            out.insert(format!("c\t{}", c.id), serde_json::json!((c.title, c.kids)).to_string());
        }
        for (host, level) in self.site_levels()? {
            out.insert(format!("l\t{host}"), level.name().to_string());
        }
        for (key, value) in self.all_settings()? {
            if synced_setting(&key) {
                out.insert(format!("s\t{key}"), value);
            }
        }
        // И значения по умолчанию: иначе выбор второго компьютера перешёл бы на первый, где их не трогали.
        for (key, value) in Settings::defaults().into_iter().filter(|(k, _)| synced_setting(k)) {
            out.entry(format!("s\t{key}")).or_insert(value);
        }
        Ok(out)
    }

    /// Ссылки, папки и плитки из чужих изменений.
    pub fn apply_bookmark_change(&self, key: &str, value: Option<&str>, now: i64) -> Result<()> {
        match (key.split_once('\t'), value) {
            (Some(("b", url)), Some(value)) => {
                // Непонятное значение ссылку не меняет.
                let Some((title, folder, tags)) = bookmark_fields(value) else { return Ok(()) };
                self.put_bookmark(url, &title, &folder, &tags, now)
            }
            (Some(("b", url)), None) => self.bookmarked(url)?.map_or(Ok(()), |id| self.delete_bookmark(id)),
            (Some(("d", url)), Some(value)) => tile_fields(value).map_or(Ok(()), |(title, pos)| self.put_tile(url, &title, pos)),
            (Some(("d", url)), None) => self.remove_tile(url),
            (Some(("f", folder)), Some(_)) => self.add_folder(folder),
            (Some(("f", folder)), None) => self.delete_folder(folder),
            (Some(("c", id)), Some(value)) => channel_fields(value).map_or(Ok(()), |(title, kids)| {
                self.save_feed(id, &title, &[])?;
                self.set_kids_channel(id, kids)
            }),
            (Some(("c", id)), None) => self.remove_channel(id),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(list: &[(&str, &str)]) -> BTreeMap<String, String> {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn open(_: &str) -> bool {
        false
    }

    fn sync(ledger: &mut Ledger, mine: &[(&str, &str)], others: &[&Ledger], now: u64, start: Start) -> BTreeMap<String, Option<String>> {
        let others: Vec<Ledger> = others.iter().map(|&l| l.clone()).collect();
        reconcile(ledger, &local(mine), &others, open, open, now, start)
    }

    fn entry(v: &str, t: u64) -> Entry {
        Entry { v: Some(v.into()), t, held: false }
    }

    #[test]
    fn edits_meet_and_deletions_stay() {
        let (mut a, mut b) = (Ledger::new(), Ledger::new());
        sync(&mut a, &[("s\ttheme", "dark"), ("b\tx", "[\"1\",\"\"]")], &[], 1000, Start::Created);
        // Второй подключается со своими настройками: общие берутся с первого, своё добавляется.
        let y = "[\"2\",\"\"]";
        let got = sync(&mut b, &[("s\ttheme", "light"), ("b\ty", y)], &[&a], 2000, Start::Joined);
        assert_eq!(got.get("s\ttheme"), Some(&Some("dark".into())));
        assert_eq!(got.len(), 2);
        sync(&mut a, &[("s\ttheme", "dark"), ("b\tx", "[\"1\",\"\"]")], &[&b], 2500, Start::Later);
        assert_eq!(a.len(), 3);
        // Удалили на первом — пропадает на втором и не возвращается.
        let after = [("s\ttheme", "dark"), ("b\ty", y)];
        sync(&mut a, &after, &[], 3000, Start::Later);
        let both = [("s\ttheme", "dark"), ("b\tx", "[\"1\",\"\"]"), ("b\ty", y)];
        let got = sync(&mut b, &both, &[&a], 3500, Start::Later);
        assert_eq!(got.get("b\tx"), Some(&None));
        assert!(sync(&mut a, &after, &[&b], 4000, Start::Later).is_empty());
        assert_eq!(a["b\tx"].v, None);
    }

    #[test]
    fn joining_deletes_nothing_and_keeps_both_passwords() {
        let first = Ledger::from([
            ("b\tgone".to_string(), Entry { v: None, t: 500, held: false }),
            ("p\ts\tme".to_string(), entry("theirs", 1)),
        ]);
        let mut b = Ledger::new();
        let got = sync(&mut b, &[("b\tgone", "[\"мой\",\"\"]"), ("p\ts\tme", "mine")], &[&first], 100, Start::Joined);
        assert_eq!(got.get("b\tgone"), None);
        assert!(b["b\tgone"].v.is_some() && b["b\tgone"].t > 500);
        assert_eq!(got.get("p\ts\tme"), Some(&Some("theirs".into())));
        assert_eq!(got.get("p\ts\tme (второй пароль)"), Some(&Some("mine".into())));
        assert_eq!(b["p\ts\tme (второй пароль)"].v.as_deref(), Some("mine"));
    }

    #[test]
    fn reconnecting_keeps_the_newer_password() {
        // Отключились с общим «old», пока были отключены — сменили; в папке лежит старое.
        let folder = Ledger::from([("p\ts\tme".to_string(), entry("old", 10))]);
        let mut mine = folder.clone();
        assert!(sync(&mut mine, &[("p\ts\tme", "new")], &[&folder], 900, Start::Later).is_empty());
        assert_eq!(mine["p\ts\tme"].v.as_deref(), Some("new"));
        // А если за это время сменили и там — остаются оба.
        let folder = Ledger::from([("p\ts\tme".to_string(), entry("other", 800))]);
        let mut mine = Ledger::from([("p\ts\tme".to_string(), entry("old", 10))]);
        let got = sync(&mut mine, &[("p\ts\tme", "new")], &[&folder], 900, Start::Later);
        assert_eq!(got.get("p\ts\tme"), Some(&Some("other".into())));
        assert_eq!(got.get("p\ts\tme (второй пароль)"), Some(&Some("new".into())));
    }

    #[test]
    fn newer_formats_survive_an_older_version() {
        let newer = Ledger::from([
            ("t\tметка".to_string(), entry("x", 50)),
            ("s\tfuture".to_string(), entry("on", 50)),
            ("b\thttps://a".to_string(), entry("[\"т\",\"п\",\"метки\",\"что-то новое\"]", 50)),
            ("l\ta".to_string(), entry("paranoid", 50)),
        ]);
        let mine = [("b\thttps://a", "[\"старое\",\"\"]"), ("l\ta", "off")];
        let mut b = Ledger::new();
        sync(&mut b, &mine, &[], 10, Start::Created);
        assert!(sync(&mut b, &mine, &[&newer], 100, Start::Later).is_empty());
        // Ни удаления, ни подмены своим — и при повторной сверке тоже.
        assert!(sync(&mut b, &mine, &[], 200, Start::Later).is_empty());
        for (key, theirs) in &newer {
            assert_eq!((&b[key].v, b[key].t), (&theirs.v, theirs.t), "{key}");
        }
        // Версия, которая понимает запись, применит её, а не удалит.
        let mut held = Ledger::from([("f\tпапка".to_string(), Entry { held: true, ..entry("", 5) })]);
        let got = sync(&mut held, &[], &[], 300, Start::Later);
        assert_eq!(got.get("f\tпапка"), Some(&Some(String::new())));
        assert!(!held["f\tпапка"].held && held["f\tпапка"].v.is_some());
    }

    #[test]
    fn tagged_bookmarks_are_not_held_back() {
        let (key, value) = ("b\thttps://a", "[\"т\",\"п\",\"метка\"]");
        let theirs = Ledger::from([(key.to_string(), entry(value, 1))]);
        // И при восстановлении из копии, и при сверке со вторым компьютером.
        for start in [Start::Joined, Start::Later] {
            let mut mine = Ledger::new();
            assert_eq!(sync(&mut mine, &[], &[&theirs], 100, start).get(key), Some(&Some(value.into())), "{start:?}");
            // Удаление такой ссылки тоже уходит.
            sync(&mut mine, &[], &[], 200, Start::Later);
            assert_eq!(mine[key].v, None);
        }
        // Отложенное прежней сборкой применяется.
        let mut held = Ledger::from([(key.to_string(), Entry { held: true, ..entry(value, 5) })]);
        assert_eq!(sync(&mut held, &[], &[], 300, Start::Later).get(key), Some(&Some(value.into())));
    }

    #[test]
    fn untouched_settings_do_not_override() {
        // Первый настройку не трогал, на втором выключил модуль: у первого он остаётся включён.
        let first = Storage::in_memory().unwrap().sync_snapshot().unwrap();
        let second = Storage::in_memory().unwrap();
        second.set_setting("mod_passwords", "off").unwrap();
        let (mut a, mut b) = (Ledger::new(), Ledger::new());
        reconcile(&mut a, &first, &[], open, open, 10, Start::Created);
        let got = reconcile(&mut b, &second.sync_snapshot().unwrap(), std::slice::from_ref(&a), open, open, 20, Start::Joined);
        assert_eq!(got.get("s\tmod_passwords"), Some(&Some("on".into())));
        assert!(reconcile(&mut a, &first, std::slice::from_ref(&b), open, open, 30, Start::Later).is_empty());
    }

    #[test]
    fn hidden_and_broken_records() {
        let passwords = |k: &str| k.starts_with("p\t");
        let mut a = Ledger::new();
        sync(&mut a, &[("p\ts\tme", "old")], &[], 10, Start::Later);
        let theirs = Ledger::from([("p\ts\tme".to_string(), entry("new", 30))]);
        // Скрытую не трогаем ни своей правкой, ни чужой.
        assert!(reconcile(&mut a, &local(&[]), std::slice::from_ref(&theirs), passwords, open, 40, Start::Later).is_empty());
        assert_eq!((a["p\ts\tme"].v.as_deref(), a["p\ts\tme"].t), (Some("old"), 10));
        // Не расшифрованную не удаляем и восстанавливаем, а более новую чужую принимаем.
        let got = reconcile(&mut a, &local(&[]), &[], open, passwords, 40, Start::Later);
        assert_eq!(got.get("p\ts\tme"), Some(&Some("old".into())));
        let got = reconcile(&mut a, &local(&[]), std::slice::from_ref(&theirs), open, passwords, 50, Start::Later);
        assert_eq!(got.get("p\ts\tme"), Some(&Some("new".into())));
        // Убранную под мастер-пароль нет ни значением, ни отметкой «удалено».
        assert!(forget(&mut a, passwords) && a.is_empty());
    }

    #[test]
    fn own_edit_wins_over_clock_ahead() {
        let mut a = Ledger::from([("f\tx".to_string(), entry("", 9_000))]);
        sync(&mut a, &[], &[], 100, Start::Later);
        assert_eq!(a["f\tx"], Entry { v: None, t: 9_001, held: false });
    }

    #[test]
    fn key_code_reads_back() {
        let key: Vec<u8> = (0..16).map(|i| i * 17).collect();
        let text = code(&key);
        assert_eq!(text.len(), 26 + 6);
        assert_eq!(decode(&text.to_lowercase().replace('-', " ")), Some(key));
        assert_eq!(decode(&text[..text.len() - 1]), None);
        assert_eq!(decode("1111"), None);
    }

    #[test]
    fn tiles_travel_and_older_versions_keep_them() {
        let (one, two) = (Storage::in_memory().unwrap(), Storage::in_memory().unwrap());
        one.add_tile("https://a.test/", "А", "data:своё").unwrap();
        one.add_tile("https://b.test/", "Б", "").unwrap();
        let snapshot = one.sync_snapshot().unwrap();
        for (k, v) in snapshot.iter().filter(|(k, _)| k.starts_with("d\t")) {
            assert!(readable(k, Some(v)));
            two.apply_bookmark_change(k, Some(v), 1).unwrap();
        }
        assert_eq!(two.tiles().unwrap().iter().map(|t| (t.title.as_str(), t.icon.as_str())).collect::<Vec<_>>(), [("А", ""), ("Б", "")]);
        two.apply_bookmark_change("d\thttps://a.test/", None, 2).unwrap();
        assert_eq!(two.tiles().unwrap().len(), 1);
        // Плитка из версии новее не применяется и не удаляется.
        assert!(!readable("d\thttps://c.test/", Some("[\"В\",0,\"круг\"]")));
    }

    #[test]
    fn subscriptions_travel_between_computers() {
        let (one, two) = (Storage::in_memory().unwrap(), Storage::in_memory().unwrap());
        let key = "c\tUC0123456789abcdefghijkl";
        one.save_feed(&key[2..], "Мульты", &[]).unwrap();
        one.set_kids_channel(&key[2..], true).unwrap();
        let value = one.sync_snapshot().unwrap().remove(key).unwrap();
        assert!(readable(key, Some(&value)));
        two.apply_bookmark_change(key, Some(&value), 1).unwrap();
        let got = two.channels().unwrap();
        assert_eq!((got[0].title.as_str(), got[0].kids), ("Мульты", true));
        // Первые ролики на новом компьютере не «новые»: это не то, что вышло с прошлой проверки.
        let video = crate::subs::Video { id: "aaaaaaaaaaa".into(), title: "x".into(), published: "2026".into() };
        assert_eq!(two.save_feed(&key[2..], "Мульты", &[video]).unwrap(), 0);
        two.apply_bookmark_change(key, None, 2).unwrap();
        assert!(two.channels().unwrap().is_empty());
    }

    #[test]
    fn bookmarks_travel_between_databases() {
        let (one, two) = (Storage::in_memory().unwrap(), Storage::in_memory().unwrap());
        one.put_bookmark("https://a.test/", "А", "x/y", "метка, ещё", 1).unwrap();
        one.set_setting("theme", "dark").unwrap();
        one.set_setting("sync_key", "секрет").unwrap();
        let snapshot = one.sync_snapshot().unwrap();
        assert!(snapshot.keys().all(|k| !k.contains("sync_")));
        for (k, v) in &snapshot {
            two.apply_bookmark_change(k, Some(v), 2).unwrap();
        }
        assert_eq!((two.bookmarks().unwrap()[0].folder.as_str(), two.bookmarks().unwrap()[0].tags.as_str()), ("x/y", "метка, ещё"));
        assert_eq!(two.sync_snapshot().unwrap().get("b\thttps://a.test/"), snapshot.get("b\thttps://a.test/"));
        two.apply_bookmark_change("b\thttps://a.test/", None, 3).unwrap();
        assert!(two.bookmarks().unwrap().is_empty());
    }
}
