//! The character's own behaviour: moods in replies, reactions to games and to being touched.

use crate::{
    games::{Event, Playing, Tracker},
    llm::{self, Message},
    settings::{self, ReactionMode, Settings},
    voice::VoiceEngine,
    AppState,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};

/// Moods and gestures the character can show. The interface knows the same names.
const TAGS: [&str; 15] = [
    "happy", "sad", "angry", "surprised", "relaxed", "shy", "wave", "nod", "shake", "laugh", "shrug", "think", "cheer", "bow", "stretch",
];

/// Takes `[happy]`-like tags out of streamed text, even when they arrive in pieces.
#[derive(Default)]
pub struct TagFilter {
    held: String,
    /// Swallow the space after a removed tag.
    trim: bool,
}

impl TagFilter {
    pub fn push(&mut self, piece: &str) -> (String, Vec<&'static str>) {
        self.held.push_str(piece);
        let (mut out, mut tags) = (String::new(), Vec::new());
        loop {
            if self.trim {
                let rest = self.held.trim_start_matches(' ').len();
                self.held.drain(..self.held.len() - rest);
                self.trim = self.held.is_empty();
            }
            let Some(open) = self.held.find('[') else {
                out.push_str(&std::mem::take(&mut self.held));
                break;
            };
            out.extend(self.held.drain(..open));
            let inner = &self.held[1..];
            match inner.find(|c: char| !c.is_ascii_alphabetic()) {
                Some(end) if inner[end..].starts_with(']') => match TAGS.iter().find(|t| t.eq_ignore_ascii_case(&inner[..end])) {
                    Some(tag) => {
                        tags.push(*tag);
                        self.held.drain(..end + 2);
                        self.trim = true;
                    }
                    None => out.extend(self.held.drain(..end + 2)),
                },
                Some(_) => out.extend(self.held.drain(..1)),
                None if inner.len() > 12 => out.extend(self.held.drain(..1)),
                None => break, // maybe the beginning of a tag
            }
        }
        (out, tags)
    }

    pub fn finish(&mut self) -> (String, Vec<&'static str>) {
        (std::mem::take(&mut self.held), Vec::new())
    }
}

/// Tells the model it has a body, by extending the system prompt.
pub fn teach_tags(history: &mut Vec<Value>) {
    const RULE: &str = "You have an animated body. Begin every reply with one tag for your mood: \
        [happy] [sad] [angry] [surprised] [relaxed] [shy]. When it fits, add one gesture tag: \
        [wave] [nod] [shake] [laugh] [shrug] [think] [cheer] [bow]. Never explain or mention the tags.";
    match history.first_mut().filter(|m| m["role"] == "system") {
        Some(system) => system["content"] = json!(format!("{}\n\n{RULE}", system["content"].as_str().unwrap_or_default())),
        None => history.insert(0, json!({"role": "system", "content": RULE})),
    }
}

/// A line the character says on her own.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Line {
    pub text: String,
    pub tags: Vec<&'static str>,
}

fn pick<'a>(lines: &[&'a str]) -> &'a str {
    let mut b = [0u8; 4];
    let _ = getrandom::getrandom(&mut b);
    lines[u32::from_le_bytes(b) as usize % lines.len()]
}

pub fn parse(text: &str) -> Line {
    let mut filter = TagFilter::default();
    let (mut out, tags) = filter.push(text);
    out.push_str(&filter.finish().0);
    Line { text: out.trim().trim_matches(['"', '«', '»']).to_owned(), tags }
}

/// A mood as opposed to a gesture.
pub fn is_mood(tag: &str) -> bool {
    matches!(tag, "happy" | "sad" | "angry" | "surprised" | "relaxed" | "shy")
}

pub fn show(app: &AppHandle, line: &Line, speak: bool) {
    let _ = app.emit("companion", line);
    if speak {
        app.state::<VoiceEngine>().tts.speak_as(line.text.clone(), line.tags.iter().copied().find(|t| is_mood(t)));
    }
}

fn duration(minutes: u64) -> String {
    let word = |n: u64, one: &'static str, few: &'static str, many: &'static str| match (n % 10, n % 100) {
        (_, 11..=14) => many,
        (1, _) => one,
        (2..=4, _) => few,
        _ => many,
    };
    match minutes / 60 {
        0 => format!("{minutes} {}", word(minutes, "минуту", "минуты", "минут")),
        h => format!("{h} {}", word(h, "час", "часа", "часов")),
    }
}

