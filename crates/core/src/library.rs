//! Избранное, история и загрузки в той же базе. Время — секунды с 1970 года.
use crate::bookmarks::{tidy_tags, Imported};
use crate::history::{url_hash, Gone, SAME_VISIT};
use crate::sorting::Move;
use crate::storage::Storage;
use rusqlite::{params, OptionalExtension, Result};


#[derive(Debug, PartialEq)]
pub struct Bookmark {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub folder: String,
    /// Метки через «, ».
    pub tags: String,
}

#[derive(Debug)]
pub struct Visited {
    pub url: String,
    pub title: String,
    pub visits: u32,
    pub time: i64,
}

#[derive(Debug)]
pub struct Download {
    pub id: i64,
    pub url: String,
    pub path: String,
    pub time: i64,
    pub size: i64,
    pub state: String,
}

/// Что было до последнего разбора: ссылки (номер, откуда, куда) и заведённые им папки.
const UNDO: &str = "sort_undo";

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Undo {
    moves: Vec<(i64, String, String)>,
    folders: Vec<String>,
}

/// «/ a // b /» → «a/b».
fn clean(folder: &str) -> String {
    folder.split('/').map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/")
}

impl Storage {
    /// Все папки: созданные пустыми и те, где что-то лежит.
    pub fn folders(&self) -> Result<Vec<String>> {
        let mut q = self.db.prepare("SELECT path FROM folders UNION SELECT folder FROM bookmarks WHERE folder <> '' ORDER BY 1")?;
        let rows = q.query_map([], |r| r.get(0))?;
        rows.collect()
    }

    pub fn add_folder(&self, folder: &str) -> Result<()> {
        let folder = clean(folder);
        if !folder.is_empty() {
            self.db.execute("INSERT OR IGNORE INTO folders VALUES (?1)", [folder])?;
        }
        Ok(())
    }

    /// Убирает только пустую папку: ссылки так не теряются.
    pub fn delete_folder(&self, folder: &str) -> Result<()> {
        self.db.execute("DELETE FROM folders WHERE path = ?1 AND NOT EXISTS (SELECT 1 FROM bookmarks WHERE folder = ?1)", [folder])?;
        Ok(())
    }

    pub fn move_bookmark(&self, id: i64, folder: &str) -> Result<()> {
        self.db.execute("UPDATE bookmarks SET folder = ?2 WHERE id = ?1", params![id, clean(folder)])?;
        self.add_folder(folder)
    }

