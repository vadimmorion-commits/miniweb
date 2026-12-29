//! Поиск Ctrl+K: несколько слов, опечатка в одну букву, забытая раскладка клавиатуры.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Tab,
    Bookmark,
    History,
    Command,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Tab => "tab",
            Kind::Bookmark => "bookmark",
            Kind::History => "history",
            Kind::Command => "command",
        }
    }
}

pub struct Item {
    pub kind: Kind,
    pub title: String,
    pub url: String,
    /// Номер вкладки или команды; для остального не нужен.
    pub id: i64,
    pub visits: u32,
    /// Приведённые к сравнению название и адрес без схемы: готовятся один раз.
    name: String,
    address: String,
}

fn plain(s: &str) -> String {
    s.to_lowercase().replace('ё', "е")
}

impl Item {
    pub fn new(kind: Kind, title: &str, url: &str, id: i64, visits: u32) -> Self {
        let address = url.split_once("://").map_or(url, |(_, rest)| rest);
        Self { kind, title: title.into(), url: url.into(), id, visits, name: plain(title), address: plain(address) }
    }

    /// Избранное находится и по меткам.
    pub fn tagged(mut self, tags: &str) -> Self {
        if !tags.is_empty() {
            self.name = format!("{} {}", self.name, plain(tags));
        }
        self
    }
}

const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.`";
const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбюё";
const UK: &str = "йцукенгшщзхїфівапролджєячсмитьбюґ";

fn retype(word: &str, from: &str, to: &str) -> String {
    word.chars().map(|c| from.chars().position(|f| f == c).and_then(|i| to.chars().nth(i)).unwrap_or(c)).collect()
}

/// Слово как набрано и как оно выглядело бы в другой раскладке.
fn variants(word: &str) -> Vec<String> {
    let mut all = vec![word.to_string()];
    for (from, to) in [(EN, RU), (EN, UK), (RU, EN), (UK, EN)] {
        let v = plain(&retype(word, from, to));
        if !all.contains(&v) {
            all.push(v);
        }
    }
    all
}

/// Отличаются не больше чем одной заменой, пропуском, лишней буквой или перестановкой соседних.
fn close(a: &[char], b: &[char]) -> bool {
    let same = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[same..], &b[same..]);
    match a.len() as isize - b.len() as isize {
        0 => a.len() < 2 || a[1..] == b[1..] || (a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..]),
        1 => a[1..] == *b,
        -1 => *a == b[1..],
        _ => false,
    }
}

fn typo(word: &[char], text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).any(|token| {
        let token: Vec<char> = token.chars().take(word.len() + 1).collect();
        // Слово могли ещё не допечатать: сравниваем с началом.
        (word.len() - 1..=word.len() + 1).any(|n| n <= token.len() && close(word, &token[..n]))
    })
}

fn word_start(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(i, _)| !text[..i].chars().next_back().is_some_and(char::is_alphanumeric))
}

struct Word {
    variants: Vec<String>,
    letters: Vec<char>,
}

fn score(item: &Item, words: &[Word]) -> Option<u32> {
    let mut total = 0;
    for w in words {
        let exact = w.variants.iter().enumerate().filter_map(|(i, v)| {
            let found = if word_start(&item.name, v) {
                100
            } else if word_start(&item.address, v) {
                80
            } else if item.name.contains(v.as_str()) {
                70
            } else if item.address.contains(v.as_str()) {
                50
            } else {
                return None;
            };
            // Чужая раскладка чуть хуже набранного как есть.
            Some(found - if i == 0 { 0 } else { 10 })
        });
        total += match exact.max() {
            Some(points) => points,
            None if w.letters.len() >= 4 && (typo(&w.letters, &item.name) || typo(&w.letters, &item.address)) => 25,
            None => return None,
        };
    }
    let kind = match item.kind {
        Kind::Tab => 30,
        Kind::Bookmark => 25,
        Kind::Command => 20,
        Kind::History => 0,
    };
    Some(total + kind + item.visits.min(20))
}

/// Подходящие записи, лучшие первыми. Равные остаются в порядке списка (свежие раньше).
pub fn find<'a>(items: &'a [Item], query: &str, limit: usize) -> Vec<&'a Item> {
    let words: Vec<Word> = plain(query).split_whitespace().map(|w| Word { variants: variants(w), letters: w.chars().collect() }).collect();
    let mut found: Vec<(u32, &Item)> = items.iter().filter_map(|i| Some((score(i, &words)?, i))).collect();
    if !words.is_empty() {
        found.sort_by_key(|(points, _)| std::cmp::Reverse(*points));
    }
    // Один адрес — одна строка: вкладка важнее избранного, избранное — истории.
    let mut seen = std::collections::HashSet::new();
    found.into_iter().map(|(_, i)| i).filter(|i| i.url.is_empty() || seen.insert(i.url.as_str())).take(limit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<Item> {
        vec![
            Item::new(Kind::History, "Погода в Киеве", "https://weather.test/kyiv", 0, 1),
            Item::new(Kind::Bookmark, "GitHub", "https://github.com/", 0, 0),
            Item::new(Kind::Tab, "Почта", "https://mail.test/", 7, 0),
            Item::new(Kind::History, "GitHub", "https://github.com/", 0, 9),
        ]
    }

    fn titles(q: &str) -> Vec<String> {
        find(&items(), q, 10).iter().map(|i| i.title.clone()).collect()
    }

    #[test]
    fn words_typos_and_layout() {
        assert_eq!(titles("киев погод"), ["Погода в Киеве"]);
        assert_eq!(titles("gihtub"), ["GitHub"]);
        assert_eq!(titles("githb"), ["GitHub"]);
        assert_eq!(titles("пшерги"), ["GitHub"]);
        assert_eq!(titles("gjxnf"), ["Почта"]);
        assert_eq!(titles("weather"), ["Погода в Киеве"]);
        assert!(titles("zzzz").is_empty());
        assert!(titles("киев github").is_empty());
    }

    #[test]
    fn one_address_once_and_empty_query_keeps_order() {
        assert_eq!(titles("").len(), 3);
        assert_eq!(titles("")[0], "Погода в Киеве");
        assert_eq!(find(&items(), "github", 10)[0].kind, Kind::Bookmark);
    }

    /// cargo test -p miniweb-core --release -- --ignored speed --nocapture
    #[test]
    #[ignore]
    fn speed() {
        let many: Vec<Item> = (0..20_000).map(|i| Item::new(Kind::History, &format!("Статья номер {i} про разные вещи"), &format!("https://site{i}.test/a/b"), 0, 1)).collect();
        let start = std::time::Instant::now();
        find(&many, "статя вещи", 30);
        println!("20000 записей: {:?}", start.elapsed());
    }
}
