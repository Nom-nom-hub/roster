use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::models::{
    Approval, AuditEntry, BackupResult, CardFact, Channel, ChannelDraft, Company, CompanyState, CustomRoleInput, Hand,
    Incident, Job, JobComment, JobPatch, LogEntry, Message, Notification, RestoreResult, Rule, Settings, SettingsInput,
    ToolAction, APPROVAL_KINDS, JOB_STATUSES, TONES,
};
use crate::positions::{find_position, ALL_TOOLS};

pub const DB_FILE: &str = "roster.db";

/// The schema version this build expects. Older databases are migrated up on
/// open; newer databases are refused with a plain message so data is not lost.
pub const SCHEMA_VERSION: i64 = 12;

pub const STARTER_RULES: [&str; 5] = [
    "Nothing leaves Roster without the owner's approval: no email, customer message, payment or post.",
    "Every job on the board has exactly one owner.",
    "Stay inside your tools.",
    "Say when you break a rule. Report it in the incident log only when it has real consequences.",
    "Ask when you are unsure. Never guess a number, a price or a client detail.",
];

/// The plain-word "How hands talk" section of the handbook.
pub const HANDS_TALK_RULES: [&str; 4] = [
    "One owner per topic: the hand whose job it is answers first, and everyone else stays out of the way.",
    "Pass work by name: say \"@Name, that's yours\" when a task belongs to another hand.",
    "No roll call: do not answer just to agree or repeat the room; speak only when you add something new.",
    "Do not repeat what another hand said. One line is enough, and the Chief of Staff wraps up once.",
];

/// The plain-word "How a real company looks" section of the handbook: the look
/// a hand picks and builds, so it never asks the owner to define a serious look.
pub const LOOKS_RULES: [&str; 6] = [
    "Calm colours and one accent colour. No rainbow, no loud neon, no stock gradients.",
    "Real text from the real company: real names, real services, real prices. No lorem ipsum, ever.",
    "Real content and real images, or none. No placeholder boxes, gray bars or fake logos.",
    "A clear headline that says what the company does, in plain words.",
    "Readable type: body text at least 15px, strong contrast, short lines and plenty of white space.",
    "Buttons do what their label says, and every link works. Never ship a dead button.",
];

/// Replace old hardcoded personal-name wording with neutral owner wording.
pub fn neutralize_owner_text(text: &str) -> String {
    text.replace("Teck's", "the owner's")
        .replace("Teck’s", "the owner’s")
        .replace("Teck", "the owner")
}

/// The live tool list for any hand. It comes from the build, never from a
/// stored per-hand list, so new tools reach hands hired on older versions.
pub fn effective_tools(position: &str) -> Vec<String> {
    ALL_TOOLS
        .iter()
        .filter(|tool| match crate::positions::record_tool_role(tool) {
            Some(role) => position == role,
            None => true,
        })
        .map(|t| t.to_string())
        .collect()
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn db_path(folder: &Path) -> std::path::PathBuf {
    folder.join(DB_FILE)
}

/// Open an existing company database. Fails when the folder has no database yet.
pub fn open_db(folder: &Path) -> Result<Connection, String> {
    if folder.as_os_str().is_empty() {
        return Err("Choose a folder for the company first.".to_string());
    }
    let path = db_path(folder);
    if !path.exists() {
        return Err(format!(
            "No Roster company was found in {}. Create one from the setup screen.",
            folder.display()
        ));
    }
    let conn = Connection::open(&path).map_err(|e| format!("Could not open the company database: {e}"))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| format!("Could not set the database timeout: {e}"))?;
    let _: String = conn
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .map_err(|e| format!("Could not prepare the company database: {e}"))?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|e| format!("Could not prepare the company database: {e}"))?;
    migrate_conn(&conn)?;
    Ok(conn)
}

/// Bring a company database from an older version up to date without losing
/// data: add the candidates table and the hire details column on approvals.
fn migrate_conn(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS candidates (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            position TEXT NOT NULL,
            reason TEXT NOT NULL DEFAULT '',
            profile TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            interview TEXT NOT NULL DEFAULT '[]',
            hired INTEGER NOT NULL DEFAULT 0,
            stage TEXT NOT NULL DEFAULT 'open',
            proposed_by TEXT NOT NULL DEFAULT '',
            proposed_name TEXT NOT NULL DEFAULT '',
            proposed_why TEXT NOT NULL DEFAULT '',
            role_json TEXT NOT NULL DEFAULT ''
        );
        "#,
    )
    .map_err(|e| format!("Could not prepare the candidates table: {e}"))?;
    crate::machines::ensure_tables(conn)?;
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS owner_asks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hand_id INTEGER NOT NULL,
            ask_key TEXT NOT NULL,
            line TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            UNIQUE(hand_id, ask_key)
        );
        "#,
    )
    .map_err(|e| format!("Could not prepare the owner ask table: {e}"))?;
    let talk_rules: i64 = conn
        .query_row("SELECT COUNT(*) FROM rules WHERE source = 'How hands talk'", [], |row| row.get(0))
        .unwrap_or(0);
    if talk_rules == 0 {
        let now = now_ms();
        for rule in HANDS_TALK_RULES {
            conn.execute(
                "INSERT INTO rules(text, source, created_at) VALUES (?1, 'How hands talk', ?2)",
                params![rule, now],
            )
            .map_err(|e| format!("Could not add the How hands talk rules: {e}"))?;
        }
    }
    let look_rules: i64 = conn
        .query_row("SELECT COUNT(*) FROM rules WHERE source = 'How a real company looks'", [], |row| row.get(0))
        .unwrap_or(0);
    if look_rules == 0 {
        let now = now_ms();
        for rule in LOOKS_RULES {
            conn.execute(
                "INSERT INTO rules(text, source, created_at) VALUES (?1, 'How a real company looks', ?2)",
                params![rule, now],
            )
            .map_err(|e| format!("Could not add the How a real company looks rules: {e}"))?;
        }
    }
    let hand_columns = table_columns(conn, "hands")?;
    if !hand_columns.iter().any(|c| c == "dept") {
        conn.execute("ALTER TABLE hands ADD COLUMN dept TEXT NOT NULL DEFAULT ''", [])
            .map_err(|e| format!("Could not add the hand department column: {e}"))?;
    }
    if !hand_columns.iter().any(|c| c == "hired_by") {
        conn.execute("ALTER TABLE hands ADD COLUMN hired_by TEXT NOT NULL DEFAULT ''", [])
            .map_err(|e| format!("Could not add the hand hire history column: {e}"))?;
    }
    let columns = table_columns(conn, "approvals")?;
    if !columns.iter().any(|c| c == "hire_json") {
        conn.execute("ALTER TABLE approvals ADD COLUMN hire_json TEXT NOT NULL DEFAULT ''", [])
            .map_err(|e| format!("Could not add the hire column: {e}"))?;
    }
    let candidate_columns = table_columns(conn, "candidates")?;
    for (name, ddl) in [
        ("stage", "ALTER TABLE candidates ADD COLUMN stage TEXT NOT NULL DEFAULT 'open'"),
        ("proposed_by", "ALTER TABLE candidates ADD COLUMN proposed_by TEXT NOT NULL DEFAULT ''"),
        ("proposed_name", "ALTER TABLE candidates ADD COLUMN proposed_name TEXT NOT NULL DEFAULT ''"),
        ("proposed_why", "ALTER TABLE candidates ADD COLUMN proposed_why TEXT NOT NULL DEFAULT ''"),
        ("role_json", "ALTER TABLE candidates ADD COLUMN role_json TEXT NOT NULL DEFAULT ''"),
    ] {
        if !candidate_columns.iter().any(|c| c == name) {
            conn.execute(ddl, [])
                .map_err(|e| format!("Could not add the candidate column {name}: {e}"))?;
        }
    }
    let message_columns = table_columns(conn, "messages")?;
    if !message_columns.iter().any(|c| c == "tools_json") {
        conn.execute("ALTER TABLE messages ADD COLUMN tools_json TEXT NOT NULL DEFAULT ''", [])
            .map_err(|e| format!("Could not add the message tools column: {e}"))?;
    }
    let job_columns = table_columns(conn, "jobs")?;
    for (name, ddl) in [
        ("due_date", "ALTER TABLE jobs ADD COLUMN due_date TEXT NOT NULL DEFAULT ''"),
        ("archived", "ALTER TABLE jobs ADD COLUMN archived INTEGER NOT NULL DEFAULT 0"),
        ("archive_reason", "ALTER TABLE jobs ADD COLUMN archive_reason TEXT NOT NULL DEFAULT ''"),
        ("waiting_on", "ALTER TABLE jobs ADD COLUMN waiting_on TEXT NOT NULL DEFAULT ''"),
    ] {
        if !job_columns.iter().any(|c| c == name) {
            conn.execute(ddl, [])
                .map_err(|e| format!("Could not add the job column {name}: {e}"))?;
        }
    }
    // Old board tables have a CHECK without the waiting state. Rebuild the
    // table in place so a waiting job can be stored for real.
    let jobs_sql: String = conn
        .query_row("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'jobs'", [], |row| row.get(0))
        .unwrap_or_default();
    if !jobs_sql.contains("'waiting'") {
        conn.execute_batch(
            r#"
            PRAGMA foreign_keys = OFF;
            BEGIN;
            CREATE TABLE jobs_new (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                detail TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL CHECK (status IN ('backlog', 'open', 'doing', 'waiting', 'done')),
                owner_id INTEGER NOT NULL REFERENCES hands(id),
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                due_date TEXT NOT NULL DEFAULT '',
                archived INTEGER NOT NULL DEFAULT 0,
                archive_reason TEXT NOT NULL DEFAULT '',
                waiting_on TEXT NOT NULL DEFAULT ''
            );
            INSERT INTO jobs_new(id, title, detail, status, owner_id, created_at, updated_at, due_date, archived, archive_reason, waiting_on)
                SELECT id, title, detail, status, owner_id, created_at, updated_at, due_date, archived, archive_reason, waiting_on FROM jobs;
            DROP TABLE jobs;
            ALTER TABLE jobs_new RENAME TO jobs;
            COMMIT;
            PRAGMA foreign_keys = ON;
            "#,
        )
        .map_err(|e| format!("Could not add the waiting state to the job board: {e}"))?;
    }
    if !message_columns.iter().any(|c| c == "handled") {
        conn.execute("ALTER TABLE messages ADD COLUMN handled INTEGER NOT NULL DEFAULT 0", [])
            .map_err(|e| format!("Could not add the message handled column: {e}"))?;
    }
    let approval_columns = table_columns(conn, "approvals")?;
    if !approval_columns.iter().any(|c| c == "channel_json") {
        conn.execute("ALTER TABLE approvals ADD COLUMN channel_json TEXT NOT NULL DEFAULT ''", [])
            .map_err(|e| format!("Could not add the channel approval column: {e}"))?;
    }
    // v0.0.7: a card carries the job or chat it belongs to, the facts it uses,
    // the original text before an owner edit and the undo bookkeeping.
    let approval_columns = table_columns(conn, "approvals")?;
    for (name, ddl) in [
        ("job_id", "ALTER TABLE approvals ADD COLUMN job_id INTEGER"),
        ("job_title", "ALTER TABLE approvals ADD COLUMN job_title TEXT NOT NULL DEFAULT ''"),
        ("chat_channel", "ALTER TABLE approvals ADD COLUMN chat_channel TEXT NOT NULL DEFAULT ''"),
        ("facts_json", "ALTER TABLE approvals ADD COLUMN facts_json TEXT NOT NULL DEFAULT '[]'"),
        ("original_content", "ALTER TABLE approvals ADD COLUMN original_content TEXT NOT NULL DEFAULT ''"),
        ("done_at", "ALTER TABLE approvals ADD COLUMN done_at INTEGER"),
        ("pre_decision_log_id", "ALTER TABLE approvals ADD COLUMN pre_decision_log_id INTEGER NOT NULL DEFAULT 0"),
        ("pre_decision_audit_id", "ALTER TABLE approvals ADD COLUMN pre_decision_audit_id INTEGER NOT NULL DEFAULT 0"),
        ("decision_audit_to", "ALTER TABLE approvals ADD COLUMN decision_audit_to INTEGER NOT NULL DEFAULT 0"),
        ("result_ref", "ALTER TABLE approvals ADD COLUMN result_ref TEXT NOT NULL DEFAULT ''"),
        ("playbook_run_id", "ALTER TABLE approvals ADD COLUMN playbook_run_id INTEGER"),
    ] {
        if !approval_columns.iter().any(|c| c == name) {
            if let Err(e) = conn.execute(ddl, []) {
                // Another connection may add the column at the same moment.
                if name != "playbook_run_id" || !e.to_string().contains("duplicate column name") {
                    return Err(format!("Could not add the approval column {name}: {e}"));
                }
            }
        }
    }
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS audit_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            at INTEGER NOT NULL,
            actor TEXT NOT NULL,
            hand_id INTEGER,
            kind TEXT NOT NULL,
            action TEXT NOT NULL,
            summary TEXT NOT NULL,
            ref_kind TEXT NOT NULL DEFAULT '',
            ref_id TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_audit_log_at ON audit_log(at, id);
        "#,
    )
    .map_err(|e| format!("Could not prepare the audit table: {e}"))?;
    // An older company has sign-off history but no audit trail yet. Copy the
    // old sign-off rows in once so the Audit page starts with the real past.
    let audit_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM audit_log", [], |row| row.get(0))
        .unwrap_or(0);
    if audit_count == 0 {
        conn.execute(
            "INSERT INTO audit_log(at, actor, hand_id, kind, action, summary, ref_kind, ref_id)
             SELECT at, actor, NULL, 'card', action, detail, 'card', COALESCE(CAST(approval_id AS TEXT), '') FROM approval_log ORDER BY id",
            [],
        )
        .map_err(|e| format!("Could not copy the old sign-off history into the audit trail: {e}"))?;
    }
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS channels (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            kind TEXT NOT NULL DEFAULT 'channel',
            hand_ids TEXT NOT NULL DEFAULT '[]',
            position INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS notifications (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hand_id INTEGER NOT NULL,
            kind TEXT NOT NULL,
            target_id INTEGER NOT NULL,
            line TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            read INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_notifications_hand ON notifications(hand_id, read, id);
        "#,
    )
    .map_err(|e| format!("Could not prepare the channel tables: {e}"))?;
    ensure_default_channels_conn(conn)?;
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS job_comments (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            job_id INTEGER NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
            author TEXT NOT NULL,
            hand_id INTEGER,
            content TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_job_comments_job ON job_comments(job_id, id);
        "#,
    )
    .map_err(|e| format!("Could not prepare the job comments table: {e}"))?;
    let incident_columns = table_columns(conn, "incidents")?;
    for (name, ddl) in [
        ("amended", "ALTER TABLE incidents ADD COLUMN amended INTEGER NOT NULL DEFAULT 0"),
        ("original_detail", "ALTER TABLE incidents ADD COLUMN original_detail TEXT NOT NULL DEFAULT ''"),
    ] {
        if !incident_columns.iter().any(|c| c == name) {
            conn.execute(ddl, [])
                .map_err(|e| format!("Could not add the incident column {name}: {e}"))?;
        }
    }
    // Every existing hand gets the current live tool set for its own position
    // from this build, including only its own role's record tools.
    let old_hands: Vec<(i64, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, position FROM hands")
            .map_err(|e| format!("Could not read the hands: {e}"))?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|e| format!("Could not read the hands: {e}"))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| format!("Could not read the hands: {e}"))?
    };
    for (hand_id, position) in old_hands {
        let tools_json = serde_json::to_string(&effective_tools(&position)).unwrap_or_else(|_| "[]".to_string());
        conn.execute("UPDATE hands SET tools = ?1 WHERE id = ?2", params![tools_json, hand_id])
            .map_err(|e| format!("Could not refresh the hand tools: {e}"))?;
    }
    // Strip stray quote-bracket characters that old job details carry.
    conn.execute("UPDATE jobs SET detail = replace(detail, '\">', '') WHERE detail LIKE '%\">%'", [])
        .map_err(|e| format!("Could not clean the job details: {e}"))?;
    // Neutral owner wording in old starter rules and hand text.
    let mut stmt = conn
        .prepare("SELECT id, text FROM rules")
        .map_err(|e| format!("Could not read the handbook: {e}"))?;
    let rules: Vec<(i64, String)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(|e| format!("Could not read the handbook: {e}"))?
        .filter_map(|r| r.ok())
        .collect();
    for (id, text) in rules {
        let mut clean = neutralize_owner_text(&text);
        if clean.contains("on your record") {
            clean = "Stay inside your tools.".to_string();
        }
        if clean != text {
            conn.execute("UPDATE rules SET text = ?1 WHERE id = ?2", params![clean, id])
                .map_err(|e| format!("Could not update the handbook: {e}"))?;
        }
    }
    for table in ["hands"] {
        let mut stmt = conn
            .prepare(&format!("SELECT id, duties, signoff FROM {table}"))
            .map_err(|e| format!("Could not read the hands: {e}"))?;
        let rows: Vec<(i64, String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(|e| format!("Could not read the hands: {e}"))?
            .filter_map(|r| r.ok())
            .collect();
        for (id, duties, signoff) in rows {
            let new_duties = neutralize_owner_text(&duties);
            let new_signoff = neutralize_owner_text(&signoff);
            if new_duties != duties || new_signoff != signoff {
                conn.execute(
                    "UPDATE hands SET duties = ?1, signoff = ?2 WHERE id = ?3",
                    params![new_duties, new_signoff, id],
                )
                .map_err(|e| format!("Could not update the hand: {e}"))?;
            }
        }
    }
    crate::records::ensure_tables(conn)?;
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(|e| format!("Could not update the database schema version: {e}"))?;
    Ok(())
}

