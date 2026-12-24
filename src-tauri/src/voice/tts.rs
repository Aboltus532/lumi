//! Text-to-speech: Windows voices (SAPI 5) and neural voices, rendered to samples and played
//! by [`Player`]. Cloud voices are fetched ahead and fall back to a local one. Plus sentence splitting so a streamed reply starts speaking early.

use super::{cloud, components, neural, player::Player};
use crate::settings::{CloudVoice, Settings};
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

type Audio = Result<(Vec<f32>, u32), String>;

/// Sentences requested from the cloud at once: the next one is ready when the current one ends.
const CLOUD_AT_ONCE: usize = 2;
/// After a cloud failure the rest of the reply is spoken locally, for at most this long.
const CLOUD_PAUSE: Duration = Duration::from_secs(60);

/// Speakers of the Supertonic model, named by how they sound (measured pitch in Hz).
const SUPERTONIC: [(i32, &str); 10] = [
    (0, "Supertonic 1, женский высокий"),   // 238
    (1, "Supertonic 2, женский звонкий"),   // 259
    (2, "Supertonic 3, женский"),           // 192
    (3, "Supertonic 4, женский быстрый"),   // 192
    (4, "Supertonic 5, женский низкий"),    // 173
    (5, "Supertonic 6, средний"),           // 173
    (6, "Supertonic 7, мужской"),           // 122
    (7, "Supertonic 8, мужской низкий"),    // 94
    (8, "Supertonic 9, мужской спокойный"), // 124
    (9, "Supertonic 10, мужской глубокий"), // 92
];
/// Prefix of neural voice names in settings, e.g. "neural:tts-denis" or "neural:tts-supertonic#6".
const NEURAL: &str = "neural:";

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct VoiceInfo {
    pub name: String,
    pub title: String,
    /// Windows language id in hex, e.g. "419" for Russian.
    pub language: String,
}

enum Command {
    Speak { generation: u64, voice: String, text: String, cloud: Option<Pending> },
    ListVoices(mpsc::Sender<Result<Vec<VoiceInfo>, String>>),
}

/// Speech on its way from the cloud.
struct Pending {
    audio: mpsc::Receiver<Audio>,
    task: tauri::async_runtime::JoinHandle<()>,
    /// Use the local voice when the cloud fails; off while the user is trying a cloud voice.
    fallback: bool,
}

#[derive(Clone, Default)]
struct Chosen {
    local: String,
    cloud: CloudVoice,
    shared_key: bool,
}

/// The generation in which the cloud failed, and when.
type Failure = Arc<Mutex<Option<(u64, Instant)>>>;

fn failed(failure: &Failure, generation: u64) -> bool {
    failure.lock().unwrap().is_some_and(|(g, at)| g == generation && at.elapsed() < CLOUD_PAUSE)
}

/// Handle to the speech thread. Cheap to clone; all COM objects stay on that thread.
#[derive(Clone)]
pub struct Tts {
    tx: mpsc::Sender<Command>,
    chosen: Arc<Mutex<Chosen>>,
    player: Player,
    root: PathBuf,
    cloud_slots: Arc<tokio::sync::Semaphore>,
    failure: Failure,
}

impl Tts {
    /// `on_error` receives problems worth showing, `on_level` the loudness for lip-sync.
    pub fn start(root: PathBuf, on_level: impl Fn(f32) + Send + 'static, on_error: impl Fn(String) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let player = Player::start(on_level);
        let failure = Failure::default();
        let (out, dir, failures) = (player.clone(), root.clone(), failure.clone());
        std::thread::Builder::new()
            .name("lumi-tts".into())
            .spawn(move || run(rx, out, dir, failures, on_error))
            .expect("failed to start speech thread");
        Self { tx, chosen: Arc::default(), player, root, cloud_slots: Arc::new(tokio::sync::Semaphore::new(CLOUD_AT_ONCE)), failure }
    }

    pub fn speak(&self, text: impl Into<String>) {
        self.speak_as(text, None);
    }

