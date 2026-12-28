//! Базовая блокировка по спискам EasyList и EasyPrivacy, только сетевые правила.
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::Engine;

pub struct Blocker {
    engine: Engine,
}

impl Blocker {
    pub fn new<'a>(lists: impl IntoIterator<Item = &'a str>) -> Self {
        let mut set = FilterSet::new(false);
        for list in lists {
            set.add_filter_list(list.to_string(), ParseOptions::default());
        }
        Self { engine: Engine::new_with_filter_set(set) }
    }

    /// `source` — адрес страницы, `kind` — тип ресурса в обозначениях фильтров.
    pub fn blocks(&self, url: &str, source: &str, kind: &str) -> bool {
        Request::new(url, source, kind, "GET")
            .map(|r| {
                let m = self.engine.check_network_request(&r);
                m.filter.is_some() && (m.exception.is_none() || m.important)
            })
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_and_exceptions() {
        let b = Blocker::new(["||ads.example^\n@@||ads.example/ok.js"]);
        assert!(b.blocks("https://ads.example/a.js", "https://site.test/", "script"));
        assert!(!b.blocks("https://ads.example/ok.js", "https://site.test/", "script"));
        assert!(!b.blocks("https://site.test/app.js", "https://site.test/", "script"));
    }
}
