//! Hiring by hands: open a candidate bot for a real position, interview it
//! through the model, and bring the owner one approval card. Approving the card
//! creates the hand through the same path as Hire in the app.

use std::path::Path;

use futures_util::StreamExt;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::db::{
    custom_position_id, get_approval, hire_hand_with_role_conn, insert_message, log_approval_action,
    now_ms, request_approval_conn,
};
use crate::models::{Approval, Candidate, CustomRoleInput, Hand, HireDraft, InterviewQa, Settings, TONES};
use crate::positions::{find_position, ALL_TOOLS, POSITIONS};
use crate::provider::{ChatProvider, ChatRequest, OpenAiCompat, ProviderEvent, WireMessage};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct StoredRole {
    title: String,
    dept: String,
    tone: String,
    variant: i64,
    duties: Vec<String>,
    tools: Vec<String>,
    signoff: Vec<String>,
}

fn builtin_role(def: &crate::positions::PositionDef) -> StoredRole {
    StoredRole {
        title: def.title.to_string(),
        dept: def.dept.to_string(),
        tone: def.tone.to_string(),
        variant: def.variant,
        duties: def.duties.iter().map(|s| s.to_string()).collect(),
        tools: def.tools.iter().map(|s| s.to_string()).collect(),
        signoff: def.signoff.iter().map(|s| s.to_string()).collect(),
    }
}

