//! Paid cloud voices through OpenRouter's speech API.
//!
//! Nothing is sent until the user picks a cloud voice. Prices are for display only.

use crate::settings::{self, CloudVoice, ProviderKind, Settings};
use serde::Serialize;
use serde_json::{json, Value};
use std::{io::Cursor, time::Duration};

/// A test build may point this at a local server; ordinary builds have only the real address.
const URL: &str = match option_env!("LUMI_TEST_SPEECH_URL") {
    Some(url) => url,
    None => "https://openrouter.ai/api/v1/audio/speech",
};
const OPENROUTER: &str = "https://openrouter.ai/";

/// How a model is told about the mood.
#[derive(Clone, Copy, PartialEq)]
enum Mood {
    /// `[happy]` in front of the text.
    Tag,
    /// The separate `instructions` field.
    Instructions,
    Unsupported,
}

#[derive(Serialize)]
pub struct Model {
    pub id: &'static str,
    title: &'static str,
    /// Approximate US dollars per 1000 characters, December 2026.
    price: f32,
    /// Voice id and its description.
    voices: &'static [(&'static str, &'static str)],
    /// The provider also accepts ids of voices from its own site.
    custom: bool,
    #[serde(skip)]
    mood: Mood,
    #[serde(skip)]
    format: &'static str,
}

const ELEVEN: &[(&str, &str)] = &[
    ("sarah", "Sarah, женский"), ("alice", "Alice, женский"), ("bella", "Bella, женский"), ("jessica", "Jessica, женский"),
    ("laura", "Laura, женский"), ("lily", "Lily, женский"), ("matilda", "Matilda, женский"), ("river", "River, нейтральный"),
    ("adam", "Adam, мужской"), ("bill", "Bill, мужской"), ("brian", "Brian, мужской"), ("callum", "Callum, мужской"),
    ("charlie", "Charlie, мужской"), ("chris", "Chris, мужской"), ("daniel", "Daniel, мужской"), ("eric", "Eric, мужской"),
    ("george", "George, мужской"), ("harry", "Harry, мужской"), ("liam", "Liam, мужской"), ("roger", "Roger, мужской"),
    ("will", "Will, мужской"),
];
const GEMINI: &[(&str, &str)] = &[
    ("Leda", "Leda, женский"), ("Zephyr", "Zephyr, женский"), ("Kore", "Kore, женский"), ("Aoede", "Aoede, женский"),
    ("Callirrhoe", "Callirrhoe, женский"), ("Autonoe", "Autonoe, женский"), ("Despina", "Despina, женский"),
    ("Erinome", "Erinome, женский"), ("Laomedeia", "Laomedeia, женский"), ("Achernar", "Achernar, женский"),
    ("Sulafat", "Sulafat, женский"), ("Vindemiatrix", "Vindemiatrix, женский"), ("Puck", "Puck, мужской"),
    ("Charon", "Charon, мужской"), ("Fenrir", "Fenrir, мужской"), ("Orus", "Orus, мужской"), ("Enceladus", "Enceladus, мужской"),
    ("Iapetus", "Iapetus, мужской"), ("Umbriel", "Umbriel, мужской"), ("Algieba", "Algieba, мужской"),
];

pub const MODELS: &[Model] = &[
    Model { id: "elevenlabs/eleven-v4-turbo", title: "ElevenLabs v4 Turbo", price: 0.04, voices: ELEVEN, custom: true, mood: Mood::Tag, format: "mp3" },
    Model { id: "elevenlabs/eleven-v4", title: "ElevenLabs v4", price: 0.08, voices: ELEVEN, custom: true, mood: Mood::Tag, format: "mp3" },
    Model {
        id: "microsoft/mai-voice-2.1-flash",
        title: "Microsoft MAI-Voice 2.1 Flash",
        price: 0.015,
        voices: &[
            ("ru-RU-Masha:MAI-Voice-2.1-Flash", "Masha, русский"),
            ("ru-RU-Lev:MAI-Voice-2.1-Flash", "Lev, русский"),
            ("ru-RU-Harper:MAI-Voice-2.1-Flash", "Harper, русский"),
            ("ru-RU-Grant:MAI-Voice-2.1-Flash", "Grant, русский"),
        ],
        custom: false,
        mood: Mood::Unsupported,
        format: "mp3",
    },
    Model { id: "google/gemini-3.8-flash-tts", title: "Google Gemini 3.8 Flash TTS", price: 0.02, voices: GEMINI, custom: false, mood: Mood::Instructions, format: "wav" },
    Model { id: "fish-audio/s3-pro", title: "Fish Audio S3 Pro", price: 0.015, voices: &[], custom: true, mood: Mood::Tag, format: "mp3" },
    Model { id: "fish-audio/s3-pro:free", title: "Fish Audio S3 Pro, бесплатный", price: 0.0, voices: &[], custom: true, mood: Mood::Tag, format: "mp3" },
];

