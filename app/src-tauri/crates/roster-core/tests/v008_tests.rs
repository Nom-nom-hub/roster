use std::sync::atomic::{AtomicU64, Ordering};

use roster_core::records::{is_overdue, month_spend_total};
use roster_core::tools;
use roster_core::*;
use rusqlite::Connection;
use serde_json::json;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v008-{label}-{}-{}-{}",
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

struct Team {
    dir: std::path::PathBuf,
    chief: Hand,
    sales: Hand,
    support: Hand,
    finance: Hand,
    ops: Hand,
}

fn team() -> Team {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let chief = state.hands[0].clone();
    let state = hire_hand(&dir, "Sara Vale", "sales", "").unwrap();
    let sales = state.hands.iter().find(|h| h.name == "Sara Vale").unwrap().clone();
    let state = hire_hand(&dir, "Sam Reed", "support", "").unwrap();
    let support = state.hands.iter().find(|h| h.name == "Sam Reed").unwrap().clone();
    let state = hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    let finance = state.hands.iter().find(|h| h.name == "Theo Park").unwrap().clone();
    let state = hire_hand(&dir, "Owen Brooks", "ops", "").unwrap();
    let ops = state.hands.iter().find(|h| h.name == "Owen Brooks").unwrap().clone();
    Team { dir, chief, sales, support, finance, ops }
}

fn call(conn: &Connection, hand: &Hand, name: &str, args: serde_json::Value) -> Result<String, String> {
    tools::dispatch_tool_at(conn, hand, name, &args, "general")
}

/* ------------------------------------- 1. sales: deal create, stage move */

#[test]
fn sales_deal_is_created_stage_moves_and_changes_are_audited() {
    let t = team();
    let conn = open_db(&t.dir).unwrap();

    let out = call(
        &conn,
        &t.sales,
        "save_contact",
        json!({
            "name": "Dana Whitfield",
            "company": "Northwind",
            "email": "dana@northwind.example",
            "phone": "555-0142",
            "last_contact": "2026-12-01",
            "next_follow_up": "2026-12-20"
        }),
    )
    .unwrap();
    assert!(out.contains("Saved contact #1 Dana Whitfield"), "unexpected: {out}");

    let out = call(
        &conn,
        &t.sales,
        "save_deal",
        json!({
            "title": "Logo refresh",
            "contact": 1,
            "stage": "new",
            "value": 2400,
            "next_follow_up": "2026-12-20",
            "quote": "Logo refresh: two concepts and final files for $2,400."
        }),
    )
    .unwrap();
    assert!(out.contains("Saved deal #1 \"Logo refresh\" for Dana Whitfield: stage new, value $2400.00"), "unexpected: {out}");

    // Move the deal along its stages.
    let out = call(&conn, &t.sales, "save_deal", json!({"id": 1, "stage": "talking"})).unwrap();
    assert!(out.contains("stage talking"), "unexpected: {out}");
    let out = call(&conn, &t.sales, "save_deal", json!({"id": 1, "stage": "quoted"})).unwrap();
    assert!(out.contains("stage quoted"), "unexpected: {out}");
    let out = call(&conn, &t.sales, "save_deal", json!({"id": 1, "stage": "won"})).unwrap();
    assert!(out.contains("stage won"), "unexpected: {out}");

    let state = load_state(&t.dir).unwrap();
    assert_eq!(state.sales.contacts.len(), 1);
    assert_eq!(state.sales.contacts[0].next_follow_up, "2026-12-20");
    assert_eq!(state.sales.contacts[0].last_contact, "2026-12-01");
    assert_eq!(state.sales.deals.len(), 1);
    let deal = &state.sales.deals[0];
    assert_eq!(deal.stage, "won");
    assert_eq!(deal.value, 2400.0);
    assert_eq!(deal.contact_id, 1);
    assert_eq!(deal.contact_name, "Dana Whitfield");
    assert_eq!(deal.quote, "Logo refresh: two concepts and final files for $2,400.");

    // A bad stage is refused.
    let err = call(&conn, &t.sales, "save_deal", json!({"id": 1, "stage": "maybe"})).unwrap_err();
    assert!(err.contains("Deal stage must be one of"), "unexpected: {err}");

    // Every write is on the audit trail with who did it.
    let state = load_state(&t.dir).unwrap();
    let deal_rows: Vec<_> = state
        .audit
        .iter()
        .filter(|a| a.kind == "record" && a.ref_kind == "deal" && a.ref_id == "1")
        .collect();
    assert_eq!(deal_rows.len(), 4, "expected created + three stage updates in audit");
    assert_eq!(deal_rows.iter().filter(|a| a.action == "updated").count(), 3);
    assert!(deal_rows.iter().all(|a| a.actor == "Sara Vale" && a.hand_id == Some(t.sales.id)));
    assert!(deal_rows.iter().any(|a| a.action == "created"));
    assert!(deal_rows.iter().any(|a| a.summary.contains("stage talking -> quoted") || a.summary.contains("stage new -> talking")));
    let contact_rows: Vec<_> = state
        .audit
        .iter()
        .filter(|a| a.kind == "record" && a.ref_kind == "contact" && a.ref_id == "1")
        .collect();
    assert_eq!(contact_rows.len(), 1);
    assert!(contact_rows[0].summary.contains("Added contact #1 Dana Whitfield"));

    // The hand reads its own records back.
    let list = call(&conn, &t.sales, "sales_records", json!({})).unwrap();
    assert!(list.contains("Contact #1: Dana Whitfield (Northwind)"), "unexpected: {list}");
    assert!(list.contains("Deal #1: Logo refresh — contact #1 Dana Whitfield — stage won"), "unexpected: {list}");
    assert!(list.contains("quote: Logo refresh: two concepts"), "unexpected: {list}");
}

