//! Backup for typing in the widget's search. The widget has a real text field, but iCUE's touch-screen window does not
//! always take the keyboard. If it hasn't, a 1x1 text box here takes it while search is open and gives it back afterwards.
//! Nothing is read from the keyboard unless this window has the focus, so there is no global key hook.
use crate::log;
use common::wide;
use serde::Serialize;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::{Input::KeyboardAndMouse::*, Shell::{DefSubclassProc, SetWindowSubclass}, WindowsAndMessaging::*};

#[derive(Serialize, Clone)]
pub struct Typed { n: u32, on: bool, pub rev: u32, text: String, ended: &'static str }
struct State { typed: Typed, polled: Option<Instant> }
static STATE: Mutex<State> = Mutex::new(State { typed: Typed { n: 0, on: false, rev: 0, text: String::new(), ended: "" }, polled: None });
fn state() -> MutexGuard<'static, State> { STATE.lock().unwrap_or_else(|e| e.into_inner()) }
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static BOX: AtomicIsize = AtomicIsize::new(0);
static BEFORE: AtomicIsize = AtomicIsize::new(0); // who had the keyboard
static FILLING: AtomicBool = AtomicBool::new(false);
fn window() -> HWND { WINDOW.load(SeqCst) as HWND }
fn text_box() -> HWND { BOX.load(SeqCst) as HWND }

const ASK: u32 = WM_APP + 1;
const LONGEST: usize = 60;
struct Ask<'a> { open: bool, close: bool, text: Option<&'a str> }

pub fn read() -> Typed { let mut s = state(); s.polled = Some(Instant::now()); s.typed.clone() }
/// open takes the focus; text alone keeps the box in step with the widget's own field; close gives the focus back.
pub fn ask(open: bool, close: bool, text: Option<&str>) -> serde_json::Value {
    if window().is_null() { return serde_json::json!({ "ok": false }); }
    let a = Ask { open, close, text };
    unsafe { SendMessageW(window(), ASK, 0, &a as *const _ as LPARAM); } // done on the window's own thread, which answers when finished
    let s = state();
    serde_json::json!({ "ok": s.typed.on, "n": s.typed.n, "rev": s.typed.rev })
}

/// Must run on the thread that handles window messages.
pub fn create() {
    unsafe {
        let me = GetModuleHandleW(null());
        let class = wide("AudioDeckSearch");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: me, lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        let mut area: RECT = std::mem::zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut _ as *mut _, 0);
        // Not topmost: that would take the focus as soon as the helper starts. The tool style keeps it out of Alt+Tab.
        let w = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_LAYERED, class.as_ptr(), wide("Audio Deck search").as_ptr(), WS_POPUP, area.left, area.top, 1, 1, null_mut(), null_mut(), me, null());
        SetLayeredWindowAttributes(w, 0, 2, LWA_ALPHA);
        let b = CreateWindowExW(0, wide("EDIT").as_ptr(), null(), WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32, 0, 0, 100, 20, w, null_mut(), me, null());
        SendMessageW(b, 0x00C5 /* EM_LIMITTEXT */, LONGEST, 0);
        SetWindowSubclass(b, Some(keys), 1, 0);
        BOX.store(b as isize, SeqCst);
        WINDOW.store(w as isize, SeqCst);
    }
}
fn to_end() { unsafe { SendMessageW(text_box(), 0x00B1 /* EM_SETSEL */, LONGEST, LONGEST as LPARAM); } }
fn content() -> String {
    let mut b = [0u16; LONGEST + 1];
    let n = unsafe { GetWindowTextW(text_box(), b.as_mut_ptr(), b.len() as i32) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

unsafe extern "system" fn proc(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        ASK => {
            let a = &*(lp as *const Ask);
            if a.close { finish("closed"); } else { if let Some(t) = a.text { fill(t); } if a.open { take(); } }
        }
        WM_COMMAND if (wp >> 16) as u32 == EN_CHANGE && lp == BOX.load(SeqCst) => if !FILLING.load(SeqCst) { let t = content(); let mut s = state(); s.typed.text = t; s.typed.rev += 1; },
        WM_ACTIVATE if wp & 0xFFFF == 0 => finish("left"),
        WM_SETFOCUS => { SetFocus(text_box()); }
        WM_TIMER => { let gone = state().polled.is_none_or(|t| t.elapsed() > Duration::from_secs(5)); if gone { finish("closed"); } }
        _ => return DefWindowProcW(w, msg, wp, lp),
    }
    0
}
unsafe extern "system" fn keys(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    match msg {
        WM_KEYDOWN if wp as u16 == VK_RETURN || wp as u16 == VK_ESCAPE => { finish("done"); 0 }
        // The widget draws its cursor at the end, so keep the real one there.
        WM_KEYDOWN if [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END].contains(&(wp as u16)) => 0,
        WM_CHAR if [9, 13, 27].contains(&wp) => 0,
        _ => DefSubclassProc(w, msg, wp, lp),
    }
}

fn fill(t: &str) {
    let mut t: Vec<u16> = t.encode_utf16().take(LONGEST).collect();
    t.push(0);
    FILLING.store(true, SeqCst);
    unsafe { SetWindowTextW(text_box(), t.as_ptr()); }
    to_end();
    FILLING.store(false, SeqCst);
    let t = content();
    state().typed.text = t;
}
/// iCUE's dashboard window (not its settings window) is in front, so keys reach the widget.
fn widget_has_it() -> bool {
    unsafe {
        let (h, mut pid, mut class) = (GetForegroundWindow(), 0, [0u16; 128]);
        GetWindowThreadProcessId(h, &mut pid);
        let n = GetClassNameW(h, class.as_mut_ptr(), 128);
        crate::process::name(pid).as_deref() == Some("iCUE") && String::from_utf16_lossy(&class[..n.max(0) as usize]).contains("QWindowTool")
    }
}
fn begin(on: bool) { let mut s = state(); s.typed.n += 1; s.typed.on = on; s.typed.ended = ""; s.polled = Some(Instant::now()); }
fn take() {
    let (w, testing, on) = (window(), crate::testing(), state().typed.on);
    unsafe {
        if on && (testing || GetForegroundWindow() == w) { return; }
        if testing { to_end(); begin(true); SetTimer(w, 1, 1000, None); return; } // tests leave the focus alone
        if widget_has_it() { log("typing: iCUE has the keyboard"); return; }
        BEFORE.store(GetForegroundWindow() as isize, SeqCst);
        ShowWindow(w, SW_SHOWNA);
        // Windows lets a program come forward right after it has sent input. 0xE8 is an unassigned key that does nothing.
        keybd_event(0xE8, 0, 0, 0);
        keybd_event(0xE8, 0, KEYEVENTF_KEYUP, 0);
        SetForegroundWindow(w);
        SetFocus(text_box());
        to_end();
        let got = GetForegroundWindow() == w;
        begin(got);
        if got { SetTimer(w, 1, 1000, None); log("typing: backup box has the keyboard"); } else { ShowWindow(w, SW_HIDE); log("typing: Windows did not give the search box the keyboard"); }
    }
}
fn finish(how: &'static str) {
    { let mut s = state(); if !s.typed.on { return; } s.typed.on = false; s.typed.ended = how; }
    unsafe {
        KillTimer(window(), 1);
        let before = BEFORE.load(SeqCst) as HWND;
        if GetForegroundWindow() == window() && !before.is_null() { SetForegroundWindow(before); }
        ShowWindow(window(), SW_HIDE);
    }
}
