use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::sync::CancellationToken;

use crate::models::TestResult;

/// Safety cap for one model request. Each hand turn has its own budget in chat.rs;
/// this cap only stops a single request that never closes.
pub const MODEL_TIMEOUT_DEFAULT_SECS: u64 = 120;
pub const MODEL_TIMEOUT_MESSAGE: &str = "The model did not answer in time.";

/// Count of model calls attempted in this process. The real model smoke job
/// sets ROSTER_MODEL_MAX_CALLS so the whole run can never spend more than its
/// small budget, even if a check or retry goes wrong.
static MODEL_CALLS: AtomicUsize = AtomicUsize::new(0);

pub fn reset_model_call_count() {
    MODEL_CALLS.store(0, Ordering::SeqCst);
}

pub fn model_call_count() -> usize {
    MODEL_CALLS.load(Ordering::SeqCst)
}

fn model_call_limit() -> Option<usize> {
    std::env::var("ROSTER_MODEL_MAX_CALLS")
        .ok()
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .filter(|limit| *limit > 0)
}

/// Optional cap on reply tokens per model call, set by the real model smoke job.
fn model_max_tokens() -> Option<u64> {
    std::env::var("ROSTER_MODEL_MAX_TOKENS")
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .filter(|limit| *limit > 0)
}

/// The timeout for one model call. Tests can lower it with ROSTER_MODEL_TIMEOUT_MS.
pub fn model_timeout() -> Duration {
    if let Ok(raw) = std::env::var("ROSTER_MODEL_TIMEOUT_MS") {
        if let Ok(ms) = raw.trim().parse::<u64>() {
            if ms > 0 {
                return Duration::from_millis(ms);
            }
        }
    }
    Duration::from_secs(MODEL_TIMEOUT_DEFAULT_SECS)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WireMessage {
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl WireMessage {
    pub fn user(content: impl Into<String>) -> Self {
        WireMessage {
            role: "user".to_string(),
            content: Some(content.into()),
            tool_calls: None,
            tool_call_id: None,
        }
    }
    pub fn assistant(content: impl Into<String>, tool_calls: Option<Vec<ToolCall>>) -> Self {
        WireMessage {
            role: "assistant".to_string(),
            content: Some(content.into()),
            tool_calls,
            tool_call_id: None,
        }
    }
    pub fn tool(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        WireMessage {
            role: "tool".to_string(),
            content: Some(content.into()),
            tool_calls: None,
            tool_call_id: Some(tool_call_id.into()),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub function: FunctionCall,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FunctionCall {
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, Debug)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<WireMessage>,
    pub tools: Vec<Value>,
}

/// Normalized events a provider adapter produces from a streaming completion.
#[derive(Clone, Debug, PartialEq)]
pub enum ProviderEvent {
    Delta(String),
    ToolCallDelta {
        index: usize,
        id: Option<String>,
        name: Option<String>,
        arguments: Option<String>,
    },
    Usage {
        input_tokens: u64,
        output_tokens: u64,
    },
    Done,
    Error(String),
}

/// One interface for every model provider. Adapters stream normalized events.
pub trait ChatProvider: Send + Sync {
    fn stream_chat(
        &self,
        request: ChatRequest,
        cancel: CancellationToken,
    ) -> Pin<Box<dyn futures_util::Stream<Item = ProviderEvent> + Send>>;
}

/// Turn whatever the user typed as a base URL into a chat completions endpoint.
pub fn chat_endpoint(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{base}/chat/completions")
    }
}

fn status_message(status: u16, body: &str) -> String {
    let snippet: String = body.trim().chars().take(240).collect();
    match status {
        401 | 403 => format!(
            "The provider rejected the API key (HTTP {status}). Check the key in Settings."
        ),
        404 => "The provider could not find that endpoint or model (HTTP 404). Check the base URL and the model name in Settings.".to_string(),
        429 => "The provider is rate limiting this key (HTTP 429). Wait a moment and try again.".to_string(),
        500..=599 => format!("The provider had a server error (HTTP {status}). Try again in a moment."),
        _ => {
            if snippet.is_empty() {
                format!("The provider returned HTTP {status}.")
            } else {
                format!("The provider returned HTTP {status}: {snippet}")
            }
        }
    }
}

/// Incremental parser for OpenAI-compatible server-sent events.
#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
}

impl SseParser {
    pub fn new() -> Self {
        SseParser { buf: Vec::new() }
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<ProviderEvent> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=pos).collect();
            let text = String::from_utf8_lossy(&line[..line.len() - 1]);
            out.extend(parse_sse_line(&text));
        }
        out
    }

    pub fn finish(&mut self) -> Vec<ProviderEvent> {
        if self.buf.is_empty() {
            return Vec::new();
        }
        let line = std::mem::take(&mut self.buf);
        parse_sse_line(&String::from_utf8_lossy(&line))
    }
}

