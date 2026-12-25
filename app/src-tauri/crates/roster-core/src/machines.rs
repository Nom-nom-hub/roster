//! One machine per hand: a real folder on disk under `<company folder>/machines`
//! plus its on/off switch. Every number on a machine card is read from disk.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};

use crate::db::{audit_conn, get_hand, list_hands, load_state_conn, open_db};
use crate::models::{CompanyState, JobFile, MachineFile, MachineInspect, MachineView};

pub const SCREENSHOT_LIMIT: usize = 20;

pub fn ensure_tables(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS machines (
            hand_id INTEGER PRIMARY KEY,
            folder TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1
        );
        CREATE TABLE IF NOT EXISTS job_files (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            job_id INTEGER NOT NULL,
            hand_id INTEGER NOT NULL,
            hand_name TEXT NOT NULL,
            name TEXT NOT NULL,
            size INTEGER NOT NULL,
            full_path TEXT NOT NULL,
            action TEXT NOT NULL DEFAULT 'wrote',
            created_at INTEGER NOT NULL,
            UNIQUE(job_id, name)
        );
        "#,
    )
    .map_err(|e| format!("Could not prepare the machines table: {e}"))?;
    migrate_machine_folders(conn)
}

fn copy_dir_all(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("Could not create {}: {e}", to.display()))?;
    for entry in fs::read_dir(from).map_err(|e| format!("Could not read {}: {e}", from.display()))? {
        let entry = entry.map_err(|e| format!("Could not read {}: {e}", from.display()))?;
        let path = entry.path();
        let dest = to.join(entry.file_name());
        let kind = entry.file_type().map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        if kind.is_dir() {
            copy_dir_all(&path, &dest)?;
        } else if kind.is_file() {
            fs::copy(&path, &dest).map_err(|e| format!("Could not copy {}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// Move hand folders from the old `<company>/machines/<company>/<hand>` layout
/// to one workspace per hand at `<company>/hands/<hand-slug>`.
fn migrate_machine_folders(conn: &Connection) -> Result<(), String> {
    let Some(folder) = folder_from_conn(conn) else {
        return Ok(());
    };
    let mut stmt = match conn.prepare(
        "SELECT m.hand_id, m.folder, h.name FROM machines m JOIN hands h ON h.id = m.hand_id",
    ) {
        Ok(stmt) => stmt,
        Err(_) => return Ok(()),
    };
    let rows: Vec<(i64, String, String)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .map_err(|e| format!("Could not read the machines: {e}"))?
        .filter_map(|r| r.ok())
        .collect();
    drop(stmt);
    for (hand_id, old_rel, hand_name) in rows {
        let new_rel = format!("hands/{}", slugify(&hand_name));
        if old_rel == new_rel {
            continue;
        }
        let old_dir = if old_rel.starts_with("machines/") || old_rel.starts_with("hands/") {
            folder.join(&old_rel)
        } else {
            folder.join("machines").join(&old_rel)
        };
        let new_dir = folder.join(&new_rel);
        if old_dir.is_dir() && !new_dir.exists() {
            if let Some(parent) = new_dir.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::rename(&old_dir, &new_dir).is_err() {
                copy_dir_all(&old_dir, &new_dir)?;
                let _ = fs::remove_dir_all(&old_dir);
            }
        } else if !new_dir.is_dir() {
            let _ = fs::create_dir_all(&new_dir);
        }
        conn.execute(
            "UPDATE machines SET folder = ?1 WHERE hand_id = ?2",
            params![new_rel, hand_id],
        )
        .map_err(|e| format!("Could not move the hand folder: {e}"))?;
    }
    Ok(())
}

pub fn slugify(name: &str) -> String {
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
        "hand".to_string()
    } else {
        slug
    }
}

fn meta(conn: &Connection, key: &str) -> String {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", params![key], |row| row.get(0))
        .optional()
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn company_name(conn: &Connection) -> String {
    let name = meta(conn, "name");
    if name.trim().is_empty() {
        "company".to_string()
    } else {
        name
    }
}

fn hand_rel(_conn: &Connection, hand_name: &str) -> String {
    format!("hands/{}", slugify(hand_name))
}

fn hand_dir(folder: &Path, rel: &str) -> PathBuf {
    let mut path = folder.to_path_buf();
    for part in rel.split('/') {
        if !part.is_empty() {
            path = path.join(part);
        }
    }
    path
}

/// Strip Windows verbatim prefixes (`\\?\C:\...`) so paths shown to the owner
/// and written to job lines are the normal paths Explorer understands.
pub fn plain_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            if rest.as_bytes().get(1) == Some(&b':') {
                return PathBuf::from(rest);
            }
        }
    }
    path.to_path_buf()
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

struct Row {
    folder: String,
    enabled: bool,
}

fn machine_row(conn: &Connection, hand_id: i64) -> Result<Option<Row>, String> {
    conn.query_row(
        "SELECT folder, enabled FROM machines WHERE hand_id = ?1",
        params![hand_id],
        |row| {
            Ok(Row {
                folder: row.get(0)?,
                enabled: row.get::<_, i64>(1)? != 0,
            })
        },
    )
    .optional()
    .map_err(|e| format!("Could not read the machine: {e}"))
}

pub fn is_hand_off(conn: &Connection, hand_id: i64) -> bool {
    matches!(machine_row(conn, hand_id), Ok(Some(row)) if !row.enabled)
}

/// The hand's real machine folder on disk, its folder label and its on/off state.
pub fn machine_root_info(conn: &Connection, hand_id: i64) -> Result<(PathBuf, String, bool), String> {
    let row = machine_row(conn, hand_id)?
        .ok_or_else(|| "This hand has no machine yet. Ask the owner to create it in Machines.".to_string())?;
    let folder = folder_from_conn(conn).ok_or_else(|| "Could not find the company folder.".to_string())?;
    let dir = hand_dir(&folder, &row.folder);
    Ok((dir, row.folder, row.enabled))
}

pub fn folder_label(conn: &Connection, hand_id: i64) -> Result<String, String> {
    Ok(machine_row(conn, hand_id)?
        .map(|r| r.folder)
        .unwrap_or_else(|| format!("hands/hand-{hand_id}")))
}

pub fn list_files_public(dir: &Path, base: &Path, out: &mut Vec<MachineFile>) -> Result<(), String> {
    list_files(dir, base, out)
}

/// Absolute path for a file inside the hand folder, refusing any escape.
pub fn machine_file_path(conn: &Connection, hand_id: i64, rel: &str) -> Result<String, String> {
    let (dir, _, _) = machine_root_info(conn, hand_id)?;
    let clean = rel.trim().trim_start_matches('/');
    if clean.split('/').any(|p| p == "..") {
        return Err("Path refused.".to_string());
    }
    Ok(dir.join(clean.replace('/', std::path::MAIN_SEPARATOR_STR)).to_string_lossy().to_string())
}

/// The job a hand is working on right now: doing first, then waiting, then open.
pub fn active_job_id(conn: &Connection, hand_id: i64) -> Result<Option<i64>, String> {
    conn.query_row(
        "SELECT id FROM jobs WHERE owner_id = ?1 AND archived = 0 AND status IN ('doing', 'waiting', 'open')
         ORDER BY CASE status WHEN 'doing' THEN 0 WHEN 'waiting' THEN 1 ELSE 2 END, updated_at DESC, id DESC LIMIT 1",
        params![hand_id],
        |row| row.get::<_, i64>(0),
    )
    .optional()
    .map_err(|e| format!("Could not read the job for this file: {e}"))
}

/// Save or refresh one real file line on the job the hand is working on.
pub fn record_job_file(
    conn: &Connection,
    hand: &crate::models::Hand,
    rel: &str,
    full_path: &str,
    size: i64,
    action: &str,
) -> Result<(), String> {
    let Some(job_id) = active_job_id(conn, hand.id)? else {
        return Ok(());
    };
    let name = rel.trim().replace('\\', "/");
    conn.execute(
        "INSERT INTO job_files(job_id, hand_id, hand_name, name, size, full_path, action, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(job_id, name) DO UPDATE SET
           hand_id = excluded.hand_id, hand_name = excluded.hand_name, size = excluded.size,
           full_path = excluded.full_path, action = excluded.action, created_at = excluded.created_at",
        params![job_id, hand.id, hand.name, name, size, full_path, action, now_ms()],
    )
    .map_err(|e| format!("Could not save the file line for the job: {e}"))?;
    Ok(())
}

/// Every real file recorded for one job, oldest first.
pub fn files_for_job(conn: &Connection, job_id: i64) -> Result<Vec<JobFile>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, job_id, hand_id, hand_name, name, size, full_path, action, created_at
             FROM job_files WHERE job_id = ?1 ORDER BY created_at, id",
        )
        .map_err(|e| format!("Could not read the job files: {e}"))?;
    let rows = stmt
        .query_map(params![job_id], |row| {
            Ok(JobFile {
                id: row.get(0)?,
                job_id: row.get(1)?,
                hand_id: row.get(2)?,
                hand_name: row.get(3)?,
                name: row.get(4)?,
                size: row.get(5)?,
                full_path: row.get(6)?,
                action: row.get(7)?,
                created_at: row.get(8)?,
            })
        })
        .map_err(|e| format!("Could not read the job files: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the job files: {e}"))
}

