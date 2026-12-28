//! The icon next to the clock, with its small menu.
use common::wide;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::{LibraryLoader::GetModuleHandleW, Registry::*};
use windows_sys::Win32::UI::{Shell::*, WindowsAndMessaging::*};

const TOUCHED: u32 = WM_APP + 2;
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "AudioDeckHelper";
static TASKBAR: AtomicU32 = AtomicU32::new(0); // sent when Explorer starts again and has forgotten all icons

pub fn open(url: &str) { unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), null(), null(), SW_SHOWNORMAL); } }

fn starts_with_windows() -> bool { unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(NAME).as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), null_mut()) == 0 } }
fn toggle_start() {
    unsafe {
        if starts_with_windows() { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(NAME).as_ptr()); return; }
        let exe = wide(&format!("\"{}\"", std::env::current_exe().unwrap_or_default().display()));
        RegSetKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(NAME).as_ptr(), REG_SZ, exe.as_ptr() as *const _, exe.len() as u32 * 2);
    }
}
unsafe fn icon(w: HWND, what: NOTIFY_ICON_MESSAGE) {
    let mut n: NOTIFYICONDATAW = std::mem::zeroed();
    (n.cbSize, n.hWnd, n.uID, n.uFlags, n.uCallbackMessage) = (std::mem::size_of_val(&n) as u32, w, 1, NIF_ICON | NIF_MESSAGE | NIF_TIP, TOUCHED);
    if what == NIM_ADD {
        // Four red bars on black.
        let mut px = [0xFF000000u32; 256];
        for (i, h) in [6usize, 12, 9, 14].into_iter().enumerate() { for y in 15 - h..15 { px[y * 16 + 1 + i * 4] = 0xFFFF0000; px[y * 16 + 2 + i * 4] = 0xFFFF0000; } }
        n.hIcon = CreateIcon(GetModuleHandleW(null()), 16, 16, 1, 32, [0u8; 32].as_ptr(), px.as_ptr() as *const u8);
        for (a, b) in n.szTip.iter_mut().zip(wide("Audio Deck helper")) { *a = b; }
    }
    Shell_NotifyIconW(what, &n);
    if !n.hIcon.is_null() { DestroyIcon(n.hIcon); }
}
unsafe extern "system" fn proc(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        TOUCHED if lp as u32 == WM_RBUTTONUP => {
            let m = CreatePopupMenu();
            AppendMenuW(m, MF_STRING, 1, wide("Spotify...").as_ptr());
            AppendMenuW(m, MF_STRING | if starts_with_windows() { MF_CHECKED } else { 0 }, 2, wide("Start with Windows").as_ptr());
            AppendMenuW(m, MF_STRING, 3, wide("Quit").as_ptr());
            let mut p = POINT { x: 0, y: 0 };
            GetCursorPos(&mut p);
            SetForegroundWindow(w); // so a click elsewhere closes the menu
            let pick = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, w, null());
            DestroyMenu(m);
            match pick { 1 => open(&format!("http://127.0.0.1:{}/spotify", crate::port())), 2 => toggle_start(), 3 => { icon(w, NIM_DELETE); PostQuitMessage(0); } _ => {} }
            0
        }
        _ if msg == TASKBAR.load(SeqCst) => { icon(w, NIM_ADD); 0 }
        _ => DefWindowProcW(w, msg, wp, lp),
    }
}
/// Shows the icon and handles window messages until Quit.
pub fn run() {
    unsafe {
        let (me, class) = (GetModuleHandleW(null()), wide("AudioDeckTray"));
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: me, lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        TASKBAR.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), SeqCst);
        let w = CreateWindowExW(0, class.as_ptr(), wide("Audio Deck helper").as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), me, null());
        icon(w, NIM_ADD);
        crate::typing::create();
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 { TranslateMessage(&m); DispatchMessageW(&m); }
    }
}
