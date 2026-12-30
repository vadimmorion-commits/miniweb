//! Значки вкладок уходят в интерфейс по одному разу: в общем состоянии только их метки.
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

/// Значки, которых этот вид ещё не получал. Ненужные вкладкам он забывает, и мы тоже.
pub fn fresh<'a>(icons: impl Iterator<Item = &'a str>, sent: &mut HashSet<String>) -> Value {
    let mut out = Map::new();
    let mut used = HashSet::new();
    for icon in icons {
        let key = key(icon);
        if !key.is_empty() && used.insert(key.clone()) && !sent.contains(&key) {
            out.insert(key, Value::String(icon.to_string()));
        }
    }
    *sent = used;
    Value::Object(out)
}