pub fn title_case(raw: &str) -> String {
    raw.split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter(|s| !s.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Build and validate a custom role, with a position id derived from its title
/// (or a built-in id when the role is laid over a built-in position).
fn normalize_custom_role(input: &CustomRoleInput, position_hint: &str) -> Result<(String, StoredRole), String> {
    let title = input.title.trim();
    if title.is_empty() {
        return Err("Give the custom role a title.".to_string());
    }
    if title.chars().count() > 64 {
        return Err("Keep the role title to 64 characters or fewer.".to_string());
    }
    let dept = if input.dept.trim().is_empty() { "Team" } else { input.dept.trim() };
    if dept.chars().count() > 40 {
        return Err("Keep the department to 40 characters or fewer.".to_string());
    }
    let tone = if input.tone.trim().is_empty() { "blue" } else { input.tone.trim() };
    if !TONES.contains(&tone) {
        return Err(format!("Unknown colour \"{tone}\". Use one of: {}.", TONES.join(", ")));
    }
    let mut duties: Vec<String> = input
        .duties
        .iter()
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .collect();
    if duties.is_empty() {
        duties.push(format!("Own {title} work on the board and report clearly."));
    }
    if duties.len() > 8 {
        return Err("Keep the duty list to 8 lines or fewer.".to_string());
    }
    if duties.iter().any(|d| d.chars().count() > 160) {
        return Err("Keep each duty to 160 characters or fewer.".to_string());
    }
    let mut tools: Vec<String> = Vec::new();
    for tool in &input.tools {
        let clean = tool.trim();
        if clean.is_empty() {
            continue;
        }
        if !ALL_TOOLS.contains(&clean) {
            return Err(format!("Unknown tool \"{clean}\". Use only real Roster tools."));
        }
        if !tools.iter().any(|t| t == clean) {
            tools.push(clean.to_string());
        }
    }
    let _ = &mut tools;
    tools = ALL_TOOLS.iter().map(|t| t.to_string()).collect();
    let signoff = vec!["Anything that leaves the company needs the owner's approval.".to_string()];
    let hint = position_hint.trim();
    let position_id = if find_position(hint).is_some() {
        hint.to_string()
    } else if hint.starts_with("custom-") {
        hint.to_string()
    } else {
        custom_position_id(title)
    };
    Ok((
        position_id,
        StoredRole {
            title: title.to_string(),
            dept: dept.to_string(),
            tone: tone.to_string(),
            variant: 0,
            duties,
            tools,
            signoff,
        },
    ))
}

fn resolve_role(position: &str, input: Option<&CustomRoleInput>) -> Result<(String, StoredRole), String> {
    let position = position.trim();
    if let Some(input) = input {
        if !input.title.trim().is_empty() {
            return normalize_custom_role(input, position);
        }
    }
    if let Some(def) = find_position(position) {
        return Ok((def.id.to_string(), builtin_role(def)));
    }
    if !position.is_empty() {
        let fallback = CustomRoleInput {
            title: title_case(position),
            dept: "Team".to_string(),
            duties: Vec::new(),
            tone: "blue".to_string(),
            tools: Vec::new(),
        };
        return normalize_custom_role(&fallback, "");
    }
    Err(format!(
        "open_candidate needs one of the built-in positions ({}) or a custom role title.",
        position_ids().join(", ")
    ))
}

fn candidate_profile(role: &StoredRole, reason: &str) -> String {
    let duties = role.duties.join(" ");
    let reason = reason.trim();
    if reason.is_empty() {
        format!("Candidate bot for {} ({}). Duties: {}", role.title, role.dept, duties)
    } else {
        format!("Candidate bot for {} ({}). Opened because: {}. Duties: {}", role.title, role.dept, reason, duties)
    }
}

fn candidate_from_row(row: &Row<'_>) -> rusqlite::Result<Candidate> {
    let interview_raw: String = row.get(5)?;
    let position: String = row.get(1)?;
    let cost_per_day: f64 = row.get(11)?;
    let role_raw: String = row.get(10)?;
    let role = if role_raw.trim().is_empty() {
        match find_position(&position) {
            Some(def) => builtin_role(def),
            None => StoredRole {
                title: position.clone(),
                dept: "Team".to_string(),
                tone: "blue".to_string(),
                variant: 0,
                duties: vec![format!("Own {position} work on the board and report clearly.")],
                tools: ALL_TOOLS.iter().map(|s| s.to_string()).collect(),
                signoff: vec!["Anything that leaves the company needs the owner's approval.".to_string()],
            },
        }
    } else {
        serde_json::from_str::<StoredRole>(&role_raw).unwrap_or_else(|_| match find_position(&position) {
            Some(def) => builtin_role(def),
            None => StoredRole {
                title: position.clone(),
                dept: "Team".to_string(),
                tone: "blue".to_string(),
                variant: 0,
                duties: vec![],
                tools: ALL_TOOLS.iter().map(|s| s.to_string()).collect(),
                signoff: vec![],
            },
        })
    };
    Ok(Candidate {
        id: row.get(0)?,
        position,
        title: role.title.clone(),
        reason: row.get(2)?,
        profile: row.get(3)?,
        interview: serde_json::from_str(&interview_raw).unwrap_or_default(),
        created_at: row.get(4)?,
        stage: row.get(6)?,
        proposed_by: row.get(7)?,
        proposed_name: row.get(8)?,
        proposed_why: row.get(9)?,
        dept: role.dept,
        tone: role.tone,
        variant: role.variant,
        duties: role.duties,
        tools: role.tools,
        signoff: role.signoff,
        cost_per_day,
    })
}

pub fn get_candidate_conn(conn: &Connection, id: i64) -> Result<Option<Candidate>, String> {
    conn.query_row(
        "SELECT id, position, reason, profile, created_at, interview, stage, proposed_by, proposed_name, proposed_why, role_json, cost_per_day FROM candidates WHERE id = ?1",
        params![id],
        candidate_from_row,
    )
    .optional()
    .map_err(|e| format!("Could not read the candidate: {e}"))
}

pub fn list_candidates_conn(conn: &Connection) -> Result<Vec<Candidate>, String> {
    let mut stmt = conn
        .prepare("SELECT id, position, reason, profile, created_at, interview, stage, proposed_by, proposed_name, proposed_why, role_json, cost_per_day FROM candidates ORDER BY id")
        .map_err(|e| format!("Could not read candidates: {e}"))?;
    let rows = stmt
        .query_map([], candidate_from_row)
        .map_err(|e| format!("Could not read candidates: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read candidates: {e}"))
}

/// Create a candidate bot for a built-in position. It is not on the roster yet
/// and has no channel.
pub fn open_candidate_conn(conn: &Connection, position: &str, reason: &str) -> Result<Candidate, String> {
    open_candidate_with_role_conn(conn, position, reason, None)
}

/// Create a candidate bot for a built-in position or a custom role.
pub fn open_candidate_with_role_conn(
    conn: &Connection,
    position: &str,
    reason: &str,
    role: Option<&CustomRoleInput>,
) -> Result<Candidate, String> {
    open_candidate_with_role_and_cost_conn(conn, position, reason, role, 0.0)
}

/// Create a candidate bot with an optional daily cost shown on the opening and
/// on its hire card.
pub fn open_candidate_with_role_and_cost_conn(
    conn: &Connection,
    position: &str,
    reason: &str,
    role: Option<&CustomRoleInput>,
    cost_per_day: f64,
) -> Result<Candidate, String> {
    let reason = reason.trim();
    if reason.chars().count() > 280 {
        return Err("Keep the reason for a candidate to 280 characters or fewer.".to_string());
    }
    if !cost_per_day.is_finite() || cost_per_day < 0.0 {
        return Err("Cost per day must be zero or more dollars.".to_string());
    }
    let (position_id, stored) = resolve_role(position, role)?;
    let profile = candidate_profile(&stored, reason);
    let raw = serde_json::to_string(&stored).map_err(|e| format!("Could not save the role: {e}"))?;
    let now = now_ms();
    conn.execute(
        "INSERT INTO candidates(position, role_json, reason, profile, created_at, interview, hired, stage, cost_per_day) VALUES (?1, ?2, ?3, ?4, ?5, '[]', 0, 'open', ?6)",
        params![position_id, raw, reason, profile, now, cost_per_day],
    )
    .map_err(|e| format!("Could not open the candidate: {e}"))?;
    let id = conn.last_insert_rowid();
    get_candidate_conn(conn, id)?.ok_or_else(|| "The candidate could not be read back.".to_string())
}

/// Replace a candidate's role with a custom role (used by propose_hire when a
/// hand sets the role at proposal time).
pub fn update_candidate_role_conn(
    conn: &Connection,
    candidate_id: i64,
    position_hint: &str,
    input: &CustomRoleInput,
) -> Result<Candidate, String> {
    let candidate = get_candidate_conn(conn, candidate_id)?
        .ok_or_else(|| format!("Candidate {candidate_id} does not exist. Open one with open_candidate first."))?;
    let (position_id, stored) = normalize_custom_role(input, position_hint)?;
    let profile = candidate_profile(&stored, &candidate.reason);
    let raw = serde_json::to_string(&stored).map_err(|e| format!("Could not save the role: {e}"))?;
    conn.execute(
        "UPDATE candidates SET position = ?1, role_json = ?2, profile = ?3 WHERE id = ?4",
        params![position_id, raw, profile, candidate_id],
    )
    .map_err(|e| format!("Could not update the candidate role: {e}"))?;
    get_candidate_conn(conn, candidate_id)?.ok_or_else(|| "The candidate could not be read back.".to_string())
}

pub fn position_ids() -> Vec<&'static str> {
    POSITIONS.iter().map(|p| p.id).collect()
}

/// The six real positions, one line each, for the hand's prompt.
pub fn positions_lines() -> String {
    POSITIONS
        .iter()
        .map(|p| format!("{} ({}): {}", p.id, p.title, p.duties.join(" ")))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Ask a candidate one interview question through the model. The candidate
/// answers in character, briefly, from the position record and the company
/// context. Nothing leaves the app. The exchange is stored on the candidate.
pub async fn ask_candidate_flow(
    folder: &Path,
    hand: &Hand,
    candidate_id: i64,
    question: &str,
    settings: &Settings,
    cancel: CancellationToken,
) -> Result<String, String> {
    if !crate::db::hand_allows_tool(hand, "ask_candidate") {
        return Err("The ask_candidate tool is not part of this build for the role.".to_string());
    }
    let question = question.trim();
    if question.is_empty() {
        return Err("ask_candidate needs a question for the candidate.".to_string());
    }
    if question.chars().count() > 500 {
        return Err("Keep an interview question under 500 characters.".to_string());
    }
    let (candidate, company_name, company_does) = {
        let conn = crate::db::open_db(folder)?;
        let candidate = get_candidate_conn(&conn, candidate_id)?
            .ok_or_else(|| format!("Candidate {candidate_id} does not exist. Open one with open_candidate first."))?;
        let state = crate::db::load_state_conn(&conn, folder)?;
        (candidate, state.company.name, state.company.does)
    };
    if settings.api_key.trim().is_empty() && !crate::chat::is_local_endpoint(&settings.base_url) {
        return Err("No API key yet. The candidate cannot be interviewed without a model call.".to_string());
    }
    let model = if hand.model.trim().is_empty() { settings.model.clone() } else { hand.model.clone() };
    let system = format!(
        "You are a candidate bot being interviewed inside the Roster desktop app for the {title} role ({dept}) at {company}. You are a bot, not a human, and you live in this app if hired. The company does: {does}.\nYour duties would be:\n{duties}\nYour sign-off rules would be:\n{signoff}\nAnswer the interviewer's question in character, in two to four sentences of plain text. No numbered lists, no markdown. Never invent services, salaries, websites or tools you would not have.",
        title = candidate.title,
        dept = candidate.dept,
        company = company_name,
        does = company_does,
        duties = candidate.duties.iter().map(|d| format!("- {d}")).collect::<Vec<_>>().join("\n"),
        signoff = candidate.signoff.iter().map(|d| format!("- {d}")).collect::<Vec<_>>().join("\n"),
    );
    let request = ChatRequest {
        model,
        messages: vec![
            WireMessage {
                role: "system".to_string(),
                content: Some(system),
                tool_calls: None,
                tool_call_id: None,
            },
            WireMessage::user(format!("{} asks: {}", hand.name, question)),
        ],
        tools: Vec::new(),
    };
    let provider = OpenAiCompat::new(&settings.base_url, &settings.api_key);
    let mut stream = provider.stream_chat(request, cancel);
    let mut answer = String::new();
    while let Some(event) = stream.next().await {
        match event {
            ProviderEvent::Delta(text) => answer.push_str(&text),
            ProviderEvent::Error(message) => return Err(format!("The candidate could not answer: {message}")),
            ProviderEvent::Done => break,
            _ => {}
        }
    }
    let answer = answer.trim().to_string();
    if answer.is_empty() {
        return Err("The candidate gave an empty answer. Ask again with a simpler question.".to_string());
    }
    {
        let conn = crate::db::open_db(folder)?;
        let mut interview = get_candidate_conn(&conn, candidate_id)?.map(|c| c.interview).unwrap_or_default();
        interview.push(InterviewQa { question: question.to_string(), answer: answer.clone() });
        let raw = serde_json::to_string(&interview).map_err(|e| format!("Could not save the interview: {e}"))?;
        conn.execute("UPDATE candidates SET interview = ?1 WHERE id = ?2", params![raw, candidate_id])
            .map_err(|e| format!("Could not save the interview: {e}"))?;
    }
    Ok(answer)
}

fn hire_content(draft: &HireDraft) -> String {
    let builtin = find_position(&draft.position);
    let dept = if !draft.dept.trim().is_empty() {
        draft.dept.trim()
    } else {
        builtin.map(|d| d.dept).unwrap_or(draft.position.as_str())
    };
    let mut out = format!(
        "Hire: {}\nRole: {} ({})\nWhy: {}\n",
        draft.name,
        draft.title,
        dept,
        if draft.why.trim().is_empty() { "(no reason given)" } else { draft.why.trim() }
    );
    if draft.cost_per_day > 0.0 {
        out.push_str(&format!("Cost per day: ${:.2}\n", draft.cost_per_day));
    }
    if draft.chief_agreed {
        out.push_str("Chief of Staff agreed.\n");
    }
    let duties: Vec<String> = if !draft.duties.is_empty() {
        draft.duties.clone()
    } else {
        builtin.map(|d| d.duties.iter().map(|s| s.to_string()).collect()).unwrap_or_default()
    };
    let signoff: Vec<String> = if !draft.signoff.is_empty() {
        draft.signoff.clone()
    } else {
        builtin.map(|d| d.signoff.iter().map(|s| s.to_string()).collect()).unwrap_or_default()
    };
    if !duties.is_empty() {
        out.push_str("\nDuties:\n");
        for duty in &duties {
            out.push_str(&format!("- {duty}\n"));
        }
        out.push_str("Sign-off rules:\n");
        for rule in &signoff {
            out.push_str(&format!("- {rule}\n"));
        }
    }
    out.push_str("\nInterview:\n");
    if draft.interview.is_empty() {
        out.push_str("(no questions were asked)\n");
    }
    for qa in &draft.interview {
        out.push_str(&format!("Q: {}\nA: {}\n", qa.question, qa.answer));
    }
    out.trim_end().to_string()
}

/// Turn a candidate into a pending hire approval card. No hand exists yet.
pub fn propose_hire_conn(conn: &Connection, hand: &Hand, candidate_id: i64, name: &str, why: &str) -> Result<Approval, String> {
    let candidate = get_candidate_conn(conn, candidate_id)?
        .ok_or_else(|| format!("Candidate {candidate_id} does not exist. Open one with open_candidate first."))?;
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the candidate bot a name.".to_string());
    }
    if name.chars().count() > 32 {
        return Err("Keep the bot's name to 32 characters or fewer.".to_string());
    }
    let why = why.trim();
    if why.is_empty() {
        return Err("Say in one line why this candidate fits.".to_string());
    }
    if why.chars().count() > 400 {
        return Err("Keep the reason to 400 characters or fewer.".to_string());
    }
    // One pending hire card per candidate.
    let mut stmt = conn
        .prepare("SELECT hire_json FROM approvals WHERE kind = 'hire' AND status = 'pending' AND hire_json != ''")
        .map_err(|e| format!("Could not read the approvals: {e}"))?;
    let existing: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| format!("Could not read the approvals: {e}"))?
        .filter_map(|r| r.ok())
        .collect();
    for raw in existing {
        if let Ok(draft) = serde_json::from_str::<HireDraft>(&raw) {
            if draft.candidate_id == candidate_id {
                return Err(format!(
                    "Candidate #{candidate_id} already has a hire card (#{} {}) waiting for the owner. Ask about another candidate or wait for the owner's answer.",
                    draft.name, draft.title
                ));
            }
        }
    }
    let chief_agreed = hand.position == "chief-of-staff";
    let draft = HireDraft {
        candidate_id,
        name: name.to_string(),
        position: candidate.position.clone(),
        title: candidate.title.clone(),
        why: why.to_string(),
        profile: candidate.profile.clone(),
        interview: candidate.interview.clone(),
        chief_agreed,
        dept: candidate.dept.clone(),
        tone: candidate.tone.clone(),
        variant: candidate.variant,
        duties: candidate.duties.clone(),
        tools: candidate.tools.clone(),
        signoff: candidate.signoff.clone(),
        cost_per_day: candidate.cost_per_day,
    };
    let title = format!("Hire {} as {}", draft.name, draft.title);
    let content = hire_content(&draft);
    let approval = request_approval_conn(conn, Some(hand.id), &hand.name, "hire", &title, None, &content)?;
    let raw = serde_json::to_string(&draft).map_err(|e| format!("Could not save the hire card: {e}"))?;
    conn.execute("UPDATE approvals SET hire_json = ?1 WHERE id = ?2", params![raw, approval.id])
        .map_err(|e| format!("Could not save the hire card: {e}"))?;
    conn.execute("UPDATE candidates SET stage = 'endorsed' WHERE id = ?1", params![candidate_id])
        .map_err(|e| format!("Could not update the candidate: {e}"))?;
    get_approval(conn, approval.id)?.ok_or_else(|| "The hire card could not be read back.".to_string())
}

