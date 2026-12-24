use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::PathBuf, sync::RwLock};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// Ollama's native API (`/api/chat`).
    Ollama,
    /// Any OpenAI-compatible server: LM Studio, llama.cpp server, OpenRouter, ...
    OpenAiCompatible,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub provider: ProviderKind,
    pub base_url: String,
    pub model: String,
    pub system_prompt: String,
    pub temperature: f32,
    pub voice: VoiceSettings,
    pub avatar: AvatarSettings,
    pub reactions: ReactionSettings,
    pub persona: PersonaSettings,
    pub vision: VisionSettings,
    /// Ask GitHub for a newer version when Lumi starts.
    pub check_updates: bool,
    /// Lets the model call tools; every tool with side effects still asks first.
    pub tools_enabled: bool,
    pub mcp_servers: BTreeMap<String, crate::mcp::ServerConfig>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            provider: ProviderKind::Ollama,
            base_url: "http://localhost:11434".into(),
            model: "llama3.2".into(),
            system_prompt: "Ты — Lumi, дружелюбный ассистент на компьютере пользователя. \
                            Отвечай кратко и по делу, на языке пользователя."
                .into(),
            temperature: 0.7,
            voice: VoiceSettings::default(),
            avatar: AvatarSettings::default(),
            reactions: ReactionSettings::default(),
            persona: PersonaSettings::default(),
            vision: VisionSettings::default(),
            check_updates: true,
            tools_enabled: true,
            mcp_servers: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VoiceSettings {
    /// Component id of the Whisper model: "stt-base" or "stt-small".
    pub stt_model: String,
    /// Whisper language code, or "auto".
    pub language: String,
    pub speak_replies: bool,
    /// Local voice: an exact Windows voice name or "neural:<id>"; empty means the system default.
    pub tts_voice: String,
    /// Paid voice used instead of the local one, which then steps in when the cloud fails.
    pub cloud: CloudVoice,
    /// Loudness of speech, 0..1.
    pub volume: f32,
    /// Hold-to-talk shortcut such as "Ctrl+Shift+Space"; empty turns it off.
    pub push_to_talk: String,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            stt_model: "stt-base".into(),
            language: "auto".into(),
            speak_replies: false,
            tts_voice: String::new(),
            cloud: CloudVoice::default(),
            volume: 1.0,
            push_to_talk: "Ctrl+Shift+Space".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CloudVoice {
    /// OpenRouter speech model; empty keeps speech on this computer.
    pub model: String,
    pub voice: String,
    /// Tell the voice the mood of each reply.
    pub mood: bool,
}

impl Default for CloudVoice {
    fn default() -> Self {
        Self { model: String::new(), voice: String::new(), mood: true }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AvatarSettings {
    /// Show the avatar window when Lumi starts.
    pub enabled: bool,
    /// Chosen character: a catalogue id or `file:<name>.vrm`; empty until the first choice.
    pub character: String,
    /// Mouse clicks go through the avatar to whatever is behind it.
    pub click_through: bool,
}

/// Experimental: a separate personality for each character.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PersonaSettings {
    pub enabled: bool,
    /// Personality text by character id.
    pub texts: BTreeMap<String, String>,
}

/// Looking at the game's window.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VisionSettings {
    pub enabled: bool,
    /// Program names of the games Lumi may look at.
    pub games: Vec<String>,
    pub every_seconds: u32,
    /// Pictures a day, so a forgotten switch cannot run up a bill.
    pub daily_looks: u32,
    /// A model on the same server as the chat; empty means the chat model.
    pub model: String,
}

impl Default for VisionSettings {
    fn default() -> Self {
        Self { enabled: false, games: vec![], every_seconds: 30, daily_looks: 500, model: String::new() }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReactionMode {
    Off,
    /// Ready-made phrases, nothing leaves the computer.
    #[default]
    Phrases,
    /// The chosen model comes up with a line; it learns the game's name and the time played.
    Ai,
}

/// How the character reacts to games the user plays.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ReactionSettings {
    pub games: ReactionMode,
    /// Minutes between remarks during a long session; 0 keeps quiet until the end.
    pub every_minutes: u32,
    /// Say reactions aloud, not only in a speech bubble.
    pub speak: bool,
    /// Program names the user marked as games, or as not games (lower case, "game.exe").
    pub added: Vec<String>,
    pub ignored: Vec<String>,
}

impl Default for ReactionSettings {
    fn default() -> Self {
        Self { games: ReactionMode::Phrases, every_minutes: 45, speak: true, added: vec![], ignored: vec![] }
    }
}

/// Settings kept in memory and persisted as JSON in the app config folder.
pub struct SettingsStore {
    path: PathBuf,
    current: RwLock<Settings>,
}

impl SettingsStore {
    pub fn load(dir: PathBuf) -> Self {
        let path = dir.join("settings.json");
        let current = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self { path, current: RwLock::new(current) }
    }

    pub fn get(&self) -> Settings {
        self.current.read().expect("settings lock poisoned").clone()
    }

    pub fn save(&self, settings: Settings) -> io::Result<()> {
        self.update(|s| *s = settings).map(|_| ())
    }

    /// Changes part of the settings. The lock is held to the end, so simultaneous
    /// changes neither lose each other nor fight over the temp file.
    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> io::Result<Settings> {
        let mut current = self.current.write().expect("settings lock poisoned");
        let mut settings = current.clone();
        change(&mut settings);
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        // Write to a temp file first so a crash never leaves a half-written settings.json.
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(&settings).map_err(io::Error::other)?)?;
        fs::rename(&tmp, &self.path)?;
        *current = settings.clone();
        Ok(settings)
    }
}

/// Lumi Lite is a separate program with its own keys; so is a test build.
const KEYRING_SERVICE: &str = match option_env!("LUMI_TEST_KEYRING") {
    Some(name) => name,
    None if cfg!(feature = "lite") => "app.lumi.lite",
    None => "app.lumi.assistant",
};
const CHAT_KEY: &str = "api_key";
const SPEECH_KEY: &str = "speech_key";

fn read_key(user: &str) -> keyring::Result<Option<String>> {
    match keyring::Entry::new(KEYRING_SERVICE, user)?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Stores the key, or removes it when `key` is empty.
fn write_key(user: &str, key: &str) -> keyring::Result<()> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, user)?;
    if key.is_empty() {
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e),
        }
    } else {
        entry.set_password(key)
    }
}

