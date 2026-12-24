//! Plugin workshop: browses the public Astra catalogue and runs its plugins in Lumi.

pub mod catalog;
pub mod host;
pub mod package;
mod runtime;
mod ui_server;

/// Generated from the MPL-2.0 `proto/astra/plugin.proto`.
#[allow(clippy::all, dead_code)]
pub mod pb {
    tonic::include_proto!("astra");
}

use catalog::{Catalog, Entry, Release};
use host::{HostBridge, HostService, Session, Shared};
use package::Manifest;
use pb::{plugin_capability_service_client::PluginCapabilityServiceClient, plugin_host_service_server::PluginHostServiceServer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tonic::transport::Channel;

const START_TIMEOUT: Duration = Duration::from_secs(20);
const STOP_GRACE: Duration = Duration::from_secs(5);
const HEALTH_EVERY: Duration = Duration::from_secs(15);
const CALL_TIMEOUT: u64 = 60;
const MAX_MESSAGE: usize = 64 * 1024 * 1024;

/// What Lumi remembers about an installed plugin, kept outside the plugin's own folder.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Record {
    version: String,
    sha256: String,
    enabled: bool,
    granted: Vec<String>,
    #[serde(default)]
    config: Value,
    install_id: String,
}

#[derive(Clone)]
struct Running {
    client: PluginCapabilityServiceClient<Channel>,
    token: String,
    timeout: Duration,
    tools: Vec<ToolInfo>,
    pages: Vec<PageInfo>,
    stop: Arc<tokio::sync::Notify>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Clone, Debug, Serialize)]
pub struct PageInfo {
    pub id: String,
    pub slot: String,
    pub label: String,
    pub url: String,
    pub height: i32,
}

#[derive(Clone, Debug, Serialize)]
pub struct PermissionView {
    pub id: String,
    pub reason: String,
}

/// One card in the workshop.
#[derive(Clone, Debug, Serialize)]
pub struct PluginView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub license: String,
    pub repository: String,
    pub icon: String,
    pub version: String,
    pub size: u64,
    pub updated_at: String,
    pub reviewed: bool,
    pub capabilities: Vec<String>,
    pub permissions: Vec<PermissionView>,
    /// "full", "partial" or "none".
    pub compat: &'static str,
    pub missing: Vec<&'static str>,
    pub revoked: Option<String>,
    pub installed: Option<InstalledView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct InstalledView {
    pub version: String,
    pub enabled: bool,
    /// "running", "starting", "stopped" or "error".
    pub status: String,
    pub error: Option<String>,
    pub granted: Vec<String>,
    pub has_settings: bool,
    pub tools: Vec<ToolInfo>,
    pub pages: Vec<PageInfo>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CatalogView {
    pub plugins: Vec<PluginView>,
    pub issued_at: String,
    pub offline: bool,
}

/// Which of the plugin's abilities Lumi cannot use, in words for the card.
fn compatibility(caps: &[String]) -> (&'static str, Vec<&'static str>) {
    let has = |c: &str| caps.iter().any(|x| x == c);
    let missing: Vec<&'static str> = [
        ("dom_access", "встраивание в окно Astra"),
        ("client", "собственный чат-клиент"),
        ("stt", "распознавание речи"),
        ("tts", "озвучка"),
        ("ai_provider", "свой провайдер ИИ"),
        ("image_provider", "генерация картинок"),
        ("music_provider", "виджет плеера"),
        ("native_widgets", "системные виджеты"),
        ("event_handlers", "события приложения"),
        ("web_search", "веб-поиск"),
        ("actions", "действия команд"),
        ("triggers", "триггеры команд"),
    ]
    .into_iter()
    .filter(|(c, _)| has(c))
    .map(|(_, label)| label)
    .collect();
    let level = if !has("tools") && (!has("ui_contributions") || has("dom_access")) {
        "none"
    } else if missing.is_empty() {
        "full"
    } else {
        "partial"
    };
    (level, missing)
}

fn random_token() -> String {
    let mut b = [0u8; 24];
    getrandom::getrandom(&mut b).expect("system randomness");
    crate::net::hex(&b)
}

