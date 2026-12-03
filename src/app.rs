use crate::autostart;
use crate::config::{self, AppConfig, FeedConfig};
use crate::holidays::{self, Holiday, HolidayKind};
use crate::ical::{self, CalendarEvent};
use crate::notifications::{self, StreakAlertState};
use chrono::{Datelike, Duration, Local, NaiveDate};
use eframe::egui;
use std::collections::BTreeSet;
use std::fs;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration as StdDuration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Calendar,
    Feeds,
    Streak,
    Settings,
}

#[derive(Debug, Clone)]
struct ConfettiParticle {
    pos: egui::Pos2,
    vel: egui::Vec2,
    color: egui::Color32,
    size: f32,
    rotation: f32,
    rot_speed: f32,
    life: f32,
    max_life: f32,
}

#[derive(Debug, Clone)]
pub struct SharedState {
    pub events: Vec<CalendarEvent>,
    pub last_sync: Option<String>,
    pub sync_status: String,
    pub is_syncing: bool,
}

impl Default for SharedState {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            last_sync: None,
            sync_status: "Ready".to_string(),
            is_syncing: false,
        }
    }
}

pub struct TrayCalApp {
    pub config: AppConfig,
    pub shared: Arc<Mutex<SharedState>>,
    pub force_quit: bool,
    pub window_visible: bool,

    active_tab: Tab,
    view_year: i32,
    view_month: u32,
    selected_date: NaiveDate,
    last_auto_sync: Instant,

    // New feed form inputs
    new_feed_name: String,
    new_feed_source: String,
    new_feed_color: [u8; 3],

    // Settings & streak feedback
    autostart_enabled: bool,
    status_banner: Option<String>,
    streak_banner: Option<String>,
    streak_alerts: Arc<Mutex<StreakAlertState>>,

    // Celebration confetti particles
    confetti: Vec<ConfettiParticle>,
    last_confetti_tick: Option<Instant>,
    rng_state: u32,
}

impl TrayCalApp {
    pub fn new(start_minimized: bool) -> Self {
        let mut config = config::load_config();
        let today = Local::now().date_naive();
        let autostart_enabled = autostart::is_enabled();

        let streak_banner = config.streak.evaluate_rollover(today);
        if streak_banner.is_some() || config.streak.last_checked_date.is_some() {
            let _ = config::save_config(&config);
        }

        let streak_alerts = Arc::new(Mutex::new(StreakAlertState::new(config.streak.clone())));
        notifications::spawn_streak_reminder_thread(Arc::clone(&streak_alerts));

        let shared = Arc::new(Mutex::new(SharedState::default()));

        // Load cached feeds immediately for instant startup even when offline
        let mut cached_events = Vec::new();
        for (idx, feed) in config.feeds.iter().enumerate() {
            if feed.enabled {
                if let Some(raw) = config::read_feed_cache(idx) {
                    cached_events.extend(ical::parse_ics(&raw, &feed.name, feed.color));
                }
            }
        }
        cached_events.sort_by_key(|e| e.start);
        if let Ok(mut st) = shared.lock() {
            st.events = cached_events;
        }

        let seed = (Local::now().timestamp_subsec_nanos() ^ 0x9E37_79B9).max(1);

        let mut app = Self {
            window_visible: !(start_minimized || config.start_minimized),
            config,
            shared,
            force_quit: false,
            active_tab: Tab::Calendar,
            view_year: today.year(),
            view_month: today.month(),
            selected_date: today,
            last_auto_sync: Instant::now(),
            new_feed_name: String::new(),
            new_feed_source: String::new(),
            new_feed_color: [66, 133, 244],
            autostart_enabled,
            status_banner: None,
            streak_banner,
            streak_alerts,
            confetti: Vec::new(),
            last_confetti_tick: None,
            rng_state: seed,
        };

        app.trigger_sync(None);
        app
    }

