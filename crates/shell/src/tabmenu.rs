//! Меню вкладки по правой кнопке.
use crate::app::{App, Command};
use miniweb_core::address::host_of;
use miniweb_core::tabs::TabId;
use windows::core::w;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, SetForegroundWindow, TrackPopupMenu, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, TPM_RETURNCMD, TPM_RIGHTBUTTON,
};

/// Пункты по порядку: номер пункта меню — место здесь плюс один.
const ACTIONS: [&str; 8] = ["duplicate", "awake", "close", "others", "right", "reopen", "private", "pin"];

impl App {
    pub(crate) fn tab_menu(&mut self, id: TabId) {
        // Скрытому окну проверок меню показывать негде.
        let Some(index) = self.tabs.index(id).filter(|_| !self.hidden) else { return };
        let count = self.tabs.list().len();
        let flag = |on: bool, f| if on { f } else { MF_STRING };
        let empty = self.tabs.get(id).is_some_and(|t| t.url.is_empty());
        // «Не усыплять» пишет имя сайта на диск: из приватной вкладки нельзя.
        let private = self.tabs.is_private(id);
        let pinned = self.pinned(self.shown_url(id));
        let chosen = unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let _ = AppendMenuW(menu, flag(empty, MF_GRAYED), 1, w!("Дублировать"));
            let _ = AppendMenuW(menu, flag(empty || private, MF_GRAYED) | flag(self.kept_awake(id), MF_CHECKED), 2, w!("Не усыплять этот сайт"));
            let _ = AppendMenuW(menu, flag(empty, MF_GRAYED) | flag(pinned, MF_CHECKED), 8, w!("В быстром доступе"));
            let _ = AppendMenuW(menu, MF_STRING, 7, w!("Новая приватная вкладка\tCtrl+Shift+N"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, 3, w!("Закрыть\tCtrl+W"));
            let _ = AppendMenuW(menu, flag(count < 2, MF_GRAYED), 4, w!("Закрыть остальные"));
            let _ = AppendMenuW(menu, flag(index + 1 >= count, MF_GRAYED), 5, w!("Закрыть следующие"));
            let _ = AppendMenuW(menu, flag(self.tabs.closed().next().is_none(), MF_GRAYED), 6, w!("Вернуть закрытую\tCtrl+Shift+T"));
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            // Без этого меню не закрывается щелчком по странице: она — окно другого процесса.
            let _ = SetForegroundWindow(self.main);
            let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, self.main, None).0;
            let _ = DestroyMenu(menu);
            chosen as usize
        };
        if let Some(action) = chosen.checked_sub(1).and_then(|i| ACTIONS.get(i)) {
            self.tab_action(id, action);
        }
    }

    pub(crate) fn tab_action(&mut self, id: TabId, action: &str) {
        let Some(index) = self.tabs.index(id) else { return };
        let ids: Vec<TabId> = self.tabs.list().iter().map(|t| t.id).collect();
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
            "pin" => self.pin_tab(id),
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
                ids.into_iter().filter(|&other| other != id).for_each(|other| self.close(other));
            }
            "right" => {
                // Активная из закрываемых: сначала переходим на ту, где открыто меню.
                if self.tabs.active_index() > index {
                    self.activate(id);
                }
                self.tabs.keep_closed(ids.len());
                ids.into_iter().skip(index + 1).for_each(|other| self.close(other));
            }
            "reopen" => self.command(Command::Reopen),
            _ => return,
        }
        self.ui_changed = true;
    }
}
