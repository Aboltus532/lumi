//! Tools for the model: built-in ones, plugins and MCP servers, behind one confirmation gate.

use crate::{
    companion::{self, TagFilter},
    games,
    llm::{self, Message, ToolCall, ToolDef},
    mcp,
    plugins::Plugins,
    settings::Settings,
    steam,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::sync::oneshot;

/// Answers a question about the game on the screen.
pub type Look = Arc<dyn Fn(String) -> futures_util::future::BoxFuture<'static, Result<String, String>> + Send + Sync>;

const LOOK: &str = "look_at_game";
const MAX_STEPS: usize = 8;
const MAX_RESULT: usize = 12_000;
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(300);

/// Events sent to the chat window while a reply is being made.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    Delta { text: String },
    /// An emotion or gesture for the character, e.g. "happy" or "wave".
    Mood { tag: &'static str },
    ToolStart { id: u64, name: String, source: String, arguments: Value, needs_confirmation: bool },
    /// `status`: "done", "failed" or "denied".
    ToolEnd { id: u64, status: &'static str, result: String },
    Done,
    Error { message: String },
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allow,
    /// Allow this tool until Lumi is closed.
    Always,
    Deny,
}

#[derive(Clone)]
enum Target {
    Builtin(&'static str),
    Plugin { id: String, tool: String },
    Mcp { client: Arc<mcp::Client>, tool: String },
}

struct Tool {
    def: ToolDef,
    source: String,
    /// Runs without asking: only reads harmless things.
    safe: bool,
    target: Target,
}

pub struct Agent {
    pub plugins: Arc<Plugins>,
    pub mcp: Arc<mcp::Manager>,
    pub games: Arc<games::Tracker>,
    journal: PathBuf,
    waiting: Mutex<HashMap<u64, oneshot::Sender<Decision>>>,
    always: Mutex<HashSet<String>>,
    next: AtomicU64,
    on_timer: Arc<dyn Fn(String) + Send + Sync>,
    look: Look,
}

fn builtins() -> Vec<Tool> {
    let tool = |name: &'static str, safe: bool, description: &str, properties: Value, required: Value| Tool {
        def: ToolDef {
            name: name.into(),
            description: description.into(),
            parameters: json!({"type": "object", "properties": properties, "required": required}),
        },
        source: "Lumi".into(),
        safe,
        target: Target::Builtin(name),
    };
    let text = |d: &str| json!({"type": "string", "description": d});
    let mut all = vec![
        tool("get_time", true, "Current local date and time.", json!({}), json!([])),
        tool("get_weather", true, "Current weather and a 3-day forecast for a city.", json!({"city": text("City name")}), json!(["city"])),
        tool(
            "set_timer",
            true,
            "Start a countdown; the user is told when it ends.",
            json!({"minutes": {"type": "number", "description": "0.1 to 1440"}, "label": text("What the timer is for")}),
            json!(["minutes"]),
        ),
        tool("open_url", false, "Open a web page in the user's browser.", json!({"url": text("http or https address")}), json!(["url"])),
        tool(
            "find_files",
            false,
            "Find files by a part of their name on the Desktop and in Documents, Downloads, Pictures, Music and Videos.",
            json!({"query": text("Part of the file name")}),
            json!(["query"]),
        ),
        tool("open_path", false, "Open a file or folder on this computer, as a double click would.", json!({"path": text("Full path")}), json!(["path"])),
    ];
    if cfg!(windows) {
        all.push(tool(
            LOOK,
            true,
            "Look at the screen of the game the user is playing now. Use it when they ask what is happening or what to do in the game.",
            json!({"question": text("What to find out from the picture")}),
            json!(["question"]),
        ));
        all.push(tool("current_game", true, "The game the user is playing right now and for how long.", json!({}), json!([])));
        all.push(tool(
            "steam_games",
            true,
            "Steam games installed on this computer with hours played, and the game running now.",
            json!({}),
            json!([]),
        ));
        all.push(tool("steam_launch", false, "Launch an installed Steam game.", json!({"game": text("Name or app id")}), json!(["game"])));
    }
    all
}

/// Model APIs accept only `[A-Za-z0-9_-]{1,64}` as a tool name.
fn wire_name(prefix: &str, tool: &str, taken: &HashSet<String>) -> String {
    let clean: String = format!("{prefix}__{tool}")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .take(64)
        .collect();
    let mut name = clean.clone();
    for n in 2.. {
        if !taken.contains(&name) {
            break;
        }
        name = format!("{}_{n}", &clean[..clean.len().min(60)]);
    }
    name
}

fn object_schema(v: &Value) -> Value {
    if v.is_object() { v.clone() } else { json!({"type": "object", "properties": {}}) }
}

fn clip(mut s: String) -> String {
    if s.len() > MAX_RESULT {
        let cut = (0..=MAX_RESULT).rev().find(|i| s.is_char_boundary(*i)).unwrap_or(0);
        s.truncate(cut);
        s.push_str("\n[обрезано]");
    }
    s
}

impl Agent {
    pub fn new(plugins: Arc<Plugins>, mcp: Arc<mcp::Manager>, games: Arc<games::Tracker>, journal: PathBuf, on_timer: Arc<dyn Fn(String) + Send + Sync>, look: Look) -> Self {
        Self {
            plugins,
            mcp,
            games,
            journal,
            waiting: Mutex::default(),
            always: Mutex::default(),
            next: AtomicU64::new(1),
            on_timer,
            look,
        }
    }

    fn tools(&self) -> Vec<Tool> {
        let mut all = builtins();
        let mut taken: HashSet<String> = all.iter().map(|t| t.def.name.clone()).collect();
        let mut add = |prefix: &str, name: &str, description: &str, parameters: &Value, source: String, target: Target| {
            let wire = wire_name(prefix, name, &taken);
            taken.insert(wire.clone());
            all.push(Tool {
                def: ToolDef { name: wire, description: description.into(), parameters: object_schema(parameters) },
                source,
                safe: false, // third-party code always asks
                target,
            });
        };
        for (id, t) in self.plugins.tools() {
            let target = Target::Plugin { id: id.clone(), tool: t.name.clone() };
            add(&id, &t.name, &t.description, &t.parameters, format!("плагин {id}"), target);
        }
        for (server, client) in self.mcp.clients() {
            for t in &client.tools {
                let target = Target::Mcp { client: client.clone(), tool: t.name.clone() };
                add(&server, &t.name, &t.description, &t.parameters, format!("MCP {server}"), target);
            }
        }
        all
    }

    /// The user's answer to a confirmation card.
    pub fn decide(&self, id: u64, decision: Decision) {
        if let Some(tx) = self.waiting.lock().unwrap().remove(&id) {
            let _ = tx.send(decision);
        }
    }

    /// Answers the conversation, running tools between model turns.
    pub async fn reply(
        &self,
        cfg: &Settings,
        key: Option<&str>,
        messages: &[Message],
        mut emit: impl FnMut(StreamEvent),
    ) -> Result<(), String> {
        let mut tools = if cfg.tools_enabled { self.tools() } else { Vec::new() };
        tools.retain(|t| cfg.vision.enabled || t.def.name != LOOK);
        let defs: Vec<ToolDef> = tools.iter().map(|t| t.def.clone()).collect();
        let mut history = llm::start_conversation(cfg, messages);
        let has_body = !cfg.avatar.character.is_empty();
        if has_body {
            companion::teach_tags(&mut history);
        }
        for step in 0..=MAX_STEPS {
            let mut text = String::new();
            let mut filter = TagFilter::default();
            let mut show = |(piece, tags): (String, Vec<&'static str>), text: &mut String| {
                tags.into_iter().for_each(|tag| emit(StreamEvent::Mood { tag }));
                if !piece.is_empty() {
                    text.push_str(&piece);
                    emit(StreamEvent::Delta { text: piece });
                }
            };
            // On the last step the model gets no tools, so it has to answer in words.
            let offered: &[ToolDef] = if step < MAX_STEPS { &defs } else { &[] };
            let calls = llm::stream_turn(cfg, key, &history, offered, |piece| {
                show(if has_body { filter.push(&piece) } else { (piece, vec![]) }, &mut text);
            })
            .await?;
            show(filter.finish(), &mut text);
            if calls.is_empty() {
                return Ok(());
            }
            history.push(llm::assistant_with_calls(cfg.provider, &text, &calls));
            for call in calls {
                let result = self.run(&tools, &call, &mut emit).await;
                history.push(llm::tool_result(cfg.provider, &call, &result));
            }
        }
        Ok(())
    }

    async fn run(&self, tools: &[Tool], call: &ToolCall, emit: &mut impl FnMut(StreamEvent)) -> String {
        let Some(tool) = tools.iter().find(|t| t.def.name == call.name) else {
            return format!("Error: there is no tool named {}", call.name);
        };
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let ask = !tool.safe && !self.always.lock().unwrap().contains(&tool.def.name);
        let (tx, rx) = oneshot::channel();
        if ask {
            self.waiting.lock().unwrap().insert(id, tx);
        }
        emit(StreamEvent::ToolStart {
            id,
            name: call.name.clone(),
            source: tool.source.clone(),
            arguments: call.arguments.clone(),
            needs_confirmation: ask,
        });
        if ask {
            let decision = tokio::time::timeout(CONFIRM_TIMEOUT, rx).await.ok().and_then(Result::ok).unwrap_or(Decision::Deny);
            self.waiting.lock().unwrap().remove(&id);
            match decision {
                Decision::Deny => {
                    self.log(tool, call, "denied");
                    emit(StreamEvent::ToolEnd { id, status: "denied", result: String::new() });
                    return "The user did not allow this action.".into();
                }
                Decision::Always => {
                    self.always.lock().unwrap().insert(tool.def.name.clone());
                }
                Decision::Allow => {}
            }
        }
        let result = match &tool.target {
            Target::Builtin(name) => self.builtin(name, &call.arguments).await,
            Target::Plugin { id, tool } => self.plugins.call_tool(id, tool, &call.arguments).await,
            Target::Mcp { client, tool } => client.call(tool, &call.arguments).await,
        };
        let (status, text) = match result {
            Ok(text) => ("done", clip(text)),
            Err(e) => ("failed", clip(e)),
        };
        self.log(tool, call, status);
        emit(StreamEvent::ToolEnd { id, status, result: text.clone() });
        if status == "failed" { format!("Error: {text}") } else { text }
    }

    async fn builtin(&self, name: &str, args: &Value) -> Result<String, String> {
        let text = |k: &str| args[k].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| format!("missing argument {k}"));
        match name {
            "get_time" => Ok(chrono::Local::now().format("%A, %Y-%m-%d %H:%M:%S %:z").to_string()),
            "get_weather" => weather(text("city")?).await,
            "set_timer" => {
                // Some models send numbers as strings.
                let minutes = args["minutes"].as_f64().or_else(|| args["minutes"].as_str()?.parse().ok()).ok_or("missing argument minutes")?;
                if !(0.1..=1440.0).contains(&minutes) {
                    return Err("minutes must be between 0.1 and 1440".into());
                }
                let (label, done) = (text("label").unwrap_or("Таймер").to_owned(), self.on_timer.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs_f64(minutes * 60.0)).await;
                    done(label);
                });
                Ok(format!("Timer set for {minutes} min"))
            }
            "open_url" => {
                let url = reqwest::Url::parse(text("url")?).map_err(|e| e.to_string())?;
                if !matches!(url.scheme(), "http" | "https") {
                    return Err("only http and https addresses can be opened".into());
                }
                open::that_detached(url.as_str()).map(|_| format!("Opened {url}")).map_err(|e| e.to_string())
            }
            "find_files" => {
                let query = text("query")?.to_lowercase();
                tokio::task::spawn_blocking(move || find_files(&query)).await.map_err(|e| e.to_string())
            }
            "open_path" => {
                let path = PathBuf::from(text("path")?);
                if !path.is_absolute() || !path.exists() {
                    return Err("there is no such file or folder".into());
                }
                open::that_detached(&path).map(|_| "Opened".into()).map_err(|e| e.to_string())
            }
            LOOK => (self.look)(text("question")?.to_owned()).await,
            "current_game" => Ok(match self.games.current() {
                Some(p) => json!({"game": p.name, "minutes_this_session": p.session_minutes, "hours_total": p.total_minutes / 60}).to_string(),
                None => "No game is running".into(),
            }),
            "steam_games" => {
                let l = tokio::task::spawn_blocking(steam::library).await.map_err(|e| e.to_string())?;
                if !l.installed {
                    return Err("Steam is not installed".into());
                }
                let now = l.running.and_then(|id| l.games.iter().find(|g| g.id == id)).map(|g| g.name.clone());
                let games: Vec<Value> =
                    l.games.iter().map(|g| json!({"id": g.id, "name": g.name, "hours": g.playtime_minutes / 60})).collect();
                Ok(json!({"running": now, "games_recent_first": games}).to_string())
            }
            "steam_launch" => {
                let query = args["game"].as_str().map(str::to_owned).or_else(|| args["game"].as_u64().map(|n| n.to_string())).unwrap_or_default();
                let l = tokio::task::spawn_blocking(steam::library).await.map_err(|e| e.to_string())?;
                let game = steam::find(&l.games, &query).ok_or("no installed game matches this name")?;
                steam::launch(game.id).map(|_| format!("Launching {}", game.name))
            }
            _ => Err("unknown tool".into()),
        }
    }

    fn log(&self, tool: &Tool, call: &ToolCall, status: &str) {
        let line = json!({
            "time": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            "tool": call.name, "source": tool.source, "arguments": call.arguments, "status": status,
        });
        let file = fs::OpenOptions::new().create(true).append(true).open(&self.journal);
        if let Ok(mut f) = file {
            let _ = writeln!(f, "{line}");
        }
    }

    /// The latest calls, newest first.
    pub fn journal(&self) -> Vec<Value> {
        let text = fs::read_to_string(&self.journal).unwrap_or_default();
        text.lines().rev().take(100).filter_map(|l| serde_json::from_str(l).ok()).collect()
    }
}

