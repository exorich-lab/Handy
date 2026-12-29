//! Persistent settings compatible with Handy's `settings_store.json` in
//! `~/Library/Application Support/com.pais.handy`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

pub fn app_data_dir() -> PathBuf {
    let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("com.pais.handy");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn models_dir() -> PathBuf {
    let dir = app_data_dir().join("models");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn recordings_dir() -> PathBuf {
    let dir = app_data_dir().join("recordings");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn settings_file_path() -> PathBuf {
    app_data_dir().join("settings_store.json")
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ShortcutBinding {
    pub id: String,
    pub name: String,
    pub description: String,
    pub default_binding: String,
    pub current_binding: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutActivation {
    #[default]
    Toggle,
    PushToTalk,
    HoldOrToggle,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum OverlayPosition {
    None,
    Top,
    #[default]
    Bottom,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum OverlayStyle {
    None,
    Minimal,
    #[default]
    Live,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SoundTheme {
    #[default]
    Marimba,
    Pop,
    Custom,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ModelUnloadTimeout {
    #[default]
    Never,
    Immediately,
    Min2,
    Min5,
    Min10,
    Min15,
    Hour1,
    Sec5,
}

impl ModelUnloadTimeout {
    pub fn to_seconds(self) -> Option<u64> {
        match self {
            Self::Never => None,
            Self::Immediately => Some(0),
            Self::Sec5 => Some(5),
            Self::Min2 => Some(120),
            Self::Min5 => Some(300),
            Self::Min10 => Some(600),
            Self::Min15 => Some(900),
            Self::Hour1 => Some(3600),
        }
    }

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::Never => "Never",
            Self::Immediately => "Immediately",
            Self::Sec5 => "5 seconds",
            Self::Min2 => "2 minutes",
            Self::Min5 => "5 minutes",
            Self::Min10 => "10 minutes",
            Self::Min15 => "15 minutes",
            Self::Hour1 => "1 hour",
        }
    }

    #[allow(dead_code)]
    pub const ALL: &'static [Self] = &[
        Self::Never,
        Self::Immediately,
        Self::Min2,
        Self::Min5,
        Self::Min10,
        Self::Min15,
        Self::Hour1,
    ];
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PasteMethod {
    #[default]
    CtrlV,
    Direct,
    None,
}

impl PasteMethod {
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::CtrlV => "Clipboard (Cmd+V)",
            Self::Direct => "Direct typing",
            Self::None => "Clipboard only (don't paste)",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardHandling {
    #[default]
    DontModify,
    CopyToClipboard,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AutoSubmitKey {
    #[default]
    Enter,
    CtrlEnter,
    CmdEnter,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiLanguage {
    #[default]
    Auto,
    Ru,
    En,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TranscribeAccelerator {
    #[default]
    Auto,
    Cpu,
    Gpu,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ChineseScript {
    #[default]
    Auto,
    Simplified,
    Traditional,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct LLMPrompt {
    pub id: String,
    pub name: String,
    pub prompt: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PostProcessProvider {
    pub id: String,
    pub label: String,
    pub base_url: String,
    #[serde(default)]
    pub allow_base_url_edit: bool,
    #[serde(default)]
    pub models_endpoint: Option<String>,
    #[serde(default)]
    pub supports_structured_output: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct AppSettings {
    #[serde(default = "default_bindings")]
    pub bindings: HashMap<String, ShortcutBinding>,
    #[serde(default)]
    pub shortcut_activation: ShortcutActivation,
    #[serde(default = "default_hold_threshold_ms")]
    pub hold_threshold_ms: u64,
    #[serde(default = "default_true")]
    pub audio_feedback: bool,
    #[serde(default = "default_volume")]
    pub audio_feedback_volume: f32,
    #[serde(default)]
    pub sound_theme: SoundTheme,
    #[serde(default)]
    pub start_hidden: bool,
    #[serde(default)]
    pub selected_model: String,
    #[serde(default)]
    pub selected_microphone: Option<String>,
    #[serde(default)]
    pub translate_to_english: bool,
    #[serde(default = "default_language")]
    pub selected_language: String,
    #[serde(default = "default_spoken_languages")]
    pub spoken_languages: Vec<String>,
    #[serde(default)]
    pub overlay_position: OverlayPosition,
    #[serde(default)]
    pub overlay_style: OverlayStyle,
    #[serde(default)]
    pub custom_words: Vec<String>,
    #[serde(default)]
    pub model_unload_timeout: ModelUnloadTimeout,
    #[serde(default = "default_history_limit")]
    pub history_limit: usize,
    #[serde(default)]
    pub paste_method: PasteMethod,
    #[serde(default)]
    pub clipboard_handling: ClipboardHandling,
    #[serde(default)]
    pub auto_submit: bool,
    #[serde(default)]
    pub auto_submit_key: AutoSubmitKey,
    #[serde(default)]
    pub post_process_enabled: bool,
    #[serde(default = "default_provider_id")]
    pub post_process_provider_id: String,
    #[serde(default = "default_providers")]
    pub post_process_providers: Vec<PostProcessProvider>,
    #[serde(default)]
    pub post_process_api_keys: HashMap<String, String>,
    #[serde(default = "default_provider_models")]
    pub post_process_models: HashMap<String, String>,
    #[serde(default = "default_prompts")]
    pub post_process_prompts: Vec<LLMPrompt>,
    #[serde(default = "default_selected_prompt")]
    pub post_process_selected_prompt_id: Option<String>,
    #[serde(default)]
    pub mute_while_recording: bool,
    #[serde(default)]
    pub append_trailing_space: bool,
    #[serde(default)]
    pub ui_language: UiLanguage,
    #[serde(default)]
    pub theme: Theme,
    #[serde(default = "default_true")]
    pub show_tray_icon: bool,
    #[serde(default = "default_paste_delay_ms")]
    pub paste_delay_ms: u64,
    #[serde(default = "default_true")]
    pub filler_word_removal_enabled: bool,
    #[serde(default)]
    pub chinese_script: ChineseScript,
    #[serde(default)]
    pub transcribe_accelerator: TranscribeAccelerator,
    #[serde(default = "default_true")]
    pub vad_enabled: bool,
}

fn default_true() -> bool {
    true
}
fn default_hold_threshold_ms() -> u64 {
    300
}
fn default_volume() -> f32 {
    0.8
}
fn default_language() -> String {
    "auto".to_string()
}
fn default_spoken_languages() -> Vec<String> {
    vec!["en".to_string(), "ru".to_string()]
}
fn default_history_limit() -> usize {
    50
}
fn default_paste_delay_ms() -> u64 {
    60
}
fn default_provider_id() -> String {
    "openai".to_string()
}
fn default_selected_prompt() -> Option<String> {
    Some("default_improve_transcriptions".to_string())
}

pub fn default_bindings() -> HashMap<String, ShortcutBinding> {
    let mut map = HashMap::new();
    map.insert(
        "transcribe".to_string(),
        ShortcutBinding {
            id: "transcribe".into(),
            name: "Transcribe".into(),
            description: "Start or stop voice dictation".into(),
            default_binding: "option+space".into(),
            current_binding: "option+space".into(),
        },
    );
    map.insert(
        "transcribe_with_post_process".to_string(),
        ShortcutBinding {
            id: "transcribe_with_post_process".into(),
            name: "Transcribe with Post-Processing".into(),
            description: "Dictate and polish with AI".into(),
            default_binding: "option+shift+space".into(),
            current_binding: "option+shift+space".into(),
        },
    );
    map.insert(
        "cancel".to_string(),
        ShortcutBinding {
            id: "cancel".into(),
            name: "Cancel".into(),
            description: "Cancel active recording or transcription".into(),
            default_binding: "escape".into(),
            current_binding: "escape".into(),
        },
    );
    map
}

pub fn default_providers() -> Vec<PostProcessProvider> {
    vec![
        PostProcessProvider {
            id: "openai".into(),
            label: "OpenAI".into(),
            base_url: "https://api.openai.com/v1".into(),
            allow_base_url_edit: false,
            models_endpoint: Some("/models".into()),
            supports_structured_output: true,
        },
        PostProcessProvider {
            id: "openrouter".into(),
            label: "OpenRouter".into(),
            base_url: "https://openrouter.ai/api/v1".into(),
            allow_base_url_edit: false,
            models_endpoint: Some("/models".into()),
            supports_structured_output: true,
        },
        PostProcessProvider {
            id: "anthropic".into(),
            label: "Anthropic".into(),
            base_url: "https://api.anthropic.com/v1".into(),
            allow_base_url_edit: false,
            models_endpoint: Some("/models".into()),
            supports_structured_output: false,
        },
        PostProcessProvider {
            id: "groq".into(),
            label: "Groq".into(),
            base_url: "https://api.groq.com/openai/v1".into(),
            allow_base_url_edit: false,
            models_endpoint: Some("/models".into()),
            supports_structured_output: true,
        },
        PostProcessProvider {
            id: "cerebras".into(),
            label: "Cerebras".into(),
            base_url: "https://api.cerebras.ai/v1".into(),
            allow_base_url_edit: false,
            models_endpoint: Some("/models".into()),
            supports_structured_output: true,
        },
        PostProcessProvider {
            id: "ollama".into(),
            label: "Ollama (Local)".into(),
            base_url: "http://localhost:11434/v1".into(),
            allow_base_url_edit: true,
            models_endpoint: Some("/models".into()),
            supports_structured_output: false,
        },
        PostProcessProvider {
            id: "custom".into(),
            label: "Custom OpenAI-Compatible".into(),
            base_url: "http://localhost:8080/v1".into(),
            allow_base_url_edit: true,
            models_endpoint: Some("/models".into()),
            supports_structured_output: false,
        },
    ]
}

fn default_provider_models() -> HashMap<String, String> {
    HashMap::from([
        ("openai".into(), "gpt-4o-mini".into()),
        ("openrouter".into(), "openai/gpt-4o-mini".into()),
        ("anthropic".into(), "claude-3-5-haiku-latest".into()),
        ("groq".into(), "llama-3.3-70b-versatile".into()),
        ("cerebras".into(), "llama-3.3-70b".into()),
        ("ollama".into(), "llama3.2".into()),
        ("custom".into(), "".into()),
    ])
}

pub fn default_prompts() -> Vec<LLMPrompt> {
    vec![
        LLMPrompt {
            id: "default_improve_transcriptions".into(),
            name: "Clean & Polish".into(),
            prompt: "Clean this transcript: fix punctuation, capitalization, and obvious speech-to-text errors while preserving the exact meaning, language, and tone. Return only the cleaned text:\n\n${output}".into(),
        },
        LLMPrompt {
            id: "concise_email".into(),
            name: "Concise Message".into(),
            prompt: "Rewrite this dictated transcript as a clear, concise message in the same language. Preserve all facts and return only the rewritten text:\n\n${output}".into(),
        },
        LLMPrompt {
            id: "bullet_notes".into(),
            name: "Bullet Summary".into(),
            prompt: "Turn this dictated transcript into concise bullet points in the same language. Return only the bullets:\n\n${output}".into(),
        },
    ]
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            bindings: default_bindings(),
            shortcut_activation: ShortcutActivation::default(),
            hold_threshold_ms: default_hold_threshold_ms(),
            audio_feedback: true,
            audio_feedback_volume: default_volume(),
            sound_theme: SoundTheme::default(),
            start_hidden: false,
            selected_model: String::new(),
            selected_microphone: None,
            translate_to_english: false,
            selected_language: default_language(),
            spoken_languages: default_spoken_languages(),
            overlay_position: OverlayPosition::Bottom,
            overlay_style: OverlayStyle::Live,
            custom_words: Vec::new(),
            model_unload_timeout: ModelUnloadTimeout::Never,
            history_limit: default_history_limit(),
            paste_method: PasteMethod::CtrlV,
            clipboard_handling: ClipboardHandling::DontModify,
            auto_submit: false,
            auto_submit_key: AutoSubmitKey::Enter,
            post_process_enabled: false,
            post_process_provider_id: default_provider_id(),
            post_process_providers: default_providers(),
            post_process_api_keys: HashMap::new(),
            post_process_models: default_provider_models(),
            post_process_prompts: default_prompts(),
            post_process_selected_prompt_id: default_selected_prompt(),
            mute_while_recording: false,
            append_trailing_space: false,
            ui_language: UiLanguage::Auto,
            theme: Theme::System,
            show_tray_icon: true,
            paste_delay_ms: default_paste_delay_ms(),
            filler_word_removal_enabled: true,
            chinese_script: ChineseScript::Auto,
            transcribe_accelerator: TranscribeAccelerator::Auto,
            vad_enabled: true,
        }
    }
}

impl AppSettings {
    pub fn load() -> Self {
        let path = settings_file_path();
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return Self::default();
        };
        // tauri-plugin-store wraps settings under `{ "settings": { ... } }`.
        let inner = val.get("settings").cloned().unwrap_or(val);
        let mut settings: AppSettings = serde_json::from_value(inner).unwrap_or_default();
        for (k, v) in default_bindings() {
            settings.bindings.entry(k).or_insert(v);
        }
        if settings.post_process_providers.is_empty() {
            settings.post_process_providers = default_providers();
        }
        if settings.post_process_prompts.is_empty() {
            settings.post_process_prompts = default_prompts();
        }
        settings
    }

    pub fn save(&self) {
        let path = settings_file_path();
        // Preserve any extra keys in tauri-plugin-store's JSON object.
        let mut root = fs::read_to_string(&path)
            .ok()
            .and_then(|s| {
                serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&s).ok()
            })
            .unwrap_or_default();
        if let Ok(serialized) = serde_json::to_value(self) {
            root.insert("settings".to_string(), serialized);
            if let Ok(pretty) = serde_json::to_string_pretty(&root) {
                let tmp = path.with_extension("json.tmp");
                if fs::write(&tmp, pretty).is_ok() {
                    let _ = fs::rename(&tmp, &path);
                }
            }
        }
    }

    pub fn active_provider(&self) -> Option<&PostProcessProvider> {
        self.post_process_providers
            .iter()
            .find(|p| p.id == self.post_process_provider_id)
            .or_else(|| self.post_process_providers.first())
    }

    pub fn active_prompt(&self) -> Option<&LLMPrompt> {
        self.post_process_selected_prompt_id
            .as_deref()
            .and_then(|id| self.post_process_prompts.iter().find(|p| p.id == id))
            .or_else(|| self.post_process_prompts.first())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_and_tauri_store_compat() {
        let s = AppSettings::default();
        let json = serde_json::to_string(&s).expect("serialize settings");
        let parsed: AppSettings = serde_json::from_str(&json).expect("deserialize settings");
        assert!(!parsed.selected_language.is_empty());
        assert!(parsed.bindings.contains_key("transcribe"));
        assert!(!parsed.post_process_providers.is_empty());

        // Partial legacy Handy JSON with extra unknown fields still loads cleanly.
        let legacy = r#"{"selected_model": "TelegramMessenger/TinyASR/en-ru-uk.tzf.gz", "unknown_future_key": 42}"#;
        let loaded: AppSettings = serde_json::from_str(legacy).expect("legacy parse");
        assert_eq!(
            loaded.selected_model,
            "TelegramMessenger/TinyASR/en-ru-uk.tzf.gz"
        );
    }
}
