#![windows_subsystem = "windows"]

mod external;
mod monitor;
mod server;
mod steam;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    INFINITE,
};

use monitor::GameMonitor;
use server::HttpServer;

const PORT: u16 = 47870;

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
        return PathBuf::from(profile).join("icue-game-deck");
    }
    PathBuf::from(".")
}

fn main() {
    let quit_flag = std::env::args().any(|a| a.eq_ignore_ascii_case("--quit"));
    let test_port = std::env::var("GAMEDECK_TEST_PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|p| *p != PORT);
    let tag = test_port.map(|p| p.to_string()).unwrap_or_default();
    let quit_name = wide(&format!("Local\\iCUEGameDeckHelperQuit{tag}"));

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
        let mutex_name = wide(&format!("Local\\iCUEGameDeckHelperMutex{tag}"));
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
        let monitor = GameMonitor::new(&data_dir);
        let srv = HttpServer::new(test_port.unwrap_or(PORT), Arc::clone(&monitor), home.join("widget"));
        if srv.start().is_err() {
            CoUninitialize();
            let _ = CloseHandle(quit_ev);
            let _ = CloseHandle(mutex);
            return;
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stop_poll = Arc::clone(&stop);
        let mon_poll = Arc::clone(&monitor);
        let poll_handle = thread::spawn(move || {
            while !stop_poll.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(2500));
                if stop_poll.load(Ordering::Relaxed) {
                    break;
                }
                mon_poll.poll(false);
            }
        });

        let _ = WaitForSingleObject(quit_ev, INFINITE);

        stop.store(true, Ordering::Relaxed);
        srv.stop();
        let _ = poll_handle.join();
        CoUninitialize();
        let _ = CloseHandle(quit_ev);
        let _ = CloseHandle(mutex);
    }
}
