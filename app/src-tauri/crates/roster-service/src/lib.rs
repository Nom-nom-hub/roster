//! Roster local service: a small loopback-only HTTP server that owns the company
//! engine. It listens only on 127.0.0.1, writes its port and secret token to
//! `service.json` in the company folder, and refuses every request without the
//! token. The desktop app is a client of this process.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use roster_core as core;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

pub const SERVICE_FILE: &str = "service.json";
pub const LOG_FILE: &str = "service.log";
pub const TOKEN_HEADER: &str = "x-roster-token";
pub const SERVICE_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServicePointer {
    pub port: u16,
    pub token: String,
    pub pid: u32,
    pub version: String,
    pub started_at: i64,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn log_line(folder: &Path, line: &str) {
    let path = folder.join(LOG_FILE);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "[{}] {line}", now_ms());
    }
}

pub fn pointer_path(folder: &Path) -> PathBuf {
    folder.join(SERVICE_FILE)
}

/// Read the port and token the running service wrote for this company folder.
pub fn read_pointer(folder: &Path) -> Result<ServicePointer, String> {
    let path = pointer_path(folder);
    let raw = fs::read_to_string(&path)
        .map_err(|_| "The local service is not running. Start it in Settings.".to_string())?;
    serde_json::from_str(&raw)
        .map_err(|_| "The local service file is damaged. Restart the service in Settings.".to_string())
}

