use rusqlite::{params, Connection};

use crate::db::{audit_conn, now_ms, request_approval_full_conn, CardContext};
use crate::models::{
    Approval, CardFact, FinanceRecords, Hand, Invoice, OpsBlocker, OpsOrder, OpsRecords, OpsSchedule,
    SalesContact, SalesDeal, SalesRecords, SpendEntry, SupportRecords, SupportRefund, SupportTicket,
    TicketNote, Supplier, DEAL_STAGES, INVOICE_STATUSES, ORDER_STATUSES, TICKET_STATUSES,
};

/// A refund or credit of this amount or more always stops and raises a card.
pub const REFUND_APPROVAL_THRESHOLD: f64 = 250.0;

/// Create the role record tables on new and older databases alike.
pub fn ensure_tables(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS sales_contacts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            company TEXT NOT NULL DEFAULT '',
            email TEXT NOT NULL DEFAULT '',
            phone TEXT NOT NULL DEFAULT '',
            last_contact TEXT NOT NULL DEFAULT '',
            next_follow_up TEXT NOT NULL DEFAULT '',
            notes TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sales_deals (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            contact_id INTEGER NOT NULL REFERENCES sales_contacts(id),
            stage TEXT NOT NULL DEFAULT 'new' CHECK (stage IN ('new', 'talking', 'quoted', 'won', 'lost')),
            value REAL NOT NULL DEFAULT 0,
            next_follow_up TEXT NOT NULL DEFAULT '',
            quote TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS support_tickets (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            subject TEXT NOT NULL,
            requester TEXT NOT NULL DEFAULT '',
            opened_date TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'waiting', 'solved')),
            escalated INTEGER NOT NULL DEFAULT 0,
            escalation_approval_id INTEGER,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS support_notes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ticket_id INTEGER NOT NULL REFERENCES support_tickets(id) ON DELETE CASCADE,
            author TEXT NOT NULL,
            hand_id INTEGER,
            content TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_support_notes_ticket ON support_notes(ticket_id, id);
        CREATE TABLE IF NOT EXISTS support_refunds (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ticket_id INTEGER NOT NULL REFERENCES support_tickets(id),
            amount REAL NOT NULL,
            note TEXT NOT NULL DEFAULT '',
            actor TEXT NOT NULL,
            hand_id INTEGER,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS finance_spend (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            vendor TEXT NOT NULL,
            amount REAL NOT NULL,
            date TEXT NOT NULL,
            category TEXT NOT NULL DEFAULT '',
            note TEXT NOT NULL DEFAULT '',
            actor TEXT NOT NULL,
            hand_id INTEGER,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS finance_invoices (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            number TEXT NOT NULL,
            client TEXT NOT NULL,
            amount REAL NOT NULL,
            status TEXT NOT NULL DEFAULT 'unpaid' CHECK (status IN ('unpaid', 'paid', 'overdue')),
            due_date TEXT NOT NULL DEFAULT '',
            actor TEXT NOT NULL,
            hand_id INTEGER,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS ops_suppliers (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            contact TEXT NOT NULL DEFAULT '',
            terms TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS ops_orders (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            supplier TEXT NOT NULL,
            item TEXT NOT NULL,
            expected_date TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'planned' CHECK (status IN ('planned', 'ordered', 'shipped', 'received', 'cancelled')),
            note TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS ops_schedules (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            date TEXT NOT NULL,
            time TEXT NOT NULL DEFAULT '',
            owner TEXT NOT NULL DEFAULT '',
            note TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        "#,
    )
    .map_err(|e| format!("Could not prepare the record tables: {e}"))
}

/* --------------------------------------------------------------- helpers */

fn money(amount: f64) -> String {
    format!("${amount:.2}")
}

/// Today as YYYY-MM-DD (UTC), the same form the board uses.
pub fn today_date() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

/// The current month as YYYY-MM.
pub fn current_month() -> String {
    today_date().chars().take(7).collect()
}

/// A deal is overdue when it has a follow-up date before today and is still open.
pub fn is_overdue(stage: &str, next_follow_up: &str, today: &str) -> bool {
    let date = next_follow_up.trim();
    if date.is_empty() || stage == "won" || stage == "lost" {
        return false;
    }
    date < today
}

fn clean_date(raw: &str, label: &str, required: bool) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        if required {
            return Err(format!("{label} needs a date as YYYY-MM-DD."));
        }
        return Ok(String::new());
    }
    let bytes = value.as_bytes();
    let shape_ok = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes.iter().enumerate().all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit());
    if !shape_ok {
        return Err(format!("{label} must be a date as YYYY-MM-DD, for example 2026-12-24. Got \"{value}\"."));
    }
    let month: u32 = value[5..7].parse().unwrap_or(0);
    let day: u32 = value[8..10].parse().unwrap_or(0);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return Err(format!("{label} is not a real date: \"{value}\". Use YYYY-MM-DD."));
    }
    Ok(value.to_string())
}

fn clean_amount(raw: f64, label: &str) -> Result<f64, String> {
    if !raw.is_finite() || raw < 0.0 {
        return Err(format!("{label} must be zero or more."));
    }
    Ok((raw * 100.0).round() / 100.0)
}

fn timestamp() -> String {
    let now = now_ms();
    format!("{now}")
}

fn parse_ts(raw: &str) -> i64 {
    raw.trim().parse::<i64>().unwrap_or(0)
}

fn meta_get(conn: &Connection, key: &str) -> Result<String, String> {
    use rusqlite::OptionalExtension;
    conn.query_row("SELECT value FROM meta WHERE key = ?1", params![key], |row| row.get(0))
        .optional()
        .map_err(|e| format!("Could not read company data: {e}"))
        .map(|v| v.unwrap_or_default())
}

fn meta_set(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| format!("Could not save company data: {e}"))?;
    Ok(())
}

/* ----------------------------------------------------------------- sales */

