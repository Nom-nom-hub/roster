mod driver;
mod service;

use std::path::PathBuf;

use roster_core as core;
use roster_service::ServiceClient;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    version: String,
    state: Option<core::CompanyState>,
    positions: Vec<core::PositionView>,
    default_dir: Option<String>,
    pointer_error: Option<String>,
    fatal_error: Option<String>,
    data_folder: Option<String>,
    webview_enabled: bool,
    webview_error: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Pointer {
    folder: String,
}

fn config_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("No app config folder: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create the app config folder: {e}"))?;
    Ok(dir)
}

fn pointer_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(config_dir(app)?.join("company.json"))
}

fn remember_company(app: &AppHandle, folder: &str) -> Result<(), String> {
    let path = pointer_path(app)?;
    let data = serde_json::to_string_pretty(&Pointer {
        folder: folder.to_string(),
    })
    .map_err(|e| format!("Could not write the company pointer: {e}"))?;
    std::fs::write(&path, data).map_err(|e| format!("Could not remember the company folder: {e}"))
}

fn company_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let path = pointer_path(app)?;
    let raw = std::fs::read_to_string(&path).map_err(|_| "No company is open yet.".to_string())?;
    let pointer: Pointer = serde_json::from_str(&raw).map_err(|_| "The company pointer is damaged.".to_string())?;
    Ok(PathBuf::from(pointer.folder))
}

fn slugify(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "my-company".to_string()
    } else {
        slug
    }
}

fn default_company_dir(app: &AppHandle, name: &str) -> Result<String, String> {
    let base = app
        .path()
        .document_dir()
        .or_else(|_| app.path().home_dir())
        .map_err(|e| format!("Could not find your Documents folder: {e}"))?;
    Ok(base.join("Roster").join(slugify(name)).to_string_lossy().to_string())
}

/* ----------------------------------------------------------- service client */

/// Talk to the local service for the open company. The app starts it on launch
/// and from Settings; a Stop stays stopped until Start is pressed.
fn client_for(app: &AppHandle) -> Result<ServiceClient, String> {
    let folder = company_dir(app)?;
    ServiceClient::from_folder(&folder)
}

fn value_state(value: Value) -> Result<core::CompanyState, String> {
    serde_json::from_value(value).map_err(|e| format!("The local service sent a bad answer: {e}"))
}

/// One service RPC that returns the whole company state.
fn state_rpc(app: &AppHandle, method: &str, params: Value) -> Result<core::CompanyState, String> {
    let client = client_for(app)?;
    let value = client.rpc(method, params)?;
    value_state(value)
}

fn typed_rpc<T: serde::de::DeserializeOwned>(app: &AppHandle, method: &str, params: Value) -> Result<T, String> {
    let client = client_for(app)?;
    let value = client.rpc(method, params)?;
    serde_json::from_value(value).map_err(|e| format!("The local service sent a bad answer: {e}"))
}

/* ----------------------------------------------------------------- commands */

#[tauri::command]
async fn bootstrap(app: AppHandle) -> Result<Bootstrap, String> {
    let positions = core::position_views();
    let default_dir = default_company_dir(&app, "").ok();
    let mut state = None;
    let mut pointer_error = None;
    let mut fatal_error = None;
    let mut data_folder = None;
    match company_dir(&app) {
        Ok(folder) => {
            if folder.join(core::db::DB_FILE).exists() {
                data_folder = Some(folder.to_string_lossy().to_string());
                match service::ensure_running(&folder) {
                    Ok(client) => match client.rpc("load_state", json!({})) {
                        Ok(value) => match value_state(value) {
                            Ok(loaded) => state = Some(loaded),
                            Err(error) => fatal_error = Some(error),
                        },
                        Err(error) => fatal_error = Some(error),
                    },
                    Err(error) => fatal_error = Some(error),
                }
            } else {
                pointer_error = Some(format!(
                    "The company folder {} is no longer there. Create a company to start again.",
                    folder.display()
                ));
            }
        }
        Err(_) => {}
    }
    let (webview_enabled, webview_error) = if cfg!(feature = "embedded-webview") {
        match driver::probe(&app) {
            Ok(()) => (true, None),
            Err(reason) => (false, Some(reason)),
        }
    } else {
        (
            false,
            Some("The embedded web view is off in this build. Turn on the embedded-webview feature to use it.".to_string()),
        )
    };
    Ok(Bootstrap {
        version: env!("CARGO_PKG_VERSION").to_string(),
        state,
        positions,
        default_dir,
        pointer_error,
        fatal_error,
        data_folder,
        webview_enabled,
        webview_error,
    })
}

