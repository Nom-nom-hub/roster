//! Chat tools that let a hand really work on its own machine folder: files,
//! shell commands and the page driver. Every path stays inside the hand's
//! folder after canonicalising, and every failure says why in plain words.

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use crate::db::{audit_conn, insert_message_with_tools};
use crate::machines;
use crate::models::{Hand, ToolAction};
use crate::playbooks::{self, BrowserDriver};

pub const MAX_FILE_BYTES: usize = 256 * 1024;
pub const MAX_WRITE_BYTES: usize = 256 * 1024;
pub const MAX_COMMAND_OUTPUT: usize = 32 * 1024;
pub const COMMAND_TIMEOUT_MS: u64 = 60_000;
pub const MAX_PAGE_TEXT_CHARS: usize = 4000;
pub const MAX_PAGE_TEXT_FILE: usize = 16 * 1024;
/// One plain line when the browser cannot start, so the hand can carry on.
pub const BROWSER_UNAVAILABLE_LINE: &str =
    "The browser could not start on this computer, so I could not use the page. Continue with the rest of the job.";

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn timeout_ms() -> u64 {
    std::env::var("ROSTER_COMMAND_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v >= 50)
        .unwrap_or(COMMAND_TIMEOUT_MS)
}

/// Resolve a path inside the hand's folder. Refuses parent segments, absolute
/// paths, drive letters and any symlink that lands outside the folder.
pub fn safe_path(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let clean = rel.trim();
    if clean.is_empty() {
        return Err("No file path was given. Use a path like index.html or src/app.css.".to_string());
    }
    if clean.chars().any(|c| c == '\0') {
        return Err("Path refused: the path contains an invalid character.".to_string());
    }
    if clean.contains(':') {
        return Err(format!(
            "Path refused: {clean}. Use a path inside your own machine folder, with no drive letter."
        ));
    }
    let raw = Path::new(clean);
    if raw.is_absolute() || clean.starts_with('/') || clean.starts_with('\\') || clean.starts_with('~') {
        return Err(format!(
            "Path refused: {clean}. Use a path inside your own machine folder, not an absolute path."
        ));
    }
    for comp in raw.components() {
        match comp {
            Component::ParentDir => {
                return Err(format!(
                    "Path refused: {clean}. Parent folder segments (..) are not allowed; stay inside your own machine folder."
                ));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Path refused: {clean}. Use a path inside your own machine folder."
                ));
            }
            _ => {}
        }
    }
    let canonical_root = root
        .canonicalize()
        .map_err(|e| format!("Could not read your machine folder {}: {e}", root.display()))?;
    let joined = canonical_root.join(raw);
    let mut ancestor = joined.clone();
    while !ancestor.exists() {
        if !ancestor.pop() {
            break;
        }
    }
    if ancestor.exists() {
        let real = ancestor
            .canonicalize()
            .map_err(|e| format!("Could not resolve the path {clean}: {e}"))?;
        if !real.starts_with(&canonical_root) {
            return Err(format!(
                "Path refused: {clean}. It leaves your own machine folder (a link points outside it)."
            ));
        }
    }
    if fs::symlink_metadata(&joined).is_ok() {
        let real = joined.canonicalize().map_err(|_| {
            format!("Path refused: {clean}. It is a broken link that leaves your own machine folder.")
        })?;
        if !real.starts_with(&canonical_root) {
            return Err(format!(
                "Path refused: {clean}. It leaves your own machine folder (a link points outside it)."
            ));
        }
        return Ok(real);
    }
    Ok(joined)
}

fn machine_context(conn: &Connection, hand: &Hand) -> Result<(PathBuf, String, bool), String> {
    machines::machine_root_info(conn, hand.id)
}

fn enabled_root(conn: &Connection, hand: &Hand) -> Result<(PathBuf, String), String> {
    let (dir, rel, enabled) = machine_context(conn, hand)?;
    if !enabled {
        return Err(format!(
            "Your machine {rel} is off. Ask the owner to turn it on in Machines."
        ));
    }
    if !dir.is_dir() {
        return Err(format!(
            "Your machine folder {rel} is missing. Ask the owner to recreate it in Machines."
        ));
    }
    Ok((dir, rel))
}

