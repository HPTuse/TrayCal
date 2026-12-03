//! Lightweight, zero-bloat RFC 5545 iCalendar (.ics) parser.
//! Supports VEVENT and VTODO items, folded lines, UTC/local/all-day timestamps,
//! and basic RRULE expansion (DAILY, WEEKLY, MONTHLY).

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};

#[derive(Debug, Clone)]
pub struct CalendarEvent {
    pub uid: String,
    pub summary: String,
    pub description: String,
    pub location: String,
    pub start: DateTime<Local>,
    pub end: Option<DateTime<Local>>,
    pub all_day: bool,
    pub is_todo: bool,
    pub feed_name: String,
    pub color: [u8; 3],
}

impl CalendarEvent {
    /// Stable local identifier for persisting task completion across restarts and iCal syncs.
    pub fn task_key(&self) -> String {
        format!("{}|{}|{}", self.feed_name, self.uid, self.start.timestamp())
    }
}

/// Unfolds RFC 5545 folded lines (CRLF/LF followed by a single space or tab).
fn unfold_lines(input: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw_line in input.replace("\r\n", "\n").lines() {
        if raw_line.starts_with(' ') || raw_line.starts_with('\t') {
            if let Some(last) = lines.last_mut() {
                last.push_str(&raw_line[1..]);
            }
        } else {
            lines.push(raw_line.to_string());
        }
    }
    lines
}

fn unescape_ics_text(text: &str) -> String {
    text.replace("\\n", "\n")
        .replace("\\N", "\n")
        .replace("\\,", ",")
        .replace("\\;", ";")
        .replace("\\\\", "\\")
}

/// Parses an iCal date/datetime value into `(DateTime<Local>, all_day)`.
fn parse_ics_datetime(value: &str, params: &str) -> Option<(DateTime<Local>, bool)> {
    let v = value.trim();
    let is_date_only = params.to_uppercase().contains("VALUE=DATE") || v.len() == 8;

    if is_date_only && v.len() >= 8 {
        let date = NaiveDate::parse_from_str(&v[..8], "%Y%m%d").ok()?;
        let ndt = date.and_hms_opt(0, 0, 0)?;
        let dt = Local.from_local_datetime(&ndt).earliest()?;
        return Some((dt, true));
    }

    if let Some(stripped) = v.strip_suffix('Z') {
        let ndt = NaiveDateTime::parse_from_str(stripped, "%Y%m%dT%H%M%S").ok()?;
        let utc_dt = DateTime::<Utc>::from_naive_utc_and_offset(ndt, Utc);
        return Some((utc_dt.with_timezone(&Local), false));
    }

    if let Ok(ndt) = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S") {
        let dt = Local.from_local_datetime(&ndt).earliest()?;
        return Some((dt, false));
    }

    None
}

fn expand_simple_rrule(base: &CalendarEvent, rrule: &str, horizon_end: DateTime<Local>) -> Vec<CalendarEvent> {
    let mut out = vec![base.clone()];
    let mut freq = "";
    let mut interval: i64 = 1;
    let mut count: Option<usize> = None;
    let mut until: Option<DateTime<Local>> = None;

    for part in rrule.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            match k.to_uppercase().as_str() {
                "FREQ" => freq = v,
                "INTERVAL" => interval = v.parse().unwrap_or(1).max(1),
                "COUNT" => count = v.parse().ok(),
                "UNTIL" => {
                    if let Some((dt, _)) = parse_ics_datetime(v, "") {
                        until = Some(dt);
                    }
                }
                _ => {}
            }
        }
    }

    let max_instances = count.unwrap_or(120).min(120);
    let duration = base.end.map(|e| e - base.start);
    let mut current_start = base.start;

    for _ in 1..max_instances {
        let next_start = match freq.to_uppercase().as_str() {
            "DAILY" => current_start + Duration::days(interval),
            "WEEKLY" => current_start + Duration::weeks(interval),
            "MONTHLY" => {
                let total_months = (current_start.year() * 12 + current_start.month0() as i32) + interval as i32;
                let ny = total_months.div_euclid(12);
                let nm = (total_months.rem_euclid(12) + 1) as u32;
                let day = current_start.day().min(days_in_month(ny, nm));
                let Some(nd) = NaiveDate::from_ymd_opt(ny, nm, day) else {
                    break;
                };
                let ndt = nd.and_time(current_start.time());
                match Local.from_local_datetime(&ndt).earliest() {
                    Some(dt) => dt,
                    None => break,
                }
            }
            _ => break,
        };

        if next_start > horizon_end {
            break;
        }
        if let Some(u) = until {
            if next_start > u {
                break;
            }
        }

        let mut instance = base.clone();
        instance.start = next_start;
        instance.end = duration.map(|d| next_start + d);
        out.push(instance);
        current_start = next_start;
    }

    out
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    let next_month = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    let this_month = NaiveDate::from_ymd_opt(year, month, 1);
    match (this_month, next_month) {
        (Some(a), Some(b)) => (b - a).num_days() as u32,
        _ => 30,
    }
}

