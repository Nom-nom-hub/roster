//! A hand's own workspace: playbooks, real step runs, the site allowlist and
//! repeating schedules. A run never claims a step worked unless the driver
//! returned success, and every run, pause, approval, refusal and result goes on
//! the Audit page.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use rusqlite::{params, Connection, OptionalExtension};

use crate::db::{
    add_comment_conn, audit_conn, decide_approval_conn, get_approval, get_hand, get_job, load_state_conn,
    now_ms, open_db, owner_display_name, request_approval_full_conn, CardContext, Decision,
};
use crate::models::{
    AllowedSite, CardFact, CompanyState, DryRunReport, DryRunStep, JobSchedule, Playbook, PlaybookRun,
    PlaybookStep, RunStep,
};

pub const STEP_KINDS: [&str; 7] = [
    "open_site",
    "read_text",
    "fill_field",
    "click_button",
    "wait_for",
    "read_number",
    "write_record",
];
pub const BROWSER_OFF: &str =
    "The embedded web view could not start, so browser steps cannot run.";
/// A whole run stops when it passes this many milliseconds.
pub const RUN_TIME_CAP_MS: i64 = 2 * 60 * 1000;
const LATE_GRACE_MS: i64 = 5 * 60 * 1000;

/* ---------------------------------------------------------------- tables */

pub fn ensure_tables(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS playbooks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hand_id INTEGER NOT NULL REFERENCES hands(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            steps_json TEXT NOT NULL DEFAULT '[]',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_playbooks_hand ON playbooks(hand_id, id);
        CREATE TABLE IF NOT EXISTS playbook_runs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            playbook_id INTEGER NOT NULL,
            hand_id INTEGER NOT NULL,
            job_id INTEGER,
            playbook_name TEXT NOT NULL,
            status TEXT NOT NULL,
            current_step INTEGER NOT NULL DEFAULT 0,
            total_steps INTEGER NOT NULL DEFAULT 0,
            current_url TEXT NOT NULL DEFAULT '',
            result TEXT NOT NULL DEFAULT '',
            failed_step TEXT NOT NULL DEFAULT '',
            needs_allow_host TEXT,
            late INTEGER NOT NULL DEFAULT 0,
            trigger_kind TEXT NOT NULL DEFAULT 'manual',
            approval_id INTEGER,
            started_at INTEGER NOT NULL,
            finished_at INTEGER,
            steps_json TEXT NOT NULL DEFAULT '[]'
        );
        CREATE INDEX IF NOT EXISTS idx_playbook_runs_hand ON playbook_runs(hand_id, id);
        CREATE TABLE IF NOT EXISTS allowed_sites (
            host TEXT PRIMARY KEY,
            added_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS job_schedules (
            job_id INTEGER PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
            playbook_id INTEGER NOT NULL,
            kind TEXT NOT NULL,
            every_hours INTEGER NOT NULL DEFAULT 24,
            at_time TEXT NOT NULL DEFAULT '09:00',
            tz_offset_min INTEGER NOT NULL DEFAULT 0,
            next_run_at INTEGER NOT NULL,
            last_run_at INTEGER,
            last_status TEXT NOT NULL DEFAULT '',
            last_result TEXT NOT NULL DEFAULT '',
            last_step TEXT NOT NULL DEFAULT ''
        );
        "#,
    )
    .map_err(|e| format!("Could not prepare the playbook tables: {e}"))?;
    // Older databases get the card link column here too, so a fresh company
    // and an upgraded one look the same.
    let has_run_col: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('approvals') WHERE name = 'playbook_run_id'",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if has_run_col == 0 {
        conn.execute("ALTER TABLE approvals ADD COLUMN playbook_run_id INTEGER", [])
            .map_err(|e| format!("Could not add the playbook run column: {e}"))?;
    }
    Ok(())
}

/* -------------------------------------------------------------- driver */

/// The browser surface a run drives. The app uses a hidden WebView2 window on
/// Windows; tests use a local page driver or a mock.
pub trait BrowserDriver: Send {
    /// Open a page and return the address it really landed on (after redirects).
    fn open(&mut self, url: &str) -> Result<String, String>;
    /// Open a local page inside the hand's own machine folder. The caller has
    /// already checked that the path stays inside that folder.
    fn open_local(&mut self, _path: &std::path::Path) -> Result<String, String> {
        Err("This browser cannot open local files.".to_string())
    }
    /// Return the visible text of the open page.
    fn page_text(&mut self) -> Result<String, String>;
    fn fill(&mut self, field: &str, value: &str) -> Result<(), String>;
    fn click(&mut self, label: &str) -> Result<(), String>;
    /// Wait until the page shows the text or matches the selector.
    fn wait_for(&mut self, condition: &str, timeout_ms: u64) -> Result<(), String>;
    fn read_number(&mut self, what: &str) -> Result<String, String>;
    /// Stop loading and drop any wait in progress. Called on Discard and on the
    /// time cap.
    fn stop(&mut self) {}
    /// Save a small JPEG of the page as it is now. Drivers without a page
    /// surface return an error, so a step without a page has no screenshot.
    fn screenshot(&mut self) -> Result<Vec<u8>, String> {
        Err("This browser cannot take a screenshot.".to_string())
    }
}

/// A driver that never touches a page: every browser step fails honestly.
#[derive(Default)]
pub struct NoBrowserDriver;

impl BrowserDriver for NoBrowserDriver {
    fn open(&mut self, _url: &str) -> Result<String, String> {
        Err(BROWSER_OFF.to_string())
    }
    fn page_text(&mut self) -> Result<String, String> {
        Err(BROWSER_OFF.to_string())
    }
    fn fill(&mut self, _field: &str, _value: &str) -> Result<(), String> {
        Err(BROWSER_OFF.to_string())
    }
    fn click(&mut self, _label: &str) -> Result<(), String> {
        Err(BROWSER_OFF.to_string())
    }
    fn wait_for(&mut self, _condition: &str, _timeout_ms: u64) -> Result<(), String> {
        Err(BROWSER_OFF.to_string())
    }
    fn read_number(&mut self, _what: &str) -> Result<String, String> {
        Err(BROWSER_OFF.to_string())
    }
}

/* --------------------------------------------------------------- safety */