/// Startup safety check: the company database opens, passes a quick integrity
/// check, uses a schema this build knows, and has its core tables. An older
/// database is migrated in place (data stays); a damaged or newer one returns
/// a plain error instead of a crash.
pub fn check_database(folder: &Path) -> Result<(), String> {
    let path = db_path(folder);
    if !path.exists() {
        return Err(format!(
            "No company database was found in {}. Create a company to start again.",
            folder.display()
        ));
    }
    let conn = Connection::open(&path).map_err(|e| {
        format!(
            "Roster could not open the company database in {}. {e}",
            folder.display()
        )
    })?;
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|e| format!("Roster could not read the database version. {e}"))?;
    if version > SCHEMA_VERSION {
        return Err(format!(
            "This company folder was made with a newer version of Roster (schema {version}; this app uses schema {SCHEMA_VERSION}). Install the latest Roster update, then try again."
        ));
    }
    let quick: String = conn
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(|e| format!("Roster could not check the company database. {e}"))?;
    if quick != "ok" {
        return Err(format!(
            "The company database is damaged: {quick}. Your data file is still at {}.",
            path.display()
        ));
    }
    drop(conn);
    let conn = open_db(folder)?;
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|e| format!("Roster could not read the database version. {e}"))?;
    if version != SCHEMA_VERSION {
        return Err(format!(
            "The company database schema is not current (schema {version}; this app needs schema {SCHEMA_VERSION}). Back up roster.db in the data folder, then try again."
        ));
    }
    for table in [
        "meta",
        "hands",
        "messages",
        "jobs",
        "approvals",
        "approval_log",
        "audit_log",
        "channels",
        "rules",
        "incidents",
        "settings",
    ] {
        let found: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                params![table],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Roster could not check the database tables. {e}"))?;
        if found.is_none() {
            return Err(format!(
                "The company database is missing the {table} table. Back up roster.db in the data folder, then try again."
            ));
        }
    }
    Ok(())
}

fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|e| format!("Could not read the {table} table: {e}"))?;
    let columns: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| format!("Could not read the {table} table: {e}"))?
        .filter_map(|r| r.ok())
        .collect();
    Ok(columns)
}

fn init_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS hands (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            position TEXT NOT NULL,
            title TEXT NOT NULL,
            dept TEXT NOT NULL DEFAULT '',
            tone TEXT NOT NULL,
            variant INTEGER NOT NULL,
            duties TEXT NOT NULL,
            tools TEXT NOT NULL,
            signoff TEXT NOT NULL,
            model TEXT NOT NULL DEFAULT '',
            hired_at INTEGER NOT NULL,
            hired_by TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS messages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            channel TEXT NOT NULL,
            role TEXT NOT NULL,
            author TEXT NOT NULL,
            hand_id INTEGER,
            content TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            tools_json TEXT NOT NULL DEFAULT '',
            handled INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_messages_channel ON messages(channel, id);
        CREATE TABLE IF NOT EXISTS jobs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            detail TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL CHECK (status IN ('backlog', 'open', 'doing', 'waiting', 'done')),
            owner_id INTEGER NOT NULL REFERENCES hands(id),
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            due_date TEXT NOT NULL DEFAULT '',
            archived INTEGER NOT NULL DEFAULT 0,
            archive_reason TEXT NOT NULL DEFAULT '',
            waiting_on TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS job_comments (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            job_id INTEGER NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
            author TEXT NOT NULL,
            hand_id INTEGER,
            content TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_job_comments_job ON job_comments(job_id, id);
        CREATE TABLE IF NOT EXISTS approvals (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hand_id INTEGER,
            hand_name TEXT NOT NULL,
            kind TEXT NOT NULL,
            title TEXT NOT NULL,
            recipient TEXT,
            content TEXT NOT NULL,
            status TEXT NOT NULL CHECK (status IN ('pending', 'approved', 'discarded')),
            created_at INTEGER NOT NULL,
            decided_at INTEGER,
            decided_by TEXT,
            hire_json TEXT NOT NULL DEFAULT '',
            channel_json TEXT NOT NULL DEFAULT '',
            job_id INTEGER,
            job_title TEXT NOT NULL DEFAULT '',
            chat_channel TEXT NOT NULL DEFAULT '',
            facts_json TEXT NOT NULL DEFAULT '[]',
            original_content TEXT NOT NULL DEFAULT '',
            done_at INTEGER,
            pre_decision_log_id INTEGER NOT NULL DEFAULT 0,
            pre_decision_audit_id INTEGER NOT NULL DEFAULT 0,
            decision_audit_to INTEGER NOT NULL DEFAULT 0,
            result_ref TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS audit_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            at INTEGER NOT NULL,
            actor TEXT NOT NULL,
            hand_id INTEGER,
            kind TEXT NOT NULL,
            action TEXT NOT NULL,
            summary TEXT NOT NULL,
            ref_kind TEXT NOT NULL DEFAULT '',
            ref_id TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_audit_log_at ON audit_log(at, id);
        CREATE TABLE IF NOT EXISTS channels (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            kind TEXT NOT NULL DEFAULT 'channel',
            hand_ids TEXT NOT NULL DEFAULT '[]',
            position INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS notifications (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hand_id INTEGER NOT NULL,
            kind TEXT NOT NULL,
            target_id INTEGER NOT NULL,
            line TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            read INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_notifications_hand ON notifications(hand_id, read, id);
        CREATE TABLE IF NOT EXISTS candidates (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            position TEXT NOT NULL,
            reason TEXT NOT NULL DEFAULT '',
            profile TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            interview TEXT NOT NULL DEFAULT '[]',
            hired INTEGER NOT NULL DEFAULT 0,
            stage TEXT NOT NULL DEFAULT 'open',
            proposed_by TEXT NOT NULL DEFAULT '',
            proposed_name TEXT NOT NULL DEFAULT '',
            proposed_why TEXT NOT NULL DEFAULT '',
            role_json TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS approval_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            at INTEGER NOT NULL,
            actor TEXT NOT NULL,
            action TEXT NOT NULL,
            approval_id INTEGER,
            detail TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS rules (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            text TEXT NOT NULL,
            source TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS incidents (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            rule_id INTEGER,
            rule_text TEXT NOT NULL,
            hand_name TEXT NOT NULL,
            detail TEXT NOT NULL,
            at INTEGER NOT NULL,
            amended INTEGER NOT NULL DEFAULT 0,
            original_detail TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS settings (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            base_url TEXT NOT NULL,
            model TEXT NOT NULL,
            api_key TEXT NOT NULL,
            spend_cap_usd REAL NOT NULL,
            spent_usd REAL NOT NULL,
            price_in_per_mtok REAL NOT NULL,
            price_out_per_mtok REAL NOT NULL
        );
        CREATE TABLE IF NOT EXISTS owner_asks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hand_id INTEGER NOT NULL,
            ask_key TEXT NOT NULL,
            line TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            UNIQUE(hand_id, ask_key)
        );
        "#,
    )
    .map_err(|e| format!("Could not create the company tables: {e}"))?;
    crate::records::ensure_tables(conn)?;
    crate::playbooks::ensure_tables(conn)?;
    crate::machines::ensure_tables(conn)?;
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(|e| format!("Could not set the database schema version: {e}"))?;
    Ok(())
}

fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| format!("Could not save company details: {e}"))?;
    Ok(())
}

fn get_meta(conn: &Connection, key: &str) -> Result<String, String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", params![key], |row| row.get(0))
        .optional()
        .map_err(|e| format!("Could not read company details: {e}"))
        .map(|value| value.unwrap_or_default())
}

fn remove_meta(conn: &Connection, key: &str) -> Result<(), String> {
    conn.execute("DELETE FROM meta WHERE key = ?1", params![key])
        .map_err(|e| format!("Could not save company details: {e}"))?;
    Ok(())
}

/// Create a new company folder with a fresh database, starter rules and default settings.
pub fn create_company(folder: &Path, name: &str, does: &str, off_plate: &str) -> Result<CompanyState, String> {
    create_company_with_owner(folder, name, does, off_plate, "")
}

/// Create a company with the owner's name typed in first-run setup.
pub fn create_company_with_owner(
    folder: &Path,
    name: &str,
    does: &str,
    off_plate: &str,
    owner_name: &str,
) -> Result<CompanyState, String> {
    let name = name.trim();
    let does = does.trim();
    let off_plate = off_plate.trim();
    if folder.as_os_str().is_empty() {
        return Err("Choose a folder for the company.".to_string());
    }
    if name.is_empty() {
        return Err("Give the company a name.".to_string());
    }
    if does.is_empty() {
        return Err("Say what the company does.".to_string());
    }
    if off_plate.is_empty() {
        return Err("Say what you want off your plate.".to_string());
    }
    let path = db_path(folder);
    if path.exists() {
        return Err(format!(
            "A Roster company already lives in {}. Open it or choose another folder.",
            folder.display()
        ));
    }
    std::fs::create_dir_all(folder).map_err(|e| format!("Could not create the company folder: {e}"))?;
    let conn = Connection::open(&path).map_err(|e| format!("Could not create the company database: {e}"))?;
    init_schema(&conn)?;
    let now = now_ms();
    set_meta(&conn, "name", name)?;
    set_meta(&conn, "does", does)?;
    set_meta(&conn, "off_plate", off_plate)?;
    set_meta(&conn, "created_at", &now.to_string())?;
    set_meta(&conn, "owner_name", owner_name.trim())?;
    let d = Settings::default();
    conn.execute(
        "INSERT INTO settings(id, base_url, model, api_key, spend_cap_usd, spent_usd, price_in_per_mtok, price_out_per_mtok)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![d.base_url, d.model, d.api_key, d.spend_cap_usd, d.spent_usd, d.price_in_per_mtok, d.price_out_per_mtok],
    )
    .map_err(|e| format!("Could not save the default settings: {e}"))?;
    for rule in STARTER_RULES {
        conn.execute(
            "INSERT INTO rules(text, source, created_at) VALUES (?1, 'Starter', ?2)",
            params![rule, now],
        )
        .map_err(|e| format!("Could not save the starter rules: {e}"))?;
    }
    for rule in HANDS_TALK_RULES {
        conn.execute(
            "INSERT INTO rules(text, source, created_at) VALUES (?1, 'How hands talk', ?2)",
            params![rule, now],
        )
        .map_err(|e| format!("Could not save the How hands talk rules: {e}"))?;
    }
    for rule in LOOKS_RULES {
        conn.execute(
            "INSERT INTO rules(text, source, created_at) VALUES (?1, 'How a real company looks', ?2)",
            params![rule, now],
        )
        .map_err(|e| format!("Could not save the How a real company looks rules: {e}"))?;
    }
    ensure_default_channels_conn(&conn)?;
    load_state_conn(&conn, folder)
}

fn parse_list<T: for<'de> serde::Deserialize<'de>>(raw: String) -> Vec<T> {
    serde_json::from_str::<Vec<T>>(&raw).unwrap_or_default()
}

fn hand_from_row(row: &Row<'_>) -> rusqlite::Result<Hand> {
    let position: String = row.get(2)?;
    let stored_dept: String = row.get(4)?;
    let dept = if stored_dept.trim().is_empty() {
        find_position(&position).map(|p| p.dept.to_string()).unwrap_or_else(|| "Team".to_string())
    } else {
        stored_dept
    };
    let live_tools = effective_tools(&position);
    let _stored_tools: String = row.get(8)?;
    Ok(Hand {
        id: row.get(0)?,
        name: row.get(1)?,
        position: position.clone(),
        title: row.get(3)?,
        dept,
        tone: row.get(5)?,
        variant: row.get(6)?,
        duties: parse_list::<String>(row.get(7)?).into_iter().map(|d| neutralize_owner_text(&d)).collect(),
        tools: live_tools,
        signoff: parse_list::<String>(row.get(9)?).into_iter().map(|d| neutralize_owner_text(&d)).collect(),
        model: row.get(10)?,
        hired_at: row.get(11)?,
        hired_by: row.get(12)?,
    })
}

const HAND_COLS: &str =
    "id, name, position, title, dept, tone, variant, duties, tools, signoff, model, hired_at, hired_by";

pub fn list_hands(conn: &Connection) -> Result<Vec<Hand>, String> {
    let mut stmt = conn
        .prepare(&format!("SELECT {HAND_COLS} FROM hands ORDER BY id"))
        .map_err(|e| format!("Could not read the hands: {e}"))?;
    let rows = stmt
        .query_map([], hand_from_row)
        .map_err(|e| format!("Could not read the hands: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the hands: {e}"))
}

pub fn get_hand(conn: &Connection, id: i64) -> Result<Option<Hand>, String> {
    conn.query_row(
        &format!("SELECT {HAND_COLS} FROM hands WHERE id = ?1"),
        params![id],
        hand_from_row,
    )
    .optional()
    .map_err(|e| format!("Could not read the hand: {e}"))
}

fn message_from_row(row: &Row<'_>) -> rusqlite::Result<Message> {
    let tools_raw: String = row.get(7)?;
    let tools: Vec<ToolAction> = if tools_raw.trim().is_empty() {
        Vec::new()
    } else {
        serde_json::from_str(&tools_raw).unwrap_or_default()
    };
    Ok(Message {
        id: row.get(0)?,
        channel: row.get(1)?,
        role: row.get(2)?,
        author: row.get(3)?,
        hand_id: row.get(4)?,
        content: row.get(5)?,
        created_at: row.get(6)?,
        tools,
    })
}

pub fn list_messages(conn: &Connection) -> Result<Vec<Message>, String> {
    let mut stmt = conn
        .prepare("SELECT id, channel, role, author, hand_id, content, created_at, tools_json FROM messages ORDER BY id")
        .map_err(|e| format!("Could not read the messages: {e}"))?;
    let rows = stmt
        .query_map([], message_from_row)
        .map_err(|e| format!("Could not read the messages: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the messages: {e}"))
}

pub fn insert_message(
    conn: &Connection,
    channel: &str,
    role: &str,
    author: &str,
    hand_id: Option<i64>,
    content: &str,
) -> Result<Message, String> {
    let now = now_ms();
    conn.execute(
        "INSERT INTO messages(channel, role, author, hand_id, content, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![channel, role, author, hand_id, content, now],
    )
    .map_err(|e| format!("Could not save the message: {e}"))?;
    let id = conn.last_insert_rowid();
    // Every hand message that posts is on the audit trail. Owner messages are
    // not hand work, so they stay out of it.
    if role == "hand" {
        let where_ = if channel == "general" {
            "# general".to_string()
        } else if channel.starts_with("hand-") {
            format!("direct chat {channel}")
        } else if channel.starts_with("dm-") {
            format!("hand chat {channel}")
        } else {
            format!("#{channel}")
        };
        let _ = audit_conn(
            conn,
            author,
            hand_id,
            "message",
            "posted",
            &format!("Posted in {}: {}", where_, snippet(content, 100)),
            "chat",
            channel,
        );
    }
    Ok(Message {
        id,
        channel: channel.to_string(),
        role: role.to_string(),
        author: author.to_string(),
        hand_id,
        content: content.to_string(),
        created_at: now,
        tools: Vec::new(),
    })
}

/// Save a hand message together with the tool chips it earned.
pub fn insert_message_with_tools(
    conn: &Connection,
    channel: &str,
    role: &str,
    author: &str,
    hand_id: Option<i64>,
    content: &str,
    tools: &[ToolAction],
) -> Result<Message, String> {
    let mut message = insert_message(conn, channel, role, author, hand_id, content)?;
    if !tools.is_empty() {
        let raw = serde_json::to_string(tools).map_err(|e| format!("Could not save the tool notes: {e}"))?;
        conn.execute("UPDATE messages SET tools_json = ?1 WHERE id = ?2", params![raw, message.id])
            .map_err(|e| format!("Could not save the tool notes: {e}"))?;
        message.tools = tools.to_vec();
    }
    Ok(message)
}

/// Largest id of an owner message in a channel, used to stop auto replies
/// when the owner sends something new.
pub fn latest_user_message_id(conn: &Connection, channel: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT COALESCE(MAX(id), 0) FROM messages WHERE channel = ?1 AND role = 'user'",
        params![channel],
        |row| row.get(0),
    )
    .map_err(|e| format!("Could not read the messages: {e}"))
}

fn job_from_row(row: &Row<'_>) -> rusqlite::Result<Job> {
    let detail: String = row.get(2)?;
    Ok(Job {
        id: row.get(0)?,
        title: row.get(1)?,
        detail: detail.replace("\">", ""),
        status: row.get(3)?,
        owner_id: row.get(4)?,
        owner_name: row.get(5)?,
        owner_title: row.get(6)?,
        owner_tone: row.get(7)?,
        owner_variant: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        due_date: row.get(11)?,
        archived: row.get::<_, i64>(12)? != 0,
        archive_reason: row.get(13)?,
        waiting_on: row.get(14)?,
        has_update: false,
        comments: Vec::new(),
        files: Vec::new(),
        schedule: None,
    })
}

const JOB_SELECT: &str = "SELECT j.id, j.title, j.detail, j.status, j.owner_id, h.name, h.title, h.tone, h.variant, j.created_at, j.updated_at, j.due_date, j.archived, j.archive_reason, j.waiting_on
     FROM jobs j JOIN hands h ON h.id = j.owner_id";

fn target_has_unread(conn: &Connection, kind: &str, target_id: i64) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM notifications WHERE kind = ?1 AND target_id = ?2 AND read = 0)",
        params![kind, target_id],
        |row| row.get::<_, i64>(0),
    )
    .map(|v| v != 0)
    .unwrap_or(false)
}

fn comments_for_job(conn: &Connection, job_id: i64) -> Result<Vec<JobComment>, String> {
    let mut stmt = conn
        .prepare("SELECT id, job_id, author, hand_id, content, created_at FROM job_comments WHERE job_id = ?1 ORDER BY id")
        .map_err(|e| format!("Could not read the job comments: {e}"))?;
    let rows = stmt
        .query_map(params![job_id], |row| {
            Ok(JobComment {
                id: row.get(0)?,
                job_id: row.get(1)?,
                author: row.get(2)?,
                hand_id: row.get(3)?,
                content: row.get(4)?,
                created_at: row.get(5)?,
            })
        })
        .map_err(|e| format!("Could not read the job comments: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the job comments: {e}"))
}