/// The chat key is reused only if it belongs to OpenRouter: another provider's key must not go there.
pub fn shares_chat_key(cfg: &Settings) -> bool {
    cfg.provider == ProviderKind::OpenAiCompatible && cfg.base_url.starts_with(OPENROUTER)
}

/// The key for speech: a separate one if there is one, else the chat key where that is allowed.
pub fn key(shared: bool) -> Option<String> {
    settings::speech_key().ok().flatten().or_else(|| shared.then(|| settings::api_key().ok().flatten()).flatten())
}

fn direction(mood: &str) -> Option<&'static str> {
    Some(match mood {
        "happy" => "happy",
        "sad" => "sad",
        "angry" => "angry",
        "surprised" => "surprised",
        "relaxed" => "calm",
        "shy" => "shy",
        _ => return None,
    })
}

fn request(voice: &CloudVoice, text: &str, mood: Option<&str>) -> Result<Value, String> {
    let model = MODELS.iter().find(|m| m.id == voice.model).ok_or("Такого облачного голоса больше нет, выберите другой в «Настройки → Голос».")?;
    if voice.voice.trim().is_empty() {
        return Err("Не выбран облачный голос: укажите его в «Настройки → Голос».".into());
    }
    let mut body = json!({"model": model.id, "voice": voice.voice.trim(), "input": text, "response_format": model.format});
    if let Some(mood) = mood.filter(|_| voice.mood).and_then(direction) {
        match model.mood {
            Mood::Tag => body["input"] = json!(format!("[{mood}] {text}")),
            Mood::Instructions => body["instructions"] = json!(mood),
            Mood::Unsupported => {}
        }
    }
    Ok(body)
}

pub async fn synthesize(voice: &CloudVoice, key: Option<String>, text: &str, mood: Option<&str>) -> Result<(Vec<f32>, u32), String> {
    fetch(URL, request(voice, text, mood)?, key).await
}

async fn fetch(url: &str, body: Value, key: Option<String>) -> Result<(Vec<f32>, u32), String> {
    let key = key.ok_or("Для облачного голоса нужен ключ OpenRouter: добавьте его в «Настройки → Голос».")?;
    let offline = |e: reqwest::Error| {
        let why = if e.is_timeout() { "сервер не ответил вовремя" } else { "нет связи с OpenRouter" };
        format!("Облачный голос недоступен: {why}.")
    };
    let resp = crate::net::client()
        .post(url)
        .bearer_auth(key)
        .timeout(Duration::from_secs(30))
        .json(&body)
        .send()
        .await
        .map_err(offline)?;
    let status = resp.status().as_u16();
    let bytes = resp.bytes().await.map_err(offline)?;
    if status != 200 {
        return Err(explain(status, &bytes));
    }
    decode(bytes.to_vec())
}

fn explain(status: u16, body: &[u8]) -> String {
    let detail = serde_json::from_slice::<Value>(body).ok().and_then(|v| v["error"]["message"].as_str().map(|s| s.chars().take(200).collect::<String>()));
    match status {
        401 => "Облачный голос: OpenRouter не принял ключ. Проверьте его в «Настройки → Голос».".into(),
        402 => "Облачный голос: на балансе OpenRouter закончились деньги или исчерпан лимит ключа.".into(),
        429 => "Облачный голос: слишком много запросов, попробуйте чуть позже.".into(),
        _ => format!("Облачный голос: ошибка {status}. {}", detail.unwrap_or_default()).trim().to_owned(),
    }
}