fn contact_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SalesContact> {
    Ok(SalesContact {
        id: row.get(0)?,
        name: row.get(1)?,
        company: row.get(2)?,
        email: row.get(3)?,
        phone: row.get(4)?,
        last_contact: row.get(5)?,
        next_follow_up: row.get(6)?,
        notes: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

pub fn list_contacts(conn: &Connection) -> Result<Vec<SalesContact>, String> {
    let mut stmt = conn
        .prepare("SELECT id, name, company, email, phone, last_contact, next_follow_up, notes, created_at, updated_at FROM sales_contacts ORDER BY name COLLATE NOCASE, id")
        .map_err(|e| format!("Could not read contacts: {e}"))?;
    let rows = stmt
        .query_map([], contact_from_row)
        .map_err(|e| format!("Could not read contacts: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read contacts: {e}"))
}

fn get_contact_conn(conn: &Connection, id: i64) -> Result<Option<SalesContact>, String> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT id, name, company, email, phone, last_contact, next_follow_up, notes, created_at, updated_at FROM sales_contacts WHERE id = ?1",
        params![id],
        contact_from_row,
    )
    .optional()
    .map_err(|e| format!("Could not read the contact: {e}"))
}

fn deal_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SalesDeal> {
    Ok(SalesDeal {
        id: row.get(0)?,
        title: row.get(1)?,
        contact_id: row.get(2)?,
        contact_name: row.get(3)?,
        stage: row.get(4)?,
        value: row.get(5)?,
        next_follow_up: row.get(6)?,
        quote: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

pub fn list_deals(conn: &Connection) -> Result<Vec<SalesDeal>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT d.id, d.title, d.contact_id, COALESCE(c.name, ''), d.stage, d.value, d.next_follow_up, d.quote, d.created_at, d.updated_at
             FROM sales_deals d LEFT JOIN sales_contacts c ON c.id = d.contact_id
             ORDER BY CASE WHEN d.next_follow_up = '' THEN 1 ELSE 0 END, d.next_follow_up, d.id",
        )
        .map_err(|e| format!("Could not read deals: {e}"))?;
    let rows = stmt
        .query_map([], deal_from_row)
        .map_err(|e| format!("Could not read deals: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read deals: {e}"))
}

fn get_deal_conn(conn: &Connection, id: i64) -> Result<Option<SalesDeal>, String> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT d.id, d.title, d.contact_id, COALESCE(c.name, ''), d.stage, d.value, d.next_follow_up, d.quote, d.created_at, d.updated_at
         FROM sales_deals d LEFT JOIN sales_contacts c ON c.id = d.contact_id WHERE d.id = ?1",
        params![id],
        deal_from_row,
    )
    .optional()
    .map_err(|e| format!("Could not read the deal: {e}"))
}

pub fn list_sales_records(conn: &Connection) -> Result<SalesRecords, String> {
    Ok(SalesRecords {
        contacts: list_contacts(conn)?,
        deals: list_deals(conn)?,
    })
}

/// Create a contact (id None) or update one. Only the given fields change.
#[allow(clippy::too_many_arguments)]
pub fn save_contact_conn(
    conn: &Connection,
    actor: &str,
    hand_id: Option<i64>,
    id: Option<i64>,
    name: Option<&str>,
    company: Option<&str>,
    email: Option<&str>,
    phone: Option<&str>,
    last_contact: Option<&str>,
    next_follow_up: Option<&str>,
    notes: Option<&str>,
) -> Result<SalesContact, String> {
    let now = now_ms();
    let existing = match id {
        Some(existing_id) => Some(
            get_contact_conn(conn, existing_id)?
                .ok_or_else(|| format!("Contact #{existing_id} does not exist. Use sales_records to see contact ids."))?,
        ),
        None => None,
    };
    let pick = |new: Option<&str>, old: &str| new.map(|s| s.trim().to_string()).unwrap_or_else(|| old.to_string());
    let name = match (&existing, name) {
        (_, Some(value)) if !value.trim().is_empty() => value.trim().to_string(),
        (Some(old), _) => old.name.clone(),
        _ => return Err("A contact needs a name.".to_string()),
    };
    let company = pick(company, existing.as_ref().map(|c| c.company.as_str()).unwrap_or(""));
    let email = pick(email, existing.as_ref().map(|c| c.email.as_str()).unwrap_or(""));
    let phone = pick(phone, existing.as_ref().map(|c| c.phone.as_str()).unwrap_or(""));
    let last = clean_date(
        &pick(last_contact, existing.as_ref().map(|c| c.last_contact.as_str()).unwrap_or("")),
        "Last contact",
        false,
    )?;
    let next = clean_date(
        &pick(next_follow_up, existing.as_ref().map(|c| c.next_follow_up.as_str()).unwrap_or("")),
        "Next follow-up",
        false,
    )?;
    let notes = pick(notes, existing.as_ref().map(|c| c.notes.as_str()).unwrap_or(""));
    let contact_id = match &existing {
        Some(old) => {
            conn.execute(
                "UPDATE sales_contacts SET name = ?1, company = ?2, email = ?3, phone = ?4, last_contact = ?5, next_follow_up = ?6, notes = ?7, updated_at = ?8 WHERE id = ?9",
                params![name, company, email, phone, last, next, notes, now, old.id],
            )
            .map_err(|e| format!("Could not update the contact: {e}"))?;
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "updated",
                &format!("Updated contact #{} {}", old.id, name),
                "contact",
                &old.id.to_string(),
            )?;
            old.id
        }
        None => {
            conn.execute(
                "INSERT INTO sales_contacts(name, company, email, phone, last_contact, next_follow_up, notes, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
                params![name, company, email, phone, last, next, notes, now],
            )
            .map_err(|e| format!("Could not save the contact: {e}"))?;
            let new_id = conn.last_insert_rowid();
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "created",
                &format!("Added contact #{} {}", new_id, name),
                "contact",
                &new_id.to_string(),
            )?;
            new_id
        }
    };
    get_contact_conn(conn, contact_id)?.ok_or_else(|| "The contact could not be read back.".to_string())
}

