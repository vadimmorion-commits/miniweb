//! Настройки вида. В базе это пары «ключ — значение».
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
choice!(TabsAt { Top = "top", Left = "left", Right = "right" });

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Settings {
    pub theme: Theme,
    pub tabs: TabsAt,
}

impl Settings {
    /// Незнакомое или пустое значение заменяется значением по умолчанию.
    pub fn load(storage: &Storage) -> rusqlite::Result<Self> {
        Ok(Self {
            theme: storage.setting("theme")?.and_then(|v| Theme::parse(&v)).unwrap_or_default(),
            tabs: storage.setting("tabs")?.and_then(|v| TabsAt::parse(&v)).unwrap_or_default(),
        })
    }

    /// Меняет одну настройку. `false`: такого ключа или значения нет.
    pub fn set(&mut self, storage: &Storage, key: &str, value: &str) -> rusqlite::Result<bool> {
        match key {
            "theme" => match Theme::parse(value) {
                Some(v) => self.theme = v,
                None => return Ok(false),
            },
            "tabs" => match TabsAt::parse(value) {
                Some(v) => self.tabs = v,
                None => return Ok(false),
            },
            _ => return Ok(false),
        }
        storage.set_setting(key, value)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_and_checked() {
        let db = Storage::in_memory().unwrap();
        let mut s = Settings::load(&db).unwrap();
        assert_eq!(s, Settings::default());
        assert!(s.set(&db, "tabs", "left").unwrap());
        assert!(s.set(&db, "theme", "dark").unwrap());
        assert!(!s.set(&db, "theme", "pink").unwrap());
        assert!(!s.set(&db, "clean_exit", "1").unwrap());
        assert_eq!(Settings::load(&db).unwrap(), Settings { theme: Theme::Dark, tabs: TabsAt::Left });
    }
}
