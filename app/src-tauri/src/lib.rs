mod driver;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use roster_core as core;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Chats(Mutex<HashMap<String, CancellationToken>>);

/// Discard flags for runs that are still going, keyed by run id.
#[derive(Default)]
struct Runs(Mutex<HashMap<i64, Arc<AtomicBool>>>);

fn allowed_hosts(folder: &std::path::Path) -> Result<Vec<String>, String> {
    let conn = core::db::open_db(folder)?;
    Ok(core::playbooks::list_allowed_sites(&conn)?
        .into_iter()
        .map(|s| s.host)
        .collect())
}

fn make_driver(app: &AppHandle, folder: &std::path::Path, cancel: &Arc<AtomicBool>) -> Result<driver::WebviewDriver, String> {
    Ok(driver::WebviewDriver::new(app.clone(), allowed_hosts(folder)?, cancel.clone()))
}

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
                match core::check_database(&folder) {
                    Ok(()) => {
                        // Catch up a schedule missed while the app was closed, once.
                        let cancel = Arc::new(AtomicBool::new(false));
                        let mut driver = match make_driver(&app, &folder, &cancel) {
                            Ok(d) => d,
                            Err(_) => driver::WebviewDriver::new(app.clone(), Vec::new(), cancel.clone()),
                        };
                        match core::playbooks::run_due_schedules(&folder, core::now_ms(), true, &mut driver) {
                            Ok(loaded) => state = Some(loaded),
                            Err(_) => match core::load_state(&folder) {
                                Ok(loaded) => state = Some(loaded),
                                Err(error) => fatal_error = Some(error),
                            },
                        }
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
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(&folder)
            .spawn()
            .map_err(|e| format!("Could not open the data folder: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&folder)
            .spawn()
            .map_err(|e| format!("Could not open the data folder: {e}"))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&folder)
            .spawn()
            .map_err(|e| format!("Could not open the data folder: {e}"))?;
    }
    Ok(shown)
}

#[tauri::command]
fn create_company(app: AppHandle, input: core::NewCompany) -> Result<core::CompanyState, String> {
    let folder = PathBuf::from(input.folder.trim());
    let state = core::create_company_with_owner(
        &folder,
        &input.name,
        &input.does,
        &input.off_plate,
        &input.owner_name,
    )?;
    remember_company(&app, &state.company.folder)?;
    Ok(state)
}

#[tauri::command]
fn load_state(app: AppHandle) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::load_state(&folder)
}

#[tauri::command]
fn hire_hand(
    app: AppHandle,
    name: String,
    position: String,
    model: String,
    custom: Option<core::CustomRoleInput>,
) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::hire_hand_with_role(&folder, &name, &position, &model, custom.as_ref())
}