    /// Speaks with the chosen voice; `mood` is one of the character's mood tags.
    pub fn speak_as(&self, text: impl Into<String>, mood: Option<&'static str>) {
        let text = text.into();
        if text.trim().is_empty() {
            return;
        }
        let Chosen { local, cloud, shared_key } = self.chosen.lock().unwrap().clone();
        let generation = self.player.generation();
        let pending = (!cloud.model.is_empty() && !failed(&self.failure, generation))
            .then(|| self.fetch(generation, cloud, shared_key, text.clone(), mood, true));
        let _ = self.tx.send(Command::Speak { generation, voice: local, text, cloud: pending });
    }

    /// Tries a local voice.
    pub fn try_local(&self, voice: &str, text: String) {
        let _ = self.tx.send(Command::Speak { generation: self.player.generation(), voice: voice.into(), text, cloud: None });
    }

    /// Tries a cloud voice; a failure is reported instead of being covered by a local voice.
    pub fn try_cloud(&self, cloud: CloudVoice, shared_key: bool, text: String) {
        let generation = self.player.generation();
        let pending = self.fetch(generation, cloud, shared_key, text.clone(), Some("happy"), false);
        let _ = self.tx.send(Command::Speak { generation, voice: String::new(), text, cloud: Some(pending) });
    }

    fn fetch(&self, generation: u64, voice: CloudVoice, shared_key: bool, text: String, mood: Option<&'static str>, fallback: bool) -> Pending {
        let (tx, audio) = mpsc::channel();
        let (slots, player, failure) = (self.cloud_slots.clone(), self.player.clone(), self.failure.clone());
        let task = tauri::async_runtime::spawn(async move {
            let _slot = slots.acquire().await;
            // Speech stopped while waiting must not cost anything.
            if player.generation() != generation || (fallback && failed(&failure, generation)) {
                return;
            }
            let audio = cloud::synthesize(&voice, cloud::key(shared_key), &text, mood).await;
            if audio.is_err() && fallback {
                // Noted before the slot is free, so the waiting sentences are not sent; only the first failure is reported.
                let mut failure = failure.lock().unwrap();
                if failure.is_some_and(|(g, at)| g == generation && at.elapsed() < CLOUD_PAUSE) {
                    return;
                }
                *failure = Some((generation, Instant::now()));
                let _ = tx.send(audio);
            } else {
                let _ = tx.send(audio);
            }
        });
        Pending { audio, task, fallback }
    }

    pub fn stop(&self) {
        self.player.stop();
    }

    pub fn is_speaking(&self) -> bool {
        self.player.is_playing()
    }

    pub fn set_volume(&self, volume: f32) {
        self.player.set_volume(volume);
    }

    pub fn configure(&self, cfg: &Settings) {
        self.set_volume(cfg.voice.volume);
        *self.chosen.lock().unwrap() =
            Chosen { local: cfg.voice.tts_voice.clone(), cloud: cfg.voice.cloud.clone(), shared_key: cloud::shares_chat_key(cfg) };
        *self.failure.lock().unwrap() = None;
    }

    /// Installed neural voices first, then the ones built into Windows.
    pub fn voices(&self) -> Result<Vec<VoiceInfo>, String> {
        let mut all: Vec<VoiceInfo> = components::voices()
            .filter(|c| components::is_installed(&self.root, c))
            .flat_map(|c| match c.id {
                "tts-supertonic" => SUPERTONIC
                    .iter()
                    .map(|(n, title)| VoiceInfo { name: format!("{NEURAL}{}#{n}", c.id), title: (*title).into(), language: "419".into() })
                    .collect(),
                _ => vec![VoiceInfo { name: format!("{NEURAL}{}", c.id), title: c.title.into(), language: "419".into() }],
            })
            .collect();
        let (tx, rx) = mpsc::channel();
        self.tx.send(Command::ListVoices(tx)).map_err(|_| "Поток речи остановлен".to_string())?;
        all.extend(rx.recv().map_err(|_| "Поток речи не ответил".to_string())??);
        Ok(all)
    }
}

