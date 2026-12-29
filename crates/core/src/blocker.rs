//! Блокировщик: списки фильтров, свои правила и косметическое скрытие.
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::resources::{PermissionMask, Resource};
use adblock::Engine;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::Path;

#[derive(Debug)]
pub struct ListInfo {
    pub id: &'static str,
    pub title: &'static str,
    /// Части одного списка: скачиваются и склеиваются.
    pub urls: &'static [&'static str],
    /// Через сколько дней пора обновить.
    pub days: u64,
    /// Правила этого списка могут запускать скрипты на странице.
    pub scripts: bool,
    /// С какого уровня защиты список действует.
    pub from: Level,
}

pub const LISTS: [ListInfo; 5] = [
    ListInfo { id: "easylist", title: "EasyList: реклама", urls: &["https://easylist.to/easylist/easylist.txt"], days: 4, scripts: false, from: Level::Basic },
    ListInfo { id: "ruadlist", title: "RU AdList: реклама на русских и украинских сайтах", urls: &["https://easylist-downloads.adblockplus.org/advblock.txt"], days: 4, scripts: false, from: Level::Basic },
    ListInfo {
        id: "ublock",
        title: "uBlock filters: реклама в видео и защита от обхода",
        urls: &[
            "https://ublockorigin.github.io/uAssets/filters/filters.min.txt",
            "https://ublockorigin.github.io/uAssets/filters/quick-fixes.min.txt",
            "https://ublockorigin.github.io/uAssets/filters/unbreak.min.txt",
        ],
        // YouTube меняет защиту часто.
        days: 1,
        scripts: true,
        from: Level::Standard,
    },
    ListInfo { id: "easyprivacy", title: "EasyPrivacy: слежка", urls: &["https://easylist.to/easylist/easyprivacy.txt"], days: 4, scripts: false, from: Level::Standard },
    ListInfo { id: "annoyance", title: "Fanboy Annoyance: всплывашки и кнопки (максимальный уровень)", urls: &["https://easylist.to/easylist/fanboy-annoyance.txt"], days: 4, scripts: false, from: Level::Max },
];

/// Порядок важен: каждый следующий уровень строже.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub enum Level {
    Off,
    Basic,
    #[default]
    Standard,
    Max,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::Off => "off",
            Level::Basic => "basic",
            Level::Standard => "standard",
            Level::Max => "max",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Level::Off, Level::Basic, Level::Standard, Level::Max].into_iter().find(|l| l.name() == s)
    }
}

pub const MY_RULES: &str = "Мои правила";
/// Свои правила больше этого не принимаем.
pub const RULES_LIMIT: usize = 64 * 1024;

#[derive(Default)]
pub struct Cosmetic {
    pub selectors: Vec<String>,
    /// Исключения для общих правил по классам и идентификаторам.
    pub exceptions: HashSet<String>,
    /// Надо ли смотреть на классы страницы ради общих правил.
    pub generic: bool,
    /// Действуют ли общие правила списков: максимальный уровень без `$generichide` для сайта.
    pub list_generic: bool,
}

