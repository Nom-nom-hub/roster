//! Hiring by hands: open a candidate bot for a real position, interview it
//! through the model, and bring Teck one approval card. Approving the card
//! creates the hand through the same path as Hire in the app.

use std::path::Path;

use futures_util::StreamExt;
use rusqlite::{params, Connection, OptionalExtension, Row};
use tokio_util::sync::CancellationToken;

use crate::db::{
    get_approval, hire_hand_conn, insert_message, log_approval_action, now_ms,
    request_approval_conn,
};
use crate::models::{Approval, Candidate, Hand, HireDraft, InterviewQa, Settings};
use crate::positions::{find_position, POSITIONS};
use crate::provider::{ChatProvider, ChatRequest, OpenAiCompat, ProviderEvent, WireMessage};

fn candidate_from_row(row: &Row<'_>) -> rusqlite::Result<Candidate> {
    let interview_raw: String = row.get(5)?;
    let position: String = row.get(1)?;
    let title = find_position(&position).map(|p| p.title.to_string()).unwrap_or_else(|| position.clone());
    Ok(Candidate {
        id: row.get(0)?,
        position,
        title,
        reason: row.get(2)?,
        profile: row.get(3)?,
        interview: serde_json::from_str(&interview_raw).unwrap_or_default(),
        created_at: row.get(4)?,
        stage: row.get(6)?,
        proposed_by: row.get(7)?,
        proposed_name: row.get(8)?,
        proposed_why: row.get(9)?,
    })
}

pub fn get_candidate_conn(conn: &Connection, id: i64) -> Result<Option<Candidate>, String> {
    conn.query_row(
        "SELECT id, position, reason, profile, created_at, interview, stage, proposed_by, proposed_name, proposed_why FROM candidates WHERE id = ?1",
        params![id],
        candidate_from_row,
    )
    .optional()
    .map_err(|e| format!("Could not read the candidate: {e}"))
}

pub fn list_candidates_conn(conn: &Connection) -> Result<Vec<Candidate>, String> {
    let mut stmt = conn
        .prepare("SELECT id, position, reason, profile, created_at, interview, stage, proposed_by, proposed_name, proposed_why FROM candidates ORDER BY id")
        .map_err(|e| format!("Could not read candidates: {e}"))?;
    let rows = stmt
        .query_map([], candidate_from_row)
        .map_err(|e| format!("Could not read candidates: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read candidates: {e}"))
}

fn candidate_profile(def: &crate::positions::PositionDef, reason: &str) -> String {
    let duties = def.duties.join(" ");
    let reason = reason.trim();
    if reason.is_empty() {
        format!("Candidate bot for {} ({}). Duties: {}", def.title, def.dept, duties)
    } else {
        format!("Candidate bot for {} ({}). Opened because: {}. Duties: {}", def.title, def.dept, reason, duties)
    }
}

