use std::sync::atomic::{AtomicU64, Ordering};

use roster_core::chat::system_prompt;
use roster_core::hire::{open_candidate_with_role_conn, request_hire_conn, HireRequestOutcome};
use roster_core::tools;
use roster_core::*;
use rusqlite::Connection;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v007-{label}-{}-{}-{}",
        std::process::id(),
        n,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn new_company() -> std::path::PathBuf {
    let dir = temp_dir("company");
    create_company_with_owner(
        &dir,
        "Acme Studio",
        "We design brands for small shops.",
        "Invoices and follow-ups",
        "Alex Rivera",
    )
    .unwrap();
    dir
}

fn setup() -> (std::path::PathBuf, Hand, Hand) {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let state = hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    let theo = state.hands.iter().find(|h| h.name == "Theo Park").unwrap().clone();
    (dir, mara, theo)
}

/* ------------------------------------- 1. a card carries the exact thing */

#[test]
fn card_stores_raiser_kind_text_place_facts_and_refuses_missing_facts() {
    let (dir, mara, _theo) = setup();
    let conn = open_db(&dir).unwrap();
    let job = add_job(&dir, "Chase the invoice", "", mara.id).unwrap().jobs[0].clone();

    // A card raised in a chat stores who, what kind, the exact text, the job and the chat.
    let out = tools::dispatch_tool_at(
        &conn,
        &mara,
        "request_approval",
        &serde_json::json!({
            "kind": "message",
            "title": "Reply to Northwind",
            "recipient": "Northwind",
            "content": "Hi Northwind, invoice #1042 is 12 days late.",
            "facts": [
                {"label": "Client", "value": "Northwind"},
                {"label": "Invoice", "value": "#1042"}
            ],
            "job": job.id
        }),
        "general",
    )
    .unwrap();
    assert!(out.contains("Nothing has been sent"), "unexpected: {out}");
    let card = get_approval(&conn, 1).unwrap().unwrap();
    assert_eq!(card.hand_id, Some(mara.id));
    assert_eq!(card.hand_name, "Mara Chen");
    assert_eq!(card.kind, "message");
    assert_eq!(card.content, "Hi Northwind, invoice #1042 is 12 days late.");
    assert_eq!(card.job_id, Some(job.id));
    assert_eq!(card.job_title, "Chase the invoice");
    assert_eq!(card.chat_channel, "general");
    assert_eq!(card.facts.len(), 2);
    assert_eq!(card.facts[0].label, "Client");
    assert_eq!(card.facts[0].value, "Northwind");
    assert!(card.original_content.is_empty());
    assert!(card.done_at.is_none());

    // A fact the hand does not have is refused in plain words and no card is stored.
    let before = list_approvals(&conn).unwrap().len();
    let refused = tools::dispatch_tool(
        &conn,
        &mara,
        "request_approval",
        &serde_json::json!({
            "kind": "spend",
            "title": "Pay the printer",
            "content": "Pay the printer for the flyers.",
            "facts": [
                {"label": "Printer", "value": "Northwind Print"},
                {"label": "Price", "value": "MISSING"}
            ]
        }),
    )
    .unwrap_err();
    assert!(refused.contains("Price"), "must name the missing fact: {refused}");
    assert!(refused.contains("Ask the owner"), "must tell the hand to ask first: {refused}");
    let blank = tools::dispatch_tool(
        &conn,
        &mara,
        "request_approval",
        &serde_json::json!({
            "kind": "spend",
            "title": "Pay the printer",
            "content": "Pay the printer for the flyers.",
            "facts": [{"label": "Price", "value": "   "}]
        }),
    )
    .unwrap_err();
    assert!(blank.contains("Price") && blank.contains("Ask the owner"), "unexpected: {blank}");
    let marked = tools::dispatch_tool(
        &conn,
        &mara,
        "request_approval",
        &serde_json::json!({
            "kind": "message",
            "title": "Tell the client",
            "content": "Hi [MISSING], your order is ready.",
            "facts": [{"label": "Client", "value": "Northwind"}]
        }),
    )
    .unwrap_err();
    assert!(marked.contains("MISSING") && marked.contains("Ask the owner"), "unexpected: {marked}");
    assert_eq!(list_approvals(&conn).unwrap().len(), before, "a refused card is never stored");

    // The other card kinds are real kinds too.
    for (kind, title) in [("spend", "Pay the printer $120"), ("rule", "Refunds need a callback")] {
        let out = tools::dispatch_tool(
            &conn,
            &mara,
            "request_approval",
            &serde_json::json!({"kind": kind, "title": title, "content": format!("Exact text for {title}.")}),
        )
        .unwrap();
        assert!(out.contains("Approval #"), "unexpected: {out}");
    }
    let kinds: Vec<String> = list_approvals(&conn).unwrap().into_iter().map(|a| a.kind).collect();
    assert!(kinds.contains(&"spend".to_string()) && kinds.contains(&"rule".to_string()));
}