/// The one gate every browser step passes: http and https only, no local files
/// or paths, and the host must be on the allowlist.
pub fn check_navigation_url(url: &str, allowed_hosts: &[String]) -> Result<String, String> {
    let raw = url.trim();
    if raw.is_empty() {
        return Err("No page address was given.".to_string());
    }
    let lower = raw.to_lowercase();
    let looks_local = lower.starts_with('/')
        || lower.starts_with("~/")
        || lower.starts_with("\\\\")
        || lower.contains(":\\")
        || lower == "about:blank"
        || (!lower.contains("://") && (lower.contains('/') || lower.contains('\\')));
    if looks_local {
        return Err(
            "Local files and file paths are blocked. Use a web address that starts with http:// or https://."
                .to_string(),
        );
    }
    let parsed = url::Url::parse(raw).map_err(|_| {
        "That is not a full web address. Use one that starts with http:// or https://.".to_string()
    })?;
    let scheme = parsed.scheme().to_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(format!(
            "Only http and https addresses can be opened. \"{scheme}\" pages and local files are blocked."
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Web addresses with a user name or password are blocked.".to_string());
    }
    let host = parsed.host_str().unwrap_or("").to_lowercase();
    if host.is_empty() {
        return Err("That web address has no site name.".to_string());
    }
    if !allowed_hosts.iter().any(|h| normalize_host(h) == host) {
        return Err(format!(
            "{host} is not on the allowed sites list. Allow the site, then run again."
        ));
    }
    Ok(parsed.to_string())
}

/* --------------------------------------------------------------- control */

pub type ProgressFn = Arc<dyn Fn(i64) + Send + Sync>;

/// Shared control for one run: its total time limit, the Discard flag and the
/// live progress hook.
#[derive(Clone, Default)]
pub struct RunControl {
    /// Total time limit in milliseconds. `None` uses `RUN_TIME_CAP_MS`.
    pub limit_ms: Option<i64>,
    pub cancel: Arc<AtomicBool>,
    pub on_progress: Option<ProgressFn>,
    pub on_started: Option<ProgressFn>,
}

impl RunControl {
    pub fn with_limit(ms: i64) -> Self {
        Self {
            limit_ms: Some(ms),
            ..Self::default()
        }
    }
    fn announce_start(&self, run_id: i64) {
        if let Some(hook) = &self.on_started {
            hook(run_id);
        }
    }
    fn progress(&self, run_id: i64) {
        if let Some(hook) = &self.on_progress {
            hook(run_id);
        }
    }
}

fn plain_duration(ms: i64) -> String {
    if ms >= 60_000 && ms % 60_000 == 0 {
        let minutes = ms / 60_000;
        format!("{minutes} minute{}", if minutes == 1 { "" } else { "s" })
    } else if ms >= 1000 && ms % 1000 == 0 {
        let seconds = ms / 1000;
        format!("{seconds} second{}", if seconds == 1 { "" } else { "s" })
    } else {
        format!("{ms} milliseconds")
    }
}

/* ---------------------------------------------------------- allowlist */

/// Turn a URL or a typed site name into the host used by the allowlist.
pub fn normalize_host(input: &str) -> String {
    let mut value = input.trim().to_lowercase();
    if value.is_empty() {
        return String::new();
    }
    if let Some((_, rest)) = value.split_once("://") {
        value = rest.to_string();
    }
    let value = value.split('/').next().unwrap_or("").to_string();
    let value = value.rsplit('@').next().unwrap_or("").to_string();
    value.split(':').next().unwrap_or("").trim().to_string()
}

pub fn host_from_url(url: &str) -> Option<String> {
    let host = normalize_host(url);
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

pub fn list_allowed_sites(conn: &Connection) -> Result<Vec<AllowedSite>, String> {
    let mut stmt = conn
        .prepare("SELECT host, added_at FROM allowed_sites ORDER BY host")
        .map_err(|e| format!("Could not read the allowed sites: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(AllowedSite {
                host: row.get(0)?,
                added_at: row.get(1)?,
            })
        })
        .map_err(|e| format!("Could not read the allowed sites: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the allowed sites: {e}"))
}

pub fn site_allowed(conn: &Connection, host: &str) -> Result<bool, String> {
    let host = normalize_host(host);
    if host.is_empty() {
        return Ok(false);
    }
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM allowed_sites WHERE host = ?1)",
        params![host],
        |row| row.get::<_, i64>(0),
    )
    .map(|v| v != 0)
    .map_err(|e| format!("Could not check the allowed sites: {e}"))
}

pub fn allow_site(folder: &std::path::Path, site: &str) -> Result<CompanyState, String> {
    let host = normalize_host(site);
    if host.is_empty() {
        return Err("Type a site first, for example example.com.".to_string());
    }
    let conn = open_db(folder)?;
    let actor = owner_display_name(folder);
    conn.execute(
        "INSERT INTO allowed_sites(host, added_at) VALUES (?1, ?2) ON CONFLICT(host) DO NOTHING",
        params![host, now_ms()],
    )
    .map_err(|e| format!("Could not allow the site: {e}"))?;
    audit_conn(
        &conn,
        &actor,
        None,
        "playbook",
        "site_allowed",
        &format!("Allowed {host} for playbook steps"),
        "settings",
        &host,
    )?;
    load_state_conn(&conn, folder)
}

pub fn remove_allowed_site(folder: &std::path::Path, site: &str) -> Result<CompanyState, String> {
    let host = normalize_host(site);
    let conn = open_db(folder)?;
    let actor = owner_display_name(folder);
    conn.execute("DELETE FROM allowed_sites WHERE host = ?1", params![host])
        .map_err(|e| format!("Could not remove the site: {e}"))?;
    audit_conn(
        &conn,
        &actor,
        None,
        "playbook",
        "site_removed",
        &format!("Removed {host} from the allowed sites"),
        "settings",
        &host,
    )?;
    load_state_conn(&conn, folder)
}

/* ----------------------------------------------------------- playbooks */

fn parse_steps(raw: &str) -> Vec<PlaybookStep> {
    serde_json::from_str(raw).unwrap_or_default()
}