/// Validate that a file is really inside one hand's workspace and return its
/// real full path. Used when the owner clicks a file line.
pub fn resolve_hand_file(conn: &Connection, hand_id: i64, path: &str) -> Result<String, String> {
    let (root, rel, _) = machine_root_info(conn, hand_id)?;
    let canonical_root = root
        .canonicalize()
        .map_err(|e| format!("Could not read the hand folder {rel}: {e}"))?;
    let raw = Path::new(path.trim());
    let resolved = if raw.is_absolute() {
        raw.canonicalize()
            .map_err(|_| format!("The file {path} is missing from the hand folder {rel}."))?
    } else {
        crate::machine_tools::safe_path(&root, path)?
    };
    if !resolved.starts_with(&canonical_root) {
        return Err(format!("Path refused: {path} is outside the hand folder {rel}."));
    }
    if !resolved.is_file() {
        return Err(format!("The file {path} is missing from the hand folder {rel}."));
    }
    Ok(plain_path(&resolved).to_string_lossy().to_string())
}

/// Newest screenshot in a hand's workspace: (relative, full path, size).
pub fn latest_screenshot_file(conn: &Connection, hand_id: i64) -> Result<Option<(String, String, i64)>, String> {
    let (dir, _, _) = machine_root_info(conn, hand_id)?;
    let Some(rel) = latest_screenshot_path(&dir) else {
        return Ok(None);
    };
    let full = dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    let size = fs::metadata(&full).map(|m| m.len() as i64).unwrap_or(0);
    Ok(Some((rel, full.to_string_lossy().to_string(), size)))
}

