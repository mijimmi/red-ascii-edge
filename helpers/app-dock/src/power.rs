//! Sleep, lock, restart and shut down. Nothing is forced: Windows still lets apps ask about unsaved work.
use std::path::Path;
use std::thread;
use std::time::Duration;

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_SUCCESS, HANDLE};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::{
    ExitWindowsEx, LockWorkStation, EWX_POWEROFF, EWX_REBOOT, SHTDN_REASON_FLAG_PLANNED,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// The key the installed widget sends along. Made once, kept in the data folder.
pub fn load_key(data_dir: &Path) -> String {
    let file = data_dir.join("power-key.txt");
    if let Ok(k) = std::fs::read_to_string(&file) {
        if k.trim().len() >= 32 {
            return k.trim().to_string();
        }
    }
    let mut raw = [0u8; 24];
    if getrandom::fill(&mut raw).is_err() {
        return String::new();
    }
    let key: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let _ = std::fs::create_dir_all(data_dir);
    let _ = std::fs::write(&file, &key);
    key
}

/// Only the widget (by key) or the helper's own page (by origin) may use the power buttons.
/// Other web pages can reach this port too, and they have neither.
pub fn allowed(own_key: &str, sent_key: Option<&str>, origin: Option<&str>, port: u16) -> bool {
    let own_page = origin.is_some_and(|o| {
        o == format!("http://127.0.0.1:{port}") || o == format!("http://localhost:{port}")
    });
    own_page || (!own_key.is_empty() && sent_key == Some(own_key))
}

/// Starts the action a moment later, so the widget still gets its answer.
pub fn run(id: &str, dry: bool) -> Result<&'static str, &'static str> {
    let label = match id {
        "sleep" => "Going to sleep",
        "lock" => "Locking",
        "restart" => "Restarting",
        "shutdown" => "Shutting down",
        _ => return Err("Unknown power action."),
    };
    if dry {
        return Ok(label);
    }
    if id != "lock" && !unsafe { enable_shutdown_privilege() } {
        return Err("Windows does not allow this here.");
    }
    let id = id.to_string();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(700));
        unsafe {
            match id.as_str() {
                "sleep" => {
                    let _ = SetSuspendState(0, 0, 0);
                }
                "lock" => {
                    let _ = LockWorkStation();
                }
                "restart" => {
                    let _ = ExitWindowsEx(EWX_REBOOT, SHTDN_REASON_FLAG_PLANNED);
                }
                "shutdown" => {
                    let _ = ExitWindowsEx(EWX_POWEROFF, SHTDN_REASON_FLAG_PLANNED);
                }
                _ => {}
            }
        }
    });
    Ok(label)
}

unsafe fn enable_shutdown_privilege() -> bool {
    let mut token = HANDLE::default();
    if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token).is_err() {
        return false;
    }
    let mut tp = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES { Attributes: SE_PRIVILEGE_ENABLED, ..Default::default() }],
    };
    let ok = LookupPrivilegeValueW(None, w!("SeShutdownPrivilege"), &mut tp.Privileges[0].Luid).is_ok()
        && AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None).is_ok()
        && GetLastError() == ERROR_SUCCESS;
    let _ = CloseHandle(token);
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_widget_and_own_page_may_ask() {
        let own = Some("http://127.0.0.1:47865");
        assert!(allowed("k", None, own, 47865));
        assert!(allowed("k", Some("k"), Some("null"), 47865));
        assert!(!allowed("k", Some("x"), Some("null"), 47865));
        assert!(!allowed("k", None, None, 47865));
        assert!(!allowed("k", None, Some("https://example.com"), 47865));
        assert!(!allowed("", Some(""), None, 47865));
    }

    #[test]
    fn only_known_actions() {
        for id in ["sleep", "lock", "restart", "shutdown"] {
            assert!(run(id, true).is_ok());
        }
        assert!(run("format", true).is_err());
    }
}
