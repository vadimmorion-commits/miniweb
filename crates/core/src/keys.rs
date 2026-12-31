//! Горячие клавиши и команды, которые они вызывают. Коды клавиш — виртуальные коды Windows.
use crate::settings::Module;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    New,
    NewPrivate,
    CloseActive,
    Reopen,
    Step(isize),
    /// Вкладка группы по порядку, с нуля.
    Nth(usize),
    FocusAddress,
    Reload,
    Print,
    Downloads,
    Settings,
    TabList,
    /// Вкладки плитками.
    Overview,
    Help,
    Fill,
    Search,
    Bookmark,
    Bookmarks,
    History,
    Passwords,
    /// В быстрый доступ или обратно.
    Pin,
    /// Группа по порядку, с нуля.
    Group(usize),
    NewGroup,
    /// Меню параллельного просмотра.
    Split,
    /// Заново мимо кэша, удалив кэш сайта.
    HardReload,
    /// Инструменты разработчика: открыть или закрыть.
    DevTools,
    /// Всё окно на весь экран без панелей, и обратно.
    FullScreen,
}

impl Command {
    /// Команда выключенного модуля не выполняется и не находится поиском.
    pub fn module(self) -> Option<Module> {
        match self {
            Command::Fill | Command::Passwords => Some(Module::Passwords),
            Command::History => Some(Module::History),
            Command::Downloads => Some(Module::Downloads),
            _ => None,
        }
    }
}

const TAB: u16 = 0x09;
const PRIOR: u16 = 0x21;
const NEXT: u16 = 0x22;
const F4: u16 = 0x73;
const F5: u16 = 0x74;
const F6: u16 = 0x75;
const COMMA: u16 = 0xBC;
const F1: u16 = 0x70;
const F11: u16 = 0x7A;
const F12: u16 = 0x7B;

/// `in_ui`: фокус на нашей панели, где встроенные клавиши страницы выключены.
pub fn shortcut(vk: u16, ctrl: bool, shift: bool, alt: bool, in_ui: bool) -> Option<Command> {
    use Command::*;
    let letter = |c: char| vk == c as u16;
    let digit = (0x31..=0x39).contains(&vk).then(|| (vk - 0x31) as usize);
    // Alt+1…9 — вкладка по номеру. С Ctrl это AltGr, он остаётся странице.
    if alt {
        return match digit {
            Some(n) if !ctrl && !shift => Some(Nth(n)),
            _ => (!ctrl && letter('D')).then_some(FocusAddress),
        };
    }
    if !ctrl && !shift && !alt && vk == F1 {
        return Some(Command::Help);
    }
    if !ctrl && !shift && vk == F11 {
        return Some(FullScreen);
    }
    if !ctrl && !shift && vk == F12 || ctrl && shift && letter('I') {
        return Some(DevTools);
    }
    if ctrl && vk == F5 || ctrl && shift && letter('R') {
        return Some(HardReload);
    }
    if !ctrl {
        return match vk {
            F6 => Some(FocusAddress),
            F5 if in_ui => Some(Reload),
            _ => None,
        };
    }
    Some(match vk {
        TAB => Step(if shift { -1 } else { 1 }),
        NEXT => Step(1),
        PRIOR => Step(-1),
        F4 => CloseActive,
        COMMA => Settings,
        _ if letter('N') && shift => NewPrivate,
        _ if letter('T') && shift => Reopen,
        _ if letter('T') => New,
        _ if letter('A') && shift => TabList,
        _ if letter('E') && shift => Overview,
        _ if letter('W') => CloseActive,
        _ if letter('L') && shift => Fill,
        _ if letter('L') => FocusAddress,
        _ if letter('K') => Search,
        _ if letter('D') => Bookmark,
        _ if letter('O') && shift => Bookmarks,
        _ if letter('H') => History,
        _ if letter('J') => Downloads,
        _ if letter('R') && in_ui => Reload,
        _ if letter('P') && in_ui => Print,
        _ => return digit.filter(|_| !shift).map(Group),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_key() {
        assert_eq!(shortcut(F1, false, false, false, false), Some(Command::Help));
        assert_eq!(shortcut(F1, false, false, false, true), Some(Command::Help));
        assert_eq!(shortcut(F1, true, false, false, false), None);
    }

    #[test]
    fn full_screen_key() {
        for page in [false, true] {
            assert_eq!(shortcut(F11, false, false, false, page), Some(Command::FullScreen));
            assert_eq!(shortcut(F11, true, false, false, page), None);
        }
    }

    #[test]
    fn developer_tools_keys() {
        assert_eq!(shortcut(F12, false, false, false, false), Some(Command::DevTools));
        assert_eq!(shortcut(u16::from(b'I'), true, true, false, false), Some(Command::DevTools));
        assert_eq!(shortcut(u16::from(b'I'), true, false, false, false), None);
    }

    #[test]
    fn hard_reload_has_two_keys() {
        for page in [false, true] {
            assert_eq!(shortcut(F5, true, false, false, page), Some(Command::HardReload));
            assert_eq!(shortcut(u16::from(b'R'), true, true, false, page), Some(Command::HardReload));
        }
        assert_eq!(shortcut(u16::from(b'R'), true, false, false, true), Some(Command::Reload));
        assert_eq!(shortcut(F5, false, false, false, false), None, "обычный F5 на странице делает сам WebView2");
    }

    #[test]
    fn digits_pick_groups_and_tabs() {
        for page in [false, true] {
            assert_eq!(shortcut(0x31, true, false, false, page), Some(Command::Group(0)));
            assert_eq!(shortcut(0x39, true, false, false, page), Some(Command::Group(8)));
            assert_eq!(shortcut(0x32, false, false, true, page), Some(Command::Nth(1)));
            assert_eq!(shortcut(0x31, true, true, false, page), None, "Ctrl+Shift+цифра остаётся странице");
            assert_eq!(shortcut(0x31, true, false, true, page), None, "AltGr");
            assert_eq!(shortcut(0x31, false, false, false, page), None);
        }
    }
}
