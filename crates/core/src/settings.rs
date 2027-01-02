//! Настройки вида. В базе это пары «ключ — значение».
use crate::blocker::{Level, LISTS};
use crate::storage::Storage;

macro_rules! choice {
    ($name:ident { $($variant:ident = $text:literal),+ }) => {
        /// Первое значение — по умолчанию.
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        pub enum $name {
            #[default]
            $($variant),+
        }

        impl $name {
            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }

            pub fn parse(s: &str) -> Option<Self> {
                match s { $($text => Some(Self::$variant),)+ _ => None }
            }
        }
    };
}

choice!(Theme { System = "system", Light = "light", Dark = "dark" });
choice!(TabsAt { Top = "top", Left = "left", Right = "right", Hidden = "hidden" });
choice!(Switch { On = "on", Off = "off" });
// Пароль подставляется сам, когда открылась форма. По умолчанию только по действию пользователя.
choice!(Autofill { Off = "off", On = "on" });
// Свой заголовок: вкладки у самого верха окна.
choice!(Frame { Tabs = "tabs", System = "system" });
// Инструменты разработчика: приставить справа от страницы или отдельным окном.
choice!(DevtoolsAt { Right = "right", Window = "window" });
// Где панель с адресом и кнопками.
choice!(BarAt { Top = "top", Bottom = "bottom" });
// Как разложены плитки быстрого доступа и карточки обзора вкладок.
choice!(DialLayout { Grid = "grid", Circle = "circle", Pages = "pages" });
choice!(OverviewLayout { Grid = "grid", Carousel = "carousel", Sheets = "sheets" });
// Порядок как в `address::SEARCH_ENGINES`.
choice!(Search { Google = "google", DuckDuckGo = "duckduckgo", Bing = "bing" });
// На какие языки предлагать перевод выделенного текста в меню страницы.
choice!(Translate { Both = "both", Ru = "ru", Uk = "uk", En = "en" });

// «Стекло и анимации». Выключено: сначала память.
choice!(Effects { Off = "off", On = "on" });
// Скорость переходов при включённых эффектах.
choice!(Speed { Normal = "normal", Fast = "fast", Smooth = "smooth" });

// Масштаб самой оболочки: текст, кнопки и значки. Сайты и рамки не меняются.
choice!(UiScale { S100 = "100", S115 = "115", S125 = "125" });

impl UiScale {
    /// Какой масштаб действует, в процентах. Под палец выбор человека не спрашивают: решает
    /// ширина окна (в точках без учёта масштаба Windows), чтобы два увеличения не сложились.
    pub fn percent(self, touch: Touch, width: i32) -> i32 {
        match (touch, self) {
            (Touch::On, _) if width >= 1100 => 125,
            (Touch::On, _) | (Touch::Off, UiScale::S115) => 115,
            (Touch::Off, UiScale::S125) => 125,
            (Touch::Off, UiScale::S100) => 100,
        }
    }
}

/// Число от 0 до `MAX`: настройки стекла.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Percent<const DEFAULT: u8, const MAX: u8 = 100>(pub u8);

impl<const D: u8, const MAX: u8> Default for Percent<D, MAX> {
    fn default() -> Self {
        Self(D)
    }
}

impl<const D: u8, const MAX: u8> Percent<D, MAX> {
    fn parse(s: &str) -> Option<Self> {
        s.parse().ok().filter(|p| *p <= MAX).map(Self)
    }
}

// Стиль оформления: форма вкладок, панели и кнопок групп. Цвета — отдельно, это палитра.
choice!(Style { Strict = "strict", Soft = "soft", Arch = "arch" });

// Набор значков из эскизов: тонкие, округлые, чертёж. Выбор стиля ставит свой набор.
choice!(IconSet { Strict = "strict", Soft = "soft", Arch = "arch" });

// Узкий вид, как на телефоне: сам по ширине окна, никогда или всегда.
choice!(Narrow { Auto = "auto", Off = "off", On = "on" });

/// Уже этого числа точек (без учёта масштаба Windows) окно считается узким.
pub const NARROW_BELOW: i32 = 600;

impl Narrow {
    /// Узкий ли вид при такой ширине окна.
    pub fn applies(self, width: i32) -> bool {
        match self {
            Narrow::Auto => width > 0 && width < NARROW_BELOW,
            Narrow::On => true,
            Narrow::Off => false,
        }
    }
}

// Крупные кнопки под палец (планшет).
choice!(Touch { Off = "off", On = "on" });

// Не показывать Shorts на YouTube.
choice!(NoShorts { Off = "off", On = "on" });

// Боковая панель в полтора раза шире: одна на все панели справа.
choice!(Wide { Off = "off", On = "on" });

