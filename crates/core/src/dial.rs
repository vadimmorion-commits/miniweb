//! Быстрый доступ: плитки сайтов на пустой вкладке. Порядок — поле `pos`; значок только здешний,
//! между компьютерами не переносится: берётся заново при заходе на сайт.
use crate::storage::{Result, Storage};
use rusqlite::{params, OptionalExtension};

/// Больше плиток не берём: это быстрый доступ, а не второе избранное.
pub const LIMIT: usize = 60;
const TITLE_LIMIT: usize = 80;

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub url: String,
    pub title: String,
    pub icon: String,
}

/// Название в одну строку и не длиннее предела.
pub fn tidy_title(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(TITLE_LIMIT).collect()
}

impl Storage {
    pub fn tiles(&self) -> Result<Vec<Tile>> {
        let mut q = self.db.prepare("SELECT url, title, icon FROM dial ORDER BY pos, url")?;
        let rows = q.query_map([], |r| Ok(Tile { url: r.get(0)?, title: r.get(1)?, icon: r.get(2)? }))?;
        rows.collect()
    }

    pub fn has_tile(&self, url: &str) -> Result<bool> {
        Ok(self.db.query_row("SELECT 1 FROM dial WHERE url = ?1", [url], |_| Ok(())).optional()?.is_some())
    }

    /// В конец. `false`: уже есть или мест нет.
    pub fn add_tile(&self, url: &str, title: &str, icon: &str) -> Result<bool> {
        let added = self.db.execute(
            "INSERT OR IGNORE INTO dial (url, title, icon, pos) SELECT ?1, ?2, ?3, coalesce(max(pos), -1) + 1 FROM dial HAVING count(*) < ?4",
            params![url, tidy_title(title), icon, LIMIT as i64],
        )?;
        Ok(added > 0)
    }

    pub fn remove_tile(&self, url: &str) -> Result<()> {
        self.db.execute("DELETE FROM dial WHERE url = ?1", [url])?;
        Ok(())
    }

    pub fn rename_tile(&self, url: &str, title: &str) -> Result<()> {
        self.db.execute("UPDATE dial SET title = ?2 WHERE url = ?1", [url, &tidy_title(title)])?;
        Ok(())
    }

    /// Переставляет плитку на место `to`; остальные сдвигаются.
    pub fn move_tile(&mut self, url: &str, to: usize) -> Result<()> {
        let mut list: Vec<String> = self.tiles()?.into_iter().map(|t| t.url).collect();
        let Some(from) = list.iter().position(|u| u == url) else { return Ok(()) };
        let url = list.remove(from);
        list.insert(to.min(list.len()), url);
        let tx = self.db.savepoint()?;
        for (pos, url) in list.iter().enumerate() {
            tx.execute("UPDATE dial SET pos = ?2 WHERE url = ?1", params![url, pos as i64])?;
        }
        tx.commit()
    }

    /// Плитка с другого компьютера или из копии: значок здешний остаётся.
    pub fn put_tile(&self, url: &str, title: &str, pos: i64) -> Result<()> {
        self.db.execute(
            "INSERT INTO dial (url, title, pos) VALUES (?1, ?2, ?3) ON CONFLICT (url) DO UPDATE SET title = ?2, pos = ?3",
            params![url, tidy_title(title), pos],
        )?;
        Ok(())
    }

    /// Название и место каждой плитки, для синхронизации.
    pub(crate) fn tile_places(&self) -> Result<Vec<(String, String, i64)>> {
        let mut q = self.db.prepare("SELECT url, title, pos FROM dial")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect()
    }

    /// Страницу открыли: значок достаётся её плитке и тем плиткам сайта, у которых своего ещё нет.
    /// `true`: что-то изменилось.
    pub fn set_tile_icon(&self, page: &str, icon: &str) -> Result<bool> {
        let mut changed = false;
        let host = crate::address::host_of(page);
        let fits = |t: &Tile| t.url == page || t.icon.is_empty() && crate::address::host_of(&t.url) == host;
        for tile in self.tiles()?.into_iter().filter(|t| host.is_some() && t.icon != icon && fits(t)) {
            self.db.execute("UPDATE dial SET icon = ?2 WHERE url = ?1", [&tile.url, icon])?;
            changed = true;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(s: &Storage) -> Vec<String> {
        s.tiles().unwrap().into_iter().map(|t| t.url).collect()
    }

    #[test]
    fn add_move_rename_remove() {
        let mut s = Storage::in_memory().unwrap();
        for u in ["https://a.test/", "https://b.test/", "https://c.test/"] {
            assert!(s.add_tile(u, "  имя \n сайта ", "").unwrap());
        }
        assert!(!s.add_tile("https://a.test/", "другое", "").unwrap());
        assert_eq!(s.tiles().unwrap()[0].title, "имя сайта");
        s.move_tile("https://c.test/", 0).unwrap();
        assert_eq!(urls(&s), ["https://c.test/", "https://a.test/", "https://b.test/"]);
        s.move_tile("https://c.test/", 99).unwrap();
        s.remove_tile("https://a.test/").unwrap();
        s.rename_tile("https://b.test/", "Б").unwrap();
        assert_eq!(urls(&s), ["https://b.test/", "https://c.test/"]);
        assert!(s.set_tile_icon("https://b.test/page", "data:x").unwrap());
        assert!(!s.set_tile_icon("https://b.test/page", "data:x").unwrap());
        // Значок другой страницы того же сайта свой значок плитки не затирает, а страницы самой плитки — меняет.
        assert!(!s.set_tile_icon("https://b.test/maps", "data:y").unwrap());
        assert!(s.set_tile_icon("https://b.test/", "data:z").unwrap());
        s.set_tile_icon("https://b.test/", "data:x").unwrap();
        assert_eq!((s.tiles().unwrap()[0].title.as_str(), s.tiles().unwrap()[0].icon.as_str()), ("Б", "data:x"));
    }

    #[test]
    fn there_is_a_limit() {
        let s = Storage::in_memory().unwrap();
        let added = (0..LIMIT + 5).filter(|i| s.add_tile(&format!("https://{i}.test/"), "", "").unwrap()).count();
        assert_eq!(added, LIMIT);
    }
}