fn run(rx: mpsc::Receiver<Command>, player: Player, root: PathBuf, failure: Failure, on_error: impl Fn(String)) {
    backend::init();
    let mut worker: Option<neural::Worker> = None;
    for cmd in rx {
        match cmd {
            Command::ListVoices(reply) => {
                let _ = reply.send(backend::voices());
            }
            Command::Speak { generation, voice, text, cloud } => {
                if generation != player.generation() {
                    if let Some(pending) = cloud {
                        pending.task.abort();
                    }
                    continue; // stopped before its turn came
                }
                if let Some(pending) = cloud {
                    let answer = wait(&pending, || player.generation() == generation && !(pending.fallback && failed(&failure, generation)));
                    pending.task.abort();
                    match answer {
                        Some(Ok((samples, rate))) => {
                            player.push(generation, samples, rate);
                            continue;
                        }
                        Some(Err(e)) => {
                            on_error(e);
                            if !pending.fallback {
                                continue;
                            }
                        }
                        None => {}
                    }
                }
                if generation != player.generation() {
                    continue; // stopped while waiting for the cloud
                }
                let audio = match voice.strip_prefix(NEURAL) {
                    Some(id) => speak_neural(&mut worker, &root, id, &text),
                    None => backend::render(&voice, &text),
                };
                match audio {
                    Ok((samples, rate)) => player.push(generation, samples, rate),
                    Err(e) => on_error(e),
                }
            }
        }
    }
}

/// Waits for the cloud while `wanted`; `None` means the answer is no longer needed or never comes.
fn wait(pending: &Pending, wanted: impl Fn() -> bool) -> Option<Audio> {
    while wanted() {
        match pending.audio.recv_timeout(Duration::from_millis(50)) {
            Ok(audio) => return Some(audio),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
    // The answer may be the very failure that made waiting pointless.
    pending.audio.try_recv().ok()
}

fn speak_neural(worker: &mut Option<neural::Worker>, root: &std::path::Path, voice: &str, text: &str) -> Result<(Vec<f32>, u32), String> {
    let (id, speaker) = voice.split_once('#').map_or((voice, 0), |(id, n)| (id, n.parse().unwrap_or(0)));
    if worker.as_ref().is_none_or(|w| w.voice != id) {
        *worker = None;
        let missing = || "Нейронный голос не установлен: скачайте его в «Настройки → Голос».".to_string();
        let engine = components::find("tts-engine").filter(|c| components::is_installed(root, c)).ok_or_else(missing)?;
        let voice = components::voices().find(|c| c.id == id && components::is_installed(root, c)).ok_or_else(missing)?;
        let library = components::find_file(&root.join(engine.folder()), "sherpa-onnx-c-api.dll").ok_or_else(missing)?;
        let folder = root.join(voice.folder());
        let tokens = ["tokens.txt", "voice.bin"].iter().find_map(|f| components::find_file(&folder, f)).ok_or_else(missing)?;
        *worker = Some(neural::Worker::start(id, &library, tokens.parent().ok_or_else(missing)?)?);
    }
    let result = worker.as_mut().expect("just started").synthesize(text, speaker);
    if result.is_err() {
        *worker = None; // a fresh worker is started for the next sentence
    }
    result
}

#[cfg(windows)]
mod backend {
    use super::VoiceInfo;
    use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::{
        Media::{
            Audio::{WAVEFORMATEX, WAVE_FORMAT_PCM},
            Speech::{
                IEnumSpObjectTokens, ISpObjectToken, ISpObjectTokenCategory, ISpStream, ISpVoice, SpObjectTokenCategory,
                SpStream, SpVoice, SPCAT_VOICES, SPF_IS_NOT_XML,
            },
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, IStream, StructuredStorage::CreateStreamOnHGlobal, CLSCTX_ALL,
            COINIT_APARTMENTTHREADED, STREAM_SEEK_END, STREAM_SEEK_SET,
        },
    };

    const RATE: u32 = 22_050;
    /// SPDFID_WaveFormatEx
    const WAVE_FORMAT: windows::core::GUID = windows::core::GUID::from_u128(0xC31ADBAE_527F_4ff5_A230_F62BB61FF70C);

    /// SAPI objects are apartment-threaded: everything here runs on the speech thread.
    pub fn init() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
    }

    /// Speaks into memory instead of the speakers.
    pub fn render(name: &str, text: &str) -> Result<(Vec<f32>, u32), String> {
        render_inner(name, text).map_err(|e| format!("Синтез речи Windows недоступен: {}", e.message()))
    }

    fn render_inner(name: &str, text: &str) -> windows::core::Result<(Vec<f32>, u32)> {
        unsafe {
            let voice: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL)?;
            if !name.is_empty() {
                if let Some((token, _)) = tokens()?.into_iter().find(|(_, info)| info.name == name) {
                    voice.SetVoice(&token)?;
                }
            }
            let memory: IStream = CreateStreamOnHGlobal(Default::default(), true)?;
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: 1,
                nSamplesPerSec: RATE,
                nAvgBytesPerSec: RATE * 2,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let stream: ISpStream = CoCreateInstance(&SpStream, None, CLSCTX_ALL)?;
            stream.SetBaseStream(&memory, &WAVE_FORMAT, &format)?;
            voice.SetOutput(&stream.cast::<windows::core::IUnknown>()?, true)?;
            voice.Speak(&HSTRING::from(text), SPF_IS_NOT_XML.0 as u32, None)?;

            let mut size = 0u64;
            memory.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
            memory.Seek(0, STREAM_SEEK_SET, None)?;
            let mut bytes = vec![0u8; size as usize];
            let mut read = 0u32;
            memory.Read(bytes.as_mut_ptr().cast(), bytes.len() as u32, Some(&mut read)).ok()?;
            bytes.truncate(read as usize);
            Ok((bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect(), RATE))
        }
    }

    pub fn voices() -> Result<Vec<VoiceInfo>, String> {
        tokens().map(|t| t.into_iter().map(|(_, info)| info).collect()).map_err(|e| e.message())
    }

    fn tokens() -> windows::core::Result<Vec<(ISpObjectToken, VoiceInfo)>> {
        unsafe {
            let category: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
            category.SetId(SPCAT_VOICES, false)?;
            let tokens: IEnumSpObjectTokens = category.EnumTokens(PCWSTR::null(), PCWSTR::null())?;
            let mut count = 0u32;
            tokens.GetCount(&mut count)?;
            let mut out = Vec::new();
            for i in 0..count {
                let token = tokens.Item(i)?;
                let name = take_string(token.GetStringValue(PCWSTR::null())).unwrap_or_default();
                let language = token
                    .OpenKey(windows::core::w!("Attributes"))
                    .ok()
                    .and_then(|attrs| take_string(attrs.GetStringValue(windows::core::w!("Language"))))
                    .unwrap_or_default();
                if !name.is_empty() {
                    out.push((token, VoiceInfo { title: name.clone(), name, language }));
                }
            }
            Ok(out)
        }
    }

    /// Converts a SAPI-allocated string and frees it.
    unsafe fn take_string(value: windows::core::Result<PWSTR>) -> Option<String> {
        let ptr = value.ok()?;
        let s = ptr.to_string().ok();
        CoTaskMemFree(Some(ptr.0 as *const _));
        s
    }
}

