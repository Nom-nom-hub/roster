//! Local service process management for the desktop app.
//!
//! The desktop window is a client. On launch it starts `roster-service` if it is
//! not running, reads its port and token from `service.json` in the company
//! folder, and talks to it over 127.0.0.1 only.

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use roster_service::{read_pointer, ServiceClient};
use serde::Serialize;
use serde_json::Value;

pub const SERVICE_POINTER: &str = roster_service::SERVICE_FILE;
pub const SERVICE_LOG: &str = roster_service::LOG_FILE;

pub fn service_exe() -> Result<PathBuf, String> {
    if let Ok(raw) = std::env::var("ROSTER_SERVICE_BIN") {
        let path = PathBuf::from(raw);
        if path.is_file() {
            return Ok(path);
        }
    }
    let name = if cfg!(windows) { "roster-service.exe" } else { "roster-service" };
    let current = std::env::current_exe().map_err(|e| format!("Could not find the Roster app: {e}"))?;
    if let Some(dir) = current.parent() {
        let sibling = dir.join(name);
        if sibling.is_file() {
            return Ok(sibling);
        }
        // Development builds: the workspace target folder holds both binaries.
        let profile = dir.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("debug");
        if let Some(workspace) = dir.parent().and_then(|p| p.parent()) {
            let dev = workspace.join("target").join(profile).join(name);
            if dev.is_file() {
                return Ok(dev);
            }
        }
    }
    Err(format!(
        "The local service program ({name}) is missing next to the Roster app. Install Roster again or build the roster-service crate."
    ))
}

fn spawn_service(folder: &Path) -> Result<ServiceClient, String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("Could not open the company folder {}: {e}", folder.display()))?;
    let exe = service_exe()?;
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(SERVICE_LOG))
        .map_err(|e| format!("Could not open the service log: {e}"))?;
    let log_err = log.try_clone().map_err(|e| format!("Could not open the service log: {e}"))?;
    let mut cmd = Command::new(&exe);
    cmd.arg("--folder")
        .arg(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP: the service is its own
        // OS process and keeps running when the window closes.
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    let child = cmd
        .spawn()
        .map_err(|e| format!("The local service could not start: {e}. Check that {} exists.", exe.display()))?;
    let pid = child.id();
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut last_error = "The local service did not answer in time.".to_string();
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(60));
        match read_pointer(folder) {
            Ok(pointer) if pointer.pid == pid => {
                match ServiceClient::from_folder(folder) {
                    Ok(client) => match client.health() {
                        Ok(_) => return Ok(client),
                        Err(error) => last_error = error,
                    },
                    Err(error) => last_error = error,
                }
            }
            Ok(_) => continue,
            Err(error) => last_error = error,
        }
    }
    // Leave the process alone if it is still warming up; report a plain line.
    let tail = std::fs::read_to_string(folder.join(SERVICE_LOG))
        .ok()
        .and_then(|text| text.lines().rev().find(|l| !l.trim().is_empty()).map(|s| s.to_string()))
        .unwrap_or_default();
    Err(if tail.is_empty() {
        format!("The local service could not start. {last_error}")
    } else {
        format!("The local service could not start. {last_error} Last log line: {tail}")
    })
}

/// Return a client for a healthy running service, or start one for the folder.
pub fn ensure_running(folder: &Path) -> Result<ServiceClient, String> {
    if let Ok(client) = ServiceClient::from_folder(folder) {
        if client.health().is_ok() {
            return Ok(client);
        }
    }
    spawn_service(folder)
}

/// Stop the service for this company folder. The service really exits.
pub fn stop_running(folder: &Path) -> Result<(), String> {
    let pointer = match read_pointer(folder) {
        Ok(pointer) => pointer,
        Err(_) => return Ok(()),
    };
    let client = ServiceClient {
        folder: folder.to_path_buf(),
        port: pointer.port,
        token: pointer.token,
    };
    let _ = client.shutdown();
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(70));
        if client.health().is_err() {
            break;
        }
    }
    if client.health().is_err() {
        let _ = std::fs::remove_file(folder.join(SERVICE_POINTER));
        return Ok(());
    }
    Err("The local service did not stop in time. Try Stop again.".to_string())
}