pub fn folder_from_conn(conn: &Connection) -> Option<PathBuf> {
    let mut stmt = conn.prepare("PRAGMA database_list").ok()?;
    let files: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(2))
        .ok()?
        .filter_map(|r| r.ok())
        .filter(|f| !f.trim().is_empty())
        .collect();
    let file = files.into_iter().next()?;
    Path::new(&file).parent().map(|p| p.to_path_buf())
}

/// Read the real numbers of a folder: file count and bytes used.
fn folder_metrics(dir: &Path) -> Result<(i64, i64), String> {
    let mut files = 0i64;
    let mut bytes = 0i64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let entries = fs::read_dir(&current)
            .map_err(|e| format!("Could not read the machine folder {}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("Could not read the machine folder {}: {e}", dir.display()))?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|e| format!("Could not read the machine folder {}: {e}", dir.display()))?;
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file() {
                files += 1;
                bytes += entry.metadata().map(|m| m.len() as i64).unwrap_or(0);
            }
        }
    }
    Ok((files, bytes))
}

fn active_run_line(conn: &Connection, hand_id: i64) -> Option<String> {
    let mut stmt = conn
        .prepare(
            "SELECT status, playbook_name, current_step, total_steps FROM playbook_runs
             WHERE hand_id = ?1 AND status IN ('running', 'paused') ORDER BY id DESC LIMIT 1",
        )
        .ok()?;
    let row = stmt
        .query_row(params![hand_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .optional()
        .ok()??;
    let (status, name, current, total) = row;
    if status == "running" {
        Some(format!(
            "Running step {} of {} in playbook \"{}\"",
            (current + 1).min(total.max(1)),
            total,
            name
        ))
    } else {
        Some(format!("Paused at step {} of {} in playbook \"{}\"", (current + 1).min(total.max(1)), total, name))
    }
}

fn view_for(conn: &Connection, folder: &Path, hand: &crate::models::Hand) -> Result<MachineView, String> {
    let row = machine_row(conn, hand.id)?;
    let Some(row) = row else {
        let rel = hand_rel(conn, &hand.name);
        let path = hand_dir(folder, &rel);
        return Ok(MachineView {
            hand_id: hand.id,
            hand_name: hand.name.clone(),
            folder_name: rel,
            path: path.to_string_lossy().to_string(),
            has_machine: false,
            exists: false,
            enabled: false,
            files: 0,
            bytes: 0,
            browser_state: "No machine yet".to_string(),
            error: None,
            file_list: Vec::new(),
            latest_screenshot: None,
        });
    };
    let dir = hand_dir(folder, &row.folder);
    let mut view = MachineView {
        hand_id: hand.id,
        hand_name: hand.name.clone(),
        folder_name: row.folder.clone(),
        path: dir.to_string_lossy().to_string(),
        has_machine: true,
        exists: false,
        enabled: row.enabled,
        files: 0,
        bytes: 0,
        browser_state: if row.enabled { "Idle".to_string() } else { "Off".to_string() },
        error: None,
        file_list: Vec::new(),
        latest_screenshot: None,
    };
    if dir.is_dir() {
        match folder_metrics(&dir) {
            Ok((files, bytes)) => {
                view.exists = true;
                view.files = files;
                view.bytes = bytes;
                let mut list = Vec::new();
                if list_files(&dir, &dir, &mut list).is_ok() {
                    list.sort_by(|a, b| a.name.cmp(&b.name));
                    list.truncate(80);
                    view.file_list = list;
                }
                view.latest_screenshot = latest_screenshot_path(&dir);
            }
            Err(error) => {
                view.error = Some(error);
            }
        }
    } else {
        view.error = Some(format!(
            "The folder {} was deleted outside Roster.",
            row.folder
        ));
    }
    if row.enabled && view.exists {
        if let Some(line) = active_run_line(conn, hand.id) {
            view.browser_state = line;
        }
    }
    Ok(view)
}

/// Newest file in the hand's screenshots folder, relative to the machine root.
fn latest_screenshot_path(dir: &Path) -> Option<String> {
    let shots = dir.join("screenshots");
    let entries = fs::read_dir(&shots).ok()?;
    let mut best: Option<(SystemTime, String)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let modified = entry.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
        let name = entry.file_name().to_string_lossy().to_string();
        let rel = format!("screenshots/{name}");
        let better = match &best {
            None => true,
            Some((best_time, best_rel)) => modified > *best_time || (modified == *best_time && rel > *best_rel),
        };
        if better {
            best = Some((modified, rel));
        }
    }
    best.map(|(_, rel)| rel)
}

pub fn list_machine_views(conn: &Connection, folder: &Path) -> Result<Vec<MachineView>, String> {
    let hands = list_hands(conn)?;
    let mut out = Vec::new();
    for hand in &hands {
        out.push(view_for(conn, folder, hand)?);
    }
    Ok(out)
}

fn create_dir(dir: &Path, rel: &str) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("Could not create the machine folder {rel}: {e}"))
}