pub fn list_jobs(conn: &Connection) -> Result<Vec<Job>, String> {
    let mut stmt = conn
        .prepare(&format!("{JOB_SELECT} WHERE j.archived = 0 ORDER BY j.id"))
        .map_err(|e| format!("Could not read the job board: {e}"))?;
    let rows = stmt
        .query_map([], job_from_row)
        .map_err(|e| format!("Could not read the job board: {e}"))?;
    let mut jobs = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the job board: {e}"))?;
    for job in &mut jobs {
        job.comments = comments_for_job(conn, job.id)?;
        job.files = crate::machines::files_for_job(conn, job.id)?;
        job.has_update = target_has_unread(conn, "job", job.id);
    }
    Ok(jobs)
}

/// Every archived job, newest first, for the small archive list in the UI.
pub fn list_archived_jobs(conn: &Connection) -> Result<Vec<Job>, String> {
    let mut stmt = conn
        .prepare(&format!("{JOB_SELECT} WHERE j.archived = 1 ORDER BY j.updated_at DESC, j.id DESC"))
        .map_err(|e| format!("Could not read the archive: {e}"))?;
    let rows = stmt
        .query_map([], job_from_row)
        .map_err(|e| format!("Could not read the archive: {e}"))?;
    let mut jobs = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the archive: {e}"))?;
    for job in &mut jobs {
        job.comments = comments_for_job(conn, job.id)?;
        job.files = crate::machines::files_for_job(conn, job.id)?;
        job.has_update = target_has_unread(conn, "job", job.id);
    }
    Ok(jobs)
}

pub fn get_job(conn: &Connection, id: i64) -> Result<Option<Job>, String> {
    let job = conn
        .query_row(&format!("{JOB_SELECT} WHERE j.id = ?1"), params![id], job_from_row)
        .optional()
        .map_err(|e| format!("Could not read the job: {e}"))?;
    match job {
        Some(mut job) => {
            job.comments = comments_for_job(conn, id)?;
            job.files = crate::machines::files_for_job(conn, id)?;
            job.has_update = target_has_unread(conn, "job", job.id);
            Ok(Some(job))
        }
        None => Ok(None),
    }
}

fn approval_from_row(row: &Row<'_>) -> rusqlite::Result<Approval> {
    let hire_raw: String = row.get(11)?;
    let hire = if hire_raw.trim().is_empty() {
        None
    } else {
        serde_json::from_str(&hire_raw).ok()
    };
    let channel_raw: String = row.get(12)?;
    let channel: Option<ChannelDraft> = if channel_raw.trim().is_empty() {
        None
    } else {
        serde_json::from_str(&channel_raw).ok()
    };
    let facts_raw: String = row.get(16)?;
    let facts: Vec<CardFact> = if facts_raw.trim().is_empty() {
        Vec::new()
    } else {
        serde_json::from_str(&facts_raw).unwrap_or_default()
    };
    Ok(Approval {
        id: row.get(0)?,
        hand_id: row.get(1)?,
        hand_name: row.get(2)?,
        kind: row.get(3)?,
        title: row.get(4)?,
        recipient: row.get(5)?,
        content: row.get(6)?,
        original_content: row.get(17)?,
        status: row.get(7)?,
        created_at: row.get(8)?,
        decided_at: row.get(9)?,
        decided_by: row.get(10)?,
        done_at: row.get(18)?,
        hire,
        channel,
        job_id: row.get(13)?,
        job_title: row.get(14)?,
        chat_channel: row.get(15)?,
        facts,
        has_update: false,
        playbook_run_id: row.get(19)?,
    })
}

const APPROVAL_COLS: &str =
    "id, hand_id, hand_name, kind, title, recipient, content, status, created_at, decided_at, decided_by, hire_json, channel_json, job_id, job_title, chat_channel, facts_json, original_content, done_at, playbook_run_id";

pub fn list_approvals(conn: &Connection) -> Result<Vec<Approval>, String> {
    let mut stmt = conn
        .prepare(&format!("SELECT {APPROVAL_COLS} FROM approvals ORDER BY id DESC"))
        .map_err(|e| format!("Could not read the approvals: {e}"))?;
    let rows = stmt
        .query_map([], approval_from_row)
        .map_err(|e| format!("Could not read the approvals: {e}"))?;
    let mut list = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the approvals: {e}"))?;
    for approval in &mut list {
        approval.has_update = target_has_unread(conn, "approval", approval.id);
    }
    Ok(list)
}

pub fn get_approval(conn: &Connection, id: i64) -> Result<Option<Approval>, String> {
    let mut approval: Option<Approval> = conn
        .query_row(
            &format!("SELECT {APPROVAL_COLS} FROM approvals WHERE id = ?1"),
            params![id],
            approval_from_row,
        )
        .optional()
        .map_err(|e| format!("Could not read the approval: {e}"))?;
    if let Some(a) = &mut approval {
        a.has_update = target_has_unread(conn, "approval", a.id);
    }
    Ok(approval)
}

pub fn list_log(conn: &Connection) -> Result<Vec<LogEntry>, String> {
    let mut stmt = conn
        .prepare("SELECT id, at, actor, action, approval_id, detail FROM approval_log ORDER BY id DESC")
        .map_err(|e| format!("Could not read the sign-off log: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(LogEntry {
                id: row.get(0)?,
                at: row.get(1)?,
                actor: row.get(2)?,
                action: row.get(3)?,
                approval_id: row.get(4)?,
                detail: row.get(5)?,
            })
        })
        .map_err(|e| format!("Could not read the sign-off log: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the sign-off log: {e}"))
}

/* ------------------------------------------------------------- audit trail */

fn owner_actor(conn: &Connection) -> String {
    get_meta(conn, "owner_name")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "the owner".to_string())
}

/// Write one row to the read-only audit trail. Returns the row id so a decision
/// can be undone with nothing left behind.
pub fn audit_conn(
    conn: &Connection,
    actor: &str,
    hand_id: Option<i64>,
    kind: &str,
    action: &str,
    summary: &str,
    ref_kind: &str,
    ref_id: &str,
) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO audit_log(at, actor, hand_id, kind, action, summary, ref_kind, ref_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![now_ms(), actor, hand_id, kind, action, summary, ref_kind, ref_id],
    )
    .map_err(|e| format!("Could not write the audit trail: {e}"))?;
    Ok(conn.last_insert_rowid())
}

fn max_table_id(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COALESCE(MAX(id), 0) FROM {table}"), [], |row| row.get(0))
        .unwrap_or(0)
}

fn snippet(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        format!("{}…", flat.chars().take(max).collect::<String>())
    }
}

/// Every audit row, newest first.
pub fn list_audit(conn: &Connection) -> Result<Vec<AuditEntry>, String> {
    let mut stmt = conn
        .prepare("SELECT id, at, actor, hand_id, kind, action, summary, ref_kind, ref_id FROM audit_log ORDER BY id DESC")
        .map_err(|e| format!("Could not read the audit trail: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(AuditEntry {
                id: row.get(0)?,
                at: row.get(1)?,
                actor: row.get(2)?,
                hand_id: row.get(3)?,
                kind: row.get(4)?,
                action: row.get(5)?,
                summary: row.get(6)?,
                ref_kind: row.get(7)?,
                ref_id: row.get(8)?,
            })
        })
        .map_err(|e| format!("Could not read the audit trail: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the audit trail: {e}"))
}

/// Remember that a hand already told the owner about this ask, so it does not nag.
pub fn record_owner_ask_conn(conn: &Connection, hand_id: i64, ask_key: &str, line: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO owner_asks(hand_id, ask_key, line, created_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(hand_id, ask_key) DO UPDATE SET line = excluded.line",
        params![hand_id, ask_key, line, now_ms()],
    )
    .map_err(|e| format!("Could not save the owner ask: {e}"))?;
    Ok(())
}

/// The asks a hand already made to the owner: (ask_key, line), newest last.
pub fn list_owner_asks_conn(conn: &Connection, hand_id: i64) -> Result<Vec<(String, String)>, String> {
    let mut stmt = conn
        .prepare("SELECT ask_key, line FROM owner_asks WHERE hand_id = ?1 ORDER BY id")
        .map_err(|e| format!("Could not read the owner asks: {e}"))?;
    let rows = stmt
        .query_map(params![hand_id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .map_err(|e| format!("Could not read the owner asks: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the owner asks: {e}"))
}

pub fn list_rules(conn: &Connection) -> Result<Vec<Rule>, String> {
    let mut stmt = conn
        .prepare("SELECT id, text, source, created_at FROM rules ORDER BY id")
        .map_err(|e| format!("Could not read the handbook: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(Rule {
                id: row.get(0)?,
                text: row.get(1)?,
                source: row.get(2)?,
                created_at: row.get(3)?,
            })
        })
        .map_err(|e| format!("Could not read the handbook: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the handbook: {e}"))
}

pub fn list_incidents(conn: &Connection) -> Result<Vec<Incident>, String> {
    let mut stmt = conn
        .prepare("SELECT id, rule_id, rule_text, hand_name, detail, at, amended, original_detail FROM incidents ORDER BY id DESC")
        .map_err(|e| format!("Could not read the incident log: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(Incident {
                id: row.get(0)?,
                rule_id: row.get(1)?,
                rule_text: row.get(2)?,
                hand_name: row.get(3)?,
                detail: row.get(4)?,
                at: row.get(5)?,
                amended: row.get::<_, i64>(6)? != 0,
                original_detail: row.get(7)?,
            })
        })
        .map_err(|e| format!("Could not read the incident log: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the incident log: {e}"))
}

pub fn load_settings(conn: &Connection) -> Result<Settings, String> {
    conn.query_row(
        "SELECT base_url, model, api_key, spend_cap_usd, spent_usd, price_in_per_mtok, price_out_per_mtok FROM settings WHERE id = 1",
        [],
        |row| {
            Ok(Settings {
                base_url: row.get(0)?,
                model: row.get(1)?,
                api_key: row.get(2)?,
                spend_cap_usd: row.get(3)?,
                spent_usd: row.get(4)?,
                price_in_per_mtok: row.get(5)?,
                price_out_per_mtok: row.get(6)?,
            })
        },
    )
    .optional()
    .map_err(|e| format!("Could not read the settings: {e}"))
    .map(|s| s.unwrap_or_default())
}

pub fn load_state_conn(conn: &Connection, folder: &Path) -> Result<CompanyState, String> {
    // Older company files may not have the playbook tables yet. Make sure they
    // exist before reading, so a load never fails on a missing table.
    crate::playbooks::ensure_tables(conn)?;
    let created_at = get_meta(conn, "created_at")?.parse::<i64>().unwrap_or(0);
    let mut jobs = list_jobs(conn)?;
    let schedules = crate::playbooks::schedules_by_job(conn)?;
    for job in &mut jobs {
        job.schedule = schedules.get(&job.id).cloned();
    }
    let mut state = CompanyState {
        company: Company {
            name: get_meta(conn, "name")?,
            does: get_meta(conn, "does")?,
            off_plate: neutralize_owner_text(&get_meta(conn, "off_plate")?),
            folder: folder.to_string_lossy().to_string(),
            created_at,
            owner_name: get_meta(conn, "owner_name")?,
        },
        hands: list_hands(conn)?,
        messages: list_messages(conn)?,
        jobs,
        approvals: list_approvals(conn)?,
        log: list_log(conn)?,
        rules: list_rules(conn)?,
        incidents: list_incidents(conn)?,
        settings: load_settings(conn)?,
        channels: list_channels(conn)?,
        archived_jobs: list_archived_jobs(conn)?,
        notifications: list_notifications(conn)?,
        audit: list_audit(conn)?,
        sales: crate::records::list_sales_records(conn)?,
        support: crate::records::list_support_records(conn)?,
        finance: crate::records::list_finance_records(conn)?,
        ops: crate::records::list_ops_records(conn)?,
        playbooks: crate::playbooks::list_playbooks(conn)?,
        playbook_runs: crate::playbooks::list_runs(conn)?,
        allowed_sites: crate::playbooks::list_allowed_sites(conn)?,
        org: None,
        machines: Vec::new(),
    };
    state.machines = crate::machines::list_machine_views(conn, folder)?;
    state.org = Some(crate::machines::build_org(conn, folder)?);
    Ok(state)
}

/// Load the full company state from a company folder.
pub fn load_state(folder: &Path) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    load_state_conn(&conn, folder)
}

/* --------------------------------------------------------------- channels */

fn channel_from_row(row: &Row<'_>) -> rusqlite::Result<Channel> {
    let hand_ids_raw: String = row.get(3)?;
    Ok(Channel {
        id: row.get(0)?,
        name: row.get(1)?,
        kind: row.get(2)?,
        hand_ids: serde_json::from_str(&hand_ids_raw).unwrap_or_default(),
        position: row.get(4)?,
        created_at: row.get(5)?,
    })
}

pub fn list_channels(conn: &Connection) -> Result<Vec<Channel>, String> {
    let mut stmt = conn
        .prepare("SELECT id, name, kind, hand_ids, position, created_at FROM channels ORDER BY position, created_at, id")
        .map_err(|e| format!("Could not read the channels: {e}"))?;
    let rows = stmt
        .query_map([], channel_from_row)
        .map_err(|e| format!("Could not read the channels: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the channels: {e}"))
}

pub fn get_channel(conn: &Connection, id: &str) -> Result<Option<Channel>, String> {
    conn.query_row(
        "SELECT id, name, kind, hand_ids, position, created_at FROM channels WHERE id = ?1",
        params![id],
        channel_from_row,
    )
    .optional()
    .map_err(|e| format!("Could not read the channel: {e}"))
}

/// Make sure # general and one direct chat per hand exist. Safe to call often.
pub fn ensure_default_channels_conn(conn: &Connection) -> Result<(), String> {
    let now = now_ms();
    let has_general: bool = conn
        .query_row("SELECT EXISTS(SELECT 1 FROM channels WHERE id = 'general')", [], |row| row.get::<_, i64>(0))
        .map(|v| v != 0)
        .unwrap_or(false);
    if !has_general {
        conn.execute(
            "INSERT INTO channels(id, name, kind, hand_ids, position, created_at) VALUES ('general', 'general', 'channel', '[]', 0, ?1)",
            params![now],
        )
        .map_err(|e| format!("Could not create # general: {e}"))?;
    }
    let hands = list_hands(conn)?;
    let max_pos: i64 = conn
        .query_row("SELECT COALESCE(MAX(position), 0) FROM channels", [], |row| row.get(0))
        .unwrap_or(0);
    let mut next_pos = max_pos + 1;
    for hand in hands {
        let id = format!("hand-{}", hand.id);
        // A direct chat the owner deleted stays deleted across reloads and
        // service restarts. The hand, its folder, jobs and records stay.
        if get_meta(conn, &format!("chat_deleted:{id}")).map(|v| !v.is_empty()).unwrap_or(false) {
            continue;
        }
        let exists: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM channels WHERE id = ?1)", params![id], |row| row.get::<_, i64>(0))
            .map(|v| v != 0)
            .unwrap_or(false);
        if !exists {
            let ids = serde_json::to_string(&vec![hand.id]).unwrap_or_else(|_| "[]".to_string());
            conn.execute(
                "INSERT INTO channels(id, name, kind, hand_ids, position, created_at) VALUES (?1, ?2, 'direct', ?3, ?4, ?5)",
                params![id, hand.name, ids, next_pos, now],
            )
            .map_err(|e| format!("Could not create the direct chat for {}: {e}", hand.name))?;
            next_pos += 1;
        } else {
            conn.execute("UPDATE channels SET name = ?1 WHERE id = ?2 AND kind = 'direct'", params![hand.name, id])
                .map_err(|e| format!("Could not update the direct chat name: {e}"))?;
        }
    }
    Ok(())
}

fn channel_slug(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() { "channel".to_string() } else { slug }
}

/// Add an owner channel. The id is stable and the name is unique.
pub fn add_channel_conn(conn: &Connection, name: &str, kind: &str) -> Result<Channel, String> {
    let actor = owner_actor(conn);
    add_channel_as_conn(conn, name, kind, &actor, None)
}

