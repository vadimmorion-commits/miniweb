//! Синхронизация истории. История большая, поэтому она идёт отдельным файлом, а не в общем журнале сверки.
//!
//! Каждый компьютер кладёт в свой файл только СВОИ посещения (не больше [`SENT_LIMIT`] за [`SENT_DAYS`] дней)
//! и все известные ему отметки об очистке ([`Gone`]). Отметки только накапливаются, поэтому порядок и повторы
//! сверок ничего не меняют, а старый файл или долго выключенный компьютер не возвращают удалённое.
//! Отметка живёт, пока живёт сама история ([`KEEP`]): всё, что она закрывает, старше уже не принимается.
use crate::storage::{Result, Storage};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Сколько истории хранится; старше стирается при запуске.
pub const KEEP: i64 = 365 * 24 * 3600;
/// Передаётся только недавнее: за столько дней и не больше стольких посещений.
pub const SENT_DAYS: i64 = 90;
pub const SENT_LIMIT: usize = 5_000;
/// Адрес длиннее не передаётся, название обрезается.
const URL_LIMIT: usize = 2_000;
const TITLE_LIMIT: usize = 200;
/// Повторный заход в этот срок — то же посещение (как в `Storage::visit`).
pub(crate) const SAME_VISIT: i64 = 30 * 60;
/// Запас на расхождение часов при подключении и для записей «из будущего».
const SKEW: i64 = 10 * 60;
const AHEAD: i64 = 7 * 24 * 3600;

/// «Удалено всё, что было с `from` по `to`»: по всем адресам (`u` = 0) или по одному.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Gone {
    /// Отпечаток адреса: самого удалённого адреса в отметке нет.
    pub u: i64,
    pub from: i64,
    pub to: i64,
    /// Когда очистили.
    pub at: i64,
}

impl Gone {
    fn covers(&self, hash: i64, time: i64) -> bool {
        (self.u == 0 || self.u == hash) && (self.from..=self.to).contains(&time)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub u: String,
    #[serde(default)]
    pub n: String,
    pub t: i64,
}

/// Содержимое файла. Незнакомые поля будущих версий пропускаются.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    #[serde(default)]
    pub visits: Vec<Visit>,
    #[serde(default)]
    pub gone: Vec<Gone>,
}

/// FNV-1a: одинаковый на всех компьютерах и во всех сборках.
pub fn url_hash(url: &str) -> i64 {
    url.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)) as i64
}

fn web(url: &str) -> bool {
    url.len() <= URL_LIMIT && (url.starts_with("http://") || url.starts_with("https://"))
}

impl Storage {
    fn gone(&self) -> Result<Vec<Gone>> {
        let mut q = self.db.prepare("SELECT url, since, until, at FROM history_gone ORDER BY until, since, url")?;
        let rows = q.query_map([], |r| Ok(Gone { u: r.get(0)?, from: r.get(1)?, to: r.get(2)?, at: r.get(3)? }))?;
        rows.collect()
    }

    fn keep_gone(&self, g: &Gone) -> Result<()> {
        self.db.execute("INSERT OR IGNORE INTO history_gone VALUES (?1, ?2, ?3, ?4)", params![g.u, g.from, g.to, g.at])?;
        Ok(())
    }

    /// Человек очистил историю. Отметка нужна, только если синхронизацию хоть раз включали: иначе
    /// очистка, сделанная задолго до подключения, стёрла бы историю других компьютеров.
    pub(crate) fn note_gone(&self, g: Gone) -> Result<()> {
        if self.setting("sync_id")?.is_some_and(|id| !id.is_empty()) {
            self.keep_gone(&g)?;
        }
        Ok(())
    }

    /// Начинаем с другим ключом: прежние отметки к нему не относятся.
    pub fn reset_history_sync(&self) -> Result<()> {
        self.db.execute("DELETE FROM history_gone", [])?;
        Ok(())
    }