#[tauri::command]
fn default_company_dir_for(app: AppHandle, name: String) -> Result<String, String> {
    default_company_dir(&app, &name)
}

/// Open the company data folder in the system file manager. When no company is
/// remembered yet, open the app config folder instead so the button still works.
#[tauri::command]
fn open_data_folder(app: AppHandle) -> Result<String, String> {
    let folder = match company_dir(&app) {
        Ok(folder) => folder,
        Err(_) => config_dir(&app)?,
    };
    let shown = folder.to_string_lossy().to_string();
    service::open_path_in_explorer(&folder)?;
    Ok(shown)
}

#[tauri::command]
fn create_company(app: AppHandle, input: core::NewCompany) -> Result<core::CompanyState, String> {
    let folder = PathBuf::from(input.folder.trim());
    std::fs::create_dir_all(&folder).map_err(|e| format!("Could not create the company folder: {e}"))?;
    let client = service::ensure_running(&folder)?;
    let value = client.rpc("create_company", json!({ "input": input }))?;
    let state = value_state(value)?;
    remember_company(&app, &state.company.folder)?;
    Ok(state)
}

#[tauri::command]
fn apply_starter(app: AppHandle, starter: String) -> Result<core::StarterApplyResult, String> {
    typed_rpc(&app, "apply_starter", json!({ "starter": starter }))
}

#[tauri::command]
fn load_state(app: AppHandle) -> Result<core::CompanyState, String> {
    state_rpc(&app, "load_state", json!({}))
}

#[tauri::command]
fn hire_hand(
    app: AppHandle,
    name: String,
    position: String,
    model: String,
    custom: Option<core::CustomRoleInput>,
) -> Result<core::CompanyState, String> {
    state_rpc(
        &app,
        "hire_hand",
        json!({ "name": name, "position": position, "model": model, "custom": custom }),
    )
}

#[tauri::command]
fn create_machine(app: AppHandle, hand_id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "create_machine", json!({ "handId": hand_id }))
}

#[tauri::command]
fn open_machine_folder(app: AppHandle, hand_id: i64) -> Result<String, String> {
    let client = client_for(&app)?;
    let value = client.rpc("inspect_machine", json!({ "handId": hand_id }))?;
    let inspect: core::MachineInspect = serde_json::from_value(value)
        .map_err(|e| format!("The local service sent a bad answer: {e}"))?;
    if !inspect.machine.exists {
        return Err(format!(
            "The machine folder {} is missing. Recreate it first.",
            inspect.machine.folder_name
        ));
    }
    service::open_path_in_explorer(std::path::Path::new(&inspect.machine.path))?;
    Ok(inspect.machine.path)
}

#[tauri::command]
fn open_hand_file(app: AppHandle, hand_id: i64, path: String) -> Result<String, String> {
    let client = client_for(&app)?;
    let value = client.rpc("resolve_hand_file", json!({ "handId": hand_id, "path": path }))?;
    let resolved: String = serde_json::from_value(value)
        .map_err(|e| format!("The local service sent a bad answer: {e}"))?;
    service::open_hand_file_in_explorer(std::path::Path::new(&resolved))?;
    Ok(resolved)
}

