//! Streaming chat client for Ollama and OpenAI-compatible servers.

use crate::settings::{ProviderKind, Settings};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::Duration};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Message {
    pub role: String,
    pub content: String,
}

/// A function the model may call.
#[derive(Clone, Debug)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// What one line of the response stream means.
#[derive(Debug, Default, PartialEq)]
pub struct Parsed {
    pub delta: Option<String>,
    /// Pieces of tool calls: (index, id, name, arguments text).
    pub calls: Vec<(usize, String, String, String)>,
    pub done: bool,
}

use crate::net::client;

fn base(cfg: &Settings) -> &str {
    cfg.base_url.trim().trim_end_matches('/')
}

/// The conversation in wire format, starting with the system prompt.
pub fn start_conversation(cfg: &Settings, messages: &[Message]) -> Vec<Value> {
    let mut system = cfg.system_prompt.trim().to_owned();
    if let Some(persona) = crate::persona::instructions(cfg) {
        system = format!("{system}\n\n{persona}").trim().to_owned();
    }
    let mut out = Vec::with_capacity(messages.len() + 1);
    if !system.is_empty() {
        out.push(json!({"role": "system", "content": system}));
    }
    out.extend(messages.iter().map(|m| json!({"role": m.role, "content": m.content})));
    out
}

/// One user message, optionally with a JPEG in base64.
pub fn user_message(provider: ProviderKind, text: &str, picture: Option<&str>) -> Value {
    match (provider, picture) {
        (_, None) => json!({"role": "user", "content": text}),
        (ProviderKind::Ollama, Some(p)) => json!({"role": "user", "content": text, "images": [p]}),
        (ProviderKind::OpenAiCompatible, Some(p)) => json!({"role": "user", "content": [
            {"type": "text", "text": text},
            {"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{p}")}},
        ]}),
    }
}

/// Whether the chosen Ollama model understands pictures.
pub async fn ollama_can_see(cfg: &Settings) -> Result<bool, String> {
    let req = client().post(format!("{}/api/show", base(cfg))).json(&json!({"model": cfg.model})).timeout(Duration::from_secs(15));
    let resp = req.send().await.map_err(|e| connect_error(cfg, e))?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(format!("В Ollama нет модели «{}». Выберите другую в настройках.", cfg.model));
    }
    let v: Value = resp.json().await.unwrap_or_default();
    Ok(v["capabilities"].as_array().is_some_and(|c| c.iter().any(|x| x == "vision")))
}

/// Records the model's tool calls so the next request can refer to them.
pub fn assistant_with_calls(provider: ProviderKind, text: &str, calls: &[ToolCall]) -> Value {
    let calls: Vec<Value> = calls
        .iter()
        .map(|c| match provider {
            ProviderKind::Ollama => json!({"function": {"name": c.name, "arguments": c.arguments}}),
            ProviderKind::OpenAiCompatible => {
                json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments.to_string()}})
            }
        })
        .collect();
    json!({"role": "assistant", "content": text, "tool_calls": calls})
}

pub fn tool_result(provider: ProviderKind, call: &ToolCall, content: &str) -> Value {
    match provider {
        ProviderKind::Ollama => json!({"role": "tool", "tool_name": call.name, "content": content}),
        ProviderKind::OpenAiCompatible => json!({"role": "tool", "tool_call_id": call.id, "content": content}),
    }
}

fn connect_error(cfg: &Settings, err: reqwest::Error) -> String {
    if err.is_connect() || err.is_timeout() {
        match cfg.provider {
            ProviderKind::Ollama => format!(
                "Не удалось подключиться к Ollama по адресу {}. Запустите Ollama и проверьте адрес в настройках.",
                base(cfg)
            ),
            ProviderKind::OpenAiCompatible => format!(
                "Не удалось подключиться к серверу {}. Проверьте, что он запущен и адрес указан верно.",
                base(cfg)
            ),
        }
    } else {
        err.to_string()
    }
}

