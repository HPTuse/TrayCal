//! Lightweight native Windows toast notifications and background streak reminder scheduler.

use crate::config::StreakConfig;
use chrono::{Local, NaiveDate, Timelike};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Sends a Windows desktop toast notification asynchronously (never blocks the UI thread).
pub fn send_system_notification(title: String, body: String) {
    thread::spawn(move || {
        let _ = send_system_notification_blocking(&title, &body);
    });
}

#[cfg(windows)]
pub fn send_system_notification_blocking(title: &str, body: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const SCRIPT: &str = r#"
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$title = [System.Security.SecurityElement]::Escape($env:TRAYCAL_NOTIF_TITLE)
$body = [System.Security.SecurityElement]::Escape($env:TRAYCAL_NOTIF_BODY)
$xml = "<toast><visual><binding template='ToastText02'><text id='1'>$title</text><text id='2'>$body</text></binding></visual></toast>"
$doc = New-Object Windows.Data.Xml.Dom.XmlDocument
$doc.LoadXml($xml)
$toast = New-Object Windows.UI.Notifications.ToastNotification $doc
$appId = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($appId).Show($toast)
"#;

    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", SCRIPT])
        .env("TRAYCAL_NOTIF_TITLE", title)
        .env("TRAYCAL_NOTIF_BODY", body)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("Failed to invoke Windows notification: {e}"))?;

    if status.success() {
        Ok(())
    } else {
        Err(format!("Notification helper exited with status {status}"))
    }
}

#[cfg(not(windows))]
pub fn send_system_notification_blocking(_title: &str, _body: &str) -> Result<(), String> {
    Ok(())
}

#[derive(Debug, Clone)]
pub struct StreakAlertState {
    pub config: StreakConfig,
    pub last_notified_date: Option<NaiveDate>,
    pub last_notified_at: Option<Instant>,
}

impl StreakAlertState {
    pub fn new(config: StreakConfig) -> Self {
        Self {
            config,
            last_notified_date: None,
            last_notified_at: None,
        }
    }
}

/// Checks if a streak notification should fire right now and returns `(title, body)` if so.
pub fn check_due_streak_notification(state: &mut StreakAlertState) -> Option<(String, String)> {
    let cfg = &state.config;
    if !cfg.enabled || !cfg.notifications_enabled {
        return None;
    }

    let now = Local::now();
    let today = now.date_naive();
    if cfg.is_completed_today(today) {
        return None;
    }

    let now_mins = now.hour() * 60 + now.minute();
    let target_mins = cfg.reminder_hour.min(23) * 60 + cfg.reminder_minute.min(59);
    if now_mins < target_mins {
        return None;
    }

    let should_fire = match state.last_notified_date {
        Some(prev) if prev == today => {
            if cfg.repeat_interval_minutes == 0 {
                false
            } else {
                state.last_notified_at.is_none_or(|t| {
                    t.elapsed() >= Duration::from_secs(u64::from(cfg.repeat_interval_minutes) * 60)
                })
            }
        }
        _ => true,
    };

    if !should_fire {
        return None;
    }

    state.last_notified_date = Some(today);
    state.last_notified_at = Some(Instant::now());

    let name = if cfg.name.trim().is_empty() {
        "Daily Streak"
    } else {
        cfg.name.trim()
    };
    let title = format!("TrayCal — {name} Reminder");
    let body = if cfg.current_streak > 0 {
        format!(
            "Don't break your {}-day streak! Mark today's streak complete ({} freeze{} left).",
            cfg.current_streak,
            cfg.streak_freezes,
            if cfg.streak_freezes == 1 { "" } else { "s" }
        )
    } else {
        "Time to complete today's daily streak and get your momentum going!".to_string()
    };

    Some((title, body))
}

/// Spawns a lightweight background loop that triggers Windows streak notifications
/// even while the TrayCal window is minimized to the system tray.
pub fn spawn_streak_reminder_thread(alert_state: Arc<Mutex<StreakAlertState>>) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(30));
        let due = alert_state
            .lock()
            .ok()
            .and_then(|mut st| check_due_streak_notification(&mut st));
        if let Some((title, body)) = due {
            send_system_notification(title, body);
        }
    });
}
