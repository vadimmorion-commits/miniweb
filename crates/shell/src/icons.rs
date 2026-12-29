//! Значки вкладок уходят в интерфейс по одному разу: в общем состоянии только их метки.
use miniweb_core::tabs::Tabs;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

pub fn key(icon: &str) -> String {
    if icon.is_empty() {
        return String::new();
    }
    let mut hasher = DefaultHasher::new();
    icon.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

/// Значки, которых этот вид ещё не получал.
pub fn fresh(tabs: &Tabs, sent: &mut HashSet<String>) -> Value {
    let mut out = Map::new();
    for t in tabs.list() {
        let key = key(&t.icon);
        if !key.is_empty() && sent.insert(key.clone()) {
            out.insert(key, Value::String(t.icon.clone()));
        }
    }
    Value::Object(out)
}