fn rel_from_root(root: &Path, path: &Path) -> String {
    let clean_root = machines::plain_path(&root.canonicalize().unwrap_or_else(|_| root.to_path_buf()));
    let clean_path = machines::plain_path(&path.canonicalize().unwrap_or_else(|_| path.to_path_buf()));
    clean_path
        .strip_prefix(&clean_root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| {
            clean_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| clean_path.to_string_lossy().to_string())
        })
}

fn arg(args: &serde_json::Value, key: &str) -> String {
    args.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

fn with_folder_hint(root: &Path, error: String) -> String {
    let folder = root.display();
    if error.contains(&folder.to_string()) {
        error
    } else {
        format!("{error} Your folder is {folder}.")
    }
}

pub fn plain_write_reason(error: &str) -> String {
    let lower = error.to_lowercase();
    if lower.contains("over the per-write limit") || lower.contains("over the limit") {
        "the file is too large for one write".to_string()
    } else if lower.contains("path refused") || lower.contains("outside") || lower.contains("leaves your") {
        "that path is outside my folder".to_string()
    } else if lower.contains("folder") && lower.contains("not") {
        "my folder is not available".to_string()
    } else if lower.contains("file not found") {
        "the file was not found".to_string()
    } else if lower.contains("text to replace was not found") {
        "the text to replace was not found in the file".to_string()
    } else if lower.contains("could not write") || lower.contains("could not create") || lower.contains("could not read") {
        "the folder could not be written".to_string()
    } else {
        "the write did not go through".to_string()
    }
}

pub fn my_machine(conn: &Connection, hand: &Hand) -> Result<String, String> {
    let (dir, rel, enabled) = machine_context(conn, hand)?;
    if !dir.is_dir() {
        return Ok(format!(
            "Machine: {rel}\nFolder: {}\nPower: {}\nFolder missing. Ask the owner to recreate it in Machines.",
            dir.display(),
            if enabled { "on" } else { "off" }
        ));
    }
    let mut files = Vec::new();
    machines::list_files_public(&dir, &dir, &mut files)?;
    let bytes: i64 = files.iter().map(|f| f.size).sum();
    let latest_file = files.iter().map(|f| f.modified_at).max().unwrap_or(0);
    let last_run: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(COALESCE(finished_at, started_at)), 0) FROM playbook_runs WHERE hand_id = ?1",
            rusqlite::params![hand.id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let last = latest_file.max(last_run);
    let last_line = if last <= 0 {
        "Last activity: none yet".to_string()
    } else {
        format!("Last activity: {last} (epoch ms)")
    };
    Ok(format!(
        "Machine: {rel}\nFolder: {}\nPower: {}\nFiles: {}\nTotal size: {bytes} bytes\n{last_line}",
        dir.display(),
        if enabled { "on" } else { "off" },
        files.len()
    ))
}

pub fn list_my_files(conn: &Connection, hand: &Hand, args: &serde_json::Value) -> Result<String, String> {
    let (root, rel) = enabled_root(conn, hand)?;
    let prefix = arg(args, "path");
    let dir = if prefix.trim().is_empty() {
        root.clone()
    } else {
        let p = safe_path(&root, &prefix).map_err(|e| with_folder_hint(&root, e))?;
        if !p.is_dir() {
            return Err(format!("Folder not found: {prefix}. Use list_my_files to see the files."));
        }
        p
    };
    let mut files = Vec::new();
    machines::list_files_public(&dir, &root, &mut files)?;
    files.sort_by(|a, b| a.name.cmp(&b.name));
    if files.is_empty() {
        return Ok(format!("Machine folder {rel} is empty. Folder: {}", root.display()));
    }
    let mut out = String::new();
    out.push_str(&format!("Folder: {} ({rel})\n", root.display()));
    for f in files.iter().take(200) {
        out.push_str(&format!("{}  {} bytes  {}\n", f.name, f.size, f.modified_at));
    }
    if files.len() > 200 {
        out.push_str(&format!("... and {} more files.\n", files.len() - 200));
    }
    Ok(out.trim_end().to_string())
}

pub fn read_my_file(conn: &Connection, hand: &Hand, args: &serde_json::Value) -> Result<String, String> {
    let (root, rel) = enabled_root(conn, hand)?;
    let name = arg(args, "path");
    let path = safe_path(&root, &name).map_err(|e| with_folder_hint(&root, e))?;
    if path.is_dir() {
        return Err(format!("{name} is a folder. Give a file path. Your folder is {}.", root.display()));
    }
    if !path.is_file() {
        return Err(format!(
            "File not found: {name}. Use list_my_files to see what is on your machine {rel}."
        ));
    }
    let size = fs::metadata(&path).map(|m| m.len() as usize).unwrap_or(0);
    if size > MAX_FILE_BYTES {
        return Err(format!(
            "File refused: {name} is {size} bytes; the read limit is {MAX_FILE_BYTES} bytes."
        ));
    }
    let bytes = fs::read(&path).map_err(|e| format!("Could not read {name}: {e}"))?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    let char_count = text.chars().count();
    if char_count > MAX_PAGE_TEXT_FILE {
        let mut short: String = text.chars().take(MAX_PAGE_TEXT_FILE).collect();
        short.push_str(&format!(
            "\n... (truncated; {char_count} characters total in {name})"
        ));
        Ok(format!("Read {name} ({} bytes):\n{short}", bytes.len()))
    } else {
        Ok(format!("Read {name} ({} bytes):\n{text}", bytes.len()))
    }
}

pub fn write_my_file(conn: &Connection, hand: &Hand, args: &serde_json::Value) -> Result<String, String> {
    let (root, rel) = enabled_root(conn, hand)?;
    let name = arg(args, "path");
    let content = arg(args, "content");
    let bytes = content.as_bytes();
    if bytes.len() > MAX_WRITE_BYTES {
        return Err(format!(
            "Write refused: {} bytes is over the per-write limit of {MAX_WRITE_BYTES} bytes. Split the file into smaller writes.",
            bytes.len()
        ));
    }
    let path = match safe_path(&root, &name) {
        Ok(path) => path,
        Err(error) => {
            return Err(format!(
                "Write refused: Path refused, {}. Your folder is {}.",
                plain_write_reason(&error),
                root.display()
            ));
        }
    };
    if path.is_dir() {
        return Err(format!("Write refused: {name} is a folder. Give a file path. Your folder is {}.", root.display()));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create the folder for {name}: {e}"))?;
        let real_parent = parent
            .canonicalize()
            .map_err(|e| format!("Could not resolve the folder for {name}: {e}"))?;
        let canonical_root = root.canonicalize().map_err(|e| format!("Could not resolve your machine folder: {e}"))?;
        if !real_parent.starts_with(&canonical_root) {
            return Err(format!(
                "Path refused: {name}. It leaves your own machine folder (a link points outside it)."
            ));
        }
    }
    fs::write(&path, bytes).map_err(|e| format!("Could not write {name}: {e}"))?;
    let full = machines::plain_path(&path.canonicalize().unwrap_or_else(|_| path.clone()));
    let file_rel = rel_from_root(&root, &full);
    let _ = machines::record_job_file(conn, hand, &file_rel, &full.to_string_lossy(), bytes.len() as i64, "wrote");
    let _ = audit_conn(
        conn,
        &hand.name,
        Some(hand.id),
        "machine",
        "file_written",
        &format!("Wrote {name} ({} bytes) on machine {rel}", bytes.len()),
        "hand",
        &hand.id.to_string(),
    );
    Ok(format!(
        "Wrote {file_rel} ({} bytes). Full path: {} (workspace {rel}).",
        bytes.len(),
        full.display()
    ))
}

pub fn edit_my_file(conn: &Connection, hand: &Hand, args: &serde_json::Value) -> Result<String, String> {
    let (root, rel) = enabled_root(conn, hand)?;
    let name = arg(args, "path");
    let old = arg(args, "old");
    let new = arg(args, "new");
    if old.is_empty() {
        return Err("Edit refused: give the exact text to replace in old.".to_string());
    }
    let path = match safe_path(&root, &name) {
        Ok(path) => path,
        Err(error) => {
            return Err(format!(
                "Edit refused: Path refused, {}. Your folder is {}.",
                plain_write_reason(&error),
                root.display()
            ));
        }
    };
    if path.is_dir() {
        return Err(format!("Edit refused: {name} is a folder. Give a file path. Your folder is {}.", root.display()));
    }
    if !path.is_file() {
        return Err(format!("File not found: {name}. Use write_my_file to create it."));
    }
    let size = fs::metadata(&path).map(|m| m.len() as usize).unwrap_or(0);
    if size > MAX_FILE_BYTES {
        return Err(format!(
            "Edit refused: {name} is {size} bytes; the limit is {MAX_FILE_BYTES} bytes."
        ));
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("Could not read {name}: {e}"))?;
    if !text.contains(&old) {
        return Err(format!(
            "Edit refused: the text to replace was not found in {name}. Read the file and copy the exact text."
        ));
    }
    let next = text.replacen(&old, &new, 1);
    if next.len() > MAX_WRITE_BYTES {
        return Err(format!(
            "Edit refused: the result is {} bytes, over the per-write limit of {MAX_WRITE_BYTES} bytes.",
            next.len()
        ));
    }
    fs::write(&path, next.as_bytes()).map_err(|e| format!("Could not write {name}: {e}"))?;
    let full = machines::plain_path(&path.canonicalize().unwrap_or_else(|_| path.clone()));
    let file_rel = rel_from_root(&root, &full);
    let _ = machines::record_job_file(conn, hand, &file_rel, &full.to_string_lossy(), next.len() as i64, "edited");
    let _ = audit_conn(
        conn,
        &hand.name,
        Some(hand.id),
        "machine",
        "file_edited",
        &format!("Edited {name} ({} bytes) on machine {rel}", next.len()),
        "hand",
        &hand.id.to_string(),
    );
    Ok(format!(
        "Edited {file_rel} ({} bytes). Full path: {} (workspace {rel}).",
        next.len(),
        full.display()
    ))
}

fn command_refusal(command: &str) -> Option<String> {
    let lower = command.to_lowercase();
    let compact: String = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    let banned: [(&str, &str); 18] = [
        ("sudo", "elevation is not allowed"),
        ("runas", "elevation is not allowed"),
        ("powershell -enc", "encoded shell commands are not allowed"),
        ("curl ", "network downloads are not allowed in run_command; use open_page"),
        ("wget ", "network downloads are not allowed in run_command; use open_page"),
        ("rm -rf /", "destructive commands are refused"),
        ("rm -fr /", "destructive commands are refused"),
        ("rm -rf ~", "destructive commands are refused"),
        ("rm -rf *", "destructive commands are refused"),
        ("del /s /q", "destructive commands are refused"),
        ("rmdir /s /q", "destructive commands are refused"),
        ("format ", "disk formatting is refused"),
        ("mkfs", "disk formatting is refused"),
        ("diskpart", "disk formatting is refused"),
        ("shutdown", "shutting down or rebooting is refused"),
        ("reboot", "shutting down or rebooting is refused"),
        ("dd if=", "raw disk writes are refused"),
        (":(){", "fork bombs are refused"),
    ];
    for (pat, reason) in banned {
        if compact.contains(pat) {
            return Some(format!(
                "Command refused: \"{}\" is not allowed here ({reason}). Run a simple command inside your machine folder.",
                pat.trim()
            ));
        }
    }
    if compact.contains("..") {
        return Some(
            "Command refused: parent folder paths (..) are not allowed. Your working directory is already your own machine folder."
                .to_string(),
        );
    }
    some_check(&compact)
}

fn some_check(compact: &str) -> Option<String> {
    for token in compact.split_whitespace() {
        let t = token.trim_matches(|c| c == '"' || c == '\'' || c == ';' || c == '&' || c == '|');
        if t.starts_with('/') || t.starts_with('\\') || t.starts_with('~') {
            return Some(format!(
                "Command refused: absolute path \"{t}\" is outside your own machine folder. Use a relative path."
            ));
        }
        let bytes = t.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return Some(format!(
                "Command refused: drive path \"{t}\" is outside your own machine folder. Use a relative path."
            ));
        }
    }
    None
}