    fn next_rand_f32(&mut self) -> f32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng_state = x.max(1);
        (x as f32) / (u32::MAX as f32)
    }

    fn spawn_confetti(&mut self, origin: egui::Pos2, count: usize) {
        const PALETTE: [egui::Color32; 7] = [
            egui::Color32::from_rgb(56, 210, 110),  // Emerald
            egui::Color32::from_rgb(255, 206, 68),  // Gold
            egui::Color32::from_rgb(80, 175, 255),  // Sky
            egui::Color32::from_rgb(255, 102, 128), // Coral
            egui::Color32::from_rgb(175, 120, 255), // Violet
            egui::Color32::from_rgb(64, 224, 208),  // Turquoise
            egui::Color32::from_rgb(255, 152, 64),  // Amber
        ];

        for _ in 0..count {
            let angle = -std::f32::consts::FRAC_PI_2 + (self.next_rand_f32() - 0.5) * 2.2;
            let speed = 95.0 + self.next_rand_f32() * 195.0;
            let color_idx = (self.next_rand_f32() * PALETTE.len() as f32) as usize % PALETTE.len();
            let offset_x = (self.next_rand_f32() - 0.5) * 14.0;
            let offset_y = (self.next_rand_f32() - 0.5) * 10.0;
            let size = 4.5 + self.next_rand_f32() * 4.0;
            let rotation = self.next_rand_f32() * std::f32::consts::TAU;
            let rot_speed = (self.next_rand_f32() - 0.5) * 16.0;
            let max_life = 0.85 + self.next_rand_f32() * 0.65;

            let particle = ConfettiParticle {
                pos: egui::pos2(origin.x + offset_x, origin.y + offset_y),
                vel: egui::vec2(angle.cos() * speed, angle.sin() * speed - 40.0),
                color: PALETTE[color_idx],
                size,
                rotation,
                rot_speed,
                life: 0.0,
                max_life,
            };
            self.confetti.push(particle);
        }
        if self.last_confetti_tick.is_none() {
            self.last_confetti_tick = Some(Instant::now());
        }
    }

    fn update_and_draw_confetti(&mut self, ctx: &egui::Context) {
        if self.confetti.is_empty() {
            self.last_confetti_tick = None;
            return;
        }

        let now = Instant::now();
        let dt = self
            .last_confetti_tick
            .map(|prev| now.duration_since(prev).as_secs_f32().min(0.05))
            .unwrap_or(1.0 / 60.0);
        self.last_confetti_tick = Some(now);

        for p in &mut self.confetti {
            p.vel.y += 420.0 * dt;
            let drag = (1.0 - 0.9 * dt).max(0.0);
            p.vel *= drag;
            p.pos += p.vel * dt;
            p.rotation += p.rot_speed * dt;
            p.life += dt;
        }
        self.confetti.retain(|p| p.life < p.max_life);

        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("traycal_confetti"),
        ));

        for p in &self.confetti {
            let fade = (1.0 - (p.life / p.max_life).powi(2)).clamp(0.0, 1.0);
            let alpha = (fade * 255.0) as u8;
            let color = egui::Color32::from_rgba_unmultiplied(
                p.color.r(),
                p.color.g(),
                p.color.b(),
                alpha,
            );

            let hw = p.size * 0.55;
            let hh = p.size * 0.30;
            let (s, c) = p.rotation.sin_cos();
            let corners = [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)]
                .into_iter()
                .map(|(x, y)| egui::pos2(p.pos.x + x * c - y * s, p.pos.y + x * s + y * c))
                .collect();

            painter.add(egui::Shape::convex_polygon(corners, color, egui::Stroke::NONE));
        }

        if !self.confetti.is_empty() {
            ctx.request_repaint();
        } else {
            self.last_confetti_tick = None;
        }
    }

    fn sync_streak_alerts(&self) {
        if let Ok(mut st) = self.streak_alerts.lock() {
            st.config = self.config.streak.clone();
        }
    }

    fn save_streak_changes(&mut self) {
        let _ = config::save_config(&self.config);
        self.sync_streak_alerts();
    }

    fn toggle_task_completion(&mut self, task_key: String, confetti_origin: egui::Pos2) {
        let now_completed = if self.config.completed_tasks.contains(&task_key) {
            self.config.completed_tasks.remove(&task_key);
            false
        } else {
            self.config.completed_tasks.insert(task_key);
            true
        };
        let _ = config::save_config(&self.config);
        if now_completed {
            self.spawn_confetti(confetti_origin, 34);
        }
    }

    pub fn trigger_sync(&mut self, ctx: Option<egui::Context>) {
        let feeds = self.config.feeds.clone();
        let shared = Arc::clone(&self.shared);
        self.last_auto_sync = Instant::now();

        if let Ok(mut st) = shared.lock() {
            if st.is_syncing {
                return;
            }
            st.is_syncing = true;
            st.sync_status = "Syncing feeds...".to_string();
        }

        thread::spawn(move || {
            let client = reqwest::blocking::Client::builder()
                .timeout(StdDuration::from_secs(15))
                .user_agent("TrayCal/0.1")
                .build();

            let mut all_events = Vec::new();
            let mut errors = Vec::new();

            for (idx, feed) in feeds.iter().enumerate() {
                if !feed.enabled {
                    continue;
                }
                let src = feed.source.trim();
                let fetched = if src.starts_with("http://")
                    || src.starts_with("https://")
                    || src.starts_with("webcal://")
                {
                    let url = if let Some(rest) = src.strip_prefix("webcal://") {
                        format!("https://{rest}")
                    } else {
                        src.to_string()
                    };
                    match &client {
                        Ok(c) => c
                            .get(&url)
                            .send()
                            .and_then(|r| r.error_for_status())
                            .and_then(|r| r.text())
                            .map_err(|e| format!("{}: {e}", feed.name)),
                        Err(e) => Err(format!("HTTP client error: {e}")),
                    }
                } else {
                    fs::read_to_string(src).map_err(|e| format!("{}: {e}", feed.name))
                };

                match fetched {
                    Ok(body) => {
                        config::write_feed_cache(idx, &body);
                        all_events.extend(ical::parse_ics(&body, &feed.name, feed.color));
                    }
                    Err(err) => {
                        errors.push(err);
                        if let Some(cached) = config::read_feed_cache(idx) {
                            all_events.extend(ical::parse_ics(&cached, &feed.name, feed.color));
                        }
                    }
                }
            }

            all_events.sort_by_key(|e| e.start);

            if let Ok(mut st) = shared.lock() {
                st.events = all_events;
                st.is_syncing = false;
                st.last_sync = Some(Local::now().format("%H:%M").to_string());
                st.sync_status = if errors.is_empty() {
                    format!("Synced at {}", Local::now().format("%H:%M"))
                } else {
                    format!("Sync completed with {} error(s)", errors.len())
                };
            }

            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
    }

    pub fn poll_background_refresh(&mut self, ctx: &egui::Context) {
        let today = Local::now().date_naive();
        if let Some(msg) = self.config.streak.evaluate_rollover(today) {
            self.streak_banner = Some(msg);
            self.save_streak_changes();
        }

        let interval = StdDuration::from_secs(self.config.refresh_interval_minutes.max(1) * 60);
        if self.last_auto_sync.elapsed() >= interval {
            self.trigger_sync(Some(ctx.clone()));
        }
    }

    pub fn draw_ui(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("TrayCal");
                ui.separator();

                if ui.selectable_label(self.active_tab == Tab::Calendar, "Calendar").clicked() {
                    self.active_tab = Tab::Calendar;
                }
                if ui.selectable_label(self.active_tab == Tab::Feeds, "iCal Feeds").clicked() {
                    self.active_tab = Tab::Feeds;
                }
                if ui.selectable_label(self.active_tab == Tab::Streak, "Streak").clicked() {
                    self.active_tab = Tab::Streak;
                }
                if ui.selectable_label(self.active_tab == Tab::Settings, "Settings").clicked() {
                    self.active_tab = Tab::Settings;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Refresh").clicked() {
                        self.trigger_sync(Some(ctx.clone()));
                    }
                    let status = self
                        .shared
                        .lock()
                        .map(|s| s.sync_status.clone())
                        .unwrap_or_default();
                    ui.label(egui::RichText::new(status).weak().small());
                });
            });
            ui.add_space(4.0);
        });

        match self.active_tab {
            Tab::Calendar => self.draw_calendar_tab(ctx),
            Tab::Feeds => self.draw_feeds_tab(ctx),
            Tab::Streak => self.draw_streak_tab(ctx),
            Tab::Settings => self.draw_settings_tab(ctx),
        }

        self.update_and_draw_confetti(ctx);
    }

    fn draw_calendar_tab(&mut self, ctx: &egui::Context) {
        let events = self
            .shared
            .lock()
            .map(|s| s.events.clone())
            .unwrap_or_default();
        let today = Local::now().date_naive();
        let horizon = today + Duration::days(14);
        let mut clicked_tasks: Vec<(String, egui::Pos2)> = Vec::new();

        let selected_holidays: Vec<Holiday> = if self.config.show_ph_holidays {
            holidays::holidays_in_range(self.selected_date, self.selected_date)
        } else {
            Vec::new()
        };
        let upcoming_holidays: Vec<Holiday> = if self.config.show_ph_holidays {
            holidays::holidays_in_range(today, horizon)
        } else {
            Vec::new()
        };

        egui::SidePanel::right("upcoming_panel")
            .resizable(true)
            .default_width(310.0)
            .min_width(250.0)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ui.heading(format!("Tasks: {}", self.selected_date.format("%a, %b %d")));
                ui.separator();

                let day_events: Vec<&CalendarEvent> = events
                    .iter()
                    .filter(|e| e.start.date_naive() == self.selected_date)
                    .collect();

                if day_events.is_empty() && selected_holidays.is_empty() {
                    ui.label(egui::RichText::new("No tasks on this day.").weak());
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("selected_day_scroll")
                        .max_height((ui.available_height() * 0.4).max(120.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for hol in &selected_holidays {
                                draw_holiday_card(ui, hol);
                            }
                            for ev in day_events {
                                let key = ev.task_key();
                                let done = self.config.completed_tasks.contains(&key);
                                if let Some(origin) = draw_task_card(ui, ev, done) {
                                    clicked_tasks.push((key, origin));
                                }
                            }
                        });
                }

                ui.add_space(12.0);
                ui.heading("Upcoming (14 Days)");
                ui.separator();

                egui::ScrollArea::vertical()
                    .id_salt("upcoming_deadlines_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let upcoming: Vec<&CalendarEvent> = events
                            .iter()
                            .filter(|e| {
                                let d = e.start.date_naive();
                                d >= today && d <= horizon
                            })
                            .collect();

                        if upcoming.is_empty() && upcoming_holidays.is_empty() {
                            ui.label(
                                egui::RichText::new(
                                    "No upcoming tasks. Add an iCal URL or .ics file in the 'iCal Feeds' tab.",
                                )
                                .weak(),
                            );
                        } else {
                            enum UpcomingEntry<'a> {
                                Holiday(&'a Holiday),
                                Task(&'a CalendarEvent),
                            }
                            let mut entries: Vec<(NaiveDate, u8, UpcomingEntry<'_>)> = Vec::new();
                            for hol in &upcoming_holidays {
                                entries.push((hol.date, 0, UpcomingEntry::Holiday(hol)));
                            }
                            for ev in &upcoming {
                                entries.push((ev.start.date_naive(), 1, UpcomingEntry::Task(ev)));
                            }
                            entries.sort_by_key(|(d, ord, _)| (*d, *ord));

                            for (_, _, entry) in entries {
                                match entry {
                                    UpcomingEntry::Holiday(hol) => draw_holiday_card(ui, hol),
                                    UpcomingEntry::Task(ev) => {
                                        let key = ev.task_key();
                                        let done = self.config.completed_tasks.contains(&key);
                                        if let Some(origin) = draw_task_card(ui, ev, done) {
                                            clicked_tasks.push((key, origin));
                                        }
                                    }
                                }
                            }
                        }
                    });
            });

        for (task_key, origin) in clicked_tasks {
            self.toggle_task_completion(task_key, origin);
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("< Prev").clicked() {
                    if self.view_month == 1 {
                        self.view_month = 12;
                        self.view_year -= 1;
                    } else {
                        self.view_month -= 1;
                    }
                }
                if ui.button("Today").clicked() {
                    self.view_year = today.year();
                    self.view_month = today.month();
                    self.selected_date = today;
                }
                if ui.button("Next >").clicked() {
                    if self.view_month == 12 {
                        self.view_month = 1;
                        self.view_year += 1;
                    } else {
                        self.view_month += 1;
                    }
                }

                ui.add_space(12.0);
                if let Some(first) = NaiveDate::from_ymd_opt(self.view_year, self.view_month, 1) {
                    ui.heading(first.format("%B %Y").to_string());
                }
            });

            ui.add_space(8.0);

            let first_day = NaiveDate::from_ymd_opt(self.view_year, self.view_month, 1)
                .unwrap_or(today);
            let leading_blanks = first_day.weekday().num_days_from_sunday() as usize;
            let total_days = ical::days_in_month(self.view_year, self.view_month) as usize;
            let total_cells = ((leading_blanks + total_days + 6) / 7) * 7;
            let num_rows = (total_cells / 7).max(1);

            let weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
            let gap = 5.0;
            let header_height = 24.0;
            let streak_reserve = if self.config.streak.enabled { 74.0 } else { 0.0 };
            let avail_w = ui.available_width();
            let avail_h = (ui.available_height() - streak_reserve).max(200.0);

            let cell_width = ((avail_w - gap * 6.0) / 7.0).floor().max(48.0);
            let cell_height = ((avail_h - header_height - gap * (num_rows as f32)) / num_rows as f32)
                .floor()
                .max(48.0);

            let completed_ref: &BTreeSet<String> = &self.config.completed_tasks;
            let year_holidays: Vec<Holiday> = if self.config.show_ph_holidays {
                holidays::holidays_for_year(self.view_year)
            } else {
                Vec::new()
            };

            ui.scope(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(gap, gap);

                // Weekday headers aligned strictly to cell_width
                ui.horizontal(|ui| {
                    for day_name in weekdays {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(cell_width, header_height),
                            egui::Sense::hover(),
                        );
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            day_name,
                            egui::FontId::proportional(13.0),
                            ui.visuals().strong_text_color(),
                        );
                    }
                });

                // Calendar day rows — fixed 7 equal columns, icon indicators instead of text
                for row in 0..num_rows {
                    ui.horizontal(|ui| {
                        for col in 0..7 {
                            let slot = row * 7 + col;
                            let is_empty =
                                slot < leading_blanks || slot >= leading_blanks + total_days;

                            let (rect, response) = ui.allocate_exact_size(
                                egui::vec2(cell_width, cell_height),
                                if is_empty {
                                    egui::Sense::hover()
                                } else {
                                    egui::Sense::click()
                                },
                            );

                            if is_empty {
                                continue;
                            }

                            let day_num = (slot - leading_blanks + 1) as u32;
                            let cell_date = NaiveDate::from_ymd_opt(
                                self.view_year,
                                self.view_month,
                                day_num,
                            )
                            .unwrap_or(today);

                            let is_today = cell_date == today;
                            let is_selected = cell_date == self.selected_date;
                            let is_hovered = response.hovered();

                            let day_items: Vec<(&CalendarEvent, bool)> = events
                                .iter()
                                .filter(|e| e.start.date_naive() == cell_date)
                                .map(|e| (e, completed_ref.contains(&e.task_key())))
                                .collect();
                            let day_holidays: Vec<&Holiday> = year_holidays
                                .iter()
                                .filter(|h| h.date == cell_date)
                                .collect();
                            let primary_holiday = day_holidays.first().copied();

                            let fill = if is_selected {
                                egui::Color32::from_rgb(45, 78, 130)
                            } else if is_today {
                                egui::Color32::from_rgb(35, 48, 70)
                            } else if is_hovered {
                                ui.visuals().widgets.hovered.bg_fill
                            } else if let Some(hol) = primary_holiday {
                                match hol.kind {
                                    HolidayKind::Regular => egui::Color32::from_rgb(44, 38, 26),
                                    HolidayKind::SpecialNonWorking => {
                                        egui::Color32::from_rgb(26, 40, 46)
                                    }
                                    HolidayKind::SpecialWorking => ui.visuals().faint_bg_color,
                                }
                            } else {
                                ui.visuals().faint_bg_color
                            };

                            let stroke = if is_selected {
                                egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(120, 180, 255))
                            } else if is_today {
                                egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(95, 155, 245))
                            } else if is_hovered {
                                egui::Stroke::new(
                                    1.0_f32,
                                    ui.visuals().widgets.hovered.bg_stroke.color,
                                )
                            } else if let Some(hol) = primary_holiday {
                                let hc = holiday_color(hol.kind);
                                egui::Stroke::new(
                                    0.9_f32,
                                    egui::Color32::from_rgba_unmultiplied(
                                        hc.r(),
                                        hc.g(),
                                        hc.b(),
                                        120,
                                    ),
                                )
                            } else {
                                egui::Stroke::new(
                                    0.5_f32,
                                    ui.visuals().widgets.noninteractive.bg_stroke.color,
                                )
                            };

                            let painter = ui.painter().with_clip_rect(rect);
                            painter.rect(rect, 6.0, fill, stroke, egui::StrokeKind::Inside);

                            // Top-left day number (with accent pill for Today)
                            if is_today {
                                let badge_center = rect.min + egui::vec2(16.0, 15.0);
                                painter.circle_filled(
                                    badge_center,
                                    10.0,
                                    egui::Color32::from_rgb(66, 133, 244),
                                );
                                painter.text(
                                    badge_center,
                                    egui::Align2::CENTER_CENTER,
                                    day_num.to_string(),
                                    egui::FontId::proportional(12.0),
                                    egui::Color32::WHITE,
                                );
                            } else {
                                let day_color = if is_selected {
                                    egui::Color32::WHITE
                                } else {
                                    ui.visuals().text_color()
                                };
                                painter.text(
                                    rect.min + egui::vec2(9.0, 7.0),
                                    egui::Align2::LEFT_TOP,
                                    day_num.to_string(),
                                    egui::FontId::proportional(13.0),
                                    day_color,
                                );
                            }

                            // Top-right star badge for official Philippine holidays
                            if let Some(hol) = primary_holiday {
                                let star_center = egui::pos2(rect.max.x - 13.0, rect.min.y + 13.0);
                                draw_holiday_star_icon(
                                    &painter,
                                    star_center,
                                    6.5,
                                    holiday_color(hol.kind),
                                );
                            }

                            // Task vector icons centered in the cell body
                            if !day_items.is_empty() {
                                let body_rect = egui::Rect::from_min_max(
                                    egui::pos2(rect.min.x + 6.0, rect.min.y + 26.0),
                                    egui::pos2(rect.max.x - 6.0, rect.max.y - 6.0),
                                );
                                draw_day_icons(&painter, body_rect, &day_items);
                            }

                            if response.clicked() {
                                self.selected_date = cell_date;
                            }

                            if !day_items.is_empty() || !day_holidays.is_empty() {
                                response.on_hover_ui(|ui| {
                                    ui.strong(cell_date.format("%a, %b %d").to_string());
                                    ui.separator();
                                    for hol in &day_holidays {
                                        let hc = holiday_color(hol.kind);
                                        ui.horizontal(|ui| {
                                            let (star_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(12.0, 12.0),
                                                egui::Sense::hover(),
                                            );
                                            draw_holiday_star_icon(
                                                ui.painter(),
                                                star_rect.center(),
                                                5.2,
                                                hc,
                                            );
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{} ({})",
                                                    hol.name,
                                                    hol.kind.description()
                                                ))
                                                .strong()
                                                .color(hc),
                                            );
                                        });
                                    }
                                    if !day_holidays.is_empty() && !day_items.is_empty() {
                                        ui.separator();
                                    }
                                    for (ev, is_done) in &day_items {
                                        let c = if *is_done {
                                            egui::Color32::from_rgb(56, 195, 102)
                                        } else {
                                            egui::Color32::from_rgb(
                                                ev.color[0],
                                                ev.color[1],
                                                ev.color[2],
                                            )
                                        };
                                        let time_prefix = if ev.all_day {
                                            "All day".to_string()
                                        } else {
                                            ev.start.format("%H:%M").to_string()
                                        };
                                        ui.horizontal(|ui| {
                                            let (dot_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(8.0, 8.0),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter().circle_filled(dot_rect.center(), 3.5, c);
                                            let text = format!("{time_prefix}  {}", ev.summary);
                                            if *is_done {
                                                ui.label(
                                                    egui::RichText::new(text)
                                                        .strikethrough()
                                                        .color(egui::Color32::from_rgb(
                                                            120, 210, 148,
                                                        )),
                                                );
                                            } else {
                                                ui.label(text);
                                            }
                                        });
                                    }
                                });
                            }
                        }
                    });
                }
            });

            // Bottom-left Daily Streak Reminder widget
            if self.config.streak.enabled {
                ui.add_space(10.0);
                self.draw_streak_reminder_widget(ui, today);
            }
        });
    }

    fn draw_streak_reminder_widget(&mut self, ui: &mut egui::Ui, today: NaiveDate) {
        let done_today = self.config.streak.is_completed_today(today);
        let streak_days = self.config.streak.current_streak;
        let freezes = self.config.streak.streak_freezes;
        let title = if self.config.streak.name.trim().is_empty() {
            "Daily Streak".to_string()
        } else {
            self.config.streak.name.trim().to_string()
        };

        let (bg, border, flame_color) = if done_today {
            (
                egui::Color32::from_rgb(24, 54, 36),
                egui::Color32::from_rgb(56, 178, 96),
                egui::Color32::from_rgb(72, 220, 122),
            )
        } else {
            (
                egui::Color32::from_rgb(50, 35, 22),
                egui::Color32::from_rgb(235, 145, 52),
                egui::Color32::from_rgb(255, 148, 48),
            )
        };

        let card_width = ui.available_width().min(440.0);
        let mut toggle_streak: Option<egui::Pos2> = None;
        let mut open_streak_settings = false;

        ui.horizontal(|ui| {
            egui::Frame::NONE
                .fill(bg)
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .stroke(egui::Stroke::new(1.2_f32, border))
                .show(ui, |ui| {
                    ui.set_min_width(card_width - 26.0);
                    ui.set_max_width(card_width - 26.0);
                    ui.horizontal(|ui| {
                        // Crisp vector flame icon
                        let (icon_rect, _) = ui.allocate_exact_size(
                            egui::vec2(28.0, 28.0),
                            egui::Sense::hover(),
                        );
                        draw_flame_icon(ui.painter(), icon_rect.center(), 24.0, flame_color);

                        ui.add_space(4.0);

                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(&title).strong());
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{streak_days} day{}",
                                        if streak_days == 1 { "" } else { "s" }
                                    ))
                                    .strong()
                                    .color(flame_color),
                                );
                            });

                            ui.horizontal(|ui| {
                                if done_today {
                                    ui.label(
                                        egui::RichText::new("Completed today")
                                            .small()
                                            .color(egui::Color32::from_rgb(130, 225, 160)),
                                    );
                                } else {
                                    ui.label(
                                        egui::RichText::new("Reminder: still due today!")
                                            .small()
                                            .color(egui::Color32::from_rgb(255, 195, 125)),
                                    );
                                }

                                ui.label(egui::RichText::new("•").small().weak());

                                // Mini vector freeze crystal icon + count
                                let (fr_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(12.0, 12.0),
                                    egui::Sense::hover(),
                                );
                                draw_freeze_icon(
                                    ui.painter(),
                                    fr_rect.center(),
                                    10.0,
                                    egui::Color32::from_rgb(110, 200, 255),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{freezes} freeze{}",
                                        if freezes == 1 { "" } else { "s" }
                                    ))
                                    .small()
                                    .color(egui::Color32::from_rgb(150, 215, 255)),
                                );
                            });
                        });

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("Edit")
                                .on_hover_text("Open Streak Settings")
                                .clicked()
                            {
                                open_streak_settings = true;
                            }

                            let btn_text = if done_today { "Done" } else { "Mark Done" };
                            let btn = egui::Button::new(
                                egui::RichText::new(btn_text)
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(if done_today {
                                egui::Color32::from_rgb(42, 160, 82)
                            } else {
                                egui::Color32::from_rgb(215, 115, 32)
                            })
                            .corner_radius(6.0);

                            let resp = ui.add(btn).on_hover_text(if done_today {
                                "Click to undo today's streak"
                            } else {
                                "Complete today's daily streak"
                            });
                            if resp.clicked() {
                                toggle_streak = Some(resp.rect.center());
                            }
                        });
                    });
                });

            if let Some(ref banner) = self.streak_banner {
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(banner)
                        .small()
                        .color(egui::Color32::from_rgb(150, 210, 255)),
                );
            }
        });

        if let Some(origin) = toggle_streak {
            if done_today {
                self.config.streak.undo_today(today);
            } else if self.config.streak.mark_done_today(today) {
                self.streak_banner = None;
                self.spawn_confetti(origin, 42);
            }
            self.save_streak_changes();
        }

        if open_streak_settings {
            self.active_tab = Tab::Streak;
        }
    }

    fn draw_feeds_tab(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("iCal Feeds (.ics URLs or Local Files)");
            ui.label(
                egui::RichText::new(
                    "Paste a Google Calendar secret iCal link, Canvas/LMS feed URL, Outlook .ics link, or local .ics file path.",
                )
                .weak(),
            );
            ui.add_space(10.0);

            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong("Add New Feed");
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Name:");
                    ui.text_edit_singleline(&mut self.new_feed_name);
                    ui.label("Color:");
                    ui.color_edit_button_srgb(&mut self.new_feed_color);
                });
                ui.horizontal(|ui| {
                    ui.label("URL / Path:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_feed_source)
                            .desired_width(420.0)
                            .hint_text("https://calendar.google.com/calendar/ical/.../basic.ics"),
                    );
                });
                ui.add_space(4.0);
                if ui.button("Add & Sync Feed").clicked() && !self.new_feed_source.trim().is_empty()
                {
                    let name = if self.new_feed_name.trim().is_empty() {
                        format!("Calendar {}", self.config.feeds.len() + 1)
                    } else {
                        self.new_feed_name.trim().to_string()
                    };
                    self.config.feeds.push(FeedConfig {
                        name,
                        source: self.new_feed_source.trim().to_string(),
                        color: self.new_feed_color,
                        enabled: true,
                    });
                    self.new_feed_name.clear();
                    self.new_feed_source.clear();
                    let _ = config::save_config(&self.config);
                    self.trigger_sync(Some(ctx.clone()));
                }
            });

            ui.add_space(12.0);
            ui.strong("Configured Feeds");
            ui.separator();

            let mut remove_idx: Option<usize> = None;
            let mut changed = false;

            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.config.feeds.is_empty() {
                    ui.label(egui::RichText::new("No feeds added yet.").weak());
                }
                for (idx, feed) in self.config.feeds.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut feed.enabled, "").changed() {
                            changed = true;
                        }
                        if ui.color_edit_button_srgb(&mut feed.color).changed() {
                            changed = true;
                        }
                        ui.strong(&feed.name);
                        ui.label(egui::RichText::new(&feed.source).weak().small());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Remove").clicked() {
                                remove_idx = Some(idx);
                            }
                        });
                    });
                    ui.separator();
                }
            });

            if let Some(i) = remove_idx {
                self.config.feeds.remove(i);
                changed = true;
            }
            if changed {
                let _ = config::save_config(&self.config);
                self.trigger_sync(Some(ctx.clone()));
            }
        });
    }

    fn draw_streak_tab(&mut self, ctx: &egui::Context) {
        let today = Local::now().date_naive();
        let mut changed = false;
        let mut celebrate_origin: Option<egui::Pos2> = None;

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Daily Streak Settings");
                ui.label(
                    egui::RichText::new(
                        "Configure your daily streak tracker, streak freezes, and Windows reminder notifications.",
                    )
                    .weak(),
                );
                ui.add_space(10.0);

                // Section 1: Streak status & counters
                egui::Frame::group(ui.style())
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width().min(620.0));
                        ui.strong("Streak Tracker");
                        ui.add_space(6.0);

                        if ui
                            .checkbox(
                                &mut self.config.streak.enabled,
                                "Show daily streak reminder widget at the bottom-left of the Calendar",
                            )
                            .changed()
                        {
                            changed = true;
                        }

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Streak name:");
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut self.config.streak.name)
                                        .desired_width(240.0)
                                        .hint_text("Daily Streak"),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Current streak (days):");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut self.config.streak.current_streak)
                                        .range(0..=99_999),
                                )
                                .changed()
                            {
                                self.config.streak.best_streak = self
                                    .config
                                    .streak
                                    .best_streak
                                    .max(self.config.streak.current_streak);
                                self.config.streak.last_checked_date =
                                    Some(config::StreakConfig::date_key(today));
                                changed = true;
                            }

                            ui.add_space(12.0);
                            ui.label(
                                egui::RichText::new(format!(
                                    "Best: {} day{}",
                                    self.config.streak.best_streak,
                                    if self.config.streak.best_streak == 1 {
                                        ""
                                    } else {
                                        "s"
                                    }
                                ))
                                .weak(),
                            );
                        });

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Streak freezes available:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut self.config.streak.streak_freezes)
                                        .range(0..=999),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });

                        ui.add_space(4.0);
                        if ui
                            .checkbox(
                                &mut self.config.streak.auto_use_freeze,
                                "Automatically use a streak freeze if a day is missed",
                            )
                            .changed()
                        {
                            changed = true;
                        }

                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);

                        let done_today = self.config.streak.is_completed_today(today);
                        ui.horizontal(|ui| {
                            let status_label = if done_today {
                                egui::RichText::new("Today's status: Completed")
                                    .strong()
                                    .color(egui::Color32::from_rgb(76, 214, 122))
                            } else {
                                egui::RichText::new("Today's status: Not completed yet")
                                    .strong()
                                    .color(egui::Color32::from_rgb(255, 165, 72))
                            };
                            ui.label(status_label);
                            ui.add_space(12.0);

                            if done_today {
                                if ui.button("Undo Today").clicked() {
                                    self.config.streak.undo_today(today);
                                    changed = true;
                                }
                            } else {
                                let resp = ui.button("Mark Today Completed");
                                if resp.clicked() {
                                    if self.config.streak.mark_done_today(today) {
                                        self.streak_banner = None;
                                        celebrate_origin = Some(resp.rect.center());
                                        changed = true;
                                    }
                                }
                            }

                            if ui.button("Reset Streak to 0").clicked() {
                                self.config.streak.current_streak = 0;
                                self.config.streak.last_completed_date = None;
                                self.config.streak.last_checked_date =
                                    Some(config::StreakConfig::date_key(today));
                                self.streak_banner = Some("Streak reset to 0.".to_string());
                                changed = true;
                            }
                        });
                    });

                ui.add_space(12.0);

                // Section 2: System notifications
                egui::Frame::group(ui.style())
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width().min(620.0));
                        ui.strong("System Notification Alerts");
                        ui.add_space(6.0);

                        if ui
                            .checkbox(
                                &mut self.config.streak.notifications_enabled,
                                "Send Windows desktop notifications when today's streak is not done",
                            )
                            .changed()
                        {
                            changed = true;
                        }

                        ui.add_space(6.0);
                        ui.add_enabled_ui(self.config.streak.notifications_enabled, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Daily reminder time (24h):");
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut self.config.streak.reminder_hour)
                                            .range(0..=23)
                                            .fixed_decimals(0),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.label(":");
                                if ui
                                    .add(
                                        egui::DragValue::new(
                                            &mut self.config.streak.reminder_minute,
                                        )
                                        .range(0..=59)
                                        .fixed_decimals(0),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }

                                let h = self.config.streak.reminder_hour;
                                let m = self.config.streak.reminder_minute;
                                let (h12, ampm) = match h {
                                    0 => (12, "AM"),
                                    1..=11 => (h, "AM"),
                                    12 => (12, "PM"),
                                    _ => (h - 12, "PM"),
                                };
                                ui.label(
                                    egui::RichText::new(format!(
                                        "({h:02}:{m:02} / {h12}:{m:02} {ampm})"
                                    ))
                                    .weak()
                                    .small(),
                                );
                            });

                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label("Repeat alert every (minutes, 0 = once/day):");
                                if ui
                                    .add(
                                        egui::DragValue::new(
                                            &mut self.config.streak.repeat_interval_minutes,
                                        )
                                        .range(0..=720)
                                        .speed(5.0),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            });
                        });

                        ui.add_space(8.0);
                        if ui.button("Send Test Notification").clicked() {
                            let name = if self.config.streak.name.trim().is_empty() {
                                "Daily Streak"
                            } else {
                                self.config.streak.name.trim()
                            };
                            notifications::send_system_notification(
                                format!("TrayCal — {name} Alert"),
                                format!(
                                    "Test alert: your current streak is {} day(s) with {} freeze(s) available.",
                                    self.config.streak.current_streak,
                                    self.config.streak.streak_freezes
                                ),
                            );
                            self.streak_banner =
                                Some("Sent test Windows desktop notification!".to_string());
                        }
                    });

                if let Some(ref msg) = self.streak_banner {
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(msg).color(egui::Color32::from_rgb(140, 205, 255)),
                    );
                }
            });
        });

        if let Some(origin) = celebrate_origin {
            self.spawn_confetti(origin, 42);
        }
        if changed {
            self.save_streak_changes();
        }
    }

    fn draw_settings_tab(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Settings");
            ui.add_space(8.0);

            if ui
                .checkbox(
                    &mut self.autostart_enabled,
                    "Start automatically with Windows (starts hidden in system tray)",
                )
                .changed()
            {
                match autostart::set_enabled(self.autostart_enabled) {
                    Ok(()) => {
                        self.status_banner = Some(if self.autostart_enabled {
                            "Enabled Windows autostart.".to_string()
                        } else {
                            "Disabled Windows autostart.".to_string()
                        });
                    }
                    Err(err) => {
                        self.autostart_enabled = autostart::is_enabled();
                        self.status_banner = Some(err);
                    }
                }
            }

            let mut cfg_changed = false;
            if ui
                .checkbox(
                    &mut self.config.close_to_tray,
                    "Minimize to system tray when clicking the Close (X) button",
                )
                .changed()
            {
                cfg_changed = true;
            }

            if ui
                .checkbox(
                    &mut self.config.start_minimized,
                    "Always start minimized to system tray",
                )
                .changed()
            {
                cfg_changed = true;
            }

            if ui
                .checkbox(
                    &mut self.config.show_ph_holidays,
                    "Show official Philippine holidays (Regular & Special days)",
                )
                .changed()
            {
                cfg_changed = true;
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Background sync interval (minutes):");
                if ui
                    .add(
                        egui::DragValue::new(&mut self.config.refresh_interval_minutes)
                            .range(1..=240),
                    )
                    .changed()
                {
                    cfg_changed = true;
                }
            });

            if cfg_changed {
                let _ = config::save_config(&self.config);
            }

            if let Some(ref msg) = self.status_banner {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(msg).color(egui::Color32::LIGHT_BLUE));
            }

            ui.add_space(16.0);
            ui.separator();
            ui.label(
                egui::RichText::new(format!(
                    "Config location: {}",
                    config::config_path().display()
                ))
                .weak()
                .small(),
            );
        });
    }
}