/// Parses one line of a streamed response. Ollama sends NDJSON; OpenAI-compatible servers send SSE.
pub fn parse_line(provider: ProviderKind, line: &str) -> Result<Parsed, String> {
    let line = line.trim();
    let skip = Parsed::default();
    if line.is_empty() {
        return Ok(skip);
    }
    let payload = match provider {
        ProviderKind::Ollama => line,
        ProviderKind::OpenAiCompatible => {
            // SSE comments (": keep-alive") and non-data fields carry no text.
            let Some(data) = line.strip_prefix("data:") else { return Ok(skip) };
            let data = data.trim();
            if data == "[DONE]" {
                return Ok(Parsed { done: true, ..skip });
            }
            data
        }
    };
    let v: Value = serde_json::from_str(payload).map_err(|e| format!("Непонятный ответ сервера: {e}"))?;
    if let Some(err) = v.get("error") {
        let msg = err.get("message").and_then(Value::as_str).or_else(|| err.as_str());
        return Err(msg.map(str::to_owned).unwrap_or_else(|| err.to_string()));
    }
    let (text, done) = match provider {
        ProviderKind::Ollama => (
            v.pointer("/message/content").and_then(Value::as_str),
            v.get("done").and_then(Value::as_bool).unwrap_or(false),
        ),
        ProviderKind::OpenAiCompatible => (
            v.pointer("/choices/0/delta/content").and_then(Value::as_str),
            false,
        ),
    };
    let list = match provider {
        ProviderKind::Ollama => v.pointer("/message/tool_calls"),
        ProviderKind::OpenAiCompatible => v.pointer("/choices/0/delta/tool_calls"),
    };
    let field = |v: &Value, p: &str| v.pointer(p).and_then(Value::as_str).unwrap_or_default().to_owned();
    let calls = list
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| {
            let args = match c.pointer("/function/arguments") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Null) | None => String::new(),
                Some(object) => object.to_string(),
            };
            // Ollama sends whole calls without an index; usize::MAX marks "a new one".
            let index = c.get("index").and_then(Value::as_u64).filter(|_| provider != ProviderKind::Ollama);
            (index.map_or(usize::MAX, |i| i as usize), field(c, "/id"), field(c, "/function/name"), args)
        })
        .collect();
    Ok(Parsed { delta: text.filter(|t| !t.is_empty()).map(str::to_owned), calls, done })
}

/// Joins streamed pieces of tool calls into whole ones.
#[derive(Default)]
struct CallBuilder(BTreeMap<usize, (String, String, String)>);

impl CallBuilder {
    fn add(&mut self, (index, id, name, args): (usize, String, String, String)) {
        let index = if index == usize::MAX { self.0.len() } else { index };
        let entry = self.0.entry(index).or_default();
        if !id.is_empty() {
            entry.0 = id;
        }
        entry.1.push_str(&name);
        entry.2.push_str(&args);
    }

    fn finish(self) -> Vec<ToolCall> {
        self.0
            .into_iter()
            .filter(|(_, (_, name, _))| !name.is_empty())
            .map(|(i, (id, name, args))| ToolCall {
                id: if id.is_empty() { format!("call_{i}") } else { id },
                name,
                arguments: serde_json::from_str(&args).unwrap_or_else(|_| json!({})),
            })
            .collect()
    }
}

/// Runs one model turn: `on_delta` gets text as it arrives, the result is the tools it wants.
pub async fn stream_turn(
    cfg: &Settings,
    api_key: Option<&str>,
    messages: &[Value],
    tools: &[ToolDef],
    mut on_delta: impl FnMut(String),
) -> Result<Vec<ToolCall>, String> {
    let mut resp = send(cfg, api_key, messages, tools).await?;
    if resp.status() == reqwest::StatusCode::BAD_REQUEST && !tools.is_empty() {
        let body = resp.text().await.unwrap_or_default();
        if !body.contains("tool") {
            return Err(format!("Сервер ответил 400: {}", body.chars().take(500).collect::<String>()));
        }
        // This model cannot call tools; plain chat still works.
        resp = send(cfg, api_key, messages, &[]).await?;
    }
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Сервер ответил {status}: {}", body.chars().take(500).collect::<String>()));
    }

    // Split on raw bytes so a multi-byte character cut between chunks is never garbled.
    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    let mut calls = CallBuilder::default();
    let mut ended = false;
    while !ended {
        match stream.next().await {
            Some(chunk) => buf.extend_from_slice(&chunk.map_err(|e| e.to_string())?),
            None => {
                buf.push(b'\n'); // a final line may arrive without a newline
                ended = true;
            }
        }
        while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            let parsed = parse_line(cfg.provider, &String::from_utf8_lossy(&line))?;
            if let Some(text) = parsed.delta {
                on_delta(text);
            }
            parsed.calls.into_iter().for_each(|c| calls.add(c));
            if parsed.done {
                return Ok(calls.finish());
            }
        }
    }
    Ok(calls.finish())
}

