/*! v0.1.6 checks: starter companies create real hands, channels and open jobs;
    start empty creates nothing; adding into an existing company keeps records
    and renames a clashing hand; created data survives reload and restart. */

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use roster_core::chat::system_prompt;
use roster_core::positions::find_position;
use roster_core::*;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v016-{label}-{}-{}-{}",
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

fn all_starter_text(starter: &StarterCompany) -> Vec<String> {
    let mut out = vec![starter.name.clone(), starter.line.clone()];
    for hand in &starter.hands {
        out.push(hand.name.clone());
        out.push(hand.title.clone());
        out.push(hand.dept.clone());
        out.push(hand.signoff.clone());
        out.extend(hand.duties.iter().cloned());
    }
    for channel in &starter.channels {
        out.push(channel.clone());
    }
    for job in &starter.jobs {
        out.push(job.title.clone());
        out.push(job.detail.clone());
    }
    out
}

#[test]
fn starter_catalog_has_three_plain_companies() {
    let starters = starter_catalog();
    let ids: Vec<String> = starters.iter().map(|s| s.id.clone()).collect();
    assert_eq!(ids, vec!["studio", "shop", "agency"]);
    let names: Vec<String> = starters.iter().map(|s| s.name.clone()).collect();
    assert_eq!(names, vec!["Studio", "Shop", "Agency"]);

    for starter in &starters {
        assert!(!starter.line.trim().is_empty(), "{} needs a one-line company description", starter.name);
        assert!(!starter.line.contains('\n'), "{} company line must be one line", starter.name);
        assert!(
            (3..=5).contains(&starter.jobs.len()),
            "{} must have 3 to 5 real open jobs, got {}",
            starter.name,
            starter.jobs.len()
        );
        assert_eq!(starter.hands.len(), starter.jobs.len(), "{} gives each hand a first job", starter.name);
        assert!(!starter.channels.is_empty(), "{} needs channels", starter.name);

        for hand in &starter.hands {
            assert!(!hand.name.trim().is_empty(), "{} has a hand with no name", starter.name);
            assert!(!hand.title.trim().is_empty(), "{} hand {} has no role", starter.name, hand.name);
            assert!(!hand.duties.is_empty(), "{} hand {} has no duties", starter.name, hand.name);
            assert!(!hand.signoff.trim().is_empty(), "{} hand {} has no sign-off rule", starter.name, hand.name);
            assert!(
                starter.jobs.iter().any(|job| job.owner == hand.name),
                "{} hand {} has no first job on the card",
                starter.name,
                hand.name
            );
            assert!(matches!(hand.tone.as_str(), "brown" | "orange" | "red" | "green" | "blue" | "purple" | "pink"));
            assert!(find_position(&hand.position).is_some(), "{} hand {} uses a real position id", starter.name, hand.name);
        }

        for job in &starter.jobs {
            assert!(!job.title.trim().is_empty(), "{} has an untitled job", starter.name);
            assert!(!job.detail.trim().is_empty(), "{} job {} has no detail", starter.name, job.title);
            assert!(
                starter.hands.iter().any(|hand| hand.name == job.owner),
                "{} job {} is owned by a missing hand",
                starter.name,
                job.title
            );
        }

        // Plain company writing: no marketing punctuation, no placeholders, no emoji.
        for text in all_starter_text(starter) {
            assert!(!text.contains('!'), "{} text must not use exclamation marks: {text}", starter.name);
            assert!(!text.to_lowercase().contains("tbd"), "{} text has a placeholder: {text}", starter.name);
            assert!(!text.to_lowercase().contains("lorem"), "{} text has placeholder words: {text}", starter.name);
            assert!(!text.to_lowercase().contains("placeholder"), "{} text mentions placeholder: {text}", starter.name);
            assert!(text.is_ascii(), "{} text must be plain ASCII with no emoji: {text}", starter.name);
        }
    }
}