/* ------------------------------------- 2. follow-up past due is overdue */

#[test]
fn follow_up_date_past_due_shows_overdue() {
    let t = team();
    let conn = open_db(&t.dir).unwrap();
    call(&conn, &t.sales, "save_contact", json!({"name": "Dana Whitfield"})).unwrap();
    // A deal whose follow-up is already past.
    call(
        &conn,
        &t.sales,
        "save_deal",
        json!({"title": "Late follow-up", "contact": 1, "stage": "talking", "value": 800, "next_follow_up": "2020-01-05"}),
    )
    .unwrap();
    // A deal with a future follow-up.
    call(
        &conn,
        &t.sales,
        "save_deal",
        json!({"title": "Future follow-up", "contact": 1, "stage": "quoted", "value": 1500, "next_follow_up": "2099-01-05"}),
    )
    .unwrap();
    // A won deal with an old date is closed, not overdue.
    call(
        &conn,
        &t.sales,
        "save_deal",
        json!({"title": "Won deal", "contact": 1, "stage": "won", "value": 500, "next_follow_up": "2027-01-05"}),
    )
    .unwrap();

    let state = load_state(&t.dir).unwrap();
    let by_title = |title: &str| state.sales.deals.iter().find(|d| d.title == title).unwrap().clone();
    let today = "2026-12-24";
    assert!(is_overdue(&by_title("Late follow-up").stage, &by_title("Late follow-up").next_follow_up, today));
    assert!(!is_overdue(&by_title("Future follow-up").stage, &by_title("Future follow-up").next_follow_up, today));
    assert!(!is_overdue(&by_title("Won deal").stage, "2020-01-05", today));
    assert!(!is_overdue("lost", "2020-01-05", today));
    assert!(!is_overdue("talking", "", today));

    // Sorted by next follow-up: the past date first, the empty date last.
    let list = call(&conn, &t.sales, "sales_records", json!({})).unwrap();
    let pos_late = list.find("Late follow-up").unwrap();
    let pos_future = list.find("Future follow-up").unwrap();
    let pos_won = list.find("Won deal").unwrap();
    assert!(pos_late < pos_won && pos_won < pos_future, "deals must sort by next follow-up: {list}");
    assert!(list.contains("Deal #1: Late follow-up — contact #1 Dana Whitfield — stage talking — value $800.00 — next follow-up: 2020-01-05 (overdue)"), "unexpected: {list}");
    let out = call(&conn, &t.sales, "save_deal", json!({"id": 1, "value": 850})).unwrap();
    assert!(out.contains("This deal is overdue for follow-up."), "unexpected: {out}");
}

/* ------------------------------------- 3. support refunds and escalation */

