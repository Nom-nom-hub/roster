use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use roster_core::update::parse_releases;
use roster_core::*;
use rusqlite::{params, Connection};
use serde_json::json;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v009-{label}-{}-{}-{}",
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

/* ------------------------------------------- 1. startup database safety */

#[test]
fn check_database_migrates_an_old_schema_and_keeps_data() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let owner = state.hands[0].id;
    add_job(&dir, "Send the Northwind reminder", "Before Friday", owner).unwrap();

    {
        let conn = Connection::open(dir.join(DB_FILE)).unwrap();
        conn.pragma_update(None, "user_version", 0).unwrap();
    }

    check_database(&dir).expect("an older schema must migrate in place");

    let conn = open_db(&dir).unwrap();
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    drop(conn);

    let loaded = load_state(&dir).unwrap();
    assert_eq!(loaded.hands.len(), 1);
    assert_eq!(loaded.jobs.len(), 1);
    assert_eq!(loaded.jobs[0].title, "Send the Northwind reminder", "the job must survive the migration");
}

#[test]
fn check_database_refuses_a_newer_schema_with_a_plain_message() {
    let dir = new_company();
    {
        let conn = Connection::open(dir.join(DB_FILE)).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 50).unwrap();
    }
    let err = check_database(&dir).expect_err("a newer schema must not open");
    assert!(err.contains("newer version of Roster"), "plain message expected, got: {err}");
    assert!(err.contains("Install the latest Roster update"), "message should say what to do: {err}");
}

#[test]
fn check_database_refuses_a_damaged_file_with_a_plain_message() {
    let dir = temp_dir("damaged");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(DB_FILE), b"this is not a sqlite database file at all").unwrap();
    let err = check_database(&dir).expect_err("a damaged file must not open");
    assert!(!err.is_empty(), "a plain error message is needed");
    assert!(
        err.to_lowercase().contains("database") || err.to_lowercase().contains("open"),
        "message should mention the database: {err}"
    );
}

#[test]
fn check_database_reports_a_missing_database() {
    let dir = temp_dir("missing");
    std::fs::create_dir_all(&dir).unwrap();
    let err = check_database(&dir).expect_err("a missing database must be reported");
    assert!(err.contains("No company database was found"), "unexpected: {err}");
}

/* --------------------------------- 2. update notes across version gap */

#[test]
fn update_notes_cover_every_version_since_the_installed_one() {
    let body = json!([
        { "tag_name": "v0.0.9", "html_url": "https://example.test/v009", "draft": false, "prerelease": false, "body": "Startup check and keyboard fixes.", "assets": [] },
        { "tag_name": "v0.0.8", "html_url": "https://example.test/v008", "draft": false, "prerelease": false, "body": "Records page and 45 tools.", "assets": [] },
        { "tag_name": "v0.0.7", "html_url": "https://example.test/v007", "draft": false, "prerelease": false, "body": "Older notes that must not appear.", "assets": [] }
    ]);

    let info = parse_releases("0.0.7", &body);
    assert_eq!(info.status, "available");
    assert_eq!(info.latest_version.as_deref(), Some("0.0.9"));
    let notes = info.notes.expect("notes must be present");
    assert!(notes.contains("v0.0.9"), "latest notes expected: {notes}");
    assert!(notes.contains("v0.0.8"), "intermediate notes expected: {notes}");
    assert!(notes.contains("Startup check"), "latest text expected: {notes}");
    assert!(notes.contains("Records page"), "intermediate text expected: {notes}");
    assert!(!notes.contains("Older notes"), "installed version notes must not appear: {notes}");

    let current = parse_releases("0.0.9", &body);
    assert_eq!(current.status, "current");
}

/* ------------------------------------------ 3. long company test */