#[tauri::command]
fn inspect_machine(app: AppHandle, hand_id: i64) -> Result<core::MachineInspect, String> {
    typed_rpc(&app, "inspect_machine", json!({ "handId": hand_id }))
}

#[tauri::command]
fn reset_machine(app: AppHandle, hand_id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "reset_machine", json!({ "handId": hand_id }))
}

#[tauri::command]
fn set_machine_enabled(app: AppHandle, hand_id: i64, enabled: bool) -> Result<core::CompanyState, String> {
    state_rpc(&app, "set_machine_enabled", json!({ "handId": hand_id, "enabled": enabled }))
}

#[tauri::command]
fn read_screenshot(app: AppHandle, hand_id: i64, path: String) -> Result<String, String> {
    typed_rpc(&app, "read_screenshot", json!({ "handId": hand_id, "path": path }))
}

#[tauri::command]
fn add_job(app: AppHandle, title: String, detail: String, owner_id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "add_job", json!({ "title": title, "detail": detail, "ownerId": owner_id }))
}

#[tauri::command]
fn move_job(app: AppHandle, job_id: i64, status: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "move_job", json!({ "jobId": job_id, "status": status }))
}

#[tauri::command]
fn update_job(app: AppHandle, job_id: i64, patch: core::JobPatch) -> Result<core::CompanyState, String> {
    state_rpc(&app, "update_job", json!({ "jobId": job_id, "patch": patch }))
}

#[tauri::command]
fn add_job_comment(app: AppHandle, job_id: i64, content: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "add_job_comment", json!({ "jobId": job_id, "content": content }))
}

#[tauri::command]
fn archive_job(app: AppHandle, job_id: i64, reason: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "archive_job", json!({ "jobId": job_id, "reason": reason }))
}

#[tauri::command]
fn clear_done(app: AppHandle) -> Result<core::CompanyState, String> {
    state_rpc(&app, "clear_done", json!({}))
}

#[tauri::command]
fn restore_job(app: AppHandle, job_id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "restore_job", json!({ "jobId": job_id }))
}

#[tauri::command]
fn add_channel(app: AppHandle, name: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "add_channel", json!({ "name": name }))
}

#[tauri::command]
fn rename_channel(app: AppHandle, id: String, name: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "rename_channel", json!({ "id": id, "name": name }))
}

#[tauri::command]
fn delete_channel(app: AppHandle, id: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "delete_channel", json!({ "id": id }))
}

#[tauri::command]
fn reorder_channels(app: AppHandle, ids: Vec<String>) -> Result<core::CompanyState, String> {
    state_rpc(&app, "reorder_channels", json!({ "ids": ids }))
}

#[tauri::command]
fn clear_chat(app: AppHandle, channel: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "clear_chat", json!({ "channel": channel }))
}

#[tauri::command]
fn delete_chat(app: AppHandle, id: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "delete_chat", json!({ "id": id }))
}

#[tauri::command]
fn start_hand_chat(app: AppHandle, hand_id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "start_hand_chat", json!({ "handId": hand_id }))
}

#[tauri::command]
fn search_chat_messages(app: AppHandle, query: String) -> Result<Vec<core::Message>, String> {
    typed_rpc(&app, "search_chat_messages", json!({ "query": query }))
}

#[tauri::command]
fn approve_approval(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "approve_approval", json!({ "id": id }))
}

#[tauri::command]
fn edit_approval(app: AppHandle, id: i64, content: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "edit_approval", json!({ "id": id, "content": content }))
}

#[tauri::command]
fn edit_hire_approval(
    app: AppHandle,
    id: i64,
    name: Option<String>,
    position: Option<String>,
) -> Result<core::CompanyState, String> {
    state_rpc(&app, "edit_hire_approval", json!({ "id": id, "name": name, "position": position }))
}

#[tauri::command]
fn discard_approval(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "discard_approval", json!({ "id": id }))
}

#[tauri::command]
fn undo_approval(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "undo_approval", json!({ "id": id }))
}