fn draw_day_icons(
    painter: &egui::Painter,
    body_rect: egui::Rect,
    items: &[(&CalendarEvent, bool)],
) {
    if items.is_empty() || body_rect.width() <= 6.0 || body_rect.height() <= 6.0 {
        return;
    }

    let icon_size = (body_rect.width().min(body_rect.height()) * 0.48).clamp(13.0, 22.0);
    let gap = (icon_size * 0.32).clamp(4.0, 7.0);
    let max_slots = (((body_rect.width() + gap) / (icon_size + gap)).floor() as usize).clamp(1, 4);

    let mut shown_count = items.len().min(max_slots);
    let mut overflow = items.len().saturating_sub(shown_count);
    let mut show_badge = false;
    let badge_w = (icon_size * 1.2).max(22.0);

    if overflow > 0 {
        let max_with_badge =
            (((body_rect.width() - badge_w) / (icon_size + gap)).floor() as isize).max(0) as usize;
        if max_with_badge >= 1 {
            shown_count = max_with_badge.min(max_slots.saturating_sub(1)).max(1);
            overflow = items.len().saturating_sub(shown_count);
            show_badge = true;
        } else {
            shown_count = 1;
            overflow = items.len().saturating_sub(1);
            show_badge = false;
        }
    }

    let effective_badge_w = if show_badge { badge_w } else { 0.0 };
    let total_items = shown_count + usize::from(show_badge);
    let total_width = (shown_count as f32) * icon_size
        + effective_badge_w
        + (total_items.saturating_sub(1) as f32) * gap;

    let mut cursor_x = body_rect.center().x - total_width * 0.5;
    let center_y = body_rect.center().y;

    for (ev, is_done) in items.iter().take(shown_count) {
        let color = if *is_done {
            egui::Color32::from_rgb(56, 195, 102)
        } else {
            egui::Color32::from_rgb(ev.color[0], ev.color[1], ev.color[2])
        };
        let center = egui::pos2(cursor_x + icon_size * 0.5, center_y);
        if *is_done {
            draw_completed_task_icon(painter, center, icon_size, color);
        } else if ev.is_todo {
            draw_deadline_icon(painter, center, icon_size, color);
        } else {
            draw_event_icon(painter, center, icon_size, color);
        }
        cursor_x += icon_size + gap;
    }

    if show_badge {
        let badge_h = (icon_size * 0.85).max(14.0);
        let badge_rect = egui::Rect::from_center_size(
            egui::pos2(cursor_x + badge_w * 0.5, center_y),
            egui::vec2(badge_w, badge_h),
        );
        painter.rect(
            badge_rect,
            badge_h * 0.5,
            egui::Color32::from_rgba_unmultiplied(18, 22, 32, 180),
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 90)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("+{overflow}"),
            egui::FontId::proportional((badge_h * 0.65).clamp(9.0, 12.0)),
            egui::Color32::from_rgb(235, 240, 248),
        );
    } else if overflow > 0 {
        // Ultra-narrow cell fallback: small count dot at top-right of the single icon
        let badge_center = egui::pos2(
            body_rect.center().x + icon_size * 0.45,
            center_y - icon_size * 0.4,
        );
        painter.circle_filled(badge_center, 6.0, egui::Color32::from_rgb(35, 42, 56));
        painter.circle_stroke(
            badge_center,
            6.0,
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 110)),
        );
        painter.text(
            badge_center,
            egui::Align2::CENTER_CENTER,
            format!("{}", items.len()),
            egui::FontId::proportional(9.0),
            egui::Color32::WHITE,
        );
    }
}

