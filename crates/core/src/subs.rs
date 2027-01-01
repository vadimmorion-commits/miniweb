//! Подписки на каналы YouTube: разбор открытой ленты канала (ключи и API не нужны), хранение и правило
//! детского режима — что в нём разрешено открыть.
use crate::storage::{Result, Storage};
use rusqlite::{params, OptionalExtension};

#[derive(Clone, Debug, PartialEq)]
pub struct Video {
    pub id: String,
    pub title: String,
    /// Дата из ленты, ISO 8601: по алфавиту она же и по времени.
    pub published: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub id: String,
    pub title: String,
    pub kids: bool,
    /// Ролики, новые сначала, и отметка «ещё не смотрели».
    pub videos: Vec<(Video, bool)>,
}

/// Сколько роликов канала держим: лента отдаёт пятнадцать.
const KEPT: i64 = 30;

fn id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn channel_ok(id: &str) -> bool {
    id.len() == 24 && id.starts_with("UC") && id.chars().all(id_char)
}

pub fn video_ok(id: &str) -> bool {
    id.len() == 11 && id.chars().all(id_char)
}

/// Лента без шортов: у YouTube это список «UULF» того же канала.
pub fn feed_url(channel: &str) -> String {
    format!("https://www.youtube.com/feeds/videos.xml?playlist_id=UULF{}", channel.get(2..).unwrap_or(""))
}

/// Адрес канала или ролика на YouTube — только с такого и подписываются.
pub fn from_youtube(url: &str) -> bool {
    crate::address::host_of(url).is_some_and(|h| h == "youtube.com" || h.ends_with(".youtube.com") || h == "youtu.be")
}

/// Чей это канал — по странице канала или ролика.
pub fn channel_of(url: &str, html: &str) -> Option<String> {
    let after = |mark: &str| {
        html.match_indices(mark).find_map(|(at, _)| {
            let id: String = html[at + mark.len()..].chars().take_while(|c| id_char(*c)).collect();
            channel_ok(&id).then_some(id)
        })
    };
    if let Some(id) = url.split("/channel/").nth(1).map(|rest| rest.chars().take_while(|c| id_char(*c)).collect::<String>()).filter(|id| channel_ok(id)) {
        return Some(id);
    }
    // На странице ролика первым идёт тот, кто его выложил; на странице канала — ссылка на его ленту.
    let video = url.contains("/watch") || url.contains("youtu.be/");
    let own = after("feeds/videos.xml?channel_id=").or_else(|| after("\"externalId\":\""));
    if video {
        after("\"channelId\":\"").or(own)
    } else {
        own.or_else(|| after("\"channelId\":\""))
    }
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&amp;", "&")
}

fn tag<'a>(from: &'a str, name: &str) -> Option<&'a str> {
    let start = from.find(&format!("<{name}>"))? + name.len() + 2;
    let len = from[start..].find(&format!("</{name}>"))?;
    Some(&from[start..start + len])
}

/// Имя канала и ролики из ленты. `None` — это не лента.
pub fn parse_feed(xml: &str) -> Option<(String, Vec<Video>)> {
    if !xml.contains("<feed") {
        return None;
    }
    let mut parts = xml.split("<entry>");
    let head = parts.next()?;
    // У ленты списка название — «Videos», имя канала стоит в авторе.
    let title = unescape(tag(head, "name")?.trim());
    let videos = parts
        .filter_map(|e| {
            let id = tag(e, "yt:videoId")?.trim().to_string();
            video_ok(&id).then(|| Video { title: unescape(tag(e, "title").unwrap_or("").trim()), published: tag(e, "published").unwrap_or("").trim().to_string(), id })
        })
        .collect();
    Some((title, videos))
}

/// Номер ролика из адреса просмотра.
pub fn watched(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://www.youtube.com/watch?")?;
    rest.split(['&', '#']).find_map(|p| p.strip_prefix("v=")).filter(|id| video_ok(id))
}

impl Storage {
    /// Новый канал или свежее имя старого. Только что добавленное не считается новым.
    pub fn save_feed(&self, channel: &str, title: &str, videos: &[Video]) -> Result<usize> {
        if !channel_ok(channel) {
            return Ok(0);
        }
        let known: Option<String> = self.db.query_row("SELECT id FROM channels WHERE id = ?1", [channel], |r| r.get(0)).optional()?;
        if known.is_none() {
            self.db.execute("INSERT INTO channels VALUES (?1, ?2, 0)", params![channel, title])?;
        } else {
            self.db.execute("UPDATE channels SET title = ?2 WHERE id = ?1", params![channel, title])?;
        }
        // Новым считается только то, что вышло после уже виденных роликов этого канала.
        let seen_before: bool = self.db.query_row("SELECT EXISTS (SELECT 1 FROM videos WHERE channel = ?1)", [channel], |r| r.get(0))?;
        let mut fresh = 0;
        for v in videos {
            let added = self.db.execute("INSERT OR IGNORE INTO videos VALUES (?1, ?2, ?3, ?4, ?5)", params![v.id, channel, v.title, v.published, seen_before])?;
            fresh += added * usize::from(seen_before);
        }
        self.db.execute("DELETE FROM videos WHERE channel = ?1 AND id NOT IN (SELECT id FROM videos WHERE channel = ?1 ORDER BY published DESC LIMIT ?2)", params![channel, KEPT])?;
        Ok(fresh)
    }

