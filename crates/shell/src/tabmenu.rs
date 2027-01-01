//! Меню вкладки по правой кнопке.
use crate::app::{App, Command, From};
use crate::menu;
use miniweb_core::address::host_of;
use miniweb_core::look;
use miniweb_core::tabs::{GroupId, TabId, GROUP_LIMIT};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use webview2_com::ExecuteScriptCompletedHandler;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, SetForegroundWindow, TrackPopupMenu, HMENU, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TRACK_POPUP_MENU_FLAGS,
};

/// Пункты по порядку: номер пункта меню — место здесь плюс один.
const ACTIONS: [&str; 12] = ["duplicate", "awake", "close", "others", "right", "reopen", "private", "pin", "split", "unsplit", "mute", "lock"];

/// Номера пунктов «в группу»: столько плюс номер группы.
const TO_GROUP: usize = 100;

unsafe fn append(menu: HMENU, id: usize, text: &str) {
    let text = HSTRING::from(text);
    let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(text.as_ptr()));
}

impl App {
    /// Показывает меню у мыши и возвращает номер выбранного пункта (0 — ничего).
    pub(crate) unsafe fn popup(&self, menu: HMENU) -> usize {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        self.popup_at(menu, p, TPM_RIGHTBUTTON)
    }

    unsafe fn popup_at(&self, menu: HMENU, p: POINT, how: TRACK_POPUP_MENU_FLAGS) -> usize {
        // Без этого меню не закрывается щелчком по странице: она — окно другого процесса.
        let _ = SetForegroundWindow(self.main);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | how, p.x, p.y, None, self.main, None).0;
        let _ = DestroyMenu(menu);
        chosen as usize
    }

    /// Список под кнопкой «⋯»: ложится поверх страницы и ничего не сдвигает. Что в нём и что делает
    /// пункт, знает панель: она присылает подписи и значки, а получает обратно номер.
    pub(crate) fn more_menu(&mut self, v: &Value) {
        // Скрытому окну проверок меню показывать негде.
        if self.hidden {
            return;
        }
        // Второе нажатие на «⋯»: меню оно уже закрыло, а дошедший следом щелчок открыл бы его снова.
        if self.more_closed.take().is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        let Some(items) = v["items"].as_array().filter(|i| !i.is_empty()) else { return };
        let dpi = unsafe { GetDpiForWindow(self.main) }.max(96);
        let at = |key: &str| (v[key].as_f64().unwrap_or(0.0) * f64::from(dpi) / 96.0).round() as i32;
        let mut p = POINT { x: at("x"), y: at("y") };
        let side = v["size"].as_i64().unwrap_or(0).clamp(0, 96) as i32;
        let rows = items
            .iter()
            .take(40)
            .map(|item| menu::Row {
                title: item["title"].as_str().unwrap_or("").chars().take(60).collect::<String>().encode_utf16().collect(),
                mask: item["icon"].as_array().map(|a| a.iter().map(|n| n.as_u64().unwrap_or(0).min(255) as u8).collect()).unwrap_or_default(),
                on: item["on"].as_bool().unwrap_or(false),
            })
            .collect();
        let off: Vec<bool> = items.iter().map(|i| i["off"].as_bool().unwrap_or(false)).collect();
        let dark = self.dark();
        let colors = if dark { &self.look.palette.dark } else { &self.look.palette.light };
        let theme = menu::Look { surface: colors[look::SURFACE], field: colors[look::FIELD], text: colors[look::TEXT], dark };
        let chosen = unsafe {
            let _ = ClientToScreen(self.ui_host, &mut p);
            let Ok(popup) = CreatePopupMenu() else { return };
            menu::fill(popup, rows, theme, side, dpi, (self.scale_pct(), self.settings.touch == miniweb_core::settings::Touch::On), &off);
            let chosen = self.popup_at(popup, p, TPM_RIGHTALIGN);
            menu::close();
            // Закрыли без выбора, а кнопка мыши ещё нажата над «⋯» (её правый нижний угол — `p`).
            let mut at_now = POINT::default();
            let pressed = GetAsyncKeyState(i32::from(VK_LBUTTON.0)) < 0 || GetAsyncKeyState(i32::from(VK_RBUTTON.0)) < 0;
            if chosen == 0 && pressed && GetCursorPos(&mut at_now).is_ok() && at_now.x <= p.x && at_now.x >= p.x - at("w") && at_now.y <= p.y && at_now.y >= p.y - at("h") {
                self.more_closed = Some(Instant::now());
            }
            chosen
        };
        let Some(ctrl) = self.ui.as_ref().filter(|_| chosen > 0) else { return };
        let script = HSTRING::from(format!("dispatchEvent(new CustomEvent('morepick',{{detail:{chosen}}}))"));
        unsafe {
            if let Ok(core) = ctrl.CoreWebView2() {
                let _ = core.ExecuteScript(&script, &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))));
            }
        }
    }

    fn other_groups(&self, than: GroupId) -> Vec<(GroupId, String)> {
        self.tabs.groups().iter().filter(|g| g.id != than).map(|g| (g.id, g.name.replace('&', "&&"))).collect()
    }

    /// Меню метки группы. Ни названий, ни числа её вкладок здесь нет: меню видят те же, кто экран.
    pub(crate) fn group_menu(&mut self, group: GroupId, from: From) {
        if self.hidden || !self.tabs.groups().iter().any(|g| g.id == group) {
            return;
        }
        let others = self.other_groups(group);
        let chosen = unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let _ = AppendMenuW(menu, MF_STRING, 1, w!("Переименовать"));
            if !others.is_empty() {
                if let Ok(remove) = CreatePopupMenu() {
                    for (id, name) in &others {
                        append(remove, TO_GROUP + *id as usize, &format!("Вкладки перенести в «{name}»"));
                    }
                    let _ = AppendMenuW(remove, MF_SEPARATOR, 0, None);
                    let _ = AppendMenuW(remove, MF_STRING, 2, w!("Вкладки закрыть (вернуть будет нельзя)"));
                    let _ = AppendMenuW(menu, MF_POPUP, remove.0 as usize, w!("Удалить группу"));
                }
            }
            self.popup(menu)
        };
        match chosen {
            1 => self.ask_group_name(group, from),
            2 => self.remove_group(group, None),
            n if n > TO_GROUP => self.remove_group(group, Some((n - TO_GROUP) as GroupId)),
            _ => {}
        }
    }

    /// Показать поле имени там, откуда просили; перед набором клавиатуру забирает интерфейс.
    pub(crate) fn ask_group_name(&mut self, group: GroupId, from: From) {
        let message = json!({ "renameGroup": group });
        if from == From::Side {
            self.post_side_message(message);
        } else if let Some(ui) = self.ui.clone() {
            self.take_focus(&ui);
            if let Ok(core) = unsafe { ui.CoreWebView2() } {
                let _ = unsafe { core.PostWebMessageAsJson(&HSTRING::from(message.to_string())) };
            }
        }
    }

    pub(crate) fn tab_menu(&mut self, id: TabId) {
        // Скрытому окну проверок меню показывать негде.
        let Some(index) = self.tabs.visible().position(|t| t.id == id).filter(|_| !self.hidden) else { return };
        let others = self.other_groups(self.tabs.current());
        let room = self.tabs.groups().len() < GROUP_LIMIT;
        let flag = |on: bool, f| if on { f } else { MF_STRING };
        let empty = self.tabs.get(id).is_some_and(|t| t.url.is_empty());
        // «Не усыплять» пишет имя сайта на диск: из приватной вкладки нельзя.
        let private = self.tabs.is_private(id);
        let pinned = self.pinned(self.shown_url(id));
        let parted = self.tabs.split_of(id).is_some();
        let muted = self.muted.contains(&id);
        let fixed = self.tabs.is_pinned(id);
        // Есть ли что закрывать «остальными» и «следующими»: закреплённые не в счёт.
        let others_open = self.tabs.visible().any(|t| t.id != id && !t.pinned);
        let later = self.tabs.visible().skip(index + 1).any(|t| !t.pinned);
        let chosen = unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            // Как в Chrome; у вкладки, которая уже в просмотре, — обратное действие.
            let _ = if parted && id != self.tabs.active() {
                AppendMenuW(menu, MF_STRING, 10, w!("Убрать из параллельного просмотра"))
            } else {
                AppendMenuW(menu, MF_STRING, 9, w!("Добавить вкладку для параллельного просмотра"))
            };
            if parted && id == self.tabs.active() {
                let _ = AppendMenuW(menu, MF_STRING, 10, w!("Убрать из параллельного просмотра"));
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, flag(!fixed && (empty || private), MF_GRAYED), 12, if fixed { w!("Открепить вкладку") } else { w!("Закрепить вкладку") });
            let _ = AppendMenuW(menu, flag(empty, MF_GRAYED), 1, w!("Дублировать"));
            let _ = AppendMenuW(menu, flag(empty || private, MF_GRAYED) | flag(self.kept_awake(id), MF_CHECKED), 2, w!("Не усыплять этот сайт"));
            let _ = AppendMenuW(menu, flag(empty, MF_GRAYED) | flag(pinned, MF_CHECKED), 8, w!("В быстром доступе"));
            let _ = AppendMenuW(menu, flag(empty, MF_GRAYED), 11, if muted { w!("Включить звук на вкладке") } else { w!("Выключить звук на вкладке") });
            let _ = AppendMenuW(menu, MF_STRING, 7, w!("Новая приватная вкладка\tCtrl+Shift+N"));
            if let Ok(groups) = CreatePopupMenu() {
                for (id, name) in &others {
                    append(groups, TO_GROUP + *id as usize, name);
                }
                if room {
                    let _ = AppendMenuW(groups, MF_STRING, TO_GROUP, w!("Новая группа"));
                }
                let _ = AppendMenuW(menu, MF_POPUP, groups.0 as usize, w!("Перенести в группу"));
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, flag(fixed, MF_GRAYED), 3, if fixed { w!("Закрыть (сначала открепите)") } else { w!("Закрыть\tCtrl+W") });
            let _ = AppendMenuW(menu, flag(!others_open, MF_GRAYED), 4, w!("Закрыть остальные"));
            let _ = AppendMenuW(menu, flag(!later, MF_GRAYED), 5, w!("Закрыть следующие"));
            let _ = AppendMenuW(menu, flag(!self.tabs.can_reopen(), MF_GRAYED), 6, w!("Вернуть закрытую\tCtrl+Shift+T"));
            self.popup(menu)
        };
        if chosen >= TO_GROUP {
            let group = (chosen > TO_GROUP).then(|| (chosen - TO_GROUP) as GroupId);
            return self.move_to_group(id, group);
        }
        if let Some(action) = chosen.checked_sub(1).and_then(|i| ACTIONS.get(i)) {
            self.tab_action(id, action);
        }
    }

    pub(crate) fn tab_action(&mut self, id: TabId, action: &str) {
        if let Some(group) = action.strip_prefix("group:") {
            // Только из своей группы: чужих вкладок интерфейс и не знает.
            if !self.tabs.is_away(id) {
                self.move_to_group(id, group.parse().ok());
            }
            return;
        }
        // Соседи и «остальные» — только в своей группе.
        let ids: Vec<TabId> = self.tabs.visible().map(|t| t.id).collect();
        let Some(index) = ids.iter().position(|&other| other == id) else { return };
        match action {
            "duplicate" => {
                if let Some(url) = self.tabs.get(id).map(|t| t.url.clone()).filter(|u| !u.is_empty()) {
                    self.leave_active();
                    if self.tabs.is_private(id) {
                        self.tabs.open_private(&url, Some(id), true);
                    } else {
                        self.tabs.open(&url, Some(id), true);
                    }
                    self.switched();
                }
            }
            "private" => self.command(Command::NewPrivate),
            "split" => self.split_add(id),
            "unsplit" => self.split_command(id, &json!({ "action": "remove" })),
            "pin" => self.pin_tab(id),
            "mute" => self.toggle_sound(id),
            "lock" => self.toggle_pinned(id),
            "awake" => {
                if let Some(host) = self.tabs.get(id).filter(|t| !t.private).and_then(|t| host_of(&t.url)) {
                    let value = if self.kept_awake(id) { "0" } else { "1" };
                    if self.storage.set_setting(&format!("awake:{host}"), value).is_err() {
                        self.notice = "Не удалось сохранить настройку".into();
                    }
                }
            }
            "close" => self.close(id),
            "others" => {
                self.tabs.keep_closed(ids.len());
                self.activate(id);
                ids.into_iter().filter(|&other| other != id && !self.tabs.is_pinned(other)).collect::<Vec<_>>().into_iter().for_each(|other| self.close(other));
            }
            "right" => {
                // Активная из закрываемых: сначала переходим на ту, где открыто меню.
                if ids.iter().position(|&t| t == self.tabs.active()).is_some_and(|a| a > index) {
                    self.activate(id);
                }
                self.tabs.keep_closed(ids.len());
                ids.into_iter().skip(index + 1).filter(|&other| !self.tabs.is_pinned(other)).collect::<Vec<_>>().into_iter().for_each(|other| self.close(other));
            }
            "reopen" => self.command(Command::Reopen),
            _ => return,
        }
        self.ui_changed = true;
    }
}