fn playbook_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Playbook> {
    let raw: String = row.get(3)?;
    Ok(Playbook {
        id: row.get(0)?,
        hand_id: row.get(1)?,
        name: row.get(2)?,
        steps: parse_steps(&raw),
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

pub fn list_playbooks(conn: &Connection) -> Result<Vec<Playbook>, String> {
    let mut stmt = conn
        .prepare("SELECT id, hand_id, name, steps_json, created_at, updated_at FROM playbooks ORDER BY id")
        .map_err(|e| format!("Could not read the playbooks: {e}"))?;
    let rows = stmt
        .query_map([], playbook_from_row)
        .map_err(|e| format!("Could not read the playbooks: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the playbooks: {e}"))
}

pub fn get_playbook(conn: &Connection, id: i64) -> Result<Option<Playbook>, String> {
    conn.query_row(
        "SELECT id, hand_id, name, steps_json, created_at, updated_at FROM playbooks WHERE id = ?1",
        params![id],
        playbook_from_row,
    )
    .optional()
    .map_err(|e| format!("Could not read the playbook: {e}"))
}

fn clean_steps(steps: Vec<PlaybookStep>) -> Result<Vec<PlaybookStep>, String> {
    let mut out = Vec::new();
    for (index, step) in steps.into_iter().enumerate() {
        let title = step.title.trim().to_string();
        if title.is_empty() {
            return Err(format!("Give step {} a short name.", index + 1));
        }
        let kind = step.kind.trim().to_lowercase();
        if !STEP_KINDS.contains(&kind.as_str()) {
            return Err(format!(
                "Step {} has an unknown kind. Use one of: {}.",
                index + 1,
                STEP_KINDS.join(", ")
            ));
        }
        let target = step.target.trim().to_string();
        let value = step.value.trim().to_string();
        match kind.as_str() {
            "open_site" => {
                let host = host_from_url(&target);
                if host.is_none() || !(target.starts_with("http://") || target.starts_with("https://")) {
                    return Err(format!("Step {} needs a full site address that starts with http:// or https://.", index + 1));
                }
            }
            "fill_field" => {
                if target.is_empty() {
                    return Err(format!("Step {} needs the field name to fill.", index + 1));
                }
                if value.is_empty() {
                    return Err(format!("Step {} needs the text to type.", index + 1));
                }
            }
            "click_button" | "read_number" => {
                if target.is_empty() {
                    return Err(format!("Step {} needs a button or number to look for.", index + 1));
                }
            }
            "wait_for" => {
                if target.is_empty() {
                    return Err(format!("Step {} needs the text to wait for.", index + 1));
                }
                if !value.is_empty() {
                    let secs: i64 = value
                        .parse()
                        .map_err(|_| format!("Step {} needs a wait in whole seconds, like 15.", index + 1))?;
                    if !(1..=60).contains(&secs) {
                        return Err(format!("Step {} can wait 1 to 60 seconds.", index + 1));
                    }
                }
            }
            "read_text" => {}
            "write_record" => {
                if target.is_empty() && value.is_empty() {
                    return Err(format!("Step {} needs the record text.", index + 1));
                }
            }
            _ => {}
        }
        out.push(PlaybookStep {
            id: if step.id.trim().is_empty() {
                format!("step-{}", index + 1)
            } else {
                step.id.trim().to_string()
            },
            title,
            kind,
            target,
            value,
            ask_first: step.ask_first,
        });
    }
    if out.is_empty() {
        return Err("Add at least one step to the playbook.".to_string());
    }
    Ok(out)
}

pub fn create_playbook(
    folder: &std::path::Path,
    hand_id: i64,
    name: &str,
    steps: Vec<PlaybookStep>,
) -> Result<CompanyState, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the playbook a name.".to_string());
    }
    if name.chars().count() > 80 {
        return Err("Keep the playbook name to 80 characters or fewer.".to_string());
    }
    let steps = clean_steps(steps)?;
    let conn = open_db(folder)?;
    let hand = get_hand(&conn, hand_id)?.ok_or_else(|| "That hand is not on the team.".to_string())?;
    let now = now_ms();
    let raw = serde_json::to_string(&steps).map_err(|e| format!("Could not save the steps: {e}"))?;
    conn.execute(
        "INSERT INTO playbooks(hand_id, name, steps_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
        params![hand_id, name, raw, now],
    )
    .map_err(|e| format!("Could not save the playbook: {e}"))?;
    let id = conn.last_insert_rowid();
    audit_conn(
        &conn,
        &hand.name,
        Some(hand.id),
        "playbook",
        "playbook_saved",
        &format!("Saved playbook \"{name}\" with {} steps", steps.len()),
        "hand",
        &hand.id.to_string(),
    )?;
    let _ = id;
    load_state_conn(&conn, folder)
}

pub fn update_playbook(
    folder: &std::path::Path,
    id: i64,
    name: &str,
    steps: Vec<PlaybookStep>,
) -> Result<CompanyState, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the playbook a name.".to_string());
    }
    let steps = clean_steps(steps)?;
    let conn = open_db(folder)?;
    let current = get_playbook(&conn, id)?.ok_or_else(|| format!("Playbook {id} does not exist."))?;
    let hand = get_hand(&conn, current.hand_id)?.ok_or_else(|| "That hand is not on the team.".to_string())?;
    let raw = serde_json::to_string(&steps).map_err(|e| format!("Could not save the steps: {e}"))?;
    conn.execute(
        "UPDATE playbooks SET name = ?1, steps_json = ?2, updated_at = ?3 WHERE id = ?4",
        params![name, raw, now_ms(), id],
    )
    .map_err(|e| format!("Could not save the playbook: {e}"))?;
    audit_conn(
        &conn,
        &hand.name,
        Some(hand.id),
        "playbook",
        "playbook_saved",
        &format!("Updated playbook \"{name}\" with {} steps", steps.len()),
        "hand",
        &hand.id.to_string(),
    )?;
    load_state_conn(&conn, folder)
}

pub fn delete_playbook(folder: &std::path::Path, id: i64) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    let current = get_playbook(&conn, id)?.ok_or_else(|| format!("Playbook {id} does not exist."))?;
    let hand = get_hand(&conn, current.hand_id)?.ok_or_else(|| "That hand is not on the team.".to_string())?;
    conn.execute("DELETE FROM playbooks WHERE id = ?1", params![id])
        .map_err(|e| format!("Could not delete the playbook: {e}"))?;
    conn.execute("DELETE FROM job_schedules WHERE playbook_id = ?1", params![id])
        .map_err(|e| format!("Could not remove the playbook schedules: {e}"))?;
    audit_conn(
        &conn,
        &hand.name,
        Some(hand.id),
        "playbook",
        "playbook_deleted",
        &format!("Deleted playbook \"{}\"", current.name),
        "hand",
        &hand.id.to_string(),
    )?;
    load_state_conn(&conn, folder)
}

/* ---------------------------------------------------------------- runs */

fn run_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PlaybookRun> {
    let raw: String = row.get(17)?;
    let steps: Vec<RunStep> = serde_json::from_str(&raw).unwrap_or_default();
    Ok(PlaybookRun {
        id: row.get(0)?,
        playbook_id: row.get(1)?,
        hand_id: row.get(2)?,
        job_id: row.get(3)?,
        playbook_name: row.get(4)?,
        status: row.get(5)?,
        current_step: row.get(6)?,
        total_steps: row.get(7)?,
        current_url: row.get(8)?,
        result: row.get(9)?,
        failed_step: row.get(10)?,
        needs_allow_host: row.get(11)?,
        late: row.get::<_, i64>(12)? != 0,
        trigger: row.get(13)?,
        approval_id: row.get(14)?,
        started_at: row.get(15)?,
        finished_at: row.get(16)?,
        steps,
    })
}

const RUN_COLS: &str = "id, playbook_id, hand_id, job_id, playbook_name, status, current_step, total_steps, current_url, result, failed_step, needs_allow_host, late, trigger_kind, approval_id, started_at, finished_at, steps_json";

pub fn list_runs(conn: &Connection) -> Result<Vec<PlaybookRun>, String> {
    let mut stmt = conn
        .prepare(&format!("SELECT {RUN_COLS} FROM playbook_runs ORDER BY id DESC LIMIT 60"))
        .map_err(|e| format!("Could not read the playbook runs: {e}"))?;
    let rows = stmt
        .query_map([], run_from_row)
        .map_err(|e| format!("Could not read the playbook runs: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the playbook runs: {e}"))
}

pub fn get_run(conn: &Connection, id: i64) -> Result<Option<PlaybookRun>, String> {
    conn.query_row(
        &format!("SELECT {RUN_COLS} FROM playbook_runs WHERE id = ?1"),
        params![id],
        run_from_row,
    )
    .optional()
    .map_err(|e| format!("Could not read the playbook run: {e}"))
}

