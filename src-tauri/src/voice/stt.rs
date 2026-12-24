//! Speech-to-text through the whisper.cpp command-line program.

use super::recorder::{resample, Captured};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU32, Ordering},
};

pub const WHISPER_RATE: u32 = 16_000;
/// Recordings shorter than this are treated as an accidental tap.
const MIN_SECONDS: f32 = 0.35;

/// Writes 16 kHz mono 16-bit PCM, the input whisper.cpp expects.
pub fn write_wav(path: &Path, samples: &[f32]) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: WHISPER_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    for &s in samples {
        writer
            .write_sample((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
            .map_err(|e| e.to_string())?;
    }
    writer.finalize().map_err(|e| e.to_string())
}

/// Joins whisper-cli output lines and drops non-speech markers like `[BLANK_AUDIO]` or `(музыка)`.
pub fn clean_transcript(stdout: &str) -> String {
    stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .filter(|l| !((l.starts_with('[') && l.ends_with(']')) || (l.starts_with('(') && l.ends_with(')'))))
        .collect::<Vec<_>>()
        .join(" ")
}

fn temp_wav(dir: &Path) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    dir.join(format!(
        "lumi-{}-{}.wav",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Transcribes a recording. Returns an empty string for silence or a too-short tap.
pub fn transcribe(cli: &Path, model: &Path, language: &str, audio: &Captured) -> Result<String, String> {
    if (audio.samples.len() as f32) < audio.sample_rate as f32 * MIN_SECONDS {
        return Ok(String::new());
    }
    let samples = resample(&audio.samples, audio.sample_rate, WHISPER_RATE);
    // whisper-cli crashes on a model path with non-ASCII characters (e.g. a Cyrillic user name),
    // so run it from the model's folder and pass bare file names.
    let (Some(dir), Some(model_name)) = (model.parent(), model.file_name()) else {
        return Err(format!("Неверный путь к модели: {}", model.display()));
    };
    let wav = temp_wav(dir);
    let wav_name = wav.file_name().expect("temp_wav always has a file name");
    write_wav(&wav, &samples)?;

    let threads = std::thread::available_parallelism().map(|n| n.get().min(8)).unwrap_or(4);
    let mut cmd = Command::new(cli);
    cmd.current_dir(dir).arg("-m").arg(model_name).arg("-f").arg(wav_name);
    cmd.args(["-l", language, "-t", &threads.to_string(), "-nt", "-np"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.output();
    let _ = std::fs::remove_file(&wav);
    let output = output.map_err(|e| format!("Не удалось запустить whisper-cli: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "whisper-cli завершился с кодом {}: {}",
            output.status,
            stderr.lines().rev().take(3).collect::<Vec<_>>().join(" | ")
        ));
    }
    Ok(clean_transcript(&String::from_utf8_lossy(&output.stdout)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_drops_markers_and_joins_lines() {
        let raw = "\n [BLANK_AUDIO]\n Привет, Lumi.\n (музыка)\n Какая погода?\n";
        assert_eq!(clean_transcript(raw), "Привет, Lumi. Какая погода?");
        assert_eq!(clean_transcript(" [BLANK_AUDIO]\n"), "");
    }

    #[test]
    fn wav_has_expected_header_and_length() {
        let path = temp_wav(&std::env::temp_dir());
        write_wav(&path, &vec![0.25; 1600]).unwrap();
        let reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().sample_rate, WHISPER_RATE);
        assert_eq!(reader.spec().channels, 1);
        assert_eq!(reader.len(), 1600);
        drop(reader);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn short_tap_is_ignored_without_running_whisper() {
        let tap = Captured { samples: vec![0.0; 1000], sample_rate: 48_000 };
        let out = transcribe(Path::new("does-not-exist.exe"), Path::new("none.bin"), "ru", &tap);
        assert_eq!(out.unwrap(), "");
    }

    /// Real recognition from a non-ASCII folder. Set LUMI_TEST_CLI, LUMI_TEST_MODEL and
    /// LUMI_TEST_WAV (16-bit mono speech), then `cargo test -- --ignored transcribes_real`.
    #[test]
    #[ignore]
    fn transcribes_real_speech_from_cyrillic_path() {
        let var = |name: &str| PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("set {name}")));
        let dir = std::env::temp_dir().join(format!("lumi-тест-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let model = dir.join("model.bin");
        std::fs::copy(var("LUMI_TEST_MODEL"), &model).unwrap();
        let mut reader = hound::WavReader::open(var("LUMI_TEST_WAV")).unwrap();
        let sample_rate = reader.spec().sample_rate;
        let samples = reader.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
        let text = transcribe(&var("LUMI_TEST_CLI"), &model, "auto", &Captured { samples, sample_rate });
        std::fs::remove_dir_all(&dir).unwrap();
        let text = text.unwrap();
        println!("transcript: {text}");
        assert!(!text.is_empty());
        assert!(!text.contains("read_audio_data"), "log lines leaked into the transcript: {text}");
    }
}