/// Create a deal (id None) or update one, including moving its stage.
#[allow(clippy::too_many_arguments)]
pub fn save_deal_conn(
    conn: &Connection,
    actor: &str,
    hand_id: Option<i64>,
    id: Option<i64>,
    title: Option<&str>,
    contact_id: Option<i64>,
    stage: Option<&str>,
    value: Option<f64>,
    next_follow_up: Option<&str>,
    quote: Option<&str>,
) -> Result<SalesDeal, String> {
    let now = now_ms();
    let existing = match id {
        Some(existing_id) => Some(
            get_deal_conn(conn, existing_id)?
                .ok_or_else(|| format!("Deal #{existing_id} does not exist. Use sales_records to see deal ids."))?,
        ),
        None => None,
    };
    let title = match (&existing, title) {
        (_, Some(value)) if !value.trim().is_empty() => value.trim().to_string(),
        (Some(old), _) => old.title.clone(),
        _ => return Err("A deal needs a title.".to_string()),
    };
    let contact_id = match (contact_id, &existing) {
        (Some(cid), _) => cid,
        (None, Some(old)) => old.contact_id,
        (None, None) => return Err("A deal needs a contact. Use save_contact first, then give the contact id.".to_string()),
    };
    let contact = get_contact_conn(conn, contact_id)?
        .ok_or_else(|| format!("Contact #{contact_id} does not exist. Use sales_records to see contact ids."))?;
    let stage = stage
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_else(|| existing.as_ref().map(|d| d.stage.clone()).unwrap_or_else(|| "new".to_string()));
    if !DEAL_STAGES.contains(&stage.as_str()) {
        return Err(format!("Deal stage must be one of: {}.", DEAL_STAGES.join(", ")));
    }
    let value = match (value, &existing) {
        (Some(v), _) => clean_amount(v, "Deal value")?,
        (None, Some(old)) => old.value,
        (None, None) => 0.0,
    };
    let raw_next = match next_follow_up {
        Some(v) => v.trim().to_string(),
        None => existing.as_ref().map(|d| d.next_follow_up.clone()).unwrap_or_default(),
    };
    let next = clean_date(&raw_next, "Next follow-up", false)?;
    let quote = match quote {
        Some(q) => q.trim().to_string(),
        None => existing.as_ref().map(|d| d.quote.clone()).unwrap_or_default(),
    };
    let deal_id = match &existing {
        Some(old) => {
            conn.execute(
                "UPDATE sales_deals SET title = ?1, contact_id = ?2, stage = ?3, value = ?4, next_follow_up = ?5, quote = ?6, updated_at = ?7 WHERE id = ?8",
                params![title, contact_id, stage, value, next, quote, now, old.id],
            )
            .map_err(|e| format!("Could not update the deal: {e}"))?;
            let stage_note = if old.stage != stage {
                format!(" (stage {} -> {})", old.stage, stage)
            } else {
                String::new()
            };
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "updated",
                &format!("Updated deal #{} \"{}\": {}, {}{}", old.id, title, stage, money(value), stage_note),
                "deal",
                &old.id.to_string(),
            )?;
            old.id
        }
        None => {
            conn.execute(
                "INSERT INTO sales_deals(title, contact_id, stage, value, next_follow_up, quote, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
                params![title, contact_id, stage, value, next, quote, now],
            )
            .map_err(|e| format!("Could not save the deal: {e}"))?;
            let new_id = conn.last_insert_rowid();
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "created",
                &format!("Added deal #{} \"{}\" for {}: {}, {}", new_id, title, contact.name, stage, money(value)),
                "deal",
                &new_id.to_string(),
            )?;
            new_id
        }
    };
    get_deal_conn(conn, deal_id)?.ok_or_else(|| "The deal could not be read back.".to_string())
}

/* --------------------------------------------------------------- support */

fn ticket_status(raw: &str) -> Result<String, String> {
    let status = raw.trim().to_lowercase();
    if !TICKET_STATUSES.contains(&status.as_str()) {
        return Err(format!("Ticket status must be one of: {}.", TICKET_STATUSES.join(", ")));
    }
    Ok(status)
}

fn note_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TicketNote> {
    Ok(TicketNote {
        id: row.get(0)?,
        ticket_id: row.get(1)?,
        author: row.get(2)?,
        hand_id: row.get(3)?,
        content: row.get(4)?,
        created_at: row.get(5)?,
    })
}

fn notes_for_ticket(conn: &Connection, ticket_id: i64) -> Result<Vec<TicketNote>, String> {
    let mut stmt = conn
        .prepare("SELECT id, ticket_id, author, hand_id, content, created_at FROM support_notes WHERE ticket_id = ?1 ORDER BY id")
        .map_err(|e| format!("Could not read ticket notes: {e}"))?;
    let rows = stmt
        .query_map(params![ticket_id], note_from_row)
        .map_err(|e| format!("Could not read ticket notes: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read ticket notes: {e}"))
}

pub fn list_tickets(conn: &Connection) -> Result<Vec<SupportTicket>, String> {
    let mut stmt = conn
        .prepare("SELECT id, subject, requester, opened_date, status, escalated, escalation_approval_id, created_at, updated_at FROM support_tickets ORDER BY CASE WHEN status = 'solved' THEN 1 ELSE 0 END, id DESC")
        .map_err(|e| format!("Could not read tickets: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(SupportTicket {
                id: row.get(0)?,
                subject: row.get(1)?,
                requester: row.get(2)?,
                opened_date: row.get(3)?,
                status: row.get(4)?,
                escalated: row.get::<_, i64>(5)? != 0,
                escalation_approval_id: row.get(6)?,
                notes: Vec::new(),
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })
        .map_err(|e| format!("Could not read tickets: {e}"))?;
    let mut tickets = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read tickets: {e}"))?;
    for ticket in &mut tickets {
        ticket.notes = notes_for_ticket(conn, ticket.id)?;
    }
    Ok(tickets)
}

pub fn get_ticket(conn: &Connection, id: i64) -> Result<Option<SupportTicket>, String> {
    Ok(list_tickets(conn)?.into_iter().find(|t| t.id == id))
}

pub fn list_refunds(conn: &Connection) -> Result<Vec<SupportRefund>, String> {
    let mut stmt = conn
        .prepare("SELECT id, ticket_id, amount, note, actor, hand_id, created_at FROM support_refunds ORDER BY id DESC")
        .map_err(|e| format!("Could not read refunds: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(SupportRefund {
                id: row.get(0)?,
                ticket_id: row.get(1)?,
                amount: row.get(2)?,
                note: row.get(3)?,
                actor: row.get(4)?,
                hand_id: row.get(5)?,
                created_at: row.get(6)?,
            })
        })
        .map_err(|e| format!("Could not read refunds: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read refunds: {e}"))
}