fn save_run(conn: &Connection, run: &PlaybookRun) -> Result<(), String> {
    let raw = serde_json::to_string(&run.steps).map_err(|e| format!("Could not save the run steps: {e}"))?;
    conn.execute(
        "UPDATE playbook_runs SET status = ?1, current_step = ?2, total_steps = ?3, current_url = ?4,
         result = ?5, failed_step = ?6, needs_allow_host = ?7, late = ?8, approval_id = ?9,
         finished_at = ?10, steps_json = ?11 WHERE id = ?12",
        params![
            run.status,
            run.current_step,
            run.total_steps,
            run.current_url,
            run.result,
            run.failed_step,
            run.needs_allow_host,
            if run.late { 1 } else { 0 },
            run.approval_id,
            run.finished_at,
            raw,
            run.id
        ],
    )
    .map_err(|e| format!("Could not save the playbook run: {e}"))?;
    Ok(())
}

fn action_text(step: &PlaybookStep) -> String {
    match step.kind.as_str() {
        "open_site" => format!("Open {}", step.target),
        "read_text" => "Read the page text".to_string(),
        "fill_field" => format!("Fill \"{}\" with \"{}\"", step.target, step.value),
        "wait_for" => format!("Wait for \"{}\" to show on the page", step.target),
        "click_button" => format!("Click \"{}\"", step.target),
        "read_number" => format!("Read the number from \"{}\"", step.target),
        "write_record" => format!("Write the record: {}", if step.target.is_empty() { &step.value } else { &step.target }),
        other => format!("Run step type {other}"),
    }
}

fn step_host(run: &PlaybookRun, step: &PlaybookStep) -> Option<String> {
    if step.kind == "open_site" {
        host_from_url(&step.target)
    } else if step.kind == "write_record" {
        None
    } else {
        host_from_url(&run.current_url)
    }
}

fn fail_step(
    conn: &Connection,
    run: &mut PlaybookRun,
    index: usize,
    detail: String,
    hand_name: &str,
) -> Result<(), String> {
    run.status = "failed".to_string();
    run.failed_step = format!("{}. {}", index + 1, run.steps[index].title);
    run.result = detail.clone();
    run.finished_at = Some(now_ms());
    if let Some(step) = run.steps.get_mut(index) {
        step.status = "failed".to_string();
        step.detail = detail.clone();
        step.at = now_ms();
    }
    save_run(conn, run)?;
    audit_conn(
        conn,
        hand_name,
        Some(run.hand_id),
        "playbook",
        "run_failed",
        &format!(
            "Playbook \"{}\" stopped at step {} ({}): {}",
            run.playbook_name,
            index + 1,
            run.steps[index].title,
            detail
        ),
        "hand",
        &run.hand_id.to_string(),
    )?;
    Ok(())
}

/// Stop a run at a step and say why in plain words. Used by Discard and by the
/// total time cap.
fn stop_run_at(
    conn: &Connection,
    run: &mut PlaybookRun,
    index: usize,
    reason: &str,
    hand_name: &str,
) -> Result<(), String> {
    let title = run
        .steps
        .get(index)
        .map(|s| s.title.clone())
        .unwrap_or_else(|| "the end".to_string());
    run.status = "stopped".to_string();
    run.result = format!("Stopped at step {} ({}): {reason}.", index + 1, title);
    run.finished_at = Some(now_ms());
    if let Some(step) = run.steps.get_mut(index) {
        if step.status == "running" || step.status == "pending" || step.status == "paused" {
            step.status = "stopped".to_string();
            step.detail = format!("Stopped: {reason}.");
            step.at = now_ms();
        }
    }
    save_run(conn, run)?;
    audit_conn(
        conn,
        hand_name,
        Some(run.hand_id),
        "playbook",
        "run_stopped",
        &format!(
            "Stopped playbook \"{}\" at step {}: {reason}",
            run.playbook_name,
            index + 1
        ),
        "hand",
        &run.hand_id.to_string(),
    )?;
    Ok(())
}