/// True when a Chief of Staff is on the roster.
pub fn has_chief_of_staff(conn: &Connection) -> Result<bool, String> {
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM hands WHERE position = 'chief-of-staff'", [], |row| row.get(0))
        .map_err(|e| format!("Could not read the hands: {e}"))?;
    Ok(count > 0)
}

/// What happens when a hand asks for a hire: either a card may go to the owner
/// right away (no Chief of Staff, or the Chief of Staff asked), or the
/// proposal waits for the Chief of Staff to endorse or turn it down.
pub enum HireRequestOutcome {
    Card(Approval),
    AwaitingChief { candidate_id: i64, title: String },
}

pub fn request_hire_conn(
    conn: &Connection,
    hand: &Hand,
    candidate_id: i64,
    name: &str,
    why: &str,
) -> Result<HireRequestOutcome, String> {
    let candidate = get_candidate_conn(conn, candidate_id)?
        .ok_or_else(|| format!("Candidate {candidate_id} does not exist. Open one with open_candidate first."))?;
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the candidate bot a name.".to_string());
    }
    let why = why.trim();
    if why.is_empty() {
        return Err("Say in one line why this candidate fits.".to_string());
    }
    let has_chief = has_chief_of_staff(conn)?;
    if has_chief && hand.position != "chief-of-staff" {
        // The team talks first. No card until the Chief of Staff endorses.
        conn.execute(
            "UPDATE candidates SET stage = 'awaiting_chief', proposed_by = ?1, proposed_name = ?2, proposed_why = ?3 WHERE id = ?4",
            params![hand.name, name, why, candidate_id],
        )
        .map_err(|e| format!("Could not save the hire proposal: {e}"))?;
        return Ok(HireRequestOutcome::AwaitingChief {
            candidate_id,
            title: candidate.title,
        });
    }
    let approval = propose_hire_conn(conn, hand, candidate_id, name, why)?;
    Ok(HireRequestOutcome::Card(approval))
}