fn ensure_machine_conn(
    conn: &Connection,
    folder: &Path,
    hand_id: i64,
    actor: &str,
    only_if_missing: bool,
) -> Result<(), String> {
    let hand = get_hand(conn, hand_id)?.ok_or_else(|| "That hand is not on the team.".to_string())?;
    let existing = machine_row(conn, hand_id)?;
    match existing {
        None => {
            let rel = hand_rel(conn, &hand.name);
            let dir = hand_dir(folder, &rel);
            create_dir(&dir, &rel)?;
            conn.execute(
                "INSERT INTO machines(hand_id, folder, created_at, enabled) VALUES (?1, ?2, ?3, 1)",
                params![hand_id, rel, now_ms()],
            )
            .map_err(|e| format!("Could not save the machine: {e}"))?;
            audit_conn(
                conn,
                actor,
                Some(hand_id),
                "machine",
                "created",
                &format!("Created the machine folder {rel} for {}", hand.name),
                "hand",
                &hand_id.to_string(),
            )?;
        }
        Some(row) => {
            if only_if_missing {
                return Ok(());
            }
            let dir = hand_dir(folder, &row.folder);
            if !dir.is_dir() {
                create_dir(&dir, &row.folder)?;
                audit_conn(
                    conn,
                    actor,
                    Some(hand_id),
                    "machine",
                    "recreated",
                    &format!("Recreated the machine folder {} for {}", row.folder, hand.name),
                    "hand",
                    &hand_id.to_string(),
                )?;
            }
        }
    }
    Ok(())
}

