//! Вид: цветовые темы и порядок кнопок. Тема — только данные: цвета и скругление, без скриптов и адресов.
use serde_json::Value;

/// Цвета в том порядке, в каком их знают стили интерфейса.
pub const COLORS: [&str; 7] = ["frame", "surface", "field", "border", "text", "warning", "danger"];
pub const FRAME: usize = 0;
pub const SURFACE: usize = 1;
pub const FIELD: usize = 2;
pub const TEXT: usize = 4;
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

/// Ключ, имя, светлые, тёмные, скругление. Первая — обычная. Цвета дизайнера, по четыре на стиль:
/// строгий, мягкий, собранный (порядок важен для списка в настройках).
type Preset = (&'static str, &'static str, [u32; 7], [u32; 7], u8);

pub const PRESETS: [Preset; 12] = [
    ("standard", "Графит", [0xdfe2e7, 0xf5f6f8, 0xffffff, 0xc3c8d0, 0x1c1e22, 0x8a4b00, 0xa01818], [0x1d1f23, 0x282b30, 0x1b1d21, 0x464b54, 0xe8eaee, 0xffb454, 0xff8078], 8),
    ("warm", "Бумага", [0xe5ddd0, 0xf6f1e8, 0xfffcf7, 0xcbbda8, 0x292017, 0x7a4300, 0x9c1c00], [0x221d17, 0x2f2720, 0x1f1a15, 0x55483a, 0xf0e5d6, 0xffb85c, 0xff8a73], 8),
    ("forest", "Хвоя", [0xd4e0d6, 0xeff5f0, 0xffffff, 0xb2c5b6, 0x15251b, 0x784800, 0x9c1414], [0x161f19, 0x222d26, 0x141c17, 0x3f5346, 0xe1efe5, 0xf2c14e, 0xff857a], 6),
    ("contrast", "Контраст", [0xffffff, 0xffffff, 0xffffff, 0x111111, 0x000000, 0x6b3a00, 0x8b0000], [0x000000, 0x0a0a0a, 0x000000, 0xe5e5e5, 0xffffff, 0xffd060, 0xff9a90], 2),
    ("mist", "Туман", [0xdce4ed, 0xf2f6fa, 0xffffff, 0xbcc9d8, 0x1a2533, 0x874c00, 0x9e1c28], [0x171d25, 0x222a35, 0x151b23, 0x3e4c5e, 0xe5edf7, 0xffbe66, 0xff8a92], 14),
    ("sand", "Песок", [0xe8dfd5, 0xf8f4ee, 0xfffdfa, 0xcfc0b0, 0x2b221a, 0x7e4600, 0x9a1d14], [0x231e19, 0x302922, 0x1e1915, 0x574a3e, 0xf3e8dc, 0xffc06b, 0xff9085], 14),
    ("sage", "Шалфей", [0xd7e2dd, 0xf0f6f3, 0xffffff, 0xb5c8c0, 0x162620, 0x7a4a00, 0x9c1c20], [0x151f1c, 0x202d29, 0x131c19, 0x3d524c, 0xe2f0eb, 0xf7c564, 0xff8b8e], 12),
    ("indigo", "Сумерки", [0xdfe2ec, 0xf3f4f9, 0xffffff, 0xc2c7d9, 0x1d2133, 0x824800, 0x9d1b32], [0x191b26, 0x242736, 0x151721, 0x444a63, 0xe6e9f5, 0xffbe61, 0xff8998], 14),
    ("ink", "Чертёж", [0xd9dfe6, 0xf4f6f8, 0xffffff, 0xaeb7c2, 0x141920, 0x804700, 0x991212], [0x14181e, 0x1f252d, 0x11151a, 0x3d4754, 0xe5ebf2, 0xf5b958, 0xff8078], 4),
    ("parchment", "Журнал", [0xe6dfd3, 0xf7f3eb, 0xfffefb, 0xbfb4a2, 0x221c15, 0x754100, 0x961a0e], [0x1e1a16, 0x2a241f, 0x191512, 0x4e4439, 0xede4d8, 0xfab960, 0xff8d7a], 2),
    ("mineral", "Сланец", [0xd6dfdc, 0xf1f5f4, 0xffffff, 0xaebdb8, 0x15211f, 0x764800, 0x991818], [0x151c1b, 0x202927, 0x121817, 0x3e4f4b, 0xe0ece9, 0xf2bf52, 0xff867e], 4),
    ("mono", "Монохром", [0xe6e6e6, 0xf7f7f7, 0xffffff, 0x8c8c8c, 0x111111, 0x6e3b00, 0x8f0000], [0x111111, 0x1d1d1d, 0x0c0c0c, 0x6b6b6b, 0xf5f5f5, 0xffc95c, 0xff9188], 0),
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
pub const TOOLS: [(&str, &str); 17] = [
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
    ("subs", "Подписки"),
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

/// Кнопки под «⋯» из записи «history,downloads». Обязательные и незнакомые туда не попадают.
pub fn extra(saved: &str) -> Vec<&'static str> {
    TOOLS.iter().map(|t| t.0).filter(|id| !KEPT.contains(id) && saved.split(',').any(|s| s == *id)).collect()
}

/// Куда деть кнопку: «bar» — на панель, «more» — под «⋯», «hidden» — не показывать.
pub fn place(list: &mut [(&'static str, bool)], extra_now: &mut Vec<&'static str>, id: &str, to: &str) -> bool {
    let Some(at) = list.iter().position(|t| t.0 == id) else { return false };
    if KEPT.contains(&id) || !["bar", "more", "hidden"].contains(&to) {
        return false;
    }
    let id = list[at].0;
    list[at].1 = to != "hidden";
    extra_now.retain(|e| *e != id);
    if to == "more" {
        extra_now.push(id);
    }
    true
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
        assert_eq!(toolbar_text(&toolbar("")), "back,forward,reload,hard,address,star,pin,shield,search,overview,split,bookmarks,history,downloads,subs,devtools,settings");
        let saved = toolbar("settings,-settings,-address,-back,zzz,search,reload");
        let text = toolbar_text(&saved);
        assert!(text.starts_with("settings,address,star,pin,shield,-back,forward"), "{text}");
        assert_eq!(saved.len(), TOOLS.len());
        assert_eq!(toolbar(&text), saved);
    }

    #[test]
    fn buttons_move_under_the_dots() {
        let mut list = toolbar("");
        let mut more = extra("history,address,zzz,settings");
        assert_eq!(more, ["history"]);
        assert!(place(&mut list, &mut more, "downloads", "more") && place(&mut list, &mut more, "history", "hidden"));
        assert_eq!(more, ["downloads"]);
        assert!(list.contains(&("history", false)) && list.contains(&("downloads", true)));
        assert!(place(&mut list, &mut more, "history", "bar") && list.contains(&("history", true)));
        assert!(!place(&mut list, &mut more, "settings", "more") && !place(&mut list, &mut more, "back", "куда-то") && !place(&mut list, &mut more, "zzz", "bar"));
    }
}