    fn undo(&self) -> Result<Undo> {
        Ok(self.setting(UNDO)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    }

    pub fn can_unsort(&self) -> Result<bool> {
        Ok(!self.undo()?.moves.is_empty())
    }

    /// Перекладывает разом и запоминает, как было. Возвращает число переложенных.
    pub fn sort_bookmarks(&self, moves: &[Move]) -> Result<usize> {
        let existing = self.folders()?;
        let marks = self.bookmarks()?;
        let mut undo = Undo::default();
        let tx = self.db.unchecked_transaction()?;
        for m in moves {
            let Some(mark) = marks.iter().find(|b| b.id == m.id) else { continue };
            self.move_bookmark(m.id, &m.to)?;
            undo.moves.push((m.id, mark.folder.clone(), clean(&m.to)));
            if !existing.contains(&clean(&m.to)) && !undo.folders.contains(&clean(&m.to)) {
                undo.folders.push(clean(&m.to));
            }
        }
        if !undo.moves.is_empty() {
            self.set_setting(UNDO, &serde_json::to_string(&undo).unwrap_or_default())?;
        }
        tx.commit()?;
        Ok(undo.moves.len())
    }

    /// Возвращает как было. Переложенное после разбора руками не трогает.
    pub fn unsort_bookmarks(&self) -> Result<()> {
        let undo = self.undo()?;
        let tx = self.db.unchecked_transaction()?;
        for (id, from, to) in &undo.moves {
            self.db.execute("UPDATE bookmarks SET folder = ?2 WHERE id = ?1 AND folder = ?3", params![id, from, to])?;
            self.add_folder(from)?;
        }
        for folder in &undo.folders {
            self.delete_folder(folder)?;
        }
        self.set_setting(UNDO, "")?;
        tx.commit()
    }

    pub fn bookmarks(&self) -> Result<Vec<Bookmark>> {
        let mut q = self.db.prepare("SELECT id, url, title, folder, tags FROM bookmarks ORDER BY folder, added, id")?;
        let rows = q.query_map([], |r| Ok(Bookmark { id: r.get(0)?, url: r.get(1)?, title: r.get(2)?, folder: r.get(3)?, tags: r.get(4)? }))?;
        rows.collect()
    }

    pub fn bookmarked(&self, url: &str) -> Result<Option<i64>> {
        self.db.query_row("SELECT id FROM bookmarks WHERE url = ?1", [url], |r| r.get(0)).optional()
    }

    /// Адрес в избранном один: имеющийся не трогаем. Возвращает число добавленных.
    pub fn add_bookmarks(&mut self, list: &[Imported], now: i64) -> Result<usize> {
        let tx = self.db.transaction()?;
        let mut added = 0;
        for b in list {
            added += tx.execute("INSERT OR IGNORE INTO bookmarks (url, title, folder, added, tags) VALUES (?1, ?2, ?3, ?4, ?5)", params![b.url, b.title, b.folder, now, tidy_tags(&b.tags)])?;
        }
        tx.commit()?;
        Ok(added)
    }

    /// Заводит ссылку или меняет у имеющейся название, папку и метки.
    pub fn put_bookmark(&self, url: &str, title: &str, folder: &str, tags: &str, now: i64) -> Result<()> {
        self.db.execute(
            "INSERT INTO bookmarks (url, title, folder, added, tags) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (url) DO UPDATE SET title = ?2, folder = ?3, tags = ?5",
            params![url, title, clean(folder), now, tidy_tags(tags)],
        )?;
        self.add_folder(folder)
    }

    pub fn edit_bookmark(&self, id: i64, title: &str, folder: &str, tags: &str) -> Result<()> {
        self.db.execute("UPDATE bookmarks SET title = ?2, tags = ?3 WHERE id = ?1", params![id, title.trim(), tidy_tags(tags)])?;
        self.move_bookmark(id, folder)
    }

    pub fn delete_bookmark(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM bookmarks WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn visit(&self, url: &str, title: &str, now: i64) -> Result<()> {
        // Освежённое здесь становится своим: иначе новое время не уехало бы на другие компьютеры.
        let recent = self.db.execute("UPDATE visits SET time = ?2, remote = 0 WHERE id = (SELECT id FROM visits WHERE url = ?1 ORDER BY time DESC, id DESC LIMIT 1) AND time > ?3", params![url, now, now - SAME_VISIT])?;
        if recent == 0 {
            self.db.execute("INSERT INTO visits (url, title, time) VALUES (?1, ?2, ?3)", params![url, title, now])?;
        }
        // Новый заход увеличивает счёт, повторный в тот же срок только освежает время.
        self.db.execute(
            "INSERT INTO pages VALUES (?1, ?2, 1, ?3) ON CONFLICT (url) DO UPDATE SET visits = visits + ?4, time = ?3, title = CASE ?4 WHEN 1 THEN ?2 ELSE title END",
            params![url, title, now, i64::from(recent == 0)],
        )?;
        Ok(())
    }

    /// Название приходит позже адреса.
    pub fn retitle(&self, url: &str, title: &str) -> Result<()> {
        self.db.execute("UPDATE visits SET title = ?2 WHERE id = (SELECT max(id) FROM visits WHERE url = ?1)", [url, title])?;
        self.db.execute("UPDATE pages SET title = ?2 WHERE url = ?1", [url, title])?;
        Ok(())
    }

    /// Адреса по одному разу, свежие первыми.
    pub fn history(&self, limit: usize) -> Result<Vec<Visited>> {
        let mut q = self.db.prepare("SELECT url, title, visits, time FROM pages ORDER BY time DESC LIMIT ?1")?;
        let rows = q.query_map([limit as i64], |r| Ok(Visited { url: r.get(0)?, title: r.get(1)?, visits: r.get(2)?, time: r.get(3)? }))?;
        rows.collect()
    }

    /// Убирает адрес из истории здесь и, через отметку, на других компьютерах.
    pub fn forget(&self, url: &str, now: i64) -> Result<()> {
        // Часы другого компьютера могли спешить: закрываем всё, что уже известно.
        let newest: Option<i64> = self.db.query_row("SELECT max(time) FROM visits WHERE url = ?1", [url], |r| r.get(0))?;
        self.note_gone(Gone { u: url_hash(url), from: 0, to: newest.unwrap_or(0).max(now), at: now })?;
        self.forget_video(url)?;
        self.db.execute("DELETE FROM visits WHERE url = ?1", [url])?;
        self.db.execute("DELETE FROM pages WHERE url = ?1", [url])?;
        self.scrub()
    }

    /// Стирает посещения начиная с `since` (0 — все).
    pub fn forget_since(&self, since: i64, now: i64) -> Result<()> {
        let newest: Option<i64> = self.db.query_row("SELECT max(time) FROM visits WHERE time >= ?1", [since], |r| r.get(0))?;
        self.note_gone(Gone { u: 0, from: since, to: newest.unwrap_or(0).max(now), at: now })?;
        self.db.execute("DELETE FROM visits WHERE time >= ?1", [since])?;
        self.db.execute("DELETE FROM video WHERE at >= ?1", [since])?;
        self.count_pages()?;
        self.scrub()
    }

    pub fn forget_before(&self, time: i64) -> Result<()> {
        if self.db.execute("DELETE FROM visits WHERE time < ?1", [time])? > 0 {
            self.count_pages()?;
        }
        Ok(())
    }

    /// Пересчитывает сводку после удаления куска истории.
    fn count_pages(&self) -> Result<()> {
        // При max() SQLite берёт остальные столбцы из той же строки, то есть свежее название.
        self.db.execute_batch("BEGIN; DELETE FROM pages; INSERT INTO pages SELECT url, title, count(*), max(time) FROM visits GROUP BY url; COMMIT;")
    }

    pub fn add_download(&self, url: &str, path: &str, now: i64) -> Result<i64> {
        self.db.execute("INSERT INTO downloads (url, path, time, size, state) VALUES (?1, ?2, ?3, 0, 'running')", params![url, path, now])?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn finish_download(&self, id: i64, path: &str, size: i64, state: &str) -> Result<()> {
        self.db.execute("UPDATE downloads SET path = ?2, size = ?3, state = ?4 WHERE id = ?1", params![id, path, size, state])?;
        Ok(())
    }

    /// Не законченные в прошлый запуск уже не закончатся.
    pub fn interrupt_downloads(&self) -> Result<()> {
        self.db.execute("UPDATE downloads SET state = 'failed' WHERE state = 'running'", [])?;
        Ok(())
    }

    pub fn downloads(&self, limit: usize) -> Result<Vec<Download>> {
        let mut q = self.db.prepare("SELECT id, url, path, time, size, state FROM downloads ORDER BY id DESC LIMIT ?1")?;
        let rows = q.query_map([limit as i64], |r| Ok(Download { id: r.get(0)?, url: r.get(1)?, path: r.get(2)?, time: r.get(3)?, size: r.get(4)?, state: r.get(5)? }))?;
        rows.collect()
    }

    /// Очищает список; сами файлы и идущие загрузки остаются.
    pub fn clear_downloads(&self) -> Result<()> {
        self.db.execute("DELETE FROM downloads WHERE state <> 'running'", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visits_are_grouped_and_cleared_by_period() {
        let s = Storage::in_memory().unwrap();
        s.visit("https://a.test", "", 1000).unwrap();
        s.visit("https://a.test", "", 1010).unwrap();
        s.retitle("https://a.test", "A").unwrap();
        s.visit("https://b.test", "B", 1020).unwrap();
        s.visit("https://a.test", "A2", 9000).unwrap();
        let all = s.history(10).unwrap();
        assert_eq!((all.len(), all[0].title.as_str(), all[0].visits), (2, "A2", 2));
        s.forget_since(5000, 9500).unwrap();
        let all = s.history(10).unwrap();
        assert_eq!((all[0].url.as_str(), all[1].title.as_str(), all[1].visits), ("https://b.test", "A", 1));
    }

    /// Было и стало на 100 000 посещений: cargo test --release -p miniweb-core history_speed -- --ignored --nocapture
    #[test]
    #[ignore]
    fn history_speed() {
        let s = Storage::in_memory().unwrap();
        s.db.execute_batch("BEGIN").unwrap();
        for i in 0..100_000i64 {
            s.visit(&format!("https://site{}.test/page/{}", i % 300, i % 20_000), "Название страницы для замера", i * 2000).unwrap();
        }
        s.db.execute_batch("COMMIT").unwrap();
        for limit in [500i64, 20_000] {
            let t = std::time::Instant::now();
            let mut old = s.db.prepare("SELECT url, title, count(*), max(time) FROM visits GROUP BY url ORDER BY max(time) DESC LIMIT ?1").unwrap();
            let n = old.query_map([limit], |r| r.get::<_, String>(0)).unwrap().count();
            println!("было: {n} адресов за {} мс", t.elapsed().as_millis());
            let t = std::time::Instant::now();
            let n = s.history(limit as usize).unwrap().len();
            println!("стало: {n} адресов за {} мс", t.elapsed().as_millis());
        }
    }

    #[test]
    fn sorting_can_be_undone() {
        let mut s = Storage::in_memory().unwrap();
        let one = |url: &str| Imported { url: url.into(), title: String::new(), folder: String::new(), tags: String::new() };
        s.add_bookmarks(&[one("https://github.com/a"), one("https://github.com/b")], 1).unwrap();
        let moves = crate::sorting::propose(&s.bookmarks().unwrap(), false);
        assert_eq!(s.sort_bookmarks(&moves).unwrap(), 2);
        assert!(s.can_unsort().unwrap());
        // Одну после разбора переложили руками: отмена её не трогает.
        let hand = s.bookmarked("https://github.com/b").unwrap().unwrap();
        s.move_bookmark(hand, "Своё").unwrap();
        s.unsort_bookmarks().unwrap();
        let folders: Vec<String> = s.bookmarks().unwrap().into_iter().map(|b| b.folder).collect();
        assert_eq!(folders, ["", "Своё"]);
        assert_eq!(s.folders().unwrap(), ["Своё"]);
        assert!(!s.can_unsort().unwrap());
    }

    #[test]
    fn bookmarks_are_not_duplicated() {
        let mut s = Storage::in_memory().unwrap();
        let one = |title: &str| Imported { url: "https://a.test".into(), title: title.into(), folder: "x".into(), tags: String::new() };
        assert_eq!(s.add_bookmarks(&[one("A"), one("B")], 1).unwrap(), 1);
        let id = s.bookmarked("https://a.test").unwrap().unwrap();
        s.edit_bookmark(id, " Новое ", "/ y // z /", " Работа ,, срочно, работа").unwrap();
        assert_eq!(s.bookmarks().unwrap(), [Bookmark { id, url: "https://a.test".into(), title: "Новое".into(), folder: "y/z".into(), tags: "Работа, срочно".into() }]);
        s.add_folder("пустая").unwrap();
        s.delete_folder("y/z").unwrap();
        assert_eq!(s.folders().unwrap(), ["y/z", "пустая"]);
        s.delete_folder("пустая").unwrap();
        assert_eq!(s.folders().unwrap(), ["y/z"]);
        s.delete_bookmark(id).unwrap();
        assert_eq!(s.bookmarked("https://a.test").unwrap(), None);
    }
}
