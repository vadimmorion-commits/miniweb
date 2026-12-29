//! Синхронизация своих компьютеров: что переносится и как сходятся правки. Файлы и шифр — в оболочке.
//!
//! У каждой записи есть значение (или пометка об удалении) и время. Из двух версий берётся более поздняя,
//! поэтому удалённое на одном компьютере не «воскресает» с другого.
use crate::blocker::LISTS;
use crate::storage::{Result, Storage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// `None` — удалено.
    pub v: Option<String>,
    /// Миллисекунды с 1970 года по часам компьютера, где меняли.
    pub t: u64,
}

/// Ключи: `b\tадрес` — ссылка, `f\tпапка`, `p\tсайт\tимя` — пароль, `s\tнастройка`, `l\tсайт` — уровень защиты.
pub type Ledger = BTreeMap<String, Entry>;

/// Настройки, общие для всех компьютеров.
pub fn synced_setting(key: &str) -> bool {
    const KEYS: [&str; 15] = ["theme", "tabs", "tabs_width", "bar", "frame", "search", "level", "auto_update", "autofill", "offer_save", "toolbar", "palette", "custom_theme", "custom_rules", "mod_passwords"];
    KEYS.contains(&key) || ["mod_history", "mod_downloads"].contains(&key) || LISTS.iter().any(|l| l.id == key) || ["awake:", "nosave:", "autofill:"].iter().any(|p| key.starts_with(p))
}

/// Отмечает то, что изменилось здесь с прошлого раза. `hidden` — записи, которые сейчас прочитать
/// или менять нельзя: их не трогаем и удалёнными не считаем.
/// `first` — время для самой первой сверки: у создавшего ключ 1, у подключившегося 0, чтобы при
/// расхождении победил тот, с кого начали.
pub fn stamp(ledger: &mut Ledger, local: &BTreeMap<String, String>, hidden: impl Fn(&str) -> bool, now: u64, first: Option<u64>) {
    for (key, value) in local.iter().filter(|(k, _)| !hidden(k)) {
        let old = ledger.get(key);
        if old.and_then(|e| e.v.as_ref()) != Some(value) {
            // Правка поверх полученной «из будущего» всё равно должна победить.
            let t = first.unwrap_or_else(|| now.max(old.map_or(0, |e| e.t + 1)));
            ledger.insert(key.clone(), Entry { v: Some(value.clone()), t });
        }
    }
    for (key, entry) in ledger.iter_mut() {
        if entry.v.is_some() && !local.contains_key(key) && !hidden(key) {
            *entry = Entry { v: None, t: now.max(entry.t + 1) };
        }
    }
}