/// Draws a crisp green circular checkmark badge for completed tasks on the calendar.
fn draw_completed_task_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    size: f32,
    color: egui::Color32,
) {
    let radius = size * 0.48;
    painter.circle_filled(
        center,
        radius,
        egui::Color32::from_rgba_unmultiplied(24, 62, 38, 220),
    );
    painter.circle_stroke(
        center,
        radius,
        egui::Stroke::new((size * 0.09).clamp(1.2, 1.8), color),
    );
    draw_checkmark_glyph(painter, center, size * 0.56, color, (size * 0.11).clamp(1.6, 2.3));
}

/// Draws a crisp vector checkmark centered at `center`.
fn draw_checkmark_glyph(
    painter: &egui::Painter,
    center: egui::Pos2,
    size: f32,
    color: egui::Color32,
    thickness: f32,
) {
    let p1 = egui::pos2(center.x - size * 0.40, center.y + size * 0.02);
    let p2 = egui::pos2(center.x - size * 0.10, center.y + size * 0.34);
    let p3 = egui::pos2(center.x + size * 0.42, center.y - size * 0.30);
    let stroke = egui::Stroke::new(thickness, color);
    painter.line_segment([p1, p2], stroke);
    painter.line_segment([p2, p3], stroke);
}

/// Draws a crisp vector flame icon for the bottom-left daily streak reminder.
fn draw_flame_icon(painter: &egui::Painter, center: egui::Pos2, size: f32, color: egui::Color32) {
    let s = size * 0.5;
    let outer = vec![
        egui::pos2(center.x, center.y - s * 0.98),
        egui::pos2(center.x + s * 0.45, center.y - s * 0.25),
        egui::pos2(center.x + s * 0.68, center.y + s * 0.30),
        egui::pos2(center.x + s * 0.42, center.y + s * 0.85),
        egui::pos2(center.x, center.y + s * 0.98),
        egui::pos2(center.x - s * 0.42, center.y + s * 0.85),
        egui::pos2(center.x - s * 0.68, center.y + s * 0.30),
        egui::pos2(center.x - s * 0.45, center.y - s * 0.25),
    ];
    painter.add(egui::Shape::convex_polygon(outer, color, egui::Stroke::NONE));

    let inner_color = egui::Color32::from_rgb(255, 232, 130);
    let inner = vec![
        egui::pos2(center.x, center.y - s * 0.18),
        egui::pos2(center.x + s * 0.30, center.y + s * 0.38),
        egui::pos2(center.x, center.y + s * 0.78),
        egui::pos2(center.x - s * 0.30, center.y + s * 0.38),
    ];
    painter.add(egui::Shape::convex_polygon(
        inner,
        inner_color,
        egui::Stroke::NONE,
    ));
}