/// A whole answer with what it took.
#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    pub text: String,
    pub tokens: u64,
    /// US dollars; only OpenRouter tells.
    pub cost: f64,
}

/// One short answer, not streamed, with its length limited.
pub async fn complete(cfg: &Settings, api_key: Option<&str>, messages: &[Value]) -> Result<Answer, String> {
    let mut body = match cfg.provider {
        ProviderKind::Ollama => json!({"options": {"temperature": cfg.temperature, "num_predict": 1500}}),
        ProviderKind::OpenAiCompatible => json!({"temperature": cfg.temperature, "max_tokens": 1500}),
    };
    if crate::voice::cloud::shares_chat_key(cfg) {
        body["usage"] = json!({"include": true});
        body["reasoning"] = json!({"effort": "low"});
    }
    body["model"] = json!(cfg.model);
    body["messages"] = json!(messages);
    body["stream"] = json!(false);
    let resp = post(cfg, api_key, &body, Some(Duration::from_secs(90))).await?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("Сервер ответил {status}: {}", text.chars().take(300).collect::<String>()));
    }
    parse_answer(cfg.provider, &text)
}

fn parse_answer(provider: ProviderKind, body: &str) -> Result<Answer, String> {
    let v: Value = serde_json::from_str(body.trim()).map_err(|e| format!("Непонятный ответ сервера: {e}"))?;
    if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
        return Err(err["message"].as_str().or(err.as_str()).map_or_else(|| err.to_string(), str::to_owned));
    }
    let number = |p: &str| v.pointer(p).and_then(Value::as_u64).unwrap_or(0);
    let (text, tokens) = match provider {
        ProviderKind::Ollama => ("/message/content", number("/prompt_eval_count") + number("/eval_count")),
        ProviderKind::OpenAiCompatible => ("/choices/0/message/content", number("/usage/prompt_tokens") + number("/usage/completion_tokens")),
    };
    let text = v.pointer(text).and_then(Value::as_str).unwrap_or_default().to_owned();
    Ok(Answer { text, tokens, cost: v.pointer("/usage/cost").and_then(Value::as_f64).unwrap_or(0.0) })
}

async fn send(cfg: &Settings, api_key: Option<&str>, messages: &[Value], tools: &[ToolDef]) -> Result<reqwest::Response, String> {
    let mut body = match cfg.provider {
        ProviderKind::Ollama => json!({"options": {"temperature": cfg.temperature}}),
        ProviderKind::OpenAiCompatible => json!({"temperature": cfg.temperature}),
    };
    body["model"] = json!(cfg.model);
    body["messages"] = json!(messages);
    body["stream"] = json!(true);
    if !tools.is_empty() {
        body["tools"] = tools
            .iter()
            .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}}))
            .collect();
    }
    post(cfg, api_key, &body, None).await
}

async fn post(cfg: &Settings, api_key: Option<&str>, body: &Value, timeout: Option<Duration>) -> Result<reqwest::Response, String> {
    let path = match cfg.provider {
        ProviderKind::Ollama => "/api/chat",
        ProviderKind::OpenAiCompatible => "/chat/completions",
    };
    let mut req = client().post(format!("{}{path}", base(cfg))).json(body);
    if let Some(timeout) = timeout {
        req = req.timeout(timeout);
    }
    if let (ProviderKind::OpenAiCompatible, Some(key)) = (cfg.provider, api_key) {
        req = req.bearer_auth(key);
    }
    req.send().await.map_err(|e| connect_error(cfg, e))
}