/// Chief of Staff endorses or turns down a hire proposal from the team.
/// Only an endorsed proposal becomes a pending approval card for the owner.
pub fn endorse_hire_conn(
    conn: &Connection,
    hand: &Hand,
    candidate_id: i64,
    decision: &str,
    name: Option<&str>,
    why: Option<&str>,
) -> Result<String, String> {
    if hand.position != "chief-of-staff" {
        return Err("Only the Chief of Staff endorses or turns down a hire proposal.".to_string());
    }
    let candidate = get_candidate_conn(conn, candidate_id)?
        .ok_or_else(|| format!("Candidate {candidate_id} does not exist."))?;
    let decision = decision.trim().to_lowercase();
    match decision.as_str() {
        "endorse" | "approve" | "yes" => {
            let picked_name = name
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    if candidate.proposed_name.trim().is_empty() {
                        None
                    } else {
                        Some(candidate.proposed_name.clone())
                    }
                })
                .ok_or_else(|| "Give the candidate bot a name in endorse_hire.".to_string())?;
            let picked_why = why
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    if candidate.proposed_why.trim().is_empty() {
                        None
                    } else {
                        Some(candidate.proposed_why.clone())
                    }
                })
                .unwrap_or_else(|| candidate.reason.clone());
            let approval = propose_hire_conn(conn, hand, candidate_id, &picked_name, &picked_why)?;
            Ok(format!(
                "Approval #{} is waiting on the owner's card to hire {} as {}. The card says the Chief of Staff agreed.",
                approval.id, picked_name, candidate.title
            ))
        }
        "decline" | "declined" | "no" | "turn down" | "reject" => {
            conn.execute(
                "UPDATE candidates SET stage = 'declined', proposed_by = ?1, proposed_why = ?2 WHERE id = ?3",
                params![hand.name, why.map(|s| s.trim()).unwrap_or("Turned down by the Chief of Staff."), candidate_id],
            )
            .map_err(|e| format!("Could not save the decision: {e}"))?;
            Ok(format!(
                "Turned down candidate #{} for {}. No card goes to the owner.",
                candidate_id, candidate.title
            ))
        }
        other => Err(format!(
            "Unknown decision \"{other}\" for endorse_hire. Use endorse or decline."
        )),
    }
}