fn random_token() -> String {
    let mut bytes = [0u8; 32];
    #[cfg(unix)]
    {
        if let Ok(mut file) = fs::File::open("/dev/urandom") {
            let _ = file.read_exact(&mut bytes);
        }
    }
    if bytes.iter().all(|b| *b == 0) {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut seed = String::new();
        for round in 0..4u64 {
            let mut hasher = DefaultHasher::new();
            (now_ms(), std::process::id(), round, &bytes as *const _ as usize).hash(&mut hasher);
            seed.push_str(&format!("{:016x}", hasher.finish()));
        }
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = u8::from_str_radix(&seed[i * 2..i * 2 + 2], 16).unwrap_or(0);
        }
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/* ------------------------------------------------------------ local client */

/// A client for one running service, read from `service.json`.
#[derive(Clone, Debug)]
pub struct ServiceClient {
    pub folder: PathBuf,
    pub port: u16,
    pub token: String,
}

impl ServiceClient {
    pub fn from_folder(folder: &Path) -> Result<Self, String> {
        let pointer = read_pointer(folder)?;
        Ok(ServiceClient {
            folder: folder.to_path_buf(),
            port: pointer.port,
            token: pointer.token,
        })
    }

    fn connect(&self, read_timeout: Duration) -> Result<TcpStream, String> {
        let addr = format!("127.0.0.1:{}", self.port);
        let stream = TcpStream::connect(addr).map_err(|_| "The local service is not running. Start it in Settings.".to_string())?;
        stream
            .set_read_timeout(Some(read_timeout))
            .map_err(|e| format!("Could not talk to the local service: {e}"))?;
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
            .map_err(|e| format!("Could not talk to the local service: {e}"))?;
        Ok(stream)
    }

    fn request(&self, method: &str, path: &str, body: &str, read_timeout: Duration) -> Result<(u16, Vec<u8>), String> {
        let mut stream = self.connect(read_timeout)?;
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{TOKEN_HEADER}: {}\r\nConnection: close\r\n\r\n{}",
            self.port,
            body.len(),
            self.token,
            body
        );
        stream
            .write_all(request.as_bytes())
            .map_err(|e| format!("Could not send to the local service: {e}"))?;
        let _ = stream.flush();
        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .map_err(|e| format!("The local service did not answer: {e}"))?;
        let Some(split) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
            return Err("The local service sent a broken answer.".to_string());
        };
        let head = String::from_utf8_lossy(&raw[..split]).to_string();
        let status: u16 = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse().ok())
            .unwrap_or(0);
        Ok((status, raw[split + 4..].to_vec()))
    }

    fn parse_rpc(status: u16, body: &[u8]) -> Result<Value, String> {
        let text = String::from_utf8_lossy(body);
        if status == 401 {
            return Err("The local service refused the request: missing or wrong token.".to_string());
        }
        let value: Value = serde_json::from_str(&text)
            .map_err(|_| "The local service sent a broken answer.".to_string())?;
        if value.get("ok").and_then(|v| v.as_bool()) == Some(true) {
            Ok(value.get("result").cloned().unwrap_or(Value::Null))
        } else {
            Err(value
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("The local service could not finish that.")
                .to_string())
        }
    }

    /// Call one engine method over loopback. A missing token or a down service
    /// returns a plain line the app can show as is.
    pub fn rpc(&self, method: &str, params: Value) -> Result<Value, String> {
        let body = json!({ "method": method, "params": params }).to_string();
        let (status, raw) = self.request("POST", "/rpc", &body, Duration::from_secs(120))?;
        Self::parse_rpc(status, &raw)
    }

    /// Short health call. Returns a plain error when the service is down.
    pub fn health(&self) -> Result<Value, String> {
        let body = "{}";
        let (status, raw) = self.request("GET", "/health", body, Duration::from_secs(2))?;
        Self::parse_rpc(status, &raw)
    }

    /// Ask the service to stop. It answers first, then exits.
    pub fn shutdown(&self) -> Result<Value, String> {
        let (status, raw) = self.request("POST", "/rpc", &json!({"method":"shutdown","params":{}}).to_string(), Duration::from_secs(5))?;
        Self::parse_rpc(status, &raw)
    }

    /// Cancel one running chat turn by its request id.
    pub fn stop_chat(&self, request_id: &str) -> Result<Value, String> {
        let body = json!({ "requestId": request_id }).to_string();
        let (status, raw) = self.request("POST", "/stop_chat", &body, Duration::from_secs(5))?;
        Self::parse_rpc(status, &raw)
    }

    /// Send a chat message. Events arrive one by one on the stream.
    pub fn send_message<F: FnMut(Value)>(&self, payload: &Value, mut on_event: F) -> Result<(), String> {
        let body = payload.to_string();
        let mut stream = self.connect(Duration::from_secs(600))?;
        let request = format!(
            "POST /send_message HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{TOKEN_HEADER}: {}\r\nConnection: close\r\n\r\n{}",
            self.port,
            body.len(),
            self.token,
            body
        );
        stream
            .write_all(request.as_bytes())
            .map_err(|e| format!("Could not send the message to the local service: {e}"))?;
        let _ = stream.flush();
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        let mut header_end: Option<usize> = None;
        let mut pending = String::new();
        loop {
            let n = match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => return Err(format!("The local service stopped answering: {e}")),
            };
            raw.extend_from_slice(&buf[..n]);
            if header_end.is_none() {
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                    let head = String::from_utf8_lossy(&raw[..pos]).to_lowercase();
                    let status: u16 = head
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    if status == 401 {
                        return Err("The local service refused the request: missing or wrong token.".to_string());
                    }
                    if status != 200 {
                        let rest = String::from_utf8_lossy(&raw[header_end.unwrap()..]).to_string();
                        let message = serde_json::from_str::<Value>(&rest)
                            .ok()
                            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(|s| s.to_string()))
                            .unwrap_or_else(|| "The local service could not start that message.".to_string());
                        return Err(message);
                    }
                }
            }
            if let Some(start) = header_end {
                pending.push_str(&String::from_utf8_lossy(&raw[start..]));
                raw.clear();
                header_end = Some(0);
                while let Some(pos) = pending.find("\n\n") {
                    let block: String = pending.drain(..pos + 2).collect();
                    for line in block.lines() {
                        if let Some(data) = line.strip_prefix("data:") {
                            let data = data.trim();
                            if data.is_empty() {
                                continue;
                            }
                            if let Ok(value) = serde_json::from_str::<Value>(data) {
                                on_event(value);
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/* -------------------------------------------------------------- diagnostics */

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct OllamaInfo {
    pub reachable: bool,
    pub models: Vec<String>,
    pub message: String,
}

fn http_get_local(port: u16, path: &str) -> Result<String, String> {
    let addr = format!("127.0.0.1:{port}");
    let socket = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&socket, Duration::from_millis(700))
        .map_err(|_| format!("No answer on {addr}"))?;
    stream.set_read_timeout(Some(Duration::from_millis(900))).ok();
    let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err("Broken answer".to_string());
    };
    let head = String::from_utf8_lossy(&raw[..pos]).to_lowercase();
    if !head.lines().next().unwrap_or("").contains(" 200") {
        return Err("Ollama answered with an error".to_string());
    }
    Ok(String::from_utf8_lossy(&raw[pos + 4..]).to_string())
}

/// Check Ollama on the loopback address and list the models on this machine.
pub fn ollama_info() -> OllamaInfo {
    match http_get_local(11434, "/api/tags") {
        Ok(body) => {
            let parsed: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let models: Vec<String> = parsed
                .get("models")
                .and_then(|m| m.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|m| {
                            m.get("name")
                                .or_else(|| m.get("model"))
                                .and_then(|n| n.as_str())
                                .map(|s| s.to_string())
                        })
                        .collect()
                })
                .unwrap_or_default();
            let message = if models.is_empty() {
                "Ollama is running, but no models are installed yet. Run `ollama pull llama3.2` in a terminal, then pick the model here.".to_string()
            } else {
                format!("Ollama is reachable at http://127.0.0.1:11434 with {} {}.", models.len(), if models.len() == 1 { "model" } else { "models" })
            };
            OllamaInfo { reachable: true, models, message }
        }
        Err(_) => OllamaInfo {
            reachable: false,
            models: Vec::new(),
            message: "Ollama is not reachable at http://127.0.0.1:11434. Start Ollama on this machine, then pick a model. You can still create the company now and pick a model later in Settings.".to_string(),
        },
    }
}

fn disk_free_bytes(folder: &Path) -> u64 {
    #[cfg(unix)]
    {
        if let Ok(output) = std::process::Command::new("df").args(["-k", "--output=avail"]).arg(folder).output() {
            if output.status.success() {
                if let Some(line) = String::from_utf8_lossy(&output.stdout).lines().rev().find(|l| !l.trim().is_empty()) {
                    if let Ok(kb) = line.trim().parse::<u64>() {
                        return kb * 1024;
                    }
                }
            }
        }
        return 0;
    }
    #[cfg(windows)]
    {
        let drive = folder
            .canonicalize()
            .ok()
            .and_then(|p| p.to_string_lossy().chars().next())
            .filter(|c| c.is_ascii_alphabetic())
            .unwrap_or('C');
        let script = format!("(New-Object System.IO.DriveInfo('{drive}')).AvailableFreeSpace");
        if let Ok(output) = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).output() {
            if let Ok(text) = String::from_utf8(output.stdout) {
                if let Ok(value) = text.trim().parse::<u64>() {
                    return value;
                }
            }
        }
        0
    }
}

