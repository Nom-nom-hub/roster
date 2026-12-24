//! Schedules: read a rule written in plain words ("every Monday at 8",
//! "every weekday at 17:30", "every 6 hours"), work out the next run, and
//! store schedules and their run state in the company database.

use std::fmt::Display;

use chrono::{DateTime, Datelike, Duration as ChronoDuration, Local, LocalResult, NaiveTime, TimeZone};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::Schedule;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ScheduleRule {
    /// Every week on one weekday (0 = Monday … 6 = Sunday) at `minute` past midnight.
    Weekly { weekday: u8, minute: u32 },
    /// Monday to Friday at `minute` past midnight.
    Weekdays { minute: u32 },
    /// Every day at `minute` past midnight.
    Daily { minute: u32 },
    /// Every `minutes` minutes.
    Interval { minutes: i64 },
}

fn parse_weekday(word: &str) -> Option<u8> {
    match word {
        "monday" | "mon" => Some(0),
        "tuesday" | "tue" | "tues" => Some(1),
        "wednesday" | "wed" => Some(2),
        "thursday" | "thu" | "thur" | "thurs" => Some(3),
        "friday" | "fri" => Some(4),
        "saturday" | "sat" => Some(5),
        "sunday" | "sun" => Some(6),
        _ => None,
    }
}

pub fn weekday_name(weekday: u8) -> &'static str {
    match weekday {
        0 => "Monday",
        1 => "Tuesday",
        2 => "Wednesday",
        3 => "Thursday",
        4 => "Friday",
        5 => "Saturday",
        _ => "Sunday",
    }
}

/// "8", "08:00", "8:30", "17:30", "8am", "8:30 pm", "noon", "midnight".
pub fn parse_time(text: &str) -> Result<u32, String> {
    let raw = text.trim().to_lowercase().replace(' ', "");
    if raw.is_empty() {
        return Err("Add a time, for example 8 or 17:30.".to_string());
    }
    if raw == "noon" {
        return Ok(12 * 60);
    }
    if raw == "midnight" {
        return Ok(0);
    }
    let (body, ampm) = if let Some(rest) = raw.strip_suffix("am") {
        (rest, Some(false))
    } else if let Some(rest) = raw.strip_suffix("pm") {
        (rest, Some(true))
    } else {
        (raw.as_str(), None)
    };
    let (hour_text, minute_text) = match body.split_once(':') {
        Some((h, m)) => (h, m),
        None => (body, "0"),
    };
    let mut hour: u32 = hour_text.parse().map_err(|_| format!("\"{text}\" is not a time. Use 8, 08:30 or 17:30."))?;
    let minute: u32 = minute_text.parse().map_err(|_| format!("\"{text}\" is not a time. Use 8, 08:30 or 17:30."))?;
    if minute > 59 {
        return Err(format!("\"{text}\" has minutes above 59."));
    }
    match ampm {
        Some(true) => {
            if hour < 1 || hour > 12 {
                return Err(format!("\"{text}\" is not a valid am/pm time."));
            }
            if hour != 12 {
                hour += 12;
            }
        }
        Some(false) => {
            if hour < 1 || hour > 12 {
                return Err(format!("\"{text}\" is not a valid am/pm time."));
            }
            if hour == 12 {
                hour = 0;
            }
        }
        None => {}
    }
    if hour > 23 {
        return Err(format!("\"{text}\" has hours above 23."));
    }
    Ok(hour * 60 + minute)
}

fn parse_count(word: &str, unit: &str) -> Result<i64, String> {
    word.parse::<i64>()
        .map_err(|_| format!("\"{word}\" is not a number of {unit}."))
        .and_then(|n| {
            if n <= 0 {
                Err(format!("Say how many {unit}, as a number above zero."))
            } else {
                Ok(n)
            }
        })
}

