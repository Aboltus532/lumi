mod agent;
mod avatars;
mod companion;
mod games;
mod llm;
mod mcp;
mod persona;
mod net;
mod plugins;
mod proc;
mod settings;
mod steam;
mod updates;
mod capture;
mod vision;
mod voice;

use agent::{Agent, Decision, StreamEvent};
use llm::Message;
use plugins::{host::HostBridge, Plugins};
use serde_json::{json, Value};
use settings::{AvatarSettings, Settings, SettingsStore, VoiceSettings};
use std::sync::{Arc, Mutex};
use tauri::{async_runtime::JoinHandle, ipc::Channel, AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use voice::{components, tts::SentenceSplitter, VoiceEngine};

struct AppState {
    settings: SettingsStore,
    /// The reply currently being generated, so it can be stopped or replaced.
    generation: Mutex<Option<JoinHandle<()>>>,
}

/// Lets plugins speak, ask the model and reach their own pages.
struct Bridge(AppHandle);

impl HostBridge for Bridge {
    fn speak(&self, text: String) {
        self.0.state::<VoiceEngine>().tts.speak(text);
    }

    fn stop_speaking(&self) {
        self.0.state::<VoiceEngine>().tts.stop();
    }

    fn chat(&self, text: String) -> tokio::sync::mpsc::Receiver<Result<String, String>> {
        let (tx, rx) = tokio::sync::mpsc::channel(256);
        let cfg = self.0.state::<AppState>().settings.get();
        tauri::async_runtime::spawn(async move {
            let key = settings::api_key().ok().flatten();
            let history = llm::start_conversation(&cfg, &[Message { role: "user".into(), content: text }]);
            // No tools here: a plugin must not reach them through the model.
            let pieces = tx.clone();
            let result = llm::stream_turn(&cfg, key.as_deref(), &history, &[], |t| {
                let _ = pieces.try_send(Ok(t));
            })
            .await;
            if let Err(e) = result {
                let _ = tx.send(Err(e)).await;
            }
        });
        rx
    }

    fn ai_settings(&self) -> (String, String, String) {
        let cfg = self.0.state::<AppState>().settings.get();
        let provider = match cfg.provider {
            settings::ProviderKind::Ollama => "ollama",
            settings::ProviderKind::OpenAiCompatible => "openai_compatible",
        };
        (provider.into(), cfg.model, cfg.base_url)
    }

    fn push_ui(&self, plugin: &str, event: &str, payload_json: &str) {
        let payload: Value = serde_json::from_str(payload_json).unwrap_or(Value::Null);
        let _ = self.0.emit_to("main", "plugin-push", json!({"plugin": plugin, "event": event, "payload": payload}));
    }

    fn status_changed(&self) {
        let _ = self.0.emit_to("main", "plugins-changed", ());
    }
}

// ---- settings -------------------------------------------------------------

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings.get()
}

/// Async on purpose: opening the avatar window from a synchronous command deadlocks WebView2.
#[tauri::command]
async fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    voice: State<'_, VoiceEngine>,
    settings: Settings,
) -> Result<(), String> {
    state.settings.save(settings.clone()).map_err(|e| format!("Не удалось сохранить настройки: {e}"))?;
    voice.tts.configure(&settings);
    app.state::<vision::Vision>().retry();
    apply_mcp(&app, &settings);
    apply_avatar(&app, &settings)?;
    apply_push_to_talk(&app, &settings.voice)
}

