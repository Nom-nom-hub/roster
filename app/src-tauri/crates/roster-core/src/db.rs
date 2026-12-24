use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::models::{
    Approval, Company, CompanyState, CustomRoleInput, Hand, Incident, Job, LogEntry, Message, Rule,
    Settings, SettingsInput, ToolAction, APPROVAL_KINDS, JOB_STATUSES, TONES,
};
use crate::positions::{find_position, ALL_TOOLS};

pub const DB_FILE: &str = "roster.db";

pub const STARTER_RULES: [&str; 5] = [
    "Nothing leaves Roster without Teck's approval: no email, customer message, payment or post.",
    "Every job on the board has exactly one owner.",
    "Stay inside your tools. If a tool is not on your record, do not use it.",
    "Say when you break a rule. Report it to the incident log.",
    "Ask when you are unsure. Never guess a number, a price or a client detail.",
];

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
    let hand_columns = table_columns(conn, "hands")?;
    if !hand_columns.iter().any(|c| c == "dept") {
        conn.execute("ALTER TABLE hands ADD COLUMN dept TEXT NOT NULL DEFAULT ''", [])
            .map_err(|e| format!("Could not add the hand department column: {e}"))?;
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
            hired_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS messages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            channel TEXT NOT NULL,
            role TEXT NOT NULL,
            author TEXT NOT NULL,
            hand_id INTEGER,
            content TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            tools_json TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_messages_channel ON messages(channel, id);
        CREATE TABLE IF NOT EXISTS jobs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            detail TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL CHECK (status IN ('backlog', 'open', 'doing', 'done')),
            owner_id INTEGER NOT NULL REFERENCES hands(id),
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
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
            hire_json TEXT NOT NULL DEFAULT ''
        );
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
            at INTEGER NOT NULL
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
        "#,
    )
    .map_err(|e| format!("Could not create the company tables: {e}"))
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

/// Create a new company folder with a fresh database, starter rules and default settings.
pub fn create_company(folder: &Path, name: &str, does: &str, off_plate: &str) -> Result<CompanyState, String> {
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
    load_state_conn(&conn, folder)
}

fn parse_list(raw: String) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

fn hand_from_row(row: &Row<'_>) -> rusqlite::Result<Hand> {
    let position: String = row.get(2)?;
    let stored_dept: String = row.get(4)?;
    let dept = if stored_dept.trim().is_empty() {
        find_position(&position).map(|p| p.dept.to_string()).unwrap_or_else(|| "Team".to_string())
    } else {
        stored_dept
    };
    Ok(Hand {
        id: row.get(0)?,
        name: row.get(1)?,
        position,
        title: row.get(3)?,
        dept,
        tone: row.get(5)?,
        variant: row.get(6)?,
        duties: parse_list(row.get(7)?),
        tools: parse_list(row.get(8)?),
        signoff: parse_list(row.get(9)?),
        model: row.get(10)?,
        hired_at: row.get(11)?,
    })
}

const HAND_COLS: &str =
    "id, name, position, title, dept, tone, variant, duties, tools, signoff, model, hired_at";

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

/// Largest id of a Teck message in a channel, used to stop auto replies
/// when Teck sends something new.
pub fn latest_user_message_id(conn: &Connection, channel: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT COALESCE(MAX(id), 0) FROM messages WHERE channel = ?1 AND role = 'user'",
        params![channel],
        |row| row.get(0),
    )
    .map_err(|e| format!("Could not read the messages: {e}"))
}