fn find_files(query: &str) -> String {
    const LIMIT: usize = 30;
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    let mut dirs: Vec<PathBuf> =
        ["Videos", "Music", "Pictures", "Downloads", "Documents", "Desktop"].iter().map(|d| home.join(d)).collect();
    let mut found = Vec::new();
    while let Some(dir) = dirs.pop() {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            if found.len() >= LIMIT || std::time::Instant::now() > deadline {
                return format!("{}\n(first {} results)", found.join("\n"), found.len());
            }
            let name = e.file_name().to_string_lossy().to_lowercase();
            if name.contains(query) {
                found.push(e.path().display().to_string());
            }
            // `file_type` does not follow links, so loops are impossible.
            if e.file_type().is_ok_and(|t| t.is_dir()) && !name.starts_with('.') && name != "node_modules" {
                dirs.push(e.path());
            }
        }
    }
    if found.is_empty() { "Nothing found".into() } else { found.join("\n") }
}

/// Open-Meteo: free, no key, no account.
async fn weather(city: &str) -> Result<String, String> {
    async fn get(url: &str, query: &[(&str, &str)]) -> Result<Value, String> {
        let req = crate::net::client().get(url).query(query).timeout(Duration::from_secs(15));
        let resp = req.send().await.and_then(|r| r.error_for_status());
        resp.map_err(|e| format!("weather service: {e}"))?.json().await.map_err(|e| e.to_string())
    }
    let places = get("https://geocoding-api.open-meteo.com/v1/search", &[("name", city), ("count", "1"), ("language", "ru")]).await?;
    let place = &places["results"][0];
    let (Some(lat), Some(lon)) = (place["latitude"].as_f64(), place["longitude"].as_f64()) else {
        return Err(format!("city not found: {city}"));
    };
    let forecast = get(
        "https://api.open-meteo.com/v1/forecast",
        &[
            ("latitude", &lat.to_string()),
            ("longitude", &lon.to_string()),
            ("current", "temperature_2m,apparent_temperature,relative_humidity_2m,precipitation,weather_code,wind_speed_10m"),
            ("daily", "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max"),
            ("timezone", "auto"),
            ("forecast_days", "3"),
        ],
    )
    .await?;
    Ok(json!({
        "place": place["name"], "country": place["country"], "weather_code": "WMO",
        "units": forecast["current_units"], "current": forecast["current"], "daily": forecast["daily"],
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{plugins::host::HostBridge, settings::ProviderKind};
    use axum::{extract::State, routing::post, Json, Router};

    struct NoBridge;
    impl HostBridge for NoBridge {
        fn speak(&self, _: String) {}
        fn stop_speaking(&self) {}
        fn chat(&self, _: String) -> tokio::sync::mpsc::Receiver<Result<String, String>> {
            tokio::sync::mpsc::channel(1).1
        }
        fn ai_settings(&self) -> (String, String, String) {
            Default::default()
        }
        fn push_ui(&self, _: &str, _: &str, _: &str) {}
        fn status_changed(&self) {}
    }

    /// A fake Ollama: asks for `tool` first, then repeats the tool's result as text.
    async fn fake_ollama(tool: &'static str, args: Value) -> Settings {
        async fn chat(State((tool, args)): State<(&'static str, Value)>, Json(req): Json<Value>) -> String {
            let last = req["messages"].as_array().unwrap().last().unwrap().clone();
            let message = if last["role"] == "tool" {
                json!({"content": format!("Итог: {}", last["content"].as_str().unwrap())})
            } else {
                assert!(req["tools"].as_array().unwrap().iter().any(|t| t["function"]["name"] == tool));
                json!({"content": "", "tool_calls": [{"function": {"name": tool, "arguments": args}}]})
            };
            format!("{}\n{}", json!({"message": message, "done": false}), json!({"message": {"content": ""}, "done": true}))
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new().route("/api/chat", post(chat)).with_state((tool, args));
        tokio::spawn(async move { axum::serve(listener, app).await });
        Settings { provider: ProviderKind::Ollama, base_url, ..Default::default() }
    }

    fn agent(name: &str) -> Arc<Agent> {
        let dir = std::env::temp_dir().join(format!("lumi-agent-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Arc::new(Agent::new(Plugins::new(dir.clone(), Arc::new(NoBridge)), Arc::default(), Arc::default(), dir.join("tools.jsonl"), Arc::new(|_| {}), Arc::new(|_| Box::pin(async { Err("no game".into()) }))))
    }

    async fn run(agent: &Arc<Agent>, cfg: &Settings, answer: Option<Decision>) -> Vec<StreamEvent> {
        let mut events = Vec::new();
        let me = agent.clone();
        let user = [Message { role: "user".into(), content: "?".into() }];
        agent
            .reply(cfg, None, &user, |e| {
                if let StreamEvent::ToolStart { id, needs_confirmation, .. } = &e {
                    assert_eq!(*needs_confirmation, answer.is_some());
                    if let Some(a) = answer {
                        me.decide(*id, a);
                    }
                }
                events.push(e);
            })
            .await
            .unwrap();
        events
    }

    fn text(events: &[StreamEvent]) -> String {
        events.iter().filter_map(|e| if let StreamEvent::Delta { text } = e { Some(text.as_str()) } else { None }).collect()
    }

    #[tokio::test]
    async fn safe_tool_runs_and_its_result_reaches_the_model() {
        let cfg = fake_ollama("get_time", json!({})).await;
        let agent = agent("safe");
        let events = run(&agent, &cfg, None).await;
        assert!(text(&events).contains(&chrono::Local::now().format("%Y-%m-%d").to_string()));
        assert_eq!(agent.journal()[0]["status"], "done");
    }

    #[tokio::test]
    async fn risky_tool_waits_for_the_user() {
        // A path that does not exist, so nothing is ever really opened.
        let cfg = fake_ollama("open_path", json!({"path": "C:\\lumi-no-such-file"})).await;
        let agent = agent("risky");
        let events = run(&agent, &cfg, Some(Decision::Deny)).await;
        assert!(text(&events).contains("did not allow"));
        assert_eq!(agent.journal()[0]["status"], "denied");
        let events = run(&agent, &cfg, Some(Decision::Always)).await;
        assert!(text(&events).contains("no such file"));
        // "Always" holds for the next call: no confirmation this time.
        run(&agent, &cfg, None).await;
    }

    #[tokio::test]
    async fn only_web_addresses_are_opened() {
        let a = agent("url");
        for bad in ["file:///C:/Windows/notepad.exe", "steam://rungameid/1", "notepad"] {
            assert!(a.builtin("open_url", &json!({"url": bad})).await.is_err(), "{bad}");
        }
    }

    #[test]
    fn wire_names_are_valid_and_unique() {
        let mut taken = HashSet::new();
        let long = "очень.long".repeat(12);
        for _ in 0..3 {
            let n = wire_name("sea-battle", &long, &taken);
            assert!(n.len() <= 64 && n.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c)), "{n}");
            assert!(taken.insert(n));
        }
    }

    /// Needs network.
    #[tokio::test]
    #[ignore]
    async fn live_weather() {
        let w = weather("Киев").await.unwrap();
        println!("{w}");
        assert!(w.contains("temperature_2m"));
    }
}