/// Candidates waiting for the Chief of Staff, newest first, for the prompt.
pub fn waiting_for_chief(conn: &Connection) -> Result<Vec<Candidate>, String> {
    Ok(list_candidates_conn(conn)?
        .into_iter()
        .filter(|c| c.stage == "awaiting_chief")
        .collect())
}

/// Edit a pending hire card: change the bot's name and/or its role (position).
pub fn edit_hire_conn(conn: &Connection, id: i64, name: Option<&str>, position: Option<&str>, actor: &str) -> Result<Approval, String> {
    let current = get_approval(conn, id)?.ok_or_else(|| format!("Approval {id} does not exist."))?;
    if current.kind != "hire" {
        return Err("This card is not a hire card.".to_string());
    }
    if current.status != "pending" {
        return Err(format!("This approval is already {}. It can no longer be edited.", current.status));
    }
    let mut draft = current.hire.clone().ok_or_else(|| "This hire card has no candidate details.".to_string())?;
    if let Some(raw) = name {
        let clean = raw.trim();
        if clean.is_empty() {
            return Err("Give the hand a name.".to_string());
        }
        if clean.chars().count() > 32 {
            return Err("Keep the name to 32 characters or fewer.".to_string());
        }
        draft.name = clean.to_string();
    }
    if let Some(raw) = position {
        let raw = raw.trim();
        if raw != draft.position {
            let def = find_position(raw).ok_or_else(|| format!("Unknown position: {raw}"))?;
            draft.position = def.id.to_string();
            draft.title = def.title.to_string();
            draft.dept = def.dept.to_string();
            draft.tone = def.tone.to_string();
            draft.duties = def.duties.iter().map(|s| s.to_string()).collect();
            draft.tools = def.tools.iter().map(|s| s.to_string()).collect();
            draft.signoff = def.signoff.iter().map(|s| s.to_string()).collect();
        }
    }
    let title = format!("Hire {} as {}", draft.name, draft.title);
    let content = hire_content(&draft);
    let raw = serde_json::to_string(&draft).map_err(|e| format!("Could not save the hire card: {e}"))?;
    conn.execute(
        "UPDATE approvals SET original_content = CASE WHEN original_content = '' THEN content ELSE original_content END, title = ?1, content = ?2, hire_json = ?3 WHERE id = ?4",
        params![title, content, raw, id],
    )
    .map_err(|e| format!("Could not save the edit: {e}"))?;
    log_approval_action(conn, actor, "edited", Some(id), &format!("Edited hire card to {} as {}", draft.name, draft.title))?;
    crate::db::audit_conn(
        conn,
        actor,
        None,
        "card",
        "edited",
        &format!("Edited the text of hire card #{} \"{}\"", id, current.title),
        "card",
        &id.to_string(),
    )?;
    get_approval(conn, id)?.ok_or_else(|| "The approval could not be read back.".to_string())
}

