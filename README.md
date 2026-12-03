# TrayCal

A lightweight native Rust desktop calendar and deadline tracker built for Windows with minimal RAM overhead.

## Features
- **Native Rust UI (`eframe`/`egui`)**: Avoids Electron/WebView2 memory bloat and compiles to a single self-contained `.exe`.
- **iCal (`.ics`) Sync**: Subscribe to `https://` / `webcal://` feeds (Google Calendar, Canvas/LMS, Outlook, Apple iCloud) or local `.ics` files, with automatic offline caching in `%APPDATA%\TrayCal\`.
- **Events & Deadlines (`VEVENT` + `VTODO`)**: Monthly calendar grid alongside a 14-day upcoming deadlines sidebar, plus basic recurring event (`RRULE`) support.
- **Close to System Tray**: Clicking the window's Close (`X`) button hides TrayCal to the Windows system tray instead of exiting. Left-click the tray icon to reopen, or right-click to refresh or quit.
- **Autostart with Windows**: Toggleable in **Settings** — writes a per-user entry to `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` with `--minimized` (no administrator rights required).

## Option 1: Build Locally on Windows
1. Install Rust via [rustup.rs](https://rustup.rs/) (choose the default MSVC toolchain).
2. Extract this folder, open PowerShell or Command Prompt inside `traycal/`, and run:
   ```powershell
   cargo build --release
   ```
3. Your standalone executable will be at:
   ```text
   target\release\traycal.exe
   ```
   You can move `traycal.exe` anywhere (e.g., `C:\Tools\TrayCal\traycal.exe`), run it, and enable **Start automatically with Windows** in Settings.

## Option 2: Build Automatically on GitHub Actions (No Local Rust Needed)
1. Push this folder to a GitHub repository.
2. Go to the **Actions** tab and run **Build Windows Executable** (or push to `main`).
3. Download the compiled `traycal-windows-x64` artifact containing `traycal.exe`.
