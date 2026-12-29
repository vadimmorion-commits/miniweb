//! Разбор выпуска на GitHub и проверка скачанного. Сеть и замена файла — в оболочке.
use serde_json::Value;

/// Имя файла программы среди файлов выпуска.
pub const ASSET: &str = "miniweb.exe";
/// Меньше программа не бывает: это страница ошибки или обрывок.
const SMALLEST: u64 = 200 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub size: u64,
    /// SHA-256 файла, который сообщает GitHub.
    pub sha256: String,
    /// Первые строки описания.
    pub notes: String,
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let version = version.trim().trim_start_matches(['v', 'V']);
    let mut parts = version.split(['-', '+']).next()?.split('.');
    let mut out = [parts.next()?.parse().ok()?, 0, 0];
    for n in &mut out[1..] {
        *n = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    }
    Some(out)
}

pub fn newer(latest: &str, current: &str) -> bool {
    matches!((numbers(latest), numbers(current)), (Some(l), Some(c)) if l > c)
}

/// Ответ `releases/latest`. `Ok(None)` — ставить нечего. `from` — откуда можно брать файл.
pub fn release(json: &str, current: &str, from: &str) -> Result<Option<Release>, &'static str> {
    let answer: Value = serde_json::from_str(json).map_err(|_| "GitHub ответил непонятно")?;
    let tag = answer["tag_name"].as_str().ok_or("GitHub ответил непонятно")?;
    if !newer(tag, current) {
        return Ok(None);
    }
    let Some(asset) = answer["assets"].as_array().and_then(|all| all.iter().find(|a| a["name"] == ASSET)) else {
        return Err("в новой версии нет файла программы");
    };
    let url = asset["browser_download_url"].as_str().filter(|u| u.starts_with(from)).ok_or("файл новой версии лежит не там")?;
    let sha256 = asset["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        // Без отпечатка проверить файл нечем: не ставим.
        .ok_or("у новой версии нет отпечатка файла")?;
    let notes = answer["body"].as_str().unwrap_or("").lines().map(|l| l.trim().trim_start_matches(['#', '-', '*', ' '])).filter(|l| !l.is_empty()).take(4).collect::<Vec<_>>().join("\n");
    Ok(Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        url: url.to_string(),
        size: asset["size"].as_u64().unwrap_or(0),
        sha256: sha256.to_ascii_lowercase(),
        notes,
    }))
}

/// Оборванная или чужая загрузка не должна заменить работающую программу.
pub fn verify(release: &Release, data: &[u8], sha256: &str) -> Result<(), &'static str> {
    if data.len() as u64 != release.size || release.size < SMALLEST {
        return Err("файл скачался не целиком");
    }
    if !data.starts_with(b"MZ") {
        return Err("скачалась не программа");
    }
    if sha256 != release.sha256 {
        return Err("отпечаток файла не совпадает");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer("v1.2.0", "1.1.9"));
        assert!(newer("1.10", "1.9.9"));
        assert!(!newer("v0.1.0", "0.1.0"));
        assert!(!newer("0.0.9", "0.1.0"));
        assert!(!newer("мусор", "0.1.0"));
    }

    fn answer(digest: &str, url: &str) -> String {
        serde_json::json!({ "tag_name": "v2.0.0", "body": "## Новое\n\n- первое\n", "assets": [
            { "name": "miniweb.exe", "size": 300_000, "digest": digest, "browser_download_url": url }
        ] })
        .to_string()
    }

    #[test]
    fn releases_and_files() {
        let hash = "a".repeat(64);
        let good = answer(&format!("sha256:{}", hash.to_uppercase()), "https://x/dl/miniweb.exe");
        let found = release(&good, "1.0.0", "https://x/dl/").unwrap().unwrap();
        assert_eq!((found.version.as_str(), found.notes.as_str()), ("2.0.0", "Новое\nпервое"));
        assert_eq!(release(&good, "2.0.0", "https://x/dl/"), Ok(None));
        assert!(release(&good, "1.0.0", "https://y/").is_err());
        assert!(release(&answer("", "https://x/dl/miniweb.exe"), "1.0.0", "https://x/").is_err());
        assert!(release(r#"{"message":"Not Found"}"#, "1.0.0", "https://x/").is_err());

        let mut file = vec![0; 300_000];
        file[..2].copy_from_slice(b"MZ");
        assert!(verify(&found, &file, &hash).is_ok());
        assert!(verify(&found, &file[1..], &hash).is_err());
        assert!(verify(&found, &file, &"b".repeat(64)).is_err());
        file[0] = b'<';
        assert!(verify(&found, &file, &hash).is_err());
    }
}
