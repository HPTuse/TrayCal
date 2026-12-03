use chrono::{Duration, NaiveDate};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedConfig {
    pub name: String,
    pub source: String, // https://..., webcal://..., or local file path
    pub color: [u8; 3],
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StreakConfig {
    pub enabled: bool,
    pub name: String,
    pub current_streak: u32,
    pub best_streak: u32,
    pub streak_freezes: u32,
    pub auto_use_freeze: bool,
    pub last_completed_date: Option<String>,
    pub last_checked_date: Option<String>,
    pub frozen_dates: BTreeSet<String>,
    pub notifications_enabled: bool,
    pub reminder_hour: u32,
    pub reminder_minute: u32,
    pub repeat_interval_minutes: u32,
}

impl Default for StreakConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            name: "Daily Streak".to_string(),
            current_streak: 0,
            best_streak: 0,
            streak_freezes: 2,
            auto_use_freeze: true,
            last_completed_date: None,
            last_checked_date: None,
            frozen_dates: BTreeSet::new(),
            notifications_enabled: true,
            reminder_hour: 20,
            reminder_minute: 0,
            repeat_interval_minutes: 60,
        }
    }
}

impl StreakConfig {
    pub fn date_key(date: NaiveDate) -> String {
        date.format("%Y-%m-%d").to_string()
    }

    pub fn parse_date_key(s: &str) -> Option<NaiveDate> {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
    }

    pub fn is_completed_today(&self, today: NaiveDate) -> bool {
        self.last_completed_date.as_deref() == Some(Self::date_key(today).as_str())
    }

    pub fn mark_done_today(&mut self, today: NaiveDate) -> bool {
        if self.is_completed_today(today) {
            return false;
        }
        self.current_streak = self.current_streak.saturating_add(1);
        self.best_streak = self.best_streak.max(self.current_streak);
        let key = Self::date_key(today);
        self.last_completed_date = Some(key.clone());
        self.last_checked_date = Some(key);
        true
    }

    pub fn undo_today(&mut self, today: NaiveDate) -> bool {
        if !self.is_completed_today(today) {
            return false;
        }
        self.current_streak = self.current_streak.saturating_sub(1);
        self.last_completed_date = if self.current_streak > 0 {
            Some(Self::date_key(today - Duration::days(1)))
        } else {
            None
        };
        true
    }

    /// Evaluates day rollovers since `last_checked_date` and applies streak freezes or resets.
    /// Returns an optional status message if a freeze was consumed or the streak reset.
    pub fn evaluate_rollover(&mut self, today: NaiveDate) -> Option<String> {
        let today_key = Self::date_key(today);

        let Some(prev_checked) = self
            .last_checked_date
            .as_deref()
            .and_then(Self::parse_date_key)
        else {
            self.last_checked_date = Some(today_key);
            return None;
        };

        if prev_checked >= today {
            return None;
        }

        let last_done = self
            .last_completed_date
            .as_deref()
            .and_then(Self::parse_date_key);

        let mut missed_days: Vec<NaiveDate> = Vec::new();
        let mut cursor = prev_checked;
        while cursor < today {
            let key = Self::date_key(cursor);
            let done_on_day = last_done.is_some_and(|d| d >= cursor);
            if !done_on_day && !self.frozen_dates.contains(&key) {
                missed_days.push(cursor);
            }
            cursor += Duration::days(1);
        }

        self.last_checked_date = Some(today_key);

        if missed_days.is_empty() || self.current_streak == 0 {
            return None;
        }

        let missed_count = missed_days.len() as u32;
        if self.auto_use_freeze && self.streak_freezes >= missed_count {
            self.streak_freezes -= missed_count;
            for d in &missed_days {
                self.frozen_dates.insert(Self::date_key(*d));
            }
            Some(format!(
                "Used {} streak freeze{} to protect your {}-day streak!",
                missed_count,
                if missed_count == 1 { "" } else { "s" },
                self.current_streak
            ))
        } else {
            let old = self.current_streak;
            self.current_streak = 0;
            Some(format!(
                "Missed {} day{} without enough freezes — {}-day streak reset to 0.",
                missed_count,
                if missed_count == 1 { "" } else { "s" },
                old
            ))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub feeds: Vec<FeedConfig>,
    pub refresh_interval_minutes: u64,
    pub close_to_tray: bool,
    pub start_minimized: bool,
    pub show_past_days: i64,
    pub show_ph_holidays: bool,
    pub completed_tasks: BTreeSet<String>,
    pub streak: StreakConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            feeds: Vec::new(),
            refresh_interval_minutes: 15,
            close_to_tray: true,
            start_minimized: false,
            show_past_days: 7,
            show_ph_holidays: true,
            completed_tasks: BTreeSet::new(),
            streak: StreakConfig::default(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    if let Some(proj) = ProjectDirs::from("com", "traycal", "TrayCal") {
        proj.config_dir().to_path_buf()
    } else {
        PathBuf::from(".")
    }
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn cache_dir() -> PathBuf {
    config_dir().join("cache")
}

pub fn load_config() -> AppConfig {
    let path = config_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return AppConfig::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_config(cfg: &AppConfig) -> Result<(), String> {
    let dir = config_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create config dir: {e}"))?;
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Failed to serialize config: {e}"))?;
    fs::write(config_path(), json).map_err(|e| format!("Failed to write config: {e}"))
}

pub fn cache_file_for_feed(index: usize) -> PathBuf {
    cache_dir().join(format!("feed_{index}.ics"))
}

pub fn write_feed_cache(index: usize, content: &str) {
    let dir = cache_dir();
    if fs::create_dir_all(&dir).is_ok() {
        let _ = fs::write(cache_file_for_feed(index), content);
    }
}

pub fn read_feed_cache(index: usize) -> Option<String> {
    fs::read_to_string(cache_file_for_feed(index)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streak_mark_done_undo_and_freeze_rollover() {
        let day1 = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let day2 = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let day3 = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let day5 = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();

        let mut s = StreakConfig::default();
        s.current_streak = 5;
        s.streak_freezes = 1;
        assert!(s.mark_done_today(day1));
        assert_eq!(s.current_streak, 6);
        assert!(s.is_completed_today(day1));

        // Undo restores previous day
        assert!(s.undo_today(day1));
        assert_eq!(s.current_streak, 5);
        assert!(!s.is_completed_today(day1));

        // Complete day1 again, then jump to day3 (missed day2 -> uses 1 freeze)
        assert!(s.mark_done_today(day1));
        assert_eq!(s.current_streak, 6);
        let msg = s.evaluate_rollover(day3);
        assert!(msg.is_some());
        assert_eq!(s.current_streak, 6);
        assert_eq!(s.streak_freezes, 0);

        // Jump to day5 without freezes -> resets streak to 0
        let msg2 = s.evaluate_rollover(day5);
        assert!(msg2.is_some());
        assert_eq!(s.current_streak, 0);
        let _ = day2;
    }
}