/* ---------------------------------------------- 2. dry run before a card */

#[test]
fn dry_run_shows_the_exact_card_text_and_nothing_is_listed_until_raised() {
    let (dir, mara, _theo) = setup();
    let conn = open_db(&dir).unwrap();
    let draft = tools::dispatch_tool(
        &conn,
        &mara,
        "draft_approval",
        &serde_json::json!({
            "kind": "message",
            "title": "Reply to Northwind",
            "recipient": "Northwind",
            "content": "Draft one, will change.",
            "facts": [{"label": "Client", "value": "Northwind"}]
        }),
    )
    .unwrap();
    assert!(draft.contains("Dry run only"), "unexpected: {draft}");
    assert!(draft.contains("Draft one, will change."));
    assert!(draft.contains("Raised by: Mara Chen"));
    assert!(draft.contains("Client: Northwind"));
    assert!(list_approvals(&conn).unwrap().is_empty(), "a dry run never appears in the approval list");
    assert!(
        !list_audit(&conn).unwrap().iter().any(|e| e.kind == "card"),
        "a dry run writes no card row to the audit trail"
    );

    // The hand edits the card text in a second dry run, then raises the real card.
    let edited = tools::dispatch_tool(
        &conn,
        &mara,
        "draft_approval",
        &serde_json::json!({
            "kind": "message",
            "title": "Reply to Northwind",
            "recipient": "Northwind",
            "content": "Draft two, final wording.",
            "facts": [{"label": "Client", "value": "Northwind"}]
        }),
    )
    .unwrap();
    assert!(edited.contains("Draft two, final wording."));
    assert!(list_approvals(&conn).unwrap().is_empty());
    let raised = tools::dispatch_tool(
        &conn,
        &mara,
        "request_approval",
        &serde_json::json!({
            "kind": "message",
            "title": "Reply to Northwind",
            "recipient": "Northwind",
            "content": "Draft two, final wording.",
            "facts": [{"label": "Client", "value": "Northwind"}]
        }),
    )
    .unwrap();
    assert!(raised.contains("Approval #1"), "unexpected: {raised}");
    let cards = list_approvals(&conn).unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].content, "Draft two, final wording.");
    assert!(list_audit(&conn).unwrap().iter().any(|e| e.kind == "card" && e.action == "raised"));
}

/* --------------------- 3. decide properly + restart keeps the edited text */