fn seed_long_company(dir: &std::path::Path) -> CompanyState {
    hire_hand(dir, "Mara Chen", "chief-of-staff", "").unwrap();
    hire_hand(dir, "Sara Vale", "sales", "").unwrap();
    hire_hand(dir, "Sam Reed", "support", "").unwrap();
    hire_hand(dir, "Theo Park", "finance", "").unwrap();
    hire_hand(dir, "Owen Brooks", "ops", "").unwrap();
    let custom = |title: &str, dept: &str| CustomRoleInput {
        title: title.to_string(),
        dept: dept.to_string(),
        duties: vec![format!("Own {title} work and report clearly.")],
        tone: "blue".to_string(),
        tools: vec!["list_board".to_string(), "add_job".to_string()],
    };
    hire_hand_with_role(dir, "June Alvarez", "", "", Some(&custom("Developer", "Engineering"))).unwrap();
    hire_hand_with_role(dir, "Ravi Shah", "", "", Some(&custom("QA", "Engineering"))).unwrap();
    let state = hire_hand_with_role(dir, "Nora Blake", "", "", Some(&custom("Designer", "Creative"))).unwrap();
    assert_eq!(state.hands.len(), 8, "the long company seeds 8 hands");

    let hand_ids: Vec<i64> = state.hands.iter().map(|h| h.id).collect();
    let now = now_ms();
    let conn = open_db(dir).unwrap();
    conn.execute_batch("BEGIN").unwrap();

    let statuses = ["backlog", "open", "doing", "waiting", "done"];
    for i in 0..60 {
        let owner = hand_ids[i % hand_ids.len()];
        let status = statuses[i % statuses.len()];
        let title = format!("Long company job {:02}: prepare the client follow-up pack", i + 1);
        let detail = format!("Seeded job {} for the readability check. Owner hand #{}.", i + 1, owner);
        conn.execute(
            "INSERT INTO jobs(title, detail, status, owner_id, created_at, updated_at, due_date, archived, archive_reason, waiting_on)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, '', '')",
            params![title, detail, status, owner, now + i as i64, now + i as i64, "2026-12-31"],
        )
        .unwrap();
    }

    let kinds = ["email", "message", "payment", "post", "other", "spend"];
    for i in 0..40 {
        let hand = &state.hands[i % state.hands.len()];
        let status = if i < 20 { "pending" } else if i < 30 { "approved" } else { "discarded" };
        let kind = kinds[i % kinds.len()];
        let title = format!("Approval card {:02}: send the client update", i + 1);
        let content = format!("Dear client,\n\nHere is update {} from Acme Studio.\n\nRegards,\n{}", i + 1, hand.name);
        conn.execute(
            "INSERT INTO approvals(hand_id, hand_name, kind, title, recipient, content, status, created_at, decided_at, decided_by, facts_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, '[]')",
            params![
                hand.id,
                hand.name,
                kind,
                title,
                "client@example.test",
                content,
                status,
                now + i as i64,
                if status == "pending" { None } else { Some(now + 1000 + i as i64) },
                if status == "pending" { None } else { Some("Alex Rivera") },
            ],
        )
        .unwrap();
    }

    for i in 0..50 {
        let (channel, role, author, hand_id) = if i % 2 == 0 {
            let hand = &state.hands[i % state.hands.len()];
            (format!("hand-{}", hand.id), "hand", hand.name.clone(), Some(hand.id))
        } else {
            ("general".to_string(), "user", "Alex Rivera".to_string(), None)
        };
        let content = format!("Chat message {:02}: status update for the long company check.", i + 1);
        conn.execute(
            "INSERT INTO messages(channel, role, author, hand_id, content, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![channel, role, author, hand_id, content, now + i as i64],
        )
        .unwrap();
    }

    // Records in every tab: Sales, Support, Finance and Ops.
    for i in 0..10 {
        let contact_name = format!("Contact {:02} Person", i + 1);
        conn.execute(
            "INSERT INTO sales_contacts(name, company, email, phone, last_contact, next_follow_up, notes, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, '2026-12-01', '2026-12-20', 'Seeded contact', ?5, ?5)",
            params![contact_name, format!("Northwind {}", i + 1), format!("contact{}@example.test", i + 1), "555-0100", now + i as i64],
        )
        .unwrap();
        let contact_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO sales_deals(title, contact_id, stage, value, next_follow_up, quote, created_at, updated_at)
             VALUES (?1, ?2, 'quoted', ?3, '2026-12-22', 'Quote for brand package', ?4, ?4)",
            params![format!("Deal {:02}: brand package", i + 1), contact_id, 1200.0 + i as f64 * 100.0, now + i as i64],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO support_tickets(subject, requester, opened_date, status, escalated, escalation_approval_id, created_at, updated_at)
             VALUES (?1, ?2, '2026-12-01', 'open', 0, NULL, ?3, ?3)",
            params![format!("Ticket {:02}: login help", i + 1), format!("Customer {}", i + 1), now + i as i64],
        )
        .unwrap();
        let ticket_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO support_notes(ticket_id, author, hand_id, content, created_at)
             VALUES (?1, 'Sam Reed', ?2, 'Replied with the reset steps.', ?3)",
            params![ticket_id, hand_ids[2], now + i as i64],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO support_refunds(ticket_id, amount, note, actor, hand_id, created_at)
             VALUES (?1, ?2, 'Goodwill refund', 'Sam Reed', ?3, ?4)",
            params![ticket_id, 25.0 + i as f64, hand_ids[2], now + i as i64],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO finance_spend(vendor, amount, date, category, note, actor, hand_id, created_at)
             VALUES (?1, ?2, '2026-12-05', 'Tools', 'Monthly tool bill', 'Theo Park', ?3, ?4)",
            params![format!("Vendor {:02}", i + 1), 40.0 + i as f64, hand_ids[3], now + i as i64],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO finance_invoices(number, client, amount, status, due_date, actor, hand_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, 'unpaid', '2026-12-30', 'Theo Park', ?4, ?5, ?5)",
            params![format!("INV-{:03}", i + 1), format!("Client {:02}", i + 1), 800.0 + i as f64 * 50.0, hand_ids[3], now + i as i64],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO ops_suppliers(name, contact, terms, created_at, updated_at)
             VALUES (?1, 'orders@supplier.test', 'Net 30', ?2, ?2)",
            params![format!("Supplier {:02}", i + 1), now + i as i64],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO ops_orders(supplier, item, expected_date, status, note, created_at, updated_at)
             VALUES (?1, ?2, '2026-12-28', 'ordered', 'Seeded order', ?3, ?3)",
            params![format!("Supplier {:02}", i + 1), format!("Print stock {}", i + 1), now + i as i64],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO ops_schedules(title, date, time, owner, note, created_at, updated_at)
             VALUES (?1, '2026-12-27', '09:00', 'Owen Brooks', 'Seeded schedule', ?2, ?2)",
            params![format!("Ops check {:02}", i + 1), now + i as i64],
        )
        .unwrap();
    }

    // Audit rows so the audit page has a long list to show.
    for i in 0..60 {
        let hand = &state.hands[i % state.hands.len()];
        let (kind, action, summary, ref_kind, ref_id) = match i % 4 {
            0 => ("job", "job_added", format!("Added job #{} on the board", i + 1), "job", (i + 1).to_string()),
            1 => ("card", "card_created", format!("Asked for sign-off on card #{}", i + 1), "card", (i + 1).to_string()),
            2 => ("message", "hand_message", format!("Posted a chat message #{}", i + 1), "chat", "general".to_string()),
            _ => ("record", "deal_saved", format!("Saved deal #{}", i + 1), "deal", (i + 1).to_string()),
        };
        conn.execute(
            "INSERT INTO audit_log(at, actor, hand_id, kind, action, summary, ref_kind, ref_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![now + 2000 + i as i64, hand.name, hand.id, kind, action, summary, ref_kind, ref_id],
        )
        .unwrap();
    }

    // Sign-off log entries for the decided approval cards.
    for i in 0..20 {
        conn.execute(
            "INSERT INTO approval_log(at, actor, action, approval_id, detail)
             VALUES (?1, 'Alex Rivera', 'approved', ?2, ?3)",
            params![now + 3000 + i as i64, i + 1, format!("Approved card {} by the owner", i + 1)],
        )
        .unwrap();
    }

    conn.execute_batch("COMMIT").unwrap();
    drop(conn);
    state
}