#[cfg(not(windows))]
mod backend {
    use super::VoiceInfo;
    pub fn init() {}
    pub fn render(_: &str, _: &str) -> Result<(Vec<f32>, u32), String> {
        Err("Системный синтез речи есть только в Windows".into())
    }
    pub fn voices() -> Result<Vec<VoiceInfo>, String> {
        Ok(Vec::new())
    }
}

/// Cuts streamed text into sentences worth speaking.
#[derive(Default)]
pub struct SentenceSplitter {
    pending: String,
}

impl SentenceSplitter {
    /// Adds streamed text and returns the sentences it completed.
    pub fn push(&mut self, text: &str) -> Vec<String> {
        self.pending.push_str(text);
        let mut out = Vec::new();
        loop {
            let chars: Vec<(usize, char)> = self.pending.char_indices().collect();
            let mut cut = None;
            for (i, &(pos, ch)) in chars.iter().enumerate() {
                let next = chars.get(i + 1).map(|&(_, c)| c);
                let ends = match ch {
                    '\n' => true,
                    '.' | '!' | '?' | '…' | ';' => next.is_some_and(char::is_whitespace),
                    _ => false,
                };
                if ends {
                    cut = Some(pos + ch.len_utf8());
                    break;
                }
            }
            let Some(cut) = cut else { break };
            let sentence: String = self.pending.drain(..cut).collect();
            if let Some(s) = speakable(&sentence) {
                out.push(s);
            }
        }
        out
    }

