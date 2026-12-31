//! Параллельный просмотр: где какая страница, меню и команды. Сами правила — в `tabs`.
use miniweb_core::settings::Touch;
use crate::app::App;
use miniweb_core::tabs::{cells, TabId, SPLIT_LIMIT};
use serde_json::{json, Value};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{AppendMenuW, CreatePopupMenu, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING};

/// Поля части в CSS-пикселях: в них панель рисует рамку, а два соседних поля — это граница, за которую тянут.
const PAD: i32 = 3;
/// И заголовок над страницей: название, «рядом / друг под другом», «убрать».
const HEAD: i32 = 24;
/// Пунктов «добавить вкладку» в меню: столько плюс номер вкладки.
const ADD: usize = 1000;

impl App {
    /// Вкладка, чья страница просит весь экран, из тех, что на экране.
    pub(crate) fn full(&self) -> Option<TabId> {
        self.tabs.shown().into_iter().find(|&id| self.fullscreen_wanted(id))
    }

    /// Что на экране: вкладка, её часть (вместе с рамкой) и место страницы, в пикселях окна.
    /// Без параллельного просмотра и на весь экран — одна вкладка без рамки.
    pub(crate) fn panes(&self) -> Vec<(TabId, RECT, RECT)> {
        let rest = self.areas().1;
        let shown = self.tabs.shown();
        let full = self.full();
        let split = self.tabs.split_of(self.tabs.active()).filter(|_| full.is_none());
        let Some(split) = split else {
            return vec![(full.unwrap_or(self.tabs.active()), rest, rest)];
        };
        let dpi = unsafe { GetDpiForWindow(self.main) }.max(96) as i32;
        // Под палец заголовок части выше. В узком окне части только друг под другом.
        let head = if self.settings.touch == Touch::On { 32 } else { HEAD };
        let (pad, head) = (PAD * dpi / 96, head * dpi / 96);
        let places = cells(shown.len(), split.stacked || self.narrow, &split.cuts, rest.right - rest.left, rest.bottom - rest.top);
        shown
            .into_iter()
            .zip(places)
            .map(|(id, (x, y, w, h))| {
                let cell = RECT { left: rest.left + x, top: rest.top + y, right: rest.left + x + w, bottom: rest.top + y + h };
                let left = (cell.left + pad).min(cell.right);
                let top = (cell.top + pad + head).min(cell.bottom);
                let page = RECT { left, top, right: (cell.right - pad).max(left), bottom: (cell.bottom - pad).max(top) };
                (id, cell, page)
            })
            .collect()
    }

    /// Место страницы вкладки, если она на экране.
    pub(crate) fn place_of(&self, id: TabId) -> Option<RECT> {
        self.panes().into_iter().find(|p| p.0 == id).map(|p| p.2)
    }

    /// Для панели: части в CSS-пикселях от угла места для страницы. `null` — экран не поделён.
    pub(crate) fn split_state(&self) -> Value {
        let panes = self.panes();
        let Some(split) = self.tabs.split_of(self.tabs.active()).filter(|_| panes.len() > 1) else { return Value::Null };
        let rest = self.areas().1;
        let scale = f64::from(unsafe { GetDpiForWindow(self.main) }.max(96)) / 96.0;
        let css = |v: i32| f64::from(v) / scale;
        let list: Vec<Value> = panes
            .iter()
            .map(|(id, c, _)| {
                json!({ "id": id, "x": css(c.left - rest.left), "y": css(c.top - rest.top), "w": css(c.right - c.left), "h": css(c.bottom - c.top), "loaded": self.has_view(*id) })
            })
            .collect();
        json!({ "stacked": split.stacked || self.narrow, "panes": list })
    }

    /// Ставит вкладку рядом с активной; саму себя активная получает в пару новой пустой вкладкой.
    pub(crate) fn split_add(&mut self, id: TabId) {
        let active = self.tabs.active();
        if self.tabs.split_of(active).is_some_and(|s| s.tabs.len() >= SPLIT_LIMIT) {
            return self.flash("На одном экране не больше четырёх вкладок");
        }
        if id == active {
            return self.split_new();
        }
        if self.tabs.join(active, id) {
            self.switched();
        }
    }

