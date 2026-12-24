//! Neural voices: sherpa-onnx (Piper VITS models) in a separate `lumi --tts-worker` process.
//!
//! The worker runs inside the voice's folder and opens models by relative names, because the
//! native library mishandles non-ASCII paths. A crash there cannot take Lumi down.

use serde::{Deserialize, Serialize};
use std::{
    ffi::{c_char, c_void, CString},
    io::{BufRead, Read, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    ptr,
};

pub const WORKER_FLAG: &str = "--tts-worker";
const MAX_SAMPLES: u32 = 48_000 * 120;

/// `SherpaOnnxOfflineTtsConfig` of sherpa-onnx v1.13.8, the last line with espeak-ng built in: 2.x needs an
/// external phonemizer for Piper voices. Must match the pinned library exactly.
#[repr(C)]
struct VitsConfig {
    model: *const c_char,
    lexicon: *const c_char,
    tokens: *const c_char,
    data_dir: *const c_char,
    noise_scale: f32,
    noise_scale_w: f32,
    length_scale: f32,
    dict_dir: *const c_char,
}

#[repr(C)]
struct MatchaConfig {
    paths: [*const c_char; 5],
    scales: [f32; 2],
    dict_dir: *const c_char,
}

#[repr(C)]
struct KokoroConfig {
    paths: [*const c_char; 4],
    length_scale: f32,
    more: [*const c_char; 3],
}

#[repr(C)]
struct KittenConfig {
    paths: [*const c_char; 4],
    length_scale: f32,
}

#[repr(C)]
struct ZipvoiceConfig {
    paths: [*const c_char; 6],
    scales: [f32; 4],
}

#[repr(C)]
struct PocketConfig {
    paths: [*const c_char; 7],
    cache: i32,
}

#[repr(C)]
struct SupertonicConfig {
    paths: [*const c_char; 7],
}

#[repr(C)]
struct ModelConfig {
    vits: VitsConfig,
    num_threads: i32,
    debug: i32,
    provider: *const c_char,
    matcha: MatchaConfig,
    kokoro: KokoroConfig,
    kitten: KittenConfig,
    zipvoice: ZipvoiceConfig,
    pocket: PocketConfig,
    supertonic: SupertonicConfig,
}

#[repr(C)]
struct TtsConfig {
    model: ModelConfig,
    rule_fsts: *const c_char,
    max_num_sentences: i32,
    rule_fars: *const c_char,
    silence_scale: f32,
}

#[repr(C)]
struct GenerationConfig {
    silence_scale: f32,
    speed: f32,
    sid: i32,
    reference_audio: *const f32,
    reference_audio_len: i32,
    reference_sample_rate: i32,
    reference_text: *const c_char,
    num_steps: i32,
    extra: *const c_char,
}

/// One sentence for the worker, sent as a JSON line.
#[derive(Serialize, Deserialize)]
struct Job {
    text: String,
    speaker: i32,
}

/// Supertonic has to be told the language of each sentence.
fn language(text: &str) -> &'static str {
    let has = |set: &str| text.to_lowercase().chars().any(|c| set.contains(c));
    if has("іїєґ") {
        "uk"
    } else if text.chars().any(|c| ('А'..='ё').contains(&c)) {
        "ru"
    } else {
        "en"
    }
}

#[repr(C)]
struct GeneratedAudio {
    samples: *const f32,
    n: i32,
    sample_rate: i32,
}

type Create = unsafe extern "C" fn(*const TtsConfig) -> *const c_void;
type Generate =
    unsafe extern "C" fn(*const c_void, *const c_char, *const GenerationConfig, *const c_void, *mut c_void) -> *const GeneratedAudio;
type DestroyAudio = unsafe extern "C" fn(*const GeneratedAudio);

