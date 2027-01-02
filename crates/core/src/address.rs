//! Что сделать с текстом из адресной строки: открыть адрес или искать.

pub const DEFAULT_SEARCH: &str = "https://www.google.com/search?q={}";
/// Поисковики на выбор: ключ настройки, имя, адрес.
pub const SEARCH_ENGINES: [(&str, &str, &str); 3] = [
    ("google", "Google", DEFAULT_SEARCH),
    ("duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q={}"),
    ("bing", "Bing", "https://www.bing.com/search?q={}"),
];

pub fn resolve(input: &str, search: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if ["http://", "https://", "file://"].iter().any(|p| lower.starts_with(p)) || lower == "about:blank" {
        return Some(s.to_string());
    }
    if !s.contains(char::is_whitespace) && looks_like_host(s) {
        let host = host_part(s);
        let local = host == "localhost" || host.starts_with('[') || is_ipv4(host);
        let scheme = if local { "http" } else { "https" };
        return Some(format!("{scheme}://{s}"));
    }
    Some(search.replace("{}", &encode(s)))
}

/// Страница перевода выделенного текста; язык исходного она определяет сама.
pub fn translate_url(text: &str, to: &str) -> String {
    let text: String = text.trim().chars().take(4000).collect();
    format!("https://translate.google.com/?sl=auto&tl={to}&op=translate&text={}", encode(&text))
}

/// Поиск выделенного текста: даже похожее на адрес ищем, а не открываем.
pub fn search_for(text: &str, search: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    search.replace("{}", &encode(&words.chars().take(500).collect::<String>()))
}

/// Адрес файла на диске или в сети.
pub fn file_url(path: &str) -> String {
    let (start, rest) = match path.strip_prefix(r"\\") {
        Some(network) => ("file://", network),
        None => ("file:///", path),
    };
    let mut out = start.to_string();
    for c in rest.chars() {
        match c {
            '\\' => out.push('/'),
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            ' ' => out.push_str("%20"),
            c => out.push(c),
        }
    }
    out
}

fn host_part(s: &str) -> &str {
    let authority = s.split(['/', '?', '#']).next().unwrap_or("");
    if authority.starts_with('[') {
        return authority.split_once(']').map_or(authority, |(h, _)| h);
    }
    authority.split(':').next().unwrap_or("")
}

fn is_ipv4(h: &str) -> bool {
    h.parse::<std::net::Ipv4Addr>().is_ok()
}

fn looks_like_host(s: &str) -> bool {
    let authority = s.split(['/', '?', '#']).next().unwrap_or("");
    // "user@host" похоже на почту, а "схема:..." не открываем вовсе.
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if authority.starts_with('[') {
        return authority.contains(']');
    }
    if let Some((_, port)) = authority.split_once(':') {
        if port.parse::<u16>().is_err() {
            return false;
        }
    }
    let host = host_part(s);
    if host == "localhost" || is_ipv4(host) {
        return true;
    }
    match host.trim_end_matches('.').rsplit_once('.') {
        // Последняя часть из букв: "сайт.рф" да, "3.14" нет.
        Some((name, tld)) => !name.is_empty() && tld.chars().count() > 1 && tld.chars().any(char::is_alphabetic),
        None => false,
    }
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Имя сайта из http(s)-адреса, строчными буквами.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let host = if authority.starts_with('[') {
        &authority[..=authority.find(']')?]
    } else {
        authority.split(':').next()?
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(s: &str) -> String {
        resolve(s, "s:{}").unwrap()
    }

    #[test]
    fn addresses() {
        assert_eq!(r(" example.com "), "https://example.com");
        assert_eq!(r("example.com:8080/a?b=1"), "https://example.com:8080/a?b=1");
        assert_eq!(r("localhost:3000"), "http://localhost:3000");
        assert_eq!(r("192.168.1.1/admin"), "http://192.168.1.1/admin");
        assert_eq!(r("[::1]:80/"), "http://[::1]:80/");
        assert_eq!(r("сайт.укр"), "https://сайт.укр");
        assert_eq!(r("HTTP://A.b"), "HTTP://A.b");
    }

    #[test]
    fn searches() {
        assert_eq!(r("rust borrow checker"), "s:rust+borrow+checker");
        assert_eq!(r("3.14"), "s:3.14");
        assert_eq!(r("javascript:alert(1)"), "s:javascript%3Aalert%281%29");
        assert_eq!(r("a@b.com"), "s:a%40b.com");
        assert_eq!(r("что"), "s:%D1%87%D1%82%D0%BE");
        assert!(resolve("   ", "s:{}").is_none());
    }

    #[test]
    fn files() {
        assert_eq!(file_url(r"C:\Мои файлы\a #1.html"), "file:///C:/Мои%20файлы/a%20%231.html");
        assert_eq!(file_url(r"\\server\share\x.htm"), "file://server/share/x.htm");
    }

    #[test]
    fn hosts() {
        assert_eq!(host_of("https://User@WWW.Example.com:443/x").as_deref(), Some("www.example.com"));
        assert_eq!(host_of("about:blank"), None);
    }
}