/// MP3 or WAV to mono samples. The rate comes from the file itself.
fn decode(bytes: Vec<u8>) -> Result<(Vec<f32>, u32), String> {
    use symphonia::core::{audio::SampleBuffer, codecs::DecoderOptions, io::MediaSourceStream, probe::Hint};
    let bad = |_| "Облачный голос прислал звук в неизвестном формате.".to_string();
    let source = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut format = symphonia::default::get_probe()
        .format(&Hint::new(), source, &Default::default(), &Default::default())
        .map_err(bad)?
        .format;
    let params = format.default_track().ok_or("В ответе облачного голоса нет звука.")?.codec_params.clone();
    let mut decoder = symphonia::default::get_codecs().make(&params, &DecoderOptions::default()).map_err(bad)?;
    let (mut samples, mut rate) = (Vec::new(), 0);
    // A streamed file may simply break off at the end, so an error there only ends the loop.
    while let Ok(packet) = format.next_packet() {
        let Ok(audio) = decoder.decode(&packet) else { continue };
        let spec = *audio.spec();
        let channels = spec.channels.count().max(1);
        rate = spec.rate;
        let mut buffer = SampleBuffer::<f32>::new(audio.capacity() as u64, spec);
        buffer.copy_interleaved_ref(audio);
        samples.extend(buffer.samples().chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
    }
    if samples.is_empty() || rate == 0 {
        return Err("В ответе облачного голоса нет звука.".into());
    }
    Ok((samples, rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(model: &str, voice: &str) -> CloudVoice {
        CloudVoice { model: model.into(), voice: voice.into(), mood: true }
    }

    #[test]
    fn mood_reaches_each_model_in_its_own_way() {
        let r = request(&voice("elevenlabs/eleven-v4-turbo", "sarah"), "Привет!", Some("happy")).unwrap();
        assert_eq!((r["input"].as_str(), r["voice"].as_str()), (Some("[happy] Привет!"), Some("sarah")));
        let r = request(&voice("google/gemini-3.8-flash-tts", "Leda"), "Привет!", Some("relaxed")).unwrap();
        assert_eq!((r["input"].as_str(), r["instructions"].as_str(), r["response_format"].as_str()), (Some("Привет!"), Some("calm"), Some("wav")));
        let r = request(&voice("microsoft/mai-voice-2.1-flash", "ru-RU-Masha:MAI-Voice-2.1-Flash"), "Привет!", Some("sad")).unwrap();
        assert!(r["input"] == "Привет!" && r.get("instructions").is_none());
        // A gesture is not a mood, and the switch turns moods off.
        let mut v = voice("fish-audio/s3-pro", "abc");
        assert_eq!(request(&v, "Да", Some("wave")).unwrap()["input"], "Да");
        v.mood = false;
        assert_eq!(request(&v, "Да", Some("happy")).unwrap()["input"], "Да");
        assert!(request(&voice("fish-audio/s3-pro", " "), "Да", None).is_err());
        assert!(request(&voice("nobody/nothing", "x"), "Да", None).is_err());
    }

    #[test]
    fn chat_key_goes_only_to_openrouter() {
        let mut cfg = Settings { provider: ProviderKind::OpenAiCompatible, base_url: "https://openrouter.ai/api/v1".into(), ..Default::default() };
        assert!(shares_chat_key(&cfg));
        for other in ["https://api.openai.com/v1", "https://openrouter.ai.example.com/v1", "http://openrouter.ai/api/v1"] {
            cfg.base_url = other.into();
            assert!(!shares_chat_key(&cfg), "{other}");
        }
    }

    #[test]
    fn wav_is_decoded_to_mono_even_with_a_streaming_header() {
        let spec = hound::WavSpec { channels: 2, sample_rate: 24_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut wav = Cursor::new(Vec::new());
        let mut w = hound::WavWriter::new(&mut wav, spec).unwrap();
        for _ in 0..2400 {
            w.write_sample(16_384i16).unwrap();
            w.write_sample(0i16).unwrap();
        }
        w.finalize().unwrap();
        let mut bytes = wav.into_inner();
        for streamed in [false, true] {
            if streamed {
                let at = bytes.windows(4).position(|w| w == b"data").unwrap() + 4;
                bytes[at..at + 4].fill(0xff);
                bytes[4..8].fill(0xff);
            }
            let (samples, rate) = decode(bytes.clone()).unwrap();
            assert_eq!((samples.len(), rate), (2400, 24_000), "{streamed}");
            assert!((samples[100] - 0.25).abs() < 0.01);
        }
        assert!(decode(b"{\"error\":1}".to_vec()).is_err());
    }

    #[test]
    fn errors_say_what_to_do() {
        assert!(explain(401, b"").contains("ключ"));
        assert!(explain(402, b"").contains("балансе"));
        assert!(explain(400, br#"{"error":{"message":"Unknown voice"}}"#).contains("Unknown voice"));
    }
}