/// Create a machine folder and row for every hand that has no machine yet.
pub fn provision_machines(conn: &Connection, folder: &Path, actor: &str) -> Result<(), String> {
    for hand in list_hands(conn)? {
        if machine_row(conn, hand.id)?.is_none() {
            ensure_machine_conn(conn, folder, hand.id, actor, true)?;
        }
    }
    Ok(())
}

/* ----------------------------------------------------------- machine actions */

/// Create the machine if it is missing, or recreate its folder if it was deleted.
pub fn ensure_machine(folder: &Path, hand_id: i64, actor: &str) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    ensure_tables(&conn)?;
    ensure_machine_conn(&conn, folder, hand_id, actor, false)?;
    load_state_conn(&conn, folder)
}

/// Clear the hand's machine folder and its run history for that machine.
pub fn reset_machine(folder: &Path, hand_id: i64, actor: &str) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    ensure_tables(&conn)?;
    let hand = get_hand(&conn, hand_id)?.ok_or_else(|| "That hand is not on the team.".to_string())?;
    let row = machine_row(&conn, hand_id)?;
    if let Some(row) = &row {
        let dir = hand_dir(folder, &row.folder);
        if dir.is_dir() {
            let entries = fs::read_dir(&dir)
                .map_err(|e| format!("Could not read the machine folder {}: {e}", row.folder))?;
            for entry in entries {
                let entry = entry.map_err(|e| format!("Could not clear the machine folder {}: {e}", row.folder))?;
                let path = entry.path();
                let result = if path.is_dir() {
                    fs::remove_dir_all(&path)
                } else {
                    fs::remove_file(&path)
                };
                result.map_err(|e| format!("Could not clear {}: {e}", path.display()))?;
            }
        }
        create_dir(&dir, &row.folder)?;
    }
    conn.execute("DELETE FROM playbook_runs WHERE hand_id = ?1", params![hand_id])
        .map_err(|e| format!("Could not clear the run history: {e}"))?;
    conn.execute("DELETE FROM approvals WHERE kind = 'playbook' AND hand_id = ?1 AND status = 'pending'", params![hand_id])
        .map_err(|e| format!("Could not clear the paused cards: {e}"))?;
    let label = row.map(|r| r.folder).unwrap_or_else(|| hand_rel(&conn, &hand.name));
    audit_conn(
        &conn,
        actor,
        Some(hand_id),
        "machine",
        "reset",
        &format!("Reset the machine {label}: cleared its folder and run history for {}", hand.name),
        "hand",
        &hand_id.to_string(),
    )?;
    load_state_conn(&conn, folder)
}