/// Вбирает записи другого компьютера. Возвращает то, что надо изменить у себя.
pub fn merge(ledger: &mut Ledger, others: &[Ledger], hidden: impl Fn(&str) -> bool) -> BTreeMap<String, Option<String>> {
    let mut changes = BTreeMap::new();
    for (key, theirs) in others.iter().flatten().filter(|(k, _)| !hidden(k)) {
        let newer = ledger.get(key).is_none_or(|mine| (theirs.t, &theirs.v) > (mine.t, &mine.v));
        if newer {
            if ledger.get(key).and_then(|e| e.v.as_ref()) != theirs.v.as_ref() {
                changes.insert(key.clone(), theirs.v.clone());
            }
            ledger.insert(key.clone(), theirs.clone());
        }
    }
    changes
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
            out.insert(format!("b\t{}", b.url), serde_json::json!([b.title, b.folder]).to_string());
        }
        for folder in self.folders()? {
            out.insert(format!("f\t{folder}"), String::new());
        }
        for (host, level) in self.site_levels()? {
            out.insert(format!("l\t{host}"), level.name().to_string());
        }
        for (key, value) in self.all_settings()? {
            if synced_setting(&key) {
                out.insert(format!("s\t{key}"), value);
            }
        }
        Ok(out)
    }

    /// Ссылки и папки из чужих изменений.
    pub fn apply_bookmark_change(&self, key: &str, value: Option<&str>, now: i64) -> Result<()> {
        match (key.split_once('\t'), value) {
            (Some(("b", url)), Some(value)) => {
                let (title, folder): (String, String) = serde_json::from_str(value).unwrap_or_default();
                self.put_bookmark(url, &title, &folder, now)
            }
            (Some(("b", url)), None) => self.bookmarked(url)?.map_or(Ok(()), |id| self.delete_bookmark(id)),
            (Some(("f", folder)), Some(_)) => self.add_folder(folder),
            (Some(("f", folder)), None) => self.delete_folder(folder),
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

    #[test]
    fn edits_meet_and_deletions_stay() {
        let (mut a, mut b) = (Ledger::new(), Ledger::new());
        stamp(&mut a, &local(&[("s\ttheme", "dark"), ("b\tx", "1")]), open, 1000, Some(1));
        // Второй подключается со своими настройками: общие берутся с первого, своё добавляется.
        let mine = local(&[("s\ttheme", "light"), ("b\ty", "2")]);
        stamp(&mut b, &mine, open, 2000, Some(0));
        let got = merge(&mut b, std::slice::from_ref(&a), open);
        assert_eq!(got.get("s\ttheme"), Some(&Some("dark".into())));
        assert_eq!(got.len(), 2);
        merge(&mut a, std::slice::from_ref(&b), open);
        assert_eq!(a.len(), 3);
        // Удалили на первом — пропадает на втором и не возвращается.
        stamp(&mut a, &local(&[("s\ttheme", "dark"), ("b\ty", "2")]), open, 3000, None);
        let got = merge(&mut b, std::slice::from_ref(&a), open);
        assert_eq!(got.get("b\tx"), Some(&None));
        stamp(&mut b, &local(&[("s\ttheme", "dark"), ("b\ty", "2")]), open, 4000, None);
        assert!(merge(&mut a, std::slice::from_ref(&b), open).is_empty());
        assert_eq!(a["b\tx"].v, None);
    }

    #[test]
    fn hidden_records_are_left_alone() {
        let mut a = Ledger::new();
        stamp(&mut a, &local(&[("p\ts\tme", "old")]), open, 10, None);
        stamp(&mut a, &local(&[]), |k| k.starts_with("p\t"), 20, None);
        assert_eq!(a["p\ts\tme"].v.as_deref(), Some("old"));
        let theirs = Ledger::from([("p\ts\tme".to_string(), Entry { v: Some("new".into()), t: 30 })]);
        assert!(merge(&mut a, std::slice::from_ref(&theirs), |k| k.starts_with("p\t")).is_empty());
        assert_eq!(a["p\ts\tme"].t, 10);
    }

    #[test]
    fn own_edit_wins_over_clock_ahead() {
        let mut a = Ledger::from([("b\tx".to_string(), Entry { v: Some("far".into()), t: 9_000 })]);
        stamp(&mut a, &local(&[("b\tx", "here")]), open, 100, None);
        assert_eq!(a["b\tx"].t, 9_001);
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
    fn bookmarks_travel_between_databases() {
        let (one, two) = (Storage::in_memory().unwrap(), Storage::in_memory().unwrap());
        one.put_bookmark("https://a.test/", "А", "x/y", 1).unwrap();
        one.set_setting("theme", "dark").unwrap();
        one.set_setting("sync_key", "секрет").unwrap();
        let snapshot = one.sync_snapshot().unwrap();
        assert!(snapshot.keys().all(|k| !k.contains("sync_")));
        for (k, v) in &snapshot {
            two.apply_bookmark_change(k, Some(v), 2).unwrap();
        }
        assert_eq!(two.bookmarks().unwrap()[0].folder, "x/y");
        two.apply_bookmark_change("b\thttps://a.test/", None, 3).unwrap();
        assert!(two.bookmarks().unwrap().is_empty());
    }
}
