#![windows_subsystem = "windows"]

mod art;
mod art_input;
mod icons;
mod power;
mod search;
mod server;
mod tracker;
mod wooting;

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
    WINEVENT_SKIPOWNPROCESS, WM_CLOSE, WM_DESTROY, WM_HOTKEY, WM_TIMER, WNDCLASSW,
};

use art::ArtController;
use icons::IconCache;
use server::HttpServer;
use tracker::WindowTracker;
use wooting::WootingController;

const PORT: u16 = 47865;
/// Set to another port to try a second copy next to the real one. Its power buttons then do nothing.
const TEST_PORT: &str = "APPDOCK_TEST_PORT";
const TIMER_DEBOUNCE: usize = 1;
const TIMER_SYNC: usize = 2;
const TIMER_WOOT: usize = 3;

static TRACKER: OnceLock<Arc<WindowTracker>> = OnceLock::new();
static ART: OnceLock<Arc<ArtController>> = OnceLock::new();
static WOOTING: OnceLock<Arc<WootingController>> = OnceLock::new();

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
            if let Some(art) = ART.get() {
                art.refresh();
            }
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
                    if let Some(art) = ART.get() {
                        art.refresh();
                    }
                } else if wparam.0 == TIMER_WOOT {
                    if let Some(woot) = WOOTING.get() {
                        woot.poll_light();
                    }
                }
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            search::toggle();
            LRESULT(0)
        }
        search::WM_SET_HOTKEY => LRESULT(search::apply_hotkey(hwnd, wparam.0) as isize),
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    let quit_flag = std::env::args().any(|a| a.eq_ignore_ascii_case("--quit"));
    let test_port = std::env::var(TEST_PORT).ok().and_then(|p| p.parse::<u16>().ok()).filter(|p| *p != PORT);
    let tag = test_port.map(|p| p.to_string()).unwrap_or_default();
    let quit_name = wide(&format!("Local\\iCUEAppDockHelperQuit{tag}"));

    if quit_flag {
        unsafe {
            if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(quit_name.as_ptr())) {
                let _ = SetEvent(ev);
                let _ = CloseHandle(ev);
            }
        }
        return;
    }

    if std::env::args().any(|a| a == "--search") {
        search::main(&resolve_home_dir().join("data"), test_port.unwrap_or(PORT));
        return;
    }

    unsafe {
        let mutex_name = wide(&format!("Local\\iCUEAppDockHelperMutex{tag}"));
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
        let art_home = std::env::var("USERPROFILE")
            .map(|p| PathBuf::from(p).join("icue-art-mode"))
            .unwrap_or_else(|_| home.clone());
        let art_ctrl = ArtController::new(&art_home.join("data"));
        let _ = ART.set(Arc::clone(&art_ctrl));

        let woot_home = std::env::var("USERPROFILE")
            .map(|p| PathBuf::from(p).join("icue-wootility"))
            .unwrap_or_else(|_| home.clone());
        let woot_ctrl = WootingController::new(&woot_home.join("data"));
        let _ = WOOTING.set(Arc::clone(&woot_ctrl));

        let icons = Arc::new(IconCache::new(data_dir.join("icons")));
        let tracker = Arc::new(WindowTracker::new(Arc::clone(&icons), &data_dir));
        let _ = TRACKER.set(Arc::clone(&tracker));

        let srv = HttpServer::new(
            test_port.unwrap_or(PORT),
            Arc::clone(&tracker),
            Arc::clone(&icons),
            Arc::clone(&art_ctrl),
            Arc::clone(&woot_ctrl),
            home.join("widget"),
            art_home.join("widget"),
            woot_home.join("widget"),
            power::load_key(&data_dir),
            test_port.is_some(),
        );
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

        search::init(&data_dir, msg_hwnd);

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
        let _ = SetTimer(Some(msg_hwnd), TIMER_WOOT, 10000, None);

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
        art_ctrl.release_all();
        tracker.save_recent_now();
        srv.stop();
        CoUninitialize();
        let _ = CloseHandle(quit_ev);
        let _ = CloseHandle(mutex);
    }
}