#[tauri::command]
fn has_api_key() -> Result<bool, String> {
    settings::api_key().map(|k| k.is_some()).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_api_key(key: String) -> Result<(), String> {
    settings::set_api_key(key.trim()).map_err(|e| format!("Не удалось сохранить ключ: {e}"))
}

// ---- chat -----------------------------------------------------------------

#[tauri::command]
async fn list_models(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let cfg = state.settings.get();
    let key = settings::api_key().ok().flatten();
    llm::list_models(&cfg, key.as_deref()).await
}

#[tauri::command]
fn chat(app: AppHandle, state: State<'_, AppState>, voice: State<'_, VoiceEngine>, messages: Vec<Message>, on_event: Channel<StreamEvent>) {
    let cfg = state.settings.get();
    let key = settings::api_key().ok().flatten();
    voice.tts.stop();
    let tts = cfg.voice.speak_replies.then(|| voice.tts.clone());
    let agent = app.state::<Arc<Agent>>().inner().clone();
    let handle = tauri::async_runtime::spawn(async move {
        let _ = app.emit("chat-busy", true);
        let mut splitter = SentenceSplitter::default();
        let mut mood = None;
        let result = agent
            .reply(&cfg, key.as_deref(), &messages, |event| {
                if let (Some(tts), StreamEvent::Delta { text }) = (&tts, &event) {
                    splitter.push(text).into_iter().for_each(|s| tts.speak_as(s, mood));
                }
                if let StreamEvent::Mood { tag } = &event {
                    if companion::is_mood(tag) {
                        mood = Some(*tag);
                    }
                    let _ = app.emit("mood", tag);
                }
                let _ = on_event.send(event);
            })
            .await;
        if let (Some(tts), Ok(()), Some(rest)) = (&tts, &result, splitter.finish()) {
            tts.speak_as(rest, mood);
        }
        let _ = app.emit("chat-busy", false);
        let _ = on_event.send(match result {
            Ok(()) => StreamEvent::Done,
            Err(message) => StreamEvent::Error { message },
        });
    });
    if let Some(previous) = state.generation.lock().expect("generation lock poisoned").replace(handle) {
        previous.abort();
    }
}

#[tauri::command]
fn tool_decide(agent: State<'_, Arc<Agent>>, id: u64, decision: Decision) {
    agent.decide(id, decision);
}

#[tauri::command]
fn tool_journal(agent: State<'_, Arc<Agent>>) -> Vec<Value> {
    agent.journal()
}

#[tauri::command]
fn stop_chat(app: AppHandle, state: State<'_, AppState>, voice: State<'_, VoiceEngine>) {
    if let Some(handle) = state.generation.lock().expect("generation lock poisoned").take() {
        handle.abort();
    }
    let _ = app.emit("chat-busy", false);
    voice.tts.stop();
}

// ---- voice ----------------------------------------------------------------

#[tauri::command]
fn voice_components(voice: State<'_, VoiceEngine>) -> Vec<components::ComponentStatus> {
    components::statuses(&voice.root)
}

#[tauri::command]
async fn voice_download(
    voice: State<'_, VoiceEngine>,
    id: String,
    on_event: Channel<components::DownloadEvent>,
) -> Result<(), String> {
    let component = components::find(&id).ok_or_else(|| format!("Неизвестный компонент {id}"))?;
    if !voice.begin_download(&id) {
        return Err("Этот компонент уже скачивается".into());
    }
    let result = components::install(&voice.root, component, |e| {
        let _ = on_event.send(e);
    })
    .await;
    voice.end_download(&id);
    if let Err(message) = &result {
        let _ = on_event.send(components::DownloadEvent::Error { message: message.clone() });
    }
    result
}

/// Mic button: starts listening, or stops and transcribes if already listening.
#[tauri::command]
fn voice_toggle(app: AppHandle, state: State<'_, AppState>, voice: State<'_, VoiceEngine>) -> Result<(), String> {
    let cfg = state.settings.get().voice;
    if voice.is_listening() {
        voice.finish_listening(&app, &cfg);
        Ok(())
    } else {
        voice.start_listening(&app, &cfg)
    }
}

#[tauri::command]
fn voice_list_voices(voice: State<'_, VoiceEngine>) -> Result<Vec<voice::tts::VoiceInfo>, String> {
    voice.tts.voices()
}

#[tauri::command]
fn voice_test(voice: State<'_, VoiceEngine>, text: String, name: String) {
    voice.tts.stop();
    voice.tts.try_local(&name, text);
}

#[tauri::command]
fn cloud_voices() -> &'static [voice::cloud::Model] {
    voice::cloud::MODELS
}

#[tauri::command]
fn cloud_voice_test(state: State<'_, AppState>, voice: State<'_, VoiceEngine>, text: String, cloud: settings::CloudVoice) {
    voice.tts.stop();
    voice.tts.try_cloud(cloud, voice::cloud::shares_chat_key(&state.settings.get()), text);
}

