//! Когда вкладке засыпать и когда выгружаться.
use crate::settings::SleepAfter;
use crate::tabs::TabId;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Live,
    Sleeping,
    Unloaded,
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub sleep_after: Duration,
    pub unload_after: Duration,
    /// Сколько WebView держать одновременно, считая спящие не в счёт.
    pub max_live: usize,
}

impl Limits {
    pub fn for_memory(total_mb: u64) -> Self {
        let min = |m: u64| Duration::from_secs(m * 60);
        // Планшет на 4 ГБ: всё, что меньше 6 ГБ.
        if total_mb < 6 * 1024 {
            Self { sleep_after: min(1), unload_after: min(5), max_live: 3 }
        } else {
            Self { sleep_after: min(5), unload_after: min(30), max_live: usize::MAX }
        }
    }

    /// Выбор человека поверх обычных сроков этого компьютера. Свой срок: засыпает через него, выгружается ещё
    /// через столько же, и числом живых вкладки не ограничиваются — иначе они уснули бы раньше обещанного.
    pub fn chosen(self, choice: SleepAfter) -> Self {
        let minutes = match choice {
            SleepAfter::Auto => return self,
            SleepAfter::M15 => 15,
            SleepAfter::M30 => 30,
            SleepAfter::M60 => 60,
            SleepAfter::Never => return Self { sleep_after: Duration::MAX, unload_after: Duration::MAX, max_live: usize::MAX },
        };
        let after = Duration::from_secs(minutes * 60);
        Self { sleep_after: after, unload_after: after * 2, max_live: usize::MAX }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub id: TabId,
    pub state: State,
    /// Сколько вкладку не показывали.
    pub idle: Duration,
    /// Видима, играет звук или что-то качает: не трогаем.
    pub busy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Sleep(TabId),
    Unload(TabId),
}

/// `tight`: памяти в системе мало.
pub fn plan(tabs: &[Candidate], limits: Limits, tight: bool) -> Vec<Action> {
    let mut out = Vec::new();
    for t in tabs.iter().filter(|t| !t.busy && t.state != State::Unloaded) {
        if t.idle >= limits.unload_after {
            out.push(Action::Unload(t.id));
        } else if t.state == State::Live && t.idle >= limits.sleep_after {
            out.push(Action::Sleep(t.id));
        }
    }
    // Памяти мало: по одной выгружаем самую давнюю из спящих, не дожидаясь срока.
    if tight {
        let waiting = tabs.iter().filter(|t| !t.busy && t.state == State::Sleeping && t.idle < limits.unload_after);
        out.extend(waiting.max_by_key(|t| t.idle).map(|t| Action::Unload(t.id)));
    }
    // Лишние живые усыпляем, начиная с самых давних.
    let gone = |id| out.iter().any(|a| matches!(a, Action::Sleep(i) | Action::Unload(i) if *i == id));
    let mut live: Vec<_> = tabs.iter().filter(|t| t.state == State::Live && !gone(t.id)).collect();
    let extra = live.len().saturating_sub(limits.max_live);
    live.retain(|t| !t.busy);
    live.sort_by_key(|t| std::cmp::Reverse(t.idle));
    let more: Vec<_> = live.iter().take(extra).map(|t| Action::Sleep(t.id)).collect();
    out.extend(more);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(id: TabId, state: State, secs: u64, busy: bool) -> Candidate {
        Candidate { id, state, idle: Duration::from_secs(secs), busy }
    }

    #[test]
    fn sleeps_then_unloads_but_leaves_busy_alone() {
        let l = Limits::for_memory(16_000);
        let tabs = [
            c(1, State::Live, 299, false),
            c(2, State::Live, 300, false),
            c(3, State::Sleeping, 1800, false),
            c(4, State::Live, 9999, true),
            c(5, State::Unloaded, 9999, false),
        ];
        assert_eq!(plan(&tabs, l, false), [Action::Sleep(2), Action::Unload(3)]);
    }

    #[test]
    fn tablet_keeps_three_live() {
        let l = Limits::for_memory(4_000);
        let tabs = [
            c(1, State::Live, 0, true),
            c(2, State::Live, 10, false),
            c(3, State::Live, 40, false),
            c(4, State::Live, 20, false),
            c(5, State::Live, 30, true),
        ];
        assert_eq!(plan(&tabs, l, false), [Action::Sleep(3), Action::Sleep(4)]);
    }

    #[test]
    fn the_chosen_time_replaces_the_usual_one() {
        let usual = Limits::for_memory(4_000);
        assert_eq!(usual.chosen(SleepAfter::Auto).sleep_after, Duration::from_secs(60));
        let tabs = [c(1, State::Live, 899, false), c(2, State::Live, 900, false), c(3, State::Sleeping, 1800, false), c(4, State::Live, 1, false), c(5, State::Live, 2, false), c(6, State::Live, 3, false)];
        assert_eq!(plan(&tabs, usual.chosen(SleepAfter::M15), false), [Action::Sleep(2), Action::Unload(3)]);
        assert!(plan(&tabs, usual.chosen(SleepAfter::Never), false).is_empty());
    }

    #[test]
    fn tight_memory_unloads_the_oldest_sleeping() {
        let l = Limits::for_memory(16_000);
        let tabs = [c(1, State::Sleeping, 400, false), c(2, State::Sleeping, 900, false), c(3, State::Sleeping, 999, true), c(4, State::Live, 10, false)];
        assert!(plan(&tabs, l, false).is_empty());
        assert_eq!(plan(&tabs, l, true), [Action::Unload(2)]);
    }
}
