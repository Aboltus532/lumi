//! `PluginHostService`: what a running plugin may ask Lumi for.

use super::pb::{self, plugin_host_service_server::PluginHostService};
use std::{
    collections::HashMap,
    pin::Pin,
    sync::{Arc, Mutex},
};
use tokio::sync::{mpsc, oneshot};
use tokio_stream::{wrappers::ReceiverStream, Stream, StreamExt};
use tonic::{Request, Response, Status};

/// What plugins can reach in the rest of the app. A trait so tests can run without a window.
pub trait HostBridge: Send + Sync + 'static {
    fn speak(&self, text: String);
    fn stop_speaking(&self);
    /// Runs one model turn; pieces of text arrive in the channel, then it closes.
    fn chat(&self, text: String) -> mpsc::Receiver<Result<String, String>>;
    /// (provider, model, base url)
    fn ai_settings(&self) -> (String, String, String);
    fn push_ui(&self, plugin: &str, event: &str, payload_json: &str);
    fn status_changed(&self);
}

pub struct Session {
    pub plugin_id: String,
    pub spawn_token: String,
    pub session_token: String,
    pub granted: Vec<String>,
    pub config_json: String,
    pub install_id: String,
    pub on_register: Option<oneshot::Sender<u16>>,
}

const MAX_LOG: usize = 400;

/// State shared between the manager and the gRPC service.
#[derive(Default)]
pub struct Shared {
    pub sessions: Mutex<HashMap<String, Session>>,
    pub logs: Mutex<HashMap<String, Vec<String>>>,
    variables: Mutex<HashMap<(String, String), String>>,
}

impl Shared {
    pub fn log(&self, plugin: &str, line: impl Into<String>) {
        let mut logs = self.logs.lock().unwrap();
        let lines = logs.entry(plugin.to_owned()).or_default();
        lines.push(line.into().chars().take(2000).collect());
        if lines.len() > MAX_LOG {
            let extra = lines.len() - MAX_LOG;
            lines.drain(..extra);
        }
    }
}

pub struct HostService {
    pub shared: Arc<Shared>,
    pub bridge: Arc<dyn HostBridge>,
}

struct Caller {
    id: String,
    config: String,
    install_id: String,
}

impl HostService {
    /// Identifies the caller by its session token and checks what the user allowed it.
    fn caller<T>(&self, req: &Request<T>, permission: Option<&str>) -> Result<Caller, Status> {
        let token = req.metadata().get("x-session-token").and_then(|t| t.to_str().ok()).unwrap_or_default();
        let sessions = self.shared.sessions.lock().unwrap();
        let s = sessions
            .values()
            .find(|s| !token.is_empty() && s.session_token == token)
            .ok_or_else(|| Status::unauthenticated("unknown session token"))?;
        if let Some(p) = permission {
            if !s.granted.iter().any(|g| g == p) {
                return Err(Status::permission_denied(format!("the user has not granted `{p}`")));
            }
        }
        Ok(Caller { id: s.plugin_id.clone(), config: s.config_json.clone(), install_id: s.install_id.clone() })
    }
}

type Reply<T> = Result<Response<T>, Status>;
type BoxStream<T> = Pin<Box<dyn Stream<Item = Result<T, Status>> + Send>>;

fn unsupported<T>(what: &str) -> Reply<T> {
    Err(Status::unimplemented(format!("Lumi does not support {what}")))
}

#[tonic::async_trait]
impl PluginHostService for HostService {
    async fn register(&self, req: Request<pb::PluginRegisterRequest>) -> Reply<pb::PluginRegisterResponse> {
        let r = req.into_inner();
        let mut sessions = self.shared.sessions.lock().unwrap();
        let session = sessions
            .get_mut(&r.plugin_id)
            .filter(|s| s.spawn_token == r.auth_token)
            .ok_or_else(|| Status::unauthenticated("wrong spawn token"))?;
        // One registration per launch: a replayed token is useless.
        let (Some(done), Ok(port)) = (session.on_register.take(), u16::try_from(r.port)) else {
            return Err(Status::failed_precondition("already registered"));
        };
        let _ = done.send(port);
        Ok(Response::new(pb::PluginRegisterResponse {
            success: true,
            config_json: session.config_json.clone(),
            daemon_version: env!("CARGO_PKG_VERSION").into(),
            client_session_token: session.session_token.clone(),
            language: "ru".into(),
            protocol_version: 1,
            min_supported_protocol: 0,
            ..Default::default()
        }))
    }

    type SubscribeEventsStream = BoxStream<pb::PluginEventMsg>;
    async fn subscribe_events(&self, _: Request<pb::PluginEventFilter>) -> Reply<Self::SubscribeEventsStream> {
        unsupported("events")
    }