/// Which key cloud voices would use: "own", "chat" or none. The key itself never leaves the backend.
#[tauri::command]
fn speech_key_source(state: State<'_, AppState>) -> Option<&'static str> {
    if settings::speech_key().ok().flatten().is_some() {
        return Some("own");
    }
    voice::cloud::key(voice::cloud::shares_chat_key(&state.settings.get())).map(|_| "chat")
}

#[tauri::command]
fn set_speech_key(key: String) -> Result<(), String> {
    settings::set_speech_key(key.trim()).map_err(|e| format!("Не удалось сохранить ключ: {e}"))
}

/// Lets the slider be heard before it is saved; without a value the saved volume returns.
#[tauri::command]
fn voice_volume(state: State<'_, AppState>, voice: State<'_, VoiceEngine>, volume: Option<f32>) {
    voice.tts.set_volume(volume.unwrap_or_else(|| state.settings.get().voice.volume));
}

#[tauri::command]
fn voice_stop_speaking(voice: State<'_, VoiceEngine>) {
    voice.tts.stop();
}

// ---- plugins and MCP ------------------------------------------------------

type PluginState<'a> = State<'a, Arc<Plugins>>;

#[tauri::command]
async fn plugins_browse(plugins: PluginState<'_>, refresh: bool) -> Result<plugins::CatalogView, String> {
    plugins.browse(refresh).await
}

#[tauri::command]
async fn plugin_install(plugins: PluginState<'_>, id: String, granted: Vec<String>, on_event: Channel<Value>) -> Result<(), String> {
    plugins
        .install(&id, granted, |done, total, phase| {
            let _ = on_event.send(json!({"done": done, "total": total, "phase": phase}));
        })
        .await
}

#[tauri::command]
async fn plugin_uninstall(plugins: PluginState<'_>, id: String) -> Result<(), String> {
    plugins.uninstall(&id).await
}

#[tauri::command]
async fn plugin_set_enabled(plugins: PluginState<'_>, id: String, enabled: bool) -> Result<(), String> {
    plugins.set_enabled(&id, enabled).await
}

#[tauri::command]
fn plugin_settings(plugins: PluginState<'_>, id: String) -> Result<Value, String> {
    plugins.settings(&id).map(|(schema, values)| json!({"schema": schema, "values": values}))
}

#[tauri::command]
async fn plugin_save_settings(plugins: PluginState<'_>, id: String, values: Value) -> Result<(), String> {
    plugins.save_settings(&id, values).await
}

#[tauri::command]
fn plugin_logs(plugins: PluginState<'_>, id: String) -> Vec<String> {
    plugins.logs(&id)
}

#[tauri::command]
async fn plugin_ui_call(plugins: PluginState<'_>, id: String, method: String, params: Value) -> Result<Value, String> {
    plugins.call_from_ui(&id, method, params).await
}

#[tauri::command]
fn mcp_status(state: State<'_, AppState>, agent: State<'_, Arc<Agent>>) -> Vec<mcp::ServerView> {
    agent.mcp.views(&state.settings.get().mcp_servers)
}

fn apply_mcp(app: &AppHandle, cfg: &Settings) {
    let changed = app.clone();
    app.state::<Arc<Agent>>().mcp.apply(&cfg.mcp_servers, move || {
        let _ = changed.emit_to("main", "mcp-changed", ());
    });
}

/// Opens an https page in the system browser (the app window itself never navigates away).
#[tauri::command]
fn open_link(url: String) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Можно открыть только веб-адрес".into());
    }
    open::that_detached(url).map_err(|e| e.to_string())
}

// ---- Steam ----------------------------------------------------------------

