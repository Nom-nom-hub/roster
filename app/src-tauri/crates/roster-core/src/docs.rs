//! Company docs and the customer inbox: plain text files in the company
//! folder that Sales and Support read through their tools. Nothing here sends.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::db::{DOCS_DIR, INBOX_DIR};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DocInfo {
    pub name: String,
    pub bytes: u64,
    pub modified_at: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    pub file: String,
    pub from: String,
    pub subject: String,
    pub preview: String,
}

fn text_files(dir: &Path) -> Vec<(String, PathBuf, u64, u64)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        if name.starts_with('.') || lower == "readme.md" {
            continue;
        }
        if !(lower.ends_with(".md") || lower.ends_with(".txt") || lower.ends_with(".csv") || lower.ends_with(".json")) {
            continue;
        }
        let meta = entry.metadata().ok();
        let bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let modified = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        out.push((name, path, bytes, modified));
    }
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out
}

/// Reject any name that could step outside the folder.
fn safe_file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let clean = name.trim();
    if clean.is_empty() || clean.contains('/') || clean.contains('\\') || clean.contains("..") {
        return Err(format!("\"{name}\" is not a file in this folder. Use the file name exactly as listed."));
    }
    let path = dir.join(clean);
    if !path.is_file() {
        return Err(format!("No file called \"{clean}\" was found. List the folder first to see the exact names."));
    }
    Ok(path)
}

fn clip(text: &str, max_chars: usize) -> String {
    if text.chars().count() > max_chars {
        text.chars().take(max_chars).collect::<String>() + "\n… (cut off)"
    } else {
        text.to_string()
    }
}

pub fn list_docs(folder: &Path) -> Vec<DocInfo> {
    text_files(&folder.join(DOCS_DIR))
        .into_iter()
        .map(|(name, _, bytes, modified)| DocInfo { name, bytes, modified_at: modified })
        .collect()
}

pub fn read_doc(folder: &Path, name: &str) -> Result<String, String> {
    let path = safe_file(&folder.join(DOCS_DIR), name)?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("Could not read {name}: {e}"))?;
    Ok(format!("Document: {name}\n\n{}", clip(&text, 8000)))
}

fn parse_header(text: &str) -> (String, String) {
    let mut from = String::new();
    let mut subject = String::new();
    for line in text.lines().take(4) {
        let clean = line.trim().trim_start_matches('#').trim();
        let lower = clean.to_lowercase();
        if let Some(rest) = lower.strip_prefix("from:") {
            from = clean[clean.len() - rest.len()..].trim().to_string();
        } else if let Some(rest) = lower.strip_prefix("subject:") {
            subject = clean[clean.len() - rest.len()..].trim().to_string();
        }
    }
    (from, subject)
}

pub fn list_inbox(folder: &Path) -> Vec<InboxItem> {
    text_files(&folder.join(INBOX_DIR))
        .into_iter()
        .map(|(file, path, _, _)| {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let (from, subject) = parse_header(&text);
            let body: String = text
                .lines()
                .filter(|l| {
                    let low = l.trim().to_lowercase();
                    !low.starts_with("from:") && !low.starts_with("subject:")
                })
                .collect::<Vec<_>>()
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            InboxItem {
                file,
                from,
                subject,
                preview: clip(&body, 120),
            }
        })
        .collect()
}

pub fn read_inbox(folder: &Path, file: &str) -> Result<String, String> {
    let path = safe_file(&folder.join(INBOX_DIR), file)?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("Could not read {file}: {e}"))?;
    let (from, subject) = parse_header(&text);
    Ok(format!(
        "Message file: {file}\nFrom: {}\nSubject: {}\n\n{}",
        if from.is_empty() { "(not given)" } else { &from },
        if subject.is_empty() { "(no subject)" } else { &subject },
        clip(&text, 6000)
    ))
}

/// The folder that holds the database a connection is open on.
pub fn folder_of(conn: &rusqlite::Connection) -> Option<PathBuf> {
    let mut stmt = conn.prepare("PRAGMA database_list").ok()?;
    let rows = stmt
        .query_map([], |row| {
            let name: String = row.get(1)?;
            let file: String = row.get(2)?;
            Ok((name, file))
        })
        .ok()?;
    for row in rows.flatten() {
        if row.0 == "main" && !row.1.is_empty() {
            return PathBuf::from(row.1).parent().map(|p| p.to_path_buf());
        }
    }
    None
}