    /// Что положить в свой файл.
    pub fn history_export(&self, now: i64) -> Result<History> {
        let mut q = self.db.prepare("SELECT url, title, time FROM visits WHERE remote = 0 AND time > ?1 AND length(url) <= ?2 ORDER BY time DESC, id DESC LIMIT ?3")?;
        let rows = q.query_map(params![now - SENT_DAYS * 24 * 3600, URL_LIMIT as i64, SENT_LIMIT as i64], |r| {
            Ok(Visit { u: r.get(0)?, n: r.get::<_, String>(1)?.chars().take(TITLE_LIMIT).collect(), t: r.get(2)? })
        })?;
        let visits = rows.collect::<Result<Vec<_>>>()?.into_iter().filter(|v| web(&v.u)).collect();
        let gone = self.gone()?.into_iter().filter(|g| g.to >= now - KEEP).collect();
        Ok(History { visits, gone })
    }

    /// Вбирает чужие файлы (и отметки из своего — базу могли вернуть из старой копии). `since` — когда этот
    /// компьютер подключился: очистки, сделанные раньше, его собственную историю не трогают.
    /// `true` — что-то изменилось.
    pub fn history_import(&self, files: &[History], since: i64, now: i64) -> Result<bool> {
        let cutoff = now - KEEP;
        let tx = self.db.unchecked_transaction()?;
        let mut all: HashSet<(i64, i64, i64)> = self.gone()?.iter().map(|g| (g.u, g.from, g.to)).collect();
        let new: Vec<Gone> = files.iter().flat_map(|f| &f.gone).filter(|g| g.to >= cutoff && all.insert((g.u, g.from, g.to))).copied().collect();
        let mut touched: HashSet<String> = HashSet::new();
        let mut removed = 0;
        if !new.is_empty() {
            // Адреса в отметках спрятаны под отпечатком: сверяем со своими один раз.
            let mut addresses: HashMap<i64, Vec<String>> = HashMap::new();
            if new.iter().any(|g| g.u != 0) {
                let wanted: HashSet<i64> = new.iter().map(|g| g.u).collect();
                let mut q = tx.prepare("SELECT url FROM pages")?;
                for url in q.query_map([], |r| r.get::<_, String>(0))? {
                    let url = url?;
                    let hash = url_hash(&url);
                    if wanted.contains(&hash) {
                        addresses.entry(hash).or_default().push(url);
                    }
                }
            }
            for g in &new {
                // Своё удаляется только отметками, поставленными после подключения.
                let own = g.at >= since - SKEW;
                if g.u == 0 {
                    let mut q = tx.prepare("SELECT DISTINCT url FROM visits WHERE time BETWEEN ?1 AND ?2 AND (remote = 1 OR ?3)")?;
                    for url in q.query_map(params![g.from, g.to, own], |r| r.get(0))? {
                        touched.insert(url?);
                    }
                    removed += tx.execute("DELETE FROM visits WHERE time BETWEEN ?1 AND ?2 AND (remote = 1 OR ?3)", params![g.from, g.to, own])?;
                    if own {
                        tx.execute("DELETE FROM video WHERE at BETWEEN ?1 AND ?2", params![g.from, g.to])?;
                    }
                } else {
                    for url in addresses.get(&g.u).into_iter().flatten() {
                        removed += tx.execute("DELETE FROM visits WHERE url = ?1 AND time BETWEEN ?2 AND ?3 AND (remote = 1 OR ?4)", params![url, g.from, g.to, own])?;
                        touched.insert(url.clone());
                        if own {
                            self.forget_video(url)?;
                        }
                    }
                }
                self.keep_gone(g)?;
            }
        }
        // Отметки по одному адресу ищутся по отпечатку, по всем — перебором: вторых единицы.
        let mut ranges = Vec::new();
        let mut single: HashMap<i64, Vec<Gone>> = HashMap::new();
        for g in self.gone()? {
            match g.u {
                0 => ranges.push(g),
                u => single.entry(u).or_default().push(g),
            }
        }
        let mut changed = 0;
        {
            let mut near = tx.prepare("SELECT id, time, remote, title FROM visits WHERE url = ?1 AND time > ?2 AND time < ?3 ORDER BY time DESC LIMIT 1")?;
            for v in files.iter().flat_map(|f| &f.visits) {
                if v.t < cutoff || v.t > now + AHEAD || !web(&v.u) {
                    continue;
                }
                let hash = url_hash(&v.u);
                if ranges.iter().chain(single.get(&hash).into_iter().flatten()).any(|g| g.covers(hash, v.t)) {
                    continue;
                }
                let title: String = v.n.chars().take(TITLE_LIMIT).collect();
                let found = near
                    .query_row(params![v.u, v.t - SAME_VISIT, v.t + SAME_VISIT], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, bool>(2)?, r.get::<_, String>(3)?)))
                    .optional()?;
                let done = match found {
                    None => tx.execute("INSERT INTO visits (url, title, time, remote) VALUES (?1, ?2, ?3, 1)", params![v.u, title, v.t])?,
                    // Там страницу обновили ещё раз: двигаем время только у чужой записи.
                    Some((id, time, true, _)) if v.t > time => tx.execute("UPDATE visits SET time = ?2, title = CASE ?3 WHEN '' THEN title ELSE ?3 END WHERE id = ?1", params![id, v.t, title])?,
                    Some((id, _, _, old)) if old.is_empty() && !title.is_empty() => tx.execute("UPDATE visits SET title = ?2 WHERE id = ?1", params![id, title])?,
                    Some(_) => 0,
                };
                if done > 0 {
                    changed += done;
                    touched.insert(v.u.clone());
                }
            }
        }
        for url in &touched {
            tx.execute("DELETE FROM pages WHERE url = ?1", [url])?;
            // При max() SQLite берёт остальные столбцы из той же строки.
            tx.execute("INSERT INTO pages SELECT url, title, count(*), max(time) FROM visits WHERE url = ?1 GROUP BY url", [url])?;
        }
        // Устаревшие и поглощённые «очисткой всего» отметки не копим.
        tx.execute("DELETE FROM history_gone WHERE until < ?1", [cutoff])?;
        tx.execute(
            "DELETE FROM history_gone WHERE EXISTS (SELECT 1 FROM history_gone AS a WHERE a.url = 0 AND a.since = 0 AND a.until >= history_gone.until AND a.at >= history_gone.at AND a.rowid <> history_gone.rowid)",
            [],
        )?;
        tx.commit()?;
        if removed > 0 {
            self.scrub()?;
        }
        Ok(removed + changed > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 3600;
    const NOW: i64 = 1_800_000_000;

    fn computer() -> Storage {
        let s = Storage::in_memory().unwrap();
        s.set_setting("sync_id", "aa").unwrap();
        s
    }

    fn urls(s: &Storage) -> Vec<String> {
        let mut list: Vec<String> = s.history(100).unwrap().into_iter().map(|v| v.url.trim_start_matches("https://").to_string()).collect();
        list.sort();
        list
    }

    fn visit(s: &Storage, name: &str, time: i64) {
        s.visit(&format!("https://{name}"), name, time).unwrap();
    }

    /// Один прочёл файл другого.
    fn pull(to: &Storage, from: &History, now: i64) -> bool {
        // Через текст, как в настоящем файле.
        let file: History = serde_json::from_str(&serde_json::to_string(from).unwrap()).unwrap();
        to.history_import(std::slice::from_ref(&file), 0, now).unwrap()
    }

    #[test]
    fn visits_travel_once_and_repeats_change_nothing() {
        let (a, b) = (computer(), computer());
        visit(&a, "one", NOW - 100);
        visit(&a, "two", NOW - 50);
        visit(&b, "own", NOW - 70);
        let file = a.history_export(NOW).unwrap();
        assert!(pull(&b, &file, NOW));
        assert!(!pull(&b, &file, NOW + 1), "повторная сверка ничего не меняет");
        assert_eq!(urls(&b), ["one", "own", "two"]);
        // Чужое дальше не пересылается: в файле B только своё.
        assert_eq!(b.history_export(NOW).unwrap().visits.iter().map(|v| v.n.as_str()).collect::<Vec<_>>(), ["own"]);
        assert!(pull(&a, &b.history_export(NOW).unwrap(), NOW));
        assert_eq!(urls(&a), ["one", "own", "two"]);
        assert!(a.history(100).unwrap().iter().all(|v| v.visits == 1));
        // Ту же страницу на A обновили — на B это всё ещё одно посещение.
        visit(&a, "one", NOW + 600);
        assert!(pull(&b, &a.history_export(NOW + 600).unwrap(), NOW + 600));
        let one = b.history(100).unwrap().into_iter().find(|v| v.url == "https://one").unwrap();
        assert_eq!((one.visits, one.time), (1, NOW + 600));
    }

    /// Оба компьютера с общей историей: давней (10 дней), вчерашней и свежей.
    fn pair() -> (Storage, Storage) {
        let (a, b) = (computer(), computer());
        visit(&a, "old", NOW - 10 * DAY);
        visit(&a, "week", NOW - 3 * DAY);
        visit(&b, "fresh", NOW - 3600);
        visit(&b, "old-b", NOW - 20 * DAY);
        pull(&b, &a.history_export(NOW).unwrap(), NOW);
        pull(&a, &b.history_export(NOW).unwrap(), NOW);
        assert_eq!(urls(&a), urls(&b));
        (a, b)
    }

    #[test]
    fn clearing_a_period_or_one_entry_reaches_the_others_and_never_returns() {
        for (since, left) in [(NOW - DAY, vec!["old", "old-b", "week"]), (NOW - 7 * DAY, vec!["old", "old-b"]), (0, vec![])] {
            let (a, b) = pair();
            // Файл, записанный B до очистки: B потом долго выключен, а файл лежит в папке.
            let stale = b.history_export(NOW).unwrap();
            a.forget_since(since, NOW + 10).unwrap();
            assert_eq!(urls(&a), left);
            assert!(!pull(&a, &stale, NOW + 20), "старый файл ничего не возвращает");
            assert_eq!(urls(&a), left);
            assert_eq!(pull(&b, &a.history_export(NOW + 20).unwrap(), NOW + 30), true);
            assert_eq!(urls(&b), left);
            pull(&a, &b.history_export(NOW + 40).unwrap(), NOW + 40);
            assert_eq!((urls(&a), urls(&b)), (urls(&a), urls(&a)));
            // Заход после очистки — обычный, он доезжает.
            visit(&b, "week", NOW + 100);
            pull(&a, &b.history_export(NOW + 110).unwrap(), NOW + 110);
            assert!(urls(&a).contains(&"week".to_string()));
        }
        let (a, b) = pair();
        let stale = a.history_export(NOW).unwrap();
        b.forget("https://old", NOW + 10).unwrap();
        pull(&a, &b.history_export(NOW + 20).unwrap(), NOW + 20);
        assert_eq!(urls(&a), ["fresh", "old-b", "week"]);
        pull(&b, &stale, NOW + 30);
        assert_eq!(urls(&b), ["fresh", "old-b", "week"]);
        // В отметке нет самого адреса.
        let text = serde_json::to_string(&History { visits: Vec::new(), ..b.history_export(NOW + 30).unwrap() }).unwrap();
        assert!(!text.contains("old"), "{text}");
    }

    #[test]
    fn a_third_computer_and_a_relay_cannot_resurrect() {
        let (a, b) = pair();
        let stale_b = b.history_export(NOW).unwrap();
        a.forget_since(0, NOW + 10).unwrap();
        // C подключился после очистки: читает старый файл B и новый файл A в любом порядке.
        let c = computer();
        let a_file = a.history_export(NOW + 20).unwrap();
        c.history_import(&[stale_b.clone(), a_file.clone()], NOW + 15, NOW + 20).unwrap();
        assert!(urls(&c).is_empty());
        // Сначала пришёл только старый файл, файл с отметкой — позже.
        let d = computer();
        d.history_import(std::slice::from_ref(&stale_b), NOW + 15, NOW + 20).unwrap();
        assert!(!urls(&d).is_empty());
        d.history_import(std::slice::from_ref(&a_file), NOW + 15, NOW + 25).unwrap();
        assert!(urls(&d).is_empty());
        // Отметка передаётся дальше: A больше нет, а C всё равно защищает.
        let relay = c.history_export(NOW + 30).unwrap();
        d.history_import(&[relay, stale_b], NOW + 15, NOW + 30).unwrap();
        assert!(urls(&d).is_empty());
    }

    #[test]
    fn joining_keeps_own_history_and_old_marks_expire() {
        let a = computer();
        visit(&a, "a", NOW - 100);
        a.forget_since(0, NOW - 50).unwrap();
        // B подключается позже: своё, что было раньше очистки на A, остаётся у него.
        let b = computer();
        visit(&b, "mine", NOW - 500);
        b.history_import(&[a.history_export(NOW).unwrap()], NOW + 3600, NOW + 3600).unwrap();
        assert_eq!(urls(&b), ["mine"]);
        // На A оно не появляется: очищено.
        pull(&a, &b.history_export(NOW + 3600).unwrap(), NOW + 3600);
        assert!(urls(&a).is_empty());
        // Через год отметка не нужна: всё, что она закрывала, уже не принимается.
        let later = NOW + KEEP + DAY;
        let stale = b.history_export(NOW).unwrap();
        pull(&a, &stale, later);
        assert!(urls(&a).is_empty() && a.history_export(later).unwrap().gone.is_empty());
    }

    #[test]
    fn clock_ahead_on_the_other_computer() {
        let (a, b) = (computer(), computer());
        visit(&b, "future", NOW + 1800);
        pull(&a, &b.history_export(NOW).unwrap(), NOW);
        a.forget_since(NOW - DAY, NOW).unwrap();
        pull(&a, &b.history_export(NOW).unwrap(), NOW + 1);
        assert!(urls(&a).is_empty(), "запись с часами вперёд тоже не возвращается");
        pull(&b, &a.history_export(NOW).unwrap(), NOW + 2);
        assert!(urls(&b).is_empty());
    }

    #[test]
    fn nothing_is_noted_without_sync_and_files_are_bounded() {
        let plain = Storage::in_memory().unwrap();
        visit(&plain, "x", NOW);
        plain.forget_since(0, NOW).unwrap();
        assert!(plain.history_export(NOW).unwrap().gone.is_empty());
        let s = computer();
        visit(&s, "ancient", NOW - (SENT_DAYS + 1) * DAY);
        s.visit(&format!("https://long/{}", "a".repeat(URL_LIMIT)), "", NOW).unwrap();
        s.visit("https://t", &"я".repeat(1000), NOW).unwrap();
        for i in 0..SENT_LIMIT + 10 {
            s.visit(&format!("https://n{i}"), "", NOW - 10).unwrap();
        }
        let file = s.history_export(NOW).unwrap();
        assert!(file.visits.len() <= SENT_LIMIT && file.visits.iter().all(|v| v.u.len() <= URL_LIMIT && v.n.chars().count() <= TITLE_LIMIT && v.u != "https://ancient"));
        // Чужой файл с не-веб адресом и с неизвестными полями.
        let odd: History = serde_json::from_str(&format!(r#"{{"visits":[{{"u":"file://x","t":{NOW}}},{{"u":"https://ok","t":{NOW},"new":1}}],"later":[]}}"#)).unwrap();
        let t = computer();
        t.history_import(&[odd], 0, NOW).unwrap();
        assert_eq!(urls(&t), ["ok"]);
    }
}
