use leptos::prelude::*;
use serde::{Deserialize, Serialize};

const SETTINGS_KEY: &str = "assemboratory.settings.v1";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SendMode {
    #[default]
    CtrlEnter,
    Enter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabMode {
    #[default]
    Spaces,
    Tab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    pub send_mode: SendMode,
    pub tab_mode: TabMode,
    pub space_count: u8,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            send_mode: SendMode::CtrlEnter,
            tab_mode: TabMode::Spaces,
            space_count: 4,
        }
    }
}

impl EditorSettings {
    pub fn normalized(mut self) -> Self {
        self.space_count = self.space_count.clamp(1, 8);
        self
    }

    pub fn send_hint(self) -> String {
        match self.send_mode {
            SendMode::CtrlEnter => "Ctrl + Enter 发送 · Enter 换行".to_owned(),
            SendMode::Enter => "Enter 发送 · Shift + Enter 换行".to_owned(),
        }
    }

    pub fn tab_hint(self) -> String {
        match self.tab_mode {
            TabMode::Tab => "Tab 插入制表符".to_owned(),
            TabMode::Spaces => format!("Tab 插入 {} 个空格", self.space_count),
        }
    }
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

pub fn load_settings() -> EditorSettings {
    storage()
        .and_then(|storage| storage.get_item(SETTINGS_KEY).ok().flatten())
        .and_then(|json| serde_json::from_str::<EditorSettings>(&json).ok())
        .unwrap_or_default()
        .normalized()
}

pub fn clear_legacy_workspace_storage() {
    if let Some(storage) = storage() {
        for key in [
            "assemboratory.workspace.v1",
            "assemboratory.agent-cache.v1",
            "assemboratory.api-base",
        ] {
            let _ = storage.remove_item(key);
        }
    }
}

pub fn persist_settings(signal: RwSignal<EditorSettings>) {
    Effect::new(move |_| {
        let settings = signal.get().normalized();
        if let Ok(json) = serde_json::to_string(&settings)
            && let Some(storage) = storage()
        {
            let _ = storage.set_item(SETTINGS_KEY, &json);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_editor_requirements() {
        let settings = EditorSettings::default();
        assert_eq!(settings.send_mode, SendMode::CtrlEnter);
        assert_eq!(settings.tab_mode, TabMode::Spaces);
        assert_eq!(settings.space_count, 4);
    }

    #[test]
    fn settings_are_backward_compatible_and_clamped() {
        let settings: EditorSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings, EditorSettings::default());
        let settings: EditorSettings =
            serde_json::from_str(r#"{"send_mode":"Enter","tab_mode":"Tab","space_count":99}"#)
                .unwrap();
        assert_eq!(settings.normalized().space_count, 8);
    }
}