pub struct Plugins {
    root: PathBuf,
    shared: Arc<Shared>,
    bridge: Arc<dyn HostBridge>,
    records: Mutex<BTreeMap<String, Record>>,
    running: Mutex<HashMap<String, Running>>,
    errors: Mutex<HashMap<String, String>>,
    catalog: Mutex<Option<Catalog>>,
    ports: OnceLock<(u16, u16)>,
    /// Installing, starting and stopping one after another keeps folders and processes in step.
    changing: tokio::sync::Mutex<()>,
}

type Client = PluginCapabilityServiceClient<Channel>;

fn authorized<T>(token: &str, msg: T, timeout: Duration) -> tonic::Request<T> {
    let mut req = tonic::Request::new(msg);
    req.metadata_mut().insert("x-plugin-token", token.parse().expect("hex token"));
    req.set_timeout(timeout);
    req
}

impl Plugins {
    pub fn new(root: PathBuf, bridge: Arc<dyn HostBridge>) -> Arc<Self> {
        let records = fs::read(root.join("installed.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Arc::new(Self {
            root,
            shared: Arc::default(),
            bridge,
            records: Mutex::new(records),
            running: Mutex::default(),
            errors: Mutex::default(),
            catalog: Mutex::default(),
            ports: OnceLock::new(),
            changing: tokio::sync::Mutex::default(),
        })
    }