pub fn run_command(conn: &Connection, hand: &Hand, args: &serde_json::Value) -> Result<String, String> {
    let (root, rel) = enabled_root(conn, hand)?;
    let command = arg(args, "command");
    let command = command.trim();
    if command.is_empty() {
        return Err("No command was given. Give a simple shell command to run in your machine folder.".to_string());
    }
    if let Some(reason) = command_refusal(command) {
        return Err(reason);
    }
    let dir = root.canonicalize().map_err(|e| format!("Could not resolve your machine folder: {e}"))?;
    let mut cmd;
    #[cfg(windows)]
    {
        cmd = Command::new("cmd");
        cmd.args(["/C", command]);
    }
    #[cfg(not(windows))]
    {
        cmd = Command::new("sh");
        cmd.args(["-c", command]);
    }
    cmd.current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let limit_ms = timeout_ms();
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Could not start the command: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel::<(bool, Vec<u8>)>();
    let spawn_reader = |pipe: Option<Box<dyn Read + Send>>, is_err: bool, tx: mpsc::Sender<(bool, Vec<u8>)>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = pipe {
                let mut chunk = [0u8; 4096];
                loop {
                    match pipe.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if buf.len() < MAX_COMMAND_OUTPUT + 1 {
                                let take = n.min(MAX_COMMAND_OUTPUT + 1 - buf.len());
                                buf.extend_from_slice(&chunk[..take]);
                            }
                        }
                    }
                }
            }
            let _ = tx.send((is_err, buf));
        });
    };
    spawn_reader(stdout.map(|s| Box::new(s) as Box<dyn Read + Send>), false, tx.clone());
    spawn_reader(stderr.map(|s| Box::new(s) as Box<dyn Read + Send>), true, tx.clone());
    drop(tx);
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if started.elapsed() >= Duration::from_millis(limit_ms) {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(format!("Could not wait for the command: {e}"));
            }
        }
    };
    let mut out = String::new();
    let mut err = String::new();
    for _ in 0..2 {
        if let Ok((is_err, buf)) = rx.recv_timeout(Duration::from_millis(400)) {
            let truncated = buf.len() > MAX_COMMAND_OUTPUT;
            let bytes = &buf[..buf.len().min(MAX_COMMAND_OUTPUT)];
            let text = String::from_utf8_lossy(bytes).to_string();
            let text = if truncated {
                format!("{text}\n... (output truncated at {MAX_COMMAND_OUTPUT} bytes)")
            } else {
                text
            };
            if is_err {
                err.push_str(&text);
            } else {
                out.push_str(&text);
            }
        }
    }
    if timed_out {
        return Err(format!(
            "Command timed out after {} seconds and was stopped. Use a shorter command or ask for less work at once.",
            (limit_ms as f64 / 1000.0).round() as i64
        ));
    }
    let code = status.and_then(|s| s.code()).unwrap_or(-1);
    let _ = audit_conn(
        conn,
        &hand.name,
        Some(hand.id),
        "machine",
        "command_run",
        &format!("Ran a command in machine {rel} (exit {code})"),
        "hand",
        &hand.id.to_string(),
    );
    let mut result = format!("Command finished with exit code {code} in {rel}.\n");
    if !out.trim().is_empty() {
        result.push_str(&format!("Output:\n{}\n", out.trim_end()));
    }
    if !err.trim().is_empty() {
        result.push_str(&format!("Error output:\n{}\n", err.trim_end()));
    }
    if out.trim().is_empty() && err.trim().is_empty() {
        result.push_str("No output.");
    }
    Ok(result)
}