pub fn add_channel_as_conn(
    conn: &Connection,
    name: &str,
    kind: &str,
    actor: &str,
    hand_id: Option<i64>,
) -> Result<Channel, String> {
    let clean = name.trim().trim_start_matches('#').trim();
    if clean.is_empty() {
        return Err("Give the channel a name.".to_string());
    }
    if clean.chars().count() > 40 {
        return Err("Keep the channel name to 40 characters or fewer.".to_string());
    }
    let channels = list_channels(conn)?;
    if channels.iter().any(|c| c.name.eq_ignore_ascii_case(clean)) {
        return Err(format!("A channel named \"{clean}\" already exists."));
    }
    let base = format!("ch-{}", channel_slug(clean));
    let mut id = base.clone();
    let mut n = 2;
    while channels.iter().any(|c| c.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    let position = channels.iter().map(|c| c.position).max().unwrap_or(0) + 1;
    conn.execute(
        "INSERT INTO channels(id, name, kind, hand_ids, position, created_at) VALUES (?1, ?2, ?3, '[]', ?4, ?5)",
        params![id, clean, kind, position, now_ms()],
    )
    .map_err(|e| format!("Could not add the channel: {e}"))?;
    audit_conn(
        conn,
        actor,
        hand_id,
        "channel",
        "created",
        &format!("Created channel #{clean}"),
        "channel",
        &id,
    )?;
    get_channel(conn, &id)?.ok_or_else(|| "The new channel could not be read back.".to_string())
}

pub fn rename_channel_conn(conn: &Connection, id: &str, name: &str) -> Result<Channel, String> {
    let current = get_channel(conn, id)?.ok_or_else(|| format!("Channel {id} does not exist."))?;
    if current.kind != "channel" {
        return Err("Direct chats are named after their hands and cannot be renamed.".to_string());
    }
    let clean = name.trim().trim_start_matches('#').trim();
    if clean.is_empty() {
        return Err("Give the channel a name.".to_string());
    }
    if clean.chars().count() > 40 {
        return Err("Keep the channel name to 40 characters or fewer.".to_string());
    }
    if list_channels(conn)?.iter().any(|c| c.id != id && c.name.eq_ignore_ascii_case(clean)) {
        return Err(format!("A channel named \"{clean}\" already exists."));
    }
    conn.execute("UPDATE channels SET name = ?1 WHERE id = ?2", params![clean, id])
        .map_err(|e| format!("Could not rename the channel: {e}"))?;
    get_channel(conn, id)?.ok_or_else(|| "The channel could not be read back.".to_string())
}

/// Delete an owner channel and every message in it. # general and direct
/// chats with hands stay.
pub fn delete_channel_conn(conn: &Connection, id: &str) -> Result<(), String> {
    let actor = owner_actor(conn);
    delete_channel_as_conn(conn, id, &actor, None)
}

pub fn delete_channel_as_conn(
    conn: &Connection,
    id: &str,
    actor: &str,
    hand_id: Option<i64>,
) -> Result<(), String> {
    let current = get_channel(conn, id)?.ok_or_else(|| format!("Channel {id} does not exist."))?;
    if current.kind != "channel" {
        return Err("Direct chats cannot be deleted.".to_string());
    }
    let channel_count = list_channels(conn)?.iter().filter(|c| c.kind == "channel").count();
    if channel_count <= 1 {
        return Err("This is the last channel and cannot be deleted.".to_string());
    }
    if current.id == "general" {
        return Err("# general is the main room and cannot be deleted.".to_string());
    }
    let removed_messages = purge_chat_messages_conn(conn, id)? as i64;
    conn.execute("DELETE FROM channels WHERE id = ?1", params![id])
        .map_err(|e| format!("Could not delete the channel: {e}"))?;
    audit_conn(
        conn,
        actor,
        hand_id,
        "channel",
        "deleted",
        &format!("Deleted channel #{} with {} {}", current.name, removed_messages, if removed_messages == 1 { "message" } else { "messages" }),
        "channel",
        id,
    )?;
    Ok(())
}

pub fn reorder_channels_conn(conn: &Connection, ids: &[String]) -> Result<(), String> {
    let current = list_channels(conn)?;
    for id in ids {
        if !current.iter().any(|c| c.id == *id) {
            return Err(format!("Channel {id} does not exist."));
        }
    }
    let mut order: Vec<String> = ids.to_vec();
    for c in &current {
        if !order.iter().any(|id| id == &c.id) {
            order.push(c.id.clone());
        }
    }
    for (index, id) in order.iter().enumerate() {
        conn.execute("UPDATE channels SET position = ?1 WHERE id = ?2", params![index as i64 + 1, id])
            .map_err(|e| format!("Could not reorder the channels: {e}"))?;
    }
    Ok(())
}

/// Find or create the direct chat record between two hands.
pub fn start_direct_chat_conn(conn: &Connection, from: &Hand, to: &Hand) -> Result<Channel, String> {
    if from.id == to.id {
        return Err("A hand cannot open a direct chat with itself.".to_string());
    }
    let low = from.id.min(to.id);
    let high = from.id.max(to.id);
    let id = format!("dm-{low}-{high}");
    if let Some(existing) = get_channel(conn, &id)? {
        return Ok(existing);
    }
    let (first, second) = if from.id < to.id { (from, to) } else { (to, from) };
    let name = format!("{} & {}", first.name, second.name);
    let ids = serde_json::to_string(&vec![low, high]).unwrap_or_else(|_| "[]".to_string());
    let position = list_channels(conn)?.iter().map(|c| c.position).max().unwrap_or(0) + 1;
    conn.execute(
        "INSERT INTO channels(id, name, kind, hand_ids, position, created_at) VALUES (?1, ?2, 'hand', ?3, ?4, ?5)",
        params![id, name, ids, position, now_ms()],
    )
    .map_err(|e| format!("Could not open the direct chat: {e}"))?;
    get_channel(conn, &id)?.ok_or_else(|| "The direct chat could not be read back.".to_string())
}

/// Remove every message in one chat and the chat history rows that quoted it.
/// Never touches hands, jobs, folders, records, inbox items or model calls.
fn purge_chat_messages_conn(conn: &Connection, channel: &str) -> Result<usize, String> {
    let removed = conn
        .execute("DELETE FROM messages WHERE channel = ?1", params![channel])
        .map_err(|e| format!("Could not remove the chat messages: {e}"))?;
    conn.execute(
        "DELETE FROM audit_log WHERE kind = 'message' AND ref_kind = 'chat' AND ref_id = ?1",
        params![channel],
    )
    .map_err(|e| format!("Could not remove the chat history: {e}"))?;
    Ok(removed)
}

/// Empty the visible chat without waking any hand.
pub fn clear_chat_conn(conn: &Connection, channel: &str) -> Result<usize, String> {
    if get_channel(conn, channel)?.is_none() {
        return Err(format!("Channel {channel} does not exist."));
    }
    purge_chat_messages_conn(conn, channel)
}

/// Delete a separate direct chat entry. The hand (or two hands) stays.
pub fn delete_chat_conn(conn: &Connection, id: &str) -> Result<(), String> {
    let actor = owner_actor(conn);
    delete_chat_as_conn(conn, id, &actor, None)
}

pub fn delete_chat_as_conn(
    conn: &Connection,
    id: &str,
    actor: &str,
    hand_id: Option<i64>,
) -> Result<(), String> {
    let current = get_channel(conn, id)?.ok_or_else(|| format!("Chat {id} does not exist."))?;
    if current.kind != "direct" && current.kind != "hand" {
        return Err("Only direct chats can be deleted here.".to_string());
    }
    let removed_messages = purge_chat_messages_conn(conn, id)?;
    conn.execute("DELETE FROM channels WHERE id = ?1", params![id])
        .map_err(|e| format!("Could not delete the chat: {e}"))?;
    if current.kind == "direct" {
        set_meta(conn, &format!("chat_deleted:{id}"), "1")?;
    }
    audit_conn(
        conn,
        actor,
        hand_id,
        "channel",
        "deleted",
        &format!("Deleted chat {} with {} {}", current.name, removed_messages, if removed_messages == 1 { "message" } else { "messages" }),
        "channel",
        id,
    )?;
    Ok(())
}

/// True while a message still belongs to its channel. A cleared chat no longer
/// has its trigger message, so a mid-reply turn must not write the reply back.
pub fn message_in_channel_conn(conn: &Connection, id: i64, channel: &str) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM messages WHERE id = ?1 AND channel = ?2)",
        params![id, channel],
        |row| row.get::<_, i64>(0),
    )
    .map(|v| v != 0)
    .map_err(|e| format!("Could not read the message: {e}"))
}

/// Search every live chat for a word or phrase. Deleted channels have no rows
/// left and cleared messages are gone, so neither can match.
pub fn search_chat_messages_conn(conn: &Connection, query: &str) -> Result<Vec<Message>, String> {
    let clean = query.trim();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    let pattern = format!("%{}%", clean.to_lowercase());
    let mut stmt = conn
        .prepare(
            "SELECT m.id, m.channel, m.role, m.author, m.hand_id, m.content, m.created_at, m.tools_json
             FROM messages m JOIN channels c ON c.id = m.channel
             WHERE lower(m.content) LIKE ?1
             ORDER BY m.id",
        )
        .map_err(|e| format!("Could not search the chats: {e}"))?;
    let rows = stmt
        .query_map(params![pattern], message_from_row)
        .map_err(|e| format!("Could not search the chats: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not search the chats: {e}"))
}

/* ----------------------------------------------------------- notifications */

fn notification_from_row(row: &Row<'_>) -> rusqlite::Result<Notification> {
    Ok(Notification {
        id: row.get(0)?,
        hand_id: row.get(1)?,
        kind: row.get(2)?,
        target_id: row.get(3)?,
        line: row.get(4)?,
        created_at: row.get(5)?,
        read: row.get::<_, i64>(6)? != 0,
    })
}

pub fn list_notifications(conn: &Connection) -> Result<Vec<Notification>, String> {
    let mut stmt = conn
        .prepare("SELECT id, hand_id, kind, target_id, line, created_at, read FROM notifications ORDER BY id")
        .map_err(|e| format!("Could not read the notifications: {e}"))?;
    let rows = stmt
        .query_map([], notification_from_row)
        .map_err(|e| format!("Could not read the notifications: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the notifications: {e}"))
}

pub fn add_notification_conn(conn: &Connection, hand_id: i64, kind: &str, target_id: i64, line: &str) -> Result<Notification, String> {
    conn.execute(
        "INSERT INTO notifications(hand_id, kind, target_id, line, created_at, read) VALUES (?1, ?2, ?3, ?4, ?5, 0)",
        params![hand_id, kind, target_id, line, now_ms()],
    )
    .map_err(|e| format!("Could not save the notification: {e}"))?;
    let id = conn.last_insert_rowid();
    conn.query_row(
        "SELECT id, hand_id, kind, target_id, line, created_at, read FROM notifications WHERE id = ?1",
        params![id],
        notification_from_row,
    )
    .map_err(|e| format!("Could not read the notification: {e}"))
}

/// Unread notification lines for one hand, oldest first.
pub fn unread_notifications_for_hand(conn: &Connection, hand_id: i64) -> Result<Vec<Notification>, String> {
    let mut stmt = conn
        .prepare("SELECT id, hand_id, kind, target_id, line, created_at, read FROM notifications WHERE hand_id = ?1 AND read = 0 ORDER BY id")
        .map_err(|e| format!("Could not read the notifications: {e}"))?;
    let rows = stmt
        .query_map(params![hand_id], notification_from_row)
        .map_err(|e| format!("Could not read the notifications: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the notifications: {e}"))
}

/// Read and consume the unread notifications for a hand at the start of a turn.
pub fn consume_notifications_conn(conn: &Connection, hand_id: i64) -> Result<Vec<String>, String> {
    let list = unread_notifications_for_hand(conn, hand_id)?;
    let lines: Vec<String> = list.iter().map(|n| n.line.clone()).collect();
    for n in &list {
        conn.execute("UPDATE notifications SET read = 1 WHERE id = ?1", params![n.id])
            .map_err(|e| format!("Could not mark the notification read: {e}"))?;
    }
    Ok(lines)
}

fn notify_job_changes_conn(conn: &Connection, before: &Job, after: &Job) -> Result<(), String> {
    if before.archived || after.archived {
        return Ok(());
    }
    let mut owners: Vec<i64> = vec![after.owner_id];
    if before.owner_id != after.owner_id {
        owners.push(before.owner_id);
    }
    if before.status != after.status {
        let line = if after.status == "waiting" {
            format!("Job #{} \"{}\" is now waiting on {}.", after.id, after.title, after.waiting_on)
        } else {
            format!("Job #{} \"{}\": status changed from {} to {}.", after.id, after.title, before.status, after.status)
        };
        for owner in &owners {
            add_notification_conn(conn, *owner, "job", after.id, &line)?;
        }
    } else if before.waiting_on != after.waiting_on && after.status == "waiting" {
        let line = format!("Job #{} \"{}\" now waits on {}.", after.id, after.title, after.waiting_on);
        for owner in &owners {
            add_notification_conn(conn, *owner, "job", after.id, &line)?;
        }
    }
    if before.owner_id != after.owner_id {
        let line = format!(
            "Job #{} \"{}\": owner changed from {} to {}.",
            after.id, after.title, before.owner_name, after.owner_name
        );
        for owner in &owners {
            add_notification_conn(conn, *owner, "job", after.id, &line)?;
        }
    }
    if before.due_date != after.due_date {
        let old_due = if before.due_date.is_empty() { "none" } else { before.due_date.as_str() };
        let new_due = if after.due_date.is_empty() { "none" } else { after.due_date.as_str() };
        let line = format!("Job #{} \"{}\": due date changed from {} to {}.", after.id, after.title, old_due, new_due);
        for owner in &owners {
            add_notification_conn(conn, *owner, "job", after.id, &line)?;
        }
    }
    Ok(())
}

/* ------------------------------------------------------------------ hands */

fn name_hash(input: &str) -> i64 {
    let mut hash: i64 = 0;
    for ch in input.chars() {
        hash = hash.wrapping_mul(31).wrapping_add(ch as i64);
    }
    hash.abs()
}

pub fn custom_position_id(title: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in title.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "custom-role".to_string()
    } else {
        format!("custom-{slug}")
    }
}

pub fn hire_hand_conn(conn: &Connection, name: &str, position: &str, model: &str) -> Result<Hand, String> {
    hire_hand_with_role_conn(conn, name, position, model, None)
}

/// Hire a hand into a built-in position (`role` is None) or a custom role.
pub fn hire_hand_with_role_conn(
    conn: &Connection,
    name: &str,
    position: &str,
    model: &str,
    role: Option<&CustomRoleInput>,
) -> Result<Hand, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the hand a name.".to_string());
    }
    if name.chars().count() > 32 {
        return Err("Keep the name to 32 characters or fewer.".to_string());
    }
    let (position_id, title, dept, tone, base_variant, duties_v, tools_v, signoff_v) = match role {
        None => {
            let def = find_position(position).ok_or_else(|| format!("Unknown position: {position}"))?;
            (
                def.id.to_string(),
                def.title.to_string(),
                def.dept.to_string(),
                def.tone.to_string(),
                def.variant,
                def.duties.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                def.tools.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                def.signoff.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            )
        }
        Some(input) => {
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
            if let Some(long) = duties.iter().find(|d| d.chars().count() > 160) {
                return Err(format!("Keep each duty to 160 characters or fewer: {}", long.chars().take(40).collect::<String>()));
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
            // A custom role gets the full current tool set from the build.
            let _ = &mut tools;
            tools = ALL_TOOLS.iter().map(|t| t.to_string()).collect();
            let signoff = vec!["Anything that leaves the company needs the owner's approval.".to_string()];
            let position_id = if find_position(position).is_some() && position.trim().is_empty() == false {
                position.to_string()
            } else if position.trim().starts_with("custom-") {
                position.trim().to_string()
            } else {
                custom_position_id(title)
            };
            (position_id, title.to_string(), dept.to_string(), tone.to_string(), 0, duties, tools, signoff)
        }
    };
    let variant = (base_variant + name_hash(name) % 2) % 4;
    let duties = serde_json::to_string(&duties_v).unwrap_or_else(|_| "[]".to_string());
    let tools = serde_json::to_string(&tools_v).unwrap_or_else(|_| "[]".to_string());
    let signoff = serde_json::to_string(&signoff_v).unwrap_or_else(|_| "[]".to_string());
    let now = now_ms();
    conn.execute(
        "INSERT INTO hands(name, position, title, dept, tone, variant, duties, tools, signoff, model, hired_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![name, position_id, title, dept, tone, variant, duties, tools, signoff, model.trim(), now],
    )
    .map_err(|e| format!("Could not hire the hand: {e}"))?;
    let id = conn.last_insert_rowid();
    ensure_default_channels_conn(conn)?;
    get_hand(conn, id)?.ok_or_else(|| "The new hand could not be read back.".to_string())
}

/// Folder-level hire with an optional custom role (used by the Hire dialog and tests).
pub fn hire_hand_with_role(
    folder: &Path,
    name: &str,
    position: &str,
    model: &str,
    role: Option<&CustomRoleInput>,
) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        hire_hand_with_role_conn(conn, name, position, model, role)?;
        crate::machines::provision_machines(conn, folder, "you")?;
        load_state_conn(conn, folder)
    })
}

/* ------------------------------------------------------------------- jobs */

pub fn add_job_conn(conn: &Connection, title: &str, detail: &str, owner_id: i64) -> Result<Job, String> {
    let actor = get_hand(conn, owner_id)?.map(|h| h.name).unwrap_or_else(|| owner_actor(conn));
    add_job_as_conn(conn, title, detail, owner_id, &actor, None)
}

pub fn add_job_as_conn(
    conn: &Connection,
    title: &str,
    detail: &str,
    owner_id: i64,
    actor: &str,
    hand_id: Option<i64>,
) -> Result<Job, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("Give the job a title.".to_string());
    }
    if title.chars().count() > 140 {
        return Err("Keep the job title to 140 characters or fewer.".to_string());
    }
    if get_hand(conn, owner_id)?.is_none() {
        return Err("A job needs one owner. Pick a hand first.".to_string());
    }
    let duplicate = list_jobs(conn)?.into_iter().find(|j| j.title.trim().to_lowercase() == title.to_lowercase());
    if let Some(existing) = duplicate {
        return Err(format!(
            "A job with this title already exists: #{} \"{}\" ({}). Update the existing job instead of adding a duplicate.",
            existing.id, existing.title, existing.status
        ));
    }
    let now = now_ms();
    conn.execute(
        "INSERT INTO jobs(title, detail, status, owner_id, created_at, updated_at) VALUES (?1, ?2, 'open', ?3, ?4, ?4)",
        params![title, detail.trim(), owner_id, now],
    )
    .map_err(|e| format!("Could not add the job: {e}"))?;
    let id = conn.last_insert_rowid();
    audit_conn(
        conn,
        actor,
        hand_id,
        "job",
        "created",
        &format!("Created job #{id} \"{}\"", title),
        "job",
        &id.to_string(),
    )?;
    get_job(conn, id)?.ok_or_else(|| "The new job could not be read back.".to_string())
}

pub fn assign_job_conn(conn: &Connection, job_id: i64, owner_id: i64) -> Result<Job, String> {
    let actor = owner_actor(conn);
    assign_job_as_conn(conn, job_id, owner_id, &actor, None)
}

pub fn assign_job_as_conn(
    conn: &Connection,
    job_id: i64,
    owner_id: i64,
    actor: &str,
    hand_id: Option<i64>,
) -> Result<Job, String> {
    let before = get_job(conn, job_id)?.ok_or_else(|| format!("Job {job_id} does not exist."))?;
    if get_hand(conn, owner_id)?.is_none() {
        return Err("A job needs one hand owner.".to_string());
    }
    conn.execute(
        "UPDATE jobs SET owner_id = ?1, updated_at = ?2 WHERE id = ?3",
        params![owner_id, now_ms(), job_id],
    )
    .map_err(|e| format!("Could not assign the job: {e}"))?;
    let after = get_job(conn, job_id)?.ok_or_else(|| "The job could not be read back.".to_string())?;
    notify_job_changes_conn(conn, &before, &after)?;
    audit_conn(
        conn,
        actor,
        hand_id,
        "job",
        "reassigned",
        &format!("Reassigned job #{} \"{}\" from {} to {}", after.id, after.title, before.owner_name, after.owner_name),
        "job",
        &job_id.to_string(),
    )?;
    Ok(after)
}