// Через сколько минут усыплять вкладку. «auto» — как было всегда: сроки по объёму памяти компьютера.
choice!(SleepAfter { Auto = "auto", M15 = "15", M30 = "30", M60 = "60", Never = "never" });

// Запоминать место в видео. Выключено: пока не просили, на страницы ничего не ставим и адреса не копим.
choice!(VideoResume { Off = "off", On = "on" });

/// Отключаемые части браузера. Выключенная не ставит скриптов на страницы, не держит данных
/// в памяти и ничего не пишет; уже сохранённое остаётся в базе.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Module {
    Passwords,
    History,
    Downloads,
}

/// Порядок как в `Module`: ключ настройки, имя для интерфейса, что пропадает без него.
pub const MODULES: [(Module, &str, &str); 3] = [
    (Module::Passwords, "passwords", "Пароли"),
    (Module::History, "history", "История"),
    (Module::Downloads, "downloads", "Список загрузок"),
];

impl Module {
    fn key(self) -> String {
        format!("mod_{}", MODULES[self as usize].1)
    }
}

/// Ширина боковых вкладок: узкая колонка значков или от `TABS_MIN` до `TABS_MAX`.
pub const TABS_ICONS: u32 = 44;
pub const TABS_MIN: u32 = 120;
pub const TABS_MAX: u32 = 400;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabsWidth(pub u32);

impl Default for TabsWidth {
    fn default() -> Self {
        Self(TABS_ICONS)
    }
}

