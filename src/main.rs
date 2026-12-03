#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod config;
mod holidays;
mod ical;
mod notifications;
mod tray;

use app::TrayCalApp;
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tray_icon::menu::MenuEvent;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

const WINDOW_TITLE: &str = "TrayCal";

/// On Windows, eframe stops pumping redraw events while a window is hidden (`Visible(false)`).
/// Calling Win32 `ShowWindow` + `SetForegroundWindow` directly ensures clicking the tray icon
/// reliably restores the window immediately.
#[cfg(windows)]
fn win32_show_main_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    let mut title_wide: Vec<u16> = WINDOW_TITLE.encode_utf16().collect();
    title_wide.push(0);

    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title_wide.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_SHOW);
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(not(windows))]
fn win32_show_main_window() {}

struct MainWrapper {
    inner: TrayCalApp,
    tray: Option<tray::TrayHandles>,
    initial_hide_applied: bool,
    pending_show: Arc<AtomicBool>,
    pending_refresh: Arc<AtomicBool>,
    pending_quit: Arc<AtomicBool>,
}

impl eframe::App for MainWrapper {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Apply initial --minimized state on the first frame
        if !self.initial_hide_applied {
            self.initial_hide_applied = true;
            if !self.inner.window_visible {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }

        // Intercept close (X) button and hide to tray instead of quitting
        if ctx.input(|i| i.viewport().close_requested())
            && self.inner.config.close_to_tray
            && !self.inner.force_quit
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.inner.window_visible = false;
        }

        // Handle actions signaled by the tray listener thread
        if self.pending_show.swap(false, Ordering::SeqCst) {
            self.inner.window_visible = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if self.pending_refresh.swap(false, Ordering::SeqCst) {
            self.inner.trigger_sync(Some(ctx.clone()));
        }
        if self.pending_quit.swap(false, Ordering::SeqCst) {
            self.inner.force_quit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        // Periodic background iCal refresh
        self.inner.poll_background_refresh(ctx);

        // Only draw UI widgets when visible to keep background CPU/RAM minimal
        if self.inner.window_visible {
            self.inner.draw_ui(ctx);
        }

        // Low-frequency wake-up so background refresh runs even while idle
        ctx.request_repaint_after(Duration::from_secs(30));
    }
}

fn main() -> eframe::Result<()> {
    let start_minimized = std::env::args().any(|a| a == "--minimized");

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(WINDOW_TITLE)
            .with_inner_size([920.0, 600.0])
            .with_min_inner_size([640.0, 440.0])
            .with_visible(!start_minimized),
        ..Default::default()
    };

    eframe::run_native(
        WINDOW_TITLE,
        native_options,
        Box::new(move |cc| {
            let tray = tray::create_tray().ok();

            let pending_show = Arc::new(AtomicBool::new(false));
            let pending_refresh = Arc::new(AtomicBool::new(false));
            let pending_quit = Arc::new(AtomicBool::new(false));

            if let Some(ref handles) = tray {
                let show_id = handles.show_id.clone();
                let refresh_id = handles.refresh_id.clone();
                let quit_id = handles.quit_id.clone();

                let p_show = Arc::clone(&pending_show);
                let p_refresh = Arc::clone(&pending_refresh);
                let p_quit = Arc::clone(&pending_quit);
                let ctx_clone = cc.egui_ctx.clone();

                // Lightweight event thread that wakes the window from system tray clicks
                std::thread::spawn(move || loop {
                    if let Ok(event) = TrayIconEvent::receiver().try_recv() {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            p_show.store(true, Ordering::SeqCst);
                            win32_show_main_window();
                            ctx_clone.send_viewport_cmd_to(
                                egui::ViewportId::ROOT,
                                egui::ViewportCommand::Visible(true),
                            );
                            ctx_clone.request_repaint();
                        }
                    }

                    if let Ok(menu_event) = MenuEvent::receiver().try_recv() {
                        if menu_event.id == show_id {
                            p_show.store(true, Ordering::SeqCst);
                            win32_show_main_window();
                            ctx_clone.send_viewport_cmd_to(
                                egui::ViewportId::ROOT,
                                egui::ViewportCommand::Visible(true),
                            );
                            ctx_clone.request_repaint();
                        } else if menu_event.id == refresh_id {
                            p_refresh.store(true, Ordering::SeqCst);
                            ctx_clone.request_repaint();
                        } else if menu_event.id == quit_id {
                            p_quit.store(true, Ordering::SeqCst);
                            win32_show_main_window();
                            ctx_clone.send_viewport_cmd_to(
                                egui::ViewportId::ROOT,
                                egui::ViewportCommand::Close,
                            );
                            ctx_clone.request_repaint();
                            break;
                        }
                    }

                    std::thread::sleep(Duration::from_millis(80));
                });
            }

            Ok(Box::new(MainWrapper {
                inner: TrayCalApp::new(start_minimized),
                tray,
                initial_hide_applied: false,
                pending_show,
                pending_refresh,
                pending_quit,
            }))
        }),
    )
}