#[test]
fn each_starter_creates_expected_hands_channels_and_jobs() {
    for starter in starter_catalog() {
        let dir = temp_dir(&format!("create-{}", starter.id));
        let state = create_company_with_starter(
            &dir,
            &format!("Northstar {}", starter.name),
            "A real company for the starter test.",
            "Admin work.",
            "Alex Rivera",
            Some(&starter.id),
        )
        .unwrap_or_else(|err| panic!("{} starter must create: {err}", starter.name));

        assert_eq!(state.hands.len(), starter.hands.len(), "{} hand count", starter.name);
        for template in &starter.hands {
            let hand = state
                .hands
                .iter()
                .find(|hand| hand.name == template.name)
                .unwrap_or_else(|| panic!("{} starter is missing hand {}", starter.name, template.name));
            assert_eq!(hand.position, template.position, "{} {} position", starter.name, template.name);
            assert_eq!(hand.title, template.title, "{} {} role", starter.name, template.name);
            assert_eq!(hand.dept, template.dept, "{} {} dept", starter.name, template.name);
            assert_eq!(hand.tone, template.tone, "{} {} tone", starter.name, template.name);
            assert_eq!(hand.duties, template.duties, "{} {} duties", starter.name, template.name);
            assert_eq!(hand.signoff, vec![template.signoff.clone()], "{} {} sign-off rule", starter.name, template.name);
        }

        let channel_names: Vec<&str> = state.channels.iter().map(|c| c.name.as_str()).collect();
        assert!(channel_names.contains(&"general"), "{} keeps # general", starter.name);
        for name in &starter.channels {
            assert!(
                channel_names.iter().filter(|existing| existing.eq_ignore_ascii_case(name)).count() == 1,
                "{} starter creates channel # {} exactly once",
                starter.name,
                name
            );
        }
        let direct_count = state.channels.iter().filter(|c| c.kind == "direct").count();
        assert_eq!(direct_count, starter.hands.len(), "{} gives every hand a direct chat", starter.name);

        assert_eq!(state.jobs.len(), starter.jobs.len(), "{} job count", starter.name);
        for template in &starter.jobs {
            let job = state
                .jobs
                .iter()
                .find(|job| job.title == template.title)
                .unwrap_or_else(|| panic!("{} starter is missing job {}", starter.name, template.title));
            assert_eq!(job.status, "open", "{} job {} is open", starter.name, template.title);
            assert_eq!(job.owner_name, template.owner, "{} job {} has the right owner", starter.name, template.title);
            assert_eq!(job.detail, template.detail, "{} job {} has its plain detail", starter.name, template.title);
            assert!(!job.archived, "{} job {} is live", starter.name, template.title);
            let owner = state.hands.iter().find(|hand| hand.id == job.owner_id).expect("job owner exists");
            assert_eq!(owner.name, template.owner, "{} job {} points at its owner record", starter.name, template.title);
        }
    }
}

#[test]
fn start_empty_creates_no_hands_channels_or_jobs() {
    let dir = temp_dir("empty");
    let state = create_company_with_starter(
        &dir,
        "Empty Studio",
        "We design brands for small shops.",
        "Chasing invoices.",
        "Alex Rivera",
        None,
    )
    .unwrap();
    assert!(state.hands.is_empty(), "start empty creates no hands");
    assert!(state.jobs.is_empty(), "start empty creates no jobs");
    let channels: Vec<&str> = state.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(channels, vec!["general"], "start empty creates only # general");

    // An empty starter id behaves the same as choosing Start empty.
    let dir2 = temp_dir("empty-string");
    let state2 = create_company_with_starter(
        &dir2,
        "Empty Two",
        "We make things.",
        "Paperwork.",
        "",
        Some("  "),
    )
    .unwrap();
    assert!(state2.hands.is_empty());
    assert!(state2.jobs.is_empty());
    assert_eq!(state2.channels.len(), 1);
}