fn execute_run(
    conn: &Connection,
    run: &mut PlaybookRun,
    playbook: &Playbook,
    job_title: &str,
    driver: &mut dyn BrowserDriver,
    approved_step: Option<usize>,
    control: &RunControl,
) -> Result<(), String> {
    let hand_name = get_hand(conn, run.hand_id)?
        .map(|h| h.name)
        .unwrap_or_else(|| "A hand".to_string());
    let steps = playbook.steps.clone();
    let allowed_hosts: Vec<String> = list_allowed_sites(conn)?.into_iter().map(|s| s.host).collect();
    let limit_ms = control.limit_ms.unwrap_or(RUN_TIME_CAP_MS);
    let started = Instant::now();
    let mut index = run.current_step.max(0) as usize;
    while index < steps.len() {
        let step = &steps[index];
        // Discard stops the whole run before the next step starts.
        if control.cancel.load(Ordering::SeqCst) {
            driver.stop();
            stop_run_at(conn, run, index, "you pressed Discard", &hand_name)?;
            control.progress(run.id);
            return Ok(());
        }
        // A hand whose machine is off does no work until it is turned on.
        if crate::machines::is_hand_off(conn, run.hand_id) {
            driver.stop();
            stop_run_at(conn, run, index, "the machine was turned off", &hand_name)?;
            control.progress(run.id);
            return Ok(());
        }
        // The total time cap stops the whole run with a plain message.
        if started.elapsed().as_millis() as i64 >= limit_ms {
            driver.stop();
            let reason = format!("the run passed the {} time limit", plain_duration(limit_ms));
            stop_run_at(conn, run, index, &reason, &hand_name)?;
            control.progress(run.id);
            return Ok(());
        }
        // An ask-first step pauses the run before anything happens.
        if step.ask_first && approved_step != Some(index) {
            let page = if run.current_url.trim().is_empty() {
                step.target.clone()
            } else {
                run.current_url.clone()
            };
            let content = format!(
                "Playbook: {}\nStep {}: {}\nPage: {}\nAction: {}",
                playbook.name,
                index + 1,
                step.title,
                if page.trim().is_empty() { "No page open yet" } else { page.trim() },
                action_text(step)
            );
            let facts = [
                CardFact {
                    label: "Page".to_string(),
                    value: if page.trim().is_empty() { "No page open yet".to_string() } else { page.trim().to_string() },
                },
                CardFact {
                    label: "Action".to_string(),
                    value: action_text(step),
                },
            ];
            let context = CardContext {
                facts: &facts,
                job_id: run.job_id,
                job_title,
                chat_channel: "general",
            };
            let card = request_approval_full_conn(
                conn,
                Some(run.hand_id),
                &hand_name,
                "playbook",
                &format!("Playbook \"{}\": step {} — {}", playbook.name, index + 1, step.title),
                None,
                &content,
                &context,
            )?;
            conn.execute(
                "UPDATE approvals SET playbook_run_id = ?1 WHERE id = ?2",
                params![run.id, card.id],
            )
            .map_err(|e| format!("Could not link the card to the run: {e}"))?;
            run.status = "paused".to_string();
            run.current_step = index as i64;
            run.approval_id = Some(card.id);
            run.result = format!("Waiting for your approval before step {} ({}).", index + 1, step.title);
            if let Some(entry) = run.steps.get_mut(index) {
                entry.status = "paused".to_string();
                entry.detail = "Waiting for your approval.".to_string();
                entry.at = now_ms();
            }
            save_run(conn, run)?;
            audit_conn(
                conn,
                &hand_name,
                Some(run.hand_id),
                "playbook",
                "run_paused",
                &format!(
                    "Paused playbook \"{}\" at step {} ({}): needs your approval",
                    playbook.name,
                    index + 1,
                    step.title
                ),
                "hand",
                &run.hand_id.to_string(),
            )?;
            return Ok(());
        }

        // A site must be on the allowlist before any browser step touches it.
        if let Some(host) = step_host(run, step) {
            if !site_allowed(conn, &host)? {
                run.status = "refused".to_string();
                run.failed_step = format!("{}. {}", index + 1, step.title);
                run.needs_allow_host = Some(host.clone());
                run.result = format!(
                    "Step {} ({}) refused: {host} is not on the allowed sites list. Allow the site, then run again.",
                    index + 1,
                    step.title
                );
                run.finished_at = Some(now_ms());
                if let Some(entry) = run.steps.get_mut(index) {
                    entry.status = "refused".to_string();
                    entry.detail = format!("{host} is not on the allowed sites list.");
                    entry.at = now_ms();
                }
                save_run(conn, run)?;
                audit_conn(
                    conn,
                    &hand_name,
                    Some(run.hand_id),
                    "playbook",
                    "run_refused",
                    &format!(
                        "Refused playbook \"{}\" at step {} ({}): {host} is not on the allowed sites list",
                        playbook.name,
                        index + 1,
                        step.title
                    ),
                    "hand",
                    &run.hand_id.to_string(),
                )?;
                return Ok(());
            }
        }

        // Mark the step as in progress and tell the window, so the Workspace
        // shows the step and the page while it runs.
        run.current_step = index as i64;
        run.result = format!("Step {} ({}): in progress", index + 1, step.title);
        if let Some(entry) = run.steps.get_mut(index) {
            entry.status = "running".to_string();
            entry.detail = "In progress…".to_string();
            entry.url = if step.kind == "open_site" {
                step.target.clone()
            } else {
                run.current_url.clone()
            };
            entry.at = now_ms();
        }
        save_run(conn, run)?;
        control.progress(run.id);

        let result = match step.kind.as_str() {
            "open_site" => match driver.open(&step.target) {
                Ok(url) => match check_navigation_url(&url, &allowed_hosts) {
                    Ok(clean) => {
                        run.current_url = clean.clone();
                        Ok(format!("Opened {clean}"))
                    }
                    Err(error) => Err(format!("The page went somewhere not allowed: {error}")),
                },
                Err(error) => Err(error),
            },
            "read_text" => driver.page_text().map(|text| {
                let clean = text.trim();
                let words: Vec<char> = clean.chars().collect();
                let shown: String = if words.len() > 160 {
                    format!("{}…", words.into_iter().take(160).collect::<String>())
                } else {
                    clean.to_string()
                };
                format!("Read: \"{shown}\"")
            }),
            "fill_field" => driver.fill(&step.target, &step.value).map(|_| format!("Filled \"{}\"", step.target)),
            "click_button" => driver.click(&step.target).map(|_| format!("Clicked \"{}\"", step.target)),
            "wait_for" => {
                let asked: u64 = if step.value.trim().is_empty() {
                    15
                } else {
                    step.value.trim().parse::<u64>().unwrap_or(15).clamp(1, 60)
                };
                let remaining = (limit_ms - started.elapsed().as_millis() as i64).max(0) as u64;
                let timeout_ms = (asked * 1000).min(remaining.max(1));
                driver
                    .wait_for(&step.target, timeout_ms)
                    .map(|_| format!("Saw \"{}\" on the page", step.target))
            }
            "read_number" => driver
                .read_number(&step.target)
                .map(|number| format!("Read {number} from \"{}\"", step.target)),
            "write_record" => {
                if let Some(job_id) = run.job_id {
                    let text = if step.target.is_empty() { &step.value } else { &step.target };
                    let content = format!("Playbook \"{}\": {text}", playbook.name);
                    add_comment_conn(conn, job_id, &hand_name, Some(run.hand_id), &content)?;
                    Ok(format!("Wrote a record on job #{job_id}"))
                } else {
                    Err("Link a job to this run to write a record.".to_string())
                }
            }
            other => Err(format!("Unknown step kind \"{other}\".")),
        };

        match result {
            Ok(detail) => {
                // Every browser step keeps a small screenshot of the frame at
                // that moment in the hand's machine folder.
                let shot = if step.kind != "write_record" {
                    match driver.screenshot() {
                        Ok(bytes) => crate::machines::save_screenshot(conn, run.hand_id, run.id, index, &bytes),
                        Err(_) => None,
                    }
                } else {
                    None
                };
                if let Some(entry) = run.steps.get_mut(index) {
                    entry.status = "done".to_string();
                    entry.detail = detail.clone();
                    entry.url = run.current_url.clone();
                    entry.at = now_ms();
                    if let Some(rel) = shot {
                        entry.screenshot = rel;
                    }
                }
                run.result = detail.clone();
                save_run(conn, run)?;
                audit_conn(
                    conn,
                    &hand_name,
                    Some(run.hand_id),
                    "playbook",
                    "step_done",
                    &format!("Playbook \"{}\" step {} ({}): {}", playbook.name, index + 1, step.title, detail),
                    "hand",
                    &run.hand_id.to_string(),
                )?;
                control.progress(run.id);
            }
            Err(error) => {
                // A driver that aborted a wait because of Discard or the time
                // cap must not look like a failed step.
                if control.cancel.load(Ordering::SeqCst) {
                    driver.stop();
                    stop_run_at(conn, run, index, "you pressed Discard", &hand_name)?;
                    control.progress(run.id);
                    return Ok(());
                }
                if started.elapsed().as_millis() as i64 >= limit_ms {
                    driver.stop();
                    let reason = format!("the run passed the {} time limit", plain_duration(limit_ms));
                    stop_run_at(conn, run, index, &reason, &hand_name)?;
                    control.progress(run.id);
                    return Ok(());
                }
                let plain = format!("Step {} ({}) failed: {error}", index + 1, step.title);
                fail_step(conn, run, index, plain, &hand_name)?;
                control.progress(run.id);
                return Ok(());
            }
        }
        index += 1;
        run.current_step = index as i64;
    }

    if control.cancel.load(Ordering::SeqCst) {
        driver.stop();
        run.status = "stopped".to_string();
        run.result = format!(
            "Stopped after step {}: you pressed Discard.",
            steps.len()
        );
        run.finished_at = Some(now_ms());
        save_run(conn, run)?;
        control.progress(run.id);
        return Ok(());
    }

    run.status = "done".to_string();
    run.current_step = steps.len() as i64;
    run.result = format!("Finished {} of {} steps.", steps.len(), steps.len());
    run.finished_at = Some(now_ms());
    save_run(conn, run)?;
    control.progress(run.id);
    audit_conn(
        conn,
        &hand_name,
        Some(run.hand_id),
        "playbook",
        "run_finished",
        &format!("Finished playbook \"{}\" with {} of {} steps", playbook.name, steps.len(), steps.len()),
        "hand",
        &run.hand_id.to_string(),
    )?;

    Ok(())
}