/// Undo an approved hire within the ten second undo window: remove the new
/// hand, its channel and its welcome line, and put the candidate back.
pub fn undo_hire_conn(conn: &Connection, hand_id: i64, candidate_id: i64, chief_agreed: bool) -> Result<(), String> {
    if let Some(hand) = crate::db::get_hand(conn, hand_id)? {
        let jobs: i64 = conn
            .query_row("SELECT COUNT(*) FROM jobs WHERE owner_id = ?1", params![hand_id], |row| row.get(0))
            .unwrap_or(0);
        if jobs > 0 {
            return Err(format!(
                "{} already has {} on the board, so the hire cannot be undone. Keep the hire.",
                hand.name,
                if jobs == 1 { "a job" } else { "jobs" }
            ));
        }
        let channel = format!("hand-{hand_id}");
        conn.execute("DELETE FROM messages WHERE hand_id = ?1 OR channel = ?2", params![hand_id, channel])
            .map_err(|e| format!("Could not undo the hire messages: {e}"))?;
        conn.execute("DELETE FROM channels WHERE id = ?1", params![channel])
            .map_err(|e| format!("Could not undo the hire channel: {e}"))?;
        conn.execute("DELETE FROM hands WHERE id = ?1", params![hand_id])
            .map_err(|e| format!("Could not undo the hire: {e}"))?;
    }
    conn.execute(
        "UPDATE candidates SET hired = 0, stage = ?1 WHERE id = ?2",
        params![if chief_agreed { "endorsed" } else { "open" }, candidate_id],
    )
    .map_err(|e| format!("Could not undo the candidate: {e}"))?;
    Ok(())
}

