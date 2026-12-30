//! Импорт избранного из HTML-файла, который выгружают Chrome, Edge и Firefox.

#[derive(Debug, PartialEq)]
pub struct Imported {
    pub url: String,
    pub title: String,
    /// Путь папок через «/»; пусто — без папки.
    pub folder: String,
    /// Метки через запятую.
    pub tags: String,
}

/// Метки в одном виде: через «, », без пустых и повторов (большие и маленькие буквы не различаются).
pub fn tidy_tags(tags: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for tag in tags.split(',') {
        let tag: String = tag.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
        if !tag.is_empty() && !out.iter().any(|t| t.to_lowercase() == tag.to_lowercase()) {
            out.push(tag);
        }
    }
    out.join(", ")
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
    // Пробел впереди: `tags=` бывает и внутри самой ссылки.
    let at = tag.to_ascii_lowercase().find(&format!(" {name}=\""))? + name.len() + 3;
    tag[at..].split('"').next()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// HTML, который принимают Chrome, Edge и Firefox. `list` — по порядку папок.
pub fn export<'a>(list: impl IntoIterator<Item = (&'a str, &'a str, &'a str, &'a str)>) -> String {
    let mut sorted: Vec<(Vec<&str>, &str, &str, &str)> = list.into_iter().map(|(url, title, folder, tags)| (folder.split('/').filter(|p| !p.is_empty()).collect(), url, title, tags)).collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::from("<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n");
    let mut open: Vec<&str> = Vec::new();
    for (folder, url, title, tags) in &sorted {
        let common = open.iter().zip(folder).take_while(|(a, b)| a == b).count();
        for _ in common..open.len() {
            out.push_str("</DL><p>\n");
        }
        open.truncate(common);
        for name in &folder[common..] {
            out.push_str(&format!("<DT><H3>{}</H3>\n<DL><p>\n", escape(name)));
            open.push(name);
        }
        // Так метки пишет и читает Firefox.
        let tags = if tags.is_empty() { String::new() } else { format!(" TAGS=\"{}\"", escape(&tags.replace(", ", ","))) };
        out.push_str(&format!("<DT><A HREF=\"{}\"{tags}>{}</A>\n", escape(url), escape(title)));
    }
    for _ in 0..=open.len() {
        out.push_str("</DL><p>\n");
    }
    out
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
                    let tags = tidy_tags(&attribute(tag, "tags").map(unescape).unwrap_or_default());
                    out.push(Imported { url, title: unescape(text), folder: path.join("/"), tags });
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
    fn exported_file_reads_back() {
        let list = [("https://b.test/?a=1&b=2", "Б <2>", "x/y", "раз, два"), ("https://a.test/", "А", "", ""), ("https://c.test/", "В", "x", "<\"три\">")];
        let back = parse(&export(list));
        let got: Vec<(&str, &str, &str, &str)> = back.iter().map(|i| (i.url.as_str(), i.title.as_str(), i.folder.as_str(), i.tags.as_str())).collect();
        assert_eq!(got, [list[1], list[2], list[0]]);
    }

    #[test]
    fn tags_inside_the_address_are_not_tags() {
        let got = parse(r#"<DL><p><DT><A HREF="https://a.test/?tags=" ADD_DATE="1">А</A></DL>"#);
        assert_eq!((got[0].url.as_str(), got[0].tags.as_str()), ("https://a.test/?tags=", ""));
    }

    #[test]
    fn folders_entities_and_unsafe_links() {
        let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1><H1>Bookmarks</H1><DL><p>
            <DT><H3>Работа</H3><DL><p>
              <DT><H3>A/B</H3><DL><p><DT><A HREF="https://a.test/?x=1&amp;y=2" ADD_DATE="1">Тест &lt;1&gt; &#39;q&#39;</A></DL><p>
              <DT><A HREF="javascript:alert(1)">злая</A>
            </DL><p>
            <DT><a href="http://b.test/">B</a>
        </DL>"#;
        let item = |url: &str, title: &str, folder: &str| Imported { url: url.into(), title: title.into(), folder: folder.into(), tags: String::new() };
        assert_eq!(parse(html), [item("https://a.test/?x=1&y=2", "Тест <1> 'q'", "Работа/A∕B"), item("http://b.test/", "B", "")]);
    }
}
