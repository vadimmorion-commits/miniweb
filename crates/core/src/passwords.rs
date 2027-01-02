//! Пароли: к какому сайту подходит запись и разбор CSV из Chrome, Edge и Firefox.
//! Шифрование здесь не живёт: ядро видит пароль только при разборе файла.

/// Сайт записи: схема, имя и порт, ровно как `location.origin` на странице.
pub fn origin(url: &str) -> Option<String> {
    let (scheme, default_port) = if url.starts_with("https://") {
        ("https", "443")
    } else if url.starts_with("http://") {
        ("http", "80")
    } else {
        return None;
    };
    let authority = url[scheme.len() + 3..].split(['/', '?', '#', '\\']).next()?.rsplit('@').next()?;
    // Обратная черта для браузера то же, что прямая: имя берём из уже отрезанной части.
    let host = crate::address::host_of(&format!("{scheme}://{authority}"))?;
    let port = authority.get(host.len()..)?.strip_prefix(':').filter(|p| !p.is_empty() && *p != default_port);
    // Как в `location.origin`: нелатинские имена в punycode.
    let name = if host.starts_with('[') { host } else { idna::domain_to_ascii(&host).ok()? };
    Some(match port {
        Some(port) => format!("{scheme}://{name}:{port}"),
        None => format!("{scheme}://{name}"),
    })
}

/// Только тот же сайт. Поддомены и похожие имена не подходят.
/// Сохранённое для http годится на https того же имени, обратно — нет.
pub fn fits(saved: &str, page: &str) -> bool {
    saved == page || saved.strip_prefix("http://").is_some_and(|rest| page.strip_prefix("https://") == Some(rest))
}

/// Соседний адрес того же сайта: `login.olx.ua` и `www.olx.ua`. Такой пароль только предлагается
/// и заполняется по нажатию, сам не подставляется. Только https и тот же порт; что считать одним
/// сайтом, решает список публичных зон (`a.github.io` и `b.github.io` — разные).
pub fn related(saved: &str, page: &str) -> bool {
    let site = |origin: &str, http: bool| {
        let rest = origin.strip_prefix("https://").or_else(|| origin.strip_prefix("http://").filter(|_| http))?;
        let host = crate::address::host_of(origin)?;
        // Вход Google нужен только на своём адресе, а на `sites.google.com` страницы пишут посторонние.
        if host.starts_with('[') || host.parse::<std::net::Ipv4Addr>().is_ok() || ["accounts.google.com", "sites.google.com"].contains(&host.as_str()) {
            return None;
        }
        let port = rest.get(host.len()..)?.to_string();
        Some((psl::domain_str(&host)?.to_string(), port))
    };
    !fits(saved, page) && site(page, false).is_some_and(|p| site(saved, true) == Some(p))
}

/// Можно ли подставить пароль без нажатия: по http чужой Wi-Fi подделает страницу,
/// поэтому без шифрования — только свой компьютер и домашняя сеть.
pub fn safe_without_click(origin: &str) -> bool {
    if origin.starts_with("https://") {
        return true;
    }
    let Some(host) = crate::address::host_of(origin) else { return false };
    let local = |ip: std::net::Ipv4Addr| ip.is_loopback() || ip.is_private();
    host == "localhost" || host == "[::1]" || host.ends_with(".localhost") || host.ends_with(".local") || host.parse().is_ok_and(local)
}

/// CSV с теми же столбцами, что у Chrome: его принимают и другие браузеры.
pub fn export_csv(list: &[(String, String, String)]) -> String {
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut out = String::from("name,url,username,password\r\n");
    for (origin, username, password) in list {
        let name = origin.split_once("://").map_or(origin.as_str(), |(_, h)| h);
        out.push_str(&format!("{},{},{},{}\r\n", quote(name), quote(origin), quote(username), quote(password)));
    }
    out
}

#[derive(Debug, PartialEq)]
pub struct Imported {
    pub origin: String,
    pub username: String,
    pub password: String,
}

