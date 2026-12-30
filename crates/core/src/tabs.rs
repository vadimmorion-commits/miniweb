//! Список вкладок: порядок, активная, недавно закрытые и группы.
//!
//! Вкладки всех групп лежат в одном списке; видны и участвуют в переключении только вкладки текущей группы.
//! Активная вкладка всегда из текущей группы.

pub type TabId = u32;
pub type GroupId = u32;

const CLOSED_LIMIT: usize = 25;
/// Столько групп вмещают Ctrl+1..9.
pub const GROUP_LIMIT: usize = 9;
const NAME_LIMIT: usize = 30;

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
    /// Закреплена значком: стоит в начале своей группы и сама не закрывается.
    pub pinned: bool,
    pub group: GroupId,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    /// Вкладка, которая была активной, когда из группы уходили.
    pub active: TabId,
}

/// Столько вкладок помещается на экран сразу.
pub const SPLIT_LIMIT: usize = 4;
/// Ближе этого (в тысячных долях) граница к краю или соседней границе не подходит.
const NARROWEST: u16 = 150;

/// Параллельный просмотр: вкладки одной группы, которые показываются вместе. Не больше одного на группу.
#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    /// По порядку частей: слева направо или сверху вниз; у четырёх — по строкам сетки.
    pub tabs: Vec<TabId>,
    /// Две и три части друг под другом, а не рядом. У четырёх всегда сетка 2×2.
    pub stacked: bool,
    /// Границы в тысячных долях. В ряд — по возрастанию; у сетки первая — по ширине, вторая — по высоте.
    pub cuts: Vec<u16>,
}

/// Равные части.
fn even(count: usize) -> Vec<u16> {
    match count {
        4 => vec![500, 500],
        n => (1..n).map(|i| (i * 1000 / n) as u16).collect(),
    }
}

/// Прямоугольники частей внутри места `w`×`h`: (x, y, ширина, высота).
pub fn cells(count: usize, stacked: bool, cuts: &[u16], w: i32, h: i32) -> Vec<(i32, i32, i32, i32)> {
    let cuts = if cuts.len() == even(count).len() { cuts.to_vec() } else { even(count) };
    let part = |size: i32, cut: u16| (i64::from(size) * i64::from(cut) / 1000) as i32;
    if count == 4 {
        let (x, y) = (part(w, cuts[0]), part(h, cuts[1]));
        return vec![(0, 0, x, y), (x, 0, w - x, y), (0, y, x, h - y), (x, y, w - x, h - y)];
    }
    let size = if stacked { h } else { w };
    let mut edges = vec![0];
    edges.extend(cuts.iter().map(|&c| part(size, c)));
    edges.push(size);
    edges.windows(2).map(|e| if stacked { (0, e[0], w, e[1] - e[0]) } else { (e[0], 0, e[1] - e[0], h) }).collect()
}

#[derive(Debug)]
pub struct Tabs {
    list: Vec<Tab>,
    active: TabId,
    closed: Vec<(usize, Tab)>,
    next_id: TabId,
    /// Сколько закрытых помнить сверх обычного: после «Закрыть остальные».
    room: usize,
    /// Всегда хотя бы одна.
    groups: Vec<Group>,
    current: GroupId,
    splits: Vec<Split>,
}

/// Имя в одну строку и не длиннее предела.
fn tidy(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_LIMIT).collect()
}

impl Tabs {
    /// Восстанавливает список с одной группой. Пустой список получает одну новую вкладку.
    pub fn new(list: Vec<Tab>, active_index: usize, closed: Vec<Tab>) -> Self {
        Self::restore(list, active_index, closed, Vec::new(), 0)
    }