impl TabsWidth {
    fn parse(s: &str) -> Option<Self> {
        let w: u32 = s.parse().ok()?;
        Some(Self(if w < TABS_MIN { TABS_ICONS } else { w.min(TABS_MAX) }))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Settings {
    pub theme: Theme,
    pub tabs: TabsAt,
    pub level: Level,
    /// Включённые списки, по порядку `LISTS`.
    pub lists: [Switch; LISTS.len()],
    pub auto_update: Switch,
    pub frame: Frame,
    pub bar: BarAt,
    pub search: Search,
    pub tabs_width: TabsWidth,
    pub autofill: Autofill,
    pub offer_save: Switch,
    pub dial_layout: DialLayout,
    pub overview_layout: OverviewLayout,
    pub devtools: DevtoolsAt,
    pub video_resume: VideoResume,
    pub effects: Effects,
    pub glass: Percent<65>,
    pub sheen: Percent<55>,
    /// Размытие фона, точки.
    pub blur: Percent<16, 28>,
    /// Насыщенность цвета под стеклом, проценты.
    pub sat: Percent<145, 200>,
    pub rim: Percent<50>,
    pub shadow: Percent<40>,
    pub ui_scale: UiScale,
    pub no_shorts: NoShorts,
    pub translate: Translate,
    pub speed: Speed,
    pub sleep_after: SleepAfter,
    pub style: Style,
    pub icon_set: IconSet,
    pub narrow: Narrow,
    pub touch: Touch,
    pub panel_wide: Wide,
    /// Выезжающий список вкладок одними значками.
    pub tabs_compact: Wide,
    /// Включённые модули, по порядку `MODULES`.
    pub modules: [Switch; MODULES.len()],
}

impl Settings {
    /// Незнакомое или пустое значение заменяется значением по умолчанию.
    pub fn load(storage: &Storage) -> rusqlite::Result<Self> {
        let mut s = Self::default();
        let keys = ["theme", "tabs", "level", "auto_update", "frame", "bar", "search", "tabs_width", "autofill", "offer_save", "dial_layout", "devtools", "video_resume", "effects", "glass", "sheen", "speed", "overview_layout", "sleep_after", "style", "icon_set", "narrow", "touch", "panel_wide", "tabs_compact", "blur", "sat", "rim", "shadow", "ui_scale", "no_shorts", "translate"];
        for key in keys.into_iter().chain(LISTS.iter().map(|l| l.id)).map(String::from).chain(MODULES.iter().map(|m| m.0.key())) {
            let key = key.as_str();
            if let Some(value) = storage.setting(key)? {
                s.apply(key, &value);
            }
        }
        Ok(s)
    }

    fn apply(&mut self, key: &str, value: &str) -> bool {
        fn put<T>(to: &mut T, from: Option<T>) -> bool {
            from.map(|v| *to = v).is_some()
        }
        match key {
            "theme" => put(&mut self.theme, Theme::parse(value)),
            "tabs" => put(&mut self.tabs, TabsAt::parse(value)),
            "level" => put(&mut self.level, Level::parse(value)),
            "auto_update" => put(&mut self.auto_update, Switch::parse(value)),
            "frame" => put(&mut self.frame, Frame::parse(value)),
            "bar" => put(&mut self.bar, BarAt::parse(value)),
            "search" => put(&mut self.search, Search::parse(value)),
            "tabs_width" => put(&mut self.tabs_width, TabsWidth::parse(value)),
            "autofill" => put(&mut self.autofill, Autofill::parse(value)),
            "offer_save" => put(&mut self.offer_save, Switch::parse(value)),
            "dial_layout" => put(&mut self.dial_layout, DialLayout::parse(value)),
            "overview_layout" => put(&mut self.overview_layout, OverviewLayout::parse(value)),
            "devtools" => put(&mut self.devtools, DevtoolsAt::parse(value)),
            "video_resume" => put(&mut self.video_resume, VideoResume::parse(value)),
            "effects" => put(&mut self.effects, Effects::parse(value)),
            "glass" => put(&mut self.glass, Percent::parse(value)),
            "sheen" => put(&mut self.sheen, Percent::parse(value)),
            "speed" => put(&mut self.speed, Speed::parse(value)),
            "blur" => put(&mut self.blur, Percent::parse(value)),
            "sat" => put(&mut self.sat, Percent::parse(value)),
            "rim" => put(&mut self.rim, Percent::parse(value)),
            "shadow" => put(&mut self.shadow, Percent::parse(value)),
            "ui_scale" => put(&mut self.ui_scale, UiScale::parse(value)),
            "no_shorts" => put(&mut self.no_shorts, NoShorts::parse(value)),
            "translate" => put(&mut self.translate, Translate::parse(value)),
            "style" => put(&mut self.style, Style::parse(value)),
            "narrow" => put(&mut self.narrow, Narrow::parse(value)),
            "panel_wide" => put(&mut self.panel_wide, Wide::parse(value)),
            "tabs_compact" => put(&mut self.tabs_compact, Wide::parse(value)),
            "touch" => put(&mut self.touch, Touch::parse(value)),
            "icon_set" => put(&mut self.icon_set, IconSet::parse(value)),
            "sleep_after" => put(&mut self.sleep_after, SleepAfter::parse(value)),
            _ => match (LISTS.iter().position(|l| l.id == key), MODULES.iter().position(|m| m.0.key() == key)) {
                (Some(i), _) => put(&mut self.lists[i], Switch::parse(value)),
                (_, Some(i)) => put(&mut self.modules[i], Switch::parse(value)),
                _ => false,
            },
        }
    }

    /// Значения, пока человек их не менял, — в том виде, в каком они записываются в базу.
    pub fn defaults() -> Vec<(String, String)> {
        let d = Settings::default();
        let fixed = [("theme", d.theme.name()), ("tabs", d.tabs.name()), ("level", d.level.name()), ("auto_update", d.auto_update.name()), ("frame", d.frame.name()), ("bar", d.bar.name()), ("search", d.search.name()), ("autofill", d.autofill.name()), ("offer_save", d.offer_save.name()), ("dial_layout", d.dial_layout.name()), ("overview_layout", d.overview_layout.name()), ("devtools", d.devtools.name()), ("video_resume", d.video_resume.name()), ("effects", d.effects.name()), ("speed", d.speed.name()), ("sleep_after", d.sleep_after.name()), ("style", d.style.name()), ("icon_set", d.icon_set.name()), ("narrow", d.narrow.name()), ("touch", d.touch.name()), ("panel_wide", d.panel_wide.name()), ("tabs_compact", d.tabs_compact.name()), ("ui_scale", d.ui_scale.name()), ("no_shorts", d.no_shorts.name()), ("translate", d.translate.name()), ("toolbar", ""), ("toolbar_extra", ""), ("palette", ""), ("custom_theme", ""), ("custom_rules", "")];
        let width = d.tabs_width.0.to_string();
        fixed
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .chain([("tabs_width".to_string(), width), ("glass".to_string(), d.glass.0.to_string()), ("sheen".to_string(), d.sheen.0.to_string()), ("blur".to_string(), d.blur.0.to_string()), ("sat".to_string(), d.sat.0.to_string()), ("rim".to_string(), d.rim.0.to_string()), ("shadow".to_string(), d.shadow.0.to_string())])
            .chain(LISTS.iter().map(|l| (l.id.to_string(), Switch::On.name().to_string())))
            .chain(MODULES.iter().map(|m| (m.0.key(), Switch::On.name().to_string())))
            .collect()
    }

    pub fn enabled(&self, module: Module) -> bool {
        self.modules[module as usize] == Switch::On
    }

    /// Меняет одну настройку. `false`: такого ключа или значения нет.
    pub fn set(&mut self, storage: &Storage, key: &str, value: &str) -> rusqlite::Result<bool> {
        let known = self.apply(key, value);
        if known {
            // Ширину сохраняем уже подогнанной под пределы.
            let fitted = self.tabs_width.0.to_string();
            storage.set_setting(key, if key == "tabs_width" { &fitted } else { value })?;
        }
        Ok(known)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_window_turns_on_by_itself() {
        assert!(Narrow::Auto.applies(599) && !Narrow::Auto.applies(600) && !Narrow::Auto.applies(0));
        assert!(Narrow::On.applies(1600) && !Narrow::Off.applies(300));
    }

    #[test]
    fn tabs_width_is_limited() {
        let db = Storage::in_memory().unwrap();
        let mut s = Settings::load(&db).unwrap();
        for (given, got) in [("250", 250), ("80", TABS_ICONS), ("9999", TABS_MAX)] {
            assert!(s.set(&db, "tabs_width", given).unwrap());
            assert_eq!((s.tabs_width.0, Settings::load(&db).unwrap().tabs_width.0), (got, got));
        }
        assert!(!s.set(&db, "tabs_width", "широко").unwrap());
    }

    #[test]
    fn developer_tools_stand_on_the_right_by_default() {
        let db = Storage::in_memory().unwrap();
        let mut s = Settings::load(&db).unwrap();
        assert_eq!(s.devtools, DevtoolsAt::Right);
        assert!(s.set(&db, "devtools", "window").unwrap());
        assert_eq!(Settings::load(&db).unwrap().devtools, DevtoolsAt::Window);
    }

    #[test]
    fn finger_mode_picks_the_scale_by_width() {
        assert_eq!(UiScale::S100.percent(Touch::On, 1099), 115);
        assert_eq!(UiScale::S100.percent(Touch::On, 1100), 125);
        assert_eq!(UiScale::S125.percent(Touch::Off, 800), 125);
        let db = Storage::in_memory().unwrap();
        let mut s = Settings::load(&db).unwrap();
        assert!(s.set(&db, "blur", "28").unwrap() && s.set(&db, "sat", "200").unwrap() && s.set(&db, "ui_scale", "115").unwrap());
        assert!(!s.set(&db, "blur", "29").unwrap() && !s.set(&db, "ui_scale", "150").unwrap());
        assert_eq!(Settings::load(&db).unwrap().ui_scale, UiScale::S115);
    }

    #[test]
    fn effects_are_off_until_asked() {
        let db = Storage::in_memory().unwrap();
        let mut s = Settings::load(&db).unwrap();
        assert_eq!((s.effects, s.glass.0, s.sheen.0, s.speed), (Effects::Off, 65, 55, Speed::Normal));
        assert!(s.set(&db, "effects", "on").unwrap() && s.set(&db, "glass", "100").unwrap() && s.set(&db, "speed", "fast").unwrap());
        assert!(!s.set(&db, "glass", "101").unwrap() && !s.set(&db, "sheen", "-1").unwrap());
        let loaded = Settings::load(&db).unwrap();
        assert_eq!((loaded.effects, loaded.glass.0, loaded.speed), (Effects::On, 100, Speed::Fast));
    }

    #[test]
    fn modules_are_switched_off_and_remembered() {
        let db = Storage::in_memory().unwrap();
        let mut s = Settings::load(&db).unwrap();
        assert!(MODULES.iter().enumerate().all(|(i, m)| m.0 as usize == i && s.enabled(m.0)));
        assert!(s.set(&db, "mod_history", "off").unwrap());
        let loaded = Settings::load(&db).unwrap();
        assert!(!loaded.enabled(Module::History) && loaded.enabled(Module::Passwords));
    }

    #[test]
    fn saved_and_checked() {
        let db = Storage::in_memory().unwrap();
        let mut s = Settings::load(&db).unwrap();
        assert_eq!(s, Settings::default());
        assert!(s.set(&db, "tabs", "left").unwrap());
        assert!(s.set(&db, "theme", "dark").unwrap());
        assert!(s.set(&db, "level", "max").unwrap());
        assert!(s.set(&db, "ruadlist", "off").unwrap());
        assert!(!s.set(&db, "theme", "pink").unwrap());
        assert!(!s.set(&db, "clean_exit", "1").unwrap());
        let loaded = Settings::load(&db).unwrap();
        assert_eq!((loaded.theme, loaded.tabs, loaded.level), (Theme::Dark, TabsAt::Left, Level::Max));
        assert_eq!(loaded.lists, [Switch::On, Switch::Off, Switch::On, Switch::On, Switch::On]);
    }
}
