//! Experimental: a personality that fits how the character looks.
//!
//! The model is shown a portrait when it can see pictures, otherwise it gets a description in words.

use crate::{
    avatars, llm,
    settings::{ProviderKind, Settings},
};
use serde::Serialize;
use std::{path::Path, time::Duration};

/// What the catalogue characters look like, for models that cannot see.
const LOOKS: [(&str, &str); 10] = [
    ("avatar-cardigan", "a young woman with a brown bob fading to pink at the tips, an oversized cream cardigan with teal ribbons, dark shorts, tights and loafers; cosy and soft"),
    ("avatar-violet", "a young woman with long violet hair and small dark horn-like ornaments, tanned skin, a varsity jacket, a choker, a pink skirt and chunky platform shoes; bold street style"),
    ("avatar-jacket", "a young man with short dark hair, a grey and black technical jacket with a high collar and black cargo trousers; practical and reserved"),
    ("avatar-vita", "a figure with short silver hair, eyes of two colours and a sleek teal and navy futuristic suit with glowing accents; looks like a visitor from the future"),
    ("avatar-vivi", "a cheerful woman with brown hair in two round buns, a green dress with a white apron and tall laced boots; looks like a storybook baker"),
    ("avatar-victoria", "a woman with pale blond hair in a side ponytail with a green ribbon and a frilly pink dress; elegant and doll-like"),
    ("avatar-shino", "a woman with long straight black hair, a dark vest over a white blouse and a blue bow; neat and composed"),
    ("avatar-shibu", "a woman with a crimson bob, violet eyes and an ornate dark blue dress with a dramatic pattern; mysterious and theatrical"),
    ("avatar-fumiriya", "a young man with tousled light reddish-brown hair, a dark vest, a white shirt and an orange tie; tidy but easy-going"),
    ("avatar-seed-san", "a young explorer with black hair, white field clothes, a backpack and a large robotic arm attached to it; a curious inventor"),
];

#[derive(Debug, Serialize, PartialEq)]
pub struct Persona {
    pub text: String,
    /// The model looked at the picture rather than read a description.
    pub seen: bool,
}

/// The part of the system prompt that brings the personality in.
pub fn instructions(cfg: &Settings) -> Option<String> {
    let text = cfg.persona.texts.get(&cfg.avatar.character)?.trim();
    (cfg.persona.enabled && !cfg.avatar.character.is_empty() && !text.is_empty()).then(|| {
        format!(
            "Your personality is described below. Stay in it in every reply: tone, word choice, sense of humour. \
             Still be useful and honest. If it conflicts with the instructions above, those win.\n{text}"
        )
    })
}

fn request(look: Option<&str>, hint: &str, seen: bool) -> String {
    let mut out = String::from("Invent a personality for a desktop companion from the way this character looks.\n");
    if seen {
        out += "The attached picture shows the character. Judge by clothes, colours, hair, accessories and overall mood.\n";
    }
    if let Some(look) = look {
        out += &format!("Appearance: {look}.\n");
    }
    if !hint.is_empty() {
        out += &format!("Wishes of the user, which matter most: {hint}\n");
    }
    out + "Write 80 to 120 words in Russian, addressed to the character in the second person (\"Ты ...\"). Cover: temperament, \
           manner of speech with one or two typical turns of phrase, sense of humour, what they love, how they treat the user. \
           Be specific and vivid, and let the look explain the character. Keep it friendly and never romantic or sexual. \
           Do not describe the clothes themselves. Answer with the personality only: no title, no lists, no Markdown."
}

fn clean(answer: &str) -> String {
    // Reasoning models may think aloud first.
    let text = answer.rsplit("</think>").next().unwrap_or_default().trim().trim_matches(['"', '«', '»', '*', '`']).trim();
    text.chars().take(2000).collect()
}

async fn ask(cfg: &Settings, key: Option<&str>, text: String, picture: Option<&str>) -> Result<String, String> {
    let history = [llm::user_message(cfg.provider, &text, picture)];
    let mut answer = String::new();
    let turn = llm::stream_turn(cfg, key, &history, &[], |t| answer.push_str(&t));
    // The first request also loads the model, which can take a while.
    tokio::time::timeout(Duration::from_secs(180), turn).await.map_err(|_| "Модель не ответила за три минуты".to_string())??;
    match clean(&answer) {
        t if t.is_empty() => Err("Модель ничего не написала. Попробуйте ещё раз.".into()),
        t => Ok(t),
    }
}