#[test]
fn refund_300_raises_card_and_refuses_while_40_logs_and_escalation_raises_other_card() {
    let t = team();
    let conn = open_db(&t.dir).unwrap();

    let out = call(
        &conn,
        &t.support,
        "save_ticket",
        json!({"subject": "Damaged mug", "requester": "Jane Doe", "opened_date": "2026-12-20", "status": "open"}),
    )
    .unwrap();
    assert!(out.contains("Opened ticket #1 \"Damaged mug\" [open] for Jane Doe"), "unexpected: {out}");
    call(&conn, &t.support, "add_ticket_note", json!({"ticket": 1, "content": "Customer sent a photo of the cracked mug."})).unwrap();

    // $300 refund: stops before anything is promised, raises a card with the exact text, logs nothing.
    let reply_300 = "We are sorry about the mug. We will send a full $300 refund to your card.";
    let err = call(
        &conn,
        &t.support,
        "log_refund",
        json!({"ticket": 1, "amount": 300, "note": reply_300}),
    )
    .unwrap_err();
    assert!(err.contains("Stopped"), "unexpected: {err}");
    assert!(err.contains("$300.00"), "unexpected: {err}");
    assert!(err.contains("Approval card #"), "unexpected: {err}");
    assert!(err.contains("wait for the owner"), "unexpected: {err}");

    let state = load_state(&t.dir).unwrap();
    assert!(state.support.refunds.is_empty(), "the $300 refund must not be logged");
    assert_eq!(state.approvals.len(), 1);
    let card = &state.approvals[0];
    assert_eq!(card.kind, "other");
    assert_eq!(card.status, "pending");
    assert_eq!(card.content, reply_300, "the card carries the exact reply text");
    assert_eq!(card.hand_name, "Sam Reed");
    assert_eq!(card.hand_id, Some(t.support.id));
    assert_eq!(card.recipient.as_deref(), Some("Jane Doe"));
    assert!(card.title.contains("$300.00") && card.title.contains("ticket #1"), "unexpected title: {}", card.title);
    assert!(card.facts.iter().any(|f| f.label == "Refund amount" && f.value == "$300.00"));
    assert!(card.facts.iter().any(|f| f.label == "Ticket" && f.value.contains("Damaged mug")));
    let ticket = &state.support.tickets[0];
    assert!(ticket.escalated, "the ticket is marked escalated");
    assert_eq!(ticket.escalation_approval_id, Some(card.id));
    assert_eq!(ticket.notes.len(), 1);
    assert!(state.audit.iter().any(|a| a.kind == "record" && a.action == "escalated" && a.ref_kind == "ticket" && a.actor == "Sam Reed"));
    assert!(state.audit.iter().any(|a| a.kind == "card" && a.action == "raised" && a.ref_id == card.id.to_string()));

    // Exactly $250 also stops.
    let t250 = call(&conn, &t.support, "save_ticket", json!({"subject": "Wrong size", "requester": "Lee"})).unwrap();
    assert!(t250.contains("Opened ticket #2"), "unexpected: {t250}");
    let err = call(&conn, &t.support, "log_refund", json!({"ticket": 2, "amount": 250, "note": "Refund $250."})).unwrap_err();
    assert!(err.contains("Stopped") && err.contains("$250.00"), "unexpected: {err}");

    // $40 refund goes through and is logged, with an audit row and no new card.
    let out = call(
        &conn,
        &t.support,
        "log_refund",
        json!({"ticket": 2, "amount": 40, "note": "We refunded $40 for the wrong size."}),
    )
    .unwrap();
    assert!(out.contains("Logged refund #1 of $40.00 on ticket #2"), "unexpected: {out}");
    assert!(out.contains("no approval was needed"), "unexpected: {out}");
    let state = load_state(&t.dir).unwrap();
    assert_eq!(state.support.refunds.len(), 1);
    assert_eq!(state.support.refunds[0].amount, 40.0);
    assert_eq!(state.support.refunds[0].ticket_id, 2);
    assert_eq!(state.support.refunds[0].actor, "Sam Reed");
    assert_eq!(state.approvals.len(), 2, "the $40 refund must not raise a card");
    let refund_audit: Vec<_> = state.audit.iter().filter(|a| a.kind == "record" && a.action == "refunded").collect();
    assert_eq!(refund_audit.len(), 1);
    assert!(refund_audit[0].summary.contains("$40.00") && refund_audit[0].actor == "Sam Reed");
    assert_eq!(refund_audit[0].ref_kind, "refund");
    // Ticket 2 was marked escalated by the stopped $250 attempt and stays so.
    assert!(state.support.tickets.iter().any(|t2| t2.id == 2 && t2.escalated));

    // Escalating a ticket raises an `other` card with the exact reply text.
    let out = call(
        &conn,
        &t.support,
        "escalate_ticket",
        json!({"ticket": 1, "reply": "Hi Jane, we can replace the mug or refund $300. Which do you prefer?"}),
    )
    .unwrap();
    assert!(out.contains("escalated") && out.contains("kind other"), "unexpected: {out}");
    let state = load_state(&t.dir).unwrap();
    let esc = state.approvals.iter().find(|a| a.title == "Escalation: Damaged mug").unwrap();
    assert_eq!(esc.kind, "other");
    assert_eq!(esc.content, "Hi Jane, we can replace the mug or refund $300. Which do you prefer?");
    let ticket1 = state.support.tickets.iter().find(|t2| t2.id == 1).unwrap();
    assert_eq!(ticket1.escalation_approval_id, Some(esc.id));
    let ticket2 = state.support.tickets.iter().find(|t2| t2.id == 2).unwrap();
    assert_eq!(ticket2.escalation_approval_id, Some(2));
    let list = call(&conn, &t.support, "support_records", json!({})).unwrap();
    assert!(list.contains("Ticket #1 [open] Damaged mug — requester Jane Doe"), "unexpected: {list}");
    assert!(list.contains("Customer sent a photo of the cracked mug."), "unexpected: {list}");
    assert!(list.contains("Refund #1 on ticket #2: $40.00 by Sam Reed"), "unexpected: {list}");
}