/// Read a schedule rule written in plain words.
pub fn parse_rule(text: &str) -> Result<ScheduleRule, String> {
    let cleaned: String = text
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let Some(rest) = cleaned.strip_prefix("every ") else {
        return Err(format!(
            "Could not read \"{}\". Try \"every Monday at 8\", \"every weekday at 17:30\" or \"every 6 hours\".",
            text.trim()
        ));
    };
    let rest = rest.trim();
    let (schedule_part, time_part) = match rest.split_once(" at ") {
        Some((a, b)) => (a.trim(), Some(b.trim())),
        None => (rest, None),
    };
    let words: Vec<&str> = schedule_part.split_whitespace().collect();
    if words.is_empty() {
        return Err("Say when the schedule runs, for example \"every weekday at 9\".".to_string());
    }
    // "every 6 hours" / "every 30 minutes"
    if words[0].parse::<i64>().is_ok() {
        let unit = words.get(1).copied().unwrap_or("");
        let minutes = match unit {
            "hour" | "hours" | "hr" | "hrs" => parse_count(words[0], "hours")? * 60,
            "minute" | "minutes" | "min" | "mins" => parse_count(words[0], "minutes")?,
            _ => {
                return Err(format!(
                    "\"{}\" needs a unit: hours or minutes. For example \"every 6 hours\".",
                    schedule_part
                ))
            }
        };
        return Ok(ScheduleRule::Interval { minutes });
    }
    if let Some(weekday) = words.first().and_then(|w| parse_weekday(w)) {
        if words.len() > 1 {
            return Err(format!("Could not read \"{}\". Try \"every Monday at 8\".", text.trim()));
        }
        let minute = parse_time(time_part.ok_or_else(|| "Add a time after \"at\", for example \"every Monday at 8\".".to_string())?)?;
        return Ok(ScheduleRule::Weekly { weekday, minute });
    }
    match words.as_slice() {
        ["weekday"] | ["weekdays"] => {
            let minute = parse_time(time_part.ok_or_else(|| "Add a time after \"at\", for example \"every weekday at 17:30\".".to_string())?)?;
            Ok(ScheduleRule::Weekdays { minute })
        }
        ["day"] | ["day,"] => {
            let minute = parse_time(time_part.ok_or_else(|| "Add a time after \"at\", for example \"every day at 9\".".to_string())?)?;
            Ok(ScheduleRule::Daily { minute })
        }
        _ => Err(format!(
            "Could not read \"{}\". Try \"every Monday at 8\", \"every weekday at 17:30\" or \"every 6 hours\".",
            text.trim()
        )),
    }
}

fn clock(minute: u32) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// Plain-word description of a rule, used under each schedule.
pub fn describe_rule(rule: &ScheduleRule) -> String {
    match rule {
        ScheduleRule::Weekly { weekday, minute } => format!("Every {} at {}", weekday_name(*weekday), clock(*minute)),
        ScheduleRule::Weekdays { minute } => format!("Every weekday at {}", clock(*minute)),
        ScheduleRule::Daily { minute } => format!("Every day at {}", clock(*minute)),
        ScheduleRule::Interval { minutes } => {
            if minutes % 60 == 0 {
                let hours = minutes / 60;
                format!("Every {hours} hour{}", if hours == 1 { "" } else { "s" })
            } else {
                format!("Every {minutes} minutes")
            }
        }
    }
}

fn next_daily_from<Tz: TimeZone>(after: &DateTime<Tz>, minute: u32, day_ok: impl Fn(chrono::Weekday) -> bool) -> DateTime<Tz>
where
    Tz::Offset: Display,
{
    let tz = after.timezone();
    let time = NaiveTime::from_hms_opt(minute / 60, minute % 60, 0).unwrap_or_else(|| NaiveTime::from_hms_opt(9, 0, 0).unwrap());
    let mut date = after.date_naive();
    for _ in 0..=8 {
        if day_ok(date.weekday()) {
            let naive = date.and_time(time);
            match tz.from_local_datetime(&naive) {
                LocalResult::Single(candidate) => {
                    if candidate > *after {
                        return candidate;
                    }
                }
                LocalResult::Ambiguous(first, second) => {
                    let candidate = first.min(second);
                    if candidate > *after {
                        return candidate;
                    }
                }
                // The wall-clock time falls in a daylight-saving gap: run one hour later.
                LocalResult::None => {
                    let shifted = naive + ChronoDuration::hours(1);
                    if let Some(later) = tz.from_local_datetime(&shifted).earliest() {
                        if later > *after {
                            return later;
                        }
                    }
                }
            }
        }
        match date.succ_opt() {
            Some(next) => date = next,
            None => break,
        }
    }
    after.clone() + ChronoDuration::days(1)
}

