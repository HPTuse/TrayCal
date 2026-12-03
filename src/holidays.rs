//! Official Philippine Regular Holidays, Special (Non-Working) Days, and Special Working Days.
//! Includes official dates under Proclamation No. 1006 / 1189 / 1264 (2026) and
//! Proclamation No. 1427 (2027), plus dynamic calculation of fixed holidays, Holy Week,
//! and National Heroes Day for any year.

use chrono::{Datelike, Duration, NaiveDate, Weekday};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HolidayKind {
    Regular,
    SpecialNonWorking,
    SpecialWorking,
}

impl HolidayKind {
    pub fn badge_label(self) -> &'static str {
        match self {
            HolidayKind::Regular => "REGULAR HOLIDAY",
            HolidayKind::SpecialNonWorking => "SPECIAL NON-WORKING",
            HolidayKind::SpecialWorking => "SPECIAL WORKING",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            HolidayKind::Regular => "Official PH Regular Holiday",
            HolidayKind::SpecialNonWorking => "Official PH Special (Non-Working) Day",
            HolidayKind::SpecialWorking => "Official PH Special Working Day",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holiday {
    pub date: NaiveDate,
    pub name: &'static str,
    pub kind: HolidayKind,
}

/// Computes Gregorian Easter Sunday using the Meeus/Jones/Butcher algorithm.
fn easter_sunday(year: i32) -> Option<NaiveDate> {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = ((h + l - 7 * m + 114) / 31) as u32;
    let day = (((h + l - 7 * m + 114) % 31) + 1) as u32;
    NaiveDate::from_ymd_opt(year, month, day)
}

/// National Heroes Day is observed on the last Monday of August.
fn last_monday_of_august(year: i32) -> Option<NaiveDate> {
    let mut d = NaiveDate::from_ymd_opt(year, 8, 31)?;
    while d.weekday() != Weekday::Mon {
        d -= Duration::days(1);
    }
    Some(d)
}

fn push_date(out: &mut Vec<Holiday>, year: i32, month: u32, day: u32, name: &'static str, kind: HolidayKind) {
    if let Some(date) = NaiveDate::from_ymd_opt(year, month, day) {
        out.push(Holiday { date, name, kind });
    }
}

/// Returns all official Philippine holidays for a given Gregorian year, sorted by date.
pub fn holidays_for_year(year: i32) -> Vec<Holiday> {
    let mut out = Vec::with_capacity(22);

    // Fixed Regular Holidays
    push_date(&mut out, year, 1, 1, "New Year's Day", HolidayKind::Regular);
    push_date(&mut out, year, 4, 9, "Araw ng Kagitingan (Day of Valor)", HolidayKind::Regular);
    push_date(&mut out, year, 5, 1, "Labor Day", HolidayKind::Regular);
    push_date(&mut out, year, 6, 12, "Independence Day", HolidayKind::Regular);
    if let Some(nhd) = last_monday_of_august(year) {
        out.push(Holiday {
            date: nhd,
            name: "National Heroes Day",
            kind: HolidayKind::Regular,
        });
    }
    push_date(&mut out, year, 11, 30, "Bonifacio Day", HolidayKind::Regular);
    push_date(&mut out, year, 12, 25, "Christmas Day", HolidayKind::Regular);
    push_date(&mut out, year, 12, 30, "Rizal Day", HolidayKind::Regular);

    // Holy Week (Easter-based)
    if let Some(easter) = easter_sunday(year) {
        out.push(Holiday {
            date: easter - Duration::days(3),
            name: "Maundy Thursday",
            kind: HolidayKind::Regular,
        });
        out.push(Holiday {
            date: easter - Duration::days(2),
            name: "Good Friday",
            kind: HolidayKind::Regular,
        });
        out.push(Holiday {
            date: easter - Duration::days(1),
            name: "Black Saturday",
            kind: HolidayKind::SpecialNonWorking,
        });
    }

    // Fixed Special (Non-Working) Days
    push_date(&mut out, year, 8, 21, "Ninoy Aquino Day", HolidayKind::SpecialNonWorking);
    push_date(&mut out, year, 11, 1, "All Saints' Day", HolidayKind::SpecialNonWorking);
    push_date(&mut out, year, 11, 2, "All Souls' Day", HolidayKind::SpecialNonWorking);
    push_date(
        &mut out,
        year,
        12,
        8,
        "Feast of the Immaculate Conception of Mary",
        HolidayKind::SpecialNonWorking,
    );
    push_date(&mut out, year, 12, 24, "Christmas Eve", HolidayKind::SpecialNonWorking);
    push_date(&mut out, year, 12, 31, "Last Day of the Year", HolidayKind::SpecialNonWorking);

    // Special Working Day
    push_date(
        &mut out,
        year,
        2,
        25,
        "EDSA People Power Revolution Anniversary",
        HolidayKind::SpecialWorking,
    );

    // Lunar & Islamic Holidays (Chinese New Year, Eid'l Fitr, Eid'l Adha)
    match year {
        2025 => {
            push_date(&mut out, year, 1, 29, "Chinese New Year", HolidayKind::SpecialNonWorking);
            push_date(&mut out, year, 4, 1, "Eid'l Fitr (Feast of Ramadan)", HolidayKind::Regular);
            push_date(&mut out, year, 6, 6, "Eid'l Adha (Feast of Sacrifice)", HolidayKind::Regular);
        }
        2026 => {
            // Proclamation No. 1006, No. 1189, and No. 1264
            push_date(&mut out, year, 2, 17, "Chinese New Year", HolidayKind::SpecialNonWorking);
            push_date(&mut out, year, 3, 20, "Eid'l Fitr (Feast of Ramadan)", HolidayKind::Regular);
            push_date(&mut out, year, 5, 27, "Eid'l Adha (Feast of Sacrifice)", HolidayKind::Regular);
        }
        2027 => {
            // Proclamation No. 1427 (+ estimated Islamic dates pending separate proclamation)
            push_date(&mut out, year, 2, 6, "Chinese New Year", HolidayKind::SpecialNonWorking);
            push_date(
                &mut out,
                year,
                3,
                10,
                "Eid'l Fitr (Tentative)",
                HolidayKind::Regular,
            );
            push_date(
                &mut out,
                year,
                5,
                17,
                "Eid'l Adha (Tentative)",
                HolidayKind::Regular,
            );
        }
        2028 => {
            push_date(&mut out, year, 1, 26, "Chinese New Year", HolidayKind::SpecialNonWorking);
        }
        2029 => {
            push_date(&mut out, year, 2, 13, "Chinese New Year", HolidayKind::SpecialNonWorking);
        }
        2030 => {
            push_date(&mut out, year, 2, 3, "Chinese New Year", HolidayKind::SpecialNonWorking);
        }
        _ => {}
    }

    out.sort_by_key(|h| h.date);
    out
}

/// Returns all official Philippine holidays falling within `[start, end]` inclusive.
pub fn holidays_in_range(start: NaiveDate, end: NaiveDate) -> Vec<Holiday> {
    if end < start {
        return Vec::new();
    }
    let mut out = Vec::new();
    for y in start.year()..=end.year() {
        for h in holidays_for_year(y) {
            if h.date >= start && h.date <= end {
                out.push(h);
            }
        }
    }
    out.sort_by_key(|h| h.date);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_official_2026_philippine_holidays() {
        let h2026 = holidays_for_year(2026);
        let has = |m, d, name_substr, kind| {
            let target = NaiveDate::from_ymd_opt(2026, m, d).unwrap();
            h2026
                .iter()
                .any(|h| h.date == target && h.name.contains(name_substr) && h.kind == kind)
        };

        assert!(has(1, 1, "New Year", HolidayKind::Regular));
        assert!(has(2, 17, "Chinese New Year", HolidayKind::SpecialNonWorking));
        assert!(has(2, 25, "EDSA", HolidayKind::SpecialWorking));
        assert!(has(3, 20, "Eid'l Fitr", HolidayKind::Regular));
        assert!(has(4, 2, "Maundy Thursday", HolidayKind::Regular));
        assert!(has(4, 3, "Good Friday", HolidayKind::Regular));
        assert!(has(4, 4, "Black Saturday", HolidayKind::SpecialNonWorking));
        assert!(has(5, 27, "Eid'l Adha", HolidayKind::Regular));
        assert!(has(8, 31, "National Heroes Day", HolidayKind::Regular));
        assert!(has(12, 8, "Immaculate Conception", HolidayKind::SpecialNonWorking));
        assert!(has(12, 25, "Christmas Day", HolidayKind::Regular));
        assert!(has(12, 30, "Rizal Day", HolidayKind::Regular));
    }

    #[test]
    fn verifies_official_2027_philippine_holidays() {
        let h2027 = holidays_for_year(2027);
        let has = |m, d, name_substr, kind| {
            let target = NaiveDate::from_ymd_opt(2027, m, d).unwrap();
            h2027
                .iter()
                .any(|h| h.date == target && h.name.contains(name_substr) && h.kind == kind)
        };

        assert!(has(2, 6, "Chinese New Year", HolidayKind::SpecialNonWorking));
        assert!(has(3, 25, "Maundy Thursday", HolidayKind::Regular));
        assert!(has(3, 26, "Good Friday", HolidayKind::Regular));
        assert!(has(3, 27, "Black Saturday", HolidayKind::SpecialNonWorking));
        assert!(has(8, 30, "National Heroes Day", HolidayKind::Regular));
    }
}