pub fn list_support_records(conn: &Connection) -> Result<SupportRecords, String> {
    Ok(SupportRecords {
        tickets: list_tickets(conn)?,
        refunds: list_refunds(conn)?,
    })
}

/// Create a ticket (id None) or update one.
pub fn save_ticket_conn(
    conn: &Connection,
    actor: &str,
    hand_id: Option<i64>,
    id: Option<i64>,
    subject: Option<&str>,
    requester: Option<&str>,
    opened_date: Option<&str>,
    status: Option<&str>,
) -> Result<SupportTicket, String> {
    let now = now_ms();
    let existing = match id {
        Some(existing_id) => Some(
            get_ticket(conn, existing_id)?
                .ok_or_else(|| format!("Ticket #{existing_id} does not exist. Use support_records to see ticket ids."))?,
        ),
        None => None,
    };
    let subject = match (&existing, subject) {
        (_, Some(value)) if !value.trim().is_empty() => value.trim().to_string(),
        (Some(old), _) => old.subject.clone(),
        _ => return Err("A ticket needs a subject.".to_string()),
    };
    let requester = match requester {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|t| t.requester.clone()).unwrap_or_default(),
    };
    if requester.is_empty() && existing.is_none() {
        return Err("A ticket needs a requester: who asked for help.".to_string());
    }
    let raw_opened = match opened_date {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|t| t.opened_date.clone()).unwrap_or_default(),
    };
    let opened = if raw_opened.is_empty() && existing.is_none() {
        clean_date(&today_date(), "Opened date", true)?
    } else {
        clean_date(&raw_opened, "Opened date", false)?
    };
    let status = match status {
        Some(value) => ticket_status(value)?,
        None => existing.as_ref().map(|t| t.status.clone()).unwrap_or_else(|| "open".to_string()),
    };
    let ticket_id = match &existing {
        Some(old) => {
            conn.execute(
                "UPDATE support_tickets SET subject = ?1, requester = ?2, opened_date = ?3, status = ?4, updated_at = ?5 WHERE id = ?6",
                params![subject, requester, opened, status, now, old.id],
            )
            .map_err(|e| format!("Could not update the ticket: {e}"))?;
            let status_note = if old.status != status {
                format!(" (status {} -> {})", old.status, status)
            } else {
                String::new()
            };
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "updated",
                &format!("Updated ticket #{} \"{}\": {}{}", old.id, subject, status, status_note),
                "ticket",
                &old.id.to_string(),
            )?;
            old.id
        }
        None => {
            conn.execute(
                "INSERT INTO support_tickets(subject, requester, opened_date, status, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                params![subject, requester, opened, status, now],
            )
            .map_err(|e| format!("Could not save the ticket: {e}"))?;
            let new_id = conn.last_insert_rowid();
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "created",
                &format!("Opened ticket #{} \"{}\" for {}", new_id, subject, requester),
                "ticket",
                &new_id.to_string(),
            )?;
            new_id
        }
    };
    get_ticket(conn, ticket_id)?.ok_or_else(|| "The ticket could not be read back.".to_string())
}

pub fn add_ticket_note_conn(
    conn: &Connection,
    actor: &str,
    hand_id: Option<i64>,
    ticket_id: i64,
    content: &str,
) -> Result<TicketNote, String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("A ticket note needs text.".to_string());
    }
    let ticket = get_ticket(conn, ticket_id)?
        .ok_or_else(|| format!("Ticket #{ticket_id} does not exist. Use support_records to see ticket ids."))?;
    let now = now_ms();
    conn.execute(
        "INSERT INTO support_notes(ticket_id, author, hand_id, content, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![ticket_id, actor, hand_id, content, now],
    )
    .map_err(|e| format!("Could not save the ticket note: {e}"))?;
    let note_id = conn.last_insert_rowid();
    conn.execute("UPDATE support_tickets SET updated_at = ?1 WHERE id = ?2", params![now, ticket_id])
        .map_err(|e| format!("Could not update the ticket: {e}"))?;
    audit_conn(
        conn,
        actor,
        hand_id,
        "record",
        "updated",
        &format!("Added a note to ticket #{} \"{}\"", ticket.id, ticket.subject),
        "ticket",
        &ticket_id.to_string(),
    )?;
    Ok(TicketNote {
        id: note_id,
        ticket_id,
        author: actor.to_string(),
        hand_id,
        content: content.to_string(),
        created_at: now,
    })
}

/// Escalate a ticket to the owner with an approval card (kind other) that
/// carries the exact reply text. The ticket is marked escalated with the card id.
pub fn escalate_ticket_conn(
    conn: &Connection,
    hand: &Hand,
    ticket_id: i64,
    reply: &str,
    extra_facts: &[CardFact],
) -> Result<(SupportTicket, Approval), String> {
    let reply = reply.trim();
    if reply.is_empty() {
        return Err("escalate_ticket needs the exact reply text the owner should approve.".to_string());
    }
    let ticket = get_ticket(conn, ticket_id)?
        .ok_or_else(|| format!("Ticket #{ticket_id} does not exist. Use support_records to see ticket ids."))?;
    let mut facts = vec![
        CardFact { label: "Ticket".to_string(), value: format!("#{} {}", ticket.id, ticket.subject) },
        CardFact { label: "Requester".to_string(), value: ticket.requester.clone() },
    ];
    for fact in extra_facts {
        if !facts.iter().any(|f| f.label.eq_ignore_ascii_case(&fact.label)) {
            facts.push(fact.clone());
        }
    }
    let approval = request_approval_full_conn(
        conn,
        Some(hand.id),
        &hand.name,
        "other",
        &format!("Escalation: {}", ticket.subject),
        if ticket.requester.is_empty() { None } else { Some(ticket.requester.as_str()) },
        reply,
        &CardContext { facts: &facts, job_id: None, job_title: "", chat_channel: "" },
    )?;
    let now = now_ms();
    conn.execute(
        "UPDATE support_tickets SET escalated = 1, escalation_approval_id = ?1, updated_at = ?2 WHERE id = ?3",
        params![approval.id, now, ticket_id],
    )
    .map_err(|e| format!("Could not mark the ticket escalated: {e}"))?;
    audit_conn(
        conn,
        &hand.name,
        Some(hand.id),
        "record",
        "escalated",
        &format!("Escalated ticket #{} \"{}\" with approval card #{}", ticket.id, ticket.subject, approval.id),
        "ticket",
        &ticket_id.to_string(),
    )?;
    let ticket = get_ticket(conn, ticket_id)?.ok_or_else(|| "The ticket could not be read back.".to_string())?;
    Ok((ticket, approval))
}

