//! Подписки на каналы: проверка лент в отдельном потоке (не чаще раза в сутки сама, по кнопке — всегда).
use crate::app::App;
use miniweb_core::subs::{self, Video};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

/// Что принёс поток: по каждому каналу имя и ролики, либо ничего.
pub type Found = Vec<(String, Option<(String, Vec<Video>)>)>;

const FEED_LIMIT: usize = 2 * 1024 * 1024;
/// Страницы канала и ролика у YouTube тяжёлые.
const PAGE_LIMIT: usize = 8 * 1024 * 1024;
const DAY: u64 = 24 * 60 * 60;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn text(url: &str, limit: usize) -> Option<String> {
    match crate::update::get(url, limit) {
        Some((200, body)) => Some(String::from_utf8_lossy(&body).into_owned()),
        _ => None,
    }
}

fn feed(channel: &str) -> Option<(String, Vec<Video>)> {
    subs::parse_feed(&text(&subs::feed_url(channel), FEED_LIMIT)?)
}

impl App {
    /// Раз в сутки при запуске. Без подписок в сеть не ходим.
    pub(crate) fn subs_daily(&mut self) {
        let last: u64 = self.storage.setting("subs_checked").ok().flatten().and_then(|v| v.parse().ok()).unwrap_or(0);
        if now().saturating_sub(last) >= DAY {
            self.subs_check();
        }
    }

    pub(crate) fn subs_check(&mut self) {
        let channels: Vec<String> = self.storage.channels().unwrap_or_default().into_iter().map(|c| c.id).collect();
        if self.subs_work.is_some() || channels.is_empty() {
            return;
        }
        self.subs_status = "Проверяю новые ролики…".into();
        self.ui_changed = true;
        self.subs_work = Some(std::thread::spawn(move || channels.into_iter().map(|id| {
            let found = feed(&id);
            (id, found)
        }).collect()));
    }

    /// Следить за автором открытой страницы.
    pub(crate) fn subs_follow(&mut self) {
        let url = self.tabs.get(self.tabs.active()).map_or(String::new(), |t| t.url.clone());
        if self.subs_work.is_some() {
            return self.flash("Подождите: идёт проверка каналов");
        }
        if !subs::from_youtube(&url) {
            return self.flash("Откройте канал или ролик на YouTube");
        }
        self.subs_status = "Ищу канал…".into();
        self.ui_changed = true;
        self.subs_work = Some(std::thread::spawn(move || {
            let channel = subs::channel_of(&url, &text(&url, PAGE_LIMIT).unwrap_or_default());
            let found = channel.as_deref().and_then(feed);
            vec![(channel.unwrap_or_default(), found)]
        }));
    }

    pub(crate) fn subs_finish(&mut self) {
        if !self.subs_work.as_ref().is_some_and(|t| t.is_finished()) {
            return;
        }
        let Some(Ok(found)) = self.subs_work.take().map(|t| t.join()) else { return };
        let (mut fresh, mut failed) = (0, 0);
        for (id, channel) in &found {
            match channel {
                Some((title, videos)) => fresh += self.storage.save_feed(id, title, videos).unwrap_or(0),
                None => failed += 1,
            }
        }
        self.subs_status = match (failed, fresh) {
            (0, 0) => String::new(),
            (0, n) => format!("Новых роликов: {n}"),
            _ if failed == found.len() => "Не получилось: нет связи или это не канал".into(),
            (n, _) => format!("Не ответили каналы: {n}"),
        };
        if failed < found.len() {
            let _ = self.storage.set_setting("subs_checked", &now().to_string());
        }
        self.ui_changed = true;
    }

    /// Команды панели «Подписки».
    pub(crate) fn subs_command(&mut self, cmd: &str, v: &Value) {
        let id = v["id"].as_str().unwrap_or("");
        let done = match cmd {
            "subsFollow" => return self.subs_follow(),
            "subsCheck" => return self.subs_check(),
            "subsRemove" => self.storage.remove_channel(id),
            "subsKids" => self.storage.set_kids_channel(id, v["on"].as_bool().unwrap_or(false)),
            "subsSeen" => self.storage.seen(None),
            "subsOpen" if subs::video_ok(id) => {
                let _ = self.storage.seen(Some(id));
                self.open_in_new_tab(&format!("https://www.youtube.com/watch?v={id}"));
                Ok(())
            }
            _ => return,
        };
        if done.is_err() {
            self.flash("Не удалось сохранить подписки");
        }
        self.ui_changed = true;
    }

    /// Для интерфейса: счётчик на кнопке всегда, сам список — только открытой панели.
    pub(crate) fn subs_state(&self, state: &mut Value, open: bool) {
        state["subsFresh"] = json!(self.storage.fresh_videos().unwrap_or(0));
        if !open {
            return;
        }
        let channels: Vec<Value> = self
            .storage
            .channels()
            .unwrap_or_default()
            .iter()
            .map(|c| json!({ "id": c.id, "title": c.title, "kids": c.kids, "videos": c.videos.iter().map(|(v, fresh)| json!({ "id": v.id, "title": v.title, "date": v.published.get(..10).unwrap_or(""), "fresh": fresh })).collect::<Vec<_>>() }))
            .collect();
        state["subs"] = json!({ "channels": channels, "status": self.subs_status, "busy": self.subs_work.is_some(), "kidsReady": matches!(self.storage.setting("kids_pass"), Ok(Some(_))) });
    }
}
