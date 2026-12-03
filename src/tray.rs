//! System tray icon and context menu setup.
//! Generates a crisp 32x32 calendar icon procedurally so the binary is 100% self-contained.

use tray_icon::menu::{Menu, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

pub struct TrayHandles {
    pub _tray_icon: TrayIcon,
    pub show_id: MenuId,
    pub refresh_id: MenuId,
    pub quit_id: MenuId,
}

fn generate_calendar_icon_rgba() -> Vec<u8> {
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];

    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) * 4;
            let in_box = (2..30).contains(&x) && (3..30).contains(&y);
            if !in_box {
                continue;
            }

            // Rounded corner cutout
            let corner = (x == 2 || x == 29) && (y == 3 || y == 29);
            if corner {
                continue;
            }

            // Top red header bar
            if y <= 10 {
                rgba[idx] = 220;
                rgba[idx + 1] = 56;
                rgba[idx + 2] = 68;
                rgba[idx + 3] = 255;
            } else if x == 2 || x == 29 || y == 29 {
                // Subtle dark border
                rgba[idx] = 70;
                rgba[idx + 1] = 78;
                rgba[idx + 2] = 92;
                rgba[idx + 3] = 255;
            } else {
                // White calendar body with 3x2 subtle grid squares
                let is_dot = ((7..=10).contains(&x) || (14..=17).contains(&x) || (21..=24).contains(&x))
                    && ((14..=17).contains(&y) || (21..=24).contains(&y));
                if is_dot {
                    rgba[idx] = 58;
                    rgba[idx + 1] = 115;
                    rgba[idx + 2] = 225;
                    rgba[idx + 3] = 255;
                } else {
                    rgba[idx] = 248;
                    rgba[idx + 1] = 250;
                    rgba[idx + 2] = 252;
                    rgba[idx + 3] = 255;
                }
            }
        }
    }

    rgba
}

pub fn create_tray() -> Result<TrayHandles, String> {
    let menu = Menu::new();
    let show_item = MenuItem::new("Open TrayCal", true, None);
    let refresh_item = MenuItem::new("Refresh Feeds Now", true, None);
    let quit_item = MenuItem::new("Quit", true, None);

    let show_id = show_item.id().clone();
    let refresh_id = refresh_item.id().clone();
    let quit_id = quit_item.id().clone();

    menu.append_items(&[
        &show_item,
        &refresh_item,
        &PredefinedMenuItem::separator(),
        &quit_item,
    ])
    .map_err(|e| format!("Failed to build tray menu: {e}"))?;

    let icon = Icon::from_rgba(generate_calendar_icon_rgba(), 32, 32)
        .map_err(|e| format!("Failed to build tray icon: {e}"))?;

    let tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("TrayCal — iCal Desktop Calendar")
        .with_icon(icon)
        .build()
        .map_err(|e| format!("Failed to create tray icon: {e}"))?;

    Ok(TrayHandles {
        _tray_icon: tray_icon,
        show_id,
        refresh_id,
        quit_id,
    })
}