/// Parse one SSE line from an OpenAI-compatible stream.
pub fn parse_sse_line(line: &str) -> Vec<ProviderEvent> {
    let line = line.trim();
    if line.is_empty() || line.starts_with(':') {
        return Vec::new();
    }
    let Some(rest) = line.strip_prefix("data:") else {
        return Vec::new();
    };
    let data = rest.trim();
    if data.is_empty() {
        return Vec::new();
    }
    if data == "[DONE]" {
        return vec![ProviderEvent::Done];
    }
    let Ok(value) = serde_json::from_str::<Value>(data) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(error) = value.get("error") {
        let message = error
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("The provider sent an error.");
        out.push(ProviderEvent::Error(message.to_string()));
        return out;
    }
    if let Some(usage) = value.get("usage").filter(|u| u.is_object()) {
        let input_tokens = usage.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
        let output_tokens = usage.get("completion_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
        if input_tokens > 0 || output_tokens > 0 {
            out.push(ProviderEvent::Usage {
                input_tokens,
                output_tokens,
            });
        }
    }
    let Some(choice) = value.get("choices").and_then(|c| c.get(0)) else {
        return out;
    };
    let Some(delta) = choice.get("delta") else {
        return out;
    };
    if let Some(text) = delta.get("content").and_then(|c| c.as_str()) {
        if !text.is_empty() {
            out.push(ProviderEvent::Delta(text.to_string()));
        }
    }
    if let Some(calls) = delta.get("tool_calls").and_then(|c| c.as_array()) {
        for (position, call) in calls.iter().enumerate() {
            let index = call.get("index").and_then(|v| v.as_u64()).unwrap_or(position as u64) as usize;
            let id = call.get("id").and_then(|v| v.as_str()).map(|s| s.to_string());
            let name = call
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let arguments = call
                .get("function")
                .and_then(|f| f.get("arguments"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            if id.is_some() || name.is_some() || arguments.is_some() {
                out.push(ProviderEvent::ToolCallDelta {
                    index,
                    id,
                    name,
                    arguments,
                });
            }
        }
    }
    out
}

/// OpenAI-compatible chat completions adapter. Works with any provider that
/// speaks the same protocol: OpenAI, OpenRouter, Together, Groq, a local
/// llama.cpp server, Ollama's /v1 endpoint, vLLM and others.
pub struct OpenAiCompat {
    base_url: String,
    api_key: String,
    client: reqwest::Client,
}

impl OpenAiCompat {
    pub fn new(base_url: &str, api_key: &str) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        OpenAiCompat {
            base_url: base_url.trim().to_string(),
            api_key: api_key.trim().to_string(),
            client,
        }
    }

    fn request_builder(&self, url: &str) -> reqwest::RequestBuilder {
        let mut builder = self.client.post(url);
        if !self.api_key.is_empty() {
            builder = builder.bearer_auth(&self.api_key);
        }
        builder
    }

    /// Non-streaming check used by the Test button in Settings.
    pub async fn test(&self, model: &str) -> TestResult {
        let started = Instant::now();
        let endpoint = chat_endpoint(&self.base_url);
        let body = json!({
            "model": model,
            "stream": false,
            "messages": [{ "role": "user", "content": "Reply with the single word OK." }],
            "max_tokens": 8,
        });
        let response = self
            .request_builder(&endpoint)
            .timeout(Duration::from_secs(30))
            .json(&body)
            .send()
            .await;
        let latency_ms = started.elapsed().as_millis() as u64;
        match response {
            Err(error) => TestResult {
                ok: false,
                message: format!("Could not reach the provider at {endpoint}: {error}"),
                reply: String::new(),
                model: model.to_string(),
                latency_ms,
            },
            Ok(resp) => {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                if !status.is_success() {
                    return TestResult {
                        ok: false,
                        message: status_message(status.as_u16(), &text),
                        reply: String::new(),
                        model: model.to_string(),
                        latency_ms,
                    };
                }
                let reply = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|v| {
                        v["choices"][0]["message"]["content"]
                            .as_str()
                            .map(|s| s.trim().to_string())
                    })
                    .unwrap_or_default();
                TestResult {
                    ok: true,
                    message: format!("The key works. {model} answered in {latency_ms} ms."),
                    reply,
                    model: model.to_string(),
                    latency_ms,
                }
            }
        }
    }
}

impl ChatProvider for OpenAiCompat {
    fn stream_chat(
        &self,
        request: ChatRequest,
        cancel: CancellationToken,
    ) -> Pin<Box<dyn futures_util::Stream<Item = ProviderEvent> + Send>> {
        let (tx, rx) = mpsc::channel::<ProviderEvent>(128);
        let endpoint = chat_endpoint(&self.base_url);
        let client = self.client.clone();
        let api_key = self.api_key.clone();
        tokio::spawn(async move {
            if let Some(limit) = model_call_limit() {
                let call = MODEL_CALLS.fetch_add(1, Ordering::SeqCst) + 1;
                if call > limit {
                    MODEL_CALLS.fetch_sub(1, Ordering::SeqCst);
                    let _ = tx
                        .send(ProviderEvent::Error(format!(
                            "Model call limit reached: this run allows at most {limit} model calls (another call was blocked)."
                        )))
                        .await;
                    return;
                }
            }
            let deadline = tokio::time::Instant::now() + model_timeout();
            let mut body = json!({
                "model": request.model,
                "stream": true,
                "messages": request.messages,
            });
            if let Some(limit) = model_max_tokens() {
                body["max_tokens"] = json!(limit);
            }
            if !request.tools.is_empty() {
                body["tools"] = Value::Array(request.tools.clone());
                body["tool_choice"] = json!("auto");
            }
            let mut builder = client.post(&endpoint).json(&body);
            if !api_key.is_empty() {
                builder = builder.bearer_auth(&api_key);
            }
            let send = builder.send();
            let response = tokio::select! {
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep_until(deadline) => {
                    let _ = tx.send(ProviderEvent::Error(MODEL_TIMEOUT_MESSAGE.to_string())).await;
                    return;
                }
                result = send => result,
            };
            let response = match response {
                Ok(resp) => resp,
                Err(error) => {
                    let _ = tx
                        .send(ProviderEvent::Error(format!(
                            "Could not reach the provider at {endpoint}: {error}"
                        )))
                        .await;
                    return;
                }
            };
            if !response.status().is_success() {
                let status = response.status().as_u16();
                let text = tokio::select! {
                    _ = cancel.cancelled() => return,
                    _ = tokio::time::sleep_until(deadline) => {
                        let _ = tx.send(ProviderEvent::Error(MODEL_TIMEOUT_MESSAGE.to_string())).await;
                        return;
                    }
                    text = response.text() => text.unwrap_or_default(),
                };
                let _ = tx.send(ProviderEvent::Error(status_message(status, &text))).await;
                return;
            }
            let mut stream = Box::pin(response.bytes_stream());
            let mut parser = SseParser::new();
            let mut saw_done = false;
            loop {
                let chunk = tokio::select! {
                    _ = cancel.cancelled() => return,
                    _ = tokio::time::sleep_until(deadline) => {
                        let _ = tx.send(ProviderEvent::Error(MODEL_TIMEOUT_MESSAGE.to_string())).await;
                        return;
                    }
                    chunk = stream.next() => chunk,
                };
                let events = match chunk {
                    Some(Ok(bytes)) => parser.push(&bytes),
                    Some(Err(error)) => {
                        let _ = tx
                            .send(ProviderEvent::Error(format!(
                                "The provider stream stopped: {error}"
                            )))
                            .await;
                        return;
                    }
                    None => {
                        let mut tail = parser.finish();
                        if !tail.iter().any(|e| matches!(e, ProviderEvent::Done)) {
                            tail.push(ProviderEvent::Done);
                        }
                        for event in tail {
                            let _ = tx.send(event).await;
                        }
                        return;
                    }
                };
                for event in events {
                    if matches!(event, ProviderEvent::Done) {
                        saw_done = true;
                    }
                    let is_error = matches!(event, ProviderEvent::Error(_));
                    if tx.send(event).await.is_err() {
                        return;
                    }
                    if is_error {
                        return;
                    }
                    if saw_done {
                        return;
                    }
                }
            }
        });
        Box::pin(ReceiverStream::new(rx))
    }
}