fn open_path_in_explorer(folder: &std::path::Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(folder)
            .spawn()
            .map_err(|e| format!("Could not open the folder: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(folder)
            .spawn()
            .map_err(|e| format!("Could not open the folder: {e}"))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(folder)
            .spawn()
            .map_err(|e| format!("Could not open the folder: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
fn create_machine(app: AppHandle, hand_id: i64) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    let actor = core::owner_display_name(&folder);
    core::machines::ensure_machine(&folder, hand_id, &actor)
}

#[tauri::command]
fn open_machine_folder(app: AppHandle, hand_id: i64) -> Result<String, String> {
    let folder = company_dir(&app)?;
    let views = core::machines::list_machine_views(&core::db::open_db(&folder)?, &folder)?;
    let view = views
        .into_iter()
        .find(|m| m.hand_id == hand_id)
        .ok_or_else(|| "That hand is not on the team.".to_string())?;
    if !view.exists {
        return Err(format!(
            "The machine folder {} is missing. Recreate it first.",
            view.folder_name
        ));
    }
    open_path_in_explorer(std::path::Path::new(&view.path))?;
    Ok(view.path)
}

#[tauri::command]
fn inspect_machine(app: AppHandle, hand_id: i64) -> Result<core::MachineInspect, String> {
    let folder = company_dir(&app)?;
    core::machines::inspect_machine(&folder, hand_id)
}

#[tauri::command]
fn reset_machine(app: AppHandle, hand_id: i64) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    let actor = core::owner_display_name(&folder);
    core::machines::reset_machine(&folder, hand_id, &actor)
}

#[tauri::command]
fn set_machine_enabled(app: AppHandle, hand_id: i64, enabled: bool) -> Result<core::CompanyState, String> {
    if !enabled {
        if let Ok(map) = app.state::<Runs>().0.lock() {
            for flag in map.values() {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }
    let folder = company_dir(&app)?;
    let actor = core::owner_display_name(&folder);
    core::machines::set_machine_enabled(&folder, hand_id, enabled, &actor)
}

#[tauri::command]
fn read_screenshot(app: AppHandle, hand_id: i64, path: String) -> Result<String, String> {
    let folder = company_dir(&app)?;
    core::machines::read_screenshot(&folder, hand_id, &path)
}

#[tauri::command]
fn add_job(app: AppHandle, title: String, detail: String, owner_id: i64) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::add_job(&folder, &title, &detail, owner_id)
}

#[tauri::command]
fn move_job(app: AppHandle, job_id: i64, status: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::move_job(&folder, job_id, &status)
}

#[tauri::command]
async fn approve_approval(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    let actor = core::owner_display_name(&folder);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut driver = make_driver(&app, &folder, &cancel)?;
    let mut control = core::playbooks::RunControl {
        cancel: cancel.clone(),
        ..Default::default()
    };
    let work_app = app.clone();
    let work_folder = folder.clone();
    let work_cancel = cancel.clone();
    let progress_folder = folder.clone();
    control.on_progress = Some(Arc::new(move |run_id: i64| {
        emit_run(&work_app, &progress_folder, run_id);
    }));
    let start_app = app.clone();
    control.on_started = Some(Arc::new(move |run_id: i64| {
        if let Ok(mut map) = start_app.state::<Runs>().0.lock() {
            map.insert(run_id, work_cancel.clone());
        }
    }));
    // A playbook card resumes its paused run from the exact step; other cards
    // take the normal approval path.
    let result = tauri::async_runtime::spawn_blocking(move || {
        core::playbooks::approve_approval_with(&work_folder, id, &actor, &mut driver, &control)
    })
    .await
    .map_err(|e| format!("The run could not finish: {e}"))?;
    if let Ok(mut map) = app.state::<Runs>().0.lock() {
        map.clear();
    }
    let _ = cancel;
    result
}

#[tauri::command]
fn edit_approval(app: AppHandle, id: i64, content: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::decide_approval(&folder, id, core::Decision::Edit, Some(&content), &core::owner_display_name(&folder))
}

#[tauri::command]
fn edit_hire_approval(app: AppHandle, id: i64, name: Option<String>, position: Option<String>) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::edit_hire_approval(&folder, id, name.as_deref(), position.as_deref(), &core::owner_display_name(&folder))
}

#[tauri::command]
fn discard_approval(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    let actor = core::owner_display_name(&folder);
    core::playbooks::discard_approval(&folder, id, &actor)
}

/* ----------------------------------------------------- hand workspace */

#[tauri::command]
fn create_playbook(
    app: AppHandle,
    hand_id: i64,
    name: String,
    steps: Vec<core::PlaybookStep>,
) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::playbooks::create_playbook(&folder, hand_id, &name, steps)
}

#[tauri::command]
fn update_playbook(
    app: AppHandle,
    id: i64,
    name: String,
    steps: Vec<core::PlaybookStep>,
) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::playbooks::update_playbook(&folder, id, &name, steps)
}

#[tauri::command]
fn delete_playbook(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::playbooks::delete_playbook(&folder, id)
}

/// Load the latest run and push it to the window, so the Workspace shows the
/// step in progress and the page while a run is going.
fn emit_run(app: &AppHandle, folder: &std::path::Path, run_id: i64) {
    if let Ok(state) = core::load_state(folder) {
        if let Some(run) = state.playbook_runs.into_iter().find(|r| r.id == run_id) {
            let _ = app.emit("playbook:event", run);
        }
    }
}

#[tauri::command]
fn dry_run_playbook(app: AppHandle, playbook_id: i64, job_id: Option<i64>) -> Result<core::DryRunReport, String> {
    let folder = company_dir(&app)?;
    core::playbooks::dry_run_playbook(&folder, playbook_id, job_id)
}

#[tauri::command]
async fn run_playbook(app: AppHandle, playbook_id: i64, job_id: Option<i64>) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let mut driver = make_driver(&app, &folder, &cancel)?;
    let mut control = core::playbooks::RunControl {
        cancel: cancel.clone(),
        ..Default::default()
    };
    let emit_app = app.clone();
    let emit_folder = folder.clone();
    control.on_progress = Some(Arc::new(move |run_id: i64| {
        emit_run(&emit_app, &emit_folder, run_id);
    }));
    let start_app = app.clone();
    let start_cancel = cancel.clone();
    control.on_started = Some(Arc::new(move |run_id: i64| {
        if let Ok(mut map) = start_app.state::<Runs>().0.lock() {
            map.insert(run_id, start_cancel.clone());
        }
    }));
    let work_folder = folder.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        core::playbooks::run_playbook_with(&work_folder, playbook_id, job_id, "manual", &mut driver, &control)
    })
    .await
    .map_err(|e| format!("The run could not finish: {e}"))?;
    if let Ok(mut map) = app.state::<Runs>().0.lock() {
        map.clear();
    }
    result
}