fn job_from_row(row: &Row<'_>) -> rusqlite::Result<Job> {
    Ok(Job {
        id: row.get(0)?,
        title: row.get(1)?,
        detail: row.get(2)?,
        status: row.get(3)?,
        owner_id: row.get(4)?,
        owner_name: row.get(5)?,
        owner_title: row.get(6)?,
        owner_tone: row.get(7)?,
        owner_variant: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

const JOB_SELECT: &str = "SELECT j.id, j.title, j.detail, j.status, j.owner_id, h.name, h.title, h.tone, h.variant, j.created_at, j.updated_at
     FROM jobs j JOIN hands h ON h.id = j.owner_id";

pub fn list_jobs(conn: &Connection) -> Result<Vec<Job>, String> {
    let mut stmt = conn
        .prepare(&format!("{JOB_SELECT} ORDER BY j.id"))
        .map_err(|e| format!("Could not read the job board: {e}"))?;
    let rows = stmt
        .query_map([], job_from_row)
        .map_err(|e| format!("Could not read the job board: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the job board: {e}"))
}

pub fn get_job(conn: &Connection, id: i64) -> Result<Option<Job>, String> {
    conn.query_row(&format!("{JOB_SELECT} WHERE j.id = ?1"), params![id], job_from_row)
        .optional()
        .map_err(|e| format!("Could not read the job: {e}"))
}

fn approval_from_row(row: &Row<'_>) -> rusqlite::Result<Approval> {
    let hire_raw: String = row.get(11)?;
    let hire = if hire_raw.trim().is_empty() {
        None
    } else {
        serde_json::from_str(&hire_raw).ok()
    };
    Ok(Approval {
        id: row.get(0)?,
        hand_id: row.get(1)?,
        hand_name: row.get(2)?,
        kind: row.get(3)?,
        title: row.get(4)?,
        recipient: row.get(5)?,
        content: row.get(6)?,
        status: row.get(7)?,
        created_at: row.get(8)?,
        decided_at: row.get(9)?,
        decided_by: row.get(10)?,
        hire,
    })
}

const APPROVAL_COLS: &str =
    "id, hand_id, hand_name, kind, title, recipient, content, status, created_at, decided_at, decided_by, hire_json";

pub fn list_approvals(conn: &Connection) -> Result<Vec<Approval>, String> {
    let mut stmt = conn
        .prepare(&format!("SELECT {APPROVAL_COLS} FROM approvals ORDER BY id DESC"))
        .map_err(|e| format!("Could not read the approvals: {e}"))?;
    let rows = stmt
        .query_map([], approval_from_row)
        .map_err(|e| format!("Could not read the approvals: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read the approvals: {e}"))
}

pub fn get_approval(conn: &Connection, id: i64) -> Result<Option<Approval>, String> {
    conn.query_row(
        &format!("SELECT {APPROVAL_COLS} FROM approvals WHERE id = ?1"),
        params![id],
        approval_from_row,
    )
    .optional()
    .map_err(|e| format!("Could not read the approval: {e}"))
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
        .prepare("SELECT id, rule_id, rule_text, hand_name, detail, at FROM incidents ORDER BY id DESC")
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
    let created_at = get_meta(conn, "created_at")?.parse::<i64>().unwrap_or(0);
    Ok(CompanyState {
        company: Company {
            name: get_meta(conn, "name")?,
            does: get_meta(conn, "does")?,
            off_plate: get_meta(conn, "off_plate")?,
            folder: folder.to_string_lossy().to_string(),
            created_at,
        },
        hands: list_hands(conn)?,
        messages: list_messages(conn)?,
        jobs: list_jobs(conn)?,
        approvals: list_approvals(conn)?,
        log: list_log(conn)?,
        rules: list_rules(conn)?,
        incidents: list_incidents(conn)?,
        settings: load_settings(conn)?,
    })
}

/// Load the full company state from a company folder.
pub fn load_state(folder: &Path) -> Result<CompanyState, String> {
    let conn = open_db(folder)?;
    load_state_conn(&conn, folder)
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
            if tools.is_empty() {
                tools = ALL_TOOLS.iter().map(|t| t.to_string()).collect();
            }
            let signoff = vec!["Anything that leaves the company needs Teck's approval.".to_string()];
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
        load_state_conn(conn, folder)
    })
}

/* ------------------------------------------------------------------- jobs */

pub fn add_job_conn(conn: &Connection, title: &str, detail: &str, owner_id: i64) -> Result<Job, String> {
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
    let now = now_ms();
    conn.execute(
        "INSERT INTO jobs(title, detail, status, owner_id, created_at, updated_at) VALUES (?1, ?2, 'open', ?3, ?4, ?4)",
        params![title, detail.trim(), owner_id, now],
    )
    .map_err(|e| format!("Could not add the job: {e}"))?;
    let id = conn.last_insert_rowid();
    get_job(conn, id)?.ok_or_else(|| "The new job could not be read back.".to_string())
}

pub fn assign_job_conn(conn: &Connection, job_id: i64, owner_id: i64) -> Result<Job, String> {
    if get_job(conn, job_id)?.is_none() {
        return Err(format!("Job {job_id} does not exist."));
    }
    if get_hand(conn, owner_id)?.is_none() {
        return Err("A job needs one hand owner.".to_string());
    }
    conn.execute(
        "UPDATE jobs SET owner_id = ?1, updated_at = ?2 WHERE id = ?3",
        params![owner_id, now_ms(), job_id],
    )
    .map_err(|e| format!("Could not assign the job: {e}"))?;
    get_job(conn, job_id)?.ok_or_else(|| "The job could not be read back.".to_string())
}

pub fn move_job_conn(conn: &Connection, job_id: i64, status: &str) -> Result<Job, String> {
    move_job_with_detail_conn(conn, job_id, status, None)
}

/// Move a job and, when given, write the deliverable into the job's detail.
pub fn move_job_with_detail_conn(conn: &Connection, job_id: i64, status: &str, detail: Option<&str>) -> Result<Job, String> {
    if !JOB_STATUSES.contains(&status) {
        return Err(format!("Unknown job status: {status}"));
    }
    if get_job(conn, job_id)?.is_none() {
        return Err(format!("Job {job_id} does not exist."));
    }
    let clean_detail = detail.map(|d| d.trim()).filter(|d| !d.is_empty());
    if let Some(text) = clean_detail {
        if text.chars().count() > 4000 {
            return Err("Keep the job deliverable under 4000 characters.".to_string());
        }
    }
    let now = now_ms();
    match clean_detail {
        Some(text) => conn.execute(
            "UPDATE jobs SET status = ?1, detail = ?2, updated_at = ?3 WHERE id = ?4",
            params![status, text, now, job_id],
        ),
        None => conn.execute(
            "UPDATE jobs SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![status, now, job_id],
        ),
    }
    .map_err(|e| format!("Could not move the job: {e}"))?;
    get_job(conn, job_id)?.ok_or_else(|| "The job could not be read back.".to_string())
}

/* -------------------------------------------------------------- approvals */

fn log_approval_conn(
    conn: &Connection,
    actor: &str,
    action: &str,
    approval_id: Option<i64>,
    detail: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO approval_log(at, actor, action, approval_id, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![now_ms(), actor, action, approval_id, detail],
    )
    .map_err(|e| format!("Could not write the sign-off log: {e}"))?;
    Ok(())
}

/// Public wrapper so the hire module can write to the same sign-off log.
pub fn log_approval_action(
    conn: &Connection,
    actor: &str,
    action: &str,
    approval_id: Option<i64>,
    detail: &str,
) -> Result<(), String> {
    log_approval_conn(conn, actor, action, approval_id, detail)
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
    let recipient = recipient.map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
    let now = now_ms();
    conn.execute(
        "INSERT INTO approvals(hand_id, hand_name, kind, title, recipient, content, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7)",
        params![hand_id, hand_name, kind, title, recipient, content, now],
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
        &format!("Asked Teck to sign off {kind} \"{title}\"{target}"),
    )?;
    get_approval(conn, id)?.ok_or_else(|| "The approval could not be read back.".to_string())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Decision {
    Approve,
    Edit,
    Discard,
}

/// Approve, edit or discard a pending approval. Every decision is written to the log.
/// Editing keeps the card pending so Teck can approve the new text.
pub fn decide_approval_conn(
    conn: &Connection,
    id: i64,
    decision: Decision,
    new_content: Option<&str>,
    actor: &str,
) -> Result<Approval, String> {
    let current = get_approval(conn, id)?.ok_or_else(|| format!("Approval {id} does not exist."))?;
    match decision {
        Decision::Approve => {
            if current.status != "pending" {
                return Err(format!("This approval is already {}.", current.status));
            }
            let now = now_ms();
            conn.execute(
                "UPDATE approvals SET status = 'approved', decided_at = ?1, decided_by = ?2 WHERE id = ?3",
                params![now, actor, id],
            )
            .map_err(|e| format!("Could not approve: {e}"))?;
            let target = current
                .recipient
                .as_ref()
                .map(|r| format!(" to {r}"))
                .unwrap_or_default();
            // A hire card creates the hand for real, through the same path as Hire.
            if current.kind == "hire" {
                crate::hire::on_hire_approved(conn, &current, actor)?;
            }
            log_approval_conn(
                conn,
                actor,
                "approved",
                Some(id),
                &format!("Approved {} \"{}\"{} for {}", current.kind, current.title, target, current.hand_name),
            )?;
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
            conn.execute("UPDATE approvals SET content = ?1 WHERE id = ?2", params![text, id])
                .map_err(|e| format!("Could not save the edit: {e}"))?;
            log_approval_conn(
                conn,
                actor,
                "edited",
                Some(id),
                &format!("Edited {} \"{}\" for {}", current.kind, current.title, current.hand_name),
            )?;
        }
        Decision::Discard => {
            if current.status != "pending" {
                return Err(format!("This approval is already {}.", current.status));
            }
            let now = now_ms();
            conn.execute(
                "UPDATE approvals SET status = 'discarded', decided_at = ?1, decided_by = ?2 WHERE id = ?3",
                params![now, actor, id],
            )
            .map_err(|e| format!("Could not discard: {e}"))?;
            log_approval_conn(
                conn,
                actor,
                "discarded",
                Some(id),
                &format!("Discarded {} \"{}\" from {}", current.kind, current.title, current.hand_name),
            )?;
        }
    }
    get_approval(conn, id)?.ok_or_else(|| "The approval could not be read back.".to_string())
}

/* ------------------------------------------------------- handbook, incidents */

pub fn add_rule_conn(conn: &Connection, text: &str, source: &str) -> Result<Rule, String> {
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
    })
}

/* --------------------------------------------------------------- settings */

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
    with_conn(folder, |conn| {
        hire_hand_conn(conn, name, position, model)?;
        load_state_conn(conn, folder)
    })
}

pub fn add_job(folder: &Path, title: &str, detail: &str, owner_id: i64) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        add_job_conn(conn, title, detail, owner_id)?;
        load_state_conn(conn, folder)
    })
}

pub fn move_job(folder: &Path, job_id: i64, status: &str) -> Result<CompanyState, String> {
    with_conn(folder, |conn| {
        move_job_conn(conn, job_id, status)?;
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

/// True when the hand's record allows the tool.
pub fn hand_allows_tool(hand: &Hand, tool: &str) -> bool {
    hand.tools.iter().any(|t| t == tool) && ALL_TOOLS.contains(&tool)
}