/* --------------------------------------------------------------- dispatch */

fn arg<T: DeserializeOwned>(params: &Value, key: &str) -> Result<T, String> {
    let value = params
        .get(key)
        .cloned()
        .ok_or_else(|| format!("Missing value: {key}."))?;
    serde_json::from_value(value).map_err(|e| format!("Bad value for {key}: {e}"))
}

fn opt_arg<T: DeserializeOwned>(params: &Value, key: &str) -> Result<Option<T>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => serde_json::from_value(value.clone()).map(Some).map_err(|e| format!("Bad value for {key}: {e}")),
    }
}

fn to_value<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| format!("Could not answer with the result: {e}"))
}

/// One engine method. All state lives in the company folder this service owns.
pub fn dispatch(folder: &Path, method: &str, params: &Value) -> Result<Value, String> {
    let owner = || core::owner_display_name(folder);
    match method {
        "load_state" => to_value(core::load_state(folder)?),
        "create_company" => {
            let input: core::NewCompany = arg(params, "input")?;
            let path = PathBuf::from(input.folder.trim());
            fs::create_dir_all(&path).map_err(|e| format!("Could not create the company folder: {e}"))?;
            let _ = core::create_company_with_owner(&path, &input.name, &input.does, &input.off_plate, &input.owner_name)?;
            // Local AI first: Ollama is the default provider, no model picked yet and no key.
            // Written directly because the Settings form requires a model name, but a fresh
            // install must open fine with no model and say plainly what is missing.
            {
                let conn = core::db::open_db(&path)?;
                conn.execute(
                    "UPDATE settings SET base_url = ?1, model = ?2, api_key = ?3, spend_cap_usd = ?4,\n                     price_in_per_mtok = ?5, price_out_per_mtok = ?6 WHERE id = 1",
                    rusqlite::params!["http://127.0.0.1:11434/v1", "", "", 5.0, 0.0, 0.0],
                )
                .map_err(|e| format!("Could not save the local AI defaults: {e}"))?;
            }
            if let Some(starter) = input.starter.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
                core::apply_starter_company(&path, starter)?;
            }
            to_value(core::load_state(&path)?)
        }
        "apply_starter" => {
            let starter: String = arg(params, "starter")?;
            to_value(core::apply_starter_company(folder, &starter)?)
        }
        "hire_hand" => {
            let name: String = arg(params, "name")?;
            let position: String = arg(params, "position")?;
            let model: String = arg(params, "model")?;
            let custom: Option<core::CustomRoleInput> = opt_arg(params, "custom")?;
            to_value(core::hire_hand_with_role(folder, &name, &position, &model, custom.as_ref())?)
        }
        "add_job" => {
            let title: String = arg(params, "title")?;
            let detail: String = arg(params, "detail")?;
            let owner_id: i64 = arg(params, "ownerId")?;
            to_value(core::add_job(folder, &title, &detail, owner_id)?)
        }
        "update_job" => {
            let job_id: i64 = arg(params, "jobId")?;
            let patch: core::JobPatch = arg(params, "patch")?;
            to_value(core::update_job(folder, job_id, &patch)?)
        }
        "add_job_comment" => {
            let job_id: i64 = arg(params, "jobId")?;
            let content: String = arg(params, "content")?;
            to_value(core::add_job_comment(folder, job_id, &owner(), &content)?)
        }
        "archive_job" => {
            let job_id: i64 = arg(params, "jobId")?;
            let reason: String = arg(params, "reason")?;
            to_value(core::archive_job(folder, job_id, &reason)?)
        }
        "clear_done" => to_value(core::clear_done(folder)?),
        "restore_job" => {
            let job_id: i64 = arg(params, "jobId")?;
            to_value(core::restore_job(folder, job_id)?)
        }
        "move_job" => {
            let job_id: i64 = arg(params, "jobId")?;
            let status: String = arg(params, "status")?;
            to_value(core::move_job(folder, job_id, &status)?)
        }
        "add_channel" => {
            let name: String = arg(params, "name")?;
            to_value(core::add_channel(folder, &name)?)
        }
        "rename_channel" => {
            let id: String = arg(params, "id")?;
            let name: String = arg(params, "name")?;
            to_value(core::rename_channel(folder, &id, &name)?)
        }
        "delete_channel" => {
            let id: String = arg(params, "id")?;
            to_value(core::delete_channel(folder, &id)?)
        }
        "reorder_channels" => {
            let ids: Vec<String> = arg(params, "ids")?;
            to_value(core::reorder_channels(folder, &ids)?)
        }
        "clear_chat" => {
            let channel: String = arg(params, "channel")?;
            to_value(core::clear_chat(folder, &channel)?)
        }
        "delete_chat" => {
            let id: String = arg(params, "id")?;
            to_value(core::delete_chat(folder, &id)?)
        }
        "start_hand_chat" => {
            let hand_id: i64 = arg(params, "handId")?;
            to_value(core::start_hand_chat(folder, hand_id)?)
        }
        "search_chat_messages" => {
            let query: String = arg(params, "query")?;
            to_value(core::search_chat_messages(folder, &query)?)
        }
        "approve_approval" => {
            let id: i64 = arg(params, "id")?;
            let actor = owner();
            let mut driver = core::playbooks::NoBrowserDriver;
            let control = core::playbooks::RunControl::default();
            to_value(core::playbooks::approve_approval_with(folder, id, &actor, &mut driver, &control)?)
        }
        "edit_approval" => {
            let id: i64 = arg(params, "id")?;
            let content: String = arg(params, "content")?;
            to_value(core::decide_approval(folder, id, core::Decision::Edit, Some(&content), &owner())?)
        }
        "edit_hire_approval" => {
            let id: i64 = arg(params, "id")?;
            let name: Option<String> = opt_arg(params, "name")?;
            let position: Option<String> = opt_arg(params, "position")?;
            to_value(core::edit_hire_approval(folder, id, name.as_deref(), position.as_deref(), &owner())?)
        }
        "discard_approval" => {
            let id: i64 = arg(params, "id")?;
            to_value(core::playbooks::discard_approval(folder, id, &owner())?)
        }
        "undo_approval" => {
            let id: i64 = arg(params, "id")?;
            to_value(core::undo_approval(folder, id, &owner())?)
        }
        "mark_approval_done" => {
            let id: i64 = arg(params, "id")?;
            to_value(core::mark_approval_done(folder, id, &owner())?)
        }
        "delete_approval" => {
            let id: i64 = arg(params, "id")?;
            to_value(core::delete_approval(folder, id, &owner())?)
        }
        "save_owner_name" => {
            let name: String = arg(params, "name")?;
            to_value(core::set_owner_name(folder, &name)?)
        }
        "add_rule" => {
            let text: String = arg(params, "text")?;
            to_value(core::add_rule(folder, &text, &owner())?)
        }
        "edit_rule" => {
            let id: i64 = arg(params, "id")?;
            let text: String = arg(params, "text")?;
            to_value(core::edit_rule(folder, id, &text)?)
        }
        "delete_rule" => {
            let id: i64 = arg(params, "id")?;
            to_value(core::delete_rule(folder, id)?)
        }
        "save_settings" => {
            let input: core::SettingsInput = arg(params, "input")?;
            to_value(core::save_settings(folder, &input)?)
        }
        "start_fresh" => {
            let confirm: String = arg(params, "confirm")?;
            to_value(core::start_fresh(folder, &confirm)?)
        }
        "allow_site" => {
            let site: String = arg(params, "site")?;
            to_value(core::playbooks::allow_site(folder, &site)?)
        }
        "remove_allowed_site" => {
            let site: String = arg(params, "site")?;
            to_value(core::playbooks::remove_allowed_site(folder, &site)?)
        }
        "allow_page_site" => {
            let hand_id: i64 = arg(params, "handId")?;
            let channel: String = arg(params, "channel")?;
            let url: String = arg(params, "url")?;
            let mut driver = core::browser::BasicBrowserDriver::default();
            to_value(core::machine_tools::allow_page_site(folder, hand_id, &channel, &url, &owner(), &mut driver)?)
        }
        "create_playbook" => {
            let hand_id: i64 = arg(params, "handId")?;
            let name: String = arg(params, "name")?;
            let steps: Vec<core::PlaybookStep> = arg(params, "steps")?;
            to_value(core::playbooks::create_playbook(folder, hand_id, &name, steps)?)
        }
        "update_playbook" => {
            let id: i64 = arg(params, "id")?;
            let name: String = arg(params, "name")?;
            let steps: Vec<core::PlaybookStep> = arg(params, "steps")?;
            to_value(core::playbooks::update_playbook(folder, id, &name, steps)?)
        }
        "delete_playbook" => {
            let id: i64 = arg(params, "id")?;
            to_value(core::playbooks::delete_playbook(folder, id)?)
        }
        "run_playbook" => {
            let playbook_id: i64 = arg(params, "playbookId")?;
            let job_id: Option<i64> = opt_arg(params, "jobId")?;
            let mut driver = core::playbooks::NoBrowserDriver;
            let control = core::playbooks::RunControl::default();
            to_value(core::playbooks::run_playbook_with(folder, playbook_id, job_id, "manual", &mut driver, &control)?)
        }
        "stop_run" => {
            let run_id: i64 = arg(params, "runId")?;
            to_value(core::playbooks::stop_run(folder, run_id, &owner())?)
        }
        "save_job_schedule" => {
            let job_id: i64 = arg(params, "jobId")?;
            let playbook_id: i64 = arg(params, "playbookId")?;
            let kind: String = arg(params, "kind")?;
            let every_hours: i64 = arg(params, "everyHours")?;
            let at_time: String = arg(params, "atTime")?;
            let tz_offset_min: i64 = arg(params, "tzOffsetMin")?;
            to_value(core::playbooks::save_job_schedule(folder, job_id, playbook_id, &kind, every_hours, &at_time, tz_offset_min)?)
        }
        "delete_job_schedule" => {
            let job_id: i64 = arg(params, "jobId")?;
            to_value(core::playbooks::delete_job_schedule(folder, job_id)?)
        }
        "tick_schedules" => {
            let mut driver = core::playbooks::NoBrowserDriver;
            let control = core::playbooks::RunControl::default();
            to_value(core::playbooks::run_due_schedules_controlled(folder, core::now_ms(), false, &mut driver, &control)?)
        }
        "create_machine" => {
            let hand_id: i64 = arg(params, "handId")?;
            to_value(core::machines::ensure_machine(folder, hand_id, &owner())?)
        }
        "inspect_machine" => {
            let hand_id: i64 = arg(params, "handId")?;
            to_value(core::machines::inspect_machine(folder, hand_id)?)
        }
        "reset_machine" => {
            let hand_id: i64 = arg(params, "handId")?;
            to_value(core::machines::reset_machine(folder, hand_id, &owner())?)
        }
        "set_machine_enabled" => {
            let hand_id: i64 = arg(params, "handId")?;
            let enabled: bool = arg(params, "enabled")?;
            to_value(core::machines::set_machine_enabled(folder, hand_id, enabled, &owner())?)
        }
        "read_screenshot" => {
            let hand_id: i64 = arg(params, "handId")?;
            let path: String = arg(params, "path")?;
            to_value(core::machines::read_screenshot(folder, hand_id, &path)?)
        }
        "resolve_hand_file" => {
            let hand_id: i64 = arg(params, "handId")?;
            let path: String = arg(params, "path")?;
            let conn = core::open_db(folder)?;
            core::machines::ensure_tables(&conn)?;
            to_value(core::machines::resolve_hand_file(&conn, hand_id, &path)?)
        }
        "ollama_models" => to_value(ollama_info()),
        "diagnostics" => {
            let db_check = if !folder.join(core::db::DB_FILE).exists() {
                "No company database yet.".to_string()
            } else {
                match core::check_database(folder) {
                    Ok(()) => "ok".to_string(),
                    Err(error) => error,
                }
            };
            let ollama = ollama_info();
            Ok(json!({
                "dataFolder": folder.to_string_lossy().to_string(),
                "databaseCheck": db_check,
                "ollamaReachable": ollama.reachable,
                "ollamaModels": ollama.models,
                "ollamaMessage": ollama.message,
                "diskFreeBytes": disk_free_bytes(folder),
            }))
        }
        other => Err(format!("Unknown local service method: {other}")),
    }
}

