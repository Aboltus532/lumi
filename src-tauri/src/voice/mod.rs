//! Voice: microphone → whisper.cpp → chat, and replies → local or cloud speech.

pub mod cloud;
pub mod components;
pub mod neural;
mod player;
pub mod recorder;
pub mod stt;
pub mod tts;

use crate::settings::VoiceSettings;
use serde::Serialize;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::Mutex,
};
use tauri::{AppHandle, Emitter};

/// Hard cap on one utterance, so a stuck key cannot record forever.
const MAX_SECONDS: u32 = 60;

pub const EVENT_STATE: &str = "voice-state";
/// Loudness of Lumi's speech (0..1), for the avatar's mouth.
pub const EVENT_LEVEL: &str = "speech-level";
pub const EVENT_SPEECH_ERROR: &str = "speech-error";
pub const EVENT_TRANSCRIPT: &str = "voice-transcript";

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    Listening,
    Transcribing,
}

#[derive(Clone, Debug, Serialize)]
pub struct StateEvent {
    pub phase: Phase,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TranscriptEvent {
    pub text: String,
}

pub struct VoiceEngine {
    pub root: PathBuf,
    pub tts: tts::Tts,
    recording: Mutex<Option<recorder::Recording>>,
    downloading: Mutex<HashSet<String>>,
}

pub fn emit_state(app: &AppHandle, phase: Phase, error: Option<String>) {
    let _ = app.emit(EVENT_STATE, StateEvent { phase, error });
}

impl VoiceEngine {
    pub fn new(app: &AppHandle, root: PathBuf) -> Self {
        let (levels, errors) = (app.clone(), app.clone());
        let tts = tts::Tts::start(
            root.clone(),
            move |level| {
                let _ = levels.emit(EVENT_LEVEL, level);
            },
            move |e| {
                let _ = errors.emit(EVENT_SPEECH_ERROR, e);
            },
        );
        Self {
            root,
            tts,
            recording: Mutex::new(None),
            downloading: Mutex::new(HashSet::new()),
        }
    }

    pub fn is_listening(&self) -> bool {
        self.recording.lock().expect("recording lock poisoned").is_some()
    }

    /// Paths of whisper-cli.exe and the selected model, or a message saying what to download.
    fn stt_paths(&self, cfg: &VoiceSettings) -> Result<(PathBuf, PathBuf), String> {
        let missing = || "Распознавание речи не установлено: скачайте whisper.cpp и модель в «Настройки → Голос».".to_string();
        let cli = components::find("whisper-cli").expect("catalog has whisper-cli");
        let model = components::find(&cfg.stt_model)
            .filter(|c| matches!(c.kind, components::Kind::File { .. }))
            .unwrap_or_else(|| components::find("stt-base").expect("catalog has stt-base"));
        if !components::is_installed(&self.root, cli) || !components::is_installed(&self.root, model) {
            return Err(missing());
        }
        let cli_path = components::find_file(&self.root.join("whisper"), "whisper-cli.exe")
            .ok_or("В архиве whisper.cpp не найден whisper-cli.exe — скачайте компонент заново.")?;
        let components::Kind::File { dest } = model.kind else { unreachable!() };
        Ok((cli_path, self.root.join(dest)))
    }

    pub fn start_listening(&self, app: &AppHandle, cfg: &VoiceSettings) -> Result<(), String> {
        let mut slot = self.recording.lock().expect("recording lock poisoned");
        if slot.is_some() {
            return Ok(()); // held key repeats the press; keep the current recording
        }
        self.stt_paths(cfg)?; // fail before the user starts talking
        self.tts.stop(); // talking over Lumi interrupts her
        *slot = Some(recorder::Recording::start(MAX_SECONDS)?);
        emit_state(app, Phase::Listening, None);
        Ok(())
    }

    /// Stops recording and transcribes in the background; the text arrives as an event.
    pub fn finish_listening(&self, app: &AppHandle, cfg: &VoiceSettings) {
        let Some(recording) = self.recording.lock().expect("recording lock poisoned").take() else {
            return;
        };
        let paths = self.stt_paths(cfg);
        let language = cfg.language.clone();
        let app = app.clone();
        emit_state(&app, Phase::Transcribing, None);
        tauri::async_runtime::spawn_blocking(move || {
            let result = recording.finish().and_then(|audio| {
                let (cli, model) = paths?;
                stt::transcribe(&cli, &model, &language, &audio)
            });
            match result {
                Ok(text) => {
                    if !text.is_empty() {
                        let _ = app.emit(EVENT_TRANSCRIPT, TranscriptEvent { text });
                    }
                    emit_state(&app, Phase::Idle, None);
                }
                Err(e) => emit_state(&app, Phase::Idle, Some(e)),
            }
        });
    }

    /// Marks a component as downloading; false if it already is.
    pub fn begin_download(&self, id: &str) -> bool {
        self.downloading.lock().expect("download lock poisoned").insert(id.to_owned())
    }

    pub fn end_download(&self, id: &str) {
        self.downloading.lock().expect("download lock poisoned").remove(id);
    }
}
