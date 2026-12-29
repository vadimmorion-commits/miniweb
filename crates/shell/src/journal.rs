//! Технический журнал: ошибки и сбои вкладок в `miniweb.log` рядом с данными. Адресов и паролей здесь
//! не бывает: пишем только то, что сломалось. Размер ограничен, прежняя часть лежит в `miniweb.log.old`.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows::Win32::System::SystemInformation::GetLocalTime;

const LIMIT: u64 = 128 * 1024;

static FILE: OnceLock<PathBuf> = OnceLock::new();

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("miniweb.log")
}

/// Вызывается один раз при запуске. Паника тоже попадает в журнал: программа после неё закрывается.
pub fn start(data_dir: &Path) {
    let _ = FILE.set(path(data_dir));
    std::panic::set_hook(Box::new(|info| {
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        note(&format!("Авария программы в {place}"));
    }));
}

pub fn note(text: &str) {
    let Some(file) = FILE.get() else { return };
    if std::fs::metadata(file).is_ok_and(|m| m.len() >= LIMIT) {
        let _ = std::fs::rename(file, file.with_extension("log.old"));
    }
    let t = unsafe { GetLocalTime() };
    if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(out, "{}-{:02}-{:02} {:02}:{:02}:{:02} {} {text}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, env!("CARGO_PKG_VERSION"));
    }
}