/// Draws a crisp mini crystal/diamond icon for streak freezes.
fn draw_freeze_icon(painter: &egui::Painter, center: egui::Pos2, size: f32, color: egui::Color32) {
    let r = size * 0.5;
    let pts = vec![
        egui::pos2(center.x, center.y - r),
        egui::pos2(center.x + r * 0.75, center.y),
        egui::pos2(center.x, center.y + r),
        egui::pos2(center.x - r * 0.75, center.y),
    ];
    painter.add(egui::Shape::convex_polygon(pts, color, egui::Stroke::NONE));
}

/// Draws a crisp vector mini-calendar icon representing a pending task.
fn draw_event_icon(painter: &egui::Painter, center: egui::Pos2, size: f32, color: egui::Color32) {
    let half = size * 0.5;
    let ring_drop = size * 0.14;
    let box_rect = egui::Rect::from_min_max(
        egui::pos2(center.x - half, center.y - half + ring_drop),
        egui::pos2(center.x + half, center.y + half),
    );

    let r = (size * 0.18).round().clamp(2.0, 4.0) as u8;
    let dark_base = egui::Color32::from_rgba_unmultiplied(18, 22, 30, 195);
    let tint_fill = egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 36);

    // High-contrast body background (works on both dark and blue-selected cells)
    painter.rect_filled(box_rect, egui::CornerRadius::same(r), dark_base);
    painter.rect_filled(box_rect, egui::CornerRadius::same(r), tint_fill);

    // Top colored header strip
    let header_h = (box_rect.height() * 0.34).max(3.5);
    let header_rect = egui::Rect::from_min_max(
        box_rect.min,
        egui::pos2(box_rect.max.x, box_rect.min.y + header_h),
    );
    painter.rect_filled(
        header_rect,
        egui::CornerRadius {
            nw: r,
            ne: r,
            sw: 0,
            se: 0,
        },
        color,
    );

    // Outer border
    painter.rect_stroke(
        box_rect,
        egui::CornerRadius::same(r),
        egui::Stroke::new((size * 0.08).clamp(1.1, 1.7), color),
        egui::StrokeKind::Inside,
    );

    // Two top binding rings
    let ring_stroke = egui::Stroke::new((size * 0.10).clamp(1.3, 2.0), color);
    let ring_offset_x = size * 0.22;
    let ring_top = center.y - half;
    let ring_bot = box_rect.min.y + size * 0.08;
    for dir in [-1.0_f32, 1.0_f32] {
        let rx = center.x + dir * ring_offset_x;
        painter.line_segment([egui::pos2(rx, ring_top), egui::pos2(rx, ring_bot)], ring_stroke);
    }

    // Center accent dot inside calendar body
    let dot_center = egui::pos2(
        center.x,
        box_rect.min.y + header_h + (box_rect.height() - header_h) * 0.5,
    );
    painter.circle_filled(dot_center, (size * 0.13).clamp(1.8, 3.0), color);
}

