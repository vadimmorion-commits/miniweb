//! Авторазбор избранного по понятным правилам и поиск похожих ссылок. Всё на месте, без AI и сети.
use crate::address::host_of;
use crate::library::Bookmark;
use std::collections::{BTreeMap, HashMap};

/// Столько ссылок с одного сайта без папки — и для него предлагается своя папка.
const OWN_FOLDER: usize = 3;

/// Известные сайты. Поддомены считаются тем же сайтом.
const SITES: [(&str, &[&str]); 9] = [
    ("Видео", &["youtube.com", "youtu.be", "vimeo.com", "twitch.tv"]),
    ("Разработка", &["github.com", "gitlab.com", "stackoverflow.com", "crates.io", "npmjs.com", "docs.rs", "developer.mozilla.org"]),
    ("Почта", &["mail.google.com", "outlook.live.com", "outlook.office.com", "ukr.net"]),
    ("Соцсети", &["facebook.com", "instagram.com", "x.com", "twitter.com", "linkedin.com", "reddit.com", "tiktok.com"]),
    ("Покупки", &["rozetka.com.ua", "prom.ua", "olx.ua", "amazon.com", "aliexpress.com", "ebay.com", "epicentrk.ua"]),
    ("Карты", &["maps.google.com", "openstreetmap.org"]),
    ("Торренты", &["rutracker.org", "rutracker.net", "toloka.to"]),
    ("Банки", &["privatbank.ua", "privat24.ua", "monobank.ua", "oschadbank.ua"]),
    ("Справочники", &["wikipedia.org", "wiktionary.org"]),
];

/// Начала слов в названии. Короткие и двусмысленные не берём.
const WORDS: [(&str, &[&str]); 4] = [
    ("Кулинария", &["рецепт", "recipe"]),
    ("Кино", &["фильм", "фільм", "сериал", "серіал"]),
    ("Новости", &["новост", "новини"]),
    ("Документация", &["документац", "documentation"]),
];

#[derive(Debug, PartialEq)]
pub struct Move {
    pub id: i64,
    pub to: String,
    /// Почему именно туда — показывается человеку.
    pub why: String,
}

fn site(url: &str) -> Option<String> {
    let host = host_of(url)?;
    Some(host.strip_prefix("www.").map(str::to_string).unwrap_or(host))
}

fn known(site: &str) -> Option<&'static str> {
    SITES.iter().find(|(_, list)| list.iter().any(|d| site == *d || site.strip_suffix(d).is_some_and(|s| s.ends_with('.')))).map(|(folder, _)| *folder)
}

fn by_word(title: &str) -> Option<(&'static str, String)> {
    let title = title.to_lowercase();
    title.split(|c: char| !c.is_alphanumeric()).find_map(|word| WORDS.iter().find(|(_, starts)| starts.iter().any(|s| word.starts_with(s))).map(|(folder, _)| (*folder, word.to_string())))
}

/// Куда что переложить. Без `everything` трогаются только ссылки без папки.
/// Свои папки важнее встроенных правил: куда человек уже клал этот сайт, туда и остальные.
pub fn propose(marks: &[Bookmark], everything: bool) -> Vec<Move> {
    let mut filed: HashMap<String, BTreeMap<&str, usize>> = HashMap::new();
    let mut loose: HashMap<String, usize> = HashMap::new();
    for m in marks {
        let Some(site) = site(&m.url) else { continue };
        if m.folder.is_empty() {
            *loose.entry(site).or_default() += 1;
        } else {
            *filed.entry(site).or_default().entry(&m.folder).or_default() += 1;
        }
    }
    marks
        .iter()
        .filter(|m| everything || m.folder.is_empty())
        .filter_map(|m| {
            let site = site(&m.url)?;
            // Самая частая папка этого сайта; при равенстве первая по алфавиту.
            let usual = filed.get(&site).and_then(|f| f.iter().rev().max_by_key(|(_, n)| **n));
            let (to, why) = if let Some((folder, _)) = usual {
                (folder.to_string(), format!("там уже есть {site}"))
            } else if let Some(folder) = known(&site) {
                (folder.to_string(), format!("сайт {site}"))
            } else if let Some((folder, word)) = by_word(&m.title) {
                (folder.to_string(), format!("слово «{word}» в названии"))
            } else if loose.get(&site).is_some_and(|n| *n >= OWN_FOLDER) {
                (site.clone(), format!("{} ссылки с одного сайта", loose[&site]))
            } else {
                return None;
            };
            (to != m.folder).then_some(Move { id: m.id, to, why })
        })
        .collect()
}

/// Адрес без того, что обычно не меняет страницу: http/https, www, косая в конце, якорь.
fn same_page(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    // «#/…» и «#!…» — это разные страницы внутри сайта.
    let rest = match rest.split_once('#') {
        Some((before, after)) if !after.starts_with(['/', '!']) => before,
        _ => rest,
    };
    let (path, query) = rest.split_at(rest.find('?').unwrap_or(rest.len()));
    format!("{}{query}", path.trim_end_matches('/'))
}

/// Группы ссылок, ведущих, похоже, на одну страницу.
pub fn similar(marks: &[Bookmark]) -> Vec<Vec<i64>> {
    let mut groups: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for m in marks {
        groups.entry(same_page(&m.url)).or_default().push(m.id);
    }
    groups.into_values().filter(|g| g.len() > 1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(id: i64, url: &str, title: &str, folder: &str) -> Bookmark {
        Bookmark { id, url: url.into(), title: title.into(), folder: folder.into(), tags: String::new() }
    }

    #[test]
    fn own_folders_beat_built_in_rules() {
        let marks = [
            mark(1, "https://www.youtube.com/a", "", "Уроки"),
            mark(2, "https://youtube.com/b", "", ""),
            mark(3, "https://gist.github.com/c", "", ""),
            mark(4, "https://a.test/1", "Рецепты борща", ""),
            mark(5, "https://b.test/1", "", ""),
            mark(6, "https://b.test/2", "", ""),
            mark(7, "https://b.test/3", "", ""),
            mark(8, "https://c.test/", "Прочее", ""),
            mark(9, "https://notgithub.com/", "", ""),
        ];
        let got: Vec<(i64, String)> = propose(&marks, false).into_iter().map(|m| (m.id, m.to)).collect();
        let want = [(2, "Уроки"), (3, "Разработка"), (4, "Кулинария"), (5, "b.test"), (6, "b.test"), (7, "b.test")];
        assert_eq!(got, want.map(|(i, f)| (i, f.to_string())));
    }

    #[test]
    fn filed_links_move_only_when_asked() {
        let marks = [mark(1, "https://github.com/a", "", "Разное")];
        assert!(propose(&marks, false).is_empty());
        // Одна такая ссылка на сайт: «своя папка» — та, где она уже лежит.
        assert!(propose(&marks, true).is_empty());
    }

    #[test]
    fn similar_addresses_are_grouped() {
        let marks = [
            mark(1, "http://www.a.test/x/", "", ""),
            mark(2, "https://a.test/x#part", "", ""),
            mark(3, "https://a.test/x?page=2", "", ""),
            mark(4, "https://a.test/#/one", "", ""),
            mark(5, "https://a.test/#/two", "", ""),
        ];
        assert_eq!(similar(&marks), [vec![1, 2]]);
    }
}