    /// Returns whatever is left once the reply has ended.
    pub fn finish(&mut self) -> Option<String> {
        let rest = std::mem::take(&mut self.pending);
        speakable(&rest)
    }
}

/// Strips Markdown punctuation that would otherwise be read aloud; skips code-only lines.
pub fn speakable(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.starts_with("```") {
        return None;
    }
    let cleaned: String = trimmed
        .chars()
        .filter(|c| !matches!(c, '*' | '#' | '`' | '_' | '>' | '|'))
        .collect();
    let cleaned = cleaned.trim().trim_start_matches(['-', '•']).trim().to_owned();
    cleaned.chars().any(char::is_alphanumeric).then_some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_streamed_sentences() {
        let mut s = SentenceSplitter::default();
        assert!(s.push("Привет").is_empty());
        assert_eq!(s.push("! Как дела? Всё"), vec!["Привет!", "Как дела?"]);
        assert_eq!(s.push(" хорошо.\nДа"), vec!["Всё хорошо."]);
        assert_eq!(s.finish(), Some("Да".into()));
        assert_eq!(s.finish(), None);
    }

    #[test]
    fn does_not_split_numbers_or_abbreviations_without_space() {
        let mut s = SentenceSplitter::default();
        assert!(s.push("Версия 3.14 вышла").is_empty());
        assert_eq!(s.finish(), Some("Версия 3.14 вышла".into()));
    }

    /// Silent: speech is rendered to memory. Uses the voices of this machine.
    #[test]
    #[ignore]
    fn windows_voices_render_audio() {
        backend::init();
        let voices = backend::voices().expect("SAPI voice list");
        assert!(!voices.is_empty());
        for v in voices {
            let (samples, rate) = backend::render(&v.name, "Привет, hello.").unwrap();
            println!("{}: {:.2} s", v.name, samples.len() as f32 / rate as f32);
            assert!(samples.iter().any(|s| s.abs() > 0.05), "{} is silent", v.name);
        }
    }

    /// Downloads the engine and a voice, then synthesizes from a non-ASCII folder.
    /// `LUMI_TEST_WORKER=target/debug/lumi.exe cargo test -- --ignored neural_voice`
    #[tokio::test]
    #[ignore]
    async fn neural_voice_renders_audio() {
        let root = std::env::temp_dir().join(format!("lumi-голос-{}", std::process::id()));
        for id in ["tts-engine", "tts-denis", "tts-supertonic"] {
            components::install(&root, components::find(id).unwrap(), |_| {}).await.unwrap();
        }
        let mut worker = None;
        for (voice, text) in [
            ("tts-denis", "Привет! Я Люми."),
            ("tts-denis", "Вторая фраза идёт быстрее."),
            ("tts-supertonic#0", "Привет! Я рядом."),
            ("tts-supertonic#1", "Сегодня отличная погода для прогулки."),
        ] {
            let started = std::time::Instant::now();
            let (samples, rate) = speak_neural(&mut worker, &root, voice, text).unwrap();
            print!("{voice}: ");
            println!("{:.2} s of audio in {:?}", samples.len() as f32 / rate as f32, started.elapsed());
            assert!(samples.len() as u32 > rate / 2 && samples.iter().any(|s| s.abs() > 0.05));
            if let Ok(path) = std::env::var("LUMI_TEST_SAVE_WAV") {
                let s16 = crate::voice::recorder::resample(&samples, rate, 16_000);
                crate::voice::stt::write_wav(path.as_ref(), &s16).unwrap();
            }
        }
        drop(worker);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn markdown_is_cleaned() {
        assert_eq!(speakable("**Важно:** проверьте `config`"), Some("Важно: проверьте config".into()));
        assert_eq!(speakable("- пункт списка"), Some("пункт списка".into()));
        assert_eq!(speakable("```rust"), None);
        assert_eq!(speakable("---"), None);
    }
}