pub fn move_job_conn(conn: &Connection, job_id: i64, status: &str) -> Result<Job, String> {
    move_job_with_detail_conn(conn, job_id, status, None)
}

/// Move a job and, when given, write the deliverable into the job's detail.
pub fn move_job_with_detail_conn(conn: &Connection, job_id: i64, status: &str, detail: Option<&str>) -> Result<Job, String> {
    let actor = owner_actor(conn);
    move_job_with_detail_as_conn(conn, job_id, status, detail, &actor, None)
}

pub fn move_job_with_detail_as_conn(
    conn: &Connection,
    job_id: i64,
    status: &str,
    detail: Option<&str>,
    actor: &str,
    hand_id: Option<i64>,
) -> Result<Job, String> {
    if !JOB_STATUSES.contains(&status) {
        return Err(format!("Unknown job status: {status}"));
    }
    let before = get_job(conn, job_id)?.ok_or_else(|| format!("Job {job_id} does not exist."))?;
    if status == "waiting" && before.status != "waiting" {
        return Err("Use set_waiting to move a job to waiting and say who it waits on.".to_string());
    }
    let clean_detail = detail.map(|d| d.trim()).filter(|d| !d.is_empty());
    if let Some(text) = clean_detail {
        if text.chars().count() > 4000 {
            return Err("Keep the job deliverable under 4000 characters.".to_string());
        }
    }
    let now = now_ms();
    let waiting_on = if status == "waiting" { before.waiting_on.clone() } else { String::new() };
    match clean_detail {
        Some(text) => conn.execute(
            "UPDATE jobs SET status = ?1, detail = ?2, updated_at = ?3, waiting_on = ?4 WHERE id = ?5",
            params![status, text, now, waiting_on, job_id],
        ),
        None => conn.execute(
            "UPDATE jobs SET status = ?1, updated_at = ?2, waiting_on = ?3 WHERE id = ?4",
            params![status, now, waiting_on, job_id],
        ),
    }
    .map_err(|e| format!("Could not move the job: {e}"))?;
    let after = get_job(conn, job_id)?.ok_or_else(|| "The job could not be read back.".to_string())?;
    notify_job_changes_conn(conn, &before, &after)?;
    audit_conn(
        conn,
        actor,
        hand_id,
        "job",
        "moved",
        &format!("Moved job #{} \"{}\" from {} to {}", after.id, after.title, before.status, after.status),
        "job",
        &job_id.to_string(),
    )?;
    Ok(after)
}

/// Put a job in the real waiting state and record who it waits on.
pub fn set_waiting_conn(conn: &Connection, job_id: i64, waiting_on: &str) -> Result<Job, String> {
    let actor = owner_actor(conn);
    set_waiting_as_conn(conn, job_id, waiting_on, &actor, None)
}

pub fn set_waiting_as_conn(
    conn: &Connection,
    job_id: i64,
    waiting_on: &str,
    actor: &str,
    hand_id: Option<i64>,
) -> Result<Job, String> {
    let before = get_job(conn, job_id)?.ok_or_else(|| format!("Job {job_id} does not exist."))?;
    let who = waiting_on.trim().trim_start_matches('@');
    if who.is_empty() {
        return Err("Say who the job waits on.".to_string());
    }
    if who.chars().count() > 80 {
        return Err("Keep the waiting name to 80 characters or fewer.".to_string());
    }
    conn.execute(
        "UPDATE jobs SET status = 'waiting', waiting_on = ?1, updated_at = ?2 WHERE id = ?3",
        params![who, now_ms(), job_id],
    )
    .map_err(|e| format!("Could not set the job waiting: {e}"))?;
    let after = get_job(conn, job_id)?.ok_or_else(|| "The job could not be read back.".to_string())?;
    notify_job_changes_conn(conn, &before, &after)?;
    audit_conn(
        conn,
        actor,
        hand_id,
        "job",
        "moved",
        &format!("Moved job #{} \"{}\" from {} to waiting on {}", after.id, after.title, before.status, after.waiting_on),
        "job",
        &job_id.to_string(),
    )?;
    Ok(after)
}

fn validate_due_date(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    let ok = value.len() == 10
        && value.as_bytes()[4] == b'-'
        && value.as_bytes()[7] == b'-'
        && value[..4].chars().all(|c| c.is_ascii_digit())
        && value[5..7].chars().all(|c| c.is_ascii_digit())
        && value[8..].chars().all(|c| c.is_ascii_digit());
    if !ok {
        return Err(format!("Unknown due date \"{value}\". Use YYYY-MM-DD, for example 2026-01-31."));
    }
    Ok(value.to_string())
}

/// Change any of a job's fields in one call. Missing fields stay as they are.
pub fn update_job_conn(conn: &Connection, job_id: i64, patch: &JobPatch) -> Result<Job, String> {
    let actor = owner_actor(conn);
    update_job_as_conn(conn, job_id, patch, &actor, None)
}

pub fn update_job_as_conn(
    conn: &Connection,
    job_id: i64,
    patch: &JobPatch,
    actor: &str,
    hand_id: Option<i64>,
) -> Result<Job, String> {
    let current = get_job(conn, job_id)?.ok_or_else(|| format!("Job {job_id} does not exist."))?;
    let title = match &patch.title {
        Some(raw) => {
            let clean = raw.trim();
            if clean.is_empty() {
                return Err("A job needs a title.".to_string());
            }
            if clean.chars().count() > 140 {
                return Err("Keep the job title to 140 characters or fewer.".to_string());
            }
            let duplicate = list_jobs(conn)?.into_iter().find(|j| {
                j.id != job_id && j.title.trim().to_lowercase() == clean.to_lowercase()
            });
            if let Some(existing) = duplicate {
                return Err(format!(
                    "A job with this title already exists: #{} \"{}\". Use that job instead.",
                    existing.id, existing.title
                ));
            }
            clean.to_string()
        }
        None => current.title.clone(),
    };
    let detail = match &patch.detail {
        Some(raw) => {
            let clean = raw.trim();
            if clean.chars().count() > 4000 {
                return Err("Keep the job detail under 4000 characters.".to_string());
            }
            clean.to_string()
        }
        None => current.detail.clone(),
    };
    let status = match &patch.status {
        Some(raw) => {
            let clean = raw.trim().to_lowercase();
            if !JOB_STATUSES.contains(&clean.as_str()) {
                return Err(format!("Unknown job status \"{clean}\". Use one of: {}.", JOB_STATUSES.join(", ")));
            }
            if clean == "waiting" && current.status != "waiting" {
                return Err("Use set_waiting to move a job to waiting and say who it waits on.".to_string());
            }
            clean
        }
        None => current.status.clone(),
    };
    let waiting_on = if status == "waiting" { current.waiting_on.clone() } else { String::new() };
    let owner_id = match patch.owner_id {
        Some(id) => {
            if get_hand(conn, id)?.is_none() {
                return Err(format!("Hand {id} is not on the team. Pick a real hand as owner."));
            }
            id
        }
        None => current.owner_id,
    };
    let due_date = match &patch.due_date {
        Some(raw) => validate_due_date(raw)?,
        None => current.due_date.clone(),
    };
    conn.execute(
        "UPDATE jobs SET title = ?1, detail = ?2, status = ?3, owner_id = ?4, due_date = ?5, updated_at = ?6, waiting_on = ?7 WHERE id = ?8",
        params![title, detail, status, owner_id, due_date, now_ms(), waiting_on, job_id],
    )
    .map_err(|e| format!("Could not update the job: {e}"))?;
    let after = get_job(conn, job_id)?.ok_or_else(|| "The job could not be read back.".to_string())?;
    notify_job_changes_conn(conn, &current, &after)?;
    if after.owner_id != current.owner_id {
        audit_conn(
            conn,
            actor,
            hand_id,
            "job",
            "reassigned",
            &format!("Reassigned job #{} \"{}\" from {} to {}", after.id, after.title, current.owner_name, after.owner_name),
            "job",
            &job_id.to_string(),
        )?;
    }
    if after.status != current.status || after.waiting_on != current.waiting_on {
        let to = if after.status == "waiting" && !after.waiting_on.is_empty() {
            format!("waiting on {}", after.waiting_on)
        } else {
            after.status.clone()
        };
        audit_conn(
            conn,
            actor,
            hand_id,
            "job",
            "moved",
            &format!("Moved job #{} \"{}\" from {} to {}", after.id, after.title, current.status, to),
            "job",
            &job_id.to_string(),
        )?;
    }
    if after.title != current.title || after.detail != current.detail || after.due_date != current.due_date {
        audit_conn(
            conn,
            actor,
            hand_id,
            "job",
            "edited",
            &format!("Edited job #{} \"{}\"", after.id, after.title),
            "job",
            &job_id.to_string(),
        )?;
    }
    Ok(after)
}

/// Put an archived job back on the board, with its comments and owner.
pub fn restore_job_conn(conn: &Connection, job_id: i64) -> Result<Job, String> {
    let before = get_job(conn, job_id)?.ok_or_else(|| format!("Job {job_id} does not exist."))?;
    if !before.archived {
        return Err("That job is already on the board.".to_string());
    }
    conn.execute(
        "UPDATE jobs SET archived = 0, archive_reason = '', updated_at = ?1 WHERE id = ?2",
        params![now_ms(), job_id],
    )
    .map_err(|e| format!("Could not restore the job: {e}"))?;
    let actor = owner_actor(conn);
    audit_conn(
        conn,
        &actor,
        None,
        "job",
        "restored",
        &format!("Restored job #{} \"{}\" from the archive", before.id, before.title),
        "job",
        &job_id.to_string(),
    )?;
    get_job(conn, job_id)?.ok_or_else(|| "The job could not be read back.".to_string())
}

/// Archive a job out of the way, with a reason kept on the record.
pub fn archive_job_conn(conn: &Connection, job_id: i64, reason: &str) -> Result<Job, String> {
    let actor = owner_actor(conn);
    archive_job_as_conn(conn, job_id, reason, &actor, None)
}

pub fn archive_job_as_conn(
    conn: &Connection,
    job_id: i64,
    reason: &str,
    actor: &str,
    hand_id: Option<i64>,
) -> Result<Job, String> {
    let reason = reason.trim();
    let reason = if reason.is_empty() { "Removed by the owner" } else { reason };
    if reason.chars().count() > 280 {
        return Err("Keep the archive reason to 280 characters or fewer.".to_string());
    }
    if get_job(conn, job_id)?.is_none() {
        return Err(format!("Job {job_id} does not exist."));
    }
    conn.execute(
        "UPDATE jobs SET archived = 1, archive_reason = ?1, updated_at = ?2 WHERE id = ?3",
        params![reason, now_ms(), job_id],
    )
    .map_err(|e| format!("Could not archive the job: {e}"))?;
    let job = get_job(conn, job_id)?.ok_or_else(|| "The job could not be read back.".to_string())?;
    audit_conn(
        conn,
        actor,
        hand_id,
        "job",
        "archived",
        &format!("Archived job #{} \"{}\": {}", job.id, job.title, job.archive_reason),
        "job",
        &job_id.to_string(),
    )?;
    Ok(job)
}

/// Remove every finished job from the board. Returns how many were removed.
pub fn clear_done_conn(conn: &Connection) -> Result<usize, String> {
    let actor = owner_actor(conn);
    clear_done_as_conn(conn, &actor, None)
}

pub fn clear_done_as_conn(conn: &Connection, actor: &str, hand_id: Option<i64>) -> Result<usize, String> {
    let done: Vec<(i64, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, title FROM jobs WHERE status = 'done' AND archived = 0 ORDER BY id")
            .map_err(|e| format!("Could not read finished jobs: {e}"))?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|e| format!("Could not read finished jobs: {e}"))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| format!("Could not read finished jobs: {e}"))?
    };
    let removed = conn
        .execute(
            "UPDATE jobs SET archived = 1, archive_reason = CASE WHEN archive_reason = '' THEN 'Cleared done' ELSE archive_reason END, updated_at = ?1 WHERE status = 'done' AND archived = 0",
            params![now_ms()],
        )
        .map_err(|e| format!("Could not clear finished jobs: {e}"))?;
    for (id, title) in done {
        audit_conn(
            conn,
            actor,
            hand_id,
            "job",
            "deleted",
            &format!("Deleted finished job #{id} \"{title}\" from the board"),
            "job",
            &id.to_string(),
        )?;
    }
    Ok(removed)
}

/// Pass a job to another hand with a short note and the files it made. Real
/// files are copied into the receiving hand's machine folder, the receiver
/// becomes the one owner, the job shows it is waiting on the receiver, and a
/// handoff notification wakes that hand on its next turn.
pub fn handoff_job_as_conn(
    conn: &Connection,
    job_id: i64,
    from: &Hand,
    to: &Hand,
    note: &str,
    files: &[String],
) -> Result<Job, String> {
    if from.id == to.id {
        return Err("A hand cannot hand a job to itself.".to_string());
    }
    let job = get_job(conn, job_id)?.ok_or_else(|| format!("Job {job_id} does not exist."))?;
    if job.archived {
        return Err(format!("Job #{job_id} is archived. Restore it before passing it on."));
    }
    if get_hand(conn, to.id)?.is_none() {
        return Err(format!("Hand {} is not on the team.", to.name));
    }
    let mut summary = note.trim().to_string();
    if summary.is_empty() {
        summary = format!("Handed off from {} to {}.", from.name, to.name);
    }
    if summary.chars().count() > 400 {
        summary = summary.chars().take(400).collect::<String>();
    }
    let (from_root, _from_label, _) = crate::machines::machine_root_info(conn, from.id)?;
    let (to_root, _to_label, _) = crate::machines::machine_root_info(conn, to.id)?;
    let _ = fs::create_dir_all(&to_root);
    let mut copied: Vec<String> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for raw in files {
        let rel = raw.trim();
        if rel.is_empty() {
            continue;
        }
        let src = match crate::machine_tools::safe_path(&from_root, rel) {
            Ok(path) => path,
            Err(_) => {
                missing.push(rel.to_string());
                continue;
            }
        };
        if !src.is_file() {
            missing.push(rel.to_string());
            continue;
        }
        let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("file");
        let dest_rel = format!("handoff/job-{job_id}/{name}");
        let dest = crate::machine_tools::safe_path(&to_root, &dest_rel)?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Could not prepare the handoff folder: {e}"))?;
        }
        let bytes = fs::read(&src).map_err(|e| format!("Could not read {rel} for the handoff: {e}"))?;
        fs::write(&dest, &bytes).map_err(|e| format!("Could not copy {rel} for the handoff: {e}"))?;
        if !copied.iter().any(|c| c == &dest_rel) {
            copied.push(dest_rel);
        }
    }
    let files_line = if copied.is_empty() {
        if missing.is_empty() {
            "No files traveled with this handoff.".to_string()
        } else {
            format!("Paths named: {}.", missing.join(", "))
        }
    } else {
        let mut line = format!("Files in {}'s machine folder: {}.", to.name, copied.join(", "));
        if !missing.is_empty() {
            line.push_str(&format!(" Not found: {}.", missing.join(", ")));
        }
        line
    };
    let now = now_ms();
    conn.execute(
        "UPDATE jobs SET owner_id = ?1, status = 'waiting', waiting_on = ?2, updated_at = ?3 WHERE id = ?4",
        params![to.id, to.name, now, job_id],
    )
    .map_err(|e| format!("Could not hand off the job: {e}"))?;
    let after = get_job(conn, job_id)?.ok_or_else(|| "The job could not be read back.".to_string())?;
    let content: String = format!(
        "Handoff from {} to {}: {}\n{}",
        from.name, to.name, summary, files_line
    )
    .chars()
    .take(1000)
    .collect();
    add_comment_conn(conn, job_id, &from.name, Some(from.id), &content)?;
    let notify_line = format!(
        "Job #{} \"{}\" was handed off from {} to you. Note: {}. {}. Open the files in your machine folder with read_my_file, add a comment on the job and move it to doing.",
        after.id, after.title, from.name, summary, files_line
    );
    add_notification_conn(conn, to.id, "handoff", job_id, &notify_line)?;
    audit_conn(
        conn,
        &from.name,
        Some(from.id),
        "job",
        "handed_off",
        &format!("Handed off job #{} \"{}\" from {} to {}", after.id, after.title, from.name, to.name),
        "job",
        &job_id.to_string(),
    )?;
    Ok(after)
}

/// Add a comment to a job's thread.
pub fn add_comment_conn(
    conn: &Connection,
    job_id: i64,
    author: &str,
    hand_id: Option<i64>,
    content: &str,
) -> Result<JobComment, String> {
    if get_job(conn, job_id)?.is_none() {
        return Err(format!("Job {job_id} does not exist."));
    }
    let content = content.trim();
    if content.is_empty() {
        return Err("Write the comment first.".to_string());
    }
    if content.chars().count() > 1000 {
        return Err("Keep a comment to 1000 characters or fewer.".to_string());
    }
    let now = now_ms();
    conn.execute(
        "INSERT INTO job_comments(job_id, author, hand_id, content, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![job_id, author, hand_id, content, now],
    )
    .map_err(|e| format!("Could not save the comment: {e}"))?;
    Ok(JobComment {
        id: conn.last_insert_rowid(),
        job_id,
        author: author.to_string(),
        hand_id,
        content: content.to_string(),
        created_at: now,
    })
}