/* ------------------------------------- 4. finance month spend total */

#[test]
fn month_spend_total_adds_up_and_invoices_update_status() {
    let t = team();
    let conn = open_db(&t.dir).unwrap();

    call(&conn, &t.finance, "save_spend", json!({"vendor": "Figma", "amount": 15.50, "date": "2026-12-03", "category": "Software"})).unwrap();
    call(&conn, &t.finance, "save_spend", json!({"vendor": "Paper Co", "amount": 100, "date": "2026-12-20", "category": "Office"})).unwrap();
    call(&conn, &t.finance, "save_spend", json!({"vendor": "Last month", "amount": 999.99, "date": "2026-11-30", "category": "Office"})).unwrap();

    assert_eq!(month_spend_total(&conn, "2026-12").unwrap(), 115.50);
    assert_eq!(month_spend_total(&conn, "2026-11").unwrap(), 999.99);
    assert_eq!(month_spend_total(&conn, "2027-01").unwrap(), 0.0);

    let out = call(&conn, &t.finance, "save_invoice", json!({"number": "INV-001", "client": "Northwind", "amount": 4800, "status": "unpaid", "due_date": "2026-12-31"})).unwrap();
    assert!(out.contains("Saved invoice #1 INV-001 for Northwind: $4800.00 [unpaid]"), "unexpected: {out}");
    let out = call(&conn, &t.finance, "save_invoice", json!({"id": 1, "status": "paid"})).unwrap();
    assert!(out.contains("[paid]"), "unexpected: {out}");
    let err = call(&conn, &t.finance, "save_invoice", json!({"id": 1, "status": "lost"})).unwrap_err();
    assert!(err.contains("Invoice status must be one of"), "unexpected: {err}");

    let state = load_state(&t.dir).unwrap();
    assert_eq!(state.finance.spend.len(), 3);
    assert_eq!(state.finance.invoices.len(), 1);
    assert_eq!(state.finance.invoices[0].status, "paid");
    assert_eq!(state.finance.invoices[0].client, "Northwind");
    let spend_audit: Vec<_> = state.audit.iter().filter(|a| a.kind == "record" && a.ref_kind == "spend").collect();
    assert_eq!(spend_audit.len(), 3);
    assert!(spend_audit.iter().all(|a| a.actor == "Theo Park"));
    let invoice_audit: Vec<_> = state.audit.iter().filter(|a| a.kind == "record" && a.ref_kind == "invoice" && a.ref_id == "1").collect();
    assert_eq!(invoice_audit.len(), 2);
    assert!(invoice_audit.iter().any(|a| a.summary.contains("status unpaid -> paid")));

    let list = call(&conn, &t.finance, "finance_records", json!({})).unwrap();
    assert!(list.contains("Spend this month (2026-12): $115.50."), "unexpected: {list}");
    assert!(list.contains("Invoice #1: INV-001 for Northwind $4800.00 [paid]"), "unexpected: {list}");
}