/// Draws a crisp vector flag icon representing a deadline / VTODO task.
fn draw_deadline_icon(painter: &egui::Painter, center: egui::Pos2, size: f32, color: egui::Color32) {
    let pole_x = center.x - size * 0.28;
    let top_y = center.y - size * 0.44;
    let bot_y = center.y + size * 0.44;

    // Flagpole
    let pole_stroke = egui::Stroke::new((size * 0.11).clamp(1.5, 2.2), color);
    painter.line_segment(
        [egui::pos2(pole_x, top_y), egui::pos2(pole_x, bot_y)],
        pole_stroke,
    );

    // Base foot
    painter.line_segment(
        [
            egui::pos2(pole_x - size * 0.13, bot_y),
            egui::pos2(pole_x + size * 0.16, bot_y),
        ],
        egui::Stroke::new((size * 0.10).clamp(1.3, 1.8), color),
    );

    // Pennant flag
    let flag_tip = egui::pos2(center.x + size * 0.40, top_y + size * 0.24);
    let flag_bot = egui::pos2(pole_x, top_y + size * 0.48);
    painter.add(egui::Shape::convex_polygon(
        vec![egui::pos2(pole_x, top_y), flag_tip, flag_bot],
        color,
        egui::Stroke::NONE,
    ));
}

