//! SQLite: сессия, настройки, исключения блокировщика. Схема меняется миграциями.
use crate::tabs::{Tab, Tabs};
use rusqlite::{params, Connection, OptionalExtension, Result};
use std::collections::HashSet;
use std::path::Path;

/// Номер миграции = её место в списке. Старые не менять, только добавлять.
const MIGRATIONS: &[&str] = &["
    CREATE TABLE tabs (pos INTEGER PRIMARY KEY, url TEXT NOT NULL, title TEXT NOT NULL, icon TEXT NOT NULL, active INTEGER NOT NULL);
    CREATE TABLE closed_tabs (pos INTEGER PRIMARY KEY, url TEXT NOT NULL, title TEXT NOT NULL, icon TEXT NOT NULL);
    CREATE TABLE browser_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE domain_exceptions (host TEXT PRIMARY KEY);
"];

pub struct Storage {
    db: Connection,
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
        tx.execute_batch("DELETE FROM tabs; DELETE FROM closed_tabs;")?;
        for (pos, t) in tabs.list().iter().enumerate() {
            tx.execute(
                "INSERT INTO tabs VALUES (?1, ?2, ?3, ?4, ?5)",
                params![pos, t.url, t.title, t.icon, t.id == tabs.active()],
            )?;
        }
        for (pos, t) in tabs.closed().enumerate() {
            tx.execute("INSERT INTO closed_tabs VALUES (?1, ?2, ?3, ?4)", params![pos, t.url, t.title, t.icon])?;
        }
        tx.commit()
    }

    pub fn load_session(&self) -> Result<Tabs> {
        let tab = |r: &rusqlite::Row| Ok(Tab { id: 0, url: r.get(0)?, title: r.get(1)?, icon: r.get(2)? });
        let mut active = 0;
        let mut list = Vec::new();
        let mut q = self.db.prepare("SELECT url, title, icon, active FROM tabs ORDER BY pos")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            if r.get(3)? {
                active = list.len();
            }
            list.push(tab(r)?);
        }
        let mut q = self.db.prepare("SELECT url, title, icon FROM closed_tabs ORDER BY pos")?;
        let closed = q.query_map([], tab)?.collect::<Result<Vec<_>>>()?;
        Ok(Tabs::new(list, active, closed))
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        self.db.query_row("SELECT value FROM browser_settings WHERE key = ?1", [key], |r| r.get(0)).optional()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO browser_settings VALUES (?1, ?2)", [key, value])?;
        Ok(())
    }

    pub fn exceptions(&self) -> Result<HashSet<String>> {
        let mut q = self.db.prepare("SELECT host FROM domain_exceptions")?;
        let rows = q.query_map([], |r| r.get(0))?;
        rows.collect()
    }

    pub fn set_exception(&self, host: &str, on: bool) -> Result<()> {
        let sql = if on {
            "INSERT OR IGNORE INTO domain_exceptions VALUES (?1)"
        } else {
            "DELETE FROM domain_exceptions WHERE host = ?1"
        };
        self.db.execute(sql, [host])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            s.set_exception("a.test", true).unwrap();
        }
        let s = Storage::open(&path).unwrap();
        let mut tabs = s.load_session().unwrap();
        assert_eq!(tabs.list().len(), 2);
        assert_eq!(tabs.get(tabs.active()).unwrap().url, "https://b.test");
        tabs.reopen().unwrap();
        assert_eq!(tabs.get(tabs.active()).unwrap().url, "https://c.test");
        assert!(s.exceptions().unwrap().contains("a.test"));
        drop(s);
        for ext in ["db", "db-wal", "db-shm"] {
            let _ = std::fs::remove_file(path.with_extension(ext));
        }
    }

    #[test]
    fn migrations_run_once() {
        let s = Storage::in_memory().unwrap();
        s.set_setting("k", "v").unwrap();
        let s = Storage::init(s.db).unwrap();
        assert_eq!(s.setting("k").unwrap().as_deref(), Some("v"));
    }
}