fn stop_hand_runs(conn: &Connection, hand_id: i64, reason: &str) -> Result<(), String> {
    let mut stmt = conn
        .prepare("SELECT id, current_step, steps_json FROM playbook_runs WHERE hand_id = ?1 AND status IN ('running', 'paused')")
        .map_err(|e| format!("Could not read the runs: {e}"))?;
    let rows: Vec<(i64, i64, String)> = stmt
        .query_map(params![hand_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .map_err(|e| format!("Could not read the runs: {e}"))?
        .filter_map(|r| r.ok())
        .collect();
    for (id, current, steps_json) in rows {
        let mut steps: Vec<crate::models::RunStep> = serde_json::from_str(&steps_json).unwrap_or_default();
        let index = current.max(0) as usize;
        if let Some(step) = steps.get_mut(index) {
            if step.status == "running" || step.status == "pending" || step.status == "paused" {
                step.status = "stopped".to_string();
                step.detail = format!("Stopped: {reason}.");
                step.at = now_ms();
            }
        }
        let raw = serde_json::to_string(&steps).unwrap_or_else(|_| "[]".to_string());
        conn.execute(
            "UPDATE playbook_runs SET status = 'stopped', result = ?1, finished_at = ?2, steps_json = ?3, approval_id = NULL WHERE id = ?4",
            params![format!("Stopped: {reason}."), now_ms(), raw, id],
        )
        .map_err(|e| format!("Could not stop the run: {e}"))?;
    }
    conn.execute(
        "UPDATE approvals SET status = 'discarded', decided_at = ?1, decided_by = 'Roster'
         WHERE kind = 'playbook' AND hand_id = ?2 AND status = 'pending'",
        params![now_ms(), hand_id],
    )
    .map_err(|e| format!("Could not close the paused card: {e}"))?;
    Ok(())
}

/// Turn a hand's machine on or off. Switching it off stops any running playbook.
pub fn set_machine_enabled(folder: &Path, hand_id: i64, enabled: bool, actor: &str) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    ensure_tables(&conn)?;
    let hand = get_hand(&conn, hand_id)?.ok_or_else(|| "That hand is not on the team.".to_string())?;
    let row = machine_row(&conn, hand_id)?;
    let label = match &row {
        Some(r) => r.folder.clone(),
        None => {
            ensure_machine_conn(&conn, folder, hand_id, actor, false)?;
            machine_row(&conn, hand_id)?.map(|r| r.folder).unwrap_or_else(|| hand_rel(&conn, &hand.name))
        }
    };
    conn.execute(
        "UPDATE machines SET enabled = ?1 WHERE hand_id = ?2",
        params![if enabled { 1 } else { 0 }, hand_id],
    )
    .map_err(|e| format!("Could not switch the machine: {e}"))?;
    if !enabled {
        stop_hand_runs(&conn, hand_id, &format!("the machine for {} was turned off", hand.name))?;
    }
    audit_conn(
        &conn,
        actor,
        Some(hand_id),
        "machine",
        if enabled { "switched_on" } else { "switched_off" },
        &format!(
            "Turned {} the machine {label} for {}",
            if enabled { "on" } else { "off" },
            hand.name
        ),
        "hand",
        &hand_id.to_string(),
    )?;
    load_state_conn(&conn, folder)
}

fn list_files(dir: &Path, base: &Path, out: &mut Vec<MachineFile>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("Could not read the machine folder: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Could not read the machine folder: {e}"))?;
        let path = entry.path();
        let kind = entry.file_type().map_err(|e| format!("Could not read the machine folder: {e}"))?;
        if kind.is_dir() {
            list_files(&path, base, out)?;
        } else if kind.is_file() {
            let rel = path
                .strip_prefix(base)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| entry.file_name().to_string_lossy().to_string());
            let metadata = entry.metadata().ok();
            out.push(MachineFile {
                name: rel,
                size: metadata.as_ref().map(|m| m.len() as i64).unwrap_or(0),
                modified_at: metadata
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0),
            });
        }
    }
    Ok(())
}

/// Everything the Inspect panel shows: files with sizes and change times, and
/// the hand's last runs.
pub fn inspect_machine(folder: &Path, hand_id: i64) -> Result<MachineInspect, String> {
    let conn = open_db(folder)?;
    ensure_tables(&conn)?;
    let hand = get_hand(&conn, hand_id)?.ok_or_else(|| "That hand is not on the team.".to_string())?;
    let machine = view_for(&conn, folder, &hand)?;
    let mut files = Vec::new();
    if machine.exists {
        let dir = PathBuf::from(&machine.path);
        list_files(&dir, &dir, &mut files)?;
        files.sort_by(|a, b| a.name.cmp(&b.name));
    }
    let runs = crate::playbooks::list_runs(&conn)?
        .into_iter()
        .filter(|r| r.hand_id == hand_id)
        .take(10)
        .collect();
    Ok(MachineInspect { machine, files, runs })
}

/* ------------------------------------------------------------- screenshots */