/// Discard a running run. The run thread stops at once and writes the reason;
/// a paused run is stopped here directly.
#[tauri::command]
fn stop_run(app: AppHandle, run_id: i64) -> Result<core::CompanyState, String> {
    let flag = {
        let runs = app.state::<Runs>();
        let map = runs.0.lock().map_err(|_| "The run list is busy.".to_string())?;
        map.get(&run_id).cloned()
    };
    let folder = company_dir(&app)?;
    if let Some(flag) = flag {
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
        // Return the current state; the run thread sends the final update.
        return core::load_state(&folder);
    }
    let actor = core::owner_display_name(&folder);
    core::playbooks::stop_run(&folder, run_id, &actor)
}

#[tauri::command]
fn allow_site(app: AppHandle, site: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::playbooks::allow_site(&folder, &site)
}

/// The Allow button in chat: add the site to the allowlist and open the page
/// with the real driver, then post the hand's card in that chat.
#[tauri::command]
async fn allow_page_site(
    app: AppHandle,
    hand_id: i64,
    channel: String,
    url: String,
) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    let actor = core::owner_display_name(&folder);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut driver = make_driver(&app, &folder, &cancel)?;
    tauri::async_runtime::spawn_blocking(move || {
        core::machine_tools::allow_page_site(&folder, hand_id, &channel, &url, &actor, &mut driver)
    })
    .await
    .map_err(|e| format!("The page could not open: {e}"))?
}

/// Clear the company and keep the company name and model settings, after
/// writing a real backup file in the company folder.
#[tauri::command]
fn start_fresh(app: AppHandle, confirm: String) -> Result<core::StartFreshResult, String> {
    let folder = company_dir(&app)?;
    core::start_fresh(&folder, &confirm)
}

#[tauri::command]
fn remove_allowed_site(app: AppHandle, site: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::playbooks::remove_allowed_site(&folder, &site)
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
    let folder = company_dir(&app)?;
    core::playbooks::save_job_schedule(&folder, job_id, playbook_id, &kind, every_hours, &at_time, tz_offset_min)
}

#[tauri::command]
fn delete_job_schedule(app: AppHandle, job_id: i64) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::playbooks::delete_job_schedule(&folder, job_id)
}

#[tauri::command]
async fn tick_schedules(app: AppHandle) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let mut driver = make_driver(&app, &folder, &cancel)?;
    let mut control = core::playbooks::RunControl {
        cancel: cancel.clone(),
        ..Default::default()
    };
    let emit_app = app.clone();
    let emit_folder = folder.clone();
    control.on_progress = Some(Arc::new(move |run_id: i64| {
        emit_run(&emit_app, &emit_folder, run_id);
    }));
    let register = app.clone();
    let register_cancel = cancel.clone();
    control.on_started = Some(Arc::new(move |run_id: i64| {
        if let Ok(mut map) = register.state::<Runs>().0.lock() {
            map.insert(run_id, register_cancel.clone());
        }
    }));
    core::playbooks::run_due_schedules_controlled(&folder, core::now_ms(), false, &mut driver, &control)
}

#[tauri::command]
fn undo_approval(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::undo_approval(&folder, id, &core::owner_display_name(&folder))
}

#[tauri::command]
fn mark_approval_done(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::mark_approval_done(&folder, id, &core::owner_display_name(&folder))
}

#[tauri::command]
fn update_job(app: AppHandle, job_id: i64, patch: core::JobPatch) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::update_job(&folder, job_id, &patch)
}

#[tauri::command]
fn add_job_comment(app: AppHandle, job_id: i64, content: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    let actor = core::owner_display_name(&folder);
    core::add_job_comment(&folder, job_id, &actor, &content)
}

#[tauri::command]
fn archive_job(app: AppHandle, job_id: i64, reason: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::archive_job(&folder, job_id, &reason)
}

#[tauri::command]
fn clear_done(app: AppHandle) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::clear_done(&folder)
}

#[tauri::command]
fn restore_job(app: AppHandle, job_id: i64) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::restore_job(&folder, job_id)
}

#[tauri::command]
fn add_channel(app: AppHandle, name: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::add_channel(&folder, &name)
}

#[tauri::command]
fn rename_channel(app: AppHandle, id: String, name: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::rename_channel(&folder, &id, &name)
}

#[tauri::command]
fn delete_channel(app: AppHandle, id: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::delete_channel(&folder, &id)
}

#[tauri::command]
fn reorder_channels(app: AppHandle, ids: Vec<String>) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::reorder_channels(&folder, &ids)
}

#[tauri::command]
fn clear_chat(app: AppHandle, channel: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::clear_chat(&folder, &channel)
}