/// Check every step of a playbook without opening a browser, touching the
/// machine folder, writing a run or changing the board. The owner sees which
/// steps are ready and which one would stop a live run.
pub fn dry_run_playbook(
    folder: &std::path::Path,
    playbook_id: i64,
    job_id: Option<i64>,
) -> Result<DryRunReport, String> {
    let conn = open_db(folder)?;
    let playbook = get_playbook(&conn, playbook_id)?
        .ok_or_else(|| "That playbook does not exist.".to_string())?;
    let hand = get_hand(&conn, playbook.hand_id)?
        .ok_or_else(|| "That hand is not on the team.".to_string())?;
    if crate::machines::is_hand_off(&conn, hand.id) {
        return Err(format!(
            "The machine for {} is off. Turn it on in Machines to dry-run a playbook.",
            hand.name
        ));
    }
    if let Some(id) = job_id {
        get_job(&conn, id)?.ok_or_else(|| format!("Job {id} does not exist."))?;
    }
    let allowed_hosts: Vec<String> = list_allowed_sites(&conn)?.into_iter().map(|s| s.host).collect();
    let mut steps = Vec::new();
    let mut blockers = Vec::new();
    for (index, step) in playbook.steps.iter().enumerate() {
        let mut ready = true;
        let mut note = "Ready to run.".to_string();
        match step.kind.as_str() {
            "open_site" => match host_from_url(&step.target) {
                Some(host) if allowed_hosts.iter().any(|h| h.eq_ignore_ascii_case(&host)) => {}
                Some(host) => {
                    ready = false;
                    note = format!("{host} is not on the allowed sites list. Allow it before a live run.");
                }
                None => {
                    ready = false;
                    note = "The site address is not valid.".to_string();
                }
            },
            "write_record" => {
                if job_id.is_none() {
                    ready = false;
                    note = "Link a job to this run to write a record.".to_string();
                }
            }
            "wait_for" => {
                if !step.value.trim().is_empty() {
                    match step.value.trim().parse::<u64>() {
                        Ok(secs) if (1..=60).contains(&secs) => {}
                        _ => {
                            ready = false;
                            note = "The wait needs a whole number of seconds from 1 to 60.".to_string();
                        }
                    }
                }
            }
            _ => {}
        }
        if !ready {
            blockers.push(format!("step {} ({})", index + 1, step.title));
        }
        steps.push(DryRunStep {
            index: index as i64,
            title: step.title.clone(),
            kind: step.kind.clone(),
            action: action_text(step),
            ready,
            note,
        });
    }
    let ok = blockers.is_empty();
    let summary = if ok {
        format!(
            "Dry run passed: all {} step(s) are ready. No page opened and nothing changed.",
            steps.len()
        )
    } else {
        format!("Dry run blocked at {}. No page opened and nothing changed.", blockers.join(", "))
    };
    Ok(DryRunReport {
        playbook_id: playbook.id,
        playbook_name: playbook.name,
        hand_name: hand.name,
        ok,
        summary,
        steps,
    })
}

/// Start a real run. Browser steps use the given driver; ask-first steps pause
/// and raise a real approval card.
pub fn run_playbook(
    folder: &std::path::Path,
    playbook_id: i64,
    job_id: Option<i64>,
    trigger: &str,
    driver: &mut dyn BrowserDriver,
) -> Result<CompanyState, String> {
    run_playbook_with(
        folder,
        playbook_id,
        job_id,
        trigger,
        driver,
        &RunControl::default(),
    )
}

/// Start a real run with a time cap, a Discard flag and live progress.
pub fn run_playbook_with(
    folder: &std::path::Path,
    playbook_id: i64,
    job_id: Option<i64>,
    trigger: &str,
    driver: &mut dyn BrowserDriver,
    control: &RunControl,
) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    let playbook = get_playbook(&conn, playbook_id)?.ok_or_else(|| "That playbook does not exist.".to_string())?;
    let hand = get_hand(&conn, playbook.hand_id)?.ok_or_else(|| "That hand is not on the team.".to_string())?;
    if crate::machines::is_hand_off(&conn, hand.id) {
        return Err(format!(
            "The machine for {} is off. Turn it on in Machines to run a playbook.",
            hand.name
        ));
    }
    let job_title = match job_id {
        Some(id) => get_job(&conn, id)?
            .ok_or_else(|| format!("Job {id} does not exist."))?
            .title,
        None => String::new(),
    };
    let steps: Vec<RunStep> = playbook
        .steps
        .iter()
        .enumerate()
        .map(|(index, step)| RunStep {
            index: index as i64,
            title: step.title.clone(),
            kind: step.kind.clone(),
            status: "pending".to_string(),
            detail: String::new(),
            url: String::new(),
            at: 0,
            screenshot: String::new(),
        })
        .collect();
    let raw = serde_json::to_string(&steps).map_err(|e| format!("Could not save the run steps: {e}"))?;
    let now = now_ms();
    conn.execute(
        "INSERT INTO playbook_runs(playbook_id, hand_id, job_id, playbook_name, status, current_step, total_steps,
         current_url, result, failed_step, needs_allow_host, late, trigger_kind, approval_id, started_at, finished_at, steps_json)
         VALUES (?1, ?2, ?3, ?4, 'running', 0, ?5, '', '', '', NULL, 0, ?6, NULL, ?7, NULL, ?8)",
        params![playbook.id, playbook.hand_id, job_id, playbook.name, steps.len() as i64, trigger, now, raw],
    )
    .map_err(|e| format!("Could not start the playbook run: {e}"))?;
    let run_id = conn.last_insert_rowid();
    control.announce_start(run_id);
    audit_conn(
        &conn,
        &hand.name,
        Some(hand.id),
        "playbook",
        "run_started",
        &format!(
            "Started playbook \"{}\"{}",
            playbook.name,
            if job_title.is_empty() { String::new() } else { format!(" on job \"{job_title}\"") }
        ),
        "hand",
        &hand.id.to_string(),
    )?;
    let mut run = get_run(&conn, run_id)?.ok_or_else(|| "The playbook run could not be read back.".to_string())?;
    control.progress(run.id);
    execute_run(&conn, &mut run, &playbook, &job_title, driver, None, control)?;
    load_state_conn(&conn, folder)
}

/// Approve a paused playbook card and continue from the exact step. Other card
/// kinds use the normal approval path.
pub fn approve_approval(
    folder: &std::path::Path,
    approval_id: i64,
    actor: &str,
    driver: &mut dyn BrowserDriver,
) -> Result<CompanyState, String> {
    approve_approval_with(folder, approval_id, actor, driver, &RunControl::default())
}

