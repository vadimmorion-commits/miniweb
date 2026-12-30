//! Вид: цветовые темы и порядок кнопок. Тема — только данные: цвета и скругление, без скриптов и адресов.
use serde_json::Value;

/// Цвета в том порядке, в каком их знают стили интерфейса.
pub const COLORS: [&str; 7] = ["frame", "surface", "field", "border", "text", "warning", "danger"];
pub const FRAME: usize = 0;
pub const SURFACE: usize = 1;
const TEXT: usize = 4;
const WARNING: usize = 5;
const DANGER: usize = 6;
const THEME_LIMIT: usize = 16 * 1024;

pub type Rgb = [u8; 3];

#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub name: String,
    pub light: [Rgb; 7],
    pub dark: [Rgb; 7],
    pub radius: u8,
}

const fn rgb(v: u32) -> Rgb {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

const fn row(v: [u32; 7]) -> [Rgb; 7] {
    [rgb(v[0]), rgb(v[1]), rgb(v[2]), rgb(v[3]), rgb(v[4]), rgb(v[5]), rgb(v[6])]
}

/// Ключ, имя, светлые, тёмные, скругление. Первая — обычная.
type Preset = (&'static str, &'static str, [u32; 7], [u32; 7], u8);

pub const PRESETS: [Preset; 4] = [
    ("standard", "Обычная", [0xdfe1e5, 0xf6f7f9, 0xffffff, 0xc9ccd1, 0x1c1c1e, 0x8a4b00, 0xa00000], [0x1e1f22, 0x2b2d31, 0x1e1f22, 0x4a4d53, 0xe6e6e8, 0xffb454, 0xff7b72], 8),
    ("warm", "Тёплая", [0xe8ddcf, 0xf8f3ea, 0xfffdf8, 0xd5c6b0, 0x2b2118, 0x7a4300, 0x9c1c00], [0x231d17, 0x302820, 0x221c16, 0x574a3b, 0xefe4d4, 0xffb454, 0xff8a70], 10),
    ("forest", "Лесная", [0xd5e2d7, 0xf0f6f1, 0xffffff, 0xb7cbbb, 0x14241a, 0x7d4a00, 0x9e1010], [0x161f19, 0x222e26, 0x161f19, 0x41574a, 0xdfeee3, 0xf2c14e, 0xff857a], 6),
    ("contrast", "Контрастная", [0xffffff, 0xffffff, 0xffffff, 0x000000, 0x000000, 0x6b3a00, 0x8b0000], [0x000000, 0x000000, 0x000000, 0xffffff, 0xffffff, 0xffd060, 0xff9a90], 2),
];

pub fn preset(key: &str) -> Palette {
    let p = PRESETS.iter().find(|p| p.0 == key).unwrap_or(&PRESETS[0]);
    Palette { name: p.1.to_string(), light: row(p.2), dark: row(p.3), radius: p.4 }
}

/// Отношение яркостей по WCAG: от 1 до 21.
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let luminance = |c: Rgb| {
        let [r, g, b] = c.map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Что не читается. `None` — всё в порядке.
fn unreadable(colors: &[Rgb; 7]) -> Option<String> {
    let surfaces = [FRAME, SURFACE, 2];
    let pairs = surfaces.iter().map(|&b| (TEXT, b)).chain([(WARNING, SURFACE), (DANGER, SURFACE)]);
    pairs.filter(|&(f, b)| contrast(colors[f], colors[b]) < 4.5).map(|(f, b)| format!("{} на {}", COLORS[f], COLORS[b])).next()
}

fn color(v: &Value) -> Option<Rgb> {
    let hex = v.as_str()?.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    Some(rgb(u32::from_str_radix(hex, 16).ok()?))
}

/// Пакет темы: `{"name": "...", "radius": 8, "light": {"frame": "#rrggbb", …}, "dark": {…}}`.
/// Берутся только перечисленные поля; нечитаемая тема не принимается.
pub fn parse_theme(json: &str) -> Result<Palette, String> {
    let v: Value = serde_json::from_str(Some(json).filter(|j| j.len() <= THEME_LIMIT).ok_or("Файл слишком большой")?).map_err(|_| "Это не файл темы")?;
    let name: String = v["name"].as_str().unwrap_or("").trim().chars().filter(|c| !c.is_control()).take(40).collect();
    if name.is_empty() {
        return Err("В теме нет названия".into());
    }
    let side = |key: &str| -> Result<[Rgb; 7], String> {
        let mut out = [[0; 3]; 7];
        for (slot, id) in out.iter_mut().zip(COLORS) {
            *slot = color(&v[key][id]).ok_or_else(|| format!("Нет цвета {key}.{id} вида #rrggbb"))?;
        }
        match unreadable(&out) {
            Some(pair) => Err(format!("Плохо читается ({key}): {pair}")),
            None => Ok(out),
        }
    };
    let radius = v["radius"].as_u64().unwrap_or(8).min(16) as u8;
    Ok(Palette { name, light: side("light")?, dark: side("dark")?, radius })
}

/// Стили темы. Составляются только из проверенных чисел.
pub fn css(p: &Palette) -> String {
    let vars = |colors: &[Rgb; 7]| COLORS.iter().zip(colors).map(|(id, [r, g, b])| format!("--{id}:#{r:02x}{g:02x}{b:02x};")).collect::<String>();
    format!(":root{{{}--radius:{}px}}@media (prefers-color-scheme:dark){{:root{{{}}}}}", vars(&p.light), p.radius, vars(&p.dark))
}

/// Кнопки панели в обычном порядке. Адресную строку и настройки убрать нельзя.
pub const TOOLS: [(&str, &str); 16] = [
    ("back", "Назад"),
    ("forward", "Вперёд"),
    ("reload", "Обновить"),
    ("hard", "Обновить начисто"),
    ("address", "Адресная строка"),
    ("star", "В избранное"),
    ("pin", "В быстрый доступ"),
    ("shield", "Блокировщик"),
    ("search", "Поиск везде"),
    ("overview", "Обзор вкладок"),
    ("split", "Параллельный просмотр"),
    ("bookmarks", "Избранное"),
    ("history", "История"),
    ("downloads", "Загрузки"),
    ("devtools", "Инструменты разработчика"),
    ("settings", "Настройки"),
];
const KEPT: [&str; 2] = ["address", "settings"];

/// Порядок и видимость из записи вида «back,-forward,…». Незнакомое пропускается,
/// не названное (например, появившееся в новой версии) добавляется на своё обычное место.
pub fn toolbar(saved: &str) -> Vec<(&'static str, bool)> {
    let mut out: Vec<(&'static str, bool)> = Vec::new();
    for item in saved.split(',') {
        let (id, shown) = item.strip_prefix('-').map_or((item, true), |id| (id, false));
        if let Some(&(id, _)) = TOOLS.iter().find(|t| t.0 == id) {
            if !out.iter().any(|o| o.0 == id) {
                out.push((id, shown || KEPT.contains(&id)));
            }
        }
    }
    for (i, &(id, _)) in TOOLS.iter().enumerate() {
        if !out.iter().any(|o| o.0 == id) {
            // После ближайшего из тех, что стоят перед ней по умолчанию.
            let at = TOOLS[..i].iter().rev().find_map(|p| out.iter().position(|o| o.0 == p.0)).map_or(0, |p| p + 1);
            out.insert(at, (id, true));
        }
    }
    out
}

pub fn toolbar_text(list: &[(&str, bool)]) -> String {
    list.iter().map(|(id, shown)| format!("{}{id}", if *shown { "" } else { "-" })).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_readable() {
        for (key, ..) in PRESETS {
            let p = preset(key);
            assert_eq!((unreadable(&p.light), unreadable(&p.dark)), (None, None), "{key}");
        }
    }

    #[test]
    fn theme_pack_is_checked() {
        let side = |text: &str| format!(r##"{{"frame":"#ffffff","surface":"#ffffff","field":"#ffffff","border":"#000000","text":"{text}","warning":"#6b3a00","danger":"#8b0000"}}"##);
        let theme = |name: &str, light: &str| format!(r##"{{"name":"{name}","radius":99,"light":{light},"dark":{light},"script":"alert(1)"}}"##);
        let ok = parse_theme(&theme("Моя", &side("#000000"))).unwrap();
        assert_eq!((ok.name.as_str(), ok.radius), ("Моя", 16));
        assert!(parse_theme(&theme("Бледная", &side("#dddddd"))).unwrap_err().contains("Плохо читается"));
        assert!(parse_theme(&theme("Чужая", &side("red;}body{background:url(x)"))).is_err());
        assert!(parse_theme(&theme("", &side("#000000"))).is_err());
        assert!(parse_theme("<html>").is_err());
        assert!(!css(&ok).contains("url"));
    }

    #[test]
    fn toolbar_keeps_essentials_and_new_buttons() {
        assert_eq!(toolbar_text(&toolbar("")), "back,forward,reload,hard,address,star,pin,shield,search,overview,split,bookmarks,history,downloads,devtools,settings");
        let saved = toolbar("settings,-settings,-address,-back,zzz,search,reload");
        let text = toolbar_text(&saved);
        assert!(text.starts_with("settings,address,star,pin,shield,-back,forward"), "{text}");
        assert_eq!(saved.len(), TOOLS.len());
        assert_eq!(toolbar(&text), saved);
    }
}