/// Draws a right-sidebar task pill with a right-side checkmark button.
/// Returns `Some(button_center)` when the checkmark button is clicked.
fn draw_task_card(ui: &mut egui::Ui, ev: &CalendarEvent, is_completed: bool) -> Option<egui::Pos2> {
    let green_accent = egui::Color32::from_rgb(64, 210, 114);
    let accent = if is_completed {
        green_accent
    } else {
        egui::Color32::from_rgb(ev.color[0], ev.color[1], ev.color[2])
    };

    let mut frame = egui::Frame::group(ui.style())
        .inner_margin(8.0)
        .corner_radius(6.0);
    if is_completed {
        frame = frame
            .fill(egui::Color32::from_rgb(22, 54, 34))
            .stroke(egui::Stroke::new(
                1.2_f32,
                egui::Color32::from_rgb(56, 178, 96),
            ));
    }

    let mut clicked_origin: Option<egui::Pos2> = None;

    frame.show(ui, |ui| {
        let total_w = ui.available_width();
        ui.set_width(total_w);
        let btn_size = 26.0;
        let text_col_w = (total_w - btn_size - 10.0).max(80.0);

        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(text_col_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_max_width(text_col_w);
                    ui.horizontal(|ui| {
                        let tag = if is_completed { "DONE" } else { "TASK" };
                        ui.label(egui::RichText::new(tag).small().strong().color(accent));
                        let feed_text = egui::RichText::new(&ev.feed_name).small();
                        ui.label(if is_completed {
                            feed_text.color(egui::Color32::from_rgb(122, 190, 145))
                        } else {
                            feed_text.weak()
                        });
                    });

                    let title = egui::RichText::new(&ev.summary).strong();
                    ui.label(if is_completed {
                        title
                            .strikethrough()
                            .color(egui::Color32::from_rgb(138, 228, 168))
                    } else {
                        title
                    });

                    let time_str = if ev.all_day {
                        format!("{} (All day)", ev.start.format("%a, %b %d"))
                    } else if let Some(end) = ev.end {
                        format!(
                            "{} • {} – {}",
                            ev.start.format("%a, %b %d"),
                            ev.start.format("%H:%M"),
                            end.format("%H:%M")
                        )
                    } else {
                        ev.start.format("%a, %b %d • %H:%M").to_string()
                    };
                    let time_rich = egui::RichText::new(time_str).small();
                    ui.label(if is_completed {
                        time_rich
                            .strikethrough()
                            .color(egui::Color32::from_rgb(112, 180, 136))
                    } else {
                        time_rich
                    });

                    if !ev.location.is_empty() {
                        let loc = egui::RichText::new(format!("Location: {}", ev.location)).small();
                        ui.label(if is_completed {
                            loc.strikethrough()
                                .color(egui::Color32::from_rgb(100, 162, 124))
                        } else {
                            loc.weak()
                        });
                    }
                    if !ev.description.is_empty() {
                        let preview: String = ev.description.chars().take(120).collect();
                        let desc = egui::RichText::new(preview).small();
                        ui.label(if is_completed {
                            desc.strikethrough()
                                .color(egui::Color32::from_rgb(95, 152, 118))
                        } else {
                            desc.weak()
                        });
                    }
                },
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(btn_size, btn_size), egui::Sense::click());
                let painter = ui.painter();
                let center = rect.center();
                let radius = btn_size * 0.46;

                let (circle_fill, circle_stroke, check_color) = if is_completed {
                    (
                        if resp.hovered() {
                            egui::Color32::from_rgb(66, 214, 114)
                        } else {
                            egui::Color32::from_rgb(46, 185, 92)
                        },
                        egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(112, 238, 154)),
                        egui::Color32::WHITE,
                    )
                } else if resp.hovered() {
                    (
                        egui::Color32::from_rgba_unmultiplied(56, 195, 102, 42),
                        egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(76, 210, 118)),
                        egui::Color32::from_rgb(122, 232, 158),
                    )
                } else {
                    (
                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                        egui::Stroke::new(1.3_f32, egui::Color32::from_rgb(120, 128, 140)),
                        egui::Color32::from_rgba_unmultiplied(180, 190, 204, 115),
                    )
                };

                painter.circle_filled(center, radius, circle_fill);
                painter.circle_stroke(center, radius, circle_stroke);
                draw_checkmark_glyph(painter, center, radius * 1.15, check_color, 2.0);

                let resp = resp.on_hover_text(if is_completed {
                    "Mark as incomplete"
                } else {
                    "Mark task complete"
                });

                if resp.clicked() {
                    clicked_origin = Some(center);
                }
            });
        });
    });
    ui.add_space(4.0);
    clicked_origin
}