/// Lists model names the configured server offers.
pub async fn list_models(cfg: &Settings, api_key: Option<&str>) -> Result<Vec<String>, String> {
    let (url, pointer, field) = match cfg.provider {
        ProviderKind::Ollama => (format!("{}/api/tags", base(cfg)), "/models", "name"),
        ProviderKind::OpenAiCompatible => (format!("{}/models", base(cfg)), "/data", "id"),
    };
    let mut req = client().get(url).timeout(Duration::from_secs(15));
    if let (ProviderKind::OpenAiCompatible, Some(key)) = (cfg.provider, api_key) {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await.map_err(|e| connect_error(cfg, e))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("Сервер ответил {status} на запрос списка моделей"));
    }
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    let mut names: Vec<String> = v
        .pointer(pointer)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|m| m.get(field)?.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delta(t: &str) -> Parsed {
        Parsed { delta: Some(t.into()), ..Default::default() }
    }

    fn done() -> Parsed {
        Parsed { done: true, ..Default::default() }
    }

    #[test]
    fn ollama_lines() {
        let p = ProviderKind::Ollama;
        assert_eq!(parse_line(p, r#"{"message":{"role":"assistant","content":"При"},"done":false}"#).unwrap(), delta("При"));
        assert_eq!(parse_line(p, r#"{"message":{"role":"assistant","content":""},"done":true}"#).unwrap(), done());
        assert_eq!(parse_line(p, r#"{"error":"model 'x' not found"}"#).unwrap_err(), "model 'x' not found");
    }

    #[test]
    fn openai_sse_lines() {
        let p = ProviderKind::OpenAiCompatible;
        assert_eq!(parse_line(p, r#"data: {"choices":[{"delta":{"content":"вет"}}]}"#).unwrap(), delta("вет"));
        assert_eq!(parse_line(p, "data: [DONE]").unwrap(), done());
        assert_eq!(parse_line(p, ": OPENROUTER PROCESSING").unwrap(), Parsed::default());
        assert_eq!(parse_line(p, r#"data: {"choices":[{"delta":{"role":"assistant"}}]}"#).unwrap(), Parsed::default());
        assert_eq!(parse_line(p, r#"data: {"error":{"message":"Invalid API key"}}"#).unwrap_err(), "Invalid API key");
    }

    #[test]
    fn whole_answers_tell_their_price() {
        let a = parse_answer(ProviderKind::OpenAiCompatible, r#"{"choices":[{"message":{"content":"Ого!"}}],"usage":{"prompt_tokens":1800,"completion_tokens":20,"cost":0.00019}}"#);
        assert_eq!(a.unwrap(), Answer { text: "Ого!".into(), tokens: 1820, cost: 0.00019 });
        let a = parse_answer(ProviderKind::Ollama, r#"{"message":{"content":"Да"},"done":true,"prompt_eval_count":10,"eval_count":2}"#);
        assert_eq!(a.unwrap(), Answer { text: "Да".into(), tokens: 12, cost: 0.0 });
        assert_eq!(parse_answer(ProviderKind::OpenAiCompatible, r#"{"error":{"message":"No credits"}}"#).unwrap_err(), "No credits");
    }

    fn collect(p: ProviderKind, lines: &[&str]) -> Vec<ToolCall> {
        let mut b = CallBuilder::default();
        lines.iter().flat_map(|l| parse_line(p, l).unwrap().calls).for_each(|c| b.add(c));
        b.finish()
    }

    #[test]
    fn openai_tool_calls_are_joined_from_pieces() {
        let calls = collect(
            ProviderKind::OpenAiCompatible,
            &[
                r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"w","arguments":""}}]}}]}"#,
                r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"city\":"}}]}}]}"#,
                r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"Киев\"}"}},{"index":1,"id":"b","function":{"name":"t"}}]}}]}"#,
            ],
        );
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0], ToolCall { id: "a".into(), name: "w".into(), arguments: json!({"city": "Киев"}) });
        assert_eq!(calls[1].arguments, json!({}));
    }

    #[test]
    fn ollama_tool_calls_come_whole() {
        let line = r#"{"message":{"content":"","tool_calls":[{"function":{"name":"a","arguments":{"x":1}}},{"function":{"name":"b","arguments":{}}}]},"done":false}"#;
        let calls = collect(ProviderKind::Ollama, &[line]);
        assert_eq!((calls[0].name.as_str(), &calls[0].arguments, calls[1].name.as_str()), ("a", &json!({"x": 1}), "b"));
    }

    #[test]
    fn system_prompt_is_prepended_only_when_set() {
        let mut cfg = Settings::default();
        let msgs = vec![Message { role: "user".into(), content: "hi".into() }];
        assert_eq!(start_conversation(&cfg, &msgs)[0]["role"], "system");
        cfg.system_prompt = "  ".into();
        assert_eq!(start_conversation(&cfg, &msgs).len(), 1);
    }
}