/* ----------------------------------------------------------------- server */

struct ServiceState {
    folder: PathBuf,
    token: String,
    pid: u32,
    started: Instant,
    active_turns: AtomicUsize,
    chats: Mutex<HashMap<String, CancellationToken>>,
    shutdown: AtomicBool,
    runtime: tokio::runtime::Runtime,
}

impl ServiceState {
    fn health(&self) -> Value {
        let db_open = self.folder.join(core::db::DB_FILE).exists() && core::db::open_db(&self.folder).is_ok();
        json!({
            "version": SERVICE_VERSION,
            "pid": self.pid,
            "uptimeMs": self.started.elapsed().as_millis() as u64,
            "databaseOpen": db_open,
            "state": if self.active_turns.load(Ordering::SeqCst) > 0 { "busy" } else { "idle" },
        })
    }
}

fn write_pointer(folder: &Path, pointer: &ServicePointer) -> Result<(), String> {
    let path = pointer_path(folder);
    let raw = serde_json::to_string_pretty(pointer).map_err(|e| format!("Could not write the service file: {e}"))?;
    let tmp = folder.join(format!("{SERVICE_FILE}.tmp"));
    fs::write(&tmp, raw).map_err(|e| format!("Could not write the service file: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("Could not write the service file: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn tick_ms() -> u64 {
    std::env::var("ROSTER_SERVICE_TICK_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v >= 20)
        .unwrap_or(10_000)
}

fn run_schedule_tick(state: &Arc<ServiceState>, catch_up: bool) {
    if state.shutdown.load(Ordering::SeqCst) {
        return;
    }
    if !state.folder.join(core::db::DB_FILE).exists() {
        return;
    }
    let mut driver = core::playbooks::NoBrowserDriver;
    let control = core::playbooks::RunControl::default();
    match core::playbooks::run_due_schedules_controlled(&state.folder, core::now_ms(), catch_up, &mut driver, &control) {
        Ok(_) => {
            if catch_up {
                log_line(&state.folder, "Startup check finished. Missed schedules were caught up and written to the audit log.");
            }
        }
        Err(error) => log_line(&state.folder, &format!("Schedule check failed: {error}")),
    }
}

/// Start the local service for one company folder. Blocks until it is stopped.
pub fn run(folder: PathBuf) -> Result<(), String> {
    fs::create_dir_all(&folder).map_err(|e| format!("Could not open the company folder {}: {e}", folder.display()))?;
    // If a healthy service already runs for this folder, exit quietly.
    if let Ok(client) = ServiceClient::from_folder(&folder) {
        if let Ok(health) = client.health() {
            log_line(&folder, &format!("Another service is already running (pid {}). This process exits.", health.get("pid").and_then(|v| v.as_i64()).unwrap_or(0)));
            return Ok(());
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("Could not open the local service port: {e}"))?;
    listener.set_nonblocking(true).map_err(|e| format!("Could not prepare the local service port: {e}"))?;
    let port = listener.local_addr().map_err(|e| format!("Could not read the local service port: {e}"))?.port();
    let token = random_token();
    let pid = std::process::id();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| format!("Could not start the local service runtime: {e}"))?;
    let state = Arc::new(ServiceState {
        folder: folder.clone(),
        token: token.clone(),
        pid,
        started: Instant::now(),
        active_turns: AtomicUsize::new(0),
        chats: Mutex::new(HashMap::new()),
        shutdown: AtomicBool::new(false),
        runtime,
    });
    let pointer = ServicePointer {
        port,
        token,
        pid,
        version: SERVICE_VERSION.to_string(),
        started_at: now_ms(),
    };
    write_pointer(&folder, &pointer)?;
    log_line(&folder, &format!("Local service started on 127.0.0.1:{port} (pid {pid})."));

    // Catch up any schedule missed while the machine was off.
    run_schedule_tick(&state, true);
    let tick_state = state.clone();
    let ticker = std::thread::spawn(move || loop {
        let wait = tick_ms();
        let mut slept = 0u64;
        while slept < wait && !tick_state.shutdown.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
            slept += 50;
        }
        if tick_state.shutdown.load(Ordering::SeqCst) {
            break;
        }
        run_schedule_tick(&tick_state, false);
    });

    while !state.shutdown.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let conn_state = state.clone();
                std::thread::spawn(move || {
                    let _ = handle_connection(conn_state, stream);
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                log_line(&folder, &format!("Accept failed: {error}"));
                std::thread::sleep(Duration::from_millis(80));
            }
        }
    }
    let _ = ticker.join();
    if let Ok(current) = read_pointer(&folder) {
        if current.pid == pid {
            let _ = fs::remove_file(pointer_path(&folder));
        }
    }
    log_line(&folder, "Local service stopped.");
    Ok(())
}

fn find_header(head: &str, name: &str) -> Option<String> {
    for line in head.lines() {
        if let Some((key, value)) = line.split_once(':') {
            if key.trim().eq_ignore_ascii_case(name) {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

fn write_response(stream: &mut TcpStream, status: u16, body: &str) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

fn rpc_response(result: Result<Value, String>) -> (u16, String) {
    match result {
        Ok(value) => (200, json!({ "ok": true, "result": value }).to_string()),
        Err(error) => (200, json!({ "ok": false, "error": error }).to_string()),
    }
}

fn handle_connection(state: Arc<ServiceState>, mut stream: TcpStream) -> Result<(), String> {
    stream.set_read_timeout(Some(Duration::from_secs(15))).ok();
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let mut header_end: Option<usize> = None;
    let mut content_length = 0usize;
    loop {
        let n = stream.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
        if header_end.is_none() {
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let head = String::from_utf8_lossy(&raw[..pos]).to_string();
                if let Some(value) = find_header(&head, "content-length") {
                    content_length = value.parse().unwrap_or(0);
                }
            }
        }
        if let Some(end) = header_end {
            if raw.len() >= end + content_length {
                break;
            }
        }
    }
    let Some(end) = header_end else {
        write_response(&mut stream, 400, &json!({"ok":false,"error":"Bad request."}).to_string());
        return Ok(());
    };
    let head = String::from_utf8_lossy(&raw[..end - 4]).to_string();
    let first = head.lines().next().unwrap_or("").to_string();
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    let token_header = find_header(&head, TOKEN_HEADER).unwrap_or_default();
    if token_header.is_empty() || token_header != state.token {
        write_response(&mut stream, 401, &json!({"ok":false,"error":"Missing or wrong local token."}).to_string());
        return Ok(());
    }
    let body = String::from_utf8_lossy(&raw[end..end + content_length.min(raw.len().saturating_sub(end))]).to_string();
    match (method, path) {
        ("GET", "/health") => {
            let (status, text) = rpc_response(Ok(state.health()));
            write_response(&mut stream, status, &text);
        }
        ("POST", "/stop_chat") => {
            let parsed: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let request_id = parsed.get("requestId").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if let Some(token) = state.chats.lock().ok().and_then(|map| map.get(&request_id).cloned()) {
                token.cancel();
            }
            let (status, text) = rpc_response(Ok(json!({"stopped": true})));
            write_response(&mut stream, status, &text);
        }
        ("POST", "/send_message") => {
            let parsed: Value = serde_json::from_str(&body).map_err(|e| format!("Bad message body: {e}"))?;
            let request_id: String = parsed.get("requestId").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let channel: String = parsed.get("channel").and_then(|v| v.as_str()).unwrap_or("general").to_string();
            let text: String = parsed.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let recipients: Option<Vec<i64>> = parsed
                .get("recipients")
                .and_then(|v| v.as_array())
                .map(|list| list.iter().filter_map(|v| v.as_i64()).collect());
            let cancel = CancellationToken::new();
            if let Ok(mut map) = state.chats.lock() {
                map.insert(request_id.clone(), cancel.clone());
            }
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
            if stream.write_all(head.as_bytes()).is_err() {
                return Ok(());
            }
            let _ = stream.flush();
            let writer = Arc::new(Mutex::new(stream));
            let sink_writer = writer.clone();
            let sink: core::EventSink = Arc::new(move |event: core::ChatEvent| {
                if let Ok(value) = serde_json::to_value(&event) {
                    if let Ok(mut guard) = sink_writer.lock() {
                        let _ = write!(guard, "data: {value}\n\n");
                        let _ = guard.flush();
                    }
                }
            });
            let no_model = core::load_state(&state.folder)
                .map(|loaded| {
                    loaded.settings.model.trim().is_empty()
                        && loaded.hands.iter().all(|h| h.model.trim().is_empty())
                })
                .unwrap_or(false);
            if no_model {
                sink(core::ChatEvent::Error {
                    request_id: request_id.clone(),
                    message: "No model is selected yet. Start Ollama on this machine and pick a model in Settings.".to_string(),
                });
                sink(core::ChatEvent::Done { request_id: request_id.clone() });
                if let Ok(mut map) = state.chats.lock() {
                    map.remove(&request_id);
                }
                return Ok(());
            }
            state.active_turns.fetch_add(1, Ordering::SeqCst);
            let folder = state.folder.clone();
            let driver: core::SharedBrowser =
                Arc::new(Mutex::new(Box::new(core::browser::BasicBrowserDriver::default())));
            state.runtime.block_on(core::send_message_with_driver(
                folder,
                channel,
                text,
                request_id.clone(),
                sink,
                cancel,
                recipients,
                Some(driver),
            ));
            state.active_turns.fetch_sub(1, Ordering::SeqCst);
            if let Ok(mut map) = state.chats.lock() {
                map.remove(&request_id);
            }
        }
        ("POST", "/rpc") => {
            let parsed: Value = match serde_json::from_str(&body) {
                Ok(v) => v,
                Err(_) => {
                    write_response(&mut stream, 400, &json!({"ok":false,"error":"Bad JSON body."}).to_string());
                    return Ok(());
                }
            };
            let method = parsed.get("method").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let params = parsed.get("params").cloned().unwrap_or(json!({}));
            if method == "shutdown" {
                let (status, text) = rpc_response(Ok(json!({"stopping": true})));
                write_response(&mut stream, status, &text);
                state.shutdown.store(true, Ordering::SeqCst);
                return Ok(());
            }
            let response = match method.as_str() {
                "test_provider" => match arg::<core::SettingsInput>(&params, "input") {
                    Ok(input) => {
                        let result = state.runtime.block_on(core::test_provider(&input.base_url, &input.api_key, &input.model));
                        to_value(result)
                    }
                    Err(error) => Err(error),
                },
                "health" => Ok(state.health()),
                "ollama_models" => to_value(ollama_info()),
                _ => dispatch(&state.folder, &method, &params),
            };
            let (status, text) = rpc_response(response);
            write_response(&mut stream, status, &text);
        }
        _ => {
            write_response(&mut stream, 404, &json!({"ok":false,"error":"Not found."}).to_string());
        }
    }
    Ok(())
}