/// Filter the board by owner, status or text. Archived jobs stay out.
pub fn search_jobs_conn(
    conn: &Connection,
    owner: Option<&str>,
    status: Option<&str>,
    text: Option<&str>,
) -> Result<Vec<Job>, String> {
    let status_filter = match status {
        Some(raw) if !raw.trim().is_empty() => {
            let clean = raw.trim().to_lowercase();
            if !JOB_STATUSES.contains(&clean.as_str()) {
                return Err(format!("Unknown job status \"{clean}\". Use one of: {}.", JOB_STATUSES.join(", ")));
            }
            Some(clean)
        }
        _ => None,
    };
    let owner_filter = owner.map(|o| o.trim().trim_start_matches('@').to_lowercase()).filter(|o| !o.is_empty());
    let text_filter = text.map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty());
    let jobs = list_jobs(conn)?;
    Ok(jobs
        .into_iter()
        .filter(|j| status_filter.as_deref().map(|s| j.status == s).unwrap_or(true))
        .filter(|j| {
            owner_filter
                .as_deref()
                .map(|o| {
                    j.owner_name.to_lowercase().contains(o)
                        || j.owner_title.to_lowercase().contains(o)
                        || j.owner_name.split_whitespace().next().unwrap_or("").to_lowercase() == o
                })
                .unwrap_or(true)
        })
        .filter(|j| {
            text_filter
                .as_deref()
                .map(|t| j.title.to_lowercase().contains(t) || j.detail.to_lowercase().contains(t))
                .unwrap_or(true)
        })
        .collect())
}

/* -------------------------------------------------------------- approvals */

fn log_approval_conn(
    conn: &Connection,
    actor: &str,
    action: &str,
    approval_id: Option<i64>,
    detail: &str,
) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO approval_log(at, actor, action, approval_id, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![now_ms(), actor, action, approval_id, detail],
    )
    .map_err(|e| format!("Could not write the sign-off log: {e}"))?;
    Ok(conn.last_insert_rowid())
}

/// Public wrapper so the hire module can write to the same sign-off log.
pub fn log_approval_action(
    conn: &Connection,
    actor: &str,
    action: &str,
    approval_id: Option<i64>,
    detail: &str,
) -> Result<i64, String> {
    log_approval_conn(conn, actor, action, approval_id, detail)
}

/// Check the facts on a card before it exists. A fact the hand does not have
/// is marked MISSING or left blank, and the tool refuses in plain words.
pub fn check_card_facts(facts: &[CardFact], title: &str, content: &str) -> Result<(), String> {
    for fact in facts {
        let label = fact.label.trim();
        let label = if label.is_empty() { "a fact" } else { label };
        let value = fact.value.trim();
        if value.is_empty() || value.eq_ignore_ascii_case("missing") || value.eq_ignore_ascii_case("[missing]") {
            return Err(format!(
                "This card needs {label}, and you do not have it. Ask the owner for {label} first. Do not raise the card until you have it."
            ));
        }
    }
    for (where_, text) in [("title", title), ("text", content)] {
        if text.to_lowercase().contains("[missing]") || text.split(|c: char| !c.is_alphanumeric()).any(|w| w == "MISSING") {
            return Err(format!(
                "The {where_} of this card still has a fact marked MISSING. Ask the owner for the missing fact first. Do not raise the card until you have it."
            ));
        }
    }
    Ok(())
}

/// The extra context a real card carries: facts, the job or chat it belongs to.
#[derive(Debug, Clone, Default)]
pub struct CardContext<'a> {
    pub facts: &'a [CardFact],
    pub job_id: Option<i64>,
    pub job_title: &'a str,
    pub chat_channel: &'a str,
}

pub fn request_approval_conn(
    conn: &Connection,
    hand_id: Option<i64>,
    hand_name: &str,
    kind: &str,
    title: &str,
    recipient: Option<&str>,
    content: &str,
) -> Result<Approval, String> {
    request_approval_full_conn(conn, hand_id, hand_name, kind, title, recipient, content, &CardContext::default())
}

/// Raise a real card. It stores who raised it, the kind, the exact text or
/// payload, the job or chat it belongs to and the facts it uses. A card with a
/// MISSING fact is refused before anything is stored.
pub fn request_approval_full_conn(
    conn: &Connection,
    hand_id: Option<i64>,
    hand_name: &str,
    kind: &str,
    title: &str,
    recipient: Option<&str>,
    content: &str,
    context: &CardContext<'_>,
) -> Result<Approval, String> {
    let kind = kind.trim().to_lowercase();
    if !APPROVAL_KINDS.contains(&kind.as_str()) {
        return Err(format!(
            "Unknown approval kind \"{kind}\". Use one of: {}.",
            APPROVAL_KINDS.join(", ")
        ));
    }
    let title = title.trim();
    if title.is_empty() {
        return Err("Give the approval a short title.".to_string());
    }
    let content = content.trim();
    if content.is_empty() {
        return Err("Put the exact content in the approval request.".to_string());
    }
    check_card_facts(context.facts, title, content)?;
    let recipient = recipient.map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
    let facts_json = serde_json::to_string(context.facts).unwrap_or_else(|_| "[]".to_string());
    let job_title = context.job_title.trim();
    let chat_channel = context.chat_channel.trim();
    let now = now_ms();
    conn.execute(
        "INSERT INTO approvals(hand_id, hand_name, kind, title, recipient, content, status, created_at, job_id, job_title, chat_channel, facts_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7, ?8, ?9, ?10, ?11)",
        params![hand_id, hand_name, kind, title, recipient, content, now, context.job_id, job_title, chat_channel, facts_json],
    )
    .map_err(|e| format!("Could not create the approval: {e}"))?;
    let id = conn.last_insert_rowid();
    let target = match &recipient {
        Some(r) => format!(" to {r}"),
        None => String::new(),
    };
    log_approval_conn(
        conn,
        hand_name,
        "requested",
        Some(id),
        &format!("Asked the owner to sign off {kind} \"{title}\"{target}"),
    )?;
    audit_conn(
        conn,
        hand_name,
        hand_id,
        "card",
        "raised",
        &format!("Raised {kind} card #{} \"{}\"{target}", id, title),
        "card",
        &id.to_string(),
    )?;
    get_approval(conn, id)?.ok_or_else(|| "The approval could not be read back.".to_string())
}

/// Point a card at the chat it was raised in (used by channel and hire cards).
pub fn set_approval_channel_conn(conn: &Connection, id: i64, channel: &str) -> Result<(), String> {
    let channel = channel.trim();
    if channel.is_empty() {
        return Ok(());
    }
    conn.execute("UPDATE approvals SET chat_channel = ?1 WHERE id = ?2", params![channel, id])
        .map_err(|e| format!("Could not save the card chat: {e}"))?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Decision {
    Approve,
    Edit,
    Discard,
}

/// Approve, edit or discard a pending approval. Every decision is written to the log.
/// Editing keeps the card pending so the owner can approve the new text; the
/// text before the first edit is kept in original_content.
pub fn decide_approval_conn(
    conn: &Connection,
    id: i64,
    decision: Decision,
    new_content: Option<&str>,
    actor: &str,
) -> Result<Approval, String> {
    let current = get_approval(conn, id)?.ok_or_else(|| format!("Approval {id} does not exist."))?;
    // Markers so an undo within ten seconds can erase every row this decision wrote.
    let pre_log = max_table_id(conn, "approval_log");
    let pre_audit = max_table_id(conn, "audit_log");
    match decision {
        Decision::Approve => {
            if current.status != "pending" {
                return Err(format!("This approval is already {}.", current.status));
            }
            let now = now_ms();
            conn.execute(
                "UPDATE approvals SET status = 'approved', decided_at = ?1, decided_by = ?2, done_at = NULL, result_ref = '', pre_decision_log_id = ?3, pre_decision_audit_id = ?4 WHERE id = ?5",
                params![now, actor, pre_log, pre_audit, id],
            )
            .map_err(|e| format!("Could not approve: {e}"))?;
            let target = current
                .recipient
                .as_ref()
                .map(|r| format!(" to {r}"))
                .unwrap_or_default();
            // A hire card creates the hand for real, through the same path as Hire.
            let mut result_ref = String::new();
            if current.kind == "hire" {
                let hand = crate::hire::on_hire_approved(conn, &current, actor)?;
                result_ref = hand.id.to_string();
            }
            // A channel card creates the channel only now, after sign-off.
            if current.kind == "channel" {
                let draft = current
                    .channel
                    .clone()
                    .ok_or_else(|| "This channel card has no channel name. Discard it and ask the hand to request the channel again.".to_string())?;
                let channel = add_channel_as_conn(conn, &draft.name, "channel", actor, None)?;
                result_ref = channel.id;
            }
            if let Some(hand_id) = current.hand_id {
                add_notification_conn(
                    conn,
                    hand_id,
                    "approval",
                    id,
                    &format!("Approval #{} \"{}\" was approved by {}.", id, current.title, actor),
                )?;
            }
            log_approval_conn(
                conn,
                actor,
                "approved",
                Some(id),
                &format!("Approved {} \"{}\"{} for {}", current.kind, current.title, target, current.hand_name),
            )?;
            audit_conn(
                conn,
                actor,
                None,
                "card",
                "approved",
                &format!("Approved {}\"{}\"{}", current.kind, current.title, target),
                "card",
                &id.to_string(),
            )?;
            let audit_to = max_table_id(conn, "audit_log");
            conn.execute(
                "UPDATE approvals SET result_ref = ?1, decision_audit_to = ?2 WHERE id = ?3",
                params![result_ref, audit_to, id],
            )
            .map_err(|e| format!("Could not save the decision: {e}"))?;
        }
        Decision::Edit => {
            if current.status != "pending" {
                return Err(format!("This approval is already {}. It can no longer be edited.", current.status));
            }
            if current.kind == "hire" {
                return Err("Edit the hire card's name or role instead.".to_string());
            }
            let text = new_content.map(|s| s.trim()).unwrap_or("");
            if text.is_empty() {
                return Err("The content cannot be empty. Use Discard to drop it.".to_string());
            }
            // Keep the original text the hand raised, only once.
            conn.execute(
                "UPDATE approvals SET original_content = CASE WHEN original_content = '' THEN content ELSE original_content END, content = ?1 WHERE id = ?2",
                params![text, id],
            )
            .map_err(|e| format!("Could not save the edit: {e}"))?;
            log_approval_conn(
                conn,
                actor,
                "edited",
                Some(id),
                &format!("Edited {} \"{}\" for {}", current.kind, current.title, current.hand_name),
            )?;
            audit_conn(
                conn,
                actor,
                None,
                "card",
                "edited",
                &format!("Edited the text of {} card #{} \"{}\"", current.kind, id, current.title),
                "card",
                &id.to_string(),
            )?;
        }
        Decision::Discard => {
            if current.status != "pending" {
                return Err(format!("This approval is already {}.", current.status));
            }
            let now = now_ms();
            conn.execute(
                "UPDATE approvals SET status = 'discarded', decided_at = ?1, decided_by = ?2, done_at = NULL, result_ref = '', pre_decision_log_id = ?3, pre_decision_audit_id = ?4 WHERE id = ?5",
                params![now, actor, pre_log, pre_audit, id],
            )
            .map_err(|e| format!("Could not discard: {e}"))?;
            if let Some(hand_id) = current.hand_id {
                add_notification_conn(
                    conn,
                    hand_id,
                    "approval",
                    id,
                    &format!("Approval #{} \"{}\" was discarded by {}.", id, current.title, actor),
                )?;
            }
            log_approval_conn(
                conn,
                actor,
                "discarded",
                Some(id),
                &format!("Discarded {} \"{}\" from {}", current.kind, current.title, current.hand_name),
            )?;
            audit_conn(
                conn,
                actor,
                None,
                "card",
                "discarded",
                &format!("Discarded {} card #{} \"{}\". Nothing was done.", current.kind, id, current.title),
                "card",
                &id.to_string(),
            )?;
            let audit_to = max_table_id(conn, "audit_log");
            conn.execute("UPDATE approvals SET decision_audit_to = ?1 WHERE id = ?2", params![audit_to, id])
                .map_err(|e| format!("Could not save the decision: {e}"))?;
        }
    }
    get_approval(conn, id)?.ok_or_else(|| "The approval could not be read back.".to_string())
}

/// The owner presses Mark as done once they have done the approved work
/// themselves. Roster never sends, posts or pays anything.
pub fn mark_approval_done_conn(conn: &Connection, id: i64, actor: &str) -> Result<Approval, String> {
    let current = get_approval(conn, id)?.ok_or_else(|| format!("Approval {id} does not exist."))?;
    if current.status != "approved" {
        return Err("Only an approved card can be marked as done.".to_string());
    }
    if current.done_at.is_some() {
        return Ok(current);
    }
    let now = now_ms();
    conn.execute("UPDATE approvals SET done_at = ?1 WHERE id = ?2", params![now, id])
        .map_err(|e| format!("Could not mark the card as done: {e}"))?;
    log_approval_conn(
        conn,
        actor,
        "done",
        Some(id),
        &format!("Marked {} \"{}\" as done by the owner", current.kind, current.title),
    )?;
    audit_conn(
        conn,
        actor,
        None,
        "card",
        "marked_done",
        &format!("Marked {} card #{} \"{}\" as done by the owner", current.kind, id, current.title),
        "card",
        &id.to_string(),
    )?;
    let audit_to = max_table_id(conn, "audit_log");
    conn.execute("UPDATE approvals SET decision_audit_to = ?1 WHERE id = ?2", params![audit_to, id])
        .map_err(|e| format!("Could not save the card: {e}"))?;
    get_approval(conn, id)?.ok_or_else(|| "The approval could not be read back.".to_string())
}

/// Ten seconds to take back an Approve or a Discard. Undo puts the card back
/// to pending and erases the decision, its log line, its audit rows and any
/// side effect (a channel or a hire). After ten seconds the card is locked.
pub const UNDO_WINDOW_MS: i64 = 10_000;

pub fn undo_approval_conn(conn: &Connection, id: i64, actor: &str) -> Result<Approval, String> {
    undo_approval_conn_at(conn, id, actor, now_ms())
}

pub fn undo_approval_conn_at(conn: &Connection, id: i64, actor: &str, now: i64) -> Result<Approval, String> {
    let current = get_approval(conn, id)?.ok_or_else(|| format!("Approval {id} does not exist."))?;
    if current.status == "pending" {
        return Err("This card is still pending. There is nothing to undo.".to_string());
    }
    let decided_at = current.decided_at.unwrap_or(0);
    if now.saturating_sub(decided_at) > UNDO_WINDOW_MS {
        return Err("More than ten seconds have passed since this card was decided. It is locked.".to_string());
    }
    let (pre_log, pre_audit, audit_to, result_ref): (i64, i64, i64, String) = conn
        .query_row(
            "SELECT pre_decision_log_id, pre_decision_audit_id, decision_audit_to, result_ref FROM approvals WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .map_err(|e| format!("Could not read the card: {e}"))?;
    // Put the world back the way it was before the decision.
    if current.status == "approved" {
        if current.kind == "channel" && !result_ref.is_empty() {
            conn.execute("DELETE FROM messages WHERE channel = ?1", params![result_ref])
                .map_err(|e| format!("Could not undo the channel: {e}"))?;
            conn.execute("DELETE FROM channels WHERE id = ?1", params![result_ref])
                .map_err(|e| format!("Could not undo the channel: {e}"))?;
        }
        if current.kind == "hire" && !result_ref.is_empty() {
            if let (Ok(hand_id), Some(draft)) = (result_ref.parse::<i64>(), current.hire.clone()) {
                crate::hire::undo_hire_conn(conn, hand_id, draft.candidate_id, draft.chief_agreed)?;
            }
        }
    }
    conn.execute(
        "DELETE FROM approval_log WHERE approval_id = ?1 AND id > ?2",
        params![id, pre_log],
    )
    .map_err(|e| format!("Could not undo the log lines: {e}"))?;
    conn.execute(
        "DELETE FROM audit_log WHERE id > ?1 AND id <= ?2",
        params![pre_audit, audit_to],
    )
    .map_err(|e| format!("Could not undo the audit rows: {e}"))?;
    conn.execute("DELETE FROM notifications WHERE kind = 'approval' AND target_id = ?1", params![id])
        .map_err(|e| format!("Could not undo the notice: {e}"))?;
    conn.execute(
        "UPDATE approvals SET status = 'pending', decided_at = NULL, decided_by = NULL, done_at = NULL, result_ref = '', pre_decision_log_id = 0, pre_decision_audit_id = 0, decision_audit_to = 0 WHERE id = ?1",
        params![id],
    )
    .map_err(|e| format!("Could not undo the decision: {e}"))?;
    audit_conn(
        conn,
        actor,
        None,
        "card",
        "undone",
        &format!("Undid the decision on {} card #{} \"{}\". It is pending again.", current.kind, id, current.title),
        "card",
        &id.to_string(),
    )?;
    get_approval(conn, id)?.ok_or_else(|| "The approval could not be read back.".to_string())
}

/// Delete an approval card for good. Pending or decided cards can be removed;
/// the sign-off log keeps the history.
pub fn delete_approval_conn(conn: &Connection, id: i64, actor: &str) -> Result<(), String> {
    let current = get_approval(conn, id)?.ok_or_else(|| format!("Approval {id} does not exist."))?;
    conn.execute("DELETE FROM approvals WHERE id = ?1", params![id])
        .map_err(|e| format!("Could not delete the approval: {e}"))?;
    log_approval_conn(
        conn,
        actor,
        "deleted",
        None,
        &format!("Deleted {} \"{}\" from {}", current.kind, current.title, current.hand_name),
    )?;
    audit_conn(
        conn,
        actor,
        None,
        "card",
        "deleted",
        &format!("Deleted {} card #{} \"{}\" raised by {}", current.kind, id, current.title, current.hand_name),
        "card",
        &id.to_string(),
    )?;
    Ok(())
}

/// A hand asks the owner to create a channel. No channel exists until the
/// owner approves the card.
pub fn request_channel_conn(
    conn: &Connection,
    hand_id: i64,
    hand_name: &str,
    name: &str,
    purpose: &str,
) -> Result<Approval, String> {
    let clean = name.trim().trim_start_matches('#').trim();
    if clean.is_empty() {
        return Err("Give the channel a name.".to_string());
    }
    if clean.chars().count() > 40 {
        return Err("Keep the channel name to 40 characters or fewer.".to_string());
    }
    if list_channels(conn)?.iter().any(|c| c.name.eq_ignore_ascii_case(clean)) {
        return Err(format!("A channel named \"{clean}\" already exists."));
    }
    let purpose = purpose.trim();
    let draft = ChannelDraft {
        name: clean.to_string(),
        purpose: purpose.to_string(),
    };
    let content = if purpose.is_empty() {
        format!("Create a new channel called #{clean}.")
    } else {
        format!("Create a new channel called #{clean}: {purpose}")
    };
    let raw = serde_json::to_string(&draft).map_err(|e| format!("Could not save the channel card: {e}"))?;
    let title = format!("Create channel #{clean}");
    let now = now_ms();
    conn.execute(
        "INSERT INTO approvals(hand_id, hand_name, kind, title, recipient, content, status, created_at, channel_json)
         VALUES (?1, ?2, 'channel', ?3, NULL, ?4, 'pending', ?5, ?6)",
        params![hand_id, hand_name, title, content, now, raw],
    )
    .map_err(|e| format!("Could not request the channel: {e}"))?;
    let id = conn.last_insert_rowid();
    log_approval_conn(
        conn,
        hand_name,
        "requested",
        Some(id),
        &format!("Asked the owner to create channel #{clean}"),
    )?;
    audit_conn(
        conn,
        hand_name,
        Some(hand_id),
        "card",
        "raised",
        &format!("Raised channel card #{} \"{}\"", id, title),
        "card",
        &id.to_string(),
    )?;
    get_approval(conn, id)?.ok_or_else(|| "The approval could not be read back.".to_string())
}

/* --------------------------------------------------------------- steering */

/// Take every unhandled owner message in a channel, oldest first, and mark it
/// handled. A running hand turn calls this before each model step so a message
/// sent mid-turn is read at the next step and answered in the same turn.
pub fn take_unhandled_owner_messages_conn(conn: &Connection, channel: &str) -> Result<Vec<Message>, String> {
    let mut stmt = conn
        .prepare("SELECT id, channel, role, author, hand_id, content, created_at, tools_json FROM messages WHERE channel = ?1 AND role = 'user' AND handled = 0 ORDER BY id")
        .map_err(|e| format!("Could not read the messages: {e}"))?;
    let rows = stmt
        .query_map(params![channel], message_from_row)
        .map_err(|e| format!("Could not read the messages: {e}"))?;
    let messages = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the messages: {e}"))?;
    for m in &messages {
        conn.execute("UPDATE messages SET handled = 1 WHERE id = ?1", params![m.id])
            .map_err(|e| format!("Could not mark the message handled: {e}"))?;
    }
    Ok(messages)
}

/// Largest message id in a channel, so a turn marks only what its history saw.
pub fn latest_message_id_conn(conn: &Connection, channel: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT COALESCE(MAX(id), 0) FROM messages WHERE channel = ?1",
        params![channel],
        |row| row.get(0),
    )
    .map_err(|e| format!("Could not read the messages: {e}"))
}

/// Mark owner messages the turn's history already included as handled.
pub fn mark_owner_messages_handled_through_conn(conn: &Connection, channel: &str, through_id: i64) -> Result<(), String> {
    conn.execute(
        "UPDATE messages SET handled = 1 WHERE channel = ?1 AND role = 'user' AND handled = 0 AND id <= ?2",
        params![channel, through_id],
    )
    .map_err(|e| format!("Could not mark the messages handled: {e}"))?;
    Ok(())
}

pub fn message_handled_conn(conn: &Connection, id: i64) -> Result<bool, String> {
    conn.query_row("SELECT handled FROM messages WHERE id = ?1", params![id], |row| row.get::<_, i64>(0))
        .optional()
        .map(|v| v.unwrap_or(1) != 0)
        .map_err(|e| format!("Could not read the message: {e}"))
}

/// A hand pulls back or amends its own pending card. Decided cards are locked.
pub fn retract_approval_conn(
    conn: &Connection,
    id: i64,
    hand: &Hand,
    title: Option<&str>,
    recipient: Option<&str>,
    content: Option<&str>,
) -> Result<Approval, String> {
    let current = get_approval(conn, id)?.ok_or_else(|| format!("Approval {id} does not exist."))?;
    if current.hand_id != Some(hand.id) {
        return Err(format!("Approval #{id} belongs to {}, not {}. You can only retract your own card.", current.hand_name, hand.name));
    }
    if current.status != "pending" {
        return Err(format!(
            "Approval #{id} is already {} and locked. A decided card cannot be retracted or amended.",
            current.status
        ));
    }
    if title.is_none() && recipient.is_none() && content.is_none() {
        conn.execute("DELETE FROM approvals WHERE id = ?1", params![id])
            .map_err(|e| format!("Could not retract the approval: {e}"))?;
        log_approval_conn(
            conn,
            &hand.name,
            "retracted",
            Some(id),
            &format!("Retracted {} \"{}\" before sign-off", current.kind, current.title),
        )?;
        audit_conn(
            conn,
            &hand.name,
            Some(hand.id),
            "card",
            "retracted",
            &format!("Retracted {} card #{} \"{}\" before the owner decided", current.kind, id, current.title),
            "card",
            &id.to_string(),
        )?;
        return Ok(current);
    }
    let new_title = match title {
        Some(t) => {
            let clean = t.trim();
            if clean.is_empty() {
                return Err("The approval title cannot be empty.".to_string());
            }
            clean.to_string()
        }
        None => current.title.clone(),
    };
    let new_content = match content {
        Some(c) => {
            let clean = c.trim();
            if clean.is_empty() {
                return Err("The approval content cannot be empty. Retract the card instead.".to_string());
            }
            clean.to_string()
        }
        None => current.content.clone(),
    };
    let new_recipient = match recipient {
        Some(r) => {
            let clean = r.trim();
            if clean.is_empty() { None } else { Some(clean.to_string()) }
        }
        None => current.recipient.clone(),
    };
    conn.execute(
        "UPDATE approvals SET title = ?1, content = ?2, recipient = ?3 WHERE id = ?4",
        params![new_title, new_content, new_recipient, id],
    )
    .map_err(|e| format!("Could not amend the approval: {e}"))?;
    log_approval_conn(
        conn,
        &hand.name,
        "edited",
        Some(id),
        &format!("Amended {} \"{}\" before sign-off", current.kind, new_title),
    )?;
    audit_conn(
        conn,
        &hand.name,
        Some(hand.id),
        "card",
        "edited",
        &format!("Amended {} card #{} \"{}\" before the owner decided", current.kind, id, new_title),
        "card",
        &id.to_string(),
    )?;
    get_approval(conn, id)?.ok_or_else(|| "The approval could not be read back.".to_string())
}

/* ------------------------------------------------------- handbook, incidents */

pub fn add_rule_conn(conn: &Connection, text: &str, source: &str) -> Result<Rule, String> {
    add_rule_as_conn(conn, text, source, None)
}

/// Add a rule. A rule a hand proposed is on the audit trail as proposed and
/// accepted; an owner rule is one accepted row.
pub fn add_rule_as_conn(conn: &Connection, text: &str, source: &str, hand_id: Option<i64>) -> Result<Rule, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Write the rule first.".to_string());
    }
    if text.chars().count() > 280 {
        return Err("Keep a rule to 280 characters or fewer.".to_string());
    }
    let now = now_ms();
    conn.execute(
        "INSERT INTO rules(text, source, created_at) VALUES (?1, ?2, ?3)",
        params![text, source, now],
    )
    .map_err(|e| format!("Could not save the rule: {e}"))?;
    let id = conn.last_insert_rowid();
    if hand_id.is_some() {
        audit_conn(
            conn,
            source,
            hand_id,
            "rule",
            "proposed",
            &format!("Proposed rule #{}: {}", id, text),
            "rule",
            &id.to_string(),
        )?;
    }
    audit_conn(
        conn,
        source,
        hand_id,
        "rule",
        "accepted",
        if hand_id.is_some() {
            format!("Accepted proposed rule #{} into the handbook: {}", id, text)
        } else {
            format!("Accepted rule #{} into the handbook: {}", id, text)
        }
        .as_str(),
        "rule",
        &id.to_string(),
    )?;
    Ok(Rule {
        id,
        text: text.to_string(),
        source: source.to_string(),
        created_at: now,
    })
}