/// Log a small refund (under $250). At $250 or more nothing is logged or
/// promised: an approval card is raised and the call stops with a refusal.
pub fn log_refund_conn(
    conn: &Connection,
    hand: &Hand,
    ticket_id: i64,
    amount: f64,
    note: &str,
) -> Result<SupportRefund, String> {
    let amount = clean_amount(amount, "Refund amount")?;
    if amount <= 0.0 {
        return Err("A refund needs an amount above zero.".to_string());
    }
    let note = note.trim();
    if note.is_empty() {
        return Err("Give the exact reply text for the customer with the refund.".to_string());
    }
    let ticket = get_ticket(conn, ticket_id)?
        .ok_or_else(|| format!("Ticket #{ticket_id} does not exist. Use support_records to see ticket ids."))?;
    if amount >= REFUND_APPROVAL_THRESHOLD {
        let facts = vec![
            CardFact { label: "Ticket".to_string(), value: format!("#{} {}", ticket.id, ticket.subject) },
            CardFact { label: "Requester".to_string(), value: ticket.requester.clone() },
            CardFact { label: "Refund amount".to_string(), value: money(amount) },
        ];
        let approval = request_approval_full_conn(
            conn,
            Some(hand.id),
            &hand.name,
            "other",
            &format!("Refund {} for ticket #{}", money(amount), ticket.id),
            if ticket.requester.is_empty() { None } else { Some(ticket.requester.as_str()) },
            note,
            &CardContext { facts: &facts, job_id: None, job_title: "", chat_channel: "" },
        )?;
        let now = now_ms();
        conn.execute(
            "UPDATE support_tickets SET escalated = 1, escalation_approval_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![approval.id, now, ticket.id],
        )
        .map_err(|e| format!("Could not mark the ticket escalated: {e}"))?;
        audit_conn(
            conn,
            &hand.name,
            Some(hand.id),
            "record",
            "escalated",
            &format!(
                "Escalated refund of {} on ticket #{} \"{}\" with approval card #{}",
                money(amount), ticket.id, ticket.subject, approval.id
            ),
            "ticket",
            &ticket.id.to_string(),
        )?;
        return Err(format!(
            "Stopped: a refund of {} is ${:.0} or more. Nothing is promised or logged yet. Approval card #{} was raised for the owner; wait for the owner's decision before you promise anything. Read it with my_cards.",
            money(amount), REFUND_APPROVAL_THRESHOLD, approval.id
        ));
    }
    let now = now_ms();
    conn.execute(
        "INSERT INTO support_refunds(ticket_id, amount, note, actor, hand_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![ticket_id, amount, note, hand.name, hand.id, now],
    )
    .map_err(|e| format!("Could not log the refund: {e}"))?;
    let id = conn.last_insert_rowid();
    audit_conn(
        conn,
        &hand.name,
        Some(hand.id),
        "record",
        "refunded",
        &format!("Logged refund #{} of {} on ticket #{} \"{}\"", id, money(amount), ticket.id, ticket.subject),
        "refund",
        &id.to_string(),
    )?;
    Ok(SupportRefund {
        id,
        ticket_id,
        amount,
        note: note.to_string(),
        actor: hand.name.clone(),
        hand_id: Some(hand.id),
        created_at: now,
    })
}

/* --------------------------------------------------------------- finance */

