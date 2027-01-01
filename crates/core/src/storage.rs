//! SQLite: сессия, настройки, уровни защиты сайтов. Схема меняется миграциями.
use crate::blocker::Level;
use crate::tabs::{Tab, Tabs, TabId};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;

pub use rusqlite::Result;
pub use rusqlite::Result as StorageResult;

/// Номер миграции = её место в списке. Старые не менять, только добавлять.
const MIGRATIONS: &[&str] = &["
    CREATE TABLE tabs (pos INTEGER PRIMARY KEY, url TEXT NOT NULL, title TEXT NOT NULL, icon TEXT NOT NULL, active INTEGER NOT NULL);
    CREATE TABLE closed_tabs (pos INTEGER PRIMARY KEY, url TEXT NOT NULL, title TEXT NOT NULL, icon TEXT NOT NULL);
    CREATE TABLE browser_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE domain_exceptions (host TEXT PRIMARY KEY);
", "
    CREATE TABLE site_settings (host TEXT PRIMARY KEY, level TEXT NOT NULL);
    INSERT OR IGNORE INTO site_settings SELECT CASE WHEN host LIKE 'www.%' THEN substr(host, 5) ELSE host END, 'off' FROM domain_exceptions;
    DROP TABLE domain_exceptions;
", "
    CREATE TABLE passwords (id INTEGER PRIMARY KEY, origin TEXT NOT NULL, username TEXT NOT NULL, secret BLOB NOT NULL, UNIQUE (origin, username));
", "
    ALTER TABLE passwords ADD COLUMN locked INTEGER NOT NULL DEFAULT 0;
", "
    CREATE TABLE bookmarks (id INTEGER PRIMARY KEY, url TEXT NOT NULL UNIQUE, title TEXT NOT NULL, folder TEXT NOT NULL, added INTEGER NOT NULL);
    CREATE TABLE visits (id INTEGER PRIMARY KEY, url TEXT NOT NULL, title TEXT NOT NULL, time INTEGER NOT NULL);
    CREATE INDEX visits_url ON visits (url);
    CREATE INDEX visits_time ON visits (time);
    CREATE TABLE downloads (id INTEGER PRIMARY KEY, url TEXT NOT NULL, path TEXT NOT NULL, time INTEGER NOT NULL, size INTEGER NOT NULL, state TEXT NOT NULL);
", "
    CREATE TABLE folders (path TEXT PRIMARY KEY);
", "
    -- Сводка посещений по адресам: чтобы не пересчитывать всю историю на каждый запрос.
    CREATE TABLE pages (url TEXT PRIMARY KEY, title TEXT NOT NULL, visits INTEGER NOT NULL, time INTEGER NOT NULL);
    CREATE INDEX pages_time ON pages (time);
    INSERT INTO pages SELECT url, title, count(*), max(time) FROM visits GROUP BY url;
", "
    ALTER TABLE bookmarks ADD COLUMN tags TEXT NOT NULL DEFAULT '';
", "
    CREATE TABLE dial (url TEXT PRIMARY KEY, title TEXT NOT NULL, icon TEXT NOT NULL DEFAULT '', pos INTEGER NOT NULL);
", "
    -- Группы отдельными таблицами: прежняя сборка пишет `tabs` по числу столбцов и менять её нельзя.
    -- Вкладка сверяется по месту и адресу.
    CREATE TABLE tab_groups (pos INTEGER PRIMARY KEY, id INTEGER NOT NULL, name TEXT NOT NULL);
    CREATE TABLE tab_group (pos INTEGER PRIMARY KEY, url TEXT NOT NULL, grp INTEGER NOT NULL, last INTEGER NOT NULL);
    CREATE TABLE closed_group (pos INTEGER PRIMARY KEY, url TEXT NOT NULL, grp INTEGER NOT NULL);
", "
    -- Параллельный просмотр: части по порядку `slot`; вкладка, как и в `tab_group`, сверяется по месту и адресу.
    CREATE TABLE tab_split (split INTEGER NOT NULL, slot INTEGER NOT NULL, pos INTEGER NOT NULL, url TEXT NOT NULL, stacked INTEGER NOT NULL, cuts TEXT NOT NULL);
", "
    -- Синхронизация истории: `remote` — посещение с другого компьютера; отметки об очистке хранят
    -- отпечаток адреса, а не сам адрес (0 — все адреса).
    ALTER TABLE visits ADD COLUMN remote INTEGER NOT NULL DEFAULT 0;
    CREATE TABLE history_gone (url INTEGER NOT NULL, since INTEGER NOT NULL, until INTEGER NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (url, since, until));
", "
    CREATE TABLE video (url TEXT PRIMARY KEY, pos INTEGER NOT NULL, at INTEGER NOT NULL);
", "
    -- Закреплённые вкладки: как и группа, сверяются по месту и адресу.
    CREATE TABLE tab_pinned (pos INTEGER PRIMARY KEY, url TEXT NOT NULL);
", "
    -- Подписки на каналы: что вышло и что из этого ещё не смотрели.
    CREATE TABLE channels (id TEXT PRIMARY KEY, title TEXT NOT NULL, kids INTEGER NOT NULL);
    CREATE TABLE videos (id TEXT PRIMARY KEY, channel TEXT NOT NULL, title TEXT NOT NULL, published TEXT NOT NULL, fresh INTEGER NOT NULL);
"];

/// Запись без пароля.
#[derive(Clone, Debug, PartialEq)]
pub struct Login {
    pub id: i64,
    pub origin: String,
    pub username: String,
    /// Зашифрован ещё и мастер-паролем.
    pub locked: bool,
}

pub struct Storage {
    pub(crate) db: Connection,
}

impl Storage {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut db: Connection) -> Result<Self> {
        // WAL и NORMAL: сбой программы не теряет записанное, диск не дёргается.
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        // Удалённое и заменённое не должно оставаться в свободных страницах файла.
        db.pragma_update(None, "secure_delete", true)?;
        let done: usize = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(done) {
            let tx = db.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", i + 1)?;
            tx.commit()?;
        }
        Ok(Self { db })
    }

    pub fn save_session(&mut self, tabs: &Tabs) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute_batch("DELETE FROM tabs; DELETE FROM closed_tabs; DELETE FROM tab_groups; DELETE FROM tab_group; DELETE FROM closed_group; DELETE FROM tab_split; DELETE FROM tab_pinned;")?;
        // Приватные на диск не идут. Если активна приватная, после запуска откроется соседняя обычная из той же группы.
        let at = tabs.active_index();
        let near = |t: &&Tab| !t.private && t.group == tabs.current();
        let active = tabs.list()[..=at].iter().rev().find(near).or_else(|| tabs.list()[at..].iter().find(near)).map(|t| t.id);
        for (pos, g) in tabs.groups().iter().enumerate() {
            tx.execute("INSERT INTO tab_groups VALUES (?1, ?2, ?3)", params![pos, g.id, g.name])?;
        }
        tx.execute("INSERT OR REPLACE INTO browser_settings VALUES ('group_current', ?1)", [tabs.current().to_string()])?;
        for (pos, t) in tabs.list().iter().filter(|t| !t.private).enumerate() {
            tx.execute(
                "INSERT INTO tabs VALUES (?1, ?2, ?3, ?4, ?5)",
                params![pos, t.url, t.title, t.icon, Some(t.id) == active],
            )?;
            let last = Some(t.id) == active || t.group != tabs.current() && tabs.groups().iter().any(|g| g.active == t.id);
            tx.execute("INSERT INTO tab_group VALUES (?1, ?2, ?3, ?4)", params![pos, t.url, t.group, last])?;
            if t.pinned {
                tx.execute("INSERT INTO tab_pinned VALUES (?1, ?2)", params![pos, t.url])?;
            }
        }
        let saved: Vec<TabId> = tabs.list().iter().filter(|t| !t.private).map(|t| t.id).collect();
        for (n, split) in tabs.splits().iter().enumerate() {
            let cuts = split.cuts.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
            // Приватные части на диск не идут: остаётся то, что сохранено.
            for (slot, pos) in split.tabs.iter().filter_map(|id| saved.iter().position(|s| s == id)).enumerate() {
                let url = tabs.get(saved[pos]).map_or("", |t| &t.url);
                tx.execute("INSERT INTO tab_split VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![n, slot, pos, url, split.stacked, cuts])?;
            }
        }
        for (pos, t) in tabs.closed().enumerate() {
            tx.execute("INSERT INTO closed_tabs VALUES (?1, ?2, ?3, ?4)", params![pos, t.url, t.title, t.icon])?;
            tx.execute("INSERT INTO closed_group VALUES (?1, ?2, ?3)", params![pos, t.url, t.group])?;
        }
        tx.commit()
    }

    pub fn load_session(&self) -> Result<Tabs> {
        let tab = |r: &rusqlite::Row| Ok(Tab { url: r.get(0)?, title: r.get(1)?, icon: r.get(2)?, ..Tab::default() });
        // Группа вкладки и отметка «была активной», по месту; не тот адрес — запись от другого списка.
        let grouped = |sql: &str| -> Result<HashMap<usize, (String, u32, bool)>> {
            let mut q = self.db.prepare(sql)?;
            let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)? as usize, (r.get(1)?, r.get(2)?, r.get(3)?))))?;
            rows.collect()
        };
        let open = grouped("SELECT pos, url, grp, last FROM tab_group")?;
        let gone = grouped("SELECT pos, url, grp, 0 FROM closed_group")?;
        let place = |map: &HashMap<usize, (String, u32, bool)>, pos: usize, url: &str| map.get(&pos).filter(|g| g.0 == url).map_or((0, false), |g| (g.1, g.2));
        let mut q = self.db.prepare("SELECT pos, url FROM tab_pinned")?;
        let pinned = q.query_map([], |r| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, String>(1)?)))?.collect::<Result<HashMap<_, _>>>()?;
        let mut active = 0;
        let mut list = Vec::new();
        let mut last = Vec::new();
        let mut q = self.db.prepare("SELECT url, title, icon, active FROM tabs ORDER BY pos")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            if r.get(3)? {
                active = list.len();
            }
            let mut t = tab(r)?;
            let (group, was) = place(&open, list.len(), &t.url);
            t.group = group;
            t.pinned = pinned.get(&list.len()) == Some(&t.url);
            if was {
                last.push(list.len());
            }
            list.push(t);
        }
        let mut q = self.db.prepare("SELECT url, title, icon FROM closed_tabs ORDER BY pos")?;
        let mut closed = q.query_map([], tab)?.collect::<Result<Vec<_>>>()?;
        for (pos, t) in closed.iter_mut().enumerate() {
            t.group = place(&gone, pos, &t.url).0;
        }
        let mut q = self.db.prepare("SELECT id, name FROM tab_groups ORDER BY pos")?;
        let groups = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<_>>>()?;
        let current = self.setting("group_current")?.and_then(|v| v.parse().ok()).unwrap_or(0);
        let mut tabs = Tabs::restore(list, active, closed, groups, current);
        for index in last {
            tabs.remember(index);
        }
        let mut q = self.db.prepare("SELECT split, pos, url, stacked, cuts FROM tab_split ORDER BY split, slot")?;
        let parts = q
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? as usize, r.get::<_, String>(2)?, r.get::<_, bool>(3)?, r.get::<_, String>(4)?)))?
            .collect::<Result<Vec<_>>>()?;
        for split in parts.chunk_by(|a, b| a.0 == b.0) {
            if split.iter().all(|p| tabs.list().get(p.1).is_some_and(|t| t.url == p.2)) {
                let places: Vec<usize> = split.iter().map(|p| p.1).collect();
                tabs.restore_split(&places, split[0].3, split[0].4.split(',').filter_map(|c| c.parse().ok()).collect());
            }
        }
        Ok(tabs)
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        self.db.query_row("SELECT value FROM browser_settings WHERE key = ?1", [key], |r| r.get(0)).optional()
    }

    pub fn all_settings(&self) -> Result<Vec<(String, String)>> {
        let mut q = self.db.prepare("SELECT key, value FROM browser_settings")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO browser_settings VALUES (?1, ?2)", [key, value])?;
        Ok(())
    }

    pub fn logins(&self) -> Result<Vec<Login>> {
        let mut q = self.db.prepare("SELECT id, origin, username, locked FROM passwords ORDER BY origin, username")?;
        let rows = q.query_map([], |r| Ok(Login { id: r.get(0)?, origin: r.get(1)?, username: r.get(2)?, locked: r.get(3)? }))?;
        rows.collect()
    }

    /// Несколько изменений разом: либо все на диске, либо никаких.
    pub fn begin(&self) -> Result<()> {
        self.db.execute_batch("BEGIN IMMEDIATE")
    }

    /// При неудаче всё начатое отменяется.
    pub fn commit(&self) -> Result<()> {
        self.db.execute_batch("COMMIT").inspect_err(|_| {
            let _ = self.db.execute_batch("ROLLBACK");
        })
    }

    /// Пишет записи разом; та же пара «сайт, имя» получает новый пароль. Пароли уже зашифрованы.
    pub fn save_logins(&mut self, list: &[(String, String, Vec<u8>)], locked: bool) -> Result<()> {
        // Точка сохранения, а не транзакция: бывает внутри `begin`.
        let tx = self.db.savepoint()?;
        for (origin, username, secret) in list {
            tx.execute(
                "INSERT INTO passwords (origin, username, secret, locked) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (origin, username) DO UPDATE SET secret = ?3, locked = ?4",
                params![origin, username, secret, locked],
            )?;
        }
        tx.commit()
    }

    pub fn secret(&self, id: i64) -> Result<Option<Vec<u8>>> {
        self.db.query_row("SELECT secret FROM passwords WHERE id = ?1", [id], |r| r.get(0)).optional()
    }

    pub fn delete_login(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM passwords WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Убирает прежние версии записей из журнала базы: после смены защиты старый шифр не должен лежать рядом.
    pub fn scrub(&self) -> Result<()> {
        self.db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
    }

    pub fn site_levels(&self) -> Result<HashMap<String, Level>> {
        let mut q = self.db.prepare("SELECT host, level FROM site_settings")?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let all = rows.collect::<Result<Vec<_>>>()?;
        Ok(all.into_iter().filter_map(|(h, l)| Some((h, Level::parse(&l)?))).collect())
    }

    pub fn set_site_level(&self, host: &str, level: Option<Level>) -> Result<()> {
        match level {
            Some(l) => self.db.execute("INSERT OR REPLACE INTO site_settings VALUES (?1, ?2)", [host, l.name()])?,
            None => self.db.execute("DELETE FROM site_settings WHERE host = ?1", [host])?,
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logins_are_updated_not_duplicated() {
        let mut s = Storage::in_memory().unwrap();
        let row = |user: &str, secret: u8| ("https://a.test".to_string(), user.to_string(), vec![secret]);
        s.save_logins(&[row("me", 1), row("you", 2)], false).unwrap();
        s.save_logins(&[row("me", 3)], true).unwrap();
        assert_eq!(s.logins().unwrap().iter().map(|l| l.locked).collect::<Vec<_>>(), [true, false]);
        s.scrub().unwrap();
        let all = s.logins().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(s.secret(all[0].id).unwrap(), Some(vec![3]));
        s.delete_login(all[0].id).unwrap();
        assert_eq!((s.logins().unwrap().len(), s.secret(all[0].id).unwrap()), (1, None));
        s.begin().unwrap();
        s.save_logins(&[row("in", 4)], false).unwrap();
        s.commit().unwrap();
        assert_eq!(s.logins().unwrap().len(), 2);
    }

    #[test]
    fn split_view_is_saved() {
        let mut s = Storage::in_memory().unwrap();
        let tab = |u: &str| Tab { url: u.into(), ..Tab::default() };
        let mut tabs = Tabs::new(vec![tab("a"), tab("b"), tab("c")], 0, vec![]);
        let [a, _, c] = [0, 1, 2].map(|i| tabs.list()[i].id);
        let secret = tabs.open_private("secret", None, false);
        assert!(tabs.join(a, secret) && tabs.join(a, c) && tabs.stack(true) && tabs.cut(0, 300));
        s.save_session(&tabs).unwrap();
        let back = s.load_session().unwrap();
        let split = &back.splits()[0];
        assert_eq!(split.tabs.iter().map(|&id| back.get(id).unwrap().url.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        assert!(split.stacked);
    }

    #[test]
    fn session_survives_reopening_the_file() {
        let path = std::env::temp_dir().join(format!("miniweb-test-{}.db", std::process::id()));
        {
            let mut s = Storage::open(&path).unwrap();
            let mut tabs = s.load_session().unwrap();
            tabs.get_mut(tabs.active()).unwrap().url = "https://a.test".into();
            let b = tabs.open("https://b.test", None, true);
            tabs.open("https://c.test", None, false);
            tabs.close(tabs.list()[2].id);
            tabs.activate(b);
            s.save_session(&tabs).unwrap();
            s.set_site_level("a.test", Some(Level::Off)).unwrap();
        }
        let s = Storage::open(&path).unwrap();
        let mut tabs = s.load_session().unwrap();
        assert_eq!(tabs.list().len(), 2);
        assert_eq!(tabs.get(tabs.active()).unwrap().url, "https://b.test");
        tabs.reopen().unwrap();
        assert_eq!(tabs.get(tabs.active()).unwrap().url, "https://c.test");
        assert_eq!(s.site_levels().unwrap().get("a.test"), Some(&Level::Off));
        drop(s);
        for ext in ["db", "db-wal", "db-shm"] {
            let _ = std::fs::remove_file(path.with_extension(ext));
        }
    }

    #[test]
    fn pinned_tabs_survive_a_restart() {
        let mut s = Storage::in_memory().unwrap();
        let mut tabs = s.load_session().unwrap();
        let first = tabs.active();
        tabs.get_mut(first).unwrap().url = "a".into();
        let b = tabs.open("b", None, true);
        assert!(tabs.set_pinned(b, true));
        s.save_session(&tabs).unwrap();
        let back = s.load_session().unwrap();
        let got: Vec<(&str, bool)> = back.list().iter().map(|t| (t.url.as_str(), t.pinned)).collect();
        assert_eq!(got, [("b", true), ("a", false)]);
    }

    #[test]
    fn private_tabs_are_not_saved() {
        let mut s = Storage::in_memory().unwrap();
        let mut tabs = s.load_session().unwrap();
        tabs.get_mut(tabs.active()).unwrap().url = "https://a.test".into();
        tabs.open("https://b.test", None, false);
        tabs.open_private("https://secret.test", Some(tabs.list()[0].id), true);
        s.save_session(&tabs).unwrap();
        let back = s.load_session().unwrap();
        assert_eq!(back.list().iter().map(|t| t.url.as_str()).collect::<Vec<_>>(), ["https://a.test", "https://b.test"]);
        assert_eq!(back.get(back.active()).unwrap().url, "https://a.test");
    }

    #[test]
    fn groups_survive_a_restart() {
        let mut s = Storage::in_memory().unwrap();
        let mut tabs = s.load_session().unwrap();
        tabs.get_mut(tabs.active()).unwrap().url = "https://work.test".into();
        tabs.open("https://work2.test", None, false);
        let other = tabs.add_group().unwrap();
        tabs.rename_group(other, "Кино");
        tabs.switch_group(other);
        tabs.get_mut(tabs.active()).unwrap().url = "https://film.test".into();
        tabs.open("https://gone.test", None, true);
        tabs.close(tabs.active());
        tabs.switch_group(1);
        tabs.activate(tabs.neighbour(1));
        tabs.open_private("https://secret.test", None, true);
        s.save_session(&tabs).unwrap();
        let mut back = s.load_session().unwrap();
        assert_eq!(back.groups().iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Группа 1", "Кино"]);
        assert_eq!(back.visible().map(|t| t.url.as_str()).collect::<Vec<_>>(), ["https://work.test", "https://work2.test"]);
        assert_eq!(back.get(back.active()).unwrap().url, "https://work2.test");
        assert!(!back.can_reopen());
        back.switch_group(other);
        assert_eq!(back.get(back.active()).unwrap().url, "https://film.test");
        back.reopen().unwrap();
        assert_eq!(back.get(back.active()).unwrap().url, "https://gone.test");
        // Группа, где были только приватные, после запуска получает пустую вкладку.
        let third = back.add_group().unwrap();
        back.switch_group(third);
        back.get_mut(back.active()).unwrap().private = true;
        s.save_session(&back).unwrap();
        let again = s.load_session().unwrap();
        assert_eq!((again.current(), again.visible().map(|t| t.url.as_str()).collect::<Vec<_>>()), (third, vec![""]));
    }

    #[test]
    fn old_exceptions_become_site_levels() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(MIGRATIONS[0]).unwrap();
        db.execute_batch("INSERT INTO domain_exceptions VALUES ('www.old.test'); PRAGMA user_version = 1;").unwrap();
        let s = Storage::init(db).unwrap();
        assert_eq!(s.site_levels().unwrap().get("old.test"), Some(&Level::Off));
    }

    #[test]
    fn migrations_run_once() {
        let s = Storage::in_memory().unwrap();
        s.set_setting("k", "v").unwrap();
        let s = Storage::init(s.db).unwrap();
        assert_eq!(s.setting("k").unwrap().as_deref(), Some("v"));
    }
}