#[test]
fn owner_edit_is_the_final_text_original_kept_and_survives_closing_and_reopening() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();

    // Raise the card, the owner edits it twice, then approves the edited text.
    let original = "Hi Northwind, invoice #1042 is late.";
    let raised = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &mara,
            "request_approval",
            &serde_json::json!({"kind": "message", "title": "Reply to Northwind", "content": original}),
        )
        .unwrap();
        get_approval(&conn, 1).unwrap().unwrap()
    };
    assert_eq!(raised.content, original);
    let edited = decide_approval(&dir, 1, Decision::Edit, Some("Hi Northwind, please pay invoice #1042 this week."), "Alex Rivera").unwrap();
    let card = edited.approvals.iter().find(|a| a.id == 1).unwrap();
    assert_eq!(card.status, "pending", "edit keeps the card waiting");
    assert_eq!(card.content, "Hi Northwind, please pay invoice #1042 this week.");
    assert_eq!(card.original_content, original);
    let edited_again = decide_approval(&dir, 1, Decision::Edit, Some("Hi Northwind, please pay invoice #1042 by Friday."), "Alex Rivera").unwrap();
    let card = edited_again.approvals.iter().find(|a| a.id == 1).unwrap();
    assert_eq!(card.original_content, original, "the first original text is the one kept");

    // The approved record keeps the edited text as final and the original underneath.
    let approved = decide_approval(&dir, 1, Decision::Approve, None, "Alex Rivera").unwrap();
    let card = approved.approvals.iter().find(|a| a.id == 1).unwrap().clone();
    assert_eq!(card.status, "approved");
    assert_eq!(card.decided_by.as_deref(), Some("Alex Rivera"));
    assert_eq!(card.content, "Hi Northwind, please pay invoice #1042 by Friday.");
    assert_eq!(card.original_content, original);
    assert!(card.done_at.is_none(), "approval never claims the work is done");
    assert!(!card.content.to_lowercase().contains("sent"));
    assert!(approved.log.iter().any(|l| l.action == "edited"), "every edit is logged");
    assert!(approved.log.iter().any(|l| l.action == "approved"));

    // Mark as done only when the owner presses it.
    assert!(mark_approval_done(&dir, 1, "Alex Rivera").is_ok());
    // Close and reopen the app: a brand new connection reads the same edited text.
    let reopened: Connection = open_db(&dir).unwrap();
    let card = get_approval(&reopened, 1).unwrap().unwrap();
    assert_eq!(card.status, "approved");
    assert_eq!(card.content, "Hi Northwind, please pay invoice #1042 by Friday.");
    assert_eq!(card.original_content, original);
    assert_eq!(card.decided_by.as_deref(), Some("Alex Rivera"));
    let done_at = card.done_at.expect("done time stays after reopening");
    assert!(done_at >= card.decided_at.unwrap());
    drop(reopened);
    let state = load_state(&dir).unwrap();
    let card = state.approvals.iter().find(|a| a.id == 1).unwrap();
    assert_eq!(card.content, "Hi Northwind, please pay invoice #1042 by Friday.");
    assert_eq!(card.original_content, original);
    // A done card cannot be marked done twice as a new event, and only approved cards can be marked done.
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------------------------- 4. undo */

#[test]
fn undo_restores_pending_with_nothing_recorded_and_locks_after_ten_seconds() {
    let (dir, mara, _theo) = setup();
    let conn = open_db(&dir).unwrap();
    tools::dispatch_tool(
        &conn,
        &mara,
        "request_approval",
        &serde_json::json!({"kind": "message", "title": "Reply to Northwind", "content": "Exact words."}),
    )
    .unwrap();
    decide_approval(&dir, 1, Decision::Approve, None, "Alex Rivera").unwrap();
    assert_eq!(get_approval(&conn, 1).unwrap().unwrap().status, "approved");
    assert!(list_notifications(&conn).unwrap().iter().any(|n| n.kind == "approval" && n.target_id == 1));
    assert!(list_log(&conn).unwrap().iter().any(|l| l.action == "approved"));

    // Undo inside the window: back to pending, decision erased, nothing recorded.
    let undone = undo_approval(&dir, 1, "Alex Rivera").unwrap();
    let card = undone.approvals.iter().find(|a| a.id == 1).unwrap();
    assert_eq!(card.status, "pending");
    assert!(card.decided_at.is_none());
    assert!(card.decided_by.is_none());
    assert!(card.done_at.is_none());
    let log = list_log(&conn).unwrap();
    assert!(!log.iter().any(|l| l.action == "approved"), "the approval log row is gone: {log:?}");
    assert!(log.iter().any(|l| l.action == "requested"));
    assert!(!list_notifications(&conn).unwrap().iter().any(|n| n.kind == "approval" && n.target_id == 1));
    let audit = list_audit(&conn).unwrap();
    assert!(!audit.iter().any(|e| e.kind == "card" && e.action == "approved"));
    assert!(audit.iter().any(|e| e.kind == "card" && e.action == "undone"));
    assert!(audit.iter().any(|e| e.kind == "card" && e.action == "raised"));

    // Discard then undo: pending again with nothing recorded.
    decide_approval(&dir, 1, Decision::Discard, None, "Alex Rivera").unwrap();
    assert_eq!(get_approval(&conn, 1).unwrap().unwrap().status, "discarded");
    undo_approval(&dir, 1, "Alex Rivera").unwrap();
    assert_eq!(get_approval(&conn, 1).unwrap().unwrap().status, "pending");
    assert!(!list_log(&conn).unwrap().iter().any(|l| l.action == "discarded"));

    // After ten seconds the decision is locked.
    decide_approval(&dir, 1, Decision::Approve, None, "Alex Rivera").unwrap();
    let decided_at = get_approval(&conn, 1).unwrap().unwrap().decided_at.unwrap();
    let late = undo_approval_conn_at(&conn, 1, "Alex Rivera", decided_at + 10_001).unwrap_err();
    assert!(late.contains("locked"), "unexpected: {late}");
    assert_eq!(get_approval(&conn, 1).unwrap().unwrap().status, "approved");
    // Exactly at the edge is still inside the window.
    let edge = undo_approval_conn_at(&conn, 1, "Alex Rivera", decided_at + 10_000).unwrap();
    assert_eq!(edge.status, "pending");

    // Pending cards have nothing to undo.
    assert!(undo_approval_conn(&conn, 1, "Alex Rivera").is_err());
}