    /// `groups` — номер и имя по порядку; вкладки с незнакомой группой попадают в первую.
    /// `current` — текущая группа; `active_index` — место активной вкладки (если она из другой группы
    /// или её нет, берётся первая из текущей).
    pub fn restore(mut list: Vec<Tab>, active_index: usize, closed: Vec<Tab>, groups: Vec<(GroupId, String)>, current: GroupId) -> Self {
        let mut groups: Vec<Group> = groups.into_iter().filter(|g| g.0 != 0).map(|(id, name)| Group { id, name, active: 0 }).collect();
        if groups.is_empty() {
            groups.push(Group { id: 1, name: "Группа 1".into(), active: 0 });
        }
        let first = groups[0].id;
        let current = if groups.iter().any(|g| g.id == current) { current } else { first };
        let known = |g: GroupId| if groups.iter().any(|x| x.id == g) { g } else { first };
        let mut next_id = 1;
        for t in &mut list {
            t.id = next_id;
            t.group = known(t.group);
            next_id += 1;
        }
        let closed = closed.into_iter().map(|mut t| (usize::MAX, { t.group = known(t.group); t })).collect();
        let wanted = list.get(active_index.min(list.len().saturating_sub(1))).filter(|t| t.group == current).map(|t| t.id);
        let mut tabs = Self { list, active: 0, closed, next_id, room: 0, groups, current, splits: Vec::new() };
        match wanted.or_else(|| tabs.visible().next().map(|t| t.id)) {
            Some(id) => tabs.active = id,
            None => {
                tabs.open("", None, true);
            }
        }
        tabs
    }