    type SendChatMessageStream = BoxStream<pb::PluginChatChunk>;
    async fn send_chat_message(&self, req: Request<pb::PluginChatRequest>) -> Reply<Self::SendChatMessageStream> {
        use pb::plugin_chat_chunk::Content;
        let who = self.caller(&req, Some("send_chat_message"))?;
        self.shared.log(&who.id, "[Lumi] плагин обратился к модели");
        let r = req.into_inner();
        let rx = self.bridge.chat(r.text);
        let conversation_id = if r.conversation_id.is_empty() { format!("plugin-{}", who.id) } else { r.conversation_id };
        let chunk = move |content| pb::PluginChatChunk {
            content: Some(content),
            conversation_id: conversation_id.clone(),
            ..Default::default()
        };
        let end = chunk.clone();
        let stream = ReceiverStream::new(rx)
            .map(move |piece| Ok(chunk(match piece {
                Ok(text) => Content::Text(text),
                Err(e) => Content::Error(e),
            })))
            .chain(tokio_stream::iter([()]).map(move |_| Ok(end(Content::Done(true)))));
        Ok(Response::new(Box::pin(stream)))
    }

    async fn fire_trigger(&self, req: Request<pb::PluginFireTriggerRequest>) -> Reply<pb::Empty> {
        let who = self.caller(&req, Some("fire_trigger"))?;
        // Lumi has no saved commands, so nothing can be listening yet.
        self.shared.log(&who.id, format!("[Lumi] триггер {} (команд нет)", req.get_ref().trigger_type));
        Ok(Response::new(pb::Empty {}))
    }

    async fn get_plugin_self_config(&self, req: Request<pb::PluginSelfIdRequest>) -> Reply<pb::PluginSelfConfigResponse> {
        let who = self.caller(&req, None)?;
        Ok(Response::new(pb::PluginSelfConfigResponse { config_json: who.config }))
    }

    async fn plugin_log(&self, req: Request<pb::PluginLogRequest>) -> Reply<pb::Empty> {
        let who = self.caller(&req, None)?;
        let r = req.into_inner();
        self.shared.log(&who.id, format!("[{}] {}", r.level, r.message));
        Ok(Response::new(pb::Empty {}))
    }

    async fn get_daemon_info(&self, req: Request<pb::Empty>) -> Reply<pb::PluginDaemonInfoResponse> {
        self.caller(&req, None)?;
        Ok(Response::new(pb::PluginDaemonInfoResponse {
            version: env!("CARGO_PKG_VERSION").into(),
            state: "running".into(),
            language: "ru".into(),
            ..Default::default()
        }))
    }

    async fn get_ai_settings(&self, req: Request<pb::GetAiSettingsRequest>) -> Reply<pb::PluginAiSettings> {
        self.caller(&req, Some("read_ai_settings"))?;
        let (provider, model, url) = self.bridge.ai_settings();
        let is_loopback = ["://localhost", "://127.0.0.1", "://[::1]"].iter().any(|h| url.contains(h));
        Ok(Response::new(pb::PluginAiSettings { provider, model, api_base_url: url, is_loopback }))
    }

    async fn set_variable(&self, req: Request<pb::PluginSetVariableRequest>) -> Reply<pb::Empty> {
        let who = self.caller(&req, Some("set_variable"))?;
        let r = req.into_inner();
        self.shared.variables.lock().unwrap().insert((who.id, r.name), r.value);
        Ok(Response::new(pb::Empty {}))
    }

    async fn set_theme_contribution(&self, _: Request<pb::PluginThemeContribution>) -> Reply<pb::Empty> {
        unsupported("plugin themes")
    }

    async fn push_to_ui(&self, req: Request<pb::PluginUiPushRequest>) -> Reply<pb::Empty> {
        let who = self.caller(&req, Some("push_to_ui"))?;
        let r = req.into_inner();
        self.bridge.push_ui(&who.id, &r.event, &r.payload_json);
        Ok(Response::new(pb::Empty {}))
    }

    async fn speak(&self, req: Request<pb::PluginSpeakRequest>) -> Reply<pb::PluginSpeakResponse> {
        self.caller(&req, Some("speak"))?;
        self.bridge.speak(req.into_inner().text);
        Ok(Response::new(pb::PluginSpeakResponse { outcome: 1, error: None }))
    }

    async fn stop_speaking(&self, req: Request<pb::Empty>) -> Reply<pb::Empty> {
        self.caller(&req, Some("speak"))?;
        self.bridge.stop_speaking();
        Ok(Response::new(pb::Empty {}))
    }

    async fn get_user_identity(&self, req: Request<pb::Empty>) -> Reply<pb::PluginUserIdentity> {
        // Lumi has no accounts: only a random id made for this plugin alone.
        let who = self.caller(&req, Some("read_user_identity"))?;
        Ok(Response::new(pb::PluginUserIdentity { install_id: who.install_id, ..Default::default() }))
    }

    async fn request_settings_change(&self, _: Request<pb::PluginSettingsChangeRequest>) -> Reply<pb::PluginSettingsChangeResponse> {
        unsupported("settings changes by plugins")
    }

    async fn propose_command(&self, _: Request<pb::PluginProposeCommandRequest>) -> Reply<pb::PluginProposeCommandResponse> {
        unsupported("saved commands")
    }
}