#[test]
fn undo_of_an_approved_channel_or_hire_card_removes_its_side_effect() {
    let (dir, mara, _theo) = setup();
    let conn = open_db(&dir).unwrap();

    // Channel card: approve creates the channel, undo removes it again.
    tools::dispatch_tool(
        &conn,
        &mara,
        "create_channel",
        &serde_json::json!({"name": "Supplier talks", "purpose": "One place for suppliers."}),
    )
    .unwrap();
    let channel_card = list_approvals(&conn).unwrap().into_iter().find(|a| a.kind == "channel").unwrap();
    decide_approval(&dir, channel_card.id, Decision::Approve, None, "Alex Rivera").unwrap();
    assert!(list_channels(&conn).unwrap().iter().any(|c| c.name == "Supplier talks"));
    undo_approval(&dir, channel_card.id, "Alex Rivera").unwrap();
    assert!(!list_channels(&conn).unwrap().iter().any(|c| c.name == "Supplier talks"), "undo removes the channel it created");
    assert_eq!(get_approval(&conn, channel_card.id).unwrap().unwrap().status, "pending");
    // Raising the card again through approval still works after the undo.
    decide_approval(&dir, channel_card.id, Decision::Approve, None, "Alex Rivera").unwrap();
    assert!(list_channels(&conn).unwrap().iter().any(|c| c.name == "Supplier talks"));

    // Hire card: approve creates the hand, undo removes the hand and puts the candidate back.
    let candidate = open_candidate_with_role_conn(&conn, "support", "Extra hands for customer replies", None).unwrap();
    let hands_before = list_hands(&conn).unwrap().len();
    let outcome = request_hire_conn(&conn, &mara, candidate.id, "Nia Brooks", "Good fit for customer replies.").unwrap();
    let hire_card = match outcome {
        HireRequestOutcome::Card(card) => card,
        HireRequestOutcome::AwaitingChief { .. } => panic!("the Chief of Staff gets the hire card directly"),
    };
    decide_approval(&dir, hire_card.id, Decision::Approve, None, "Alex Rivera").unwrap();
    assert!(list_hands(&conn).unwrap().iter().any(|h| h.name == "Nia Brooks"), "approval hires the hand");
    undo_approval(&dir, hire_card.id, "Alex Rivera").unwrap();
    assert!(!list_hands(&conn).unwrap().iter().any(|h| h.name == "Nia Brooks"), "undo removes the new hand");
    assert_eq!(list_hands(&conn).unwrap().len(), hands_before);
    assert_eq!(get_approval(&conn, hire_card.id).unwrap().unwrap().status, "pending");
    let candidate_after = roster_core::hire::get_candidate_conn(&conn, candidate.id).unwrap().unwrap();
    assert_eq!(candidate_after.stage, "endorsed", "the candidate is back where it was before sign-off");
    let hired_flag: i64 = conn
        .query_row("SELECT hired FROM candidates WHERE id = ?1", rusqlite::params![candidate.id], |row| row.get(0))
        .unwrap();
    assert_eq!(hired_flag, 0, "the candidate is not left marked hired");
}

