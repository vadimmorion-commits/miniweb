//! Быстрый доступ: плитки на пустой вкладке. Рисует их сама панель (страницы WebView у пустой вкладки нет),
//! здесь — что в них лежит и что с ними делают.
use crate::app::App;
use crate::library::public;
use miniweb_core::address::{self, host_of};
use miniweb_core::settings::Module;
use miniweb_core::tabs::TabId;
use serde_json::{json, Value};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use windows::core::HSTRING;

/// Сколько предлагать из каждого источника, когда добавляют плитку.
const OFFERED: usize = 12;

impl App {
    /// Плитки видны на пустой вкладке, у которой нет своей страницы.
    pub(crate) fn dial_shown(&self) -> bool {
        let id = self.tabs.active();
        self.tabs.get(id).is_some_and(|t| t.url.is_empty()) && self.core_of(id).is_none() && !self.has_view(id)
    }

    /// Есть ли открытая страница в быстром доступе.
    pub(crate) fn pinned(&self, url: &str) -> bool {
        public(url).is_some_and(|u| self.storage.has_tile(&u).unwrap_or(false))
    }

    fn add_tile(&mut self, url: &str, title: &str, icon: &str) {
        let title = miniweb_core::dial::tidy_title(title);
        let title = if title.is_empty() { host_of(url).unwrap_or_default() } else { title };
        match self.storage.add_tile(url, &title, icon) {
            Ok(true) => self.flash("Добавлено в быстрый доступ"),
            Ok(false) if self.storage.has_tile(url).unwrap_or(false) => self.flash("Уже в быстром доступе"),
            Ok(false) => self.flash("В быстром доступе нет свободных мест"),
            Err(_) => self.flash("Не удалось сохранить"),
        }
    }

    /// Кнопка на панели и в меню вкладки: добавить страницу этой вкладки или убрать.
    pub(crate) fn pin_tab(&mut self, id: TabId) {
        let Some(tab) = self.tabs.get(id) else { return };
        let Some(url) = public(self.shown_url(id)) else { return self.flash("Эту страницу в быстрый доступ не добавить") };
        // Значок из приватной вкладки на диск не пишем.
        let (title, icon) = (tab.title.clone(), if tab.private { String::new() } else { tab.icon.clone() });
        if self.pinned(&url) {
            match self.storage.remove_tile(&url) {
                Ok(()) => self.flash("Убрано из быстрого доступа"),
                Err(_) => self.flash("Не удалось сохранить"),
            }
        } else {
            self.add_tile(&url, &title, &icon);
        }
        self.ui_changed = true;
    }

    /// Открытые вкладки, избранное и частые сайты: чтобы не набирать адрес руками.
    fn dial_suggestions(&self) -> Vec<Value> {
        let mut seen: std::collections::HashSet<String> = self.storage.tiles().unwrap_or_default().into_iter().map(|t| t.url).collect();
        let mut out = Vec::new();
        let mut offer = |from: &str, list: &mut dyn Iterator<Item = (String, String)>| {
            let mut count = 0;
            for (url, title) in list {
                if count < OFFERED && public(&url).is_some_and(|u| seen.insert(u)) {
                    count += 1;
                    out.push(json!({ "url": url, "title": title, "from": from }));
                }
            }
        };
        offer("Открытые вкладки", &mut self.tabs.list().iter().filter(|t| !t.private).map(|t| (t.url.clone(), t.title.clone())));
        offer("Избранное", &mut self.storage.bookmarks().unwrap_or_default().into_iter().map(|b| (b.url, b.title)));
        if self.settings.enabled(Module::History) {
            let mut history = self.storage.history(500).unwrap_or_default();
            history.sort_by_key(|v| std::cmp::Reverse(v.visits));
            offer("Часто открываете", &mut history.into_iter().map(|v| (v.url, v.title)));
        }
        out
    }

    pub(crate) fn dial_command(&mut self, cmd: &str, v: &Value) {
        let word = |key: &str| v[key].as_str().unwrap_or("");
        let url = word("url");
        match cmd {
            "dialOpen" => {
                if !self.storage.has_tile(url).unwrap_or(false) {
                    return;
                }
                if v["newTab"].as_bool().unwrap_or(false) {
                    self.open_link(self.tabs.active(), url.to_string());
                } else {
                    self.navigate(url);
                }
            }
            "dialAdd" => {
                // Набрано человеком: адрес, а не слова для поиска.
                match address::resolve(url, "search:{}").and_then(|u| public(&u)) {
                    Some(url) => self.add_tile(&url, word("title"), ""),
                    None => self.flash("Это не адрес сайта"),
                }
            }
            "dialRemove" => {
                if self.storage.remove_tile(url).is_err() {
                    self.flash("Не удалось сохранить");
                }
            }
            "dialRename" => {
                if !word("title").trim().is_empty() && self.storage.rename_tile(url, word("title")).is_err() {
                    self.flash("Не удалось сохранить");
                }
            }
            "dialMove" => {
                if self.storage.move_tile(url, v["to"].as_u64().unwrap_or(0) as usize).is_err() {
                    self.flash("Не удалось сохранить");
                }
            }
            "dialSuggest" => {
                let message = json!({ "suggest": self.dial_suggestions() });
                if let Some(core) = self.ui.as_ref().and_then(|u| unsafe { u.CoreWebView2() }.ok()) {
                    post_json(&core, &message);
                }
                return;
            }
            _ => return,
        }
        self.ui_changed = true;
    }
}

fn post_json(core: &ICoreWebView2, message: &Value) {
    let _ = unsafe { core.PostWebMessageAsJson(&HSTRING::from(message.to_string())) };
}