#[tauri::command]
fn mark_approval_done(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "mark_approval_done", json!({ "id": id }))
}

#[tauri::command]
fn delete_approval(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "delete_approval", json!({ "id": id }))
}

#[tauri::command]
fn save_owner_name(app: AppHandle, name: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "save_owner_name", json!({ "name": name }))
}

#[tauri::command]
fn add_rule(app: AppHandle, text: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "add_rule", json!({ "text": text }))
}

#[tauri::command]
fn edit_rule(app: AppHandle, id: i64, text: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "edit_rule", json!({ "id": id, "text": text }))
}

#[tauri::command]
fn delete_rule(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "delete_rule", json!({ "id": id }))
}

#[tauri::command]
fn save_settings(app: AppHandle, input: core::SettingsInput) -> Result<core::CompanyState, String> {
    state_rpc(&app, "save_settings", json!({ "input": input }))
}

#[tauri::command]
async fn test_provider(app: AppHandle, input: core::SettingsInput) -> Result<core::TestResult, String> {
    if let Ok(client) = client_for(&app) {
        let value = client.rpc("test_provider", json!({ "input": input }))?;
        return serde_json::from_value(value).map_err(|e| format!("The local service sent a bad answer: {e}"));
    }
    Ok(core::test_provider(&input.base_url, &input.api_key, &input.model).await)
}

#[tauri::command]
fn start_fresh(app: AppHandle, confirm: String) -> Result<core::StartFreshResult, String> {
    typed_rpc(&app, "start_fresh", json!({ "confirm": confirm }))
}

#[tauri::command]
fn save_backup(app: AppHandle, destination: String) -> Result<core::BackupResult, String> {
    let folder = company_dir(&app)?;
    core::backup_company(&folder, std::path::Path::new(&destination))
}

#[tauri::command]
fn restore_backup(app: AppHandle, path: String) -> Result<core::RestoreResult, String> {
    let folder = company_dir(&app)?;
    let was_running = service::health_for(Some(&folder)).running;
    service::stop_running(&folder)?;
    let result = match core::restore_company_backup(&folder, std::path::Path::new(&path)) {
        Ok(result) => result,
        Err(error) => {
            if was_running {
                let _ = service::ensure_running(&folder);
            }
            return Err(error);
        }
    };
    if let Err(error) = service::ensure_running(&folder) {
        return Err(format!(
            "Restored the company, but the local service did not start: {error}. Start it in Settings."
        ));
    }
    Ok(result)
}

#[tauri::command]
fn create_playbook(
    app: AppHandle,
    hand_id: i64,
    name: String,
    steps: Vec<core::PlaybookStep>,
) -> Result<core::CompanyState, String> {
    state_rpc(&app, "create_playbook", json!({ "handId": hand_id, "name": name, "steps": steps }))
}

#[tauri::command]
fn update_playbook(
    app: AppHandle,
    id: i64,
    name: String,
    steps: Vec<core::PlaybookStep>,
) -> Result<core::CompanyState, String> {
    state_rpc(&app, "update_playbook", json!({ "id": id, "name": name, "steps": steps }))
}

#[tauri::command]
fn delete_playbook(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "delete_playbook", json!({ "id": id }))
}

#[tauri::command]
fn run_playbook(app: AppHandle, playbook_id: i64, job_id: Option<i64>) -> Result<core::CompanyState, String> {
    state_rpc(&app, "run_playbook", json!({ "playbookId": playbook_id, "jobId": job_id }))
}

#[tauri::command]
fn stop_run(app: AppHandle, run_id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "stop_run", json!({ "runId": run_id }))
}

#[tauri::command]
fn allow_site(app: AppHandle, site: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "allow_site", json!({ "site": site }))
}

#[tauri::command]
fn allow_page_site(
    app: AppHandle,
    hand_id: i64,
    channel: String,
    url: String,
) -> Result<core::CompanyState, String> {
    state_rpc(
        &app,
        "allow_page_site",
        json!({ "handId": hand_id, "channel": channel, "url": url }),
    )
}