pub struct Blocker {
    lists: Vec<(&'static ListInfo, Engine)>,
}

/// Условия `!#if` из списков uBlock: мы Chromium со скриптлетами uBlock, остального нет.
fn condition(expression: &str) -> bool {
    expression.split("||").any(|all| {
        all.split("&&").all(|term| {
            let term = term.trim();
            let (negated, name) = match term.strip_prefix('!') {
                Some(rest) => (true, rest.trim()),
                None => (false, term),
            };
            matches!(name, "env_chromium" | "env_edge" | "ext_ublock") != negated
        })
    })
}

/// Выбрасывает части списка, предназначенные не для нас.
fn preprocess(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // Для каждого открытого `!#if`: действует ли внешний блок и само условие.
    let mut open: Vec<(bool, bool)> = Vec::new();
    for line in text.lines() {
        let active = open.last().is_none_or(|&(outer, own)| outer && own);
        if let Some(expression) = line.strip_prefix("!#if ") {
            open.push((active, condition(expression)));
        } else if line.starts_with("!#else") {
            if let Some(top) = open.last_mut() {
                top.1 = !top.1;
            }
        } else if line.starts_with("!#endif") {
            open.pop();
        } else if active {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// `trusted`: спискам uBlock разрешены скриптлеты `trusted-*`.
fn engine(text: &str, trusted: bool) -> Engine {
    let mut set = FilterSet::new(false);
    let permissions = PermissionMask::from_bits(u8::from(trusted));
    set.add_filter_list(preprocess(text), ParseOptions { permissions, ..ParseOptions::default() });
    Engine::new_with_filter_set(set)
}

/// Меняется, когда меняется способ разбора списков: старые готовые файлы тогда не берём.
const CACHE_VERSION: u32 = 1;

/// Разобранный список из `dir`, если он от этого же текста; иначе разбирает и сохраняет.
fn cached_engine(dir: &Path, id: &str, text: &str, trusted: bool) -> Engine {
    let mut hash = std::hash::DefaultHasher::new();
    (CACHE_VERSION, trusted, text).hash(&mut hash);
    let key = hash.finish().to_le_bytes();
    let path = dir.join(format!("{id}.bin"));
    if let Some(data) = std::fs::read(&path).ok().as_ref().and_then(|f| f.strip_prefix(&key[..])) {
        let mut e = Engine::default();
        if e.deserialize(data).is_ok() {
            return e;
        }
    }
    let e = engine(text, trusted);
    // Не вышло записать — в следующий раз разберём снова.
    let tmp = path.with_extension("tmp");
    let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&tmp, [&key[..], &e.serialize()].concat())).and_then(|()| std::fs::rename(&tmp, &path));
    e
}

/// Две последние части имени, а для `*.com.ua` и подобных — три: грубая, но достаточная проверка «тот же сайт».
fn same_site(a: &str, b: &str) -> bool {
    let tail = |url: &str| {
        let host = crate::address::host_of(url).unwrap_or_default();
        let parts: Vec<&str> = host.rsplit('.').take(3).collect();
        // «com.ua», «co.uk», «kiev.ua» — это ещё не сайт, а зона.
        let zone = parts.len() > 2 && parts[0].len() == 2 && ["com", "net", "org", "co", "gov", "edu", "in", "kiev", "lviv"].contains(&parts[1]);
        parts[..parts.len().min(if zone { 3 } else { 2 })].join(".")
    };
    tail(a) == tail(b)
}

impl Blocker {
    /// `scriptlets` — библиотека скриптлетов в JSON (см. scripts/build-scriptlets.mjs).
    pub fn new<'a>(lists: impl IntoIterator<Item = (&'static ListInfo, &'a str)>, scriptlets: &str) -> Self {
        Self::cached(lists, scriptlets, None)
    }

    /// То же, но разобранные списки хранятся в `cache`: так запуск в десятки раз быстрее.
    pub fn cached<'a>(lists: impl IntoIterator<Item = (&'static ListInfo, &'a str)>, scriptlets: &str, cache: Option<&Path>) -> Self {
        let resources: Vec<Resource> = serde_json::from_str(scriptlets).unwrap_or_default();
        let build = |(info, text): (&'static ListInfo, &str)| {
            let mut e = match cache {
                Some(dir) => cached_engine(dir, info.id, text, info.scripts),
                None => engine(text, info.scripts),
            };
            if info.scripts {
                e.use_resources(resources.clone());
            }
            (info, e)
        };
        Self { lists: lists.into_iter().map(build).collect() }
    }

    /// Скрипт, который надо запустить на странице раньше её собственных. Пусто — нечего.
    pub fn scripts(&self, url: &str, level: Level) -> String {
        if level < Level::Standard {
            return String::new();
        }
        let mut out: String = self.active(level).filter(|(info, _)| info.scripts).map(|(_, e)| e.url_cosmetic_resources(url).injected_script).collect();
        if crate::address::host_of(url).is_some_and(|h| h == "youtube.com" || h.ends_with(".youtube.com")) {
            out.push_str(include_str!("youtube-notice.js"));
        }
        out
    }

    fn active(&self, level: Level) -> impl Iterator<Item = &(&'static ListInfo, Engine)> {
        self.lists.iter().filter(move |(info, _)| level >= info.from)
    }

