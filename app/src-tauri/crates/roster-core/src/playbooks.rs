//! A hand's own workspace: playbooks, real step runs, the site allowlist and
//! repeating schedules. A run never claims a step worked unless the driver
//! returned success, and every run, pause, approval, refusal and result goes on
//! the Audit page.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};

use crate::db::{
    add_comment_conn, audit_conn, decide_approval_conn, get_approval, get_hand, get_job, load_state_conn,
    now_ms, open_db, owner_display_name, request_approval_full_conn, CardContext, Decision,
};
use crate::models::{
    AllowedSite, CardFact, CompanyState, JobSchedule, Playbook, PlaybookRun, PlaybookStep, RunStep,
};

pub const STEP_KINDS: [&str; 5] = ["open_site", "fill_field", "click_button", "read_number", "write_record"];
pub const BROWSER_OFF: &str =
    "No browser surface is connected. Turn on the embedded web view feature to run browser steps.";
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

/// The real browser surface behind the feature flag. Tests use a local driver;
/// the app ships with `NoBrowserDriver` so a browser step fails honestly until
/// the embedded web view is switched on.
pub trait BrowserDriver {
    fn open(&mut self, url: &str) -> Result<String, String>;
    fn fill(&mut self, field: &str, value: &str) -> Result<(), String>;
    fn click(&mut self, label: &str) -> Result<(), String>;
    fn read_number(&mut self, what: &str) -> Result<String, String>;
}

#[derive(Default)]
pub struct NoBrowserDriver;

impl BrowserDriver for NoBrowserDriver {
    fn open(&mut self, _url: &str) -> Result<String, String> {
        Err(BROWSER_OFF.to_string())
    }
    fn fill(&mut self, _field: &str, _value: &str) -> Result<(), String> {
        Err(BROWSER_OFF.to_string())
    }
    fn click(&mut self, _label: &str) -> Result<(), String> {
        Err(BROWSER_OFF.to_string())
    }
    fn read_number(&mut self, _what: &str) -> Result<String, String> {
        Err(BROWSER_OFF.to_string())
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
        "fill_field" => format!("Fill \"{}\" with \"{}\"", step.target, step.value),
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

fn execute_run(
    conn: &Connection,
    run: &mut PlaybookRun,
    playbook: &Playbook,
    job_title: &str,
    driver: &mut dyn BrowserDriver,
    approved_step: Option<usize>,
) -> Result<(), String> {
    let hand_name = get_hand(conn, run.hand_id)?
        .map(|h| h.name)
        .unwrap_or_else(|| "A hand".to_string());
    let steps = playbook.steps.clone();
    let mut index = run.current_step.max(0) as usize;
    while index < steps.len() {
        let step = &steps[index];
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

        let result = match step.kind.as_str() {
            "open_site" => driver.open(&step.target).map(|url| {
                run.current_url = url.clone();
                format!("Opened {url}")
            }),
            "fill_field" => driver.fill(&step.target, &step.value).map(|_| format!("Filled \"{}\"", step.target)),
            "click_button" => driver.click(&step.target).map(|_| format!("Clicked \"{}\"", step.target)),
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
                if let Some(entry) = run.steps.get_mut(index) {
                    entry.status = "done".to_string();
                    entry.detail = detail.clone();
                    entry.at = now_ms();
                }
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
            }
            Err(error) => {
                let plain = format!("Step {} ({}) failed: {error}", index + 1, step.title);
                fail_step(conn, run, index, plain, &hand_name)?;
                return Ok(());
            }
        }
        index += 1;
        run.current_step = index as i64;
    }

    run.status = "done".to_string();
    run.current_step = steps.len() as i64;
    run.result = format!("Finished {} of {} steps.", steps.len(), steps.len());
    run.finished_at = Some(now_ms());
    save_run(conn, run)?;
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

/// Start a real run. Browser steps fail with a plain message unless a driver
/// is connected; ask-first steps pause and raise a real approval card.
pub fn run_playbook(
    folder: &std::path::Path,
    playbook_id: i64,
    job_id: Option<i64>,
    trigger: &str,
    driver: &mut dyn BrowserDriver,
) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    let playbook = get_playbook(&conn, playbook_id)?.ok_or_else(|| "That playbook does not exist.".to_string())?;
    let hand = get_hand(&conn, playbook.hand_id)?.ok_or_else(|| "That hand is not on the team.".to_string())?;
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
            at: 0,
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
    execute_run(&conn, &mut run, &playbook, &job_title, driver, None)?;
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
    let conn = open_db(folder)?;
    let approval = get_approval(&conn, approval_id)?.ok_or_else(|| format!("Approval {approval_id} does not exist."))?;
    if approval.kind != "playbook" {
        decide_approval_conn(&conn, approval_id, Decision::Approve, None, actor)?;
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
    execute_run(&conn, &mut run, &playbook, &job_title, driver, Some(resume_at))?;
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
        let run_result = run_playbook(folder, schedule.playbook_id, Some(schedule.job_id), trigger, driver);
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
