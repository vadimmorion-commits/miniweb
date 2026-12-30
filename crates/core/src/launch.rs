//! Слова командной строки: где адрес, а где ключи.

/// Этим начинается команда, под которой Windows открывает нами ссылки и файлы. Дальше ровно одно слово —
/// сам адрес, а ключей там не бывает: ссылку составляют чужие, и кавычка внутри неё дописала бы нам свои
/// (другую папку данных, удаление без вопроса).
pub const LINK: &str = "--link";

#[derive(Debug, Default, PartialEq)]
pub struct Launch {
    /// Адрес, путь к файлу или слова для поиска.
    pub target: Option<String>,
    pub switches: Vec<String>,
}

/// `words` — без имени самой программы.
pub fn parse(words: impl IntoIterator<Item = String>) -> Launch {
    let mut words = words.into_iter().peekable();
    if words.next_if(|w| w == LINK).is_some() {
        return Launch { target: words.next().filter(|w| !w.is_empty()), switches: Vec::new() };
    }
    let (switches, targets): (Vec<_>, Vec<_>) = words.partition(|w| w.starts_with('-'));
    Launch { target: targets.into_iter().next_back(), switches }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(words: &[&str]) -> Launch {
        parse(words.iter().map(|w| w.to_string()))
    }

    #[test]
    fn switches_and_target() {
        let l = launch(&["--hidden", "https://a.test", "--data-dir=x y"]);
        assert_eq!((l.target.as_deref(), l.switches), (Some("https://a.test"), vec!["--hidden".to_string(), "--data-dir=x y".to_string()]));
        assert_eq!(launch(&[]), Launch::default());
    }

    #[test]
    fn a_link_brings_no_switches() {
        // Так Windows разберёт `"%1"` с адресом `http://a.test/" --uninstall --hidden "--data-dir=\\чужой\папка`.
        let l = launch(&["--link", "http://a.test/", "--uninstall", "--hidden", r"--data-dir=\\чужой\папка"]);
        assert_eq!(l, Launch { target: Some("http://a.test/".into()), switches: Vec::new() });
        assert_eq!(launch(&["--link", "--uninstall"]).switches, Vec::<String>::new());
        assert_eq!(launch(&["--link"]), Launch::default());
    }
}