    /// Какой список блокирует запрос. `source` — адрес страницы, `kind` — тип ресурса.
    pub fn check(&self, mine: Option<&Rules>, url: &str, source: &str, kind: &str, level: Level) -> Option<&'static str> {
        if level == Level::Off {
            return None;
        }
        let request = Request::new(url, source, kind, "GET").ok()?;
        // Свои правила главнее списков: и запрет, и разрешение.
        if let Some(Rules(e, _)) = mine {
            let m = e.check_network_request_subset(&request, false, true);
            if m.exception.is_some() {
                return None;
            }
            if m.filter.is_some() {
                return Some(MY_RULES);
            }
        }
        // Базовый уровень не трогает то, что грузится с самого сайта.
        if level == Level::Basic && same_site(url, source) {
            return None;
        }
        let mut matched = None;
        let mut excepted = false;
        for (info, e) in self.active(level) {
            // Исключение из одного списка отменяет запрет из другого.
            let m = e.check_network_request_subset(&request, matched.is_some(), true);
            if m.filter.is_some() && matched.is_none() {
                matched = Some(info.title);
            }
            if m.important {
                return matched;
            }
            excepted |= m.exception.is_some();
        }
        matched.filter(|_| !excepted)
    }

    /// Что скрыть на странице. Действует со стандартного уровня.
    pub fn cosmetic(&self, mine: Option<&Rules>, url: &str, level: Level) -> Cosmetic {
        let mut out = Cosmetic::default();
        if level < Level::Standard {
            return out;
        }
        out.list_generic = level == Level::Max;
        for e in self.active(level).map(|(_, e)| e).chain(mine.map(|Rules(e, _)| e)) {
            let r = e.url_cosmetic_resources(url);
            out.selectors.extend(r.hide_selectors);
            out.exceptions.extend(r.exceptions);
            out.list_generic &= !r.generichide;
        }
        // Свои общие правила действуют и на стандартном уровне, что бы ни говорили списки.
        out.generic = out.list_generic || mine.is_some_and(|r| r.1);
        out
    }

    pub fn generic(&self, mine: Option<&Rules>, classes: &[String], ids: &[String], page: &Cosmetic, level: Level) -> Vec<String> {
        let lists = self.active(level).map(|(_, e)| e).filter(|_| page.list_generic);
        lists.chain(mine.map(|Rules(e, _)| e)).flat_map(|e| e.hidden_class_id_selectors(classes, ids, &page.exceptions)).collect()
    }
}

/// Свои правила пользователя в том же формате, что и списки.
pub struct Rules(Engine, bool);

impl Rules {
    pub fn new(text: &str) -> Option<Self> {
        (!text.trim().is_empty()).then(|| Rules(engine(text, false), text.contains("##")))
    }
}

fn rule_count(text: &str) -> usize {
    text.lines().filter(|l| !l.is_empty() && !l.starts_with(['!', '['])).count()
}