fn prune_screenshots(dir: &Path) -> Result<(), String> {
    let mut items: Vec<(String, SystemTime)> = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let modified = entry.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
                items.push((path.to_string_lossy().to_string(), modified));
            }
        }
    }
    if items.len() <= SCREENSHOT_LIMIT {
        return Ok(());
    }
    items.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let remove_count = items.len() - SCREENSHOT_LIMIT;
    for (path, _) in items.into_iter().take(remove_count) {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

/// Save a screenshot from a chat page read in the hand's machine folder.
pub fn save_page_screenshot(conn: &Connection, hand_id: i64, bytes: &[u8]) -> Result<String, String> {
    if bytes.is_empty() {
        return Err("the browser returned an empty screenshot".to_string());
    }
    let folder = folder_from_conn(conn).ok_or_else(|| "Could not find the company folder.".to_string())?;
    let row = machine_row(conn, hand_id)?.ok_or_else(|| "This hand has no machine yet.".to_string())?;
    let dir = hand_dir(&folder, &row.folder).join("screenshots");
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create the screenshots folder: {e}"))?;
    let mut name = format!("page-{}.jpg", now_ms());
    let mut n = 1;
    while dir.join(&name).exists() {
        name = format!("page-{}-{n}.jpg", now_ms());
        n += 1;
    }
    fs::write(dir.join(&name), bytes).map_err(|e| format!("Could not save the screenshot: {e}"))?;
    let _ = prune_screenshots(&dir);
    Ok(format!("screenshots/{name}"))
}

/// Save one step screenshot in the hand's machine folder and keep only the
/// newest 20 per hand. Returns the relative path stored on the run step.
pub fn save_screenshot(
    conn: &Connection,
    hand_id: i64,
    run_id: i64,
    step_index: usize,
    bytes: &[u8],
) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let folder = folder_from_conn(conn)?;
    let row = machine_row(conn, hand_id).ok()??;
    let dir = hand_dir(&folder, &row.folder).join("screenshots");
    fs::create_dir_all(&dir).ok()?;
    let name = format!("run-{run_id}-step-{}.jpg", step_index + 1);
    fs::write(dir.join(&name), bytes).ok()?;
    let _ = prune_screenshots(&dir);
    Some(format!("screenshots/{name}"))
}

/// Read one screenshot back as a data URL for the step list.
pub fn read_screenshot(folder: &Path, hand_id: i64, rel: &str) -> Result<String, String> {
    if rel.contains("..") || rel.starts_with('/') || rel.starts_with('\\') {
        return Err("That screenshot path is not allowed.".to_string());
    }
    let conn = open_db(folder)?;
    ensure_tables(&conn)?;
    let row = machine_row(&conn, hand_id)?.ok_or_else(|| "This hand has no machine yet.".to_string())?;
    let path = hand_dir(folder, &row.folder).join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    if !path.is_file() {
        return Err("That screenshot is no longer in the machine folder.".to_string());
    }
    let bytes = fs::read(&path).map_err(|e| format!("Could not read the screenshot: {e}"))?;
    let mut out = String::from("data:image/jpeg;base64,");
    out.push_str(&base64_encode(&bytes));
    Ok(out)
}

fn slug_or(conn: &Connection, hand_name: &str) -> String {
    hand_rel(conn, hand_name)
}

/* ------------------------------------------------------------- org chart */

