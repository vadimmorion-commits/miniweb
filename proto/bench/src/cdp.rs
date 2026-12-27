//! Управление вкладками Edge/Chrome по протоколу отладки (только 127.0.0.1, временный профиль).
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};
use tungstenite::{client, Message};

const LIMIT: Duration = Duration::from_secs(30);

fn http(port: u16, method: &str, path: &str) -> Option<Value> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(LIMIT)).ok()?;
    write!(s, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\n\r\n").ok()?;
    let mut r = BufReader::new(s);
    let mut len = 0;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 || line == "\r\n" {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

/// Переходит по адресу в вкладке и ждёт события load.
fn load(port: u16, ws_url: &str, url: &str, shown: &dyn Fn()) -> Option<()> {
    let stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream.set_read_timeout(Some(LIMIT)).ok()?;
    let (mut ws, _) = client(ws_url, stream).ok()?;
    for (id, method, params) in [(1, "Page.enable", json!({})), (2, "Page.bringToFront", json!({})), (3, "Page.navigate", json!({ "url": url }))] {
        ws.send(Message::Text(json!({ "id": id, "method": method, "params": params }).to_string())).ok()?;
    }
    shown();
    let end = Instant::now() + LIMIT;
    while Instant::now() < end {
        if let Message::Text(t) = ws.read().ok()? {
            let v: Value = serde_json::from_str(&t).ok()?;
            if v["method"] == "Page.loadEventFired" {
                return Some(());
            }
        }
    }
    None
}

/// Открывает адреса по очереди, в конце показывает первую вкладку. Возвращает, сколько загрузилось.
pub fn open_tabs(profile: &Path, urls: &[&str], after_show: impl Fn()) -> usize {
    let end = Instant::now() + LIMIT;
    let (port, first) = loop {
        let port: Option<u16> = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok().and_then(|s| s.lines().next()?.parse().ok());
        let page = port.and_then(|p| {
            let list = http(p, "GET", "/json/list")?;
            list.as_array()?.iter().find(|t| t["type"] == "page" && t["url"] == "about:blank").cloned().map(|t| (p, t))
        });
        match page {
            Some(found) => break found,
            None if Instant::now() > end => return 0,
            None => std::thread::sleep(Duration::from_millis(200)),
        }
    };
    // Приветственные вкладки нового профиля закрываем, чтобы сравнивать те же страницы.
    for t in http(port, "GET", "/json/list").as_ref().and_then(Value::as_array).into_iter().flatten() {
        if t["type"] == "page" && t["id"] != first["id"] {
            let _ = http(port, "GET", &format!("/json/close/{}", t["id"].as_str().unwrap_or("")));
        }
    }
    let mut loaded = 0;
    for (i, url) in urls.iter().enumerate() {
        let tab = if i == 0 { Some(first.clone()) } else { http(port, "PUT", "/json/new?about:blank") };
        let Some(ws) = tab.as_ref().and_then(|t| t["webSocketDebuggerUrl"].as_str()) else { continue };
        if load(port, ws, url, &after_show).is_some() {
            loaded += 1;
        }
    }
    let _ = http(port, "GET", &format!("/json/activate/{}", first["id"].as_str().unwrap_or("")));
    after_show();
    loaded
}