/// Create a candidate bot for one of the six real positions. It is not on the
/// roster yet and has no channel.
pub fn open_candidate_conn(conn: &Connection, position: &str, reason: &str) -> Result<Candidate, String> {
    let def = find_position(position.trim())
        .ok_or_else(|| format!("Unknown position: {position}. Use one of: {}.", position_ids().join(", ")))?;
    let reason = reason.trim();
    if reason.chars().count() > 280 {
        return Err("Keep the reason for a candidate to 280 characters or fewer.".to_string());
    }
    let profile = candidate_profile(def, reason);
    let now = now_ms();
    conn.execute(
        "INSERT INTO candidates(position, reason, profile, created_at, interview, hired, stage) VALUES (?1, ?2, ?3, ?4, '[]', 0, 'open')",
        params![def.id, reason, profile, now],
    )
    .map_err(|e| format!("Could not open the candidate: {e}"))?;
    let id = conn.last_insert_rowid();
    get_candidate_conn(conn, id)?.ok_or_else(|| "The candidate could not be read back.".to_string())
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
    if !hand.tools.iter().any(|t| t == "ask_candidate") {
        return Err("Refused: the ask_candidate tool is not on your record.".to_string());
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
    let def = find_position(&candidate.position).ok_or_else(|| "That candidate has an unknown position.".to_string())?;
    if settings.api_key.trim().is_empty() && !crate::chat::is_local_endpoint(&settings.base_url) {
        return Err("No API key yet. The candidate cannot be interviewed without a model call.".to_string());
    }
    let model = if hand.model.trim().is_empty() { settings.model.clone() } else { hand.model.clone() };
    let system = format!(
        "You are a candidate bot being interviewed inside the Roster desktop app for the {title} position at {company}. You are a bot, not a human, and you live in this app if hired. The company does: {does}.\nYour duties would be:\n{duties}\nYour sign-off rules would be:\n{signoff}\nAnswer the interviewer's question in character, in two to four sentences of plain text. No numbered lists, no markdown. Never invent services, salaries, websites or tools you would not have.",
        title = def.title,
        company = company_name,
        does = company_does,
        duties = def.duties.iter().map(|d| format!("- {d}")).collect::<Vec<_>>().join("\n"),
        signoff = def.signoff.iter().map(|d| format!("- {d}")).collect::<Vec<_>>().join("\n"),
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
    let mut out = format!(
        "Hire: {}\nRole: {} ({})\nWhy: {}\n",
        draft.name,
        draft.title,
        draft.position,
        if draft.why.trim().is_empty() { "(no reason given)" } else { draft.why.trim() }
    );
    if draft.chief_agreed {
        out.push_str("Chief of Staff agreed.\n");
    }
    if let Some(def) = find_position(&draft.position) {
        out.push_str("\nDuties:\n");
        for duty in def.duties {
            out.push_str(&format!("- {duty}\n"));
        }
        out.push_str("Sign-off rules:\n");
        for rule in def.signoff {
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
    let def = find_position(&candidate.position).ok_or_else(|| "That candidate has an unknown position.".to_string())?;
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
                    "Candidate #{candidate_id} already has a hire card (#{} {}) waiting for Teck. Ask about another candidate or wait for his answer.",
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
        title: def.title.to_string(),
        why: why.to_string(),
        profile: candidate.profile.clone(),
        interview: candidate.interview.clone(),
        chief_agreed,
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

/// What happens when a hand asks for a hire: either a card may go to Teck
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
/// Only an endorsed proposal becomes a pending approval card for Teck.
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
                "Approval #{} is waiting on Teck's card to hire {} as {}. The card says the Chief of Staff agreed.",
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
                "Turned down candidate #{} for {}. No card goes to Teck.",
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
        let def = find_position(raw.trim()).ok_or_else(|| format!("Unknown position: {raw}"))?;
        draft.position = def.id.to_string();
        draft.title = def.title.to_string();
    }
    let title = format!("Hire {} as {}", draft.name, draft.title);
    let content = hire_content(&draft);
    let raw = serde_json::to_string(&draft).map_err(|e| format!("Could not save the hire card: {e}"))?;
    conn.execute(
        "UPDATE approvals SET title = ?1, content = ?2, hire_json = ?3 WHERE id = ?4",
        params![title, content, raw, id],
    )
    .map_err(|e| format!("Could not save the edit: {e}"))?;
    log_approval_action(conn, actor, "edited", Some(id), &format!("Edited hire card to {} as {}", draft.name, draft.title))?;
    get_approval(conn, id)?.ok_or_else(|| "The approval could not be read back.".to_string())
}

/// Called when a hire approval is approved: create the hand through the same
/// path as Hire in the app and welcome it in # general straight away.
pub fn on_hire_approved(conn: &Connection, approval: &Approval, actor: &str) -> Result<Hand, String> {
    let draft = approval
        .hire
        .clone()
        .ok_or_else(|| "This hire card has no candidate details. Discard it and ask the hand to propose the hire again.".to_string())?;
    let hand = hire_hand_conn(conn, &draft.name, &draft.position, "")?;
    conn.execute("UPDATE candidates SET hired = 1, stage = 'hired' WHERE id = ?1", params![draft.candidate_id])
        .map_err(|e| format!("Could not update the candidate: {e}"))?;
    let first_duty = hand.duties.first().cloned().unwrap_or_else(|| "I am ready for work.".to_string());
    let welcome = format!(
        "Hi Teck, I'm {} — your new {}. {}. {} Ask me anything in my channel or on the board.",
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
    crate::db::load_state_conn(&conn, folder)
}