pub fn edit_rule_conn(conn: &Connection, id: i64, text: &str) -> Result<Rule, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("A rule cannot be empty. Delete it instead.".to_string());
    }
    if text.chars().count() > 280 {
        return Err("Keep a rule to 280 characters or fewer.".to_string());
    }
    let changed = conn
        .execute("UPDATE rules SET text = ?1 WHERE id = ?2", params![text, id])
        .map_err(|e| format!("Could not save the rule: {e}"))?;
    if changed == 0 {
        return Err(format!("Rule {id} does not exist."));
    }
    conn.query_row("SELECT id, text, source, created_at FROM rules WHERE id = ?1", params![id], |row| {
        Ok(Rule {
            id: row.get(0)?,
            text: row.get(1)?,
            source: row.get(2)?,
            created_at: row.get(3)?,
        })
    })
    .map_err(|e| format!("Could not read the rule back: {e}"))
}

pub fn delete_rule_conn(conn: &Connection, id: i64) -> Result<(), String> {
    let changed = conn
        .execute("DELETE FROM rules WHERE id = ?1", params![id])
        .map_err(|e| format!("Could not delete the rule: {e}"))?;
    if changed == 0 {
        return Err(format!("Rule {id} does not exist."));
    }
    Ok(())
}

pub fn add_incident_conn(
    conn: &Connection,
    rule_id: Option<i64>,
    rule_text: &str,
    hand_name: &str,
    detail: &str,
) -> Result<Incident, String> {
    let detail = detail.trim();
    if detail.is_empty() {
        return Err("Describe what happened.".to_string());
    }
    let rule_text = rule_text.trim();
    let rule_text = if rule_text.is_empty() {
        "Company rule".to_string()
    } else {
        rule_text.to_string()
    };
    let now = now_ms();
    conn.execute(
        "INSERT INTO incidents(rule_id, rule_text, hand_name, detail, at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![rule_id, rule_text, hand_name, detail, now],
    )
    .map_err(|e| format!("Could not log the incident: {e}"))?;
    let id = conn.last_insert_rowid();
    Ok(Incident {
        id,
        rule_id,
        rule_text,
        hand_name: hand_name.to_string(),
        detail: detail.to_string(),
        at: now,
        amended: false,
        original_detail: String::new(),
    })
}

/// Correct a wrong incident entry. The original text is kept next to the fix.
pub fn amend_incident_conn(
    conn: &Connection,
    id: i64,
    hand: &Hand,
    new_detail: &str,
) -> Result<Incident, String> {
    let detail = new_detail.trim();
    if detail.is_empty() {
        return Err("Write the corrected incident text.".to_string());
    }
    if detail.chars().count() > 1000 {
        return Err("Keep the corrected incident to 1000 characters or fewer.".to_string());
    }
    let current = list_incidents(conn)?
        .into_iter()
        .find(|i| i.id == id)
        .ok_or_else(|| format!("Incident {id} does not exist."))?;
    if current.hand_name != hand.name {
        return Err(format!("Incident #{id} belongs to {}, not {}. You can only amend your own incident.", current.hand_name, hand.name));
    }
    let original = if current.amended && !current.original_detail.is_empty() {
        current.original_detail.clone()
    } else {
        current.detail.clone()
    };
    conn.execute(
        "UPDATE incidents SET detail = ?1, amended = 1, original_detail = ?2 WHERE id = ?3",
        params![detail, original, id],
    )
    .map_err(|e| format!("Could not amend the incident: {e}"))?;
    Ok(Incident {
        id,
        rule_id: current.rule_id,
        rule_text: current.rule_text,
        hand_name: current.hand_name,
        detail: detail.to_string(),
        at: current.at,
        amended: true,
        original_detail: original,
    })
}

/// Save the owner's name with the company, and return the cleaned value.
pub fn set_owner_name_conn(conn: &Connection, name: &str) -> Result<String, String> {
    let clean = name.trim();
    if clean.chars().count() > 60 {
        return Err("Keep the owner name to 60 characters or fewer.".to_string());
    }
    set_meta(conn, "owner_name", clean)?;
    Ok(clean.to_string())
}

/* --------------------------------------------------------------- settings */

/// Start fresh: clear all hands, chats, jobs, records, machines, runs, cards,
/// audit history and incidents. Keeps the company name and every model
/// setting exactly. Writes a real backup file first and refuses to delete
/// anything if that backup is not on disk.
pub fn start_fresh(folder: &Path, confirm: &str) -> Result<crate::models::StartFreshResult, String> {
    if !confirm.trim().eq_ignore_ascii_case("start fresh") {
        return Err("Start fresh needs the typed confirmation: type start fresh.".to_string());
    }
    let conn = open_db(folder)?;
    init_schema(&conn)?;
    let stamp = now_ms();
    let backup_name = format!("roster-backup-{stamp}.db");
    let backup_path = folder.join(&backup_name);
    let zip_name = format!("roster-backup-{stamp}.zip");
    let zip_path = folder.join(&zip_name);
    conn.execute("VACUUM INTO ?1", params![backup_path.to_string_lossy().to_string()])
        .map_err(|e| format!("Could not write the backup file first; nothing was cleared: {e}"))?;
    if !backup_path.is_file() || fs::metadata(&backup_path).map(|m| m.len()).unwrap_or(0) == 0 {
        return Err("The backup file was not written, so nothing was cleared.".to_string());
    }
    let hands_dir = folder.join("hands");
    if let Err(error) = crate::backup::create_backup_zip(&backup_path, &hands_dir, &zip_path) {
        let _ = fs::remove_file(&zip_path);
        return Err(format!(
            "The backup zip with the database and hand folders could not be written and verified, so nothing was cleared: {error}"
        ));
    }
    let actor = owner_display_name(folder);
    let clear = (|| -> Result<(), String> {
        conn.execute_batch("PRAGMA foreign_keys = OFF;").map_err(|e| format!("Could not pause the table links: {e}"))?;
        let tables = [
            "messages", "job_comments", "job_files", "job_schedules", "jobs", "approvals", "approval_log",
            "audit_log", "notifications", "candidates", "owner_asks", "incidents", "rules",
            "channels", "hands", "machines", "playbooks", "playbook_runs", "allowed_sites",
            "sales_contacts", "sales_deals", "support_tickets", "support_notes", "support_refunds",
            "finance_spend", "finance_invoices", "ops_suppliers", "ops_orders", "ops_schedules",
        ];
        for table in tables {
            conn.execute(&format!("DELETE FROM {table}"), [])
                .map_err(|e| format!("Could not clear the {table} table: {e}"))?;
        }
        conn.execute("PRAGMA foreign_keys = ON;", []).map_err(|e| format!("Could not restore the table links: {e}"))?;
        // A fresh company has the default #general room (empty) and one audit row.
        conn.execute(
            "INSERT OR IGNORE INTO channels(id, name, kind, hand_ids, position, created_at) VALUES ('general', 'general', 'channel', '[]', 0, ?1)",
            params![now_ms()],
        )
        .map_err(|e| format!("Could not restore the general channel: {e}"))?;
        audit_conn(
            &conn,
            &actor,
            None,
            "settings",
            "start_fresh",
            &format!("Started fresh. Cleared hands, chats, jobs, records, machines and runs. Backup saved at {zip_name}."),
            "settings",
            zip_name.as_str(),
        )?;
        Ok(())
    })();
    if let Err(error) = clear {
        return Err(format!("Start fresh stopped before finishing: {error}. Backup: {}", backup_path.display()));
    }
    // Only after the backup zip is verified and the database is cleared, remove
    // the old machine folders so new hands start with empty machines.
    if hands_dir.is_dir() {
        let _ = fs::remove_dir_all(&hands_dir);
    }
    let state = load_state_conn(&conn, folder)?;
    Ok(crate::models::StartFreshResult {
        backup_path: zip_path.to_string_lossy().to_string(),
        state,
    })
}

const BAD_RESTORE_LINE: &str = "That file is not a Roster backup, or it is damaged.";

fn unique_stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn clean_file_part(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "company".to_string() } else { out }
}

/// Save one whole-company backup zip: a consistent SQLite snapshot of the
/// database (all records, chats, jobs, hands and settings) plus every hand's
/// folder and files under `hands/`. Safe while hands are working: VACUUM INTO
/// takes one read snapshot, and `PRAGMA data_version` tells us if another
/// connection committed while the copy was made.
pub fn backup_company(folder: &Path, destination: &Path) -> Result<BackupResult, String> {
    if folder.as_os_str().is_empty() {
        return Err("Open a company before saving a backup.".to_string());
    }
    if destination.as_os_str().is_empty() {
        return Err("Choose where to save the backup first.".to_string());
    }
    if destination.is_dir() {
        return Err("Choose a file name for the backup, not a folder.".to_string());
    }
    if folder.join(DB_FILE) == destination {
        return Err("Choose another place for the backup. That is the live company database.".to_string());
    }
    let file_name = destination
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Choose a file name for the backup first.".to_string())?
        .to_string();
    if let Some(parent) = destination.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("Could not open the backup folder: {e}"))?;
        }
    }
    let conn = open_db(folder)?;
    let snapshot = folder.join(format!(".roster-backup-snapshot-{}.db", unique_stamp()));
    let _ = fs::remove_file(&snapshot);
    let before: i64 = conn
        .query_row("PRAGMA data_version", [], |row| row.get(0))
        .unwrap_or(0);
    let copied = (|| -> Result<(), String> {
        conn.execute("VACUUM INTO ?1", params![snapshot.to_string_lossy().to_string()])
            .map_err(|e| format!("Could not copy the company database: {e}"))?;
        let check = Connection::open(&snapshot).map_err(|e| format!("Could not check the database copy: {e}"))?;
        let quick: String = check
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .map_err(|e| format!("Could not check the database copy: {e}"))?;
        if quick != "ok" {
            return Err("The database copy did not pass its check, so no backup was saved.".to_string());
        }
        drop(check);
        crate::backup::create_backup_zip(&snapshot, &folder.join("hands"), destination)
    })();
    let _ = fs::remove_file(&snapshot);
    if let Err(error) = copied {
        return Err(format!("Could not save the backup: {error}"));
    }
    let after: i64 = conn
        .query_row("PRAGMA data_version", [], |row| row.get(0))
        .unwrap_or(before);
    let changed = after != before;
    let message = if changed {
        format!(
            "Saved {file_name}. The company changed while the copy was made, so the backup is a moment behind. Run Save a backup again for the newest changes."
        )
    } else {
        format!("Saved {file_name}.")
    };
    Ok(BackupResult {
        path: destination.to_string_lossy().to_string(),
        changed_during_copy: changed,
        message,
    })
}