/* ------------------------------------- 5. role records are isolated */

#[test]
fn a_hand_cannot_read_or_write_another_roles_records() {
    let t = team();
    let conn = open_db(&t.dir).unwrap();

    // Sales cannot touch finance, support or ops records.
    for (tool, args) in [
        ("finance_records", json!({})),
        ("save_spend", json!({"vendor": "Sneaky", "amount": 50, "date": "2026-12-01"})),
        ("save_invoice", json!({"number": "X-1", "client": "Sneaky", "amount": 50})),
        ("support_records", json!({})),
        ("save_ticket", json!({"subject": "Sneaky", "requester": "X"})),
        ("ops_records", json!({})),
        ("set_blocker", json!({"line": "Sneaky"})),
    ] {
        let err = call(&conn, &t.sales, tool, args).unwrap_err();
        assert!(err.contains("Refused"), "{tool} must be refused for Sales: {err}");
        assert!(err.contains("records only"), "{tool} refusal must say whose records: {err}");
        assert!(err.contains("own role's records"), "{tool} refusal must say own role: {err}");
    }
    // Finance cannot write sales or support records.
    let err = call(&conn, &t.finance, "save_deal", json!({"title": "Sneaky", "contact": 1})).unwrap_err();
    assert!(err.contains("Refused") && err.contains("Sales records only"), "unexpected: {err}");
    let err = call(&conn, &t.finance, "save_contact", json!({"name": "Sneaky"})).unwrap_err();
    assert!(err.contains("Refused") && err.contains("Sales records only"), "unexpected: {err}");
    let err = call(&conn, &t.support, "finance_records", json!({})).unwrap_err();
    assert!(err.contains("Refused") && err.contains("Finance records only"), "unexpected: {err}");
    // Ops cannot touch support or sales records.
    let err = call(&conn, &t.ops, "save_ticket", json!({"subject": "Sneaky", "requester": "X"})).unwrap_err();
    assert!(err.contains("Refused") && err.contains("Support records only"), "unexpected: {err}");
    let err = call(&conn, &t.ops, "save_deal", json!({"title": "Sneaky"})).unwrap_err();
    assert!(err.contains("Refused") && err.contains("Sales records only"), "unexpected: {err}");
    // The Chief of Staff and other roles have no record tools at all.
    for tool in ["sales_records", "support_records", "finance_records", "ops_records", "save_spend"] {
        let err = call(&conn, &t.chief, tool, json!({})).unwrap_err();
        assert!(err.contains("Refused") && err.contains("records only"), "chief must be refused {tool}: {err}");
    }
    // The stored state is still completely empty: nothing was written.
    let state = load_state(&t.dir).unwrap();
    assert!(state.sales.contacts.is_empty() && state.sales.deals.is_empty());
    assert!(state.support.tickets.is_empty() && state.support.refunds.is_empty());
    assert!(state.finance.spend.is_empty() && state.finance.invoices.is_empty());
    assert!(state.ops.suppliers.is_empty() && state.ops.orders.is_empty() && state.ops.blocker.line.is_empty());
    assert!(state.audit.iter().all(|a| a.kind != "record"), "refused calls must not audit as records");

    // Each role's tool list carries only its own record tools.
    let sales_tools = effective_tools("sales");
    assert!(sales_tools.iter().any(|n| n == "save_deal"));
    assert!(!sales_tools.iter().any(|n| n == "save_spend" || n == "save_ticket" || n == "save_order"));
    let finance_tools = effective_tools("finance");
    assert!(finance_tools.iter().any(|n| n == "save_spend"));
    assert!(!finance_tools.iter().any(|n| n == "save_deal"));
    let support_tools = effective_tools("support");
    assert!(support_tools.iter().any(|n| n == "log_refund"));
    assert!(!support_tools.iter().any(|n| n == "save_contact"));
    let ops_tools = effective_tools("ops");
    assert!(ops_tools.iter().any(|n| n == "set_blocker"));
    assert!(!ops_tools.iter().any(|n| n == "save_invoice"));
    for role in ["chief-of-staff", "marketing", "custom-designer"] {
        let tools = effective_tools(role);
        assert!(
            !tools.iter().any(|n| roster_core::positions::is_record_tool(n)),
            "{role} must not get role record tools"
        );
    }
    // A hand cannot write records through the shared proposal tool either.
    let err = call(&conn, &t.sales, "save_spend", json!({"vendor": "X", "amount": 10})).unwrap_err();
    assert!(err.contains("Refused"), "unexpected: {err}");
}