#[tauri::command]
async fn steam_library() -> Result<steam::Library, String> {
    tauri::async_runtime::spawn_blocking(steam::library).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn steam_running() -> Option<u32> {
    steam::running()
}

#[tauri::command]
async fn steam_cover(id: u32) -> tauri::ipc::Response {
    let bytes = tauri::async_runtime::spawn_blocking(move || steam::cover(id)).await.ok().flatten();
    tauri::ipc::Response::new(bytes.unwrap_or_default())
}

#[tauri::command]
fn steam_launch(id: u32) -> Result<(), String> {
    steam::launch(id)
}

/// Asks the model for a personality that fits the character; the page keeps or edits the answer.
#[tauri::command]
async fn persona_create(state: State<'_, AppState>, voice: State<'_, VoiceEngine>, picture: String, hint: String) -> Result<persona::Persona, String> {
    let cfg = state.settings.get();
    let key = settings::api_key().ok().flatten();
    persona::create(&cfg, key.as_deref(), &voice.root, &picture, &hint).await
}

/// Stores a finished personality and touches nothing else: the user may have changed other
/// settings while the model was writing. Without `replace` an existing text stays.
#[tauri::command]
fn persona_keep(state: State<'_, AppState>, character: String, text: String, replace: bool) -> Result<(), String> {
    let kept = state.settings.update(|s| {
        let slot = s.persona.texts.entry(character).or_default();
        if replace || slot.trim().is_empty() {
            *slot = text;
        }
    });
    kept.map(|_| ()).map_err(|e| format!("Не удалось сохранить настройки: {e}"))
}

// ---- games and reactions ---------------------------------------------------

/// What Lumi sees now, for the settings page.
#[tauri::command]
async fn games_status(games: State<'_, Arc<games::Tracker>>) -> Result<Value, String> {
    let current = games.current();
    let running = tauri::async_runtime::spawn_blocking(games::windowed_programs).await.map_err(|e| e.to_string())?;
    Ok(json!({"current": current, "programs": running, "seen": games.seen()}))
}

#[tauri::command]
fn vision_status(app: AppHandle) -> vision::Status {
    vision::status(&app)
}

/// "Look now": the remark, or the reason there is none, also appears above the character.
#[tauri::command]
async fn vision_look(app: AppHandle) -> Result<(), String> {
    let result = vision::look(&app, vision::Why::Now).await.map(|_| ());
    if let Err(e) = &result {
        companion::show(&app, &companion::Line { text: e.clone(), tags: vec![] }, false);
    }
    result
}

/// The user clicked the character: `part` is "head" or "body".
#[tauri::command]
fn companion_poke(app: AppHandle, part: String) {
    companion::poke(&app, &part);
}

/// Shows what a reaction looks like with the settings as saved.
#[tauri::command]
async fn companion_preview(app: AppHandle) -> Result<(), String> {
    companion::preview(&app).await
}

// ---- avatar ---------------------------------------------------------------

const AVATAR: &str = "avatar";

#[tauri::command]
fn avatar_list(voice: State<'_, VoiceEngine>) -> Vec<avatars::Character> {
    avatars::list(&voice.root)
}

/// The chosen character's file, or an empty answer when none is available.
#[tauri::command]
async fn avatar_model(state: State<'_, AppState>, voice: State<'_, VoiceEngine>) -> Result<tauri::ipc::Response, String> {
    let Some(path) = avatars::path(&voice.root, &state.settings.get().avatar.character) else {
        return Ok(tauri::ipc::Response::new(Vec::new()));
    };
    let bytes = tauri::async_runtime::spawn_blocking(move || std::fs::read(path)).await.map_err(|e| e.to_string())?;
    bytes.map(tauri::ipc::Response::new).map_err(|e| format!("Файл персонажа недоступен: {e}"))
}

/// Applies at once: choosing a character needs no separate "Save".
#[tauri::command]
async fn avatar_set(app: AppHandle, state: State<'_, AppState>, avatar: AvatarSettings) -> Result<(), String> {
    let cfg = state.settings.update(|s| s.avatar = avatar).map_err(|e| format!("Не удалось сохранить настройки: {e}"))?;
    apply_avatar(&app, &cfg)
}

/// Asks for a `.vrm` file, copies it into Lumi's folder and returns the new character's id.
#[tauri::command]
async fn avatar_add(app: AppHandle, voice: State<'_, VoiceEngine>) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().add_filter("Персонаж VRM", &["vrm"]).pick_file(move |f| {
        let _ = tx.send(f);
    });
    let Some(file) = rx.await.ok().flatten() else { return Ok(None) };
    let (root, file) = (voice.root.clone(), file.into_path().map_err(|e| e.to_string())?);
    tauri::async_runtime::spawn_blocking(move || avatars::import(&root, &file)).await.map_err(|e| e.to_string())?.map(Some)
}

#[tauri::command]
async fn avatar_remove(voice: State<'_, VoiceEngine>, id: String) -> Result<(), String> {
    avatars::remove(&voice.root, &id)
}

/// Shows, updates or closes the avatar window to match the settings.
fn apply_avatar(app: &AppHandle, cfg: &Settings) -> Result<(), String> {
    let existing = app.get_webview_window(AVATAR);
    if !cfg.avatar.enabled {
        return existing.map_or(Ok(()), |w| w.close()).map_err(|e| e.to_string());
    }
    // Bottom right of the main screen at first; later the page restores the place it was left at.
    let corner = app.primary_monitor().ok().flatten().map_or((100.0, 100.0), |m| {
        let area = m.work_area();
        let (at, size) = (area.position.to_logical::<f64>(m.scale_factor()), area.size.to_logical::<f64>(m.scale_factor()));
        (at.x + size.width - 360.0, at.y + size.height - 645.0)
    });
    let window = match existing {
        Some(w) => {
            let _ = w.emit_to(AVATAR, "avatar-changed", ());
            w
        }
        None => WebviewWindowBuilder::new(app, AVATAR, WebviewUrl::App("index.html#avatar".into()))
            .title("Lumi: персонаж")
            .inner_size(340.0, 640.0)
            .position(corner.0, corner.1)
            .min_inner_size(180.0, 260.0)
            .transparent(true)
            .decorations(false)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false)
            .build()
            .map_err(|e| format!("Не удалось открыть окно аватара: {e}"))?,
    };
    window.set_ignore_cursor_events(cfg.avatar.click_through).map_err(|e| e.to_string())
}