/// Строки CSV с кавычками, переносами внутри поля и меткой порядка байтов.
fn rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let (mut row, mut field, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if field.is_empty() => quoted = true,
            ',' if !quoted => row.push(std::mem::take(&mut field)),
            '\r' if !quoted && chars.peek() == Some(&'\n') => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// Записи и число пропущенных строк. `None`: это не выгрузка паролей.
pub fn parse_csv(text: &str) -> Option<(Vec<Imported>, usize)> {
    let mut rows = rows(text).into_iter();
    let header = rows.next()?;
    let column = |name: &str| header.iter().position(|h| h.trim().eq_ignore_ascii_case(name));
    let (url, user, pass) = (column("url")?, column("username")?, column("password")?);
    let mut list = Vec::new();
    let mut skipped = 0;
    for row in rows.filter(|r| r.iter().any(|f| !f.is_empty())) {
        let get = |i: usize| row.get(i).map(String::as_str).unwrap_or("");
        match origin(get(url).trim()).filter(|_| !get(pass).is_empty()) {
            Some(origin) => list.push(Imported { origin, username: get(user).to_string(), password: get(pass).to_string() }),
            None => skipped += 1,
        }
    }
    Some((list, skipped))
}

/// Пометка в имени у второго пароля той же учётной записи: он сохраняется, когда на двух
/// компьютерах пароли разошлись (см. `sync`).
pub const SECOND: &str = " (второй пароль";

/// Имя без этой пометки: его и подставляем в форму.
pub fn account_name(username: &str) -> &str {
    username.find(SECOND).map_or(username, |i| &username[..i])
}

/// Одна и та же учётная запись под разными именами: у Google входят и как `name`, и как `name@gmail.com`.
pub fn same_account(origin: &str, a: &str, b: &str) -> bool {
    let short = |name: &str| {
        let name = name.trim().to_lowercase();
        match name.strip_suffix("@gmail.com") {
            Some(n) => n.to_string(),
            None => name,
        }
    };
    if origin == "https://accounts.google.com" {
        short(a) == short(b)
    } else {
        a == b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exported_passwords_read_back() {
        let list = [("https://a.test".to_string(), "me, \"я\"".to_string(), "p\"w,\n1".to_string())];
        let (back, skipped) = parse_csv(&export_csv(&list)).unwrap();
        assert_eq!((back.len(), skipped), (1, 0));
        assert_eq!((back[0].origin.as_str(), back[0].username.as_str(), back[0].password.as_str()), ("https://a.test", "me, \"я\"", "p\"w,\n1"));
    }

    #[test]
    fn plain_http_is_not_filled_by_itself() {
        for ok in ["https://bank.test", "http://localhost:8080", "http://127.0.0.1", "http://192.168.1.1", "http://router.local"] {
            assert!(safe_without_click(ok), "{ok}");
        }
        for no in ["http://bank.test", "http://8.8.8.8", "http://192.168.1.1.evil.test"] {
            assert!(!safe_without_click(no), "{no}");
        }
    }

    #[test]
    fn google_name_with_and_without_domain_is_one_account() {
        let google = "https://accounts.google.com";
        assert!(same_account(google, "Name", "name@gmail.com"));
        assert!(!same_account(google, "name@work.com", "name"));
        assert!(!same_account("https://a.com", "name", "name@gmail.com"));
    }

    #[test]
    fn second_password_keeps_the_account_name() {
        assert_eq!(account_name("me (второй пароль)"), "me");
        assert_eq!(account_name("me (второй пароль 2)"), "me");
        assert_eq!(account_name("me (work)"), "me (work)");
    }

    #[test]
    fn origin_is_exact() {
        let o = |s| origin(s).unwrap();
        assert_eq!(o("https://Example.COM:443/login?a=1"), "https://example.com");
        assert_eq!(o("http://a.test:8080/x"), "http://a.test:8080");
        assert_eq!(o("https://user:pw@a.test/"), "https://a.test");
        assert_eq!(o("https://[::1]:8443/"), "https://[::1]:8443");
        assert_eq!(o("https://bank.test\\@evil.test/"), "https://bank.test");
        assert_eq!(o("https://Пример.укр/вход"), "https://xn--e1afmkfd.xn--j1amh");
        assert!(origin("android://hash@com.app/").is_none());
        assert!(origin("file:///c:/x").is_none());
    }

    #[test]
    fn foreign_sites_do_not_fit() {
        assert!(fits("https://bank.test", "https://bank.test"));
        assert!(fits("http://bank.test", "https://bank.test"));
        for page in ["http://bank.test", "https://evil.test", "https://login.bank.test", "https://bank.test.evil.test", "https://bank.test:8443"] {
            assert!(!fits("https://bank.test", page), "{page}");
        }
        assert!(!fits("https://www.bank.test", "https://bank.test"));
    }

    #[test]
    fn neighbour_addresses_of_one_site() {
        assert!(related("https://www.olx.ua", "https://login.olx.ua"));
        assert!(related("http://olx.ua", "https://www.olx.ua"));
        assert!(related("https://a.shop.com.ua", "https://shop.com.ua"));
        for (saved, page) in [
            ("https://www.olx.ua", "https://www.olx.ua"),
            ("https://ua.login.olx.com", "https://login.olx.ua"),
            ("https://www.olx.ua", "http://login.olx.ua"),
            ("https://a.github.io", "https://b.github.io"),
            ("https://accounts.google.com", "https://sites.google.com"),
            ("https://accounts.google.com", "https://www.google.com"),
            ("https://one.com.ua", "https://two.com.ua"),
            ("https://192.168.1.1", "https://10.0.1.1"),
            ("https://www.bank.test:8443", "https://bank.test"),
        ] {
            assert!(!related(saved, page), "{saved} {page}");
        }
    }

    #[test]
    fn chrome_and_firefox_exports() {
        let chrome = "\u{feff}name,url,username,password,note\r\nsite,https://a.test/login,me,\"p,\"\"q\"\"\nr\",\r\napp,android://x@y/,me,1,\r\nempty,https://b.test/,me,,\r\n";
        let (list, skipped) = parse_csv(chrome).unwrap();
        assert_eq!(list, [Imported { origin: "https://a.test".into(), username: "me".into(), password: "p,\"q\"\nr".into() }]);
        assert_eq!(skipped, 2);
        let firefox = "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\"\n\"http://c.test\",\"\",\"s3\",\"\",\"\",\"{1}\"\n";
        assert_eq!(parse_csv(firefox).unwrap().0[0].origin, "http://c.test");
        assert!(parse_csv("a,b\n1,2\n").is_none());
    }
}