#[tauri::command]
fn remove_allowed_site(app: AppHandle, site: String) -> Result<core::CompanyState, String> {
    state_rpc(&app, "remove_allowed_site", json!({ "site": site }))
}

#[tauri::command]
fn save_job_schedule(
    app: AppHandle,
    job_id: i64,
    playbook_id: i64,
    kind: String,
    every_hours: i64,
    at_time: String,
    tz_offset_min: i64,
) -> Result<core::CompanyState, String> {
    state_rpc(
        &app,
        "save_job_schedule",
        json!({
            "jobId": job_id,
            "playbookId": playbook_id,
            "kind": kind,
            "everyHours": every_hours,
            "atTime": at_time,
            "tzOffsetMin": tz_offset_min
        }),
    )
}

#[tauri::command]
fn delete_job_schedule(app: AppHandle, job_id: i64) -> Result<core::CompanyState, String> {
    state_rpc(&app, "delete_job_schedule", json!({ "jobId": job_id }))
}

#[tauri::command]
fn tick_schedules(app: AppHandle) -> Result<core::CompanyState, String> {
    state_rpc(&app, "tick_schedules", json!({}))
}

/* ------------------------------------------------------- local service API */

#[tauri::command]
fn service_health(app: AppHandle) -> Result<service::ServiceHealth, String> {
    let folder = company_dir(&app).ok();
    Ok(service::health_for(folder.as_deref()))
}

#[tauri::command]
fn service_status(app: AppHandle) -> Result<service::ServiceStatus, String> {
    let folder = company_dir(&app).ok();
    Ok(service::status_for(folder.as_deref()))
}

#[tauri::command]
fn start_service(app: AppHandle) -> Result<service::ServiceStatus, String> {
    let folder = company_dir(&app)?;
    service::ensure_running(&folder)?;
    Ok(service::status_for(Some(&folder)))
}

#[tauri::command]
fn stop_service(app: AppHandle) -> Result<service::ServiceStatus, String> {
    let folder = company_dir(&app)?;
    service::stop_running(&folder)?;
    Ok(service::status_for(Some(&folder)))
}

#[tauri::command]
fn restart_service(app: AppHandle) -> Result<service::ServiceStatus, String> {
    let folder = company_dir(&app)?;
    service::restart_running(&folder)?;
    Ok(service::status_for(Some(&folder)))
}

#[tauri::command]
fn set_service_autostart(app: AppHandle, enabled: bool) -> Result<service::ServiceStatus, String> {
    let folder = company_dir(&app)?;
    service::set_autostart(&folder, enabled)?;
    Ok(service::status_for(Some(&folder)))
}

#[tauri::command]
fn ollama_models() -> Result<roster_service::OllamaInfo, String> {
    Ok(roster_service::ollama_info())
}

/* ------------------------------------------------------- app-local helpers */

#[tauri::command]
async fn check_update() -> Result<core::UpdateInfo, String> {
    Ok(core::check_update(env!("CARGO_PKG_VERSION")).await)
}

#[tauri::command]
async fn download_update(url: String, expected_sha256: String) -> Result<String, String> {
    if !url.starts_with(core::update::RELEASE_DOWNLOAD_PREFIX) {
        return Err("The update link is not a Roster release file.".to_string());
    }
    if expected_sha256.trim().len() != 64 {
        return Err("The release notes do not list a SHA-256 for the setup file.".to_string());
    }
    let dest = std::env::temp_dir().join("roster-update-setup.exe");
    let _ = std::fs::remove_file(&dest);
    core::update::download_update_file(&url, &dest).await?;
    // A mismatched file is deleted and the installer is never run.
    core::update::verify_downloaded_update(&dest, &expected_sha256)?;
    Ok(dest.to_string_lossy().to_string())
}