fn is_web_url(target: &str) -> bool {
    let lower = target.trim().to_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Normalise a local page path inside the hand folder.
fn local_page(root: &Path, target: &str) -> Result<(PathBuf, String), String> {
    let clean = target.trim();
    let rel = if let Some(rest) = clean.strip_prefix("file://") {
        let decoded = rest
            .replace("%20", " ")
            .trim_start_matches("localhost")
            .to_string();
        decoded
    } else {
        clean.to_string()
    };
    let path = safe_path(root, &rel)?;
    if !path.is_file() {
        return Err(format!(
            "Local page not found: {rel}. Write the file first with write_my_file."
        ));
    }
    let page_rel = rel_from_root(root, &path);
    Ok((path, page_rel))
}

/// Open a page: local files must be inside the hand's own folder; web pages
/// must pass the allowed-sites gate before the driver is touched.
pub fn open_page(
    conn: &Connection,
    hand: &Hand,
    args: &serde_json::Value,
    driver: Option<&mut dyn BrowserDriver>,
) -> Result<String, String> {
    let (root, rel) = enabled_root(conn, hand)?;
    let target = arg(args, "url");
    let target = target.trim();
    if target.is_empty() {
        return Err("No page was given. Pass a URL like https://example.com or a file like index.html.".to_string());
    }
    if is_web_url(target) {
        let host = playbooks::host_from_url(target)
            .ok_or_else(|| format!("That page address is not valid: {target}"))?;
        let allowed_hosts: Vec<String> = playbooks::list_allowed_sites(conn)?
            .into_iter()
            .map(|s| s.host)
            .collect();
        if !allowed_hosts.iter().any(|h| h == &host) {
            return Err(format!("SITE_BLOCKED:{host}::{target}"));
        }
        let clean = playbooks::check_navigation_url(target, &allowed_hosts)?;
        let Some(driver) = driver else {
            return Ok(BROWSER_UNAVAILABLE_LINE.to_string());
        };
        let final_url = match driver.open(&clean) {
            Ok(url) => url,
            Err(_) => return Ok(BROWSER_UNAVAILABLE_LINE.to_string()),
        };
        if let Err(error) = playbooks::check_navigation_url(&final_url, &allowed_hosts) {
            return Err(format!("The page went somewhere not allowed: {error}"));
        }
        let _ = audit_conn(
            conn,
            &hand.name,
            Some(hand.id),
            "machine",
            "page_opened",
            &format!("Opened {final_url} from machine {rel}"),
            "hand",
            &hand.id.to_string(),
        );
        Ok(format!(
            "Opened {final_url} in the browser on machine {rel}. Use read_page to read its text and save a screenshot."
        ))
    } else {
        let (path, page_rel) = local_page(&root, target)?;
        let Some(driver) = driver else {
            return Ok(BROWSER_UNAVAILABLE_LINE.to_string());
        };
        if driver.open_local(&path).is_err() {
            return Ok(BROWSER_UNAVAILABLE_LINE.to_string());
        }
        let _ = audit_conn(
            conn,
            &hand.name,
            Some(hand.id),
            "machine",
            "page_opened",
            &format!("Opened local page {page_rel} from machine {rel}"),
            "hand",
            &hand.id.to_string(),
        );
        Ok(format!(
            "Opened local page {page_rel} ({}). Use read_page to read its text and save a screenshot.",
            path.display()
        ))
    }
}

/// Read the open page as trimmed text and save a screenshot in the hand folder.
pub fn read_page(
    conn: &Connection,
    hand: &Hand,
    driver: Option<&mut dyn BrowserDriver>,
) -> Result<String, String> {
    let (_root, rel) = enabled_root(conn, hand)?;
    let Some(driver) = driver else {
        return Ok(BROWSER_UNAVAILABLE_LINE.to_string());
    };
    let raw = match driver.page_text() {
        Ok(text) => text,
        Err(_) => return Ok(BROWSER_UNAVAILABLE_LINE.to_string()),
    };
    let trimmed = raw.trim();
    let mut text: String = trimmed.chars().take(MAX_PAGE_TEXT_CHARS).collect();
    if trimmed.chars().count() > MAX_PAGE_TEXT_CHARS {
        text.push_str("\n... (page text trimmed)");
    }
    let shot = match driver.screenshot() {
        Ok(bytes) if !bytes.is_empty() => match machines::save_page_screenshot(conn, hand.id, &bytes) {
            Ok(saved) => Ok(saved),
            Err(_) => Err("the screenshot could not be saved".to_string()),
        },
        Ok(_) => Err("the browser returned no screenshot".to_string()),
        Err(_) => Err("the browser could not start".to_string()),
    };
    let mut out = format!(
        "Page text from workspace {rel}:\n{}\n",
        if text.trim().is_empty() { "(the page had no visible text)" } else { text.as_str() }
    );
    match shot {
        Ok(saved) => {
            let full = machines::machine_file_path(conn, hand.id, &saved).unwrap_or_else(|_| saved.clone());
            let size = fs::metadata(&full).map(|m| m.len() as i64).unwrap_or(0);
            let _ = machines::record_job_file(conn, hand, &saved, &full, size, "screenshot");
            out.push_str(&format!("\nScreenshot saved: {saved} ({size} bytes). Full path: {full}"));
        }
        Err(e) => {
            out.push_str(&format!("\nScreenshot was not saved: {e}. I can continue with the rest of the job."));
        }
    }
    let _ = audit_conn(
        conn,
        &hand.name,
        Some(hand.id),
        "machine",
        "page_read",
        &format!("Read the open page from machine {rel}"),
        "hand",
        &hand.id.to_string(),
    );
    Ok(out)
}

/// After the owner clicks Allow: add the host to the allowlist, open the page
/// with the real driver, save a screenshot and post one hand message with a
/// page card in the chat where the hand asked.
pub fn allow_page_site(
    folder: &Path,
    hand_id: i64,
    channel: &str,
    url: &str,
    actor: &str,
    driver: &mut dyn BrowserDriver,
) -> Result<crate::models::CompanyState, String> {
    let conn = crate::db::open_db(folder)?;
    machines::ensure_tables(&conn)?;
    let hand = crate::db::get_hand(&conn, hand_id)?
        .ok_or_else(|| "That hand is not on the team.".to_string())?;
    let (root, rel) = enabled_root(&conn, &hand)?;
    let target = url.trim();
    let host = playbooks::host_from_url(target)
        .ok_or_else(|| format!("That page address is not valid: {target}"))?;
    if !is_web_url(target) {
        return Err("The Allow button works for web pages only. Local pages use open_page directly.".to_string());
    }
    // Add the host, then check what the gate says before opening.
    let allowed_hosts = {
        if !playbooks::site_allowed(&conn, &host)? {
            conn.execute(
                "INSERT OR IGNORE INTO allowed_sites(host, added_at) VALUES (?1, ?2)",
                rusqlite::params![host, now()],
            )
            .map_err(|e| format!("Could not allow {host}: {e}"))?;
            let _ = audit_conn(
                &conn,
                actor,
                Some(hand_id),
                "playbook",
                "site_allowed",
                &format!("Allowed {host} for {} so it can open {target}", hand.name),
                "settings",
                &host,
            );
        }
        playbooks::list_allowed_sites(&conn)?
            .into_iter()
            .map(|s| s.host)
            .collect::<Vec<String>>()
    };
    let clean = playbooks::check_navigation_url(target, &allowed_hosts)?;
    let final_url = match driver.open(&clean) {
        Ok(url) => url,
        Err(_) => {
            let line = format!(
                "Allowed {host}. {BROWSER_UNAVAILABLE_LINE}"
            );
            let chip = ToolAction {
                kind: "note".to_string(),
                id: None,
                label: "browser could not start".to_string(),
                path: None,
                size: None,
            };
            insert_message_with_tools(&conn, channel, "hand", &hand.name, Some(hand_id), &line, &[chip])?;
            let _ = root;
            return crate::db::load_state_conn(&conn, folder);
        }
    };
    let checked = playbooks::check_navigation_url(&final_url, &allowed_hosts)
        .map_err(|e| format!("The page went somewhere not allowed: {e}"))?;
    let mut saved = String::new();
    if let Ok(bytes) = driver.screenshot() {
        if !bytes.is_empty() {
            if let Ok(path) = machines::save_page_screenshot(&conn, hand_id, &bytes) {
                saved = path;
            }
        }
    }
    let mut chips = vec![ToolAction {
        kind: "page".to_string(),
        id: None,
        label: format!("opened {checked}"),
        path: None,
        size: None,
    }];
    let line = match saved.as_str() {
        "" => format!("Allowed {host} and opened {checked} in workspace {rel}."),
        _ => {
            let full = machines::machine_file_path(&conn, hand_id, &saved).unwrap_or_else(|_| saved.clone());
            let size = std::fs::metadata(&full).map(|m| m.len() as i64).unwrap_or(0);
            let _ = machines::record_job_file(&conn, &hand, &saved, &full, size, "screenshot");
            chips.push(ToolAction {
                kind: "file".to_string(),
                id: None,
                label: format!("saved screenshot {saved}"),
                path: Some(full.clone()),
                size: Some(size),
            });
            format!("Allowed {host} and opened {checked} in workspace {rel}. Screenshot saved: {saved} ({size} bytes). Full path: {full}")
        }
    };
    insert_message_with_tools(&conn, channel, "hand", &hand.name, Some(hand_id), &line, &chips)?;
    let _ = root;
    crate::db::load_state_conn(&conn, folder)
}
