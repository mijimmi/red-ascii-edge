#![windows_subsystem = "windows"]

mod win32;

use std::cell::RefCell;
use std::fs::OpenOptions;
use std::io::Write;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use win32::*;

const CLASS_NAME: &str = "EdgeTouchFix";
const DEVICE_ID: &str = "VID_27C0&PID_0859"; // Corsair Xeneon Edge touch controller

const QUIET_MS: UINT = 80; // no HID reports for this long => finger lifted
const RECHECK_MS: UINT = 3000; // backup fullscreen check after foreground change
const FOCUS_VERIFY_1_MS: UINT = 35; // catch quick tap-up focus steals
const FOCUS_VERIFY_2_MS: UINT = 140; // catch slower Chromium/Qt/WebView2 focus steals
const TOUCH_GRACE_MS: u64 = 450; // protect game from delayed touch-induced activations
const PRE_TOUCH_RACE_MS: u64 = 300; // recover if EVENT_SYSTEM_FOREGROUND beats WM_INPUT

const TIMER_QUIET: usize = 1;
const TIMER_RECHECK: usize = 2;
const TIMER_VERIFY_1: usize = 3;
const TIMER_VERIFY_2: usize = 4;
const TIMER_DIAG_SNAP: usize = 5;

struct HeldWindow {
    hwnd: HWND,
    added_exstyle: isize,
}

struct ThreadAttachGuard {
    cur: DWORD,
    target: DWORD,
    attached: bool,
}

impl ThreadAttachGuard {
    unsafe fn attach(cur: DWORD, target: DWORD) -> Self {
        let attached = if target != 0 && target != cur {
            AttachThreadInput(cur, target, 1) != 0
        } else {
            false
        };
        Self {
            cur,
            target,
            attached,
        }
    }
}

impl Drop for ThreadAttachGuard {
    fn drop(&mut self) {
        if self.attached {
            unsafe {
                AttachThreadInput(self.cur, self.target, 0);
            }
        }
    }
}

struct App {
    msgwnd: HWND,
    edge: HMONITOR,
    touching: bool,
    last_touch_ms: u64,
    saved_cursor: POINT,
    saved_valid: bool,
    last_non_edge_cursor: Option<(POINT, u64)>,
    game: HWND,
    prev_game: HWND,
    prev_game_lost_ms: u64,
    held: Vec<HeldWindow>,
    loc_hook: HWINEVENTHOOK,
    loc_hook_pid: DWORD,
    cursor_hook: HWINEVENTHOOK,
    log_enabled: bool,
}

impl App {
    fn new(log_enabled: bool) -> Self {
        Self {
            msgwnd: null_mut(),
            edge: null_mut(),
            touching: false,
            last_touch_ms: 0,
            saved_cursor: POINT::default(),
            saved_valid: false,
            last_non_edge_cursor: None,
            game: null_mut(),
            prev_game: null_mut(),
            prev_game_lost_ms: 0,
            held: Vec::with_capacity(64),
            loc_hook: null_mut(),
            loc_hook_pid: 0,
            cursor_hook: null_mut(),
            log_enabled,
        }
    }

    fn log(&self, msg: &str) {
        if !self.log_enabled {
            return;
        }
        if let Ok(mut exe) = std::env::current_exe() {
            exe.set_file_name("debug.log");
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(exe) {
                let ts = unsafe { GetTickCount64() };
                let _ = writeln!(f, "[{ts}] {msg}");
            }
        }
    }