/// Build the org chart from the real hands, the real hire history, the real
/// work records and the real machines.
pub fn build_org(conn: &Connection, folder: &Path) -> Result<crate::models::OrgChart, String> {
    use crate::models::{OrgChart, OrgDept, OrgHand, OrgRecords};
    ensure_tables(conn)?;
    let hands = list_hands(conn)?;
    let jobs = crate::db::list_jobs(conn)?;
    let runs = crate::playbooks::list_runs(conn)?;
    let playbooks = crate::playbooks::list_playbooks(conn)?;
    let approvals = crate::db::list_approvals(conn)?;
    let owner_trim = meta(conn, "owner_name").trim().to_string();
    let owner_name = if owner_trim.is_empty() { "the owner".to_string() } else { owner_trim };
    let mut org_hands: Vec<OrgHand> = Vec::new();
    for hand in &hands {
        let machine = view_for(conn, folder, hand)?;
        let mut working_on: Vec<String> = jobs
            .iter()
            .filter(|j| j.owner_id == hand.id && j.status == "doing")
            .map(|j| format!("Job #{}: {}", j.id, j.title))
            .collect();
        if let Some(line) = active_run_line(conn, hand.id) {
            working_on.push(line);
        }
        let count = |sql: &str| -> i64 {
            conn.query_row(sql, params![hand.id], |row| row.get::<_, i64>(0)).unwrap_or(0)
        };
        let records = OrgRecords {
            jobs: jobs.iter().filter(|j| j.owner_id == hand.id).count() as i64,
            jobs_done: jobs.iter().filter(|j| j.owner_id == hand.id && j.status == "done").count() as i64,
            comments: count("SELECT COUNT(*) FROM job_comments WHERE hand_id = ?1"),
            cards: approvals.iter().filter(|a| a.hand_id == Some(hand.id)).count() as i64,
            messages: count("SELECT COUNT(*) FROM messages WHERE hand_id = ?1"),
            playbooks: playbooks.iter().filter(|p| p.hand_id == hand.id).count() as i64,
            runs: runs.iter().filter(|r| r.hand_id == hand.id).count() as i64,
            audit: count("SELECT COUNT(*) FROM audit_log WHERE hand_id = ?1"),
        };
        let joined_line = if hand.hired_by.trim().is_empty() {
            "Hired by you".to_string()
        } else {
            format!("{} joined the team, hired by {}", hand.name, hand.hired_by.trim())
        };
        org_hands.push(OrgHand {
            id: hand.id,
            name: hand.name.clone(),
            title: hand.title.clone(),
            dept: hand.dept.clone(),
            tone: hand.tone.clone(),
            variant: hand.variant,
            position: hand.position.clone(),
            hired_by: hand.hired_by.clone(),
            joined_at: hand.hired_at,
            joined_line,
            duties: hand.duties.clone(),
            working_on,
            machine,
            records,
            is_chief: hand.position == "chief-of-staff",
        });
    }
    // Chief of Staff sits directly under the owner and is not repeated under a
    // department.
    let chief = org_hands.iter().find(|h| h.is_chief).cloned();
    let mut dept_names: Vec<String> = Vec::new();
    for hand in &org_hands {
        if hand.is_chief {
            continue;
        }
        if !dept_names.iter().any(|d| d == &hand.dept) {
            dept_names.push(hand.dept.clone());
        }
    }
    let order: Vec<&str> = crate::positions::POSITIONS.iter().map(|p| p.dept).collect();
    dept_names.sort_by_key(|name| {
        let known = order.iter().position(|d| *d == name.as_str());
        (known.unwrap_or(usize::MAX), name.clone())
    });
    let departments: Vec<OrgDept> = dept_names
        .into_iter()
        .map(|name| OrgDept {
            hands: org_hands
                .iter()
                .filter(|h| !h.is_chief && h.dept == name)
                .cloned()
                .collect(),
            name,
        })
        .collect();
    let hand_count = hands.len() as i64;
    // Keep the helper referenced so the slug rule has one home.
    let _ = slug_or;
    Ok(OrgChart {
        owner_name,
        company_name: company_name(conn),
        chief,
        departments,
        hand_count,
        hands: org_hands,
    })
}

/* ----------------------------------------------------------------- base64 */

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64[((n >> 18) & 63) as usize] as char);
        out.push(B64[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { B64[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[(n & 63) as usize] as char } else { '=' });
    }
    out
}

pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut vals: Vec<u8> = Vec::with_capacity(text.len());
    for ch in text.bytes() {
        if ch == b'=' || ch.is_ascii_whitespace() {
            continue;
        }
        let v = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err("The screenshot data is not valid base64.".to_string()),
        };
        vals.push(v);
    }
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    for chunk in vals.chunks(4) {
        if chunk.len() < 2 {
            break;
        }
        let n = ((chunk[0] as u32) << 18)
            | ((chunk[1] as u32) << 12)
            | ((chunk.get(2).copied().unwrap_or(0) as u32) << 6)
            | (chunk.get(3).copied().unwrap_or(0) as u32);
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Ok(out)
}