#[tauri::command]
fn install_update(app: AppHandle, setup_path: String) -> Result<(), String> {
    let setup = PathBuf::from(&setup_path);
    let name = setup
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_lowercase();
    if name != "roster-update-setup.exe" || !setup.is_file() {
        return Err("The downloaded update file is missing. Download the update again.".to_string());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        // Run the NSIS setup quietly and wait for it to finish. The app stays
        // open and then offers Restart.
        let status = Command::new(&setup)
            .arg("/S")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x08000000)
            .status()
            .map_err(|e| format!("Could not start the installer: {e}"))?;
        if !status.success() {
            return Err("The installer did not finish. Restart Roster and try the update again.".to_string());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Err("In-app updates install on Windows only.".to_string())
    }
}

#[tauri::command]
fn restart_app(app: AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| format!("Could not find the Roster app: {e}"))?;
        std::process::Command::new(exe)
            .spawn()
            .map_err(|e| format!("Could not restart Roster: {e}"))?;
        app.exit(0);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Err("Restart is available in the Windows app only.".to_string())
    }
}

#[tauri::command]
fn open_external(url: String) -> Result<(), String> {
    let url = url.trim();
    if !url.starts_with("https://github.com/Nom-nom-hub/roster/releases") {
        return Err("Only Roster release links can be opened.".to_string());
    }
    #[cfg(windows)]
    {
        use std::process::Command;
        Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
            .map_err(|e| format!("Could not open your browser: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("Could not open your browser: {e}"))?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("Could not open your browser: {e}"))?;
        Ok(())
    }
}

#[tauri::command]
fn send_message(
    app: AppHandle,
    request_id: String,
    channel: String,
    text: String,
    recipients: Option<Vec<i64>>,
) -> Result<(), String> {
    let client = client_for(&app)?;
    let emitter = app.clone();
    let req = request_id.clone();
    let payload = json!({
        "requestId": request_id,
        "channel": channel,
        "text": text,
        "recipients": recipients,
    });
    std::thread::spawn(move || {
        if let Err(error) = client.send_message(&payload, |event| {
            let _ = emitter.emit("chat:event", event);
        }) {
            let _ = emitter.emit(
                "chat:event",
                json!({ "type": "error", "requestId": req, "message": error }),
            );
            let _ = emitter.emit("chat:event", json!({ "type": "done", "requestId": req }));
        }
    });
    Ok(())
}

#[tauri::command]
fn stop_chat(app: AppHandle, request_id: String) -> Result<(), String> {
    if let Ok(client) = client_for(&app) {
        let _ = client.stop_chat(&request_id);
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            default_company_dir_for,
            open_data_folder,
            create_company,
            apply_starter,
            load_state,
            hire_hand,
            create_machine,
            open_machine_folder,
            open_hand_file,
            inspect_machine,
            reset_machine,
            set_machine_enabled,
            read_screenshot,
            add_job,
            move_job,
            update_job,
            add_job_comment,
            archive_job,
            clear_done,
            restore_job,
            add_channel,
            rename_channel,
            delete_channel,
            reorder_channels,
            clear_chat,
            delete_chat,
            start_hand_chat,
            search_chat_messages,
            approve_approval,
            edit_approval,
            edit_hire_approval,
            discard_approval,
            undo_approval,
            mark_approval_done,
            delete_approval,
            save_owner_name,
            add_rule,
            edit_rule,
            delete_rule,
            save_settings,
            start_fresh,
            save_backup,
            restore_backup,
            test_provider,
            check_update,
            download_update,
            install_update,
            restart_app,
            open_external,
            send_message,
            stop_chat,
            create_playbook,
            update_playbook,
            delete_playbook,
            run_playbook,
            stop_run,
            allow_site,
            allow_page_site,
            remove_allowed_site,
            save_job_schedule,
            delete_job_schedule,
            tick_schedules,
            service_health,
            service_status,
            start_service,
            stop_service,
            restart_service,
            set_service_autostart,
            ollama_models
        ])
        .run(tauri::generate_context!())
        .expect("error while running Roster");
}