fn invoice_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Invoice> {
    Ok(Invoice {
        id: row.get(0)?,
        number: row.get(1)?,
        client: row.get(2)?,
        amount: row.get(3)?,
        status: row.get(4)?,
        due_date: row.get(5)?,
        actor: row.get(6)?,
        hand_id: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

pub fn list_spend(conn: &Connection) -> Result<Vec<SpendEntry>, String> {
    let mut stmt = conn
        .prepare("SELECT id, vendor, amount, date, category, note, actor, hand_id, created_at FROM finance_spend ORDER BY date DESC, id DESC")
        .map_err(|e| format!("Could not read spend: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(SpendEntry {
                id: row.get(0)?,
                vendor: row.get(1)?,
                amount: row.get(2)?,
                date: row.get(3)?,
                category: row.get(4)?,
                note: row.get(5)?,
                actor: row.get(6)?,
                hand_id: row.get(7)?,
                created_at: row.get(8)?,
            })
        })
        .map_err(|e| format!("Could not read spend: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read spend: {e}"))
}

fn get_spend_conn(conn: &Connection, id: i64) -> Result<Option<SpendEntry>, String> {
    Ok(list_spend(conn)?.into_iter().find(|s| s.id == id))
}

pub fn list_invoices(conn: &Connection) -> Result<Vec<Invoice>, String> {
    let mut stmt = conn
        .prepare("SELECT id, number, client, amount, status, due_date, actor, hand_id, created_at, updated_at FROM finance_invoices ORDER BY CASE WHEN status = 'paid' THEN 1 ELSE 0 END, id DESC")
        .map_err(|e| format!("Could not read invoices: {e}"))?;
    let rows = stmt
        .query_map([], invoice_from_row)
        .map_err(|e| format!("Could not read invoices: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read invoices: {e}"))
}

fn get_invoice_conn(conn: &Connection, id: i64) -> Result<Option<Invoice>, String> {
    Ok(list_invoices(conn)?.into_iter().find(|i| i.id == id))
}

pub fn list_finance_records(conn: &Connection) -> Result<FinanceRecords, String> {
    Ok(FinanceRecords {
        spend: list_spend(conn)?,
        invoices: list_invoices(conn)?,
    })
}

/// Sum of every spend entry whose date starts with the month key (YYYY-MM).
pub fn month_spend_total(conn: &Connection, month: &str) -> Result<f64, String> {
    let prefix = format!("{}%", month.trim());
    let cents: f64 = conn
        .query_row(
            "SELECT COALESCE(SUM(amount), 0) FROM finance_spend WHERE date LIKE ?1",
            params![prefix],
            |row| row.get(0),
        )
        .map_err(|e| format!("Could not total the month spend: {e}"))?;
    Ok((cents * 100.0).round() / 100.0)
}

/// Create a spend entry (id None) or update one.
#[allow(clippy::too_many_arguments)]
pub fn save_spend_conn(
    conn: &Connection,
    actor: &str,
    hand_id: Option<i64>,
    id: Option<i64>,
    vendor: Option<&str>,
    amount: Option<f64>,
    date: Option<&str>,
    category: Option<&str>,
    note: Option<&str>,
) -> Result<SpendEntry, String> {
    let now = now_ms();
    let existing = match id {
        Some(existing_id) => Some(
            get_spend_conn(conn, existing_id)?
                .ok_or_else(|| format!("Spend entry #{existing_id} does not exist. Use finance_records to see spend ids."))?,
        ),
        None => None,
    };
    let vendor = match (&existing, vendor) {
        (_, Some(value)) if !value.trim().is_empty() => value.trim().to_string(),
        (Some(old), _) => old.vendor.clone(),
        _ => return Err("A spend entry needs a vendor.".to_string()),
    };
    let amount = match (amount, &existing) {
        (Some(value), _) => clean_amount(value, "Spend amount")?,
        (None, Some(old)) => old.amount,
        (None, None) => return Err("A spend entry needs an amount.".to_string()),
    };
    let raw_date = match date {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|s| s.date.clone()).unwrap_or_default(),
    };
    let spend_date = if raw_date.is_empty() && existing.is_none() {
        clean_date(&today_date(), "Spend date", true)?
    } else {
        clean_date(&raw_date, "Spend date", true)?
    };
    let category = match category {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|s| s.category.clone()).unwrap_or_default(),
    };
    let note = match note {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|s| s.note.clone()).unwrap_or_default(),
    };
    let spend_id = match &existing {
        Some(old) => {
            conn.execute(
                "UPDATE finance_spend SET vendor = ?1, amount = ?2, date = ?3, category = ?4, note = ?5 WHERE id = ?6",
                params![vendor, amount, spend_date, category, note, old.id],
            )
            .map_err(|e| format!("Could not update the spend entry: {e}"))?;
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "updated",
                &format!("Updated spend #{}: {} {}", old.id, vendor, money(amount)),
                "spend",
                &old.id.to_string(),
            )?;
            old.id
        }
        None => {
            conn.execute(
                "INSERT INTO finance_spend(vendor, amount, date, category, note, actor, hand_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![vendor, amount, spend_date, category, note, actor, hand_id, now],
            )
            .map_err(|e| format!("Could not save the spend entry: {e}"))?;
            let new_id = conn.last_insert_rowid();
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "created",
                &format!(
                    "Logged spend #{}: {} {} on {}{}",
                    new_id,
                    vendor,
                    money(amount),
                    spend_date,
                    if category.is_empty() { String::new() } else { format!(" ({category})") }
                ),
                "spend",
                &new_id.to_string(),
            )?;
            new_id
        }
    };
    get_spend_conn(conn, spend_id)?.ok_or_else(|| "The spend entry could not be read back.".to_string())
}

/// Create an invoice (id None) or update one, including its payment status.
#[allow(clippy::too_many_arguments)]
pub fn save_invoice_conn(
    conn: &Connection,
    actor: &str,
    hand_id: Option<i64>,
    id: Option<i64>,
    number: Option<&str>,
    client: Option<&str>,
    amount: Option<f64>,
    status: Option<&str>,
    due_date: Option<&str>,
) -> Result<Invoice, String> {
    let now = now_ms();
    let existing = match id {
        Some(existing_id) => Some(
            get_invoice_conn(conn, existing_id)?.ok_or_else(|| {
                format!("Invoice #{existing_id} does not exist. Use finance_records to see invoice ids.")
            })?,
        ),
        None => None,
    };
    let number = match (&existing, number) {
        (_, Some(value)) if !value.trim().is_empty() => value.trim().to_string(),
        (Some(old), _) => old.number.clone(),
        _ => return Err("An invoice needs a number.".to_string()),
    };
    let client = match (&existing, client) {
        (_, Some(value)) if !value.trim().is_empty() => value.trim().to_string(),
        (Some(old), _) => old.client.clone(),
        _ => return Err("An invoice needs a client.".to_string()),
    };
    let amount = match (amount, &existing) {
        (Some(value), _) => clean_amount(value, "Invoice amount")?,
        (None, Some(old)) => old.amount,
        (None, None) => return Err("An invoice needs an amount.".to_string()),
    };
    let status = match status {
        Some(value) => {
            let s = value.trim().to_lowercase();
            if !INVOICE_STATUSES.contains(&s.as_str()) {
                return Err(format!("Invoice status must be one of: {}.", INVOICE_STATUSES.join(", ")));
            }
            s
        }
        None => existing.as_ref().map(|i| i.status.clone()).unwrap_or_else(|| "unpaid".to_string()),
    };
    let raw_due = match due_date {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|i| i.due_date.clone()).unwrap_or_default(),
    };
    let due = clean_date(&raw_due, "Due date", false)?;
    let invoice_id = match &existing {
        Some(old) => {
            conn.execute(
                "UPDATE finance_invoices SET number = ?1, client = ?2, amount = ?3, status = ?4, due_date = ?5, updated_at = ?6 WHERE id = ?7",
                params![number, client, amount, status, due, now, old.id],
            )
            .map_err(|e| format!("Could not update the invoice: {e}"))?;
            let status_note = if old.status != status {
                format!(" (status {} -> {})", old.status, status)
            } else {
                String::new()
            };
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "updated",
                &format!("Updated invoice #{} {} for {}: {}, {}{}", old.id, number, client, money(amount), status, status_note),
                "invoice",
                &old.id.to_string(),
            )?;
            old.id
        }
        None => {
            conn.execute(
                "INSERT INTO finance_invoices(number, client, amount, status, due_date, actor, hand_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
                params![number, client, amount, status, due, actor, hand_id, now],
            )
            .map_err(|e| format!("Could not save the invoice: {e}"))?;
            let new_id = conn.last_insert_rowid();
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "created",
                &format!("Added invoice #{} {} for {}: {}, {}", new_id, number, client, money(amount), status),
                "invoice",
                &new_id.to_string(),
            )?;
            new_id
        }
    };
    get_invoice_conn(conn, invoice_id)?.ok_or_else(|| "The invoice could not be read back.".to_string())
}