/// Entry point of the worker: one JSON line in, `rate:u32 count:u32 samples:f32*` out.
pub fn worker_main(library: &Path) -> Result<(), String> {
    let c = |s: &str| CString::new(s).map_err(|e| e.to_string());
    let supertonic = Path::new("duration_predictor.int8.onnx").exists();
    let model = std::fs::read_dir(".")
        .map_err(|e| e.to_string())?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .find(|n| n.ends_with(".onnx"))
        .ok_or("в папке голоса нет модели .onnx")?;
    let (model, tokens, data, cpu, empty) = (c(&model)?, c("tokens.txt")?, c("espeak-ng-data")?, c("cpu")?, c("")?);
    let parts = [
        "duration_predictor.int8.onnx",
        "text_encoder.int8.onnx",
        "vector_estimator.int8.onnx",
        "vocoder.int8.onnx",
        "tts.json",
        "unicode_indexer.bin",
        "voice.bin",
    ];
    let parts = parts.map(|p| CString::new(p).expect("no zero bytes"));
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4)) as i32;
    unsafe {
        #[cfg(windows)]
        let lib: libloading::Library = {
            use libloading::os::windows::{Library, LOAD_WITH_ALTERED_SEARCH_PATH};
            // Finds onnxruntime.dll next to the library, not the older one in System32.
            Library::load_with_flags(library, LOAD_WITH_ALTERED_SEARCH_PATH).map_err(|e| e.to_string())?.into()
        };
        #[cfg(not(windows))]
        let lib = libloading::Library::new(library).map_err(|e| e.to_string())?;
        let create = lib.get::<Create>(b"SherpaOnnxCreateOfflineTts\0").map_err(|e| e.to_string())?;
        let generate = lib.get::<Generate>(b"SherpaOnnxOfflineTtsGenerateWithConfig\0").map_err(|e| e.to_string())?;
        let destroy = lib.get::<DestroyAudio>(b"SherpaOnnxDestroyOfflineTtsGeneratedAudio\0").map_err(|e| e.to_string())?;

        // Every field is a pointer or a number, so all-zero is a valid "unset" value.
        let mut cfg: TtsConfig = std::mem::zeroed();
        if supertonic {
            cfg.model.supertonic.paths = std::array::from_fn(|i| parts[i].as_ptr());
        } else {
            cfg.model.vits.model = model.as_ptr();
            cfg.model.vits.tokens = tokens.as_ptr();
            cfg.model.vits.data_dir = data.as_ptr();
            cfg.model.vits.lexicon = empty.as_ptr();
            cfg.model.vits.dict_dir = empty.as_ptr();
            cfg.model.vits.noise_scale = 0.667;
            cfg.model.vits.noise_scale_w = 0.8;
            cfg.model.vits.length_scale = 1.0;
        }
        cfg.model.num_threads = threads;
        cfg.model.provider = cpu.as_ptr();
        cfg.max_num_sentences = 1;
        cfg.silence_scale = 0.2;
        let tts = create(&cfg);
        if tts.is_null() {
            return Err("sherpa-onnx не смогла загрузить голос".into());
        }

        let mut out = std::io::stdout().lock();
        for line in std::io::stdin().lock().lines() {
            let line = line.map_err(|e| e.to_string())?;
            let job: Job = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            let text = c(&job.text.replace('\0', " "))?;
            let extra = c(&format!(r#"{{"lang":"{}"}}"#, language(&job.text)))?;
            let mut options: GenerationConfig = std::mem::zeroed();
            options.silence_scale = 0.2;
            options.speed = 1.0;
            options.sid = job.speaker;
            options.num_steps = 8;
            options.extra = extra.as_ptr();
            let audio = generate(tts, text.as_ptr(), &options, ptr::null(), ptr::null_mut());
            let (rate, samples): (u32, &[f32]) = match audio.as_ref() {
                Some(a) if a.n > 0 && !a.samples.is_null() => {
                    (a.sample_rate as u32, std::slice::from_raw_parts(a.samples, a.n as usize))
                }
                _ => (0, &[]),
            };
            let mut bytes = Vec::with_capacity(8 + samples.len() * 4);
            bytes.extend(rate.to_le_bytes());
            bytes.extend((samples.len() as u32).to_le_bytes());
            samples.iter().for_each(|s| bytes.extend(s.to_le_bytes()));
            if audio != ptr::null() {
                destroy(audio);
            }
            out.write_all(&bytes).and_then(|_| out.flush()).map_err(|e| e.to_string())?;
        }
        std::mem::forget(lib); // the process is about to end; unloading ONNX Runtime gains nothing
    }
    Ok(())
}

/// A running worker with one loaded voice.
pub struct Worker {
    pub voice: String,
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl Worker {
    pub fn start(voice: &str, library: &Path, voice_dir: &Path) -> Result<Self, String> {
        let exe = match std::env::var_os("LUMI_TEST_WORKER") {
            Some(p) if cfg!(test) => p.into(),
            _ => std::env::current_exe().map_err(|e| e.to_string())?,
        };
        let mut cmd = Command::new(exe);
        cmd.arg(WORKER_FLAG).arg(library).current_dir(voice_dir);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn().map_err(|e| format!("Не удалось запустить синтез речи: {e}"))?;
        let (stdin, stdout) = (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"));
        Ok(Self { voice: voice.into(), child, stdin, stdout })
    }

    pub fn synthesize(&mut self, text: &str, speaker: i32) -> Result<(Vec<f32>, u32), String> {
        let fail = |_| "Нейронный голос перестал отвечать".to_string();
        let line = serde_json::to_string(&Job { text: text.into(), speaker }).map_err(|e| e.to_string())?;
        self.stdin.write_all(format!("{line}\n").as_bytes()).and_then(|_| self.stdin.flush()).map_err(fail)?;
        let mut head = [0u8; 8];
        self.stdout.read_exact(&mut head).map_err(fail)?;
        let rate = u32::from_le_bytes(head[..4].try_into().unwrap());
        let count = u32::from_le_bytes(head[4..].try_into().unwrap());
        if count > MAX_SAMPLES {
            return Err("Нейронный голос вернул неверные данные".into());
        }
        let mut body = vec![0u8; count as usize * 4];
        self.stdout.read_exact(&mut body).map_err(fail)?;
        Ok((body.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect(), rate))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn language_is_guessed_from_letters() {
        for (text, lang) in [("Привет", "ru"), ("ё", "ru"), ("Їжак", "uk"), ("Hello, 5!", "en"), ("Запускаю Portal 2", "ru")] {
            assert_eq!(super::language(text), lang, "{text}");
        }
    }
}