pub fn parse_ics(content: &str, feed_name: &str, color: [u8; 3]) -> Vec<CalendarEvent> {
    let lines = unfold_lines(content);
    let mut events = Vec::new();
    let horizon_end = Local::now() + Duration::days(365);

    let mut in_block: Option<&str> = None;
    let mut uid = String::new();
    let mut summary = String::new();
    let mut description = String::new();
    let mut location = String::new();
    let mut dtstart: Option<(DateTime<Local>, bool)> = None;
    let mut dtend: Option<(DateTime<Local>, bool)> = None;
    let mut due: Option<(DateTime<Local>, bool)> = None;
    let mut rrule: Option<String> = None;
    let mut cancelled = false;

    for line in lines {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_block = Some("VEVENT");
            uid.clear();
            summary.clear();
            description.clear();
            location.clear();
            dtstart = None;
            dtend = None;
            due = None;
            rrule = None;
            cancelled = false;
            continue;
        }
        if trimmed.eq_ignore_ascii_case("BEGIN:VTODO") {
            in_block = Some("VTODO");
            uid.clear();
            summary.clear();
            description.clear();
            location.clear();
            dtstart = None;
            dtend = None;
            due = None;
            rrule = None;
            cancelled = false;
            continue;
        }

        if trimmed.eq_ignore_ascii_case("END:VEVENT") || trimmed.eq_ignore_ascii_case("END:VTODO") {
            if let Some(kind) = in_block.take() {
                if !cancelled {
                    let is_todo = kind == "VTODO";
                    let chosen_start = if is_todo { due.or(dtstart) } else { dtstart.or(due) };
                    if let Some((start, all_day)) = chosen_start {
                        let base = CalendarEvent {
                            uid: if uid.is_empty() {
                                format!("{}-{}", feed_name, start.timestamp())
                            } else {
                                uid.clone()
                            },
                            summary: if summary.is_empty() {
                                "(Untitled Event)".to_string()
                            } else {
                                summary.clone()
                            },
                            description: description.clone(),
                            location: location.clone(),
                            start,
                            end: dtend.map(|(d, _)| d),
                            all_day,
                            is_todo,
                            feed_name: feed_name.to_string(),
                            color,
                        };

                        if let Some(ref rule) = rrule {
                            events.extend(expand_simple_rrule(&base, rule, horizon_end));
                        } else {
                            events.push(base);
                        }
                    }
                }
            }
            continue;
        }

        if in_block.is_none() {
            continue;
        }

        let Some((lhs, value)) = line.split_once(':') else {
            continue;
        };
        let (prop_name, params) = match lhs.split_once(';') {
            Some((name, p)) => (name.trim().to_uppercase(), p),
            None => (lhs.trim().to_uppercase(), ""),
        };

        match prop_name.as_str() {
            "UID" => uid = value.trim().to_string(),
            "SUMMARY" => summary = unescape_ics_text(value.trim()),
            "DESCRIPTION" => description = unescape_ics_text(value.trim()),
            "LOCATION" => location = unescape_ics_text(value.trim()),
            "DTSTART" => dtstart = parse_ics_datetime(value, params),
            "DTEND" => dtend = parse_ics_datetime(value, params),
            "DUE" => due = parse_ics_datetime(value, params),
            "RRULE" => rrule = Some(value.trim().to_string()),
            "STATUS" => {
                if value.trim().eq_ignore_ascii_case("CANCELLED") {
                    cancelled = true;
                }
            }
            _ => {}
        }
    }

    events.sort_by_key(|e| e.start);
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vevent_and_vtodo() {
        let sample = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
BEGIN:VEVENT\r\n\
UID:evt-1\r\n\
SUMMARY:Thesis Defense\r\n\
DTSTART:20261215T090000Z\r\n\
DTEND:20261215T110000Z\r\n\
LOCATION:Room 304\r\n\
END:VEVENT\r\n\
BEGIN:VTODO\r\n\
UID:todo-1\r\n\
SUMMARY:Submit Lab Report\r\n\
DUE;VALUE=DATE:20261218\r\n\
END:VTODO\r\n\
END:VCALENDAR\r\n";

        let events = parse_ics(sample, "School", [66, 133, 244]);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].summary, "Thesis Defense");
        assert!(!events[0].is_todo);
        assert_eq!(events[1].summary, "Submit Lab Report");
        assert!(events[1].is_todo);
        assert!(events[1].all_day);
    }
}
