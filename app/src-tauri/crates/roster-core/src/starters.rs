//! v0.1.6 starter companies: Studio, Shop and Agency.
//!
//! The catalog lives in one shared JSON file so the desktop engine and the
//! browser preview create exactly the same hands, channels and open jobs.
//! Applying a starter only adds records; it never clears existing work.

use std::collections::{HashMap, HashSet};

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::models::{CompanyState, CustomRoleInput};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StarterHand {
    pub name: String,
    pub position: String,
    pub title: String,
    pub dept: String,
    pub tone: String,
    pub duties: Vec<String>,
    pub signoff: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StarterJob {
    pub owner: String,
    pub title: String,
    pub detail: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StarterCompany {
    pub id: String,
    pub name: String,
    pub line: String,
    pub channels: Vec<String>,
    pub hands: Vec<StarterHand>,
    pub jobs: Vec<StarterJob>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StarterApplyResult {
    pub state: CompanyState,
    /// One plain line for the owner. It names every renamed hand clash.
    pub message: String,
    pub added_hands: usize,
    pub added_channels: usize,
    pub added_jobs: usize,
    pub renamed: Vec<String>,
}

const STARTERS_JSON: &str = include_str!("../../../../shared/starters.json");

/// All starter companies from the shared catalog.
pub fn starter_catalog() -> Vec<StarterCompany> {
    serde_json::from_str(STARTERS_JSON).unwrap_or_default()
}

pub fn find_starter(id: &str) -> Result<StarterCompany, String> {
    let clean = id.trim();
    if clean.is_empty() {
        return Err("Pick a starter company: Studio, Shop or Agency.".to_string());
    }
    starter_catalog()
        .into_iter()
        .find(|starter| starter.id.eq_ignore_ascii_case(clean))
        .ok_or_else(|| format!("There is no starter company called \"{clean}\". Pick Studio, Shop or Agency."))
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn unique_hand_name(base: &str, existing: &mut HashSet<String>) -> String {
    let base = base.trim();
    let lower = base.to_lowercase();
    if !existing.contains(&lower) {
        existing.insert(lower);
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let suffix = format!(" {n}");
        let room = 32usize.saturating_sub(suffix.chars().count());
        let stem: String = base.chars().take(room).collect();
        let candidate = format!("{stem}{suffix}");
        let key = candidate.to_lowercase();
        if !existing.contains(&key) {
            existing.insert(key);
            return candidate;
        }
        n += 1;
    }
}

fn unique_job_title(base: &str, existing: &mut HashSet<String>) -> String {
    let base = base.trim();
    let lower = base.to_lowercase();
    if !existing.contains(&lower) {
        existing.insert(lower);
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let suffix = format!(" {n}");
        let room = 140usize.saturating_sub(suffix.chars().count());
        let stem: String = base.chars().take(room).collect();
        let candidate = format!("{stem}{suffix}");
        let key = candidate.to_lowercase();
        if !existing.contains(&key) {
            existing.insert(key);
            return candidate;
        }
        n += 1;
    }
}

struct AddedHand {
    id: i64,
    name: String,
}

fn add_starter_into_conn(
    conn: &rusqlite::Connection,
    starter: &StarterCompany,
    actor: &str,
) -> Result<(usize, usize, usize, Vec<String>), String> {
    let mut existing_names: HashSet<String> = crate::db::list_hands(conn)?
        .into_iter()
        .map(|h| h.name.trim().to_lowercase())
        .collect();
    let mut added_hands = 0usize;
    let mut renamed: Vec<String> = Vec::new();
    let mut hand_lookup: HashMap<String, AddedHand> = HashMap::new();

    for hand in &starter.hands {
        let unique = unique_hand_name(&hand.name, &mut existing_names);
        if unique.to_lowercase() != hand.name.trim().to_lowercase() {
            renamed.push(format!("{} -> {}", hand.name, unique));
        }
        let role = CustomRoleInput {
            title: hand.title.clone(),
            dept: hand.dept.clone(),
            duties: hand.duties.clone(),
            tone: hand.tone.clone(),
            tools: Vec::new(),
        };
        let new_hand = crate::db::hire_hand_with_role_conn(conn, &unique, &hand.position, "", Some(&role))?;
        let signoff = serde_json::to_string(&vec![hand.signoff.clone()])
            .map_err(|e| format!("Could not save the starter sign-off rule: {e}"))?;
        conn.execute("UPDATE hands SET signoff = ?1 WHERE id = ?2", params![signoff, new_hand.id])
            .map_err(|e| format!("Could not save the starter sign-off rule: {e}"))?;
        hand_lookup.insert(
            hand.name.clone(),
            AddedHand {
                id: new_hand.id,
                name: unique,
            },
        );
        added_hands += 1;
    }

    // Hiring creates direct chats, so read channel names after the hands land.
    let mut channel_names: HashSet<String> = crate::db::list_channels(conn)?
        .into_iter()
        .map(|c| c.name.trim().to_lowercase())
        .collect();
    let mut added_channels = 0usize;
    for name in &starter.channels {
        let clean = name.trim().trim_start_matches('#').trim();
        if clean.is_empty() {
            continue;
        }
        let key = clean.to_lowercase();
        if channel_names.contains(&key) {
            continue;
        }
        crate::db::add_channel_as_conn(conn, clean, "channel", actor, None)?;
        channel_names.insert(key);
        added_channels += 1;
    }

    let mut job_titles: HashSet<String> = crate::db::list_jobs(conn)?
        .into_iter()
        .map(|j| j.title.trim().to_lowercase())
        .collect();
    let mut added_jobs = 0usize;
    for job in &starter.jobs {
        let owner = hand_lookup
            .get(&job.owner)
            .ok_or_else(|| format!("Starter job \"{}\" has an owner who is not in the starter.", job.title))?;
        let title = unique_job_title(&job.title, &mut job_titles);
        crate::db::add_job_as_conn(conn, &title, &job.detail, owner.id, &owner.name, Some(owner.id))?;
        added_jobs += 1;
    }

    Ok((added_hands, added_channels, added_jobs, renamed))
}

fn starter_message(starter: &StarterCompany, added_hands: usize, added_channels: usize, added_jobs: usize, renamed: &[String]) -> String {
    let mut line = format!(
        "Added {}: {}, {} and {}.",
        starter.name,
        plural(added_hands, "hand", "hands"),
        plural(added_channels, "channel", "channels"),
        plural(added_jobs, "open job", "open jobs")
    );
    if !renamed.is_empty() {
        line.push_str(&format!(
            " Renamed because the name was already on the team: {}.",
            renamed.join("; ")
        ));
    }
    line
}

/// Add a starter company's hands, channels and open jobs into an existing
/// company. Existing records stay; a clashing hand name gets a number.
pub fn apply_starter_company(folder: &std::path::Path, starter_id: &str) -> Result<StarterApplyResult, String> {
    let starter = find_starter(starter_id)?;
    let actor = crate::db::owner_display_name(folder);
    let conn = crate::db::open_db(folder)?;
    let (added_hands, added_channels, added_jobs, renamed) = add_starter_into_conn(&conn, &starter, &actor)?;
    crate::machines::provision_machines(&conn, folder, &actor)?;
    let message = starter_message(&starter, added_hands, added_channels, added_jobs, &renamed);
    crate::db::audit_conn(
        &conn,
        &actor,
        None,
        "settings",
        "starter_added",
        &message,
        "settings",
        &starter.id,
    )
    .ok();
    let state = crate::db::load_state_conn(&conn, folder)?;
    Ok(StarterApplyResult {
        state,
        message,
        added_hands,
        added_channels,
        added_jobs,
        renamed,
    })
}

/// Create a new company, then optionally apply a starter company to it.
/// `None` or an empty starter id creates an empty company.
pub fn create_company_with_starter(
    folder: &std::path::Path,
    name: &str,
    does: &str,
    off_plate: &str,
    owner_name: &str,
    starter: Option<&str>,
) -> Result<CompanyState, String> {
    crate::db::create_company_with_owner(folder, name, does, off_plate, owner_name)?;
    match starter.map(str::trim).filter(|id| !id.is_empty()) {
        None => crate::db::load_state(folder),
        Some(id) => Ok(apply_starter_company(folder, id)?.state),
    }
}