/// A ready-made phrase for a game event.
fn phrase(event: &Event) -> Option<Line> {
    let (lines, p): (&[&str], &Playing) = match event {
        Event::Started(p) if p.total_minutes == 0 => (
            &["[surprised][wave] О, {g}! Кажется, вижу впервые. Удачи!", "[happy][cheer] Новая игра? {g}! Расскажете потом, как она."],
            p,
        ),
        Event::Started(p) => (
            &["[happy][cheer] {g}! Поехали!", "[happy][wave] Снова {g}? Болею за вас!", "[relaxed][nod] {g}, хороший выбор. Я рядом."],
            p,
        ),
        Event::StillPlaying(p) => (
            &[
                "[relaxed][stretch] Вы играете уже {t}. Может, размяться?",
                "[happy][nod] Уже {t} в {g}. Не забудьте про воду!",
                "[relaxed][think] {t} пролетели незаметно. Глазам не пора отдохнуть?",
            ],
            p,
        ),
        Event::Finished(p) if p.session_minutes < 3 => return None, // just looked in
        Event::Finished(p) => (
            &["[happy][wave] С возвращением! Ну как там {g}?", "[relaxed][nod] Отличная партия? {t} в {g}.", "[happy][stretch] Уф, {t} в {g}! Отдыхаем."],
            p,
        ),
    };
    Some(parse(&pick(lines).replace("{g}", &p.name).replace("{t}", &duration(p.session_minutes))))
}

fn facts(event: &Event) -> String {
    let (what, p) = match event {
        Event::Started(p) => ("The user has just started this game", p),
        Event::StillPlaying(p) => ("The user keeps playing this game", p),
        Event::Finished(p) => ("The user has just closed this game", p),
    };
    format!(
        "{what}: {:?}. This session: {} min. Total that you have seen: {} h.\n\
         Refer to something specific about this game if you know it; never invent what happened in it.",
        p.name,
        p.session_minutes,
        p.total_minutes / 60
    )
}

/// Asks the chosen model for a fresh line about what has just happened.
async fn invent(cfg: &Settings, facts: String) -> Result<Line, String> {
    let facts = format!(
        "{facts}\nReact out loud as their companion: one short lively sentence, at most 15 words, in the language you \
         normally use with the user. Do not ask to do anything."
    );
    let mut history = llm::start_conversation(cfg, &[Message { role: "user".into(), content: facts }]);
    teach_tags(&mut history);
    let key = settings::api_key().ok().flatten();
    let mut text = String::new();
    let turn = llm::stream_turn(cfg, key.as_deref(), &history, &[], |t| text.push_str(&t));
    tokio::time::timeout(Duration::from_secs(30), turn).await.map_err(|_| "Модель не ответила вовремя".to_string())??;
    // Reasoning models may think aloud first.
    let spoken = text.rsplit("</think>").next().unwrap_or_default();
    let line = parse(spoken);
    match line.text.chars().count() {
        0 => Err("Модель ничего не сказала".into()),
        1..=300 => Ok(line),
        _ => Err("Модель ответила слишком длинно".into()),
    }
}

async fn react(app: &AppHandle, cfg: &Settings, event: &Event) -> Result<(), String> {
    if matches!(event, Event::Finished(p) if p.session_minutes < 3) {
        return Ok(());
    }
    let (line, problem) = match cfg.reactions.games {
        ReactionMode::Off => return Ok(()),
        ReactionMode::Phrases => (phrase(event), Ok(())),
        ReactionMode::Ai => match invent(cfg, facts(event)).await {
            Ok(line) => (Some(line), Ok(())),
            Err(e) => (phrase(event), Err(e)), // better a ready phrase than silence
        },
    };
    if let Some(line) = line {
        show(app, &line, cfg.reactions.speak);
    }
    problem
}

/// Watches for games for as long as Lumi runs.
pub fn watch(app: AppHandle, games: Arc<Tracker>) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let cfg = app.state::<AppState>().settings.get();
            let (tracker, r) = (games.clone(), cfg.reactions.clone());
            let Ok(events) = tauri::async_runtime::spawn_blocking(move || tracker.poll(r.every_minutes, &r.added, &r.ignored)).await else {
                continue;
            };
            for event in events {
                let _ = app.emit("game-changed", ());
                if let Err(e) = react(&app, &cfg, &event).await {
                    eprintln!("reaction: {e}");
                }
            }
        }
    });
}