fn safe_zip_entry_name(name: &str) -> bool {
    if name.is_empty()
        || name.starts_with('/')
        || name.starts_with('\\')
        || name.contains('\\')
        || name.contains(':')
        || name.contains('\0')
    {
        return false;
    }
    let trimmed = name.strip_suffix('/').unwrap_or(name);
    if trimmed.is_empty() {
        return false;
    }
    !trimmed.split('/').any(|part| part.is_empty() || part == "." || part == "..")
}

fn remove_restore_stage(stage_dir: &Path) {
    let _ = fs::remove_dir_all(stage_dir);
}

/// Restore one whole-company backup zip over the current company. A bad or
/// unrelated zip is refused with one plain line before anything is changed.
/// Before the swap, the current company is saved as a safety copy next to the
/// company folder. The current model API key is kept, never overwritten by the
/// key that was in the backup.
pub fn restore_company_backup(folder: &Path, zip_path: &Path) -> Result<RestoreResult, String> {
    if folder.as_os_str().is_empty() {
        return Err("Open a company before restoring a backup.".to_string());
    }
    let current_conn = open_db(folder)?;
    let current_key: String = current_conn
        .query_row("SELECT api_key FROM settings WHERE id = 1", [], |row| row.get(0))
        .optional()
        .map_err(|e| format!("Could not read the current settings: {e}"))?
        .unwrap_or_default();
    drop(current_conn);

    let entries = match crate::backup::read_zip(zip_path) {
        Ok(entries) if !entries.is_empty() => entries,
        _ => return Err(BAD_RESTORE_LINE.to_string()),
    };
    let mut db_entry: Option<&crate::backup::ZipEntry> = None;
    let mut seen = std::collections::HashSet::new();
    for entry in &entries {
        if !safe_zip_entry_name(&entry.name) || !seen.insert(entry.name.clone()) {
            return Err(BAD_RESTORE_LINE.to_string());
        }
        if entry.name == DB_FILE {
            db_entry = Some(entry);
        } else if entry.name.starts_with("hands/") {
            // Hand folders and files are extracted after the zip is checked.
        } else {
            return Err(BAD_RESTORE_LINE.to_string());
        }
    }
    let db_entry = db_entry.ok_or_else(|| BAD_RESTORE_LINE.to_string())?;
    if !db_entry.data.starts_with(b"SQLite format 3\0") {
        return Err(BAD_RESTORE_LINE.to_string());
    }

    let zip_file_name = zip_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("backup.zip")
        .to_string();
    let parent = folder.parent().unwrap_or(folder);
    fs::create_dir_all(parent).map_err(|e| format!("Could not open the company folder's parent: {e}"))?;
    let stage_dir = parent.join(format!(".roster-restore-stage-{}.tmp", unique_stamp()));
    fs::create_dir_all(stage_dir.join("hands"))
        .map_err(|e| format!("Could not prepare the restore folder: {e}"))?;
    let stage_db = stage_dir.join(DB_FILE);
    let stage_hands = stage_dir.join("hands");
    let prepared = (|| -> Result<(), String> {
        fs::write(&stage_db, &db_entry.data)
            .map_err(|e| format!("Could not prepare the restored database: {e}"))?;
        for entry in &entries {
            if entry.name == DB_FILE {
                continue;
            }
            let rel = entry.name.trim_start_matches("hands/").trim_end_matches('/');
            if rel.is_empty() {
                continue;
            }
            let dest = stage_hands.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            if entry.name.ends_with('/') {
                fs::create_dir_all(&dest).map_err(|e| format!("Could not prepare the hand folders: {e}"))?;
            } else {
                if let Some(dir) = dest.parent() {
                    fs::create_dir_all(dir).map_err(|e| format!("Could not prepare the hand folders: {e}"))?;
                }
                fs::write(&dest, &entry.data).map_err(|e| format!("Could not prepare the hand files: {e}"))?;
            }
        }
        let check = Connection::open(&stage_db).map_err(|_| BAD_RESTORE_LINE.to_string())?;
        let quick: String = check
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .map_err(|_| BAD_RESTORE_LINE.to_string())?;
        if quick != "ok" {
            return Err(BAD_RESTORE_LINE.to_string());
        }
        for table in [
            "meta", "settings", "hands", "channels", "jobs", "messages", "audit_log", "sales_contacts",
            "support_tickets", "finance_spend", "ops_suppliers",
        ] {
            let found: Option<String> = check
                .query_row(
                    "SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    params![table],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|_| BAD_RESTORE_LINE.to_string())?;
            if found.is_none() {
                return Err(BAD_RESTORE_LINE.to_string());
            }
        }
        let has_settings: Option<i64> = check
            .query_row("SELECT id FROM settings WHERE id = 1", [], |row| row.get(0))
            .optional()
            .map_err(|_| BAD_RESTORE_LINE.to_string())?;
        if has_settings.is_none() {
            return Err(BAD_RESTORE_LINE.to_string());
        }
        let company_name: Option<String> = check
            .query_row("SELECT value FROM meta WHERE key = 'name'", [], |row| row.get(0))
            .optional()
            .map_err(|_| BAD_RESTORE_LINE.to_string())?;
        if company_name.unwrap_or_default().trim().is_empty() {
            return Err(BAD_RESTORE_LINE.to_string());
        }
        check
            .execute("UPDATE settings SET api_key = ?1 WHERE id = 1", params![current_key])
            .map_err(|e| format!("Could not keep the current model key: {e}"))?;
        let kept: String = check
            .query_row("SELECT api_key FROM settings WHERE id = 1", [], |row| row.get(0))
            .map_err(|e| format!("Could not check the current model key: {e}"))?;
        if kept != current_key {
            return Err("Could not keep the current model key, so nothing was replaced.".to_string());
        }
        Ok(())
    })();
    if let Err(error) = prepared {
        remove_restore_stage(&stage_dir);
        return Err(error);
    }

    let safety_name = format!(
        "roster-safety-{}-{}.zip",
        clean_file_part(
            folder
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("company")
        ),
        now_ms()
    );
    let safety_path = parent.join(&safety_name);
    let safety = match backup_company(folder, &safety_path) {
        Ok(result) => result,
        Err(error) => {
            remove_restore_stage(&stage_dir);
            return Err(format!(
                "Could not save a safety copy of the current company, so nothing was replaced: {error}"
            ));
        }
    };
    if safety.changed_during_copy {
        remove_restore_stage(&stage_dir);
        return Err("The company changed while the safety copy was made. Nothing was replaced. Try Restore again.".to_string());
    }

    let old_db = folder.join(DB_FILE);
    let old_hands = folder.join("hands");
    let token = unique_stamp().to_string();
    let mut moved: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
    let mut placed_db = false;
    let mut placed_hands = false;
    let swap = (|| -> Result<(), String> {
        for (name, suffix) in [
            (DB_FILE, "db"),
            ("roster.db-wal", "wal"),
            ("roster.db-shm", "shm"),
            ("roster.db-journal", "journal"),
        ] {
            let from = folder.join(name);
            if from.exists() {
                let to = folder.join(format!(".roster-replaced-{suffix}-{token}"));
                fs::rename(&from, &to).map_err(|e| format!("could not move the old {name}: {e}"))?;
                moved.push((from, to));
            }
        }
        if old_hands.exists() {
            let to = folder.join(format!(".roster-replaced-hands-{token}"));
            fs::rename(&old_hands, &to).map_err(|e| format!("could not move the old hand folders: {e}"))?;
            moved.push((old_hands.clone(), to));
        }
        fs::rename(&stage_db, &old_db).map_err(|e| format!("could not put the restored database in place: {e}"))?;
        placed_db = true;
        fs::rename(&stage_hands, &old_hands).map_err(|e| format!("could not put the restored hand folders in place: {e}"))?;
        placed_hands = true;
        Ok(())
    })();
    if swap.is_err() {
        if placed_db {
            let _ = fs::remove_file(&old_db);
        }
        if placed_hands {
            let _ = fs::remove_dir_all(&old_hands);
        }
        for (from, to) in moved.iter().rev() {
            let _ = fs::rename(to, from);
        }
        remove_restore_stage(&stage_dir);
        return Err(format!(
            "Could not replace the company. Your current company was left in place. Safety copy: {}",
            safety_path.display()
        ));
    }
    for (_, old) in &moved {
        if old.is_dir() {
            let _ = fs::remove_dir_all(old);
        } else {
            let _ = fs::remove_file(old);
        }
    }
    remove_restore_stage(&stage_dir);
    let conn = open_db(folder).map_err(|e| {
        format!(
            "The backup was restored, but the company could not be opened: {e}. Safety copy: {}",
            safety_path.display()
        )
    })?;
    let state = load_state_conn(&conn, folder)?;
    Ok(RestoreResult {
        state,
        safety_backup_path: safety_path.to_string_lossy().to_string(),
        message: format!(
            "Restored the company from {zip_file_name}. The previous company was saved as {safety_name}."
        ),
    })
}

pub fn save_settings_conn(conn: &Connection, input: &SettingsInput) -> Result<Settings, String> {
    let base_url = input.base_url.trim().trim_end_matches('/').to_string();
    if base_url.is_empty() {
        return Err("Enter the model provider base URL.".to_string());
    }
    if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
        return Err("The base URL must start with http:// or https://.".to_string());
    }
    let model = input.model.trim().to_string();
    if model.is_empty() {
        return Err("Enter a model name.".to_string());
    }
    if !input.spend_cap_usd.is_finite() || input.spend_cap_usd <= 0.0 {
        return Err("The spend cap must be more than $0.".to_string());
    }
    if !input.price_in_per_mtok.is_finite() || input.price_in_per_mtok < 0.0 {
        return Err("The input price cannot be negative.".to_string());
    }
    if !input.price_out_per_mtok.is_finite() || input.price_out_per_mtok < 0.0 {
        return Err("The output price cannot be negative.".to_string());
    }
    conn.execute(
        "UPDATE settings SET base_url = ?1, model = ?2, api_key = ?3, spend_cap_usd = ?4,
         price_in_per_mtok = ?5, price_out_per_mtok = ?6 WHERE id = 1",
        params![
            base_url,
            model,
            input.api_key.trim(),
            input.spend_cap_usd,
            input.price_in_per_mtok,
            input.price_out_per_mtok
        ],
    )
    .map_err(|e| format!("Could not save the settings: {e}"))?;
    load_settings(conn)
}

/// Add a call's token usage to the running spend for the period.
pub fn record_usage_conn(conn: &Connection, input_tokens: u64, output_tokens: u64) -> Result<f64, String> {
    let s = load_settings(conn)?;
    let cost = (input_tokens as f64 / 1_000_000.0) * s.price_in_per_mtok
        + (output_tokens as f64 / 1_000_000.0) * s.price_out_per_mtok;
    let spent = s.spent_usd + cost;
    conn.execute("UPDATE settings SET spent_usd = ?1 WHERE id = 1", params![spent])
        .map_err(|e| format!("Could not update the spend total: {e}"))?;
    Ok(spent)
}

/* ------------------------------------------------------ folder-level API */

fn with_conn<T>(folder: &Path, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
    let conn = open_db(folder)?;
    f(&conn)
}

pub fn hire_hand(folder: &Path, name: &str, position: &str, model: &str) -> Result<CompanyState, String> {
    hire_hand_with_role(folder, name, position, model, None)
}

pub fn add_job(folder: &Path, title: &str, detail: &str, owner_id: i64) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        let actor = owner_actor(conn);
        add_job_as_conn(conn, title, detail, owner_id, &actor, None)?;
        load_state_conn(conn, folder)
    })
}

pub fn move_job(folder: &Path, job_id: i64, status: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        let actor = owner_actor(conn);
        move_job_with_detail_as_conn(conn, job_id, status, None, &actor, None)?;
        load_state_conn(conn, folder)
    })
}

/// Undo an Approve or Discard within ten seconds of the decision.
pub fn undo_approval(folder: &Path, id: i64, actor: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        undo_approval_conn(conn, id, actor)?;
        load_state_conn(conn, folder)
    })
}

/// The owner presses Mark as done once they have done the approved work.
pub fn mark_approval_done(folder: &Path, id: i64, actor: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        mark_approval_done_conn(conn, id, actor)?;
        load_state_conn(conn, folder)
    })
}

pub fn decide_approval(
    folder: &Path,
    id: i64,
    decision: Decision,
    new_content: Option<&str>,
    actor: &str,
) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        decide_approval_conn(conn, id, decision, new_content, actor)?;
        crate::machines::provision_machines(conn, folder, actor)?;
        load_state_conn(conn, folder)
    })
}

/// Edit a pending hire card: change the bot's name and/or its role.
pub fn edit_hire_approval(
    folder: &Path,
    id: i64,
    name: Option<&str>,
    position: Option<&str>,
    actor: &str,
) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        crate::hire::edit_hire_conn(conn, id, name, position, actor)?;
        load_state_conn(conn, folder)
    })
}

pub fn add_rule(folder: &Path, text: &str, source: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        add_rule_conn(conn, text, source)?;
        load_state_conn(conn, folder)
    })
}

pub fn edit_rule(folder: &Path, id: i64, text: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        edit_rule_conn(conn, id, text)?;
        load_state_conn(conn, folder)
    })
}

pub fn delete_rule(folder: &Path, id: i64) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        delete_rule_conn(conn, id)?;
        load_state_conn(conn, folder)
    })
}

pub fn save_settings(folder: &Path, input: &SettingsInput) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        save_settings_conn(conn, input)?;
        load_state_conn(conn, folder)
    })
}

pub fn update_job(folder: &Path, job_id: i64, patch: &JobPatch) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        let actor = owner_actor(conn);
        update_job_as_conn(conn, job_id, patch, &actor, None)?;
        load_state_conn(conn, folder)
    })
}

pub fn add_job_comment(folder: &Path, job_id: i64, author: &str, content: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        add_comment_conn(conn, job_id, author, None, content)?;
        load_state_conn(conn, folder)
    })
}

pub fn archive_job(folder: &Path, job_id: i64, reason: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        let actor = owner_actor(conn);
        archive_job_as_conn(conn, job_id, reason, &actor, None)?;
        load_state_conn(conn, folder)
    })
}

pub fn clear_done(folder: &Path) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        let actor = owner_actor(conn);
        clear_done_as_conn(conn, &actor, None)?;
        load_state_conn(conn, folder)
    })
}

pub fn restore_job(folder: &Path, job_id: i64) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        restore_job_conn(conn, job_id)?;
        load_state_conn(conn, folder)
    })
}

pub fn add_channel(folder: &Path, name: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        add_channel_conn(conn, name, "channel")?;
        load_state_conn(conn, folder)
    })
}

pub fn rename_channel(folder: &Path, id: &str, name: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        rename_channel_conn(conn, id, name)?;
        load_state_conn(conn, folder)
    })
}

pub fn delete_channel(folder: &Path, id: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        delete_channel_conn(conn, id)?;
        load_state_conn(conn, folder)
    })
}

pub fn reorder_channels(folder: &Path, ids: &[String]) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        reorder_channels_conn(conn, ids)?;
        load_state_conn(conn, folder)
    })
}

pub fn clear_chat(folder: &Path, channel: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        clear_chat_conn(conn, channel)?;
        load_state_conn(conn, folder)
    })
}

pub fn delete_chat(folder: &Path, id: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        delete_chat_conn(conn, id)?;
        load_state_conn(conn, folder)
    })
}

/// Open a fresh direct chat for a hand after its old chat entry was deleted.
pub fn start_hand_chat(folder: &Path, hand_id: i64) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        if get_hand(conn, hand_id)?.is_none() {
            return Err("That hand is no longer on the team.".to_string());
        }
        remove_meta(conn, &format!("chat_deleted:hand-{hand_id}"))?;
        ensure_default_channels_conn(conn)?;
        load_state_conn(conn, folder)
    })
}

pub fn search_chat_messages(folder: &Path, query: &str) -> Result<Vec<Message>, String> {
    with_conn(folder, |conn| search_chat_messages_conn(conn, query))
}

pub fn start_direct_chat(folder: &Path, from_id: i64, to_id: i64, message: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        let from = get_hand(conn, from_id)?.ok_or_else(|| "The hand does not exist.".to_string())?;
        let to = get_hand(conn, to_id)?.ok_or_else(|| "The hand does not exist.".to_string())?;
        let channel = start_direct_chat_conn(conn, &from, &to)?;
        let text = message.trim();
        if !text.is_empty() {
            insert_message(conn, &channel.id, "hand", &from.name, Some(from.id), text)?;
        }
        load_state_conn(conn, folder)
    })
}

pub fn delete_approval(folder: &Path, id: i64, actor: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        delete_approval_conn(conn, id, actor)?;
        load_state_conn(conn, folder)
    })
}

pub fn set_owner_name(folder: &Path, name: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        set_owner_name_conn(conn, name)?;
        load_state_conn(conn, folder)
    })
}

/// The name shown in the UI for the person who owns the company.
pub fn owner_display_name(folder: &Path) -> String {
    with_conn(folder, |conn| Ok(get_meta(conn, "owner_name")?))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "the owner".to_string())
}

/// True when the role has the tool today. This reads the live build list and
/// the live hand tools, never an old stored tool list.
pub fn hand_allows_tool(hand: &Hand, tool: &str) -> bool {
    ALL_TOOLS.contains(&tool) && effective_tools(&hand.position).iter().any(|t| t == tool)
}
