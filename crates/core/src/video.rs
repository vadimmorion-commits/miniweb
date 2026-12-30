//! «Запоминать место в видео»: где остановились, чтобы вернуться туда после выгрузки вкладки или
//! перезапуска. Хранится мало, только на этом компьютере: в синхронизацию и копию не входит.
use crate::storage::{Result, Storage};
use rusqlite::{params, OptionalExtension};

/// Короче не запоминаем: ролик проще пересмотреть.
pub const MIN_LENGTH: f64 = 60.0;
/// Ближе к началу и к концу место не нужно.
pub const HEAD: f64 = 10.0;
pub const TAIL: f64 = 15.0;
/// Возвращаемся чуть раньше: страница сообщает место раз в несколько секунд.
const BACK: u32 = 3;
pub const LIMIT: i64 = 200;
pub const DAYS: i64 = 30;

/// Одно видео — один ключ. У YouTube это номер ролика: прочее в адресе (список, время) меняется.
pub fn key(url: &str) -> Option<String> {
    let url = url.split('#').next()?;
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if matches!(host, "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com") {
        let query = path.strip_prefix("watch?")?;
        let id = query.split('&').find_map(|p| p.strip_prefix("v="))?;
        return (!id.is_empty() && id.len() <= 20).then(|| format!("yt:{id}"));
    }
    (url.len() <= 2000).then(|| url.to_string())
}

impl Storage {
    /// Страница сообщила место. У самого начала и конца запись убирается.
    pub fn video_at(&self, url: &str, time: f64, length: f64, now: i64) -> Result<()> {
        let Some(key) = key(url) else { return Ok(()) };
        if !length.is_finite() || length < MIN_LENGTH || !time.is_finite() {
            return Ok(());
        }
        if time < HEAD || time > length - TAIL {
            self.db.execute("DELETE FROM video WHERE url = ?1", [key])?;
            return Ok(());
        }
        self.db.execute("INSERT OR REPLACE INTO video VALUES (?1, ?2, ?3)", params![key, time as u32, now])?;
        self.db.execute("DELETE FROM video WHERE at < ?1 OR url NOT IN (SELECT url FROM video ORDER BY at DESC LIMIT ?2)", params![now - DAYS * 24 * 3600, LIMIT])?;
        Ok(())
    }

    /// Куда вернуться на этой странице, секунды.
    pub fn video_resume(&self, url: &str, now: i64) -> Result<Option<u32>> {
        let Some(key) = key(url) else { return Ok(None) };
        let found = self.db.query_row("SELECT pos FROM video WHERE url = ?1 AND at >= ?2", params![key, now - DAYS * 24 * 3600], |r| r.get::<_, u32>(0));
        Ok(found.optional()?.map(|pos| pos.saturating_sub(BACK)))
    }

    pub(crate) fn forget_video(&self, url: &str) -> Result<()> {
        if let Some(key) = key(url) {
            self.db.execute("DELETE FROM video WHERE url = ?1", [key])?;
        }
        Ok(())
    }

    pub fn clear_videos(&self) -> Result<()> {
        self.db.execute("DELETE FROM video", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(key("https://www.youtube.com/watch?v=abc&t=10s&list=x#y").as_deref(), Some("yt:abc"));
        assert_eq!(key("https://m.youtube.com/watch?list=x&v=abc").as_deref(), Some("yt:abc"));
        assert_eq!(key("https://www.youtube.com/"), None);
        assert_eq!(key("https://www.youtube.com/shorts/abc"), None);
        assert_eq!(key("https://a.test/film?n=1#t").as_deref(), Some("https://a.test/film?n=1"));
        assert_eq!(key("file:///c:/a.mp4"), None);
    }

    #[test]
    fn places_are_kept_bounded_and_forgotten() {
        let s = Storage::in_memory().unwrap();
        let at = |url: &str, t: f64, d: f64, now| s.video_at(url, t, d, now).unwrap();
        let back = |url: &str, now| s.video_resume(url, now).unwrap();
        at("https://a.test/v", 100.0, 600.0, 1000);
        assert_eq!(back("https://a.test/v", 1000), Some(97));
        assert_eq!(back("https://a.test/other", 1000), None);
        // Короткий ролик и прямой эфир не трогают запись.
        at("https://a.test/v", 30.0, 45.0, 1000);
        at("https://a.test/v", 30.0, f64::INFINITY, 1000);
        assert_eq!(back("https://a.test/v", 1000), Some(97));
        at("https://a.test/v", 590.0, 600.0, 1000);
        assert_eq!(back("https://a.test/v", 1000), None);
        for i in 0..LIMIT + 5 {
            at(&format!("https://a.test/{i}"), 100.0, 600.0, 2000 + i);
        }
        assert_eq!((back("https://a.test/0", 3000), back("https://a.test/204", 3000)), (None, Some(97)));
        assert_eq!(back("https://a.test/204", 3000 + DAYS * 24 * 3600), None);
        // Очистка истории убирает и места.
        s.forget("https://a.test/204", 3000).unwrap();
        assert_eq!(back("https://a.test/204", 3000), None);
        s.forget_since(0, 3000).unwrap();
        assert_eq!(back("https://a.test/100", 3000), None);
    }
}