fn holiday_color(kind: HolidayKind) -> egui::Color32 {
    match kind {
        HolidayKind::Regular => egui::Color32::from_rgb(248, 198, 62),
        HolidayKind::SpecialNonWorking => egui::Color32::from_rgb(82, 205, 224),
        HolidayKind::SpecialWorking => egui::Color32::from_rgb(168, 178, 204),
    }
}

/// Draws a crisp 5-point vector star using 5 convex arms.
fn draw_holiday_star_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    outer_r: f32,
    color: egui::Color32,
) {
    let inner_r = outer_r * 0.42;
    let step = std::f32::consts::TAU / 5.0;
    let start_angle = -std::f32::consts::FRAC_PI_2;

    for i in 0..5 {
        let a_outer = start_angle + (i as f32) * step;
        let a_prev = a_outer - step * 0.5;
        let a_next = a_outer + step * 0.5;

        let p_prev = egui::pos2(
            center.x + a_prev.cos() * inner_r,
            center.y + a_prev.sin() * inner_r,
        );
        let p_outer = egui::pos2(
            center.x + a_outer.cos() * outer_r,
            center.y + a_outer.sin() * outer_r,
        );
        let p_next = egui::pos2(
            center.x + a_next.cos() * inner_r,
            center.y + a_next.sin() * inner_r,
        );

        painter.add(egui::Shape::convex_polygon(
            vec![center, p_prev, p_outer, p_next],
            color,
            egui::Stroke::NONE,
        ));
    }
}

/// Draws a distinct non-task holiday banner card in the right sidebar.
fn draw_holiday_card(ui: &mut egui::Ui, hol: &Holiday) {
    let accent = holiday_color(hol.kind);
    let fill = match hol.kind {
        HolidayKind::Regular => egui::Color32::from_rgb(48, 40, 24),
        HolidayKind::SpecialNonWorking => egui::Color32::from_rgb(22, 42, 48),
        HolidayKind::SpecialWorking => egui::Color32::from_rgb(32, 35, 44),
    };

    egui::Frame::group(ui.style())
        .inner_margin(8.0)
        .corner_radius(6.0)
        .fill(fill)
        .stroke(egui::Stroke::new(
            1.1_f32,
            egui::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 150),
        ))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (star_rect, _) =
                    ui.allocate_exact_size(egui::vec2(13.0, 13.0), egui::Sense::hover());
                draw_holiday_star_icon(ui.painter(), star_rect.center(), 5.8, accent);
                ui.label(
                    egui::RichText::new(hol.kind.badge_label())
                        .small()
                        .strong()
                        .color(accent),
                );
                ui.label(egui::RichText::new("PH").small().weak());
            });
            ui.label(egui::RichText::new(hol.name).strong());
            ui.label(
                egui::RichText::new(format!("{} (All day)", hol.date.format("%a, %b %d"))).small(),
            );
        });
    ui.add_space(4.0);
}
