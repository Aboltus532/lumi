//! MCP client over stdio (JSON-RPC 2.0, one message per line).

use crate::proc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, Command},
    sync::oneshot,
};

const PROTOCOL: &str = "2025-06-18";
const START_TIMEOUT: Duration = Duration::from_secs(60); // `npx` may download the server first
const CALL_TIMEOUT: Duration = Duration::from_secs(120);

/// One entry of the usual `mcpServers` object.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ServerConfig {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub disabled: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

pub struct Client {
    stdin: Arc<tokio::sync::Mutex<ChildStdin>>,
    pending: Pending,
    next: AtomicU64,
    pub tools: Vec<McpTool>,
    _process: proc::Process,
}

/// `npx` and friends are `.cmd` files on Windows, which `Command` finds only by full name.
fn resolve(command: &str) -> PathBuf {
    if cfg!(windows) && !command.contains(['/', '\\', '.']) {
        if let Some(path) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path) {
                for ext in ["exe", "cmd", "bat"] {
                    let file = dir.join(format!("{command}.{ext}"));
                    if file.is_file() {
                        return file;
                    }
                }
            }
        }
    }
    command.into()
}

impl Client {
    pub async fn connect(cfg: &ServerConfig) -> Result<Self, String> {
        let mut cmd = Command::new(resolve(&cfg.command));
        cmd.args(&cfg.args).envs(&cfg.env);
        let mut process = proc::spawn(cmd).map_err(|e| format!("Не удалось запустить «{}»: {e}", cfg.command))?;
        let stdin = Arc::new(tokio::sync::Mutex::new(process.child.stdin.take().expect("piped")));
        let stdout = process.child.stdout.take().expect("piped");
        let stderr = process.child.stderr.take().expect("piped");
        let pending: Pending = Arc::default();
        let last_error = Arc::new(Mutex::new(String::new()));

        let errors = last_error.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if !line.trim().is_empty() {
                    *errors.lock().unwrap() = line;
                }
            }
        });
        let (waiting, writer) = (pending.clone(), stdin.clone());
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
                match (msg.get("method").and_then(Value::as_str), msg.get("id")) {
                    (Some(method), Some(id)) => {
                        // A request from the server: answer pings, politely refuse the rest.
                        let reply = if method == "ping" {
                            json!({"jsonrpc": "2.0", "id": id, "result": {}})
                        } else {
                            json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}})
                        };
                        let _ = writer.lock().await.write_all(format!("{reply}\n").as_bytes()).await;
                    }
                    (None, Some(id)) => {
                        if let Some(tx) = id.as_u64().and_then(|id| waiting.lock().unwrap().remove(&id)) {
                            let _ = tx.send(match msg.get("error") {
                                Some(e) => Err(e["message"].as_str().unwrap_or("ошибка MCP-сервера").to_owned()),
                                None => Ok(msg["result"].clone()),
                            });
                        }
                    }
                    _ => {} // notification
                }
            }
            waiting.lock().unwrap().clear(); // the server is gone: wake everyone up
        });

        let mut client = Self { stdin, pending, next: AtomicU64::new(1), tools: Vec::new(), _process: process };
        let explain = |e: String| match last_error.lock().unwrap().as_str() {
            "" => e,
            details => format!("{e} ({details})"),
        };
        let hello = json!({
            "protocolVersion": PROTOCOL,
            "capabilities": {},
            "clientInfo": {"name": "Lumi", "version": env!("CARGO_PKG_VERSION")},
        });
        client.request("initialize", hello, START_TIMEOUT).await.map_err(explain)?;
        client.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).await?;
        let mut cursor = Value::Null;
        for _ in 0..50 {
            let params = if cursor.is_null() { json!({}) } else { json!({"cursor": cursor}) };
            let page = client.request("tools/list", params, START_TIMEOUT).await?;
            for t in page["tools"].as_array().into_iter().flatten() {
                client.tools.push(McpTool {
                    name: t["name"].as_str().unwrap_or_default().into(),
                    description: t["description"].as_str().unwrap_or_default().into(),
                    parameters: t["inputSchema"].clone(),
                });
            }
            cursor = page["nextCursor"].clone();
            if cursor.is_null() {
                break;
            }
        }
        Ok(client)
    }

    async fn send(&self, msg: Value) -> Result<(), String> {
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(format!("{msg}\n").as_bytes()).await.map_err(|_| "MCP-сервер завершился".to_string())
    }

    async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).await?;
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("MCP-сервер завершился".into()),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err("MCP-сервер не ответил вовремя".into())
            }
        }
    }

    pub async fn call(&self, tool: &str, arguments: &Value) -> Result<String, String> {
        let result = self.request("tools/call", json!({"name": tool, "arguments": arguments}), CALL_TIMEOUT).await?;
        let text = result["content"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| match c["type"].as_str() {
                Some("text") => c["text"].as_str().unwrap_or_default().to_owned(),
                Some(other) => format!("[{other}]"),
                None => String::new(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        if result["isError"].as_bool() == Some(true) { Err(text) } else { Ok(text) }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ServerView {
    pub name: String,
    /// "running", "starting", "disabled" or "error".
    pub status: &'static str,
    pub error: Option<String>,
    pub tools: Vec<McpTool>,
}

enum Slot {
    Starting,
    Running(Arc<Client>),
    Failed(String),
}

#[derive(Default)]
pub struct Manager {
    servers: Mutex<BTreeMap<String, (ServerConfig, Slot)>>,
}

impl Manager {
    /// Starts, restarts and stops servers so that they match `wanted`.
    pub fn apply(self: &Arc<Self>, wanted: &BTreeMap<String, ServerConfig>, on_change: impl Fn() + Clone + Send + 'static) {
        let mut servers = self.servers.lock().unwrap();
        servers.retain(|name, (cfg, _)| wanted.get(name) == Some(cfg));
        for (name, cfg) in wanted {
            if cfg.disabled || servers.contains_key(name) {
                continue;
            }
            servers.insert(name.clone(), (cfg.clone(), Slot::Starting));
            let (me, name, cfg, on_change) = (self.clone(), name.clone(), cfg.clone(), on_change.clone());
            tauri::async_runtime::spawn(async move {
                let slot = match Client::connect(&cfg).await {
                    Ok(c) => Slot::Running(Arc::new(c)),
                    Err(e) => Slot::Failed(e),
                };
                if let Some(entry) = me.servers.lock().unwrap().get_mut(&name) {
                    if entry.0 == cfg {
                        entry.1 = slot;
                    }
                }
                on_change();
            });
        }
    }

    pub fn views(&self, wanted: &BTreeMap<String, ServerConfig>) -> Vec<ServerView> {
        let servers = self.servers.lock().unwrap();
        wanted
            .keys()
            .map(|name| {
                let (status, error, tools) = match servers.get(name).map(|(_, slot)| slot) {
                    None => ("disabled", None, vec![]),
                    Some(Slot::Starting) => ("starting", None, vec![]),
                    Some(Slot::Failed(e)) => ("error", Some(e.clone()), vec![]),
                    Some(Slot::Running(c)) => ("running", None, c.tools.clone()),
                };
                ServerView { name: name.clone(), status, error, tools }
            })
            .collect()
    }

    pub fn clients(&self) -> Vec<(String, Arc<Client>)> {
        self.servers
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(name, (_, slot))| match slot {
                Slot::Running(c) => Some((name.clone(), c.clone())),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> ServerConfig {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp_echo.mjs");
        ServerConfig { command: "node".into(), args: vec![script.into()], ..Default::default() }
    }

    #[tokio::test]
    async fn talks_to_a_stdio_server() {
        let c = Client::connect(&server()).await.unwrap();
        // Two pages, and a ping the server sends us in between.
        assert_eq!(c.tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["echo", "fail"]);
        assert_eq!(c.call("echo", &json!({"text": "привет"})).await.unwrap(), "привет");
        assert_eq!(c.call("fail", &json!({})).await.unwrap_err(), "сломалось");
    }

    #[tokio::test]
    async fn missing_program_is_an_error() {
        let cfg = ServerConfig { command: "lumi-no-such-program".into(), ..Default::default() };
        assert!(Client::connect(&cfg).await.is_err());
    }
}
