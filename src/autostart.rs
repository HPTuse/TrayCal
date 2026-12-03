//! Manages Windows per-user autostart via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//! No administrator privileges are required.

const APP_REG_NAME: &str = "TrayCal";

#[cfg(windows)]
pub fn is_enabled() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(run_key) = hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run") else {
        return false;
    };
    run_key.get_value::<String, _>(APP_REG_NAME).is_ok()
}

#[cfg(windows)]
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let run_key = hkcu
        .open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", KEY_SET_VALUE)
        .map_err(|e| format!("Could not open Windows Run registry key: {e}"))?;

    if enabled {
        let exe_path = std::env::current_exe()
            .map_err(|e| format!("Could not determine executable path: {e}"))?;
        let command = format!("\"{}\" --minimized", exe_path.display());
        run_key
            .set_value(APP_REG_NAME, &command)
            .map_err(|e| format!("Failed to register autostart: {e}"))?;
    } else {
        match run_key.delete_value(APP_REG_NAME) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Failed to remove autostart: {e}")),
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn is_enabled() -> bool {
    false
}

#[cfg(not(windows))]
pub fn set_enabled(_enabled: bool) -> Result<(), String> {
    Err("Windows registry autostart is only available on Windows.".to_string())
}