pub async fn preview(app: &AppHandle) -> Result<(), String> {
    let mut cfg = app.state::<AppState>().settings.get();
    if cfg.reactions.games == ReactionMode::Off {
        cfg.reactions.games = ReactionMode::Phrases;
    }
    let game = app.state::<Arc<Tracker>>().current().unwrap_or(Playing {
        exe: String::new(),
        name: "Minecraft".into(),
        session_minutes: 0,
        total_minutes: 600,
    });
    react(app, &cfg, &Event::Started(game)).await
}

pub fn poke(app: &AppHandle, part: &str) {
    /// One answer at a time, however fast the user clicks.
    static ANSWERING: AtomicBool = AtomicBool::new(false);
    let (lines, tag, facts): (&[&str], _, _) = match part {
        "head" => (
            &["[happy] Приятно!", "[shy] Ой… спасибо.", "[relaxed] Ещё чуть-чуть…", "[happy][laugh] Причёску испортите!"],
            "happy",
            "The user has just patted you on the head.",
        ),
        _ => (
            &["[surprised] Ой!", "[happy][laugh] Щекотно!", "[happy][wave] Я здесь!", "[relaxed][nod] Чем помочь?", "[surprised][shrug] Что такое?"],
            "surprised",
            "The user has just poked you with the mouse to get your attention.",
        ),
    };
    let cfg = app.state::<AppState>().settings.get();
    if cfg.reactions.games != ReactionMode::Ai {
        return show(app, &parse(pick(lines)), cfg.reactions.speak);
    }
    if ANSWERING.swap(true, Ordering::SeqCst) {
        return;
    }
    // The face answers at once, the words come when the model has them.
    let _ = app.emit("mood", tag);
    let (app, spare) = (app.clone(), parse(pick(lines)));
    tauri::async_runtime::spawn(async move {
        let line = invent(&cfg, facts.into()).await.unwrap_or(spare);
        show(&app, &line, cfg.reactions.speak);
        ANSWERING.store(false, Ordering::SeqCst);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_removed_even_when_split() {
        for cut in 1..12 {
            let text = "[happy] [WAVE] Привет! Список [1] и [link](u), [nod]пока";
            let chars: Vec<char> = text.chars().collect();
            let (mut f, mut out, mut tags) = (TagFilter::default(), String::new(), vec![]);
            for piece in chars.chunks(cut) {
                let (o, t) = f.push(&piece.iter().collect::<String>());
                out += &o;
                tags.extend(t);
            }
            out += &f.finish().0;
            assert_eq!((out.as_str(), tags), ("Привет! Список [1] и [link](u), пока", vec!["happy", "wave", "nod"]), "{cut}");
        }
        let mut f = TagFilter::default();
        assert_eq!(f.push("конец [ha").0, "конец ");
        assert_eq!(f.finish().0, "[ha");
    }

    #[test]
    fn every_phrase_is_complete() {
        let p = |session, total| Playing { exe: "g.exe".into(), name: "Portal 2".into(), session_minutes: session, total_minutes: total };
        for _ in 0..40 {
            for e in [Event::Started(p(0, 0)), Event::Started(p(0, 9)), Event::StillPlaying(p(62, 9)), Event::Finished(p(21, 9))] {
                let line = phrase(&e).unwrap();
                assert!(!line.tags.is_empty() && !line.text.contains(['{', '[']), "{line:?}");
            }
        }
        assert!(phrase(&Event::Finished(p(1, 1))).is_none());
        assert_eq!([1, 2, 5, 11, 21, 60, 130].map(duration), ["1 минуту", "2 минуты", "5 минут", "11 минут", "21 минуту", "1 час", "2 часа"]);
    }

    #[test]
    fn model_learns_the_tags_with_or_without_a_system_prompt() {
        let mut h = vec![json!({"role": "system", "content": "Ты Lumi"}), json!({"role": "user", "content": "?"})];
        teach_tags(&mut h);
        assert!(h.len() == 2 && h[0]["content"].as_str().unwrap().starts_with("Ты Lumi\n\nYou have"));
        h.remove(0);
        teach_tags(&mut h);
        assert!(h.len() == 2 && h[0]["role"] == "system");
    }
}