#[test]
fn long_company_loads_fast_and_every_screen_has_readable_data() {
    let dir = new_company();
    let seeded = seed_long_company(&dir);
    assert_eq!(seeded.hands.len(), 8);

    let started = Instant::now();
    check_database(&dir).expect("the long company database must pass the startup check");
    let state = load_state(&dir).expect("the long company state must load");
    let elapsed = started.elapsed();

    assert_eq!(state.hands.len(), 8, "8 hands");
    assert_eq!(state.jobs.len(), 60, "60 jobs for the board");
    assert_eq!(state.approvals.len(), 40, "40 approval cards");
    assert_eq!(state.approvals.iter().filter(|a| a.status == "pending").count(), 20, "20 pending cards");
    assert_eq!(state.messages.len(), 50, "50 chat messages");

    let sales = &state.sales;
    assert_eq!(sales.contacts.len(), 10, "sales contacts");
    assert_eq!(sales.deals.len(), 10, "sales deals");
    let support = &state.support;
    assert_eq!(support.tickets.len(), 10, "support tickets");
    assert_eq!(support.tickets[0].notes.len(), 1, "ticket notes are loaded with the ticket");
    assert_eq!(support.refunds.len(), 10, "support refunds");
    let finance = &state.finance;
    assert_eq!(finance.spend.len(), 10, "finance spend");
    assert_eq!(finance.invoices.len(), 10, "finance invoices");
    let ops = &state.ops;
    assert_eq!(ops.suppliers.len(), 10, "ops suppliers");
    assert_eq!(ops.orders.len(), 10, "ops orders");
    assert_eq!(ops.schedules.len(), 10, "ops schedules");

    assert!(state.audit.len() >= 60, "the audit page has the seeded rows");
    assert!(state.audit.iter().all(|e| !e.actor.trim().is_empty() && !e.summary.trim().is_empty()), "every audit row is readable");
    assert!(!state.log.is_empty(), "the sign-off log has rows");

    // Readable: every job, card and message has a non-empty title or text and an owner.
    let hand_ids: std::collections::HashSet<i64> = state.hands.iter().map(|h| h.id).collect();
    assert!(state.jobs.iter().all(|j| !j.title.trim().is_empty() && hand_ids.contains(&j.owner_id)), "every job has a title and an owner");
    assert!(state.approvals.iter().all(|a| !a.title.trim().is_empty() && !a.content.trim().is_empty()), "every card has a title and text");
    assert!(state.messages.iter().all(|m| !m.content.trim().is_empty() && !m.channel.is_empty()), "every message has text and a channel");
    assert!(state.jobs.iter().any(|j| j.title.contains("Long company job 60")), "the last job is present");
    assert!(state.approvals.iter().any(|a| a.title.contains("Approval card 40")), "the last card is present");
    assert!(state.messages.iter().any(|m| m.content.contains("Chat message 50")), "the last message is present");

    // Loading must stay quick even with this much data.
    assert!(
        elapsed.as_millis() < 3000,
        "long company load took {} ms (limit 3000 ms)",
        elapsed.as_millis()
    );
}