/// The first run strictly after `after`.
pub fn next_run_after<Tz: TimeZone>(rule: &ScheduleRule, after: DateTime<Tz>) -> DateTime<Tz>
where
    Tz::Offset: Display,
{
    match rule {
        ScheduleRule::Interval { minutes } => after.clone() + ChronoDuration::minutes((*minutes).max(1)),
        ScheduleRule::Daily { minute } => next_daily_from(&after, *minute, |_| true),
        ScheduleRule::Weekdays { minute } => next_daily_from(&after, *minute, |d| d.num_days_from_monday() < 5),
        ScheduleRule::Weekly { weekday, minute } => next_daily_from(&after, *minute, |d| d.num_days_from_monday() == *weekday as u32),
    }
}

/// A run counts as late when it was due more than a minute ago (the app was
/// closed when it should have run).
pub const LATE_AFTER_MS: i64 = 60_000;

pub fn is_late(due_at: i64, now: i64) -> bool {
    now - due_at > LATE_AFTER_MS
}

pub fn next_run_ms(rule: &ScheduleRule, after_ms: i64) -> i64 {
    let after = Local.timestamp_millis_opt(after_ms).single().unwrap_or_else(Local::now);
    next_run_after(rule, after).timestamp_millis()
}

fn schedule_from_row(row: &Row<'_>) -> rusqlite::Result<Schedule> {
    let rule_text: String = row.get(5)?;
    let rule = serde_json::from_str::<ScheduleRule>(&rule_text).ok();
    let foo = row;
    Ok(Schedule {
        id: foo.get(0)?,
        playbook_id: foo.get(1)?,
        playbook_name: foo.get(2)?,
        hand_name: foo.get(3)?,
        rule_text: foo.get(4)?,
        rule_description: rule.as_ref().map(describe_rule).unwrap_or_default(),
        rule,
        next_run_at: foo.get(6)?,
        last_run_at: foo.get(7)?,
        last_status: foo.get(8)?,
        enabled: foo.get::<_, i64>(9)? != 0,
        created_at: foo.get(10)?,
    })
}

const SCHEDULE_SELECT: &str = "SELECT s.id, s.playbook_id, COALESCE(p.name, '(deleted playbook)'), COALESCE(s.hand_name, ''), s.rule_text, s.rule, s.next_run_at, s.last_run_at, s.last_status, s.enabled, s.created_at
     FROM schedules s LEFT JOIN playbooks p ON p.id = s.playbook_id";