/// `picture` is a JPEG in base64.
pub async fn create(cfg: &Settings, key: Option<&str>, root: &Path, picture: &str, hint: &str) -> Result<Persona, String> {
    let id = &cfg.avatar.character;
    if id.is_empty() {
        return Err("Сначала выберите персонажа".into());
    }
    let hint: String = hint.trim().chars().take(500).collect();
    let look = LOOKS.iter().find(|(known, _)| known == id).map(|(_, look)| *look);
    // Ollama quietly drops pictures a model cannot see, and the model would then make the look up.
    let may_see = !picture.is_empty()
        && match cfg.provider {
            ProviderKind::Ollama => llm::ollama_can_see(cfg).await?,
            ProviderKind::OpenAiCompatible => true,
        };
    if may_see {
        match ask(cfg, key, request(None, &hint, true), Some(picture)).await {
            Ok(text) => return Ok(Persona { text, seen: true }),
            Err(e) if cfg.provider == ProviderKind::Ollama => return Err(e),
            Err(_) => {} // other servers only tell by refusing the picture
        }
    }
    if look.is_none() && hint.is_empty() {
        let name = avatars::list(root).into_iter().find(|c| &c.id == id).map(|c| c.title).unwrap_or_default();
        return Err(format!(
            "Модель «{}» не смогла посмотреть на картинку. Опишите персонажа «{name}» парой слов в поле пожеланий или выберите модель со зрением.",
            cfg.model
        ));
    }
    ask(cfg, key, request(look, &hint, false), None).await.map(|text| Persona { text, seen: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{settings::PersonaSettings, voice::components};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn every_catalogue_character_has_a_description() {
        let ids: Vec<_> = avatars::list(Path::new("no such folder")).into_iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), LOOKS.len());
        assert!(ids.iter().all(|id| components::find(id).is_some() && LOOKS.iter().any(|(k, _)| k == id)));
    }

    #[test]
    fn personality_joins_the_prompt_only_for_its_character() {
        let mut cfg = Settings { system_prompt: "Правила".into(), ..Default::default() };
        cfg.avatar.character = "avatar-vita".into();
        cfg.persona = PersonaSettings { enabled: true, texts: [("avatar-vita".into(), "Ты из будущего.".into())].into() };
        let system = |cfg: &Settings| llm::start_conversation(cfg, &[])[0]["content"].as_str().unwrap().to_owned();
        assert!(system(&cfg).starts_with("Правила\n\n") && system(&cfg).ends_with("Ты из будущего."));
        cfg.persona.enabled = false;
        assert_eq!(system(&cfg), "Правила");
        cfg.persona.enabled = true;
        cfg.avatar.character = "avatar-vivi".into();
        assert_eq!(system(&cfg), "Правила");
    }

    #[test]
    fn answers_are_cleaned() {
        assert_eq!(clean("<think>hm</think>\n\n«Ты бодрая.»\n"), "Ты бодрая.");
        assert_eq!(clean("<think>only</think> "), "");
    }

    /// A tiny model server; returns its address and the request bodies it got.
    async fn server(vision: bool, refuse_pictures: bool) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let (mut data, mut buf) = (Vec::new(), [0u8; 8192]);
                let text = loop {
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    data.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&data).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    let need = head.to_lowercase().split("content-length: ").nth(1).and_then(|l| l.lines().next()?.parse().ok()).unwrap_or(0);
                    if n == 0 || body.len() >= need {
                        break text;
                    }
                };
                let (status, body) = if text.starts_with("POST /api/show") {
                    (200, format!(r#"{{"capabilities":["completion"{}]}}"#, if vision { r#","vision""# } else { "" }))
                } else if refuse_pictures && text.contains("image_url") {
                    (400, r#"{"error":"no image support"}"#.into())
                } else if text.contains("/chat/completions") {
                    (200, "data: {\"choices\":[{\"delta\":{\"content\":\"Ты смелая.\"}}]}\n\ndata: [DONE]\n\n".into())
                } else {
                    (200, "{\"message\":{\"content\":\"Ты смелая.\"},\"done\":true}\n".into())
                };
                log.lock().unwrap().push(text);
                let _ = s.write_all(format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        (url, seen)
    }

    #[tokio::test]
    async fn picture_is_shown_only_to_models_that_see() {
        let root = Path::new("no such folder");
        for (provider, vision, refuse, seen) in [
            (ProviderKind::Ollama, true, false, true),
            (ProviderKind::Ollama, false, false, false),
            (ProviderKind::OpenAiCompatible, false, false, true),
            (ProviderKind::OpenAiCompatible, false, true, false),
        ] {
            let (base_url, log) = server(vision, refuse).await;
            let mut cfg = Settings { provider, base_url, ..Default::default() };
            cfg.avatar.character = "avatar-vita".into();
            let p = create(&cfg, None, root, "UElDVFVSRQ", "любит чай").await.unwrap();
            assert_eq!(p, Persona { text: "Ты смелая.".into(), seen }, "{provider:?} {vision} {refuse}");
            let last = log.lock().unwrap().last().unwrap().clone();
            assert_eq!(last.contains("UElDVFVSRQ"), seen);
            assert_eq!(last.contains("silver hair"), !seen);
            assert!(last.contains("любит чай"));
            // An unknown character cannot be guessed blindly.
            cfg.avatar.character = "file:x.vrm".into();
            assert_eq!(create(&cfg, None, root, "UElDVFVSRQ", "").await.is_ok(), seen);
        }
    }
}