/// Approve a paused card with a time cap, a Discard flag and live progress.
pub fn approve_approval_with(
    folder: &std::path::Path,
    approval_id: i64,
    actor: &str,
    driver: &mut dyn BrowserDriver,
    control: &RunControl,
) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    let approval = get_approval(&conn, approval_id)?.ok_or_else(|| format!("Approval {approval_id} does not exist."))?;
    if approval.kind != "playbook" {
        decide_approval_conn(&conn, approval_id, Decision::Approve, None, actor)?;
        crate::machines::provision_machines(&conn, folder, actor)?;
        return load_state_conn(&conn, folder);
    }
    if approval.status != "pending" {
        return Err(format!("This approval is already {}.", approval.status));
    }
    let run = conn
        .query_row(
            &format!("SELECT {RUN_COLS} FROM playbook_runs WHERE approval_id = ?1 ORDER BY id DESC LIMIT 1"),
            params![approval_id],
            run_from_row,
        )
        .optional()
        .map_err(|e| format!("Could not read the paused run: {e}"))?
        .ok_or_else(|| "The paused run for this card is gone.".to_string())?;
    let playbook = get_playbook(&conn, run.playbook_id)?
        .ok_or_else(|| "The playbook for this card was deleted.".to_string())?;
    let job_title = match run.job_id {
        Some(id) => get_job(&conn, id)?.map(|j| j.title).unwrap_or_default(),
        None => String::new(),
    };
    decide_approval_conn(&conn, approval_id, Decision::Approve, None, actor)?;
    let mut run = run;
    run.status = "running".to_string();
    run.approval_id = None;
    if let Some(step) = run.steps.get_mut(run.current_step.max(0) as usize) {
        step.status = "pending".to_string();
        step.detail = "Approved. The hand continues from this step.".to_string();
    }
    save_run(&conn, &run)?;
    audit_conn(
        &conn,
        actor,
        Some(run.hand_id),
        "playbook",
        "run_approved",
        &format!(
            "Approved playbook \"{}\" at step {}; the hand continues",
            playbook.name,
            run.current_step + 1
        ),
        "hand",
        &run.hand_id.to_string(),
    )?;
    let resume_at = run.current_step.max(0) as usize;
    control.announce_start(run.id);
    control.progress(run.id);
    execute_run(&conn, &mut run, &playbook, &job_title, driver, Some(resume_at), control)?;
    load_state_conn(&conn, folder)
}

/// Stop a run that has no live thread behind it, such as a paused run. A run
/// that is still going is stopped through its Discard flag.
pub fn stop_run(folder: &std::path::Path, run_id: i64, actor: &str) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    let mut run = get_run(&conn, run_id)?.ok_or_else(|| format!("Playbook run {run_id} does not exist."))?;
    if run.status == "running" || run.status == "paused" {
        if let Some(card_id) = run.approval_id {
            let _ = decide_approval_conn(&conn, card_id, Decision::Discard, None, actor);
        }
        let index = run.current_step.max(0) as usize;
        run.approval_id = None;
        stop_run_at(&conn, &mut run, index, "you pressed Discard", actor)?;
    }
    load_state_conn(&conn, folder)
}

/// Discard a paused playbook card. The run stops and says why.
pub fn discard_approval(
    folder: &std::path::Path,
    approval_id: i64,
    actor: &str,
) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    let approval = get_approval(&conn, approval_id)?.ok_or_else(|| format!("Approval {approval_id} does not exist."))?;
    if approval.kind != "playbook" {
        decide_approval_conn(&conn, approval_id, Decision::Discard, None, actor)?;
        return load_state_conn(&conn, folder);
    }
    let mut run = conn
        .query_row(
            &format!("SELECT {RUN_COLS} FROM playbook_runs WHERE approval_id = ?1 ORDER BY id DESC LIMIT 1"),
            params![approval_id],
            run_from_row,
        )
        .optional()
        .map_err(|e| format!("Could not read the paused run: {e}"))?
        .ok_or_else(|| "The paused run for this card is gone.".to_string())?;
    decide_approval_conn(&conn, approval_id, Decision::Discard, None, actor)?;
    run.status = "stopped".to_string();
    run.finished_at = Some(now_ms());
    run.result = format!(
        "Stopped at step {} ({}): you discarded the approval card.",
        run.current_step + 1,
        run.steps.get(run.current_step as usize).map(|s| s.title.clone()).unwrap_or_default()
    );
    if let Some(step) = run.steps.get_mut(run.current_step.max(0) as usize) {
        step.status = "stopped".to_string();
        step.detail = "You discarded the card. The run stopped here.".to_string();
        step.at = now_ms();
    }
    save_run(&conn, &run)?;
    audit_conn(
        &conn,
        actor,
        Some(run.hand_id),
        "playbook",
        "run_stopped",
        &format!(
            "Stopped playbook \"{}\" at step {}: you discarded the approval card",
            run.playbook_name,
            run.current_step + 1
        ),
        "hand",
        &run.hand_id.to_string(),
    )?;
    load_state_conn(&conn, folder)
}

/* ------------------------------------------------------------ schedules */

pub fn schedules_by_job(conn: &Connection) -> Result<HashMap<i64, JobSchedule>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT s.job_id, s.playbook_id, COALESCE(p.name, ''), s.kind, s.every_hours, s.at_time, s.tz_offset_min,
             s.next_run_at, s.last_run_at, s.last_status, s.last_result, s.last_step
             FROM job_schedules s LEFT JOIN playbooks p ON p.id = s.playbook_id",
        )
        .map_err(|e| format!("Could not read the schedules: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(JobSchedule {
                job_id: row.get(0)?,
                playbook_id: row.get(1)?,
                playbook_name: row.get(2)?,
                kind: row.get(3)?,
                every_hours: row.get(4)?,
                at_time: row.get(5)?,
                tz_offset_min: row.get(6)?,
                next_run_at: row.get(7)?,
                last_run_at: row.get(8)?,
                last_status: row.get(9)?,
                last_result: row.get(10)?,
                last_step: row.get(11)?,
            })
        })
        .map_err(|e| format!("Could not read the schedules: {e}"))?;
    let mut map = HashMap::new();
    for schedule in rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| format!("Could not read the schedules: {e}"))? {
        map.insert(schedule.job_id, schedule);
    }
    Ok(map)
}

fn parse_at_time(value: &str) -> Result<(i64, i64), String> {
    let (hour, minute) = value
        .split_once(':')
        .ok_or_else(|| "Use a time like 09:30.".to_string())?;
    let hour: i64 = hour.parse().map_err(|_| "Use a time like 09:30.".to_string())?;
    let minute: i64 = minute.parse().map_err(|_| "Use a time like 09:30.".to_string())?;
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) {
        return Err("Use a time like 09:30.".to_string());
    }
    Ok((hour, minute))
}