/* ------------------------------------- 6. ops records and blocker flag */

#[test]
fn ops_records_store_suppliers_orders_schedules_and_blocker() {
    let t = team();
    let conn = open_db(&t.dir).unwrap();

    assert!(call(&conn, &t.ops, "save_supplier", json!({"name": "Northwind Print", "contact": "print@northwind.example", "terms": "Net 14"})).unwrap().contains("Saved supplier #1 Northwind Print"));
    assert!(call(&conn, &t.ops, "save_order", json!({"supplier": "Northwind Print", "item": "Flyers 500", "expected_date": "2026-12-30", "status": "ordered"})).unwrap().contains("Saved order #1 \"Flyers 500\""));
    assert!(call(&conn, &t.ops, "save_schedule", json!({"title": "Stock count", "date": "2026-12-28", "time": "09:00", "owner": "Owen Brooks"})).unwrap().contains("Saved schedule #1 \"Stock count\" on 2026-12-28"));

    let out = call(&conn, &t.ops, "set_blocker", json!({"line": "Courier lost the print plates"})).unwrap();
    assert!(out.contains("Ops blocker set: Courier lost the print plates"), "unexpected: {out}");
    let list = call(&conn, &t.ops, "ops_records", json!({})).unwrap();
    assert!(list.contains("BLOCKED: Courier lost the print plates (set by Owen Brooks)"), "unexpected: {list}");
    assert!(list.contains("Order #1: Flyers 500 from Northwind Print [ordered] — expected 2026-12-30"), "unexpected: {list}");

    let out = call(&conn, &t.ops, "set_blocker", json!({"line": ""})).unwrap();
    assert!(out.contains("cleared"), "unexpected: {out}");
    let state = load_state(&t.dir).unwrap();
    assert!(state.ops.blocker.line.is_empty());
    assert_eq!(state.ops.orders[0].status, "ordered");
    assert_eq!(state.ops.orders[0].expected_date, "2026-12-30");
    assert_eq!(state.ops.suppliers[0].terms, "Net 14");
    assert_eq!(state.ops.schedules[0].time, "09:00");
    let actions: Vec<&str> = state.audit.iter().filter(|a| a.kind == "record").map(|a| a.action.as_str()).collect();
    assert!(actions.contains(&"blocked") && actions.contains(&"cleared"));
    assert!(state.audit.iter().filter(|a| a.kind == "record").all(|a| a.actor == "Owen Brooks"));

    // A bad order status is refused.
    let err = call(&conn, &t.ops, "save_order", json!({"id": 1, "status": "lost"})).unwrap_err();
    assert!(err.contains("Order status must be one of"), "unexpected: {err}");
}

/* ------------------------------------- 7. records survive restart */

