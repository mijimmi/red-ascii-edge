#![windows_subsystem = "windows"]

mod icons;
mod server;
mod tracker;

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::thread;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    INFINITE,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetTimer, TranslateMessage, EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_NAMECHANGE, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MINIMIZESTART, HWND_MESSAGE, MSG, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_CLOSE, WM_DESTROY, WM_TIMER, WNDCLASSW,
};

use icons::IconCache;
use server::HttpServer;
use tracker::WindowTracker;

const PORT: u16 = 47865;
const TIMER_DEBOUNCE: usize = 1;
const TIMER_SYNC: usize = 2;

static TRACKER: OnceLock<Arc<WindowTracker>> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn resolve_home_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("widget").is_dir() {
                return dir.to_path_buf();
            }
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        return PathBuf::from(profile).join("icue-app-dock");
    }
    PathBuf::from(".")
}

unsafe extern "system" fn win_event_cb(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != 0 || id_child != 0 {
        return;
    }
    if let Some(tracker) = TRACKER.get() {
        if event == EVENT_SYSTEM_FOREGROUND && !hwnd.0.is_null() {
            tracker.on_foreground(hwnd);
        } else {
            tracker.mark_dirty();
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            if let Some(tracker) = TRACKER.get() {
                if wparam.0 == TIMER_DEBOUNCE {
                    tracker.tick();
                } else if wparam.0 == TIMER_SYNC {
                    tracker.periodic_refresh();
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    let quit_flag = std::env::args().any(|a| a.eq_ignore_ascii_case("--quit"));
    let quit_name = wide("Local\\iCUEAppDockHelperQuit");

    if quit_flag {
        unsafe {
            if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(quit_name.as_ptr())) {
                let _ = SetEvent(ev);
                let _ = CloseHandle(ev);
            }
        }
        return;
    }

    unsafe {
        let mutex_name = wide("Local\\iCUEAppDockHelperMutex");
        let Ok(mutex) = CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr())) else {
            return;
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(mutex);
            return;
        }

        let Ok(quit_ev) = CreateEventW(None, false, false, PCWSTR(quit_name.as_ptr())) else {
            let _ = CloseHandle(mutex);
            return;
        };

        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let home = resolve_home_dir();
        let data_dir = home.join("data");
        let icons = Arc::new(IconCache::new(data_dir.join("icons")));
        let tracker = Arc::new(WindowTracker::new(Arc::clone(&icons), &data_dir));
        let _ = TRACKER.set(Arc::clone(&tracker));

        let srv = HttpServer::new(PORT, Arc::clone(&tracker), Arc::clone(&icons), home.join("widget"));
        if srv.start().is_err() {
            CoUninitialize();
            let _ = CloseHandle(quit_ev);
            let _ = CloseHandle(mutex);
            return;
        }

        let cls_name = wide("iCUEAppDockHelperWindow");
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(msg_hwnd) = CreateWindowExW(
            Default::default(),
            PCWSTR(cls_name.as_ptr()),
            PCWSTR::null(),
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinst.into()),
            None,
        ) else {
            srv.stop();
            CoUninitialize();
            let _ = CloseHandle(quit_ev);
            let _ = CloseHandle(mutex);
            return;
        };

        let mut hooks = Vec::new();
        let hook_flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        for (min, max) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
        ] {
            let h = SetWinEventHook(min, max, None, Some(win_event_cb), 0, 0, hook_flags);
            if !h.is_invalid() {
                hooks.push(h);
            }
        }

        let _ = SetTimer(Some(msg_hwnd), TIMER_DEBOUNCE, 80, None);
        let _ = SetTimer(Some(msg_hwnd), TIMER_SYNC, 2500, None);

        // Background watcher for --quit signal
        let hwnd_raw = msg_hwnd.0 as isize;
        let ev_raw = quit_ev.0 as isize;
        thread::spawn(move || {
            let ev = windows::Win32::Foundation::HANDLE(ev_raw as *mut std::ffi::c_void);
            WaitForSingleObject(ev, INFINITE);
            let _ = PostMessageW(Some(HWND(hwnd_raw as *mut std::ffi::c_void)), WM_CLOSE, WPARAM(0), LPARAM(0));
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        for h in hooks {
            let _ = UnhookWinEvent(h);
        }
        tracker.save_recent_now();
        srv.stop();
        CoUninitialize();
        let _ = CloseHandle(quit_ev);
        let _ = CloseHandle(mutex);
    }
}
