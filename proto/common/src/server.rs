//! Крошечный локальный сервер: стартовая страница (замер запуска) и файл для проверки загрузки.
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};

pub fn start() -> std::io::Result<(u16, Receiver<()>)> {
    let l = TcpListener::bind("127.0.0.1:0")?;
    let port = l.local_addr()?.port();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut s = s;
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("/");
                let path = path.split('?').next().unwrap_or("/");
                if let Some((kind, body)) = asset(path) {
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = s.write_all(&body);
                    return;
                }
                let (headers, body) = match path {
                    "/loaded" => {
                        let _ = tx.send(());
                        ("Content-Type: text/plain", "ok")
                    }
                    "/file" => ("Content-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"test.bin\"", "download-ok"),
                    _ => ("Content-Type: text/html; charset=utf-8", "<!doctype html><title>start</title><h1>start</h1><script>onload=()=>fetch('/loaded')</script>"),
                };
                let _ = write!(s, "HTTP/1.1 200 OK\r\n{headers}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    Ok((port, rx))
}

/// Тестовые страницы из проекта Gunwale (MIT) и картинки к ним, как в его замере.
fn asset(path: &str) -> Option<(&'static str, Vec<u8>)> {
    macro_rules! page {
        ($kind:literal, $file:literal) => {
            Some(($kind, include_bytes!(concat!("../../pages/", $file)).to_vec()))
        };
    }
    match path {
        "/tab1.html" => page!("text/html; charset=utf-8", "tab1.html"),
        "/tab2.html" => page!("text/html; charset=utf-8", "tab2.html"),
        "/tab3.html" => page!("text/html; charset=utf-8", "tab3.html"),
        "/tab4.html" => page!("text/html; charset=utf-8", "tab4.html"),
        "/tab5.html" => page!("text/html; charset=utf-8", "tab5.html"),
        "/site.css" => page!("text/css", "site.css"),
        "/app.js" => page!("text/javascript", "app.js"),
        "/report.js" => page!("text/javascript", "report.js"),
        p if p.starts_with("/img/") => {
            let hue = p.bytes().map(u32::from).sum::<u32>() % 360;
            let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='640' height='280'><rect width='100%' height='100%' fill='hsl({hue},40%,70%)'/></svg>");
            Some(("image/svg+xml", svg.into_bytes()))
        }
        _ => None,
    }
}