/// Похож ли скачанный файл на список и не обрезан ли он по сравнению с рабочим.
pub fn valid_list(new: &str, current: &str) -> bool {
    let head = new.trim_start_matches('\u{feff}');
    (head.starts_with("[Adblock") || head.starts_with('!')) && rule_count(new) >= (rule_count(current) / 2).max(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocker(basic: &str, standard: &str) -> Blocker {
        Blocker::new([(&LISTS[0], basic), (&LISTS[3], standard)], "")
    }

    fn hit(b: &Blocker, url: &str, level: Level) -> bool {
        b.check(None, url, "https://site.test/", "script", level).is_some()
    }

    #[test]
    fn levels() {
        let b = blocker("||ads.example^\n/banner_ads/*", "||tracker.example^");
        assert!(!hit(&b, "https://ads.example/a.js", Level::Off));
        assert!(hit(&b, "https://ads.example/a.js", Level::Basic));
        assert!(!hit(&b, "https://tracker.example/a.js", Level::Basic), "слежка — со стандартного");
        assert!(hit(&b, "https://tracker.example/a.js", Level::Standard));
        assert!(!hit(&b, "https://site.test/banner_ads/a.js", Level::Basic), "своё не трогаем");
        assert!(hit(&b, "https://site.test/banner_ads/a.js", Level::Standard));
    }

    #[test]
    fn country_zones_are_not_one_site() {
        assert!(!same_site("https://ads.com.ua/x", "https://news.com.ua/"));
        assert!(same_site("https://img.news.com.ua/x", "https://www.news.com.ua/"));
        assert!(same_site("https://cdn.site.test/x", "https://site.test/"));
    }

    #[test]
    fn exception_from_another_list_wins_in_any_order() {
        for b in [blocker("||a.example^", "@@||a.example^"), blocker("@@||a.example^", "||a.example^")] {
            assert!(!hit(&b, "https://a.example/a.js", Level::Standard));
        }
    }

    #[test]
    fn my_rules_beat_lists() {
        let b = blocker("||ads.example^", "");
        let mine = Rules::new("@@||ads.example^\n||extra.example^");
        let check = |url| b.check(mine.as_ref(), url, "https://site.test/", "script", Level::Standard);
        assert_eq!(check("https://ads.example/a.js"), None);
        assert_eq!(check("https://extra.example/a.js"), Some(MY_RULES));
        assert!(Rules::new("  \n").is_none());
    }

    #[test]
    fn cosmetic_from_standard() {
        let b = blocker("site.test##.ad-box\n##.generic-ad", "");
        assert!(b.cosmetic(None, "https://site.test/", Level::Basic).selectors.is_empty());
        let c = b.cosmetic(None, "https://site.test/", Level::Max);
        assert!(c.selectors.contains(&".ad-box".to_string()));
        assert_eq!(b.generic(None, &["generic-ad".into()], &[], &c, Level::Max), [".generic-ad"]);
        let mine = Rules::new("127.0.0.1##.local-ad\n##.mine");
        let c = b.cosmetic(mine.as_ref(), "http://127.0.0.1:5000/x", Level::Standard);
        assert!(c.generic && c.selectors.contains(&".local-ad".to_string()));
        assert_eq!(b.generic(mine.as_ref(), &["mine".into(), "generic-ad".into()], &[], &c, Level::Standard), [".mine"]);
    }

    #[test]
    fn conditions_in_lists() {
        let text = "a\n!#if env_firefox\nb\n!#else\nc\n!#endif\n!#if env_chromium && !env_mobile\nd\n!#if env_firefox\ne\n!#endif\n!#endif\n!#if !env_chromium || cap_html_filtering\nf\n!#endif";
        assert_eq!(preprocess(text), "a\nc\nd\n");
    }

    #[test]
    fn scriptlets_only_from_trusted_list() {
        use base64::Engine as _;
        let code = base64::engine::general_purpose::STANDARD.encode("function setIt(a) {}");
        let json = format!(r#"[{{"name":"set-it.js","aliases":[],"kind":{{"mime":"application/javascript"}},"content":"{code}","permission":1}}]"#);
        let rule = "site.test##+js(set-it, x)";
        let url = "https://site.test/";
        let trusted = Blocker::new([(&LISTS[2], rule)], &json);
        assert!(trusted.scripts(url, Level::Standard).contains("setIt(\"x\")"), "{}", trusted.scripts(url, Level::Standard));
        assert!(trusted.scripts(url, Level::Basic).is_empty());
        assert!(Blocker::new([(&LISTS[0], rule)], &json).scripts(url, Level::Standard).is_empty());
    }

    #[test]
    fn youtube_notice_is_hidden_only_there() {
        let b = blocker("", "");
        assert!(b.scripts("https://www.youtube.com/", Level::Standard).contains("MutationObserver"));
        assert!(b.scripts("https://www.youtube.com/", Level::Basic).is_empty());
        assert!(b.scripts("https://notyoutube.com/", Level::Standard).is_empty());
    }

    #[test]
    fn cached_lists_work_the_same() {
        let dir = std::env::temp_dir().join(format!("miniweb-cache-{}", std::process::id()));
        let load = |rule: &str| Blocker::cached([(&LISTS[0], rule)], "", Some(&dir));
        let file = dir.join("easylist.bin");
        assert!(hit(&load("||ads.example^"), "https://ads.example/a.js", Level::Standard));
        let first = std::fs::read(&file).unwrap();
        assert!(hit(&load("||ads.example^"), "https://ads.example/a.js", Level::Standard), "из готового");
        // Другой текст — другой разбор, а испорченный файл не мешает.
        assert!(!hit(&load("||other.example^"), "https://ads.example/a.js", Level::Standard));
        std::fs::write(&file, &first[..first.len() / 2]).unwrap();
        assert!(hit(&load("||ads.example^"), "https://ads.example/a.js", Level::Standard));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn downloaded_list_is_checked() {
        let good = format!("[Adblock Plus 2.0]\n{}", "||x.example^\n".repeat(200));
        assert!(valid_list(&good, &good));
        assert!(!valid_list("<html>Ошибка</html>", &good));
        assert!(!valid_list(&good[..good.len() / 4], &good));
    }

    /// Задержка на настоящих списках: cargo test --release -p miniweb-core delay -- --ignored --nocapture
    #[test]
    #[ignore]
    fn delay() {
        let read = |id: &str| std::fs::read_to_string(format!("../../data/{id}.txt")).unwrap();
        let texts: Vec<String> = LISTS.iter().map(|l| read(l.id)).collect();
        let t = std::time::Instant::now();
        let scriptlets = std::fs::read_to_string("../../data/scriptlets.json").unwrap();
        let b = Blocker::new(LISTS.iter().zip(texts.iter().map(String::as_str)), &scriptlets);
        let script = b.scripts("https://www.youtube.com/watch?v=x", Level::Standard);
        println!("скрипт для YouTube: {} байт", script.len());

        println!("разбор списков: {} мс", t.elapsed().as_millis());
        let urls: Vec<String> = (0..2000)
            .map(|i| match i % 3 {
                0 => format!("https://cdn{i}.example.com/static/app-{i}.js"),
                1 => format!("https://pagead2.googlesyndication.com/pagead/{i}.js"),
                _ => format!("https://news.test/images/photo_{i}.jpg?w=640"),
            })
            .collect();
        for level in [Level::Basic, Level::Standard, Level::Max] {
            let t = std::time::Instant::now();
            let n = urls.iter().filter(|u| b.check(None, u, "https://news.test/a", "script", level).is_some()).count();
            println!("{level:?}: {} мкс на запрос, заблокировано {n} из {}", t.elapsed().as_micros() / urls.len() as u128, urls.len());
        }
    }
}