/* ------------------------------------------------------------------- ops */

fn supplier_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Supplier> {
    Ok(Supplier {
        id: row.get(0)?,
        name: row.get(1)?,
        contact: row.get(2)?,
        terms: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

fn order_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<OpsOrder> {
    Ok(OpsOrder {
        id: row.get(0)?,
        supplier: row.get(1)?,
        item: row.get(2)?,
        expected_date: row.get(3)?,
        status: row.get(4)?,
        note: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn schedule_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<OpsSchedule> {
    Ok(OpsSchedule {
        id: row.get(0)?,
        title: row.get(1)?,
        date: row.get(2)?,
        time: row.get(3)?,
        owner: row.get(4)?,
        note: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

pub fn list_suppliers(conn: &Connection) -> Result<Vec<Supplier>, String> {
    let mut stmt = conn
        .prepare("SELECT id, name, contact, terms, created_at, updated_at FROM ops_suppliers ORDER BY name COLLATE NOCASE, id")
        .map_err(|e| format!("Could not read suppliers: {e}"))?;
    let rows = stmt.query_map([], supplier_from_row).map_err(|e| format!("Could not read suppliers: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read suppliers: {e}"))
}

fn get_supplier_conn(conn: &Connection, id: i64) -> Result<Option<Supplier>, String> {
    Ok(list_suppliers(conn)?.into_iter().find(|s| s.id == id))
}

pub fn list_orders(conn: &Connection) -> Result<Vec<OpsOrder>, String> {
    let mut stmt = conn
        .prepare("SELECT id, supplier, item, expected_date, status, note, created_at, updated_at FROM ops_orders ORDER BY CASE WHEN expected_date = '' THEN 1 ELSE 0 END, expected_date, id")
        .map_err(|e| format!("Could not read orders: {e}"))?;
    let rows = stmt.query_map([], order_from_row).map_err(|e| format!("Could not read orders: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read orders: {e}"))
}

fn get_order_conn(conn: &Connection, id: i64) -> Result<Option<OpsOrder>, String> {
    Ok(list_orders(conn)?.into_iter().find(|o| o.id == id))
}

pub fn list_schedules(conn: &Connection) -> Result<Vec<OpsSchedule>, String> {
    let mut stmt = conn
        .prepare("SELECT id, title, date, time, owner, note, created_at, updated_at FROM ops_schedules ORDER BY date, CASE WHEN time = '' THEN 1 ELSE 0 END, time, id")
        .map_err(|e| format!("Could not read schedules: {e}"))?;
    let rows = stmt.query_map([], schedule_from_row).map_err(|e| format!("Could not read schedules: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read schedules: {e}"))
}

fn get_schedule_conn(conn: &Connection, id: i64) -> Result<Option<OpsSchedule>, String> {
    Ok(list_schedules(conn)?.into_iter().find(|s| s.id == id))
}

pub fn get_blocker(conn: &Connection) -> Result<OpsBlocker, String> {
    Ok(OpsBlocker {
        line: meta_get(conn, "ops_blocker_line")?,
        updated_at: parse_ts(&meta_get(conn, "ops_blocker_at")?),
        updated_by: meta_get(conn, "ops_blocker_by")?,
    })
}

pub fn list_ops_records(conn: &Connection) -> Result<OpsRecords, String> {
    Ok(OpsRecords {
        suppliers: list_suppliers(conn)?,
        orders: list_orders(conn)?,
        schedules: list_schedules(conn)?,
        blocker: get_blocker(conn)?,
    })
}

pub fn save_supplier_conn(
    conn: &Connection,
    actor: &str,
    hand_id: Option<i64>,
    id: Option<i64>,
    name: Option<&str>,
    contact: Option<&str>,
    terms: Option<&str>,
) -> Result<Supplier, String> {
    let now = now_ms();
    let existing = match id {
        Some(existing_id) => Some(
            get_supplier_conn(conn, existing_id)?
                .ok_or_else(|| format!("Supplier #{existing_id} does not exist. Use ops_records to see supplier ids."))?,
        ),
        None => None,
    };
    let name = match (&existing, name) {
        (_, Some(value)) if !value.trim().is_empty() => value.trim().to_string(),
        (Some(old), _) => old.name.clone(),
        _ => return Err("A supplier needs a name.".to_string()),
    };
    let contact = match contact {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|s| s.contact.clone()).unwrap_or_default(),
    };
    let terms = match terms {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|s| s.terms.clone()).unwrap_or_default(),
    };
    let supplier_id = match &existing {
        Some(old) => {
            conn.execute(
                "UPDATE ops_suppliers SET name = ?1, contact = ?2, terms = ?3, updated_at = ?4 WHERE id = ?5",
                params![name, contact, terms, now, old.id],
            )
            .map_err(|e| format!("Could not update the supplier: {e}"))?;
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "updated",
                &format!("Updated supplier #{} {}", old.id, name),
                "supplier",
                &old.id.to_string(),
            )?;
            old.id
        }
        None => {
            conn.execute(
                "INSERT INTO ops_suppliers(name, contact, terms, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                params![name, contact, terms, now],
            )
            .map_err(|e| format!("Could not save the supplier: {e}"))?;
            let new_id = conn.last_insert_rowid();
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "created",
                &format!("Added supplier #{} {}", new_id, name),
                "supplier",
                &new_id.to_string(),
            )?;
            new_id
        }
    };
    get_supplier_conn(conn, supplier_id)?.ok_or_else(|| "The supplier could not be read back.".to_string())
}

pub fn save_order_conn(
    conn: &Connection,
    actor: &str,
    hand_id: Option<i64>,
    id: Option<i64>,
    supplier: Option<&str>,
    item: Option<&str>,
    expected_date: Option<&str>,
    status: Option<&str>,
    note: Option<&str>,
) -> Result<OpsOrder, String> {
    let now = now_ms();
    let existing = match id {
        Some(existing_id) => Some(
            get_order_conn(conn, existing_id)?
                .ok_or_else(|| format!("Order #{existing_id} does not exist. Use ops_records to see order ids."))?,
        ),
        None => None,
    };
    let supplier = match (&existing, supplier) {
        (_, Some(value)) if !value.trim().is_empty() => value.trim().to_string(),
        (Some(old), _) => old.supplier.clone(),
        _ => return Err("An order needs a supplier.".to_string()),
    };
    let item = match (&existing, item) {
        (_, Some(value)) if !value.trim().is_empty() => value.trim().to_string(),
        (Some(old), _) => old.item.clone(),
        _ => return Err("An order needs an item.".to_string()),
    };
    let raw_expected = match expected_date {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|o| o.expected_date.clone()).unwrap_or_default(),
    };
    let expected = clean_date(&raw_expected, "Expected date", false)?;
    let status = match status {
        Some(value) => {
            let s = value.trim().to_lowercase();
            if !ORDER_STATUSES.contains(&s.as_str()) {
                return Err(format!("Order status must be one of: {}.", ORDER_STATUSES.join(", ")));
            }
            s
        }
        None => existing.as_ref().map(|o| o.status.clone()).unwrap_or_else(|| "planned".to_string()),
    };
    let note = match note {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|o| o.note.clone()).unwrap_or_default(),
    };
    let order_id = match &existing {
        Some(old) => {
            conn.execute(
                "UPDATE ops_orders SET supplier = ?1, item = ?2, expected_date = ?3, status = ?4, note = ?5, updated_at = ?6 WHERE id = ?7",
                params![supplier, item, expected, status, note, now, old.id],
            )
            .map_err(|e| format!("Could not update the order: {e}"))?;
            let status_note = if old.status != status {
                format!(" (status {} -> {})", old.status, status)
            } else {
                String::new()
            };
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "updated",
                &format!("Updated order #{} \"{}\" from {}: {}{}", old.id, item, supplier, status, status_note),
                "order",
                &old.id.to_string(),
            )?;
            old.id
        }
        None => {
            conn.execute(
                "INSERT INTO ops_orders(supplier, item, expected_date, status, note, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![supplier, item, expected, status, note, now],
            )
            .map_err(|e| format!("Could not save the order: {e}"))?;
            let new_id = conn.last_insert_rowid();
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "created",
                &format!("Added order #{} \"{}\" from {}, {}", new_id, item, supplier, status),
                "order",
                &new_id.to_string(),
            )?;
            new_id
        }
    };
    get_order_conn(conn, order_id)?.ok_or_else(|| "The order could not be read back.".to_string())
}

pub fn save_schedule_conn(
    conn: &Connection,
    actor: &str,
    hand_id: Option<i64>,
    id: Option<i64>,
    title: Option<&str>,
    date: Option<&str>,
    time: Option<&str>,
    owner: Option<&str>,
    note: Option<&str>,
) -> Result<OpsSchedule, String> {
    let now = now_ms();
    let existing = match id {
        Some(existing_id) => Some(
            get_schedule_conn(conn, existing_id)?
                .ok_or_else(|| format!("Schedule #{existing_id} does not exist. Use ops_records to see schedule ids."))?,
        ),
        None => None,
    };
    let title = match (&existing, title) {
        (_, Some(value)) if !value.trim().is_empty() => value.trim().to_string(),
        (Some(old), _) => old.title.clone(),
        _ => return Err("A schedule entry needs a title.".to_string()),
    };
    let raw_date = match date {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|s| s.date.clone()).unwrap_or_default(),
    };
    let sched_date = clean_date(&raw_date, "Schedule date", true)?;
    let time = match time {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|s| s.time.clone()).unwrap_or_default(),
    };
    let owner = match owner {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|s| s.owner.clone()).unwrap_or_default(),
    };
    let note = match note {
        Some(value) => value.trim().to_string(),
        None => existing.as_ref().map(|s| s.note.clone()).unwrap_or_default(),
    };
    let schedule_id = match &existing {
        Some(old) => {
            conn.execute(
                "UPDATE ops_schedules SET title = ?1, date = ?2, time = ?3, owner = ?4, note = ?5, updated_at = ?6 WHERE id = ?7",
                params![title, sched_date, time, owner, note, now, old.id],
            )
            .map_err(|e| format!("Could not update the schedule: {e}"))?;
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "updated",
                &format!("Updated schedule #{} \"{}\" on {}", old.id, title, sched_date),
                "schedule",
                &old.id.to_string(),
            )?;
            old.id
        }
        None => {
            conn.execute(
                "INSERT INTO ops_schedules(title, date, time, owner, note, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![title, sched_date, time, owner, note, now],
            )
            .map_err(|e| format!("Could not save the schedule: {e}"))?;
            let new_id = conn.last_insert_rowid();
            audit_conn(
                conn,
                actor,
                hand_id,
                "record",
                "created",
                &format!("Added schedule #{} \"{}\" on {}", new_id, title, sched_date),
                "schedule",
                &new_id.to_string(),
            )?;
            new_id
        }
    };
    get_schedule_conn(conn, schedule_id)?.ok_or_else(|| "The schedule could not be read back.".to_string())
}

/// Set or clear the one-line ops blocker flag.
pub fn set_blocker_conn(conn: &Connection, actor: &str, hand_id: Option<i64>, line: &str) -> Result<OpsBlocker, String> {
    let line = line.trim();
    if line.chars().count() > 240 {
        return Err("Keep the blocker to one line (240 characters or fewer).".to_string());
    }
    let now = now_ms();
    meta_set(conn, "ops_blocker_line", line)?;
    meta_set(conn, "ops_blocker_at", &timestamp())?;
    meta_set(conn, "ops_blocker_by", if line.is_empty() { "" } else { actor })?;
    if line.is_empty() {
        audit_conn(conn, actor, hand_id, "record", "cleared", "Cleared the ops blocker flag", "blocker", "0")?;
    } else {
        audit_conn(
            conn,
            actor,
            hand_id,
            "record",
            "blocked",
            &format!("Raised the ops blocker flag: {line}"),
            "blocker",
            "0",
        )?;
    }
    Ok(OpsBlocker {
        line: line.to_string(),
        updated_at: if line.is_empty() { now } else { now },
        updated_by: if line.is_empty() { String::new() } else { actor.to_string() },
    })
}
