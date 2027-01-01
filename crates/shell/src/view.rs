//! Вид: тема, порядок кнопок, режим «Изменить вид».
use crate::app::App;
use miniweb_core::look::{self, Palette};
use miniweb_core::settings::Settings;
use serde_json::{json, Value};

/// Ключ темы из файла; сама она лежит в `custom_theme`.
const CUSTOM: &str = "custom";

pub struct Look {
    pub key: String,
    pub palette: Palette,
    /// Тема из файла, если её загружали.
    custom: Option<Palette>,
    pub toolbar: Vec<(&'static str, bool)>,
    /// Кнопки, убранные под «⋯».
    pub extra: Vec<&'static str>,
    /// Кнопки сейчас перетаскиваются, а не нажимаются.
    pub editing: bool,
    status: String,
}

impl Look {
    /// `safe`: всё обычное, сохранённое не читаем.
    pub fn load(storage: &miniweb_core::storage::Storage, safe: bool) -> Self {
        let stored = |key: &str| if safe { String::new() } else { storage.setting(key).ok().flatten().unwrap_or_default() };
        let custom = look::parse_theme(&stored("custom_theme")).ok();
        let mut key = stored("palette");
        let palette = match &custom {
            Some(c) if key == CUSTOM => c.clone(),
            _ => {
                if !look::PRESETS.iter().any(|p| p.0 == key) {
                    key = look::PRESETS[0].0.into();
                }
                look::preset(&key)
            }
        };
        Self { key, palette, custom, toolbar: look::toolbar(&stored("toolbar")), extra: look::extra(&stored("toolbar_extra")), editing: false, status: String::new() }
    }

    pub fn state(&self, state: &mut Value) {
        // Третье — под каким заголовком показывать в списке; готовые идут по четыре на стиль.
        let mut palettes: Vec<(&str, &str, &str)> = look::PRESETS.iter().enumerate().map(|(i, p)| (p.0, p.1, ["Строгие", "Мягкие", "Собранные"][(i / 4).min(2)])).collect();
        if let Some(c) = &self.custom {
            palettes.push((CUSTOM, &c.name, "Своя"));
        }
        state["themeCss"] = json!(look::css(&self.palette));
        state["palettes"] = json!(palettes);
        state["palette"] = json!(self.key);
        state["themeStatus"] = json!(self.status);
        state["toolbar"] = json!(self.toolbar);
        state["extra"] = json!(self.extra);
        state["editView"] = json!(self.editing);
    }
}

impl App {
    pub(crate) fn look_command(&mut self, cmd: &str, v: &Value) {
        let word = |key: &str| v[key].as_str().unwrap_or("");
        let saved = match cmd {
            "viewEdit" => {
                self.look.editing = v["on"].as_bool().unwrap_or(false);
                Ok(())
            }
            "toolbar" => {
                self.look.toolbar = look::toolbar(word("order"));
                // Пустой порядок — «как было»: и под «⋯» ничего не остаётся.
                let emptied = if word("order").is_empty() {
                    self.look.extra.clear();
                    self.storage.set_setting("toolbar_extra", "")
                } else {
                    Ok(())
                };
                emptied.and_then(|()| self.storage.set_setting("toolbar", &look::toolbar_text(&self.look.toolbar)))
            }
            "toolPlace" => {
                if look::place(&mut self.look.toolbar, &mut self.look.extra, word("id"), word("place")) {
                    let extra = self.look.extra.join(",");
                    self.storage.set_setting("toolbar_extra", &extra).and_then(|()| self.storage.set_setting("toolbar", &look::toolbar_text(&self.look.toolbar)))
                } else {
                    Ok(())
                }
            }
            "palette" => self.use_palette(word("key")),
            "themeImport" => match look::parse_theme(word("text")) {
                Ok(theme) => {
                    self.look.status = format!("Тема «{}» загружена", theme.name);
                    self.look.custom = Some(theme);
                    self.storage.set_setting("custom_theme", word("text")).and_then(|()| self.use_palette(CUSTOM))
                }
                Err(why) => {
                    self.look.status = why;
                    Ok(())
                }
            },
            "lookReset" => self.reset_look(),
            _ => Ok(()),
        };
        if saved.is_err() {
            self.notice = "Не удалось сохранить настройку".into();
        }
        self.ui_changed = true;
    }

    fn use_palette(&mut self, key: &str) -> miniweb_core::storage::StorageResult<()> {
        let palette = match &self.look.custom {
            Some(c) if key == CUSTOM => c.clone(),
            _ if look::PRESETS.iter().any(|p| p.0 == key) => look::preset(key),
            _ => return Ok(()),
        };
        self.look.palette = palette;
        self.look.key = key.to_string();
        self.apply_theme();
        self.storage.set_setting("palette", key)
    }

    /// «Вернуть как было»: тема, кнопки и расположение панелей. Загруженная тема остаётся в списке.
    fn reset_look(&mut self) -> miniweb_core::storage::StorageResult<()> {
        let plain = Settings::default();
        for (key, value) in [("theme", plain.theme.name()), ("tabs", plain.tabs.name()), ("frame", plain.frame.name()), ("bar", plain.bar.name()), ("effects", plain.effects.name()), ("speed", plain.speed.name()), ("style", plain.style.name()), ("icon_set", plain.icon_set.name()), ("narrow", plain.narrow.name()), ("touch", plain.touch.name()), ("panel_wide", plain.panel_wide.name()), ("tabs_compact", plain.tabs_compact.name()), ("ui_scale", plain.ui_scale.name())] {
            self.set_setting(key, value);
        }
        self.set_setting("tabs_width", &plain.tabs_width.0.to_string());
        self.set_setting("glass", &plain.glass.0.to_string());
        self.set_setting("sheen", &plain.sheen.0.to_string());
        for (key, value) in [("blur", plain.blur.0), ("sat", plain.sat.0), ("rim", plain.rim.0), ("shadow", plain.shadow.0)] {
            self.set_setting(key, &value.to_string());
        }
        self.look_command("toolbar", &json!({ "order": "" }));
        self.look.editing = false;
        self.use_palette(look::PRESETS[0].0)
    }
}