    /// Opens the loopback servers and starts every enabled plugin.
    pub async fn start_all(self: &Arc<Self>) -> Result<(), String> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| e.to_string())?;
        let grpc = listener.local_addr().map_err(|e| e.to_string())?.port();
        let service = PluginHostServiceServer::new(HostService { shared: self.shared.clone(), bridge: self.bridge.clone() })
            .max_decoding_message_size(MAX_MESSAGE);
        tokio::spawn(
            tonic::transport::Server::builder()
                .add_service(service)
                .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener)),
        );
        let ui = ui_server::start(self.root.clone()).await.map_err(|e| e.to_string())?;
        let _ = self.ports.set((grpc, ui));

        if let Ok(c) = Catalog::load(&self.root.join("_catalog"), false).await {
            *self.catalog.lock().unwrap() = Some(c);
        }
        let ids: Vec<String> = self.records.lock().unwrap().iter().filter(|(_, r)| r.enabled).map(|(id, _)| id.clone()).collect();
        for id in ids {
            let me = self.clone();
            tokio::spawn(async move {
                let _guard = me.changing.lock().await;
                let _ = me.start(&id).await;
            });
        }
        Ok(())
    }

    fn save(&self) -> Result<(), String> {
        fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        let tmp = self.root.join("installed.json.tmp");
        let json = serde_json::to_vec_pretty(&*self.records.lock().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&tmp, json).and_then(|_| fs::rename(&tmp, self.root.join("installed.json"))).map_err(|e| e.to_string())
    }

    fn record(&self, id: &str) -> Result<Record, String> {
        self.records.lock().unwrap().get(id).cloned().ok_or_else(|| "Плагин не установлен".into())
    }

    fn home(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    // ---- workshop ---------------------------------------------------------

    pub async fn browse(&self, refresh: bool) -> Result<CatalogView, String> {
        let held = self.catalog.lock().unwrap().clone().filter(|_| !refresh);
        let catalog = match held {
            Some(c) => Some(c),
            None => match Catalog::load(&self.root.join("_catalog"), refresh).await {
                Ok(c) => {
                    *self.catalog.lock().unwrap() = Some(c.clone());
                    Some(c)
                }
                // Installed plugins must stay manageable without the catalogue.
                Err(e) if self.records.lock().unwrap().is_empty() => return Err(e),
                Err(_) => None,
            },
        };
        let mut plugins: Vec<PluginView> = catalog
            .iter()
            .flat_map(|c| c.entries.iter().filter_map(|e| Some(self.view(c, e, e.latest()?))))
            .collect();
        let ids: Vec<String> = self.records.lock().unwrap().keys().cloned().collect();
        for id in ids {
            if !plugins.iter().any(|p| p.id == id) {
                plugins.extend(self.local_view(&id));
            }
        }
        plugins.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(CatalogView {
            plugins,
            issued_at: catalog.as_ref().map(|c| c.issued_at.clone()).unwrap_or_default(),
            offline: catalog.is_none_or(|c| c.offline),
        })
    }

    /// An installed plugin the catalogue no longer lists, described by its own manifest.
    fn local_view(&self, id: &str) -> Option<PluginView> {
        let installed = self.installed_view(id)?;
        let manifest = Manifest::load(&self.home(id).join("pkg")).ok();
        let capabilities: Vec<String> =
            manifest.iter().flat_map(|m| m.capabilities.iter().filter(|(_, on)| **on).map(|(c, _)| c.clone())).collect();
        let (compat, missing) = compatibility(&capabilities);
        Some(PluginView {
            id: id.into(),
            name: manifest.map_or_else(|| id.into(), |m| m.plugin.name),
            description: "Этого плагина нет в каталоге.".into(),
            author: String::new(),
            license: String::new(),
            repository: String::new(),
            icon: String::new(),
            version: installed.version.clone(),
            size: 0,
            updated_at: String::new(),
            reviewed: false,
            capabilities,
            permissions: vec![],
            compat,
            missing,
            revoked: None,
            installed: Some(installed),
        })
    }

    fn view(&self, catalog: &Catalog, e: &Entry, r: &Release) -> PluginView {
        let artifact = r.artifact();
        let (compat, missing) = compatibility(&r.capabilities);
        PluginView {
            id: e.id.clone(),
            name: e.localized("name", &e.name),
            description: e.localized("description", &e.description),
            author: e.author.clone(),
            license: e.license.clone(),
            repository: e.repository_url.clone(),
            // Only embedded pictures: a remote one would tell its server who is browsing.
            icon: if e.icon_url.starts_with("data:image/") { e.icon_url.clone() } else { String::new() },
            version: r.version.clone(),
            size: artifact.map_or(0, |a| a.size),
            updated_at: e.updated_at.clone(),
            reviewed: r.review.as_deref() == Some("reviewed"),
            capabilities: r.capabilities.clone(),
            permissions: r.permissions.iter().map(|(id, p)| PermissionView { id: id.clone(), reason: p.reason.clone() }).collect(),
            compat,
            missing,
            revoked: artifact.and_then(|a| catalog.revoked(&e.id, &r.version, &a.sha256)).map(str::to_owned),
            installed: self.installed_view(&e.id),
        }
    }

    fn installed_view(&self, id: &str) -> Option<InstalledView> {
        let r = self.records.lock().unwrap().get(id).cloned()?;
        let running = self.running.lock().unwrap().get(id).cloned();
        let error = self.errors.lock().unwrap().get(id).cloned();
        let starting = self.shared.sessions.lock().unwrap().contains_key(id);
        Some(InstalledView {
            version: r.version,
            enabled: r.enabled,
            status: match (&running, &error) {
                (Some(_), _) => "running",
                (None, _) if starting => "starting",
                (None, Some(_)) => "error",
                _ => "stopped",
            }
            .into(),
            error,
            granted: r.granted,
            has_settings: Manifest::load(&self.home(id).join("pkg")).is_ok_and(|m| m.config.is_some()),
            tools: running.as_ref().map(|r| r.tools.clone()).unwrap_or_default(),
            pages: running.map(|r| r.pages).unwrap_or_default(),
        })
    }

    /// Installs or updates the newest catalogue release with exactly the permissions the user ticked.
    pub async fn install(self: &Arc<Self>, id: &str, granted: Vec<String>, mut progress: impl FnMut(u64, u64, &str)) -> Result<(), String> {
        let _guard = self.changing.lock().await;
        let catalog = self.catalog.lock().unwrap().clone().ok_or("Сначала откройте каталог")?;
        let entry = catalog.find(id).ok_or("Такого плагина нет в каталоге")?;
        let release = entry.latest().ok_or("Нет версии для этого компьютера")?;
        let artifact = release.artifact().ok_or("Нет версии для этого компьютера")?;
        if let Some(reason) = catalog.revoked(id, &release.version, &artifact.sha256) {
            return Err(format!("Плагин отозван: {reason}"));
        }
        if compatibility(&release.capabilities).0 == "none" {
            return Err("Этот плагин не работает в Lumi".into());
        }
        let home = self.home(id);
        let staged = home.join("pkg.new");
        let zip = home.join("package.zip");
        crate::net::download_verified(&artifact.url, &zip, artifact.size, &artifact.sha256, |done| {
            progress(done, artifact.size, "download")
        })
        .await?;
        progress(artifact.size, artifact.size, "prepare");
        let unpacked = package::unzip(&zip, &staged).map_err(|e| format!("Не удалось распаковать плагин: {e}"));
        let _ = fs::remove_file(&zip);
        unpacked?;
        let manifest = Manifest::load(&staged)?;
        if manifest.plugin.id != id || manifest.plugin.version != release.version {
            let _ = fs::remove_dir_all(&staged);
            return Err("Содержимое пакета не соответствует каталогу".into());
        }
        let granted = granted.into_iter().filter(|g| release.permissions.contains_key(g)).collect();
        self.activate(&manifest, &staged, &artifact.sha256, granted).await
    }

    /// Swaps an unpacked package in, prepares its runtime and starts it.
    async fn activate(self: &Arc<Self>, manifest: &Manifest, staged: &Path, sha256: &str, granted: Vec<String>) -> Result<(), String> {
        let id = manifest.plugin.id.as_str();
        let home = self.home(id);
        self.stop(id).await;
        let pkg = home.join("pkg");
        if pkg.exists() {
            fs::remove_dir_all(&pkg).map_err(|e| format!("Не удалось заменить старую версию: {e}"))?;
        }
        fs::rename(staged, &pkg).map_err(|e| e.to_string())?;
        {
            let mut records = self.records.lock().unwrap();
            let old = records.get(id).cloned();
            records.insert(
                id.to_owned(),
                Record {
                    version: manifest.plugin.version.clone(),
                    sha256: sha256.to_owned(),
                    enabled: true,
                    granted,
                    config: old.as_ref().map(|o| o.config.clone()).unwrap_or_else(|| Value::Object(Default::default())),
                    install_id: old.map_or_else(random_token, |o| o.install_id),
                },
            );
        }
        self.save()?;
        if let Err(e) = runtime::prepare(manifest, &home, &pkg, &self.root.join("_tools")).await {
            self.errors.lock().unwrap().insert(id.to_owned(), e.clone());
            self.bridge.status_changed();
            return Err(e);
        }
        self.start(id).await
    }

    pub async fn uninstall(&self, id: &str) -> Result<(), String> {
        let _guard = self.changing.lock().await;
        self.record(id)?;
        self.stop(id).await;
        self.records.lock().unwrap().remove(id);
        self.errors.lock().unwrap().remove(id);
        self.save()?;
        // Windows may hold files for a moment after the process ends.
        for attempt in 0.. {
            match fs::remove_dir_all(self.home(id)) {
                Err(e) if attempt == 10 => return Err(format!("Плагин отключён, но папку удалить не удалось: {e}")),
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => tokio::time::sleep(Duration::from_millis(200)).await,
                _ => break,
            }
        }
        self.bridge.status_changed();
        Ok(())
    }

    pub async fn set_enabled(self: &Arc<Self>, id: &str, enabled: bool) -> Result<(), String> {
        let _guard = self.changing.lock().await;
        self.records.lock().unwrap().get_mut(id).ok_or("Плагин не установлен")?.enabled = enabled;
        self.save()?;
        self.stop(id).await;
        if enabled { self.start(id).await } else { Ok(()) }
    }

    pub fn settings(&self, id: &str) -> Result<(Value, Value), String> {
        let config = self.record(id)?.config;
        let schema = Manifest::load(&self.home(id).join("pkg"))?.config.map(|c| c.schema).unwrap_or_else(|| "{}".into());
        Ok((serde_json::from_str(&schema).map_err(|e| format!("Ошибка в описании настроек: {e}"))?, config))
    }

    pub async fn save_settings(&self, id: &str, config: Value) -> Result<(), String> {
        let json = config.to_string();
        self.records.lock().unwrap().get_mut(id).ok_or("Плагин не установлен")?.config = config;
        self.save()?;
        if let Some(s) = self.shared.sessions.lock().unwrap().get_mut(id) {
            s.config_json = json.clone();
        }
        let running = self.running.lock().unwrap().get(id).cloned();
        if let Some(mut r) = running {
            let msg = authorized(&r.token, pb::PluginConfigChangedMsg { config_json: json }, Duration::from_secs(20));
            match r.client.on_config_changed(msg).await {
                Err(e) if e.code() != tonic::Code::Unimplemented => return Err(format!("Плагин не принял настройки: {}", e.message())),
                _ => {}
            }
        }
        Ok(())
    }

    pub fn logs(&self, id: &str) -> Vec<String> {
        self.shared.logs.lock().unwrap().get(id).cloned().unwrap_or_default()
    }

    // ---- processes --------------------------------------------------------

    async fn start(self: &Arc<Self>, id: &str) -> Result<(), String> {
        self.errors.lock().unwrap().remove(id);
        let result = self.launch(id).await;
        if let Err(e) = &result {
            self.shared.sessions.lock().unwrap().remove(id);
            self.shared.log(id, format!("[Lumi] {e}"));
            self.errors.lock().unwrap().insert(id.to_owned(), e.clone());
        }
        self.bridge.status_changed();
        result
    }

    async fn launch(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let record = self.record(id)?;
        if let Some(c) = &*self.catalog.lock().unwrap() {
            if let Some(reason) = c.revoked(id, &record.version, &record.sha256) {
                return Err(format!("Плагин отозван: {reason}"));
            }
        }
        let (grpc, ui) = *self.ports.get().ok_or("Сервер плагинов не запущен")?;
        let home = self.home(id);
        let pkg = home.join("pkg");
        let manifest = Manifest::load(&pkg)?;
        let caps = manifest.capability_list();
        let spawn_token = random_token();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.shared.sessions.lock().unwrap().insert(
            id.to_owned(),
            Session {
                plugin_id: id.to_owned(),
                spawn_token: spawn_token.clone(),
                session_token: random_token(),
                granted: record.granted,
                config_json: record.config.to_string(),
                install_id: record.install_id,
                on_register: Some(tx),
            },
        );

        let mut cmd = runtime::command(&manifest, &home, &pkg)?;
        cmd.arg(format!("--daemon-addr=127.0.0.1:{grpc}"))
            .arg(format!("--plugin-id={id}"))
            .arg(format!("--auth-token={spawn_token}"))
            .env("ASTRA_PLUGIN_CAPABILITIES", caps.join(","))
            .env("ASTRA_PLUGIN_CAPABILITY_AUTH", "require")
            .env("ASTRA_PLUGIN_DIR", &pkg)
            .env("PYTHONUTF8", "1")
            .env("PYTHONUNBUFFERED", "1")
            .env("PYTHONDONTWRITEBYTECODE", "1");
        self.shared.log(id, format!("[Lumi] запуск версии {}", record.version));
        let mut process = crate::proc::spawn(cmd).map_err(|e| format!("Не удалось запустить плагин: {e}"))?;
        self.pipe_log(id, process.child.stdout.take());
        self.pipe_log(id, process.child.stderr.take());

        let port = tokio::select! {
            port = rx => port.map_err(|_| "Плагин не зарегистрировался".to_string())?,
            _ = tokio::time::sleep(START_TIMEOUT) => return Err("Плагин не ответил за 20 секунд".into()),
            status = process.child.wait() => {
                tokio::time::sleep(Duration::from_millis(100)).await; // let the last log lines arrive
                let code = status.ok().and_then(|s| s.code()).unwrap_or(-1);
                return Err(format!("Плагин завершился при запуске (код {code}). Подробности в журнале."));
            }
        };

        // The port is already bound, but the plugin serves it only after its own start-up.
        let channel = tokio::time::timeout(START_TIMEOUT, connect(port)).await.map_err(|_| "Плагин не принял соединение")??;
        let mut client = Client::new(channel).max_decoding_message_size(MAX_MESSAGE);
        let call = |t| Duration::from_secs(t);
        let has = |c: &str| caps.iter().any(|x| x == c);
        let mut tools = Vec::new();
        if has("tools") {
            let r = client
                .list_tools(authorized(&spawn_token, pb::Empty {}, call(20)))
                .await
                .map_err(|e| format!("Плагин не отдал список инструментов: {}", e.message()))?;
            tools = r
                .into_inner()
                .tools
                .into_iter()
                .map(|t| ToolInfo {
                    parameters: serde_json::from_str(&t.parameters_json).unwrap_or_else(|_| serde_json::json!({"type": "object"})),
                    name: t.name,
                    description: t.description,
                })
                .collect();
        }
        let mut pages = Vec::new();
        if has("ui_contributions") {
            if let Ok(r) = client.get_ui_contributions(authorized(&spawn_token, pb::Empty {}, call(20))).await {
                pages = r
                    .into_inner()
                    .contributions
                    .into_iter()
                    .filter(|c| matches!(c.slot.as_str(), "page.custom" | "settings.custom"))
                    .filter(|c| package::is_safe_relative(c.url.split(['?', '#']).next().unwrap_or_default()))
                    .map(|c| PageInfo {
                        url: format!("http://{id}.localhost:{ui}/{}", c.url),
                        id: c.id,
                        slot: c.slot,
                        label: if c.label.is_empty() || c.label.starts_with('$') { manifest.plugin.name.clone() } else { c.label },
                        height: c.height,
                    })
                    .collect();
            }
        }

        let stop = Arc::new(tokio::sync::Notify::new());
        let timeout = Duration::from_secs(manifest.plugin.call_timeout_secs.unwrap_or(CALL_TIMEOUT).clamp(5, 900));
        let running = Running { client, token: spawn_token, timeout, tools, pages, stop };
        self.running.lock().unwrap().insert(id.to_owned(), running.clone());
        tokio::spawn(self.clone().supervise(id.to_owned(), process, running));
        Ok(())
    }

    fn pipe_log(&self, id: &str, pipe: Option<impl AsyncRead + Unpin + Send + 'static>) {
        let Some(pipe) = pipe else { return };
        let (shared, id) = (self.shared.clone(), id.to_owned());
        tokio::spawn(async move {
            let mut reader = BufReader::new(pipe);
            let mut line = Vec::new();
            while reader.read_until(b'\n', &mut line).await.is_ok_and(|n| n > 0) {
                shared.log(&id, String::from_utf8_lossy(&line).trim_end());
                line.clear();
            }
        });
    }

    /// Owns the process: ends it on request, and notices when it dies or stops answering.
    async fn supervise(self: Arc<Self>, id: String, mut process: crate::proc::Process, mut r: Running) {
        let failure = loop {
            tokio::select! {
                _ = r.stop.notified() => {
                    let _ = r.client.shutdown(authorized(&r.token, pb::Empty {}, STOP_GRACE)).await;
                    let _ = tokio::time::timeout(STOP_GRACE, process.child.wait()).await;
                    break None;
                }
                status = process.child.wait() => {
                    let code = status.ok().and_then(|s| s.code()).unwrap_or(-1);
                    break Some(format!("Плагин неожиданно завершился (код {code})"));
                }
                _ = tokio::time::sleep(HEALTH_EVERY) => {
                    let probe = authorized(&r.token, pb::Empty {}, Duration::from_secs(10));
                    if let Err(e) = r.client.health_check(probe).await {
                        break Some(format!("Плагин перестал отвечать: {}", e.message()));
                    }
                }
            }
        };
        drop(process); // closes the job and with it every child process
        self.running.lock().unwrap().remove(&id);
        self.shared.sessions.lock().unwrap().remove(&id);
        if let Some(e) = failure {
            self.shared.log(&id, format!("[Lumi] {e}"));
            self.errors.lock().unwrap().insert(id, e);
        }
        self.bridge.status_changed();
    }

    async fn stop(&self, id: &str) {
        let Some(r) = self.running.lock().unwrap().get(id).cloned() else { return };
        r.stop.notify_one();
        while self.running.lock().unwrap().contains_key(id) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    // ---- calls ------------------------------------------------------------

    /// Tools of all running plugins as (plugin id, tool).
    pub fn tools(&self) -> Vec<(String, ToolInfo)> {
        let running = self.running.lock().unwrap();
        let mut all: Vec<_> = running.iter().flat_map(|(id, r)| r.tools.iter().map(move |t| (id.clone(), t.clone()))).collect();
        all.sort_by(|a, b| (&a.0, &a.1.name).cmp(&(&b.0, &b.1.name)));
        all
    }

    fn get_running(&self, id: &str) -> Result<Running, String> {
        self.running.lock().unwrap().get(id).cloned().ok_or_else(|| format!("Плагин {id} не запущен"))
    }

    pub async fn call_tool(&self, id: &str, tool: &str, arguments: &Value) -> Result<String, String> {
        let mut r = self.get_running(id)?;
        let msg = pb::PluginCallToolRequest {
            tool_name: tool.into(),
            arguments_json: arguments.to_string(),
            invocation: Some(pb::PluginInvocation { conversation_id: "main".into() }),
            attachments: Vec::new(),
        };
        let reply = r.client.call_tool(authorized(&r.token, msg, r.timeout)).await.map_err(|e| e.message().to_owned())?.into_inner();
        if reply.success {
            Ok(reply.result)
        } else {
            Err(reply.error_detail.map(|d| d.message).filter(|m| !m.is_empty()).unwrap_or(reply.error))
        }
    }

    pub async fn call_from_ui(&self, id: &str, method: String, params: Value) -> Result<Value, String> {
        let mut r = self.get_running(id)?;
        let msg = pb::PluginUiCallRequest { method, params_json: params.to_string(), widget_context: None };
        let reply = r.client.call_from_ui(authorized(&r.token, msg, r.timeout)).await.map_err(|e| e.message().to_owned())?.into_inner();
        if !reply.error.is_empty() {
            return Err(reply.error);
        }
        // Plugins may answer with bare text; pass that through as a string.
        Ok(serde_json::from_str(&reply.result_json).unwrap_or(Value::String(reply.result_json)))
    }
}

async fn connect(port: u16) -> Result<Channel, String> {
    let endpoint = tonic::transport::Endpoint::from_shared(format!("http://127.0.0.1:{port}")).map_err(|e| e.to_string())?;
    loop {
        match endpoint.connect().await {
            Ok(c) => return Ok(c),
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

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

    fn caps(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn compatibility_levels() {
        assert_eq!(compatibility(&caps(&["tools", "ui_contributions"])).0, "full");
        assert_eq!(compatibility(&caps(&["tools", "stt"])).0, "partial");
        assert_eq!(compatibility(&caps(&["stt"])).0, "none");
        assert_eq!(compatibility(&caps(&["dom_access", "ui_contributions"])).0, "none");
    }

    fn copy_dir(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for e in fs::read_dir(from).unwrap().flatten() {
            let dest = to.join(e.file_name());
            if e.path().is_dir() { copy_dir(&e.path(), &dest) } else { fs::copy(e.path(), dest).map(|_| ()).unwrap() }
        }
    }

    /// Runs our own example plugin on the official Python SDK, from a non-ASCII folder.
    /// Needs network (uv, Python, PyPI): `cargo test -- --ignored example_plugin`.
    #[tokio::test]
    #[ignore]
    async fn example_plugin_works_end_to_end() {
        let root = std::env::temp_dir().join(format!("lumi-плагины-{}", std::process::id()));
        let p = Plugins::new(root.clone(), Arc::new(NoBridge));
        p.start_all().await.unwrap();
        let id = "hello-lumi";
        let staged = root.join(id).join("pkg.new");
        copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/hello-lumi"), &staged);
        let manifest = Manifest::load(&staged).unwrap();
        if let Err(e) = p.activate(&manifest, &staged, "", vec![]).await {
            panic!("{e}\n{}", p.logs(id).join("\n"));
        }
        let view = p.installed_view(id).unwrap();
        assert_eq!((view.status.as_str(), view.has_settings), ("running", true));
        assert_eq!(p.tools()[0].1.name, "greet");
        assert!(p.tools()[0].1.parameters["properties"]["name"].is_object());

        let args = serde_json::json!({"name": "Мир"});
        assert_eq!(p.call_tool(id, "greet", &args).await.unwrap(), "Hello, Мир!");
        p.save_settings(id, serde_json::json!({"greeting": "Привет"})).await.unwrap();
        assert_eq!(p.call_tool(id, "greet", &args).await.unwrap(), "Привет, Мир!");
        assert_eq!(p.call_from_ui(id, "greet_ui".into(), args).await.unwrap()["text"], "Привет, Мир!");
        assert!(p.call_tool(id, "missing", &Value::Null).await.is_err());
        assert!(p.logs(id).iter().any(|l| l.contains("greeting")), "{:?}", p.logs(id));

        // reqwest does not resolve *.localhost by itself, so send the host name explicitly.
        let page = &view.pages[0].url;
        let host = page.split('/').nth(2).unwrap().to_owned();
        let url = page.replace("hello-lumi.localhost", "127.0.0.1");
        let html = crate::net::client().get(&url).header("host", host).send().await.unwrap().text().await.unwrap();
        assert!(html.contains("window.astra") && html.contains("greet_ui"));
        assert_eq!(crate::net::client().get(&url).send().await.unwrap().status(), 404);

        p.set_enabled(id, false).await.unwrap();
        assert_eq!(p.installed_view(id).unwrap().status, "stopped");
        p.set_enabled(id, true).await.unwrap();
        assert_eq!(p.call_tool(id, "greet", &serde_json::json!({"name": "x"})).await.unwrap(), "Привет, x!");
        p.uninstall(id).await.unwrap();
        assert!(!root.join(id).exists());
        let _ = fs::remove_dir_all(root);
    }
}