#[test]
fn adding_into_existing_company_keeps_everything_and_renames_a_clash() {
    let dir = temp_dir("existing");
    create_company_with_owner(
        &dir,
        "Existing Co",
        "We fix bikes.",
        "Stock counts and invoices.",
        "Alex Rivera",
    )
    .unwrap();
    let state = hire_hand(&dir, "Maya Chen", "marketing", "").unwrap();
    let original_hand_id = state.hands[0].id;
    let state = add_job(&dir, "Existing repair queue", "Keep the repair queue current.", original_hand_id).unwrap();
    let original_job_id = state.jobs[0].id;
    let state = add_channel(&dir, "studio").unwrap();
    let original_channel_id = state.channels.iter().find(|c| c.name == "studio").unwrap().id.clone();
    let original_audit = state.audit.len();

    let result = apply_starter_company(&dir, "studio").unwrap();
    let state = result.state;

    assert_eq!(result.added_hands, 4);
    assert_eq!(result.added_jobs, 4);
    assert_eq!(result.added_channels, 1, "studio exists, so only clients is new");
    assert_eq!(result.renamed, vec!["Maya Chen -> Maya Chen 2".to_string()]);
    assert!(!result.message.contains('\n'), "the rename note must be one line: {}", result.message);
    assert!(result.message.contains("Maya Chen -> Maya Chen 2"), "message says the new name: {}", result.message);
    assert!(result.message.contains("Added Studio: 4 hands, 1 channel and 4 open jobs."), "message counts real records: {}", result.message);

    // Every existing record is still there.
    let original_hand = state.hands.iter().find(|h| h.id == original_hand_id).expect("original hand kept");
    assert_eq!(original_hand.name, "Maya Chen");
    assert_eq!(original_hand.title, "Marketing");
    let original_job = state.jobs.iter().find(|j| j.id == original_job_id).expect("original job kept");
    assert_eq!(original_job.title, "Existing repair queue");
    assert_eq!(original_job.owner_id, original_hand_id);
    assert!(state.channels.iter().any(|c| c.id == original_channel_id && c.name == "studio"), "original channel kept");
    assert!(state.channels.iter().filter(|c| c.name == "studio").count() == 1, "no duplicate studio channel");

    // The clash got a different name, and the new job points at the renamed hand.
    assert_eq!(state.hands.len(), 5);
    let renamed = state.hands.iter().find(|h| h.name == "Maya Chen 2").expect("renamed hand exists");
    assert_eq!(renamed.title, "Studio Manager");
    assert_eq!(renamed.signoff, vec!["Any quote or message to a client needs the owner's approval.".to_string()]);
    let job = state
        .jobs
        .iter()
        .find(|j| j.title == "Sort this week's client briefs")
        .expect("starter job added");
    assert_eq!(job.owner_id, renamed.id);
    assert_eq!(job.owner_name, "Maya Chen 2");
    assert_eq!(state.jobs.len(), 5);

    // Existing mutating records were untouched; the audit trail only grew.
    assert!(state.audit.len() > original_audit);
    assert!(state.rules.len() >= 5, "handbook rules stay");
}

#[test]
fn starter_company_survives_reload_and_restart() {
    let dir = temp_dir("reload");
    let created = create_company_with_starter(
        &dir,
        "Shop Test",
        "We sell mugs and ship orders.",
        "Stock counts and customer email.",
        "Alex Rivera",
        Some("shop"),
    )
    .unwrap();
    let hand_names: Vec<String> = created.hands.iter().map(|h| h.name.clone()).collect();
    let job_titles: Vec<String> = created.jobs.iter().map(|j| j.title.clone()).collect();
    let channel_names: Vec<String> = created.channels.iter().map(|c| c.name.clone()).collect();
    assert_eq!(hand_names.len(), 4);
    assert_eq!(job_titles.len(), 4);

    // A fresh database open and load is what happens after a service restart.
    check_database(&dir).unwrap();
    let reloaded = load_state(&dir).unwrap();
    assert_eq!(reloaded.company.name, "Shop Test");
    assert_eq!(reloaded.hands.iter().map(|h| h.name.clone()).collect::<Vec<_>>(), hand_names);
    assert_eq!(reloaded.jobs.iter().map(|j| j.title.clone()).collect::<Vec<_>>(), job_titles);
    assert_eq!(reloaded.channels.iter().map(|c| c.name.clone()).collect::<Vec<_>>(), channel_names);
    assert!(reloaded.jobs.iter().all(|j| j.status == "open"));
    assert_eq!(reloaded.hands[0].signoff, vec!["Any change to an order or refund needs the owner's approval.".to_string()]);

    // Opening the connection again (a second process would do the same) keeps the records.
    let conn = open_db(&dir).unwrap();
    let hands_again = list_hands(&conn).unwrap();
    assert_eq!(hands_again.len(), 4);
    let jobs_again = list_jobs(&conn).unwrap();
    assert_eq!(jobs_again.len(), 4);
}

#[test]
fn starter_jobs_are_the_hands_own_work_in_the_first_prompt() {
    let dir = temp_dir("prompt");
    let state = create_company_with_starter(
        &dir,
        "Studio Test",
        "We design brands for small shops.",
        "Chasing quotes.",
        "Alex Rivera",
        Some("studio"),
    )
    .unwrap();
    let jon = state.hands.iter().find(|h| h.name == "Jon Bell").expect("designer hand exists");
    let prompt = system_prompt(&dir, jon, &format!("hand-{}", jon.id), &state.hands, false);
    assert!(prompt.contains("Sketch three logo options for the bakery"), "the hand sees its first job");
    assert!(prompt.contains("you: Sketch three logo options for the bakery"), "the prompt marks the job as its own");
    let job_id = state.jobs.iter().find(|j| j.title == "Sketch three logo options for the bakery").unwrap().id;
    assert!(prompt.contains(&format!("Your jobs now: #{job_id}.")), "the prompt turns own jobs into work");
    assert!(prompt.contains("Take the next step and report briefly."));
    assert!(prompt.contains("No design goes to a client before the owner approves the final files."), "sign-off rule is in the prompt");
}