pub fn list_schedules_conn(conn: &Connection) -> Result<Vec<Schedule>, String> {
    let mut stmt = conn
        .prepare(&format!("{SCHEDULE_SELECT} ORDER BY s.next_run_at ASC, s.id ASC"))
        .map_err(|e| format!("Could not read schedules: {e}"))?;
    let rows = stmt
        .query_map([], schedule_from_row)
        .map_err(|e| format!("Could not read schedules: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| format!("Could not read schedules: {e}"))
}

pub fn get_schedule_conn(conn: &Connection, id: i64) -> Result<Option<Schedule>, String> {
    conn.query_row(&format!("{SCHEDULE_SELECT} WHERE s.id = ?1"), params![id], schedule_from_row)
        .optional()
        .map_err(|e| format!("Could not read the schedule: {e}"))
}

pub fn add_schedule_conn(
    conn: &Connection,
    playbook_id: i64,
    rule_text: &str,
    now: i64,
) -> Result<Schedule, String> {
    let exists: Option<i64> = conn
        .query_row("SELECT id FROM playbooks WHERE id = ?1", params![playbook_id], |r| r.get(0))
        .optional()
        .map_err(|e| format!("Could not read playbooks: {e}"))?;
    if exists.is_none() {
        return Err("Choose a playbook for this schedule first.".to_string());
    }
    let rule = parse_rule(rule_text)?;
    let rule_json = serde_json::to_string(&rule).map_err(|e| format!("Could not save the schedule rule: {e}"))?;
    let next = next_run_ms(&rule, now);
    let hand_name: String = conn
        .query_row("SELECT COALESCE(hand_name, '') FROM playbooks WHERE id = ?1", params![playbook_id], |r| r.get(0))
        .unwrap_or_default();
    conn.execute(
        "INSERT INTO schedules(playbook_id, hand_name, rule_text, rule, next_run_at, last_run_at, last_status, enabled, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, NULL, '', 1, ?6)",
        params![playbook_id, hand_name, rule_text.trim(), rule_json, next, now],
    )
    .map_err(|e| format!("Could not save the schedule: {e}"))?;
    let id = conn.last_insert_rowid();
    get_schedule_conn(conn, id)?.ok_or_else(|| "The schedule could not be read back.".to_string())
}

pub fn delete_schedule_conn(conn: &Connection, id: i64) -> Result<(), String> {
    let changed = conn
        .execute("DELETE FROM schedules WHERE id = ?1", params![id])
        .map_err(|e| format!("Could not delete the schedule: {e}"))?;
    if changed == 0 {
        return Err(format!("Schedule {id} does not exist."));
    }
    Ok(())
}

/// Turn a schedule on or off. Turning it on recalculates the next run from now.
pub fn set_schedule_enabled_conn(conn: &Connection, id: i64, enabled: bool, now: i64) -> Result<Schedule, String> {
    let current = get_schedule_conn(conn, id)?.ok_or_else(|| format!("Schedule {id} does not exist."))?;
    let next = if enabled {
        current.rule.as_ref().map(|r| next_run_ms(r, now)).unwrap_or(current.next_run_at)
    } else {
        current.next_run_at
    };
    conn.execute(
        "UPDATE schedules SET enabled = ?1, next_run_at = ?2 WHERE id = ?3",
        params![if enabled { 1 } else { 0 }, next, id],
    )
    .map_err(|e| format!("Could not update the schedule: {e}"))?;
    get_schedule_conn(conn, id)?.ok_or_else(|| "The schedule could not be read back.".to_string())
}

/// Schedules that are due at `now`. A due schedule is moved to its next run
/// straight away, so a missed run is caught up exactly once.
pub fn take_due_schedules_conn(conn: &Connection, now: i64) -> Result<Vec<(Schedule, bool)>, String> {
    let all = list_schedules_conn(conn)?;
    let mut due = Vec::new();
    for schedule in all {
        if !schedule.enabled || schedule.next_run_at > now {
            continue;
        }
        let late = is_late(schedule.next_run_at, now);
        let next = schedule.rule.as_ref().map(|r| next_run_ms(r, now)).unwrap_or(now + 86_400_000);
        conn.execute(
            "UPDATE schedules SET next_run_at = ?1, last_run_at = ?2 WHERE id = ?3",
            params![next, now, schedule.id],
        )
        .map_err(|e| format!("Could not update the schedule: {e}"))?;
        let updated = get_schedule_conn(conn, schedule.id)?.unwrap_or(schedule);
        due.push((updated, late));
    }
    Ok(due)
}

pub fn set_last_status_conn(conn: &Connection, id: i64, status: &str) -> Result<(), String> {
    conn.execute("UPDATE schedules SET last_status = ?1 WHERE id = ?2", params![status, id])
        .map_err(|e| format!("Could not update the schedule status: {e}"))?;
    Ok(())
}

/// Parse a rule given as plain text or already as a JSON object (from the UI).
pub fn rule_from_value(value: &Value) -> Result<ScheduleRule, String> {
    if let Some(text) = value.as_str() {
        return parse_rule(text);
    }
    serde_json::from_value::<ScheduleRule>(value.clone()).map_err(|_| "That schedule rule could not be read.".to_string())
}

/// Local time helpers for the UI: next run as a readable local date and time.
pub fn local_time_label(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms).single() {
        Some(dt) => dt.format("%a %-d %b, %H:%M").to_string(),
        None => String::new(),
    }
}