#[test]
fn all_role_records_survive_app_restart() {
    let t = team();
    {
        let conn = open_db(&t.dir).unwrap();
        call(&conn, &t.sales, "save_contact", json!({"name": "Dana Whitfield", "company": "Northwind", "next_follow_up": "2026-12-30"})).unwrap();
        call(&conn, &t.sales, "save_deal", json!({"title": "Logo refresh", "contact": 1, "stage": "quoted", "value": 2400, "quote": "Two concepts for $2,400."})).unwrap();
        call(&conn, &t.support, "save_ticket", json!({"subject": "Damaged mug", "requester": "Jane Doe", "opened_date": "2026-12-20"})).unwrap();
        call(&conn, &t.support, "add_ticket_note", json!({"ticket": 1, "content": "Photo received."})).unwrap();
        call(&conn, &t.support, "log_refund", json!({"ticket": 1, "amount": 40, "note": "Refunded $40."})).unwrap();
        call(&conn, &t.finance, "save_spend", json!({"vendor": "Figma", "amount": 15.5, "date": "2026-12-03", "category": "Software"})).unwrap();
        call(&conn, &t.finance, "save_invoice", json!({"number": "INV-001", "client": "Northwind", "amount": 4800, "status": "unpaid"})).unwrap();
        call(&conn, &t.ops, "save_supplier", json!({"name": "Northwind Print", "terms": "Net 14"})).unwrap();
        call(&conn, &t.ops, "save_order", json!({"supplier": "Northwind Print", "item": "Flyers 500", "expected_date": "2026-12-30", "status": "ordered"})).unwrap();
        call(&conn, &t.ops, "save_schedule", json!({"title": "Stock count", "date": "2026-12-28"})).unwrap();
        call(&conn, &t.ops, "set_blocker", json!({"line": "Courier lost the print plates"})).unwrap();
    }
    // Close and reopen the app: a brand-new connection reads the same database.
    drop(open_db(&t.dir).ok());
    let state = load_state(&t.dir).unwrap();
    assert_eq!(state.sales.contacts.len(), 1);
    assert_eq!(state.sales.contacts[0].name, "Dana Whitfield");
    assert_eq!(state.sales.deals.len(), 1);
    assert_eq!(state.sales.deals[0].stage, "quoted");
    assert_eq!(state.sales.deals[0].value, 2400.0);
    assert_eq!(state.sales.deals[0].quote, "Two concepts for $2,400.");
    assert_eq!(state.support.tickets.len(), 1);
    assert_eq!(state.support.tickets[0].subject, "Damaged mug");
    assert_eq!(state.support.tickets[0].notes.len(), 1);
    assert_eq!(state.support.tickets[0].notes[0].content, "Photo received.");
    assert_eq!(state.support.refunds.len(), 1);
    assert_eq!(state.support.refunds[0].amount, 40.0);
    assert_eq!(state.finance.spend.len(), 1);
    assert_eq!(state.finance.spend[0].vendor, "Figma");
    assert_eq!(state.finance.invoices.len(), 1);
    assert_eq!(state.finance.invoices[0].number, "INV-001");
    assert_eq!(state.ops.suppliers.len(), 1);
    assert_eq!(state.ops.orders.len(), 1);
    assert_eq!(state.ops.orders[0].expected_date, "2026-12-30");
    assert_eq!(state.ops.schedules.len(), 1);
    assert_eq!(state.ops.blocker.line, "Courier lost the print plates");
    // Record audit rows survive too, newest first.
    let record_rows: Vec<_> = state.audit.iter().filter(|a| a.kind == "record").collect();
    assert_eq!(record_rows.len(), 11, "every record write leaves one audit row");
    assert!(record_rows.windows(2).all(|w| w[0].id > w[1].id), "audit stays newest first");
}

/* ------------------------------------- 8. old database gains record tables */

#[test]
fn older_database_gets_record_tables_on_open() {
    let t = team();
    {
        let conn = open_db(&t.dir).unwrap();
        for table in [
            "support_notes",
            "support_refunds",
            "support_tickets",
            "sales_deals",
            "sales_contacts",
            "finance_spend",
            "finance_invoices",
            "ops_suppliers",
            "ops_orders",
            "ops_schedules",
        ] {
            conn.execute(&format!("DROP TABLE {table}"), []).unwrap();
        }
    }
    // Opening the old company again creates the missing tables and reads cleanly.
    let conn = open_db(&t.dir).unwrap();
    let state = load_state_conn(&conn, &t.dir).unwrap();
    assert!(state.sales.contacts.is_empty() && state.sales.deals.is_empty());
    assert!(state.finance.spend.is_empty() && state.finance.invoices.is_empty());
    assert!(state.ops.blocker.line.is_empty());
    let out = call(&conn, &t.sales, "save_contact", json!({"name": "Dana Whitfield"})).unwrap();
    assert!(out.contains("Saved contact #1 Dana Whitfield"), "unexpected: {out}");
}