/// Called when a hire approval is approved: create the hand through the same
/// path as Hire in the app and welcome it in # general straight away.
pub fn on_hire_approved(conn: &Connection, approval: &Approval, actor: &str) -> Result<Hand, String> {
    let draft = approval
        .hire
        .clone()
        .ok_or_else(|| "This hire card has no candidate details. Discard it and ask the hand to propose the hire again.".to_string())?;
    let role_input = if draft.duties.is_empty() && draft.tone.is_empty() && draft.dept.is_empty() {
        None
    } else {
        Some(CustomRoleInput {
            title: draft.title.clone(),
            dept: draft.dept.clone(),
            duties: draft.duties.clone(),
            tone: draft.tone.clone(),
            tools: draft.tools.clone(),
        })
    };
    let mut hand = hire_hand_with_role_conn(conn, &draft.name, &draft.position, "", role_input.as_ref())?;
    // The hand that proposed the hire is the one credited on the org chart;
    // when a Chief of Staff endorsed it, the original proposer still counts.
    let proposer = get_candidate_conn(conn, draft.candidate_id)?
        .map(|c| c.proposed_by.trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| approval.hand_name.trim().to_string());
    conn.execute(
        "UPDATE hands SET hired_by = ?1 WHERE id = ?2",
        params![proposer, hand.id],
    )
    .map_err(|e| format!("Could not save who hired the hand: {e}"))?;
    hand.hired_by = proposer;
    conn.execute("UPDATE candidates SET hired = 1, stage = 'hired' WHERE id = ?1", params![draft.candidate_id])
        .map_err(|e| format!("Could not update the candidate: {e}"))?;
    let first_duty = hand.duties.first().cloned().unwrap_or_else(|| "I am ready for work.".to_string());
    let welcome = format!(
        "Hi, I'm {} — your new {}. {}. {} Ask me anything in my channel or on the board.",
        hand.name,
        hand.title,
        first_duty,
        format!("{} approved my hire", actor)
    );
    insert_message(conn, "general", "hand", &hand.name, Some(hand.id), &welcome)?;
    Ok(hand)
}

/// Folder-level edit used by the Tauri command and the UI.
pub fn edit_hire_approval(
    folder: &Path,
    id: i64,
    name: Option<&str>,
    position: Option<&str>,
    actor: &str,
) -> Result<crate::models::CompanyState, String> {
    let conn = crate::db::open_db(folder)?;
    edit_hire_conn(&conn, id, name, position, actor)?;
    crate::machines::provision_machines(&conn, folder, actor)?;
    crate::db::load_state_conn(&conn, folder)
}