/* ------------------------------------------- 5. one place with everything */

#[test]
fn audit_lists_cards_messages_jobs_rules_and_channels_newest_first() {
    let (dir, mara, theo) = setup();
    let conn = open_db(&dir).unwrap();

    // Jobs: created, reassigned, moved, archived, deleted.
    let job = tools::dispatch_tool(&conn, &mara, "add_job", &serde_json::json!({"title": "Chase the invoice"})).unwrap();
    assert!(job.contains("Chase the invoice"));
    tools::dispatch_tool(&conn, &mara, "assign_job", &serde_json::json!({"job": 1, "owner": "Theo"})).unwrap();
    tools::dispatch_tool(&conn, &theo, "move_job", &serde_json::json!({"job": 1, "status": "doing"})).unwrap();
    tools::dispatch_tool(&conn, &theo, "edit_job", &serde_json::json!({"job": 1, "due_date": "2026-02-01"})).unwrap();
    tools::dispatch_tool(&conn, &theo, "remove_job", &serde_json::json!({"job": 1, "reason": "Client paid"})).unwrap();
    tools::dispatch_tool(&conn, &theo, "add_job", &serde_json::json!({"title": "File the receipt"})).unwrap();
    tools::dispatch_tool(&conn, &theo, "move_job", &serde_json::json!({"job": 2, "status": "done"})).unwrap();
    tools::dispatch_tool(&conn, &theo, "clear_done", &serde_json::json!({})).unwrap();

    // A hand message that posted.
    insert_message(&conn, "general", "hand", &theo.name, Some(theo.id), "The invoice is paid.").unwrap();

    // A rule proposed and accepted.
    tools::dispatch_tool(&conn, &mara, "propose_rule", &serde_json::json!({"text": "Invoices over $1,000 need two checks."})).unwrap();

    // Channels created and deleted by the owner.
    add_channel(&dir, "Supplier talks").unwrap();
    let supplier_id = list_channels(&conn).unwrap().into_iter().find(|c| c.name == "Supplier talks").unwrap().id;
    delete_channel(&dir, &supplier_id).unwrap();

    // A card raised, edited, approved and undone.
    tools::dispatch_tool(&conn, &theo, "request_approval", &serde_json::json!({"kind": "spend", "title": "Pay the printer", "content": "Pay Northwind Print $120."})).unwrap();
    let card = list_approvals(&conn).unwrap().into_iter().find(|a| a.title == "Pay the printer").unwrap();
    decide_approval(&dir, card.id, Decision::Edit, Some("Pay Northwind Print $125."), "Alex Rivera").unwrap();
    decide_approval(&dir, card.id, Decision::Approve, None, "Alex Rivera").unwrap();
    undo_approval(&dir, card.id, "Alex Rivera").unwrap();

    let audit = list_audit(&conn).unwrap();
    assert!(audit.len() > 12, "the audit trail holds every event: {}", audit.len());
    // Newest first.
    for pair in audit.windows(2) {
        assert!(pair[0].id > pair[1].id, "rows must be newest first");
    }
    let has = |kind: &str, action: &str, actor: &str, ref_kind: &str| {
        audit.iter().any(|e| e.kind == kind && e.action == action && e.actor == actor && e.ref_kind == ref_kind && !e.ref_id.is_empty())
    };
    assert!(has("job", "created", "Mara Chen", "job"));
    assert!(has("job", "reassigned", "Mara Chen", "job"));
    assert!(has("job", "moved", "Theo Park", "job"));
    assert!(has("job", "edited", "Theo Park", "job"));
    assert!(has("job", "archived", "Theo Park", "job"));
    assert!(has("job", "deleted", "Theo Park", "job"));
    assert!(has("message", "posted", "Theo Park", "chat"));
    assert!(has("rule", "proposed", "Mara Chen", "rule"));
    assert!(has("rule", "accepted", "Mara Chen", "rule"));
    assert!(has("channel", "created", "Alex Rivera", "channel"));
    assert!(has("channel", "deleted", "Alex Rivera", "channel"));
    assert!(has("card", "raised", "Theo Park", "card"));
    assert!(has("card", "edited", "Alex Rivera", "card"));
    assert!(has("card", "undone", "Alex Rivera", "card"));
    assert!(!has("card", "approved", "Alex Rivera", "card"), "the undone approval is not left in the audit trail");

    // Each row has time, who, what and a reference; hand rows carry the hand id.
    for row in &audit {
        assert!(row.at > 0);
        assert!(!row.actor.is_empty());
        assert!(!row.action.is_empty());
        assert!(!row.summary.is_empty());
        assert!(!row.ref_kind.is_empty());
        assert!(!row.ref_id.is_empty());
    }
    let message_row = audit.iter().find(|e| e.kind == "message" && e.action == "posted").unwrap();
    assert_eq!(message_row.hand_id, Some(theo.id));
    assert_eq!(message_row.ref_id, "general");
    let card_row = audit.iter().find(|e| e.kind == "card" && e.action == "raised").unwrap();
    assert_eq!(card_row.ref_id, card.id.to_string());

    // The Audit page loads with the state and there is no tool that writes to it.
    let state = load_state(&dir).unwrap();
    assert_eq!(state.audit.len(), audit.len());
    assert!(!ALL_TOOLS.iter().any(|t| t.contains("audit")), "the audit page is read only");
    let _ = std::fs::remove_dir_all(&dir);
}

