use std::sync::atomic::{AtomicU64, Ordering};

use roster_core::*;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_company() -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-core-test-{}-{}-{}",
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
    let dir = temp_company();
    create_company(&dir, "Acme Studio", "We design brands for small shops.", "Invoices and follow-ups",).expect("company is created");
    dir
}

#[test]
fn company_creation_makes_folder_database_and_metadata() {
    let dir = temp_company();
    let state = create_company(&dir, "Acme Studio", "We design brands.", "Chasing invoices").unwrap();
    assert!(dir.join("roster.db").exists(), "database file must exist in the company folder");
    assert_eq!(state.company.name, "Acme Studio");
    assert_eq!(state.company.does, "We design brands.");
    assert_eq!(state.company.off_plate, "Chasing invoices");
    assert_eq!(state.company.folder, dir.to_string_lossy());
    assert!(state.company.created_at > 0);
    assert!(state.hands.is_empty());
    assert!(state.jobs.is_empty());
    assert_eq!(state.rules.len(), STARTER_RULES.len() + HANDS_TALK_RULES.len() + LOOKS_RULES.len());
    assert!(state
        .rules
        .iter()
        .all(|r| r.source == "Starter" || r.source == "How hands talk" || r.source == "How a real company looks"));
    assert_eq!(state.rules.iter().filter(|r| r.source == "How hands talk").count(), HANDS_TALK_RULES.len());
    assert_eq!(state.rules.iter().filter(|r| r.source == "How a real company looks").count(), LOOKS_RULES.len());
    assert_eq!(state.settings.spend_cap_usd, 5.0);
    assert_eq!(state.settings.base_url, "https://api.openai.com/v1");

    // Closing and reopening keeps everything.
    let again = load_state(&dir).unwrap();
    assert_eq!(again.company, state.company);

    // A second company cannot silently overwrite the first one in the same folder.
    let err = create_company(&dir, "Other", "Does things", "Stuff").unwrap_err();
    assert!(err.contains("already lives"), "unexpected error: {err}");

    // Required answers are enforced.
    let empty = temp_company();
    assert!(create_company(&empty, "", "x", "y").is_err());
    assert!(create_company(&empty, "x", "", "y").is_err());
    assert!(create_company(&empty, "x", "y", "").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hands_are_hired_with_duties_tools_signoff_and_model() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    assert_eq!(state.hands.len(), 1);
    let mara = &state.hands[0];
    assert_eq!(mara.name, "Mara Chen");
    assert_eq!(mara.position, "chief-of-staff");
    assert_eq!(mara.title, "Chief of Staff");
    assert_eq!(mara.tone, "purple");
    assert!((0..4).contains(&mara.variant));
    assert!(!mara.duties.is_empty());
    assert!(mara.tools.contains(&"add_job".to_string()));
    assert!(mara.tools.contains(&"request_approval".to_string()));
    assert!(!mara.signoff.is_empty());
    assert_eq!(mara.model, "");

    let state = hire_hand(&dir, "Theo Park", "finance", "gpt-4.1-mini").unwrap();
    assert_eq!(state.hands.len(), 2);
    let theo = &state.hands[1];
    assert_eq!(theo.title, "Finance");
    assert_eq!(theo.tone, "green");
    assert_eq!(theo.model, "gpt-4.1-mini");

    // All six positions are available and carry the full record.
    let positions = position_views();
    let ids: Vec<&str> = positions.iter().map(|p| p.id.as_str()).collect();
    for id in ["chief-of-staff", "sales", "finance", "support", "ops", "marketing"] {
        assert!(ids.contains(&id), "missing position {id}");
    }
    for p in &positions {
        assert!(!p.duties.is_empty());
        assert!(!p.tools.is_empty());
        assert!(!p.signoff.is_empty());
    }

    // Bad input is rejected with a real error.
    assert!(hire_hand(&dir, "  ", "finance", "").unwrap_err().contains("name"));
    assert!(hire_hand(&dir, "Nova", "wizard", "").unwrap_err().contains("Unknown position"));

    // Hands survive a reopen.
    let reopened = load_state(&dir).unwrap();
    assert_eq!(reopened.hands.len(), 2);
    assert_eq!(reopened.hands[1].name, "Theo Park");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn board_moves_persist_and_every_job_has_one_owner() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara_id = state.hands[0].id;
    let state = hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    let theo_id = state.hands[1].id;

    let state = add_job(&dir, "Chase the Northwind invoice", "Invoice #1042 is 12 days late.", mara_id).unwrap();
    assert_eq!(state.jobs.len(), 1);
    let job = &state.jobs[0];
    assert_eq!(job.title, "Chase the Northwind invoice");
    assert_eq!(job.status, "open");
    assert_eq!(job.owner_id, mara_id);
    assert_eq!(job.owner_name, "Mara Chen");
    assert_eq!(job.owner_tone, "purple");

    let id = job.id;
    for status in ["backlog", "open", "doing", "done"] {
        let state = move_job(&dir, id, status).unwrap();
        let moved = state.jobs.iter().find(|j| j.id == id).unwrap();
        assert_eq!(moved.status, status);
        assert_eq!(moved.owner_id, mara_id, "moving a job never changes its single owner");
        assert!(moved.updated_at >= moved.created_at);
    }

    // Moved state persists after reopening.
    assert_eq!(load_state(&dir).unwrap().jobs[0].status, "done");

    // Invalid column and unknown job are refused.
    assert!(move_job(&dir, id, "shipped").unwrap_err().contains("Unknown job status"));
    assert!(move_job(&dir, 9999, "done").unwrap_err().contains("does not exist"));

    // A job cannot exist without a real hand as its single owner.
    assert!(add_job(&dir, "Orphan job", "", 9999).unwrap_err().contains("owner"));
    let state = add_job(&dir, "Send the Q3 report", "", theo_id).unwrap();
    assert_eq!(state.jobs.len(), 2);
    assert_eq!(state.jobs[1].owner_id, theo_id);
    assert_eq!(state.jobs[1].owner_name, "Theo Park");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn approvals_gate_outbound_content_and_log_who_and_when() {
    let dir = new_company();
    let state = hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    let theo_id = state.hands[0].id;

    // A hand asks to send an email. It becomes a pending card, not a sent message.
    let approval = {
        let conn = open_db(&dir).unwrap();
        request_approval_conn(
            &conn,
            Some(theo_id),
            "Theo Park",
            "email",
            "Send a reminder to Northwind",
            Some("billing@northwind.co"),
            "Hi Northwind team,\n\nInvoice #1042 for $4,800 is 12 days late. Please pay it this week.\n\nThank you,\nAcme Studio",
        )
        .unwrap()
    };
    assert_eq!(approval.status, "pending");
    assert_eq!(approval.recipient.as_deref(), Some("billing@northwind.co"));
    assert!(approval.content.contains("Invoice #1042"));
    assert!(approval.decided_at.is_none());

    let state = load_state(&dir).unwrap();
    assert_eq!(state.approvals.len(), 1);
    assert_eq!(state.log.len(), 1);
    assert_eq!(state.log[0].action, "requested");
    assert_eq!(state.log[0].actor, "Theo Park");

    // Approve records it, stamps the actor and time, and logs it.
    let state = decide_approval(&dir, approval.id, Decision::Approve, None, "the owner").unwrap();
    let approved = state.approvals.iter().find(|a| a.id == approval.id).unwrap();
    assert_eq!(approved.status, "approved");
    assert_eq!(approved.decided_by.as_deref(), Some("the owner"));
    assert!(approved.decided_at.is_some());
    assert_eq!(state.log[0].action, "approved");
    assert_eq!(state.log[0].actor, "the owner");
    assert_eq!(state.log[0].approval_id, Some(approval.id));
    assert!(state.log[0].detail.contains("Send a reminder to Northwind"));
    assert!(state.log[0].at > 0);
    assert!(state.log[0].at >= approved.created_at);

    // A decided approval cannot be approved or discarded again.
    assert!(decide_approval(&dir, approval.id, Decision::Approve, None, "the owner").unwrap_err().contains("already approved"));
    assert!(decide_approval(&dir, approval.id, Decision::Discard, None, "the owner").is_err());

    // Edit changes the exact text, keeps the card pending, and logs the edit.
    let second = {
        let conn = open_db(&dir).unwrap();
        request_approval_conn(&conn, Some(theo_id), "Theo Park", "message", "Nudge June", None, "Can you call Northwind?").unwrap()
    };
    let state = decide_approval(&dir, second.id, Decision::Edit, Some("Please call Northwind before noon."), "the owner").unwrap();
    let edited = state.approvals.iter().find(|a| a.id == second.id).unwrap();
    assert_eq!(edited.status, "pending");
    assert_eq!(edited.content, "Please call Northwind before noon.");
    assert_eq!(state.log[0].action, "edited");
    assert_eq!(state.log[0].actor, "the owner");
    assert!(decide_approval(&dir, second.id, Decision::Edit, Some("   "), "the owner").is_err(), "empty edit is refused");

    // Discard drops it from the pending list and logs the discard.
    let state = decide_approval(&dir, second.id, Decision::Discard, None, "the owner").unwrap();
    let dropped = state.approvals.iter().find(|a| a.id == second.id).unwrap();
    assert_eq!(dropped.status, "discarded");
    assert_eq!(dropped.decided_by.as_deref(), Some("the owner"));
    assert_eq!(state.log[0].action, "discarded");
    let pending: Vec<&Approval> = state.approvals.iter().filter(|a| a.status == "pending").collect();
    assert!(pending.is_empty());

    // Bad approval input is refused before anything is stored.
    let conn = open_db(&dir).unwrap();
    assert!(request_approval_conn(&conn, Some(theo_id), "Theo Park", "email", "Empty", None, "  ").is_err());
    assert!(request_approval_conn(&conn, Some(theo_id), "Theo Park", "carrier-pigeon", "Odd", None, "Hello").is_err());

    // The log survives a reopen with every decision in order.
    let reopened = load_state(&dir).unwrap();
    assert_eq!(reopened.log.len(), 5);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn handbook_rules_incidents_and_tool_gating() {
    let dir = new_company();
    let state = hire_hand(&dir, "Milo Grant", "support", "").unwrap();
    let milo = state.hands[0].clone();

    // The user can edit the handbook.
    let state = add_rule(&dir, "Refunds above $250 need a callback, not an email.", "the owner").unwrap();
    let rule = state.rules.last().unwrap().clone();
    assert_eq!(rule.source, "the owner");
    let state = edit_rule(&dir, rule.id, "Refunds above $200 always go to the owner.").unwrap();
    assert_eq!(state.rules.last().unwrap().text, "Refunds above $200 always go to the owner.");
    assert!(edit_rule(&dir, rule.id, " ").is_err());

    // A hand can add a job through its tools. Tools come live from the build,
    // so an old stored tool list never blocks a role's current tools.
    let conn = open_db(&dir).unwrap();
    let added = tools::dispatch_tool(&conn, &milo, "add_job", &serde_json::json!({"title": "Sort the inbox"})).unwrap();
    assert!(added.contains("Sort the inbox"));
    assert_eq!(list_jobs(&conn).unwrap()[0].owner_id, milo.id);

    let mut no_move = milo.clone();
    no_move.tools.retain(|t| t != "move_job");
    tools::dispatch_tool(&conn, &no_move, "move_job", &serde_json::json!({"job": "Sort the inbox", "status": "doing"}))
        .expect("live role tools stay available even with a stale stored list");
    let err = tools::dispatch_tool(&conn, &no_move, "not_a_real_tool", &serde_json::json!({})).unwrap_err();
    assert!(err.contains("not part of this build"));
    let incidents = list_incidents(&conn).unwrap();
    assert_eq!(incidents.len(), 0, "a refused unknown tool does not create a fake incident");

    // A hand can report an incident against a rule.
    tools::dispatch_tool(
        &conn,
        &milo,
        "report_incident",
        &serde_json::json!({"rule_id": rule.id, "detail": "I drafted a refund link before checking the amount."}),
    )
    .unwrap();
    let state = load_state(&dir).unwrap();
    assert_eq!(state.incidents.len(), 1);
    assert_eq!(state.incidents[0].rule_text, "Refunds above $200 always go to the owner.");
    assert_eq!(state.incidents[0].hand_name, "Milo Grant");

    // A hand's approval request is always pending until the owner decides.
    let result = tools::dispatch_tool(
        &conn,
        &milo,
        "request_approval",
        &serde_json::json!({"kind": "email", "title": "Reply to a customer", "recipient": "customer@example.com", "content": "We fixed your order."}),
    )
    .unwrap();
    assert!(result.contains("Nothing has been sent"));
    let approvals = list_approvals(&conn).unwrap();
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0].status, "pending");

    // Moving and finishing a job through tools works.
    tools::dispatch_tool(&conn, &milo, "move_job", &serde_json::json!({"job": 1, "status": "done"})).unwrap();
    assert_eq!(list_jobs(&conn).unwrap()[0].status, "done");

    // Deleting a rule works and is refused for a missing id.
    let state = delete_rule(&dir, rule.id).unwrap();
    assert!(!state.rules.iter().any(|r| r.id == rule.id));
    assert!(delete_rule(&dir, rule.id).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn general_channel_routing_and_mentions() {
    let dir = new_company();
    let state = hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    let theo = state.hands[0].clone();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[1].clone();
    let state = hire_hand(&dir, "June Alvarez", "sales", "").unwrap();
    let june = state.hands[2].clone();
    let hands = state.hands;

    // Direct hand channel goes to that hand only.
    let to_theo = pick_responders(&hands, &format!("hand-{}", theo.id), "anything");
    assert_eq!(to_theo.len(), 1);
    assert_eq!(to_theo[0].id, theo.id);

    // No mention in # general: the whole room gets a turn, with the Chief of
    // Staff leading when no desk owns the topic.
    let general = pick_responders(&hands, "general", "What is on today?");
    assert_eq!(general.len(), hands.len());
    assert_eq!(general[0].id, mara.id);
    for hand in &hands {
        assert!(general.iter().any(|h| h.id == hand.id), "{} is in the room turn", hand.name);
    }

    // @finance goes to Theo.
    let finance = pick_responders(&hands, "general", "@finance what did we spend this week");
    assert_eq!(finance.len(), 1);
    assert_eq!(finance[0].id, theo.id);

    // @june and @sales both reach June; two mentions reach two hands.
    assert_eq!(mentioned_hands(&hands, "@June can you draft the quote").len(), 1);
    let two = pick_responders(&hands, "general", "@finance and @sales please check the Northwind quote");
    let ids: Vec<i64> = two.iter().map(|h| h.id).collect();
    assert!(ids.contains(&theo.id) && ids.contains(&june.id));
    assert_eq!(two.len(), 2);

    // Without a Chief of Staff every hand still gets a turn.
    let without_chief: Vec<Hand> = hands.iter().filter(|h| h.position != "chief-of-staff").cloned().collect();
    let fallback = pick_responders(&without_chief, "general", "Morning team");
    assert_eq!(fallback.len(), without_chief.len());
    assert_eq!(fallback[0].id, theo.id);

    // No hands means no responder.
    assert!(pick_responders(&[], "general", "Hello?").is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_save_test_spend_cap_and_update_compare() {
    let dir = new_company();
    let input = SettingsInput {
        base_url: "https://api.example.com/v1/".to_string(),
        model: "house-model".to_string(),
        api_key: "sk-test".to_string(),
        spend_cap_usd: 2.5,
        price_in_per_mtok: 1.0,
        price_out_per_mtok: 2.0,
    };
    let state = save_settings(&dir, &input).unwrap();
    assert_eq!(state.settings.base_url, "https://api.example.com/v1");
    assert_eq!(state.settings.model, "house-model");
    assert_eq!(state.settings.spend_cap_usd, 2.5);
    assert_eq!(state.settings.api_key, "sk-test");

    let conn = open_db(&dir).unwrap();
    let spent = record_usage_conn(&conn, 1_000_000, 500_000).unwrap();
    assert!((spent - 2.0).abs() < 1e-9, "spent was {spent}");
    let after = load_settings(&conn).unwrap();
    assert!((after.spent_usd - 2.0).abs() < 1e-9);

    assert!(save_settings(
        &dir,
        &SettingsInput {
            base_url: "ftp://bad".to_string(),
            ..input.clone()
        }
    )
    .is_err());
    assert!(save_settings(
        &dir,
        &SettingsInput {
            spend_cap_usd: 0.0,
            ..input.clone()
        }
    )
    .is_err());
    assert!(save_settings(
        &dir,
        &SettingsInput {
            model: " ".to_string(),
            ..input
        }
    )
    .is_err());

    assert!(update::is_newer("v0.2.0", "0.1.0"));
    assert!(update::is_newer("1.0.0", "0.9.9"));
    assert!(!update::is_newer("0.1.0", "0.1.0"));
    assert!(!update::is_newer("0.1.0", "0.2.0"));
    assert_eq!(chat_endpoint("https://api.openai.com/v1"), "https://api.openai.com/v1/chat/completions");
    assert_eq!(chat_endpoint("http://localhost:11434/v1/"), "http://localhost:11434/v1/chat/completions");
    assert_eq!(
        chat_endpoint("https://x.test/v1/chat/completions"),
        "https://x.test/v1/chat/completions"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
