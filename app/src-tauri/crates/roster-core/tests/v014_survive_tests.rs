use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use roster_core::backup::read_zip;
use roster_core::records::save_contact_conn;
use roster_core::*;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v014-survive-{label}-{}-{}-{}",
        std::process::id(),
        n,
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn new_company(root: &Path) -> PathBuf {
    let dir = root.join("company");
    create_company(&dir, "Acme Studio", "We design brands for small shops.", "Invoices and follow-ups").unwrap();
    dir
}

fn settings(key: &str, model: &str) -> SettingsInput {
    SettingsInput {
        base_url: "https://models.example.test/v1".to_string(),
        model: model.to_string(),
        api_key: key.to_string(),
        spend_cap_usd: 7.5,
        price_in_per_mtok: 1.25,
        price_out_per_mtok: 2.5,
    }
}

#[test]
fn backup_zip_holds_database_hands_files_and_records() {
    let root = temp_dir("contents");
    let company = new_company(&root);
    save_settings(&company, &settings("sk-backup-key", "house-model")).unwrap();
    let state = hire_hand(&company, "Mara", "sales", "").unwrap();
    let hand = &state.hands[0];
    let state = machines::ensure_machine(&company, hand.id, "Owner").unwrap();
    let machine_path = PathBuf::from(&state.machines[0].path);
    fs::create_dir_all(machine_path.join("notes")).unwrap();
    fs::write(machine_path.join("notes/plan.txt"), b"from the hand folder").unwrap();
    add_job(&company, "Quote for Acme", "Send the quote", hand.id).unwrap();
    add_channel(&company, "backup-room").unwrap();
    let conn = open_db(&company).unwrap();
    save_contact_conn(
        &conn,
        "Owner",
        Some(hand.id),
        None,
        Some("Ada Client"),
        Some("Acme"),
        Some("ada@example.test"),
        Some(""),
        Some(""),
        Some(""),
        Some("A real record"),
    )
    .unwrap();
    drop(conn);

    let destination = root.join("chosen").join("roster-backup-2026-12-25.zip");
    let result = backup_company(&company, &destination).unwrap();
    assert_eq!(result.path, destination.to_string_lossy());
    assert!(!result.changed_during_copy);
    assert!(destination.is_file());

    let entries = read_zip(&destination).unwrap();
    let names: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
    assert!(names.iter().any(|name| name == "roster.db"));
    assert!(names.iter().any(|name| name == "hands/"));
    assert!(names.iter().any(|name| name.ends_with("/notes/plan.txt")));
    let hand_file = entries
        .iter()
        .find(|entry| entry.name.ends_with("/notes/plan.txt"))
        .unwrap();
    assert_eq!(hand_file.data, b"from the hand folder");

    let db_entry = entries.iter().find(|entry| entry.name == "roster.db").unwrap();
    assert!(db_entry.data.starts_with(b"SQLite format 3\0"));
    let db_copy = root.join("check-db.sqlite");
    fs::write(&db_copy, &db_entry.data).unwrap();
    let conn = rusqlite::Connection::open(&db_copy).unwrap();
    let contact: String = conn
        .query_row("SELECT name FROM sales_contacts LIMIT 1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(contact, "Ada Client");
    let job: String = conn
        .query_row("SELECT title FROM jobs LIMIT 1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(job, "Quote for Acme");
    let channel: String = conn
        .query_row("SELECT name FROM channels WHERE name = 'backup-room'", [], |row| row.get(0))
        .unwrap();
    assert_eq!(channel, "backup-room");
}

#[test]
fn restore_replaces_company_and_keeps_model_key() {
    let root = temp_dir("restore");
    let company = new_company(&root);
    save_settings(&company, &settings("sk-old-key", "backup-model")).unwrap();
    let state = hire_hand(&company, "Mara", "sales", "").unwrap();
    let hand_id = state.hands[0].id;
    let state = machines::ensure_machine(&company, hand_id, "Owner").unwrap();
    let machine_path = PathBuf::from(&state.machines[0].path);
    fs::create_dir_all(&machine_path).unwrap();
    fs::write(machine_path.join("hello.txt"), b"from backup").unwrap();
    add_job(&company, "Backup job", "Keep this job", hand_id).unwrap();
    add_channel(&company, "backup-room").unwrap();
    let conn = open_db(&company).unwrap();
    insert_message(&conn, "backup-room", "user", "Owner", None, "Hello from backup").unwrap();
    save_contact_conn(
        &conn,
        "Owner",
        Some(hand_id),
        None,
        Some("Backup Client"),
        Some("Acme"),
        Some(""),
        Some(""),
        Some(""),
        Some(""),
        Some(""),
    )
    .unwrap();
    drop(conn);

    let backup = root.join("saved-backup.zip");
    let saved = backup_company(&company, &backup).unwrap();
    assert!(!saved.changed_during_copy);

    // Change the company after the backup: new key, new model, new hand, new
    // job, new channel, new message, and a changed hand file.
    save_settings(&company, &settings("sk-current-key", "current-model")).unwrap();
    hire_hand(&company, "Nova", "support", "").unwrap();
    let state = load_state(&company).unwrap();
    add_job(&company, "New job", "Should go away", state.hands.iter().find(|h| h.name == "Nova").unwrap().id).unwrap();
    add_channel(&company, "after-room").unwrap();
    let conn = open_db(&company).unwrap();
    insert_message(&conn, "after-room", "user", "Owner", None, "Message after backup").unwrap();
    drop(conn);
    fs::write(machine_path.join("hello.txt"), b"changed after backup").unwrap();

    let restored = restore_company_backup(&company, &backup).unwrap();

    let settings_now = load_settings(&open_db(&company).unwrap()).unwrap();
    assert_eq!(settings_now.api_key, "sk-current-key");
    assert_eq!(restored.state.settings.api_key, "sk-current-key");
    assert_eq!(settings_now.model, "backup-model");

    let hand_names: Vec<String> = restored.state.hands.iter().map(|h| h.name.clone()).collect();
    assert_eq!(hand_names, vec!["Mara".to_string()]);
    let job_titles: Vec<String> = restored.state.jobs.iter().map(|j| j.title.clone()).collect();
    assert_eq!(job_titles, vec!["Backup job".to_string()]);
    assert!(restored.state.channels.iter().any(|c| c.name == "backup-room"));
    assert!(!restored.state.channels.iter().any(|c| c.name == "after-room"));
    assert!(restored.state.messages.iter().any(|m| m.content == "Hello from backup"));
    assert!(!restored.state.messages.iter().any(|m| m.content == "Message after backup"));
    let contacts: Vec<String> = restored
        .state
        .sales
        .contacts
        .iter()
        .map(|contact| contact.name.clone())
        .collect();
    assert!(contacts.contains(&"Backup Client".to_string()));
    assert_eq!(fs::read(machine_path.join("hello.txt")).unwrap(), b"from backup");

    let safety = PathBuf::from(&restored.safety_backup_path);
    assert!(safety.is_file());
    assert_eq!(safety.parent(), company.parent());
    let safety_names: Vec<String> = read_zip(&safety).unwrap().into_iter().map(|entry| entry.name).collect();
    assert!(safety_names.iter().any(|name| name == "roster.db"));
    assert!(safety_names.iter().any(|name| name == "hands/"));
}

#[test]
fn restore_refuses_bad_and_unrelated_zips_without_changing_anything() {
    let root = temp_dir("refuse");
    let company = new_company(&root);
    save_settings(&company, &settings("sk-stay-key", "house-model")).unwrap();
    let state = hire_hand(&company, "Mara", "sales", "").unwrap();
    let hand_id = state.hands[0].id;
    let state = machines::ensure_machine(&company, hand_id, "Owner").unwrap();
    let machine_path = PathBuf::from(&state.machines[0].path);
    fs::write(machine_path.join("keep.txt"), b"unchanged").unwrap();
    add_job(&company, "Stay job", "Still here", hand_id).unwrap();

    let before = load_state(&company).unwrap();
    let before_key = load_settings(&open_db(&company).unwrap()).unwrap().api_key;
    let parent_entries_before: Vec<String> = fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();

    let bad_zip = root.join("bad.zip");
    fs::write(&bad_zip, b"this is not a zip file").unwrap();
    let error = restore_company_backup(&company, &bad_zip).unwrap_err();
    assert_eq!(error.lines().count(), 1);
    assert!(error.contains("not a Roster backup"));

    let empty_db = root.join("other.sqlite");
    {
        let conn = rusqlite::Connection::open(&empty_db).unwrap();
        conn.execute("CREATE TABLE other(id INTEGER PRIMARY KEY, note TEXT)", []).unwrap();
        conn.execute("INSERT INTO other(note) VALUES ('not roster')", []).unwrap();
    }
    let unrelated_zip = root.join("unrelated.zip");
    let empty_hands = root.join("no-hands");
    backup::create_backup_zip(&empty_db, &empty_hands, &unrelated_zip).unwrap();
    let error = restore_company_backup(&company, &unrelated_zip).unwrap_err();
    assert_eq!(error.lines().count(), 1);
    assert!(error.contains("not a Roster backup"));

    let after = load_state(&company).unwrap();
    assert_eq!(after.company.name, before.company.name);
    assert_eq!(after.hands.len(), before.hands.len());
    assert_eq!(after.jobs.len(), before.jobs.len());
    assert_eq!(after.messages.len(), before.messages.len());
    assert_eq!(load_settings(&open_db(&company).unwrap()).unwrap().api_key, before_key);
    assert_eq!(fs::read(machine_path.join("keep.txt")).unwrap(), b"unchanged");
    let parent_entries_after: Vec<String> = fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert!(!parent_entries_after.iter().any(|name| name.starts_with("roster-safety-")));
    assert!(parent_entries_before.contains(&"company".to_string()));
}