/// Reads the chat provider's API key from Windows Credential Manager.
pub fn api_key() -> keyring::Result<Option<String>> {
    read_key(CHAT_KEY)
}

pub fn set_api_key(key: &str) -> keyring::Result<()> {
    write_key(CHAT_KEY, key)
}

/// A separate OpenRouter key for cloud voices.
pub fn speech_key() -> keyring::Result<Option<String>> {
    read_key(SPEECH_KEY)
}

pub fn set_speech_key(key: &str) -> keyring::Result<()> {
    write_key(SPEECH_KEY, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{"model":"qwen3"}"#).unwrap();
        assert_eq!(s.model, "qwen3");
        assert_eq!(s.provider, ProviderKind::Ollama);
        assert_eq!(s.base_url, Settings::default().base_url);
        // A 0.1 settings file has no voice section at all.
        assert_eq!(s.voice, VoiceSettings::default());
        assert!(s.tools_enabled && s.mcp_servers.is_empty() && !s.avatar.enabled);
    }

    #[test]
    fn save_and_reload_round_trip() {
        let dir = std::env::temp_dir().join(format!("lumi-settings-test-{}", std::process::id()));
        let store = SettingsStore::load(dir.clone());
        let mut s = store.get();
        s.provider = ProviderKind::OpenAiCompatible;
        s.base_url = "http://localhost:1234/v1".into();
        store.save(s.clone()).unwrap();
        assert_eq!(SettingsStore::load(dir.clone()).get(), s);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn simultaneous_changes_are_all_kept() {
        let dir = std::env::temp_dir().join(format!("lumi-settings-race-{}", std::process::id()));
        let store = SettingsStore::load(dir.clone());
        std::thread::scope(|scope| {
            for i in 0..16 {
                let store = &store;
                scope.spawn(move || store.update(|s| drop(s.persona.texts.insert(i.to_string(), "x".into()))).unwrap());
            }
        });
        assert_eq!(SettingsStore::load(dir.clone()).get().persona.texts.len(), 16);
        fs::remove_dir_all(dir).unwrap();
    }
}