    pub fn channels(&self) -> Result<Vec<Channel>> {
        let mut q = self.db.prepare("SELECT id, title, kids FROM channels ORDER BY title")?;
        let mut list = q.query_map([], |r| Ok(Channel { id: r.get(0)?, title: r.get(1)?, kids: r.get(2)?, videos: Vec::new() }))?.collect::<Result<Vec<_>>>()?;
        let mut q = self.db.prepare("SELECT id, title, published, fresh FROM videos WHERE channel = ?1 ORDER BY published DESC")?;
        for c in &mut list {
            c.videos = q.query_map([&c.id], |r| Ok((Video { id: r.get(0)?, title: r.get(1)?, published: r.get(2)? }, r.get(3)?)))?.collect::<Result<_>>()?;
        }
        Ok(list)
    }

    pub fn fresh_videos(&self) -> Result<usize> {
        self.db.query_row("SELECT count(*) FROM videos WHERE fresh", [], |r| r.get::<_, i64>(0)).map(|n| n as usize)
    }

    pub fn set_kids_channel(&self, channel: &str, kids: bool) -> Result<()> {
        self.db.execute("UPDATE channels SET kids = ?2 WHERE id = ?1", params![channel, kids]).map(drop)
    }

    pub fn remove_channel(&self, channel: &str) -> Result<()> {
        self.db.execute("DELETE FROM videos WHERE channel = ?1", [channel])?;
        self.db.execute("DELETE FROM channels WHERE id = ?1", [channel]).map(drop)
    }

    /// Ролик посмотрели; без номера — «всё просмотрено».
    pub fn seen(&self, video: Option<&str>) -> Result<()> {
        self.db.execute("UPDATE videos SET fresh = 0 WHERE ?1 IS NULL OR id = ?1", [video]).map(drop)
    }

    /// Можно ли открыть этот ролик в детском режиме: он с канала, отмеченного для детей.
    pub fn for_kids(&self, video: &str) -> bool {
        self.db.query_row("SELECT 1 FROM videos JOIN channels ON channels.id = videos.channel WHERE videos.id = ?1 AND channels.kids", [video], |_| Ok(())).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "UC0123456789abcdefghijkl";
    const FEED: &str = "<?xml version=\"1.0\"?><feed><title>Videos</title><author><name>Мульты &amp; Ко</name></author>\
        <entry><yt:videoId>aaaaaaaaaaa</yt:videoId><title>Первый &lt;3</title><published>2026-01-01T10:00:00+00:00</published></entry>\
        <entry><yt:videoId>bad id</yt:videoId><title>x</title></entry></feed>";

    #[test]
    fn feed_is_read_and_remembered() {
        let (title, videos) = parse_feed(FEED).unwrap();
        assert_eq!((title.as_str(), videos.len(), videos[0].title.as_str()), ("Мульты & Ко", 1, "Первый <3"));
        assert!(parse_feed("<html>").is_none());
        let db = Storage::in_memory().unwrap();
        assert_eq!(db.save_feed(ID, &title, &videos).unwrap(), 0, "только что добавленное не новое");
        let later = Video { id: "bbbbbbbbbbb".into(), title: "Второй".into(), published: "2026-02-01".into() };
        assert_eq!(db.save_feed(ID, &title, &[later, videos[0].clone()]).unwrap(), 1);
        assert_eq!(db.fresh_videos().unwrap(), 1);
        let list = db.channels().unwrap();
        assert_eq!(list[0].videos[0].0.id, "bbbbbbbbbbb");
        db.seen(Some("bbbbbbbbbbb")).unwrap();
        assert_eq!(db.fresh_videos().unwrap(), 0);
        assert!(!db.for_kids("aaaaaaaaaaa"));
        db.set_kids_channel(ID, true).unwrap();
        assert!(db.for_kids("aaaaaaaaaaa") && !db.for_kids("zzzzzzzzzzz"));
        db.remove_channel(ID).unwrap();
        assert!(db.channels().unwrap().is_empty() && !db.for_kids("aaaaaaaaaaa"));
    }

    #[test]
    fn channel_is_found_on_the_page() {
        let other = "UCzzzzzzzzzzzzzzzzzzzzzz";
        let page = format!("\"channelId\":\"{other}\" <link href=\"https://www.youtube.com/feeds/videos.xml?channel_id={ID}\">");
        assert_eq!(channel_of("https://www.youtube.com/@name", &page).as_deref(), Some(ID));
        assert_eq!(channel_of("https://www.youtube.com/watch?v=aaaaaaaaaaa", &page).as_deref(), Some(other));
        assert_eq!(channel_of(&format!("https://www.youtube.com/channel/{ID}/videos"), "").as_deref(), Some(ID));
        assert_eq!(channel_of("https://www.youtube.com/", "ничего"), None);
        assert!(feed_url(ID).ends_with("playlist_id=UULF0123456789abcdefghijkl"));
    }

    #[test]
    fn only_watch_pages_are_videos() {
        assert_eq!(watched("https://www.youtube.com/watch?v=aaaaaaaaaaa&t=5"), Some("aaaaaaaaaaa"));
        for url in ["https://www.youtube.com/", "https://www.youtube.com/shorts/aaaaaaaaaaa", "https://evil.test/watch?v=aaaaaaaaaaa", "https://www.youtube.com/watch?list=x"] {
            assert_eq!(watched(url), None, "{url}");
        }
    }
}