    /// Новая пустая часть: в ней выбирают сайт.
    pub(crate) fn split_new(&mut self) {
        let active = self.tabs.active();
        if self.tabs.split_of(active).is_some_and(|s| s.tabs.len() >= SPLIT_LIMIT) {
            return self.flash("На одном экране не больше четырёх вкладок");
        }
        self.leave_active();
        let private = self.tabs.is_private(active);
        // Встаёт в ряду вкладок сразу за последней из показанных.
        let after = self.tabs.shown().into_iter().max_by_key(|&t| self.tabs.index(t));
        let id = if private { self.tabs.open_private("", after, false) } else { self.tabs.open("", after, false) };
        self.tabs.join(active, id);
        self.tabs.activate(id);
        self.switched();
    }

    pub(crate) fn split_command(&mut self, id: TabId, v: &Value) {
        match v["action"].as_str().unwrap_or("") {
            "add" => self.split_add(id),
            "new" => self.split_new(),
            "remove" => {
                if self.tabs.unsplit(id) {
                    self.switched();
                }
            }
            "end" => {
                self.tabs.end_split(self.tabs.current());
                self.switched();
            }
            "stack" => {
                if self.tabs.stack(v["on"].as_bool().unwrap_or(false)) {
                    (self.session_changed, self.ui_changed) = (true, true);
                    self.layout();
                }
            }
            "cut" => {
                let (index, to) = (v["index"].as_u64().unwrap_or(0) as usize, v["to"].as_f64().unwrap_or(500.0));
                if self.tabs.cut(index, to.clamp(0.0, 1000.0).round() as u16) {
                    (self.session_changed, self.ui_changed) = (true, true);
                    self.layout();
                }
            }
            "menu" => self.split_menu(),
            _ => {}
        }
    }

    /// Меню кнопки «Параллельный просмотр»: всё выбирается, набирать нечего.
    pub(crate) fn split_menu(&mut self) {
        // Скрытому окну проверок меню показывать негде.
        if self.hidden {
            return;
        }
        let active = self.tabs.active();
        let shown = self.tabs.shown();
        let split = self.tabs.split_of(active).map(|s| (s.stacked, s.tabs.len()));
        let others: Vec<(TabId, String)> = self
            .tabs
            .visible()
            .filter(|t| !shown.contains(&t.id))
            .take(30)
            .map(|t| {
                let name = if t.title.is_empty() { if t.url.is_empty() { "Новая вкладка" } else { &t.url } } else { &t.title };
                let mut name: String = name.chars().take(60).collect();
                if t.private {
                    name.push_str(" (приватная)");
                }
                (t.id, name.replace('&', "&&"))
            })
            .collect();
        let chosen = unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let room = shown.len() < SPLIT_LIMIT;
            if room {
                let _ = AppendMenuW(menu, MF_STRING, 1, w!("Новая вкладка рядом"));
                if !others.is_empty() {
                    if let Ok(add) = CreatePopupMenu() {
                        for (id, name) in &others {
                            let text = HSTRING::from(name.as_str());
                            let _ = AppendMenuW(add, MF_STRING, ADD + *id as usize, PCWSTR(text.as_ptr()));
                        }
                        let _ = AppendMenuW(menu, MF_POPUP, add.0 as usize, w!("Показать рядом вкладку"));
                    }
                }
            }
            if let Some((stacked, count)) = split {
                let mark = |on: bool| if on { MF_CHECKED } else { MF_STRING };
                if count < SPLIT_LIMIT {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                    let _ = AppendMenuW(menu, mark(!stacked), 2, w!("Расположить рядом"));
                    let _ = AppendMenuW(menu, mark(stacked), 3, w!("Расположить друг под другом"));
                }
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                let _ = AppendMenuW(menu, MF_STRING, 4, w!("Убрать выделенную часть"));
                let _ = AppendMenuW(menu, MF_STRING, 5, w!("Закончить параллельный просмотр"));
            }
            self.popup(menu)
        };
        let action = match chosen {
            1 => json!({ "action": "new" }),
            2 | 3 => json!({ "action": "stack", "on": chosen == 3 }),
            4 => json!({ "action": "remove" }),
            5 => json!({ "action": "end" }),
            n if n > ADD => return self.split_add((n - ADD) as TabId),
            _ => return,
        };
        self.split_command(active, &action);
    }
}