    unsafe fn log_state(&self, tag: &str) {
        if !self.log_enabled {
            return;
        }
        let fg = GetForegroundWindow();
        let mut ci = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as DWORD,
            ..Default::default()
        };
        let ci_ok = GetCursorInfo(&mut ci) != 0;
        let mut clip = RECT::default();
        GetClipCursor(&mut clip);
        let fg_desc = describe_window(fg);
        let game_desc = describe_window(self.game);
        let gui_info = if !self.game.is_null() {
            let tid = GetWindowThreadProcessId(self.game, null_mut());
            let mut gti = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as DWORD,
                ..Default::default()
            };
            if GetGUIThreadInfo(tid, &mut gti) != 0 {
                format!(
                    "gui=(act={:?} foc={:?} cap={:?} fl=0x{:x})",
                    gti.hwndActive, gti.hwndFocus, gti.hwndCapture, gti.flags
                )
            } else {
                String::from("gui=err")
            }
        } else {
            String::from("gui=none")
        };
        self.log(&format!(
            "{tag}: edge={:?} touching={} fg=[{fg_desc}] game=[{game_desc}] cur=(ok={ci_ok} flags={} h={:?} pt={},{}) clip=({},{},{},{}) {gui_info}",
            self.edge,
            self.touching,
            ci.flags,
            ci.hCursor,
            ci.ptScreenPos.x,
            ci.ptScreenPos.y,
            clip.left,
            clip.top,
            clip.right,
            clip.bottom,
        ));
    }

    unsafe fn find_edge(&mut self) {
        let mut count: u32 = 32;
        let mut devs: Vec<POINTER_DEVICE_INFO> =
            (0..count).map(|_| POINTER_DEVICE_INFO::default()).collect();
        self.edge = null_mut();
        if GetPointerDevices(&mut count, devs.as_mut_ptr()) != 0 {
            for dev in devs.iter().take(count as usize) {
                if is_edge_device(dev.device) {
                    self.edge = dev.monitor;
                    break;
                }
            }
        }
    }

    unsafe fn is_point_on_edge(&self, pt: POINT) -> bool {
        !self.edge.is_null() && MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) == self.edge
    }

    unsafe fn record_non_edge_cursor(&mut self) {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt) != 0 && !self.is_point_on_edge(pt) {
            self.last_non_edge_cursor = Some((pt, GetTickCount64()));
        }
    }

    unsafe fn protected_game(&self, w: HWND) -> HWND {
        if w.is_null() || IsWindow(w) == 0 || IsWindowVisible(w) == 0 || IsIconic(w) != 0 {
            return null_mut();
        }
        if is_desktop_class(w) {
            return null_mut();
        }
        let mon = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        if mon.is_null() || mon == self.edge {
            return null_mut();
        }

        // Known game executables stay protected even in windowed/maximized mode.
        if is_known_game_process(w) {
            return w;
        }

        // Any borderless / exclusive fullscreen app covering its monitor.
        if (GetWindowLongPtrW(w, GWL_STYLE) & WS_CAPTION) == WS_CAPTION {
            return null_mut();
        }
        let mut r = RECT::default();
        let mut mi = MONITORINFO::default();
        if GetWindowRect(w, &mut r) == 0 || GetMonitorInfoW(mon, &mut mi) == 0 {
            return null_mut();
        }
        if r.left <= mi.rcMonitor.left
            && r.top <= mi.rcMonitor.top
            && r.right >= mi.rcMonitor.right
            && r.bottom >= mi.rcMonitor.bottom
        {
            w
        } else {
            null_mut()
        }
    }

    unsafe fn hold_one_window(&mut self, w: HWND) {
        if self.edge.is_null()
            || w.is_null()
            || self.held.len() >= 128
            || self.held.iter().any(|h| h.hwnd == w)
        {
            return;
        }
        if IsWindowVisible(w) == 0 || IsHungAppWindow(w) != 0 || is_desktop_class(w) {
            return;
        }
        if MonitorFromWindow(w, MONITOR_DEFAULTTONULL) != self.edge {
            return;
        }
        let ex = GetWindowLongPtrW(w, GWL_EXSTYLE);
        if (ex & WS_EX_NOACTIVATE) != 0 {
            return;
        }
        let mut add = WS_EX_NOACTIVATE;
        // Keep top-level app windows visible in Alt+Tab.
        if (ex & (WS_EX_TOOLWINDOW | WS_EX_APPWINDOW)) == 0 && GetWindow(w, GW_OWNER).is_null() {
            add |= WS_EX_APPWINDOW;
        }
        SetLastError(0);
        let prev = SetWindowLongPtrW(w, GWL_EXSTYLE, ex | add);
        if prev != 0 || GetLastError() == 0 {
            self.held.push(HeldWindow {
                hwnd: w,
                added_exstyle: add,
            });
        }
    }

    unsafe fn hold_edge_windows(&mut self) {
        if self.edge.is_null() {
            return;
        }
        let mut candidates: Vec<HWND> = Vec::with_capacity(32);
        EnumWindows(
            Some(collect_windows_cb),
            (&mut candidates as *mut Vec<HWND>) as LPARAM,
        );
        for w in candidates {
            self.hold_one_window(w);
        }
    }

    unsafe fn release_windows(&mut self) {
        while let Some(item) = self.held.pop() {
            if IsWindow(item.hwnd) != 0 && IsHungAppWindow(item.hwnd) == 0 {
                let ex = GetWindowLongPtrW(item.hwnd, GWL_EXSTYLE);
                SetWindowLongPtrW(item.hwnd, GWL_EXSTYLE, ex & !item.added_exstyle);
            }
        }
    }

    unsafe fn update_location_hook(&mut self, front: HWND) {
        let want_pid = if self.game.is_null()
            && !front.is_null()
            && !is_desktop_class(front)
            && MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST) != self.edge
        {
            let mut pid: DWORD = 0;
            GetWindowThreadProcessId(front, &mut pid);
            pid
        } else {
            0
        };

        if want_pid == self.loc_hook_pid {
            return;
        }
        if !self.loc_hook.is_null() {
            UnhookWinEvent(self.loc_hook);
            self.loc_hook = null_mut();
            self.loc_hook_pid = 0;
        }
        if want_pid != 0 {
            self.loc_hook = SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                null_mut(),
                Some(on_location_change),
                want_pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            if !self.loc_hook.is_null() {
                self.loc_hook_pid = want_pid;
            }
        }
    }

    unsafe fn check_game(&mut self, front: HWND) {
        self.find_edge();
        self.record_non_edge_cursor();
        let new_game = if !self.edge.is_null() {
            self.protected_game(front)
        } else {
            null_mut()
        };
        if new_game != self.game {
            self.log(&format!(
                "check_game: front=[{}] old_game={:?} new_game={new_game:?} edge={:?}",
                describe_window(front),
                self.game,
                self.edge
            ));
        }
        self.game = new_game;
        if !self.game.is_null() {
            self.hold_edge_windows();
            if self.log_enabled {
                SetTimer(self.msgwnd, TIMER_DIAG_SNAP, 1000, null());
            }
        } else {
            self.unhook_cursor_show();
            self.release_windows();
        }
        self.update_location_hook(front);
    }

    unsafe fn is_game_valid(&self, w: HWND) -> bool {
        !w.is_null() && IsWindow(w) != 0 && IsWindowVisible(w) != 0 && IsIconic(w) == 0
    }

    unsafe fn in_touch_grace(&self, now: u64) -> bool {
        self.touching || (self.last_touch_ms != 0 && now.saturating_sub(self.last_touch_ms) <= TOUCH_GRACE_MS)
    }

    unsafe fn restore_focus(&mut self) -> bool {
        let game = self.game;
        if !self.is_game_valid(game) {
            return false;
        }
        let front = GetForegroundWindow();
        if front == game {
            return true;
        }
        if user_switching_with_keyboard() {
            return false;
        }

        // If a newly created or unheld Edge window stole focus, mark it non-activating for next tap.
        if !front.is_null() && MonitorFromWindow(front, MONITOR_DEFAULTTONULL) == self.edge {
            self.hold_one_window(front);
        }

        // Stage 1: Direct SetForegroundWindow.
        AllowSetForegroundWindow(ASFW_ANY);
        SetForegroundWindow(game);
        if GetForegroundWindow() == game {
            self.finish_game_focus(game);
            self.log("restore_focus: stage1 OK");
            return true;
        }

        // Stage 2: AttachThreadInput to foreground + game threads (bypasses infinite ForegroundLockTimeout).
        if IsHungAppWindow(game) == 0 && (front.is_null() || IsHungAppWindow(front) == 0) {
            let cur_tid = GetCurrentThreadId();
            let fg_tid = if !front.is_null() {
                GetWindowThreadProcessId(front, null_mut())
            } else {
                0
            };
            let game_tid = GetWindowThreadProcessId(game, null_mut());

            let _g1 = ThreadAttachGuard::attach(cur_tid, fg_tid);
            let _g2 = if game_tid != fg_tid {
                Some(ThreadAttachGuard::attach(cur_tid, game_tid))
            } else {
                None
            };

            BringWindowToTop(game);
            SetForegroundWindow(game);
            SetActiveWindow(game);
            SetFocus(game);
        }
        if GetForegroundWindow() == game {
            self.finish_game_focus(game);
            self.log("restore_focus: stage2 (AttachThreadInput) OK");
            return true;
        }

        // Stage 3: Extended Alt key unlock fallback + SwitchToThisWindow.
        let alt_down = INPUT::key(VK_MENU as u16, KEYEVENTF_EXTENDEDKEY);
        let alt_up = INPUT::key(VK_MENU as u16, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP);
        SendInput(1, &alt_down, size_of::<INPUT>() as i32);
        SetForegroundWindow(game);
        SendInput(1, &alt_up, size_of::<INPUT>() as i32);
        BringWindowToTop(game);
        if GetForegroundWindow() == game {
            self.finish_game_focus(game);
            self.log("restore_focus: stage3 (Alt) OK");
            return true;
        }

        SwitchToThisWindow(game, 1);
        let ok = GetForegroundWindow() == game;
        if ok {
            self.finish_game_focus(game);
        }
        self.log(&format!("restore_focus: stage4 (SwitchToThisWindow) ok={ok}"));
        ok
    }

    unsafe fn finish_game_focus(&self, game: HWND) {
        // Ask DWM to keep the fullscreen window cleanly at the top of the Z-order band.
        SetWindowPos(
            game,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }

    unsafe fn sync_game_cursor(&mut self, game: HWND) {
        if !self.is_game_valid(game) || GetForegroundWindow() != game || IsHungAppWindow(game) != 0
        {
            return;
        }
        if is_cursor_clipped_tight() {
            self.hide_game_cursor(game);
            // If cursor is currently touch-suppressed (flags=2), Windows may try to
            // un-hide it on the next physical mouse movement. Watch OBJID_CURSOR once.
            self.arm_cursor_show_hook();
            return;
        }
        let mut unused = 0usize;
        SendMessageTimeoutW(
            game,
            WM_SETCURSOR,
            game as WPARAM,
            makelparam(HTCLIENT, WM_MOUSEMOVE as u16),
            SMTO_ABORTIFHUNG,
            50,
            &mut unused,
        );
    }

    unsafe fn hide_game_cursor(&self, game: HWND) {
        let cur_tid = GetCurrentThreadId();
        let game_tid = GetWindowThreadProcessId(game, null_mut());
        let _g = ThreadAttachGuard::attach(cur_tid, game_tid);
        SetCursor(null_mut());
    }

    unsafe fn arm_cursor_show_hook(&mut self) {
        if !self.cursor_hook.is_null() {
            return;
        }
        self.cursor_hook = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            null_mut(),
            Some(on_cursor_show),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
    }

    unsafe fn unhook_cursor_show(&mut self) {
        if !self.cursor_hook.is_null() {
            UnhookWinEvent(self.cursor_hook);
            self.cursor_hook = null_mut();
        }
    }

    unsafe fn on_cursor_show(&mut self) {
        if self.touching {
            return;
        }
        let game = self.game;
        if self.is_game_valid(game) && GetForegroundWindow() == game && is_cursor_clipped_tight() {
            self.hide_game_cursor(game);
            self.log_state("cursor_show_rehid");
            // Keep watching briefly if still suppressed; once flags==0 we're done.
            let mut ci = CURSORINFO {
                cbSize: size_of::<CURSORINFO>() as DWORD,
                ..Default::default()
            };
            if GetCursorInfo(&mut ci) != 0 && ci.flags == 0 {
                self.unhook_cursor_show();
            }
        } else {
            self.unhook_cursor_show();
        }
    }

    unsafe fn restore_cursor_if_on_edge(&self) -> bool {
        if !self.saved_valid {
            return false;
        }
        let mut now = POINT::default();
        if GetCursorPos(&mut now) != 0 && (self.edge.is_null() || self.is_point_on_edge(now)) {
            SetCursorPos(self.saved_cursor.x, self.saved_cursor.y);
            return true;
        }
        false
    }

    unsafe fn on_foreground(&mut self, w: HWND) {
        let now = GetTickCount64();
        if self.log_enabled {
            self.log(&format!(
                "on_foreground: w=[{}] touching={} grace={} game={:?}",
                describe_window(w),
                self.touching,
                self.in_touch_grace(now),
                self.game
            ));
        }

        // If a touch is active or just finished, protect the game from focus steals.
        if !self.game.is_null() && self.in_touch_grace(now) && !user_switching_with_keyboard() {
            if w != self.game && self.is_game_valid(self.game) {
                self.log(&format!(
                    "on_foreground: blocked focus steal to {w:?} during touch/grace"
                ));
                if self.restore_focus() {
                    if !self.touching {
                        self.restore_cursor_if_on_edge();
                        self.sync_game_cursor(self.game);
                    }
                }
                SetTimer(self.msgwnd, TIMER_VERIFY_1, FOCUS_VERIFY_1_MS, null());
                SetTimer(self.msgwnd, TIMER_VERIFY_2, FOCUS_VERIFY_2_MS, null());
            }
            return;
        }

        // Remember the game we are leaving in case EVENT_SYSTEM_FOREGROUND beat WM_INPUT.
        if !self.game.is_null() && w != self.game && self.is_game_valid(self.game) {
            self.prev_game = self.game;
            self.prev_game_lost_ms = now;
        }

        self.check_game(w);
        SetTimer(self.msgwnd, TIMER_RECHECK, RECHECK_MS, null());
    }

    unsafe fn on_location_change(&mut self, w: HWND) {
        if !self.game.is_null() {
            return;
        }
        let fg = GetForegroundWindow();
        if fg == w && !fg.is_null() {
            self.find_edge();
            let detected = if !self.edge.is_null() {
                self.protected_game(fg)
            } else {
                null_mut()
            };
            if !detected.is_null() {
                self.log(&format!("on_location_change: late fullscreen detected {detected:?}"));
                self.game = detected;
                self.hold_edge_windows();
                self.update_location_hook(fg);
            }
        }
    }

    unsafe fn on_touch(&mut self, raw: HRAWINPUT) {
        let mut h = RAWINPUTHEADER::default();
        let mut sz = size_of::<RAWINPUTHEADER>() as UINT;
        if GetRawInputData(
            raw,
            RID_HEADER,
            (&mut h as *mut RAWINPUTHEADER).cast(),
            &mut sz,
            size_of::<RAWINPUTHEADER>() as UINT,
        ) == u32::MAX
            || !is_edge_device(h.hDevice)
        {
            return;
        }

        let now = GetTickCount64();
        let was_touching = self.touching;
        self.last_touch_ms = now;

        if !was_touching {
            self.log_state("touch_start");
            if self.edge.is_null() {
                self.find_edge();
            }

            // Recover if EVENT_SYSTEM_FOREGROUND fired just before this WM_INPUT.
            if self.game.is_null()
                && !self.prev_game.is_null()
                && now.saturating_sub(self.prev_game_lost_ms) <= PRE_TOUCH_RACE_MS
                && !user_switching_with_keyboard()
                && self.is_game_valid(self.prev_game)
            {
                self.log(&format!(
                    "on_touch: recovered game {:?} from pre-touch foreground race",
                    self.prev_game
                ));
                self.game = self.prev_game;
                self.hold_edge_windows();
            } else if self.game.is_null() {
                // Catch a game that became fullscreen right before this touch.
                let fg = GetForegroundWindow();
                let detected = if !self.edge.is_null() {
                    self.protected_game(fg)
                } else {
                    null_mut()
                };
                if !detected.is_null() {
                    self.game = detected;
                    self.hold_edge_windows();
                }
            }

            let mut pt = POINT::default();
            if GetCursorPos(&mut pt) != 0 {
                if self.is_point_on_edge(pt) {
                    // Only reuse an earlier non-Edge cursor if this is a rapid double-tap or
                    // pre-touch race; if the user deliberately parked the mouse on Edge, keep it.
                    let recent_non_edge = self
                        .last_non_edge_cursor
                        .filter(|(_, ts)| now.saturating_sub(*ts) <= TOUCH_GRACE_MS)
                        .map(|(p, _)| p);
                    if let Some(prev) = recent_non_edge {
                        self.saved_cursor = prev;
                        self.saved_valid = true;
                    } else {
                        self.saved_cursor = pt;
                        self.saved_valid = true;
                    }
                } else {
                    self.saved_cursor = pt;
                    self.saved_valid = true;
                    self.last_non_edge_cursor = Some((pt, now));
                }
            }
            self.touching = true;
        }

        if !self.game.is_null() {
            self.restore_focus();
        }
        SetTimer(self.msgwnd, TIMER_QUIET, QUIET_MS, null());
    }

    unsafe fn on_quiet(&mut self) {
        KillTimer(self.msgwnd, TIMER_QUIET);
        self.touching = false;
        self.log_state("quiet_before");

        if !self.game.is_null() {
            // 1. Put the game back in foreground (and DWM fullscreen Z-order band) FIRST.
            let focused = self.restore_focus();
            // 2. Put the cursor back on the game monitor SECOND.
            self.restore_cursor_if_on_edge();
            // 3. Tell the game to immediately re-apply its own cursor (hides custom Windows cursor).
            if focused {
                self.sync_game_cursor(self.game);
            }
            self.log_state("quiet_after");
            // 4. Re-verify shortly after in case Chromium/Qt/WebView2 activates on tap-up.
            SetTimer(self.msgwnd, TIMER_VERIFY_1, FOCUS_VERIFY_1_MS, null());
            SetTimer(self.msgwnd, TIMER_VERIFY_2, FOCUS_VERIFY_2_MS, null());
            if self.log_enabled {
                SetTimer(self.msgwnd, TIMER_DIAG_SNAP, 1000, null());
            }
            return;
        }

        // Desktop mode: restore cursor position and nudge 1px so Windows unhides it.
        self.restore_cursor_if_on_edge();
        let nudge = [INPUT::mouse_move(1, 0), INPUT::mouse_move(-1, 0)];
        SendInput(2, nudge.as_ptr(), size_of::<INPUT>() as i32);
        self.log_state("quiet_desktop_after");
    }

    unsafe fn on_focus_verify(&mut self, timer_id: usize) {
        KillTimer(self.msgwnd, timer_id);
        if self.touching || self.game.is_null() || user_switching_with_keyboard() {
            return;
        }
        let now = GetTickCount64();
        if !self.in_touch_grace(now) {
            return;
        }
        let focused = self.restore_focus();
        let moved = self.restore_cursor_if_on_edge();
        if focused && (moved || timer_id == TIMER_VERIFY_1) {
            self.sync_game_cursor(self.game);
        }
        self.log_state(&format!("verify_{timer_id}"));
    }

    unsafe fn on_recheck(&mut self) {
        KillTimer(self.msgwnd, TIMER_RECHECK);
        let now = GetTickCount64();
        if self.in_touch_grace(now) && !self.game.is_null() {
            return;
        }
        self.check_game(GetForegroundWindow());
    }

    unsafe fn cleanup(&mut self) {
        self.unhook_cursor_show();
        if !self.loc_hook.is_null() {
            UnhookWinEvent(self.loc_hook);
            self.loc_hook = null_mut();
            self.loc_hook_pid = 0;
        }
        self.release_windows();
    }
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app<F: FnOnce(&mut App)>(f: F) {
    APP.with(|cell| {
        if let Ok(mut borrow) = cell.try_borrow_mut() {
            if let Some(app) = borrow.as_mut() {
                f(app);
            }
        }
    });
}

unsafe fn is_edge_device(dev: HANDLE) -> bool {
    if dev.is_null() {
        return false;
    }
    let mut buf = [0u16; 256];
    let mut n = buf.len() as UINT;
    if GetRawInputDeviceInfoW(dev, RIDI_DEVICENAME, buf.as_mut_ptr().cast(), &mut n) == u32::MAX {
        return false;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(n as usize);
    let name = String::from_utf16_lossy(&buf[..len]);
    name.to_ascii_uppercase().contains(DEVICE_ID)
}

unsafe fn is_desktop_class(w: HWND) -> bool {
    let mut cls = [0u16; 32];
    let n = GetClassNameW(w, cls.as_mut_ptr(), cls.len() as i32);
    if n <= 0 {
        return false;
    }
    let name = String::from_utf16_lossy(&cls[..n as usize]);
    name == "Progman" || name == "WorkerW"
}

unsafe fn describe_window(w: HWND) -> String {
    if w.is_null() {
        return String::from("null");
    }
    let mut cls = [0u16; 48];
    let n = GetClassNameW(w, cls.as_mut_ptr(), cls.len() as i32);
    let cls_s = if n > 0 {
        String::from_utf16_lossy(&cls[..n as usize])
    } else {
        String::new()
    };
    let mut pid: DWORD = 0;
    GetWindowThreadProcessId(w, &mut pid);
    let mut proc_name = String::new();
    if pid != 0 {
        let hp = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !hp.is_null() {
            let mut buf = [0u16; 512];
            let mut sz = buf.len() as DWORD;
            if QueryFullProcessImageNameW(hp, 0, buf.as_mut_ptr(), &mut sz) != 0 && sz > 0 {
                let full = String::from_utf16_lossy(&buf[..sz as usize]);
                proc_name = full.rsplit(['\\', '/']).next().unwrap_or("").to_string();
            }
            CloseHandle(hp);
        }
    }
    let mon = MonitorFromWindow(w, MONITOR_DEFAULTTONULL);
    format!("{w:?} {proc_name}({cls_s}) mon={mon:?}")
}

unsafe fn is_known_game_process(w: HWND) -> bool {
    let mut pid: DWORD = 0;
    GetWindowThreadProcessId(w, &mut pid);
    if pid == 0 {
        return false;
    }
    let hp = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if hp.is_null() {
        return false;
    }
    let mut buf = [0u16; 512];
    let mut sz = buf.len() as DWORD;
    let ok = QueryFullProcessImageNameW(hp, 0, buf.as_mut_ptr(), &mut sz) != 0;
    CloseHandle(hp);
    if !ok || sz == 0 {
        return false;
    }
    let full = String::from_utf16_lossy(&buf[..sz as usize]);
    let base = full.rsplit(['\\', '/']).next().unwrap_or("");
    base.eq_ignore_ascii_case("RobloxPlayerBeta.exe")
}

unsafe fn is_cursor_clipped_tight() -> bool {
    let mut clip = RECT::default();
    if GetClipCursor(&mut clip) == 0 {
        return false;
    }
    let w = clip.right - clip.left;
    let h = clip.bottom - clip.top;
    w > 0 && h > 0 && w <= 8 && h <= 8
}

unsafe fn user_switching_with_keyboard() -> bool {
    (GetAsyncKeyState(VK_MENU)
        | GetAsyncKeyState(VK_TAB)
        | GetAsyncKeyState(VK_LWIN)
        | GetAsyncKeyState(VK_RWIN))
        < 0
}

unsafe extern "system" fn collect_windows_cb(w: HWND, lp: LPARAM) -> BOOL {
    let list = &mut *(lp as *mut Vec<HWND>);
    list.push(w);
    1
}

unsafe extern "system" fn on_foreground(
    _h: HWINEVENTHOOK,
    _e: DWORD,
    w: HWND,
    _o: LONG,
    _c: LONG,
    _t: DWORD,
    _ms: DWORD,
) {
    with_app(|app| app.on_foreground(w));
}

unsafe extern "system" fn on_location_change(
    _h: HWINEVENTHOOK,
    _e: DWORD,
    w: HWND,
    obj: LONG,
    child: LONG,
    _t: DWORD,
    _ms: DWORD,
) {
    if obj == OBJID_WINDOW && child == 0 {
        with_app(|app| app.on_location_change(w));
    }
}

unsafe extern "system" fn on_cursor_show(
    _h: HWINEVENTHOOK,
    _e: DWORD,
    _w: HWND,
    obj: LONG,
    child: LONG,
    _t: DWORD,
    _ms: DWORD,
) {
    if obj == OBJID_CURSOR && child == 0 {
        with_app(|app| app.on_cursor_show());
    }
}

unsafe extern "system" fn wndproc(w: HWND, m: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_INPUT => {
            with_app(|app| app.on_touch(lp as HRAWINPUT));
            DefWindowProcW(w, m, wp, lp)
        }
        WM_TIMER => {
            match wp {
                TIMER_QUIET => with_app(|app| app.on_quiet()),
                TIMER_RECHECK => with_app(|app| app.on_recheck()),
                TIMER_VERIFY_1 | TIMER_VERIFY_2 => with_app(|app| app.on_focus_verify(wp)),
                TIMER_DIAG_SNAP => with_app(|app| {
                    KillTimer(app.msgwnd, TIMER_DIAG_SNAP);
                    app.log_state("diag_snap_1s");
                }),
                _ => {}
            }
            0
        }
        WM_ENDSESSION => {
            if wp != 0 {
                with_app(|app| app.cleanup());
            }
            0
        }
        WM_DESTROY => {
            with_app(|app| app.cleanup());
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(w, m, wp, lp),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let quit = args.iter().any(|a| a == "--quit");
    let log_enabled = args.iter().any(|a| a == "--log");

    unsafe {
        let cls = wide(CLASS_NAME);
        let running = FindWindowExW(HWND_MESSAGE, null_mut(), cls.as_ptr(), null());
        if quit {
            if !running.is_null() {
                PostMessageW(running, WM_CLOSE, 0, 0);
            }
            return;
        }
        if !running.is_null() {
            return;
        }

        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let inst = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
        };
        RegisterClassW(&wc);

        let w = CreateWindowExW(
            0,
            cls.as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            inst,
            null_mut(),
        );
        if w.is_null() {
            std::process::exit(1);
        }

        let touch = RAWINPUTDEVICE {
            usUsagePage: 0x0D, // HID Digitizer
            usUsage: 0x04,     // Touch Screen
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: w,
        };
        if RegisterRawInputDevices(&touch, 1, size_of::<RAWINPUTDEVICE>() as UINT) == 0 {
            std::process::exit(1);
        }

        APP.with(|cell| {
            let mut app = App::new(log_enabled);
            app.msgwnd = w;
            app.log("started");
            *cell.borrow_mut() = Some(app);
        });

        SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
        let fg_hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            null_mut(),
            Some(on_foreground),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );

        with_app(|app| app.check_game(GetForegroundWindow()));

        let mut msg = std::mem::zeroed::<MSG>();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }

        if !fg_hook.is_null() {
            UnhookWinEvent(fg_hook);
        }
        with_app(|app| app.cleanup());
    }
}