#[tauri::command]
fn delete_approval(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    let actor = core::owner_display_name(&folder);
    core::delete_approval(&folder, id, &actor)
}

#[tauri::command]
fn save_owner_name(app: AppHandle, name: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::set_owner_name(&folder, &name)
}

#[tauri::command]
fn add_rule(app: AppHandle, text: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::add_rule(&folder, &text, &core::owner_display_name(&folder))
}

#[tauri::command]
fn edit_rule(app: AppHandle, id: i64, text: String) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::edit_rule(&folder, id, &text)
}

#[tauri::command]
fn delete_rule(app: AppHandle, id: i64) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::delete_rule(&folder, id)
}

#[tauri::command]
fn save_settings(app: AppHandle, input: core::SettingsInput) -> Result<core::CompanyState, String> {
    let folder = company_dir(&app)?;
    core::save_settings(&folder, &input)
}

#[tauri::command]
async fn test_provider(input: core::SettingsInput) -> Result<core::TestResult, String> {
    Ok(core::test_provider(&input.base_url, &input.api_key, &input.model).await)
}

#[tauri::command]
async fn check_update() -> Result<core::UpdateInfo, String> {
    Ok(core::check_update(env!("CARGO_PKG_VERSION")).await)
}

#[tauri::command]
async fn download_update(url: String) -> Result<String, String> {
    if !url.starts_with(core::update::RELEASE_DOWNLOAD_PREFIX) {
        return Err("The update link is not a Roster release file.".to_string());
    }
    let dest = std::env::temp_dir().join("roster-update-setup.exe");
    core::update::download_update_file(&url, &dest).await?;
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
    let exe = std::env::current_exe().map_err(|e| format!("Could not find the Roster app: {e}"))?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        let batch = std::env::temp_dir().join("roster-update-install.cmd");
        let script = format!(
            "@echo off\r\nping 127.0.0.1 -n 4 >nul\r\nstart /wait \"\" \"{}\" /S\r\nstart \"\" \"{}\"\r\n",
            setup.display(),
            exe.display()
        );
        std::fs::write(&batch, script).map_err(|e| format!("Could not prepare the installer: {e}"))?;
        Command::new("cmd")
            .args(["/C", batch.to_string_lossy().as_ref()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x08000000)
            .spawn()
            .map_err(|e| format!("Could not start the installer: {e}"))?;
        app.exit(0);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, exe);
        Err("In-app updates install on Windows only.".to_string())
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
    chats: State<'_, Chats>,
    request_id: String,
    channel: String,
    text: String,
    recipients: Option<Vec<i64>>,
) -> Result<(), String> {
    let folder = company_dir(&app)?;
    let token = CancellationToken::new();
    {
        let mut map = chats.0.lock().map_err(|_| "The chat registry is busy.".to_string())?;
        map.insert(request_id.clone(), token.clone());
    }
    let emitter = app.clone();
    let sink: core::EventSink = Arc::new(move |event| {
        let _ = emitter.emit("chat:event", event);
    });
    let cleanup = app.clone();
    let cleanup_id = request_id.clone();
    // A shared browser driver for open_page and read_page in this chat turn.
    let page_cancel = Arc::new(AtomicBool::new(false));
    let driver: Option<core::chat::SharedBrowser> = make_driver(&app, &folder, &page_cancel).ok().map(|d| {
        Arc::new(Mutex::new(Box::new(d) as Box<dyn core::playbooks::BrowserDriver>))
    });
    tauri::async_runtime::spawn(async move {
        match driver {
            Some(d) => core::send_message_with_driver(folder, channel, text, request_id, sink, token, recipients, Some(d)).await,
            None => core::send_message_with_recipients(folder, channel, text, request_id, sink, token, recipients).await,
        }
        if let Ok(mut map) = cleanup.state::<Chats>().0.lock() {
            map.remove(&cleanup_id);
        }
    });
    Ok(())
}

#[tauri::command]
fn stop_chat(chats: State<'_, Chats>, request_id: String) -> Result<(), String> {
    let map = chats.0.lock().map_err(|_| "The chat registry is busy.".to_string())?;
    if let Some(token) = map.get(&request_id) {
        token.cancel();
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(Chats::default())
        .manage(Runs::default())
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            default_company_dir_for,
            open_data_folder,
            create_company,
            load_state,
            hire_hand,
            create_machine,
            open_machine_folder,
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
            test_provider,
            check_update,
            download_update,
            install_update,
            open_external,
            send_message,
            stop_chat,
            create_playbook,
            update_playbook,
            delete_playbook,
            dry_run_playbook,
            run_playbook,
            stop_run,
            allow_site,
            allow_page_site,
            remove_allowed_site,
            save_job_schedule,
            delete_job_schedule,
            tick_schedules
        ])
        .run(tauri::generate_context!())
        .expect("error while running Roster");
}