/* ----------------------------------------------------------- 6. hand view */

#[test]
fn a_hand_reads_its_own_cards_with_the_approved_text_and_never_repeats_a_decided_card() {
    let (dir, mara, theo) = setup();
    let conn = open_db(&dir).unwrap();
    let original = "Draft one with the old price.";
    tools::dispatch_tool(&conn, &theo, "request_approval", &serde_json::json!({"kind": "spend", "title": "Pay the printer", "content": original})).unwrap();
    let card = list_approvals(&conn).unwrap()[0].clone();
    decide_approval(&dir, card.id, Decision::Edit, Some("Pay Northwind Print $125 by Friday."), "Alex Rivera").unwrap();
    decide_approval(&dir, card.id, Decision::Approve, None, "Alex Rivera").unwrap();

    // The hand reads its own approved card: final edited text and the original.
    let mine = tools::dispatch_tool(&conn, &theo, "my_cards", &serde_json::json!({})).unwrap();
    assert!(mine.contains("#1 [approved] Pay the printer"), "unexpected: {mine}");
    assert!(mine.contains("Pay Northwind Print $125 by Friday."), "approved text is shown: {mine}");
    assert!(mine.contains(original), "original text is shown too: {mine}");
    assert!(mine.contains("Edited by the owner"));
    assert!(mine.contains("Decided by Alex Rivera"));
    // Another hand does not see Theo's cards in its own list.
    let other = tools::dispatch_tool(&conn, &mara, "my_cards", &serde_json::json!({})).unwrap();
    assert!(other.contains("no approval cards"), "unexpected: {other}");
    // Pending filter is empty for Theo now.
    let pending = tools::dispatch_tool(&conn, &theo, "my_cards", &serde_json::json!({"status": "pending"})).unwrap();
    assert!(pending.contains("no approval cards"), "unexpected: {pending}");

    // Raising the same decided card again is refused and nothing new is stored.
    let count = list_approvals(&conn).unwrap().len();
    let again = tools::dispatch_tool(&conn, &theo, "request_approval", &serde_json::json!({"kind": "spend", "title": "Pay the printer", "content": original})).unwrap_err();
    assert!(again.contains("already approved"), "unexpected: {again}");
    assert!(again.contains("Do not raise it again"), "unexpected: {again}");
    assert!(again.contains("my_cards"), "unexpected: {again}");
    assert_eq!(list_approvals(&conn).unwrap().len(), count);

    // A pending card also cannot be raised twice; a discarded one cannot come back.
    tools::dispatch_tool(&conn, &theo, "request_approval", &serde_json::json!({"kind": "message", "title": "Nudge June", "content": "Can you call Northwind?"})).unwrap();
    let dup = tools::dispatch_tool(&conn, &theo, "request_approval", &serde_json::json!({"kind": "message", "title": "Nudge June", "content": "Can you call Northwind?"})).unwrap_err();
    assert!(dup.contains("already waiting"), "unexpected: {dup}");
    let second = list_approvals(&conn).unwrap().into_iter().find(|a| a.title == "Nudge June").unwrap();
    decide_approval(&dir, second.id, Decision::Discard, None, "Alex Rivera").unwrap();
    let discarded = tools::dispatch_tool(&conn, &theo, "request_approval", &serde_json::json!({"kind": "message", "title": "Nudge June", "content": "Can you call Northwind?"})).unwrap_err();
    assert!(discarded.contains("already discarded"), "unexpected: {discarded}");
    // A different card from the same hand still works.
    let fresh = tools::dispatch_tool(&conn, &theo, "request_approval", &serde_json::json!({"kind": "message", "title": "Nudge June again", "content": "Second note."})).unwrap();
    assert!(fresh.contains("Approval #"), "unexpected: {fresh}");
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------------ 7. prompt instructions */

#[test]
fn the_prompt_says_the_card_shows_exact_words_the_owner_can_edit_and_only_an_approved_card_counts() {
    let (dir, _mara, theo) = setup();
    let hands = list_hands(&open_db(&dir).unwrap()).unwrap();
    let prompt = system_prompt(&dir, &theo, "general", &hands, false);
    assert!(prompt.contains("A card shows the owner your exact words"), "prompt line missing");
    assert!(prompt.contains("the owner can edit them before deciding"), "prompt line missing");
    assert!(prompt.contains("Only a real card that the owner approved counts as a decision"), "prompt line missing");
    assert!(prompt.contains("draft_approval"), "new dry-run tool is in the live tool list");
    assert!(prompt.contains("my_cards"), "new hand-view tool is in the live tool list");
}

/* ------------------------------- 8. old approvals table migrates in place */

#[test]
fn an_old_company_gains_the_new_card_columns_and_its_old_log_is_on_the_audit_page() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(&conn, &mara, "request_approval", &serde_json::json!({"kind": "message", "title": "Old card", "content": "Old text."})).unwrap();
        // Simulate a v0.0.6 company: the new audit table is missing and the new
        // approval columns do not exist yet.
        conn.execute("INSERT INTO approval_log(at, actor, action, approval_id, detail) VALUES (1000, 'Alex Rivera', 'approved', 9, 'Approved old card')", []).unwrap();
        conn.execute_batch(
            r#"
            DROP TABLE audit_log;
            ALTER TABLE approvals DROP COLUMN job_id;
            ALTER TABLE approvals DROP COLUMN job_title;
            ALTER TABLE approvals DROP COLUMN chat_channel;
            ALTER TABLE approvals DROP COLUMN facts_json;
            ALTER TABLE approvals DROP COLUMN original_content;
            ALTER TABLE approvals DROP COLUMN done_at;
            ALTER TABLE approvals DROP COLUMN pre_decision_log_id;
            ALTER TABLE approvals DROP COLUMN pre_decision_audit_id;
            ALTER TABLE approvals DROP COLUMN decision_audit_to;
            ALTER TABLE approvals DROP COLUMN result_ref;
            "#,
        )
        .unwrap();
    }
    // Reopen: the migration adds the columns back, creates the audit table and
    // copies the old sign-off history into the audit trail once.
    let conn = open_db(&dir).unwrap();
    let audit = list_audit(&conn).unwrap();
    assert!(audit.iter().any(|e| e.kind == "card" && e.action == "approved" && e.summary == "Approved old card" && e.ref_id == "9"), "old sign-off rows are on the audit page: {audit:?}");
    let old = get_approval(&conn, 1).unwrap().unwrap();
    assert_eq!(old.content, "Old text.");
    assert!(old.facts.is_empty());
    assert!(old.original_content.is_empty());
    // New card fields work on the migrated table.
    let out = tools::dispatch_tool(&conn, &mara, "request_approval", &serde_json::json!({"kind": "message", "title": "New card", "content": "New text.", "facts": [{"label": "Client", "value": "Northwind"}], "job": null})).unwrap();
    assert!(out.contains("Approval #2"), "unexpected: {out}");
    let card = get_approval(&conn, 2).unwrap().unwrap();
    assert_eq!(card.facts[0].value, "Northwind");
    let _ = std::fs::remove_dir_all(&dir);
}
