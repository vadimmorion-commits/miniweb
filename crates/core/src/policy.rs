//! Какой уровень защиты действует на сайте.
use crate::blocker::Level;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Policy {
    pub global: Level,
    sites: HashMap<String, Level>,
    /// Защита выключена до перезапуска браузера.
    paused: HashSet<String>,
    /// Ниже этого уровня не опускаться нигде: детский режим не зависит от настроек и паузы.
    pub floor: Option<Level>,
}

/// Под каким именем хранится настройка сайта. Действует и на поддомены.
pub fn site_key(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

impl Policy {
    pub fn new(global: Level, sites: HashMap<String, Level>) -> Self {
        Self { global, sites, paused: HashSet::new(), floor: None }
    }

    /// Домен, чьё правило действует на этот адрес: сам или родительский.
    pub fn rule_for<'a>(&self, host: &'a str) -> Option<(&'a str, Level)> {
        let mut name = site_key(host);
        loop {
            if let Some(&level) = self.sites.get(name) {
                return Some((name, level));
            }
            match name.split_once('.') {
                Some((_, parent)) if parent.contains('.') => name = parent,
                _ => return None,
            }
        }
    }

    pub fn paused(&self, host: &str) -> bool {
        self.paused.contains(site_key(host))
    }

    pub fn level(&self, host: &str) -> Level {
        let own = if self.paused(host) { Level::Off } else { self.rule_for(host).map_or(self.global, |(_, l)| l) };
        self.floor.map_or(own, |floor| if floor > own { floor } else { own })
    }

    pub fn set(&mut self, domain: &str, level: Option<Level>) {
        match level {
            Some(l) => self.sites.insert(domain.to_string(), l),
            None => self.sites.remove(domain),
        };
    }

    pub fn pause(&mut self, host: &str, on: bool) {
        if on {
            self.paused.insert(site_key(host).to_string());
        } else {
            self.paused.remove(site_key(host));
        }
    }

    /// Нужен ли где-нибудь этот уровень: от этого зависит, какие списки грузить.
    pub fn uses(&self, level: Level) -> bool {
        self.global >= level || self.floor.is_some_and(|f| f >= level) || self.sites.values().any(|&l| l >= level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_beats_switched_off_protection() {
        let mut p = Policy::new(Level::Off, [("a.test".to_string(), Level::Max)].into());
        p.pause("b.test", true);
        p.floor = Some(Level::Standard);
        assert_eq!((p.level("b.test"), p.level("c.test"), p.level("a.test")), (Level::Standard, Level::Standard, Level::Max));
        assert!(p.uses(Level::Standard));
    }

    #[test]
    fn domain_rule_covers_subdomains_but_not_neighbours() {
        let mut p = Policy::default();
        p.set("example.com", Some(Level::Off));
        p.set("a.example.com", Some(Level::Max));
        assert_eq!(p.level("www.example.com"), Level::Off);
        assert_eq!(p.level("b.example.com"), Level::Off);
        assert_eq!(p.level("x.a.example.com"), Level::Max);
        assert_eq!(p.level("notexample.com"), Level::Standard);
        assert_eq!(p.rule_for("b.example.com"), Some(("example.com", Level::Off)));
        assert!(p.uses(Level::Max));
        p.set("a.example.com", None);
        assert!(!p.uses(Level::Max));
    }

    #[test]
    fn pause_is_above_everything() {
        let mut p = Policy::default();
        p.pause("www.site.test", true);
        assert_eq!(p.level("site.test"), Level::Off);
        p.pause("site.test", false);
        assert_eq!(p.level("www.site.test"), Level::Standard);
    }
}