    /// При восстановлении: эта вкладка была активной в своей группе.
    pub fn remember(&mut self, index: usize) {
        let Some((id, group)) = self.list.get(index).map(|t| (t.id, t.group)) else { return };
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == group) {
            g.active = id;
        }
    }

    /// Параллельный просмотр, в котором участвует вкладка.
    pub fn split_of(&self, id: TabId) -> Option<&Split> {
        self.splits.iter().find(|s| s.tabs.contains(&id))
    }

    pub fn splits(&self) -> &[Split] {
        &self.splits
    }

    /// Что сейчас на экране: части параллельного просмотра активной вкладки или она одна.
    pub fn shown(&self) -> Vec<TabId> {
        self.split_of(self.active).map_or_else(|| vec![self.active], |s| s.tabs.clone())
    }

    /// Ставит `id` рядом с `base` (обе из одной группы). Прежний просмотр группы без `base` распадается.
    /// `false`: нельзя или уже четыре.
    pub fn join(&mut self, base: TabId, id: TabId) -> bool {
        let group = |t: TabId| self.get(t).map(|t| t.group);
        let (Some(of_base), Some(of_id)) = (group(base), group(id)) else { return false };
        if base == id || of_base != of_id || self.split_of(base).is_some_and(|s| s.tabs.len() >= SPLIT_LIMIT || s.tabs.contains(&id)) {
            return false;
        }
        self.unsplit(id);
        if self.split_of(base).is_none() {
            self.end_split(of_base);
            self.splits.push(Split { tabs: vec![base], stacked: false, cuts: Vec::new() });
        }
        let Some(split) = self.splits.iter_mut().find(|s| s.tabs.contains(&base)) else { return false };
        split.tabs.push(id);
        split.cuts = even(split.tabs.len());
        true
    }

    /// Убирает вкладку из параллельного просмотра; одна оставшаяся его не держит. Убрали главную часть —
    /// главной становится соседняя: на экране остаются остальные.
    pub fn unsplit(&mut self, id: TabId) -> bool {
        if self.active == id {
            self.active = self.partner(id).unwrap_or(id);
        }
        let Some(at) = self.splits.iter().position(|s| s.tabs.contains(&id)) else { return false };
        let split = &mut self.splits[at];
        split.tabs.retain(|&t| t != id);
        split.cuts = even(split.tabs.len());
        if split.tabs.len() < 2 {
            self.splits.remove(at);
        }
        true
    }

    /// Закрывает параллельный просмотр группы: вкладки остаются.
    pub fn end_split(&mut self, group: GroupId) {
        let gone: Vec<TabId> = self.list.iter().filter(|t| t.group == group).map(|t| t.id).collect();
        self.splits.retain(|s| !s.tabs.iter().any(|t| gone.contains(t)));
    }

    /// Рядом или друг под другом: для просмотра, в котором активная вкладка.
    pub fn stack(&mut self, stacked: bool) -> bool {
        let active = self.active;
        let Some(split) = self.splits.iter_mut().find(|s| s.tabs.contains(&active)) else { return false };
        let changed = split.stacked != stacked && split.tabs.len() < SPLIT_LIMIT;
        split.stacked ^= changed;
        changed
    }

    /// Двигает границу `index` просмотра активной вкладки.
    pub fn cut(&mut self, index: usize, to: u16) -> bool {
        let active = self.active;
        let Some(split) = self.splits.iter_mut().find(|s| s.tabs.contains(&active)) else { return false };
        if index >= split.cuts.len() {
            return false;
        }
        let grid = split.tabs.len() == SPLIT_LIMIT;
        let before = if grid || index == 0 { 0 } else { split.cuts[index - 1] };
        let after = if grid { 1000 } else { split.cuts.get(index + 1).copied().unwrap_or(1000) };
        let (low, high) = (before + NARROWEST, after.saturating_sub(NARROWEST));
        if low > high {
            return false;
        }
        let to = to.clamp(low, high);
        std::mem::replace(&mut split.cuts[index], to) != to
    }

    /// При восстановлении: вкладки по местам в списке. Из одной или из разных групп просмотр не выходит.
    pub fn restore_split(&mut self, places: &[usize], stacked: bool, cuts: Vec<u16>) {
        let ids: Vec<TabId> = places.iter().filter_map(|&i| self.list.get(i).map(|t| t.id)).collect();
        if ids.len() < 2 || ids.len() > SPLIT_LIMIT || ids.len() != places.len() {
            return;
        }
        if ids[1..].iter().all(|&id| self.join(ids[0], id)) {
            if let Some(split) = self.splits.last_mut() {
                split.stacked = stacked && ids.len() < SPLIT_LIMIT;
                if cuts.len() == split.cuts.len() && cuts.iter().all(|&c| c > 0 && c < 1000) && (ids.len() == SPLIT_LIMIT || cuts.windows(2).all(|w| w[0] < w[1])) {
                    split.cuts = cuts;
                }
            }
        }
    }

    /// Соседняя часть того же просмотра: ей переходит главное, когда вкладку убирают.
    fn partner(&self, id: TabId) -> Option<TabId> {
        let split = self.split_of(id)?;
        let at = split.tabs.iter().position(|&t| t == id)?;
        split.tabs.get(at + 1).or_else(|| split.tabs.get(at.checked_sub(1)?)).copied()
    }

    pub fn is_pinned(&self, id: TabId) -> bool {
        self.get(id).is_some_and(|t| t.pinned)
    }

    /// Закрепить или открепить. Приватную не закрепить: она не переживает перезапуск.
    pub fn set_pinned(&mut self, id: TabId, on: bool) -> bool {
        let Some(tab) = self.get_mut(id).filter(|t| t.pinned != on && !(on && t.private)) else { return false };
        tab.pinned = on;
        self.settle(id);
        true
    }

    /// Ставит вкладку на границу закреплённых своей группы: закреплённую — последней из них,
    /// открепленную — первой из остальных.
    fn settle(&mut self, id: TabId) {
        let Some(from) = self.index(id) else { return };
        let tab = self.list.remove(from);
        let at = self.after_pinned(tab.group).unwrap_or(from);
        self.list.insert(at, tab);
    }

    /// Место сразу после закреплённых группы; если их нет — перед первой её вкладкой.
    fn after_pinned(&self, group: GroupId) -> Option<usize> {
        let of = |t: &Tab| t.group == group;
        self.list.iter().rposition(|t| of(t) && t.pinned).map(|i| i + 1).or_else(|| self.list.iter().position(of))
    }

    /// Все вкладки всех групп.
    pub fn list(&self) -> &[Tab] {
        &self.list
    }

    /// Вкладки текущей группы: то, что видит человек.
    pub fn visible(&self) -> impl Iterator<Item = &Tab> {
        self.list.iter().filter(|t| t.group == self.current)
    }

    pub fn closed(&self) -> impl Iterator<Item = &Tab> {
        self.closed.iter().map(|(_, t)| t)
    }

    /// Есть ли в текущей группе что вернуть.
    pub fn can_reopen(&self) -> bool {
        self.closed.iter().any(|(_, t)| t.group == self.current)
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

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn current(&self) -> GroupId {
        self.current
    }

    /// Вкладка из группы, которой сейчас не пользуются.
    pub fn is_away(&self, id: TabId) -> bool {
        self.get(id).is_some_and(|t| t.group != self.current)
    }

    /// Новая вкладка в текущей группе (или в группе `after`): в конец списка или сразу после `after`.
    /// Показать вкладку чужой группы нельзя: такая открывается в фоне.
    pub fn open(&mut self, url: &str, after: Option<TabId>, activate: bool) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        let at = after.and_then(|a| self.index(a));
        let group = at.map_or(self.current, |i| self.list[i].group);
        let mut pos = at.map_or(self.list.len(), |i| i + 1);
        // Открытое из закреплённой не встаёт между закреплёнными.
        if at.is_some_and(|i| self.list[i].pinned) {
            pos = self.after_pinned(group).unwrap_or(pos);
        }
        self.list.insert(pos, Tab { id, url: url.to_string(), group, ..Tab::default() });
        if activate && group == self.current {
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

    /// Делает вкладку активной; вместе с ней становится текущей её группа.
    pub fn activate(&mut self, id: TabId) -> bool {
        let Some(group) = self.get(id).map(|t| t.group) else { return false };
        self.remember_active();
        self.current = group;
        self.active = id;
        true
    }

    fn remember_active(&mut self) {
        let (current, active) = (self.current, self.active);
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == current) {
            g.active = active;
        }
    }

    /// Переходит в группу: активной становится та, что была в ней; в пустой открывается новая вкладка.
    pub fn switch_group(&mut self, group: GroupId) -> bool {
        if group == self.current || !self.groups.iter().any(|g| g.id == group) {
            return false;
        }
        self.remember_active();
        self.current = group;
        let was = self.groups.iter().find(|g| g.id == group).map_or(0, |g| g.active);
        let back = self.visible().find(|t| t.id == was).or_else(|| self.visible().next()).map(|t| t.id);
        match back {
            Some(id) => self.active = id,
            None => {
                self.open("", None, true);
            }
        }
        true
    }

    /// Новая пустая группа в конце; переходить в неё или нет, решает вызывающий. `None`: групп уже предел.
    pub fn add_group(&mut self) -> Option<GroupId> {
        if self.groups.len() >= GROUP_LIMIT {
            return None;
        }
        let id = self.groups.iter().map(|g| g.id).max().unwrap_or(0) + 1;
        let name = (self.groups.len() + 1..).map(|n| format!("Группа {n}")).find(|name| !self.groups.iter().any(|g| &g.name == name))?;
        self.groups.push(Group { id, name, active: 0 });
        Some(id)
    }

    /// Пустое имя прежнее не меняет.
    pub fn rename_group(&mut self, group: GroupId, name: &str) -> bool {
        let name = tidy(name);
        match self.groups.iter_mut().find(|g| g.id == group).filter(|_| !name.is_empty()) {
            Some(g) => {
                g.name = name;
                true
            }
            None => false,
        }
    }

    /// Переносит вкладку в конец другой группы. Если уносят активную, активной становится соседняя.
    pub fn move_to_group(&mut self, id: TabId, group: GroupId) -> bool {
        let Some(i) = self.index(id) else { return false };
        if self.list[i].group == group || !self.groups.iter().any(|g| g.id == group) {
            return false;
        }
        let next = (self.active == id).then(|| self.partner(id).or_else(|| self.beside(i))).flatten();
        self.unsplit(id);
        let mut tab = self.list.remove(i);
        tab.group = group;
        self.list.push(tab);
        if self.is_pinned(id) {
            self.settle(id);
        }
        if self.active == id {
            match next {
                Some(next) => self.active = next,
                None => {
                    self.open("", None, true);
                }
            }
        }
        true
    }

    /// Соседняя по группе для той, что стоит на месте `i`: следующая, иначе предыдущая.
    fn beside(&self, i: usize) -> Option<TabId> {
        let own = self.list[i].id;
        let group = self.list[i].group;
        let same = |t: &&Tab| t.group == group && t.id != own;
        self.list[i..].iter().find(same).or_else(|| self.list[..i].iter().rev().find(same)).map(|t| t.id)
    }

    /// Убирает группу (кроме последней). `into` — куда перенести её вкладки; `None` — закрыть без возврата.
    /// Закрытые из этой группы переезжают вместе с вкладками или забываются.
    pub fn remove_group(&mut self, group: GroupId, into: Option<GroupId>) -> bool {
        let into = into.filter(|&g| g != group && self.groups.iter().any(|x| x.id == g));
        if self.groups.len() < 2 || !self.groups.iter().any(|g| g.id == group) {
            return false;
        }
        if self.current == group {
            let at = self.groups.iter().position(|g| g.id == group).unwrap_or(0);
            let next = into.unwrap_or_else(|| self.groups[if at == 0 { 1 } else { at - 1 }].id);
            self.switch_group(next);
        }
        // Просмотр переезжает, только если у принимающей группы своего нет.
        let has = |g: GroupId| self.splits.iter().any(|s| s.tabs.first().and_then(|&t| self.get(t)).is_some_and(|t| t.group == g));
        if into.is_none_or(|into| has(into)) {
            self.end_split(group);
        }
        match into {
            Some(into) => {
                let moved: Vec<TabId> = self.list.iter().filter(|t| t.group == group && t.pinned).map(|t| t.id).collect();
                self.list.iter_mut().filter(|t| t.group == group).for_each(|t| t.group = into);
                moved.into_iter().for_each(|id| self.settle(id));
                self.closed.iter_mut().filter(|(_, t)| t.group == group).for_each(|(_, t)| t.group = into);
            }
            None => {
                self.list.retain(|t| t.group != group);
                self.closed.retain(|(_, t)| t.group != group);
            }
        }
        self.groups.retain(|g| g.id != group);
        // Обычное имя следует за номером на кнопке: после удаления первой «Группа 2» стала бы кнопкой «1».
        for (at, g) in self.groups.iter_mut().enumerate() {
            if g.name.strip_prefix("Группа ").is_some_and(|n| n.parse::<usize>().is_ok()) {
                g.name = format!("Группа {}", at + 1);
            }
        }
        true
    }

    /// Соседняя вкладка группы по кругу: `step` = 1 вправо, -1 влево.
    pub fn neighbour(&self, step: isize) -> TabId {
        let ids: Vec<TabId> = self.visible().map(|t| t.id).collect();
        let at = ids.iter().position(|&id| id == self.active).unwrap_or(0) as isize;
        ids.get((at + step).rem_euclid(ids.len().max(1) as isize) as usize).copied().unwrap_or(self.active)
    }

    /// Переставляет вкладку на место `to` среди вкладок своей группы.
    pub fn move_to(&mut self, id: TabId, to: usize) -> bool {
        let Some(from) = self.index(id) else { return false };
        let tab = self.list.remove(from);
        let group = tab.group;
        let places: Vec<usize> = self.list.iter().enumerate().filter(|(_, t)| t.group == group).map(|(i, _)| i).collect();
        // Закреплённые переставляются только между собой, остальные — после них.
        let pinned = places.iter().filter(|&&i| self.list[i].pinned).count();
        let to = if tab.pinned { to.min(pinned) } else { to.max(pinned) };
        let at = places.get(to).copied().unwrap_or_else(|| places.last().map_or(from.min(self.list.len()), |i| i + 1));
        self.list.insert(at, tab);
        true
    }

    /// Закрывает вкладку. Последняя в текущей группе заменяется пустой, окно не закрывается.
    pub fn close(&mut self, id: TabId) -> bool {
        let Some(i) = self.index(id) else { return false };
        let next = (self.active == id).then(|| self.partner(id).or_else(|| self.beside(i))).flatten();
        self.unsplit(id);
        let tab = self.list.remove(i);
        let group = tab.group;
        if !tab.url.is_empty() && !tab.private {
            self.closed.push((i, tab));
            if self.closed.len() > CLOSED_LIMIT.max(self.room) {
                self.closed.remove(0);
            }
        }
        if group == self.current && self.visible().next().is_none() {
            self.open("", None, true);
        } else if self.active == id {
            if let Some(next) = next {
                self.active = next;
            }
        }
        true
    }

    /// Закрывают сразу много вкладок: вернуть надо все, а не только последние.
    pub fn keep_closed(&mut self, more: usize) {
        self.room = self.closed.len() + more;
    }

    /// Возвращает последнюю закрытую в текущей группе.
    pub fn reopen(&mut self) -> Option<TabId> {
        let at = self.closed.iter().rposition(|(_, t)| t.group == self.current)?;
        let (pos, mut tab) = self.closed.remove(at);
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

    #[test]
    fn pinned_stand_first_in_their_group() {
        let mut t = three();
        let id = |t: &Tabs, u: &str| t.list().iter().find(|x| x.url == u).unwrap().id;
        let (a, b, c) = (id(&t, "a"), id(&t, "b"), id(&t, "c"));
        assert!(t.set_pinned(c, true) && !t.set_pinned(c, true));
        assert_eq!(urls(&t), ["c", "a", "b"]);
        assert!(t.set_pinned(b, true));
        assert_eq!(urls(&t), ["c", "b", "a"]);
        // Обычную вперёд закреплённых не поставить, закреплённую — за них не увести.
        t.move_to(a, 0);
        t.move_to(c, 2);
        assert_eq!(urls(&t), ["b", "c", "a"]);
        t.open("d", Some(b), false);
        assert_eq!(urls(&t), ["b", "c", "d", "a"]);
        assert!(t.set_pinned(b, false));
        assert_eq!(urls(&t), ["c", "b", "d", "a"]);
        // В другой группе закреплённая тоже встаёт вперёд.
        let group = t.add_group().unwrap();
        t.switch_group(group);
        t.move_to_group(a, group);
        assert!(t.set_pinned(a, true));
        t.switch_group(1);
        t.move_to_group(c, group);
        t.switch_group(group);
        assert_eq!(urls(&t), ["a", "c", ""]);
        let secret = t.open_private("p", None, false);
        assert!(!t.set_pinned(secret, true));
    }

    fn urls(t: &Tabs) -> Vec<&str> {
        t.visible().map(|t| t.url.as_str()).collect()
    }

    fn active(t: &Tabs) -> &str {
        &t.get(t.active()).unwrap().url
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
        assert_eq!(active(&t), "c");
        t.close(t.active());
        assert_eq!(active(&t), "a");
    }

    #[test]
    fn reopen_returns_the_tab_to_its_place() {
        let mut t = three();
        t.close(t.list()[0].id);
        t.reopen().unwrap();
        assert_eq!(urls(&t), ["a", "b", "c"]);
        assert_eq!(active(&t), "a");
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
        assert_eq!(active(&t), "b");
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

    #[test]
    fn groups_keep_to_themselves() {
        let mut t = three();
        let a = t.list()[0].id;
        let other = t.add_group().unwrap();
        assert_eq!(t.groups()[1].name, "Группа 2");
        assert!(t.switch_group(other));
        assert_eq!(urls(&t), [""]);
        t.get_mut(t.active()).unwrap().url = "кино".into();
        // Переключение по кругу, закрытие и возврат — только своё.
        assert_eq!(t.neighbour(1), t.active());
        t.open("фильм", None, true);
        t.close(t.active());
        assert_eq!(urls(&t), ["кино"]);
        assert!(t.switch_group(1));
        assert_eq!((urls(&t), active(&t)), (vec!["a", "b", "c"], "b"));
        assert!(!t.can_reopen() && t.reopen().is_none(), "закрытое в другой группе здесь не возвращается");
        // Вкладка, открытая из чужой группы, остаётся там и на экран не выходит.
        let hidden = t.list().iter().find(|x| x.url == "кино").unwrap().id;
        let child = t.open("child", Some(hidden), true);
        assert!(t.is_away(child) && active(&t) == "b");
        assert!(t.move_to_group(t.active(), other));
        assert_eq!((urls(&t), active(&t)), (vec!["a", "c"], "c"));
        assert!(t.move_to_group(a, other));
        assert!(t.move_to_group(t.active(), other));
        assert_eq!(urls(&t), [""], "унесли все — остаётся новая");
    }

    #[test]
    fn split_shows_its_members_together() {
        let mut t = three();
        let [a, b, c] = [0, 1, 2].map(|i| t.list()[i].id);
        assert_eq!(t.shown(), [b]);
        assert!(t.join(b, c) && !t.join(b, c) && !t.join(b, b));
        assert_eq!(t.shown(), [b, c]);
        t.activate(a);
        assert_eq!(t.shown(), [a], "вне просмотра вкладка одна");
        t.activate(c);
        assert_eq!(t.shown(), [b, c]);
        assert!(t.join(c, a));
        assert_eq!(t.split_of(a).unwrap().cuts, [333, 666]);
        assert!(t.stack(true) && t.cut(0, 10));
        assert_eq!((t.split_of(a).unwrap().stacked, t.split_of(a).unwrap().cuts[0]), (true, NARROWEST));
        let d = t.open("d", None, false);
        let e = t.open("e", None, false);
        assert!(t.join(a, d) && !t.join(a, e), "пятой места нет");
        assert!(!t.stack(false), "четыре — всегда сетка");
        // Закрыли главную часть — главной становится соседняя часть, а не соседняя вкладка.
        t.activate(b);
        t.close(b);
        assert_eq!((t.active(), t.shown()), (c, vec![c, a, d]));
        t.close(a);
        t.close(d);
        assert_eq!((t.shown(), t.splits().len()), (vec![c], 0));
    }

    #[test]
    fn removing_the_focused_part_keeps_the_others_on_screen() {
        let mut t = three();
        let [a, b, c] = [0, 1, 2].map(|i| t.list()[i].id);
        assert!(t.join(b, c) && t.join(b, a));
        assert!(t.unsplit(b));
        assert_eq!((t.active(), t.shown()), (c, vec![c, a]));
    }

    #[test]
    fn split_stays_in_its_group() {
        let mut t = three();
        let [a, b, c] = [0, 1, 2].map(|i| t.list()[i].id);
        let other = t.add_group().unwrap();
        t.switch_group(other);
        let x = t.active();
        assert!(!t.join(x, a), "чужую вкладку рядом не поставить");
        t.switch_group(1);
        assert!(t.join(a, b) && t.join(a, c));
        t.move_to_group(c, other);
        assert_eq!(t.split_of(a).unwrap().tabs, [a, b]);
        t.move_to_group(b, other);
        assert!(t.split_of(a).is_none());
        t.switch_group(other);
        assert!(t.join(c, b));
        assert!(t.remove_group(other, Some(1)));
        assert_eq!(t.split_of(b).unwrap().tabs, [c, b]);
        assert!(t.remove_group(t.groups()[0].id, None) == false && t.splits().len() == 1);
    }

    #[test]
    fn cells_fill_the_place() {
        assert_eq!(cells(2, false, &[500], 101, 50), [(0, 0, 50, 50), (50, 0, 51, 50)]);
        assert_eq!(cells(3, true, &[], 10, 300), [(0, 0, 10, 99), (0, 99, 10, 100), (0, 199, 10, 101)]);
        assert_eq!(cells(4, false, &[250, 500], 400, 200), [(0, 0, 100, 100), (100, 0, 300, 100), (0, 100, 100, 100), (100, 100, 300, 100)]);
    }

    #[test]
    fn groups_are_renamed_and_removed() {
        let mut t = three();
        let other = t.add_group().unwrap();
        assert!(t.rename_group(other, "  Кино \n вечер "));
        assert!(!t.rename_group(other, "   "));
        assert_eq!(t.groups()[1].name, "Кино вечер");
        t.switch_group(other);
        t.get_mut(t.active()).unwrap().url = "x".into();
        assert!(t.remove_group(other, Some(1)));
        assert_eq!(urls(&t), ["a", "b", "c", "x"]);
        assert!(!t.remove_group(1, None), "последняя группа остаётся");
        let other = t.add_group().unwrap();
        t.switch_group(other);
        t.open("secret", None, true);
        t.close(t.active());
        assert!(t.remove_group(other, None));
        assert_eq!((t.current(), t.list().len(), t.closed().count()), (1, 4, 0));
        while t.add_group().is_some() {}
        assert_eq!(t.groups().len(), GROUP_LIMIT);
    }
}