/// The next run time for a schedule, in epoch milliseconds.
pub fn next_run_after(kind: &str, every_hours: i64, at_time: &str, tz_offset_min: i64, now: i64) -> Result<i64, String> {
    if kind == "hours" {
        let hours = every_hours.clamp(1, 168);
        return Ok(now + hours * 60 * 60 * 1000);
    }
    if kind != "daily" {
        return Err("Pick every N hours or once a day.".to_string());
    }
    let (hour, minute) = parse_at_time(at_time)?;
    let day = 24 * 60 * 60 * 1000;
    let local_now = now + tz_offset_min * 60 * 1000;
    let local_midnight = local_now - local_now.rem_euclid(day);
    let mut target = local_midnight + (hour * 60 + minute) * 60 * 1000;
    if target <= local_now {
        target += day;
    }
    Ok(target - tz_offset_min * 60 * 1000)
}

pub fn save_job_schedule(
    folder: &std::path::Path,
    job_id: i64,
    playbook_id: i64,
    kind: &str,
    every_hours: i64,
    at_time: &str,
    tz_offset_min: i64,
) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    let job = get_job(&conn, job_id)?.ok_or_else(|| format!("Job {job_id} does not exist."))?;
    let playbook = get_playbook(&conn, playbook_id)?.ok_or_else(|| "Pick a playbook for this job.".to_string())?;
    if playbook.hand_id != job.owner_id {
        return Err("Pick a playbook that belongs to the hand who owns this job.".to_string());
    }
    let kind = kind.trim().to_lowercase();
    if kind != "hours" && kind != "daily" {
        return Err("Pick every N hours or once a day.".to_string());
    }
    if kind == "hours" && !(1..=168).contains(&every_hours) {
        return Err("Run every 1 to 168 hours.".to_string());
    }
    if kind == "daily" {
        parse_at_time(at_time)?;
    }
    let now = now_ms();
    let next = next_run_after(&kind, every_hours, at_time, tz_offset_min, now)?;
    let actor = owner_display_name(folder);
    conn.execute(
        "INSERT INTO job_schedules(job_id, playbook_id, kind, every_hours, at_time, tz_offset_min, next_run_at, last_run_at, last_status, last_result, last_step)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, '', '', '')
         ON CONFLICT(job_id) DO UPDATE SET playbook_id = excluded.playbook_id, kind = excluded.kind,
         every_hours = excluded.every_hours, at_time = excluded.at_time, tz_offset_min = excluded.tz_offset_min,
         next_run_at = excluded.next_run_at, last_run_at = NULL, last_status = '', last_result = '', last_step = ''",
        params![job_id, playbook_id, kind, every_hours.max(1), at_time.trim(), tz_offset_min, next],
    )
    .map_err(|e| format!("Could not save the schedule: {e}"))?;
    let when = if kind == "hours" {
        format!("every {} hours", every_hours.max(1))
    } else {
        format!("every day at {}", at_time.trim())
    };
    audit_conn(
        &conn,
        &actor,
        Some(job.owner_id),
        "playbook",
        "schedule_saved",
        &format!("Set a schedule on job #{}: playbook \"{}\" {}", job_id, playbook.name, when),
        "job",
        &job_id.to_string(),
    )?;
    load_state_conn(&conn, folder)
}

pub fn delete_job_schedule(folder: &std::path::Path, job_id: i64) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    let actor = owner_display_name(folder);
    conn.execute("DELETE FROM job_schedules WHERE job_id = ?1", params![job_id])
        .map_err(|e| format!("Could not remove the schedule: {e}"))?;
    audit_conn(
        &conn,
        &actor,
        None,
        "playbook",
        "schedule_removed",
        &format!("Removed the schedule from job #{job_id}"),
        "job",
        &job_id.to_string(),
    )?;
    load_state_conn(&conn, folder)
}

/// Run every schedule that is due. `catch_up` is true on app open, so a run
/// missed while Roster was closed happens once and is marked late.
pub fn run_due_schedules(
    folder: &std::path::Path,
    now: i64,
    catch_up: bool,
    driver: &mut dyn BrowserDriver,
) -> Result<CompanyState, String> {
    run_due_schedules_controlled(folder, now, catch_up, driver, &RunControl::default())
}

/// Run every due schedule with a time cap, a Discard flag and live progress.
pub fn run_due_schedules_controlled(
    folder: &std::path::Path,
    now: i64,
    catch_up: bool,
    driver: &mut dyn BrowserDriver,
    control: &RunControl,
) -> Result<CompanyState, String> {
    let due: Vec<JobSchedule> = {
        let conn = open_db(folder)?;
        schedules_by_job(&conn)?
            .into_values()
            .filter(|s| s.next_run_at <= now)
            .collect()
    };
    for schedule in due {
        let late = catch_up || now - schedule.next_run_at > LATE_GRACE_MS;
        let trigger = if catch_up { "catchup" } else { "schedule" };
        let run_result = run_playbook_with(
            folder,
            schedule.playbook_id,
            Some(schedule.job_id),
            trigger,
            driver,
            control,
        );
        let conn = open_db(folder)?;
        let latest = conn
            .query_row(
                &format!(
                    "SELECT {RUN_COLS} FROM playbook_runs WHERE playbook_id = ?1 AND job_id = ?2 ORDER BY id DESC LIMIT 1"
                ),
                params![schedule.playbook_id, schedule.job_id],
                run_from_row,
            )
            .optional()
            .map_err(|e| format!("Could not read the scheduled run: {e}"))?;
        if late {
            if let Some(run) = &latest {
                conn.execute("UPDATE playbook_runs SET late = 1 WHERE id = ?1", params![run.id])
                    .map_err(|e| format!("Could not mark the run late: {e}"))?;
            }
        }
        let (status, mut result, failed_step) = match (&run_result, latest) {
            (_, Some(run)) => (run.status, run.result, run.failed_step),
            (Err(error), None) => ("failed".to_string(), error.clone(), String::new()),
            (Ok(_), None) => ("failed".to_string(), "The run produced no record.".to_string(), String::new()),
        };
        if late {
            result = format!("Ran late. {result}");
        }
        let next = next_run_after(&schedule.kind, schedule.every_hours, &schedule.at_time, schedule.tz_offset_min, now)?;
        conn.execute(
            "UPDATE job_schedules SET next_run_at = ?1, last_run_at = ?2, last_status = ?3, last_result = ?4, last_step = ?5 WHERE job_id = ?6",
            params![next, now, status, result, failed_step, schedule.job_id],
        )
        .map_err(|e| format!("Could not save the schedule result: {e}"))?;
        audit_conn(
            &conn,
            &owner_display_name(folder),
            None,
            "playbook",
            "schedule_ran",
            &format!(
                "Schedule on job #{} ran playbook \"{}\"{}: {}",
                schedule.job_id,
                schedule.playbook_name,
                if late { " late" } else { "" },
                result
            ),
            "job",
            &schedule.job_id.to_string(),
        )?;
        if let Some(job_id) = Some(schedule.job_id) {
            let _ = add_comment_conn(
                &conn,
                job_id,
                "Schedule",
                None,
                &format!(
                    "Scheduled playbook \"{}\" ran{}: {}",
                    schedule.playbook_name,
                    if late { " late" } else { "" },
                    result
                ),
            );
        }
    }
    let conn = open_db(folder)?;
    load_state_conn(&conn, folder)
}