// ---- start-up -------------------------------------------------------------

fn apply_push_to_talk(app: &AppHandle, cfg: &VoiceSettings) -> Result<(), String> {
    let shortcuts = app.global_shortcut();
    shortcuts.unregister_all().map_err(|e| e.to_string())?;
    let key = cfg.push_to_talk.trim();
    if key.is_empty() {
        return Ok(());
    }
    shortcuts
        .register(key)
        .map_err(|e| format!("Не удалось назначить клавишу «{key}»: {e}. Возможно, она занята другой программой."))
}

fn on_push_to_talk(app: &AppHandle, state: ShortcutState) {
    let cfg = app.state::<AppState>().settings.get().voice;
    let voice = app.state::<VoiceEngine>();
    match state {
        ShortcutState::Pressed => {
            if let Err(e) = voice.start_listening(app, &cfg) {
                voice::emit_state(app, voice::Phase::Idle, Some(e));
            }
        }
        ShortcutState::Released => voice.finish_listening(app, &cfg),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // The same program, started as a helper that only synthesizes speech.
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == voice::neural::WORKER_FLAG) {
        let result = args.next().ok_or_else(|| "missing library path".to_string()).and_then(|lib| voice::neural::worker_main(lib.as_ref()));
        if let Err(e) = result {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Found::default())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| on_push_to_talk(app, event.state()))
                .build(),
        )
        .setup(|app| {
            let settings = SettingsStore::load(app.path().app_config_dir()?);
            let voice = VoiceEngine::new(app.handle(), app.path().app_local_data_dir()?.join("components"));
            let cfg = settings.get();
            voice.tts.configure(&cfg);
            app.manage(AppState { settings, generation: Mutex::new(None) });
            app.manage(voice);

            let data = app.path().app_local_data_dir()?;
            let plugins = Plugins::new(data.join("plugins"), Arc::new(Bridge(app.handle().clone())));
            let timers = app.handle().clone();
            let on_timer = move |label: String| {
                timers.state::<VoiceEngine>().tts.speak(format!("Время вышло: {label}"));
                let _ = timers.emit_to("main", "timer", label);
            };
            let games = Arc::new(games::Tracker::new(data.join("games.json")));
            app.manage(games.clone());
            companion::watch(app.handle().clone(), games.clone());
            app.manage(vision::Vision::new(data.join("vision.json")));
            vision::watch(app.handle().clone());
            let eyes = app.handle().clone();
            let look: agent::Look = Arc::new(move |question| {
                let app = eyes.clone();
                Box::pin(async move { vision::look(&app, vision::Why::Question(question)).await.map(Option::unwrap_or_default) })
            });
            let agent = Agent::new(plugins.clone(), Arc::default(), games, data.join("tools.jsonl"), Arc::new(on_timer), look);
            app.manage(plugins.clone());
            app.manage(Arc::new(agent));
            tauri::async_runtime::spawn(async move {
                if let Err(e) = plugins.start_all().await {
                    eprintln!("plugins: {e}");
                }
            });
            apply_mcp(app.handle(), &cfg);
            if let Err(e) = apply_avatar(app.handle(), &cfg) {
                eprintln!("{e}");
            }
            if let Err(e) = apply_push_to_talk(app.handle(), &cfg.voice) {
                eprintln!("{e}"); // the settings page shows the same error when saved again
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            has_api_key,
            set_api_key,
            list_models,
            chat,
            stop_chat,
            voice_components,
            voice_download,
            voice_toggle,
            voice_list_voices,
            voice_test,
            cloud_voices,
            cloud_voice_test,
            speech_key_source,
            set_speech_key,
            voice_volume,
            voice_stop_speaking,
            tool_decide,
            tool_journal,
            plugins_browse,
            plugin_install,
            plugin_uninstall,
            plugin_set_enabled,
            plugin_settings,
            plugin_save_settings,
            plugin_logs,
            plugin_ui_call,
            mcp_status,
            open_link,
            steam_library,
            steam_running,
            steam_cover,
            steam_launch,
            avatar_model,
            avatar_list,
            persona_create,
            persona_keep,
            games_status,
            companion_poke,
            companion_preview,
            avatar_set,
            avatar_add,
            avatar_remove,
            vision_status,
            vision_look,
            updates::update_check,
            updates::update_install
        ])
        .on_window_event(|window, event| {
            // The avatar has no taskbar button, so it must not outlive the main window.
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                window.app_handle().exit(0);
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running Lumi");
}
