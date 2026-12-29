//! Список вкладок: порядок, активная, недавно закрытые.

pub type TabId = u32;

const CLOSED_LIMIT: usize = 25;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tab {
    pub id: TabId,
    /// Пустая строка: новая вкладка без страницы.
    pub url: String,
    pub title: String,
    /// Значок сайта как data:-адрес.
    pub icon: String,
    /// Приватная: живёт только в памяти — ни сессии, ни списка закрытых.
    pub private: bool,
}

#[derive(Debug)]
pub struct Tabs {
    list: Vec<Tab>,
    active: TabId,
    closed: Vec<(usize, Tab)>,
    next_id: TabId,
    /// Сколько закрытых помнить сверх обычного: после «Закрыть остальные».
    room: usize,
}

impl Tabs {
    /// Восстанавливает список. Пустой список получает одну новую вкладку.
    pub fn new(mut list: Vec<Tab>, active_index: usize, closed: Vec<Tab>) -> Self {
        let mut next_id = 1;
        for t in &mut list {
            t.id = next_id;
            next_id += 1;
        }
        if list.is_empty() {
            list.push(Tab { id: next_id, ..Tab::default() });
            next_id += 1;
        }
        let active = list[active_index.min(list.len() - 1)].id;
        let closed = closed.into_iter().map(|t| (usize::MAX, t)).collect();
        Self { list, active, closed, next_id, room: 0 }
    }

    pub fn list(&self) -> &[Tab] {
        &self.list
    }

    pub fn closed(&self) -> impl Iterator<Item = &Tab> {
        self.closed.iter().map(|(_, t)| t)
    }

    pub fn active(&self) -> TabId {
        self.active
    }

    pub fn active_index(&self) -> usize {
        self.index(self.active).unwrap_or(0)
    }

    pub fn index(&self, id: TabId) -> Option<usize> {
        self.list.iter().position(|t| t.id == id)
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.list.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.list.iter_mut().find(|t| t.id == id)
    }

    /// Новая вкладка: в конец списка или сразу после `after`.
    pub fn open(&mut self, url: &str, after: Option<TabId>, activate: bool) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        let pos = after.and_then(|a| self.index(a)).map_or(self.list.len(), |i| i + 1);
        self.list.insert(pos, Tab { id, url: url.to_string(), ..Tab::default() });
        if activate {
            self.active = id;
        }
        id
    }

    /// Новая приватная вкладка; в остальном как `open`.
    pub fn open_private(&mut self, url: &str, after: Option<TabId>, activate: bool) -> TabId {
        let id = self.open(url, after, activate);
        if let Some(t) = self.get_mut(id) {
            t.private = true;
        }
        id
    }

    pub fn is_private(&self, id: TabId) -> bool {
        self.get(id).is_some_and(|t| t.private)
    }

    pub fn activate(&mut self, id: TabId) -> bool {
        let known = self.index(id).is_some();
        if known {
            self.active = id;
        }
        known
    }

    /// Соседняя вкладка по кругу: `step` = 1 вправо, -1 влево.
    pub fn neighbour(&self, step: isize) -> TabId {
        let len = self.list.len() as isize;
        let i = (self.active_index() as isize + step).rem_euclid(len);
        self.list[i as usize].id
    }

    /// Переставляет вкладку на место `to` в списке.
    pub fn move_to(&mut self, id: TabId, to: usize) -> bool {
        let Some(from) = self.index(id) else { return false };
        let tab = self.list.remove(from);
        self.list.insert(to.min(self.list.len()), tab);
        true
    }

    /// Закрывает вкладку. Последняя закрытая заменяется пустой, окно не закрывается.
    pub fn close(&mut self, id: TabId) -> bool {
        let Some(i) = self.index(id) else { return false };
        let tab = self.list.remove(i);
        if !tab.url.is_empty() && !tab.private {
            self.closed.push((i, tab));
            if self.closed.len() > CLOSED_LIMIT.max(self.room) {
                self.closed.remove(0);
            }
        }
        if self.list.is_empty() {
            self.open("", None, true);
        } else if self.active == id {
            self.active = self.list[i.min(self.list.len() - 1)].id;
        }
        true
    }

    /// Закрывают сразу много вкладок: вернуть надо все, а не только последние.
    pub fn keep_closed(&mut self, more: usize) {
        self.room = self.closed.len() + more;
    }

    pub fn reopen(&mut self) -> Option<TabId> {
        let (pos, mut tab) = self.closed.pop()?;
        tab.id = self.next_id;
        self.next_id += 1;
        let id = tab.id;
        self.list.insert(pos.min(self.list.len()), tab);
        self.active = id;
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn three() -> Tabs {
        let tab = |u: &str| Tab { url: u.into(), ..Tab::default() };
        Tabs::new(vec![tab("a"), tab("b"), tab("c")], 1, vec![])
    }

    fn urls(t: &Tabs) -> Vec<&str> {
        t.list().iter().map(|t| t.url.as_str()).collect()
    }

    #[test]
    fn empty_session_gets_a_blank_tab() {
        let t = Tabs::new(vec![], 7, vec![]);
        assert_eq!(t.list().len(), 1);
        assert_eq!(t.active(), t.list()[0].id);
    }

    #[test]
    fn closing_active_moves_to_the_right_then_left() {
        let mut t = three();
        t.close(t.active());
        assert_eq!(t.get(t.active()).unwrap().url, "c");
        t.close(t.active());
        assert_eq!(t.get(t.active()).unwrap().url, "a");
    }

    #[test]
    fn reopen_returns_the_tab_to_its_place() {
        let mut t = three();
        t.close(t.list()[0].id);
        t.reopen().unwrap();
        assert_eq!(urls(&t), ["a", "b", "c"]);
        assert_eq!(t.get(t.active()).unwrap().url, "a");
    }

    #[test]
    fn closing_the_last_tab_leaves_a_blank_one() {
        let mut t = Tabs::new(vec![], 0, vec![]);
        t.close(t.active());
        assert_eq!(urls(&t), [""]);
        assert!(t.reopen().is_none(), "пустые вкладки не запоминаются");
    }

    #[test]
    fn tabs_are_reordered() {
        let mut t = three();
        t.move_to(t.list()[0].id, 9);
        assert_eq!(urls(&t), ["b", "c", "a"]);
        t.move_to(t.list()[2].id, 1);
        assert_eq!(urls(&t), ["b", "a", "c"]);
        assert_eq!(t.get(t.active()).unwrap().url, "b");
    }

    #[test]
    fn private_tabs_are_not_remembered_as_closed() {
        let mut t = three();
        let id = t.open_private("secret", None, true);
        assert!(t.is_private(id) && !t.is_private(t.list()[0].id));
        t.close(id);
        assert!(t.reopen().is_none());
    }

    #[test]
    fn bulk_close_can_be_undone_completely() {
        let mut t = Tabs::new(vec![], 0, vec![]);
        let ids: Vec<TabId> = (0..40).map(|i| t.open(&i.to_string(), None, false)).collect();
        t.keep_closed(ids.len());
        ids.into_iter().for_each(|id| {
            t.close(id);
        });
        assert_eq!(t.closed().count(), 40);
    }

    #[test]
    fn open_after_and_cycle() {
        let mut t = three();
        t.open("x", Some(t.list()[0].id), false);
        assert_eq!(urls(&t), ["a", "x", "b", "c"]);
        t.activate(t.list()[3].id);
        assert_eq!(t.neighbour(1), t.list()[0].id);
        assert_eq!(t.neighbour(-1), t.list()[2].id);
    }
}