pub fn restart_running(folder: &Path) -> Result<ServiceClient, String> {
    stop_running(folder)?;
    ensure_running(folder)
}

/* ------------------------------------------------------------- autostart */

#[cfg(windows)]
pub fn autostart_enabled(folder: &Path) -> bool {
    let expected = autostart_value(folder);
    Command::new("reg")
        .args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "RosterService"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(&expected))
        .unwrap_or(false)
}

#[cfg(not(windows))]
pub fn autostart_enabled(_folder: &Path) -> bool {
    false
}

#[cfg(windows)]
fn autostart_value(folder: &Path) -> String {
    let exe = service_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| "roster-service.exe".to_string());
    format!("\"{exe}\" --folder \"{}\"", folder.to_string_lossy())
}

/// Register or remove "Start Roster service when I sign in" (Windows only).
#[cfg(windows)]
pub fn set_autostart(folder: &Path, enabled: bool) -> Result<bool, String> {
    if enabled {
        let value = autostart_value(folder);
        let status = Command::new("reg")
            .args([
                "add",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "RosterService",
                "/t",
                "REG_SZ",
                "/d",
                &value,
                "/f",
            ])
            .status()
            .map_err(|e| format!("Could not change sign-in start: {e}"))?;
        if !status.success() {
            return Err("Could not turn on sign-in start. Try again.".to_string());
        }
    } else {
        let _ = Command::new("reg")
            .args(["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "RosterService", "/f"])
            .status();
    }
    Ok(enabled)
}

#[cfg(not(windows))]
pub fn set_autostart(_folder: &Path, _enabled: bool) -> Result<bool, String> {
    Err("Start at sign-in is available on Windows only.".to_string())
}

/* ---------------------------------------------------------------- status */

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServiceHealth {
    pub running: bool,
    pub port: Option<u16>,
    pub pid: Option<u32>,
    pub version: Option<String>,
    pub uptime_ms: Option<u64>,
    pub database_open: Option<bool>,
    pub state: Option<String>,
    pub message: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServiceStatus {
    pub running: bool,
    pub port: Option<u16>,
    pub pid: Option<u32>,
    pub version: Option<String>,
    pub uptime_ms: Option<u64>,
    pub database_open: Option<bool>,
    pub state: Option<String>,
    pub message: String,
    pub data_folder: Option<String>,
    pub database_check: Option<String>,
    pub ollama_reachable: Option<bool>,
    pub ollama_models: Vec<String>,
    pub ollama_message: Option<String>,
    pub disk_free_bytes: Option<u64>,
    pub autostart: bool,
    pub platform: String,
    pub service_exe_found: bool,
    pub last_error: Option<String>,
}

pub fn platform_name() -> String {
    if cfg!(windows) {
        "windows".to_string()
    } else if cfg!(target_os = "macos") {
        "macos".to_string()
    } else {
        "linux".to_string()
    }
}

pub fn health_for(folder: Option<&Path>) -> ServiceHealth {
    let down = |message: &str| ServiceHealth {
        running: false,
        port: None,
        pid: None,
        version: None,
        uptime_ms: None,
        database_open: None,
        state: None,
        message: message.to_string(),
    };
    let Some(folder) = folder else {
        return down("No company is open yet.");
    };
    let client = match ServiceClient::from_folder(folder) {
        Ok(c) => c,
        Err(error) => return down(&error),
    };
    match client.health() {
        Ok(value) => ServiceHealth {
            running: true,
            port: Some(client.port),
            pid: value.get("pid").and_then(|v| v.as_u64()).map(|v| v as u32),
            version: value.get("version").and_then(|v| v.as_str()).map(|s| s.to_string()),
            uptime_ms: value.get("uptimeMs").and_then(|v| v.as_u64()),
            database_open: value.get("databaseOpen").and_then(|v| v.as_bool()),
            state: value.get("state").and_then(|v| v.as_str()).map(|s| s.to_string()),
            message: "The local service is running.".to_string(),
        },
        Err(error) => ServiceHealth {
            running: false,
            port: Some(client.port),
            pid: None,
            version: None,
            uptime_ms: None,
            database_open: None,
            state: None,
            message: error,
        },
    }
}

fn last_error_for(folder: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(folder.join(SERVICE_LOG)).ok()?;
    for line in raw.lines().rev() {
        let low = line.to_lowercase();
        if low.contains("failed") || low.contains("error") {
            let text = line.trim();
            let clean = text
                .strip_prefix('[')
                .and_then(|rest| rest.split_once(']'))
                .map(|(_, rest)| rest.trim())
                .unwrap_or(text);
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    None
}

pub fn status_for(folder: Option<&Path>) -> ServiceStatus {
    let health = health_for(folder);
    let autostart = folder.map(autostart_enabled).unwrap_or(false);
    let exe_found = service_exe().is_ok();
    let mut status = ServiceStatus {
        running: health.running,
        port: health.port,
        pid: health.pid,
        version: health.version,
        uptime_ms: health.uptime_ms,
        database_open: health.database_open,
        state: health.state,
        message: health.message,
        data_folder: folder.map(|f| f.to_string_lossy().to_string()),
        database_check: None,
        ollama_reachable: None,
        ollama_models: Vec::new(),
        ollama_message: None,
        disk_free_bytes: None,
        autostart,
        platform: platform_name(),
        service_exe_found: exe_found,
        last_error: folder.and_then(last_error_for),
    };
    if health.running {
        if let Some(folder) = folder {
            if let Ok(client) = ServiceClient::from_folder(folder) {
                if let Ok(diag) = client.rpc("diagnostics", serde_json::json!({})) {
                    status.database_check = diag.get("databaseCheck").and_then(|v| v.as_str()).map(|s| s.to_string());
                    status.ollama_reachable = diag.get("ollamaReachable").and_then(|v| v.as_bool());
                    status.ollama_models = diag
                        .get("ollamaModels")
                        .and_then(|v| v.as_array())
                        .map(|list| list.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
                        .unwrap_or_default();
                    status.ollama_message = diag.get("ollamaMessage").and_then(|v| v.as_str()).map(|s| s.to_string());
                    status.disk_free_bytes = diag.get("diskFreeBytes").and_then(|v| v.as_u64());
                }
            }
        }
    }
    status
}

fn windows_can_open(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "txt" | "md" | "csv" | "json" | "html" | "htm" | "pdf" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "rtf" | "xml" | "log"
    )
}

/// Open the folder that holds a hand file, with the file selected, and open
/// the file itself when Windows can open that type.
pub fn open_hand_file_in_explorer(file: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let path_text = file.to_string_lossy().to_string();
        Command::new("explorer")
            .arg(format!("/select,{}", file.display()))
            .spawn()
            .map_err(|e| format!("Could not open the folder: {e}"))?;
        if windows_can_open(file) {
            let _ = Command::new("cmd")
                .args(["/C", "start", "", &path_text])
                .spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg("-R")
            .arg(file)
            .spawn()
            .map_err(|e| format!("Could not open the folder: {e}"))?;
        if windows_can_open(file) {
            let _ = Command::new("open").arg(file).spawn();
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let folder = file.parent().unwrap_or(file);
        Command::new("xdg-open")
            .arg(folder)
            .spawn()
            .map_err(|e| format!("Could not open the folder: {e}"))?;
    }
    Ok(())
}

/// Resolve an absolute path for the "Open data folder" button without a service call.
pub fn open_path_in_explorer(folder: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        Command::new("explorer")
            .arg(folder)
            .spawn()
            .map_err(|e| format!("Could not open the folder: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(folder)
            .spawn()
            .map_err(|e| format!("Could not open the folder: {e}"))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(folder)
            .spawn()
            .map_err(|e| format!("Could not open the folder: {e}"))?;
    }
    Ok(())
}

/// Helper for Tauri commands: run one service RPC and deserialize its answer.
pub fn rpc_state(client: &ServiceClient, method: &str, params: Value) -> Result<roster_core::CompanyState, String> {
    let value = client.rpc(method, params)?;
    serde_json::from_value(value).map_err(|e| format!("The local service sent a bad answer: {e}"))
}
