//! Импорт избранного из HTML-файла, который выгружают Chrome, Edge и Firefox.

#[derive(Debug, PartialEq)]
pub struct Imported {
    pub url: String,
    pub title: String,
    /// Путь папок через «/»; пусто — без папки.
    pub folder: String,
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let known = rest.find(';').filter(|&end| end <= 10).and_then(|end| {
            let c = match &rest[1..end] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                n => char::from_u32(match n.strip_prefix("#x") {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => n.strip_prefix('#')?.parse().ok()?,
                })?,
            };
            Some((c, end))
        });
        let (c, skip) = known.map_or(('&', 1), |(c, end)| (c, end + 1));
        out.push(c);
        rest = &rest[skip..];
    }
    out.push_str(rest);
    out.trim().to_string()
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let at = tag.to_ascii_lowercase().find(&format!("{name}=\""))? + name.len() + 2;
    tag[at..].split('"').next()
}

pub fn parse(html: &str) -> Vec<Imported> {
    let mut out = Vec::new();
    let mut folders: Vec<String> = Vec::new();
    let mut heading = String::new();
    let mut parts = html.split('<');
    parts.next();
    for part in parts {
        let Some((tag, text)) = part.split_once('>') else { continue };
        let name = tag.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
        match name.as_str() {
            "h3" => heading = unescape(text).replace('/', "∕"),
            "dl" => folders.push(std::mem::take(&mut heading)),
            "/dl" => {
                folders.pop();
            }
            "a" => {
                let url = attribute(tag, "href").map(unescape).unwrap_or_default();
                if url.starts_with("https://") || url.starts_with("http://") {
                    let path: Vec<&str> = folders.iter().filter(|f| !f.is_empty()).map(String::as_str).collect();
                    out.push(Imported { url, title: unescape(text), folder: path.join("/") });
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_entities_and_unsafe_links() {
        let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1><H1>Bookmarks</H1><DL><p>
            <DT><H3>Работа</H3><DL><p>
              <DT><H3>A/B</H3><DL><p><DT><A HREF="https://a.test/?x=1&amp;y=2" ADD_DATE="1">Тест &lt;1&gt; &#39;q&#39;</A></DL><p>
              <DT><A HREF="javascript:alert(1)">злая</A>
            </DL><p>
            <DT><a href="http://b.test/">B</a>
        </DL>"#;
        let item = |url: &str, title: &str, folder: &str| Imported { url: url.into(), title: title.into(), folder: folder.into() };
        assert_eq!(parse(html), [item("https://a.test/?x=1&y=2", "Тест <1> 'q'", "Работа/A∕B"), item("http://b.test/", "B", "")]);
    }
}
