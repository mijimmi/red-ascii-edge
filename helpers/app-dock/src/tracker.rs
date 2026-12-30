use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows::core::{Interface, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{
    CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId, OpenProcess,
    QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellExecuteW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, EnumChildWindows, EnumWindows,
    GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, IsZoomed, PostMessageW, SetForegroundWindow, SetWindowPos, ShowWindow,
    ShowWindowAsync, GWL_EXSTYLE, GW_OWNER, SC_MINIMIZE, SWP_NOACTIVATE, SWP_NOZORDER,
    SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, WM_CLOSE, WM_SYSCOMMAND,
    WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
use crate::icons::IconCache;

#[derive(Clone, Serialize, Deserialize)]
pub struct WindowItem {
    pub hwnd: String,
    #[serde(rename = "appId")]
    pub app_id: String,
    pub name: String,
    pub title: String,
    pub subtitle: String,
    pub icon: Option<String>,
    pub active: bool,
    pub minimized: bool,
    pub monitor: usize,
    #[serde(rename = "lastActive")]
    pub last_active: i64,
}

#[derive(Clone, Serialize)]
pub struct MonitorSummary {
    pub index: usize,
    pub label: String,
    pub res: String,
    pub primary: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RecentApp {
    pub id: String,
    pub name: String,
    #[serde(rename = "exePath")]
    pub exe_path: String,
    pub icon: Option<String>,
    #[serde(rename = "lastUsed")]
    pub last_used: i64,
    #[serde(default)]
    pub running: bool,
}

#[derive(Clone, Serialize)]
pub struct DockState {
    #[serde(rename = "activeHwnd")]
    pub active_hwnd: Option<String>,
    #[serde(rename = "desktopHidden")]
    pub desktop_hidden: bool,
    #[serde(rename = "monitorCount")]
    pub monitor_count: usize,
    pub monitors: Vec<MonitorSummary>,
    pub windows: Vec<WindowItem>,
    pub recent: Vec<RecentApp>,
    pub ts: i64,
}

#[derive(Serialize)]
pub struct ActionResult {
    pub ok: bool,
    pub action: String,
    pub label: String,
    pub error: Option<String>,
}

struct WindowInfo {
    exe_path: String,
    name: String,
    title: String,
}

struct TrackerInner {
    mru_hwnd: HashMap<isize, i64>,
    slot_order: HashMap<isize, u64>,
    next_slot: u64,
    recent: HashMap<String, RecentApp>,
    friendly_cache: HashMap<String, String>,
    minimized_by_desktop: Vec<isize>,
    active_hwnd: isize,
    last_sig: String,
    last_json: String,
    state: DockState,
    last_saved_ms: i64,
}

pub struct WindowTracker {
    icons: Arc<IconCache>,
    recent_file: PathBuf,
    inner: Mutex<TrackerInner>,
    dirty: AtomicBool,
    on_change: Mutex<Option<Box<dyn Fn(String) + Send + Sync>>>,
}

impl WindowTracker {
    pub fn new(icons: Arc<IconCache>, data_dir: &Path) -> Self {
        let _ = fs::create_dir_all(data_dir);
        let recent_file = data_dir.join("recent.json");
        let tracker = Self {
            icons,
            recent_file,
            inner: Mutex::new(TrackerInner {
                mru_hwnd: HashMap::new(),
                slot_order: HashMap::new(),
                next_slot: 0,
                recent: HashMap::new(),
                friendly_cache: HashMap::new(),
                minimized_by_desktop: Vec::new(),
                active_hwnd: 0,
                last_sig: String::new(),
                last_json: "{}".to_string(),
                state: DockState {
                    active_hwnd: None,
                    desktop_hidden: false,
                    monitor_count: 1,
                    monitors: Vec::new(),
                    windows: Vec::new(),
                    recent: Vec::new(),
                    ts: 0,
                },
                last_saved_ms: 0,
            }),
            dirty: AtomicBool::new(true),
            on_change: Mutex::new(None),
        };
        tracker.load_recent();
        tracker.seed_from_taskbar_pinned();
        tracker.refresh(true);
        tracker
    }

    pub fn set_on_change<F>(&self, cb: F)
    where
        F: Fn(String) + Send + Sync + 'static,
    {
        *self.on_change.lock().unwrap() = Some(Box::new(cb));
    }

    pub fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }

    pub fn on_foreground(&self, hwnd: HWND) {
        if let Some(info) = self.inspect_window(hwnd) {
            let mut st = self.inner.lock().unwrap();
            let now = now_ms();
            let h = hwnd.0 as isize;
            st.active_hwnd = h;
            st.mru_hwnd.insert(h, now);
            st.minimized_by_desktop.clear();
            let icon = self.icons.ensure_icon(&info.exe_path, hwnd);
            record_recent_locked(&mut st.recent, &info.exe_path, &info.name, now, icon);
        }
        self.mark_dirty();
    }

    pub fn tick(&self) {
        if self.dirty.swap(false, Ordering::AcqRel) {
            self.refresh(false);
        }
    }

    pub fn periodic_refresh(&self) {
        self.refresh(false);
    }

    pub fn get_state_json(&self) -> String {
        self.inner.lock().unwrap().last_json.clone()
    }

    pub fn execute_action(
        &self,
        action_type: &str,
        hwnd_str: Option<&str>,
        app_id: Option<&str>,
        preset: Option<&str>,
        monitor: Option<usize>,
    ) -> ActionResult {
        match action_type {
            "toggle" => {
                let Some(hwnd) = parse_hwnd(hwnd_str) else {
                    return fail(action_type, "Window is no longer open.");
                };
                if unsafe { !IsWindow(Some(hwnd)).as_bool() } {
                    return fail(action_type, "Window is no longer open.");
                }
                let label = self.label_for_hwnd(hwnd);
                let is_active = {
                    let st = self.inner.lock().unwrap();
                    st.active_hwnd == hwnd.0 as isize && unsafe { !IsIconic(hwnd).as_bool() }
                };
                if is_active {
                    self.minimize_window(hwnd);
                    self.mark_dirty();
                    ok("minimize", label)
                } else {
                    self.focus_window(hwnd);
                    self.mark_dirty();
                    ok("focus", label)
                }
            }
            "focus" | "activate" => {
                let Some(hwnd) = parse_hwnd(hwnd_str) else {
                    return fail(action_type, "Window is no longer open.");
                };
                if unsafe { !IsWindow(Some(hwnd)).as_bool() } {
                    return fail(action_type, "Window is no longer open.");
                }
                let label = self.label_for_hwnd(hwnd);
                self.focus_window(hwnd);
                self.mark_dirty();
                ok("focus", label)
            }
            "minimize" => {
                let Some(hwnd) = parse_hwnd(hwnd_str) else {
                    return fail(action_type, "Window is no longer open.");
                };
                if unsafe { !IsWindow(Some(hwnd)).as_bool() } {
                    return fail(action_type, "Window is no longer open.");
                }
                let label = self.label_for_hwnd(hwnd);
                self.minimize_window(hwnd);
                self.mark_dirty();
                ok("minimize", label)
            }
            "close" => {
                let Some(hwnd) = parse_hwnd(hwnd_str) else {
                    return fail(action_type, "Window is no longer open.");
                };
                if unsafe { !IsWindow(Some(hwnd)).as_bool() } {
                    return fail(action_type, "Window is no longer open.");
                }
                let label = self.label_for_hwnd(hwnd);
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                self.mark_dirty();
                ok("close", label)
            }
            "launch" => {
                let Some(id) = app_id.filter(|s| !s.is_empty()) else {
                    return fail(action_type, "Missing app id.");
                };
                let (open_win, app) = {
                    let st = self.inner.lock().unwrap();
                    let w = st
                        .state
                        .windows
                        .iter()
                        .find(|x| x.app_id.eq_ignore_ascii_case(id))
                        .cloned();
                    let a = st.recent.get(&id.to_lowercase()).cloned();
                    (w, a)
                };
                if let Some(w) = open_win {
                    if let Some(h) = parse_hwnd(Some(&w.hwnd)) {
                        if unsafe { IsWindow(Some(h)).as_bool() } {
                            self.focus_window(h);
                            self.mark_dirty();
                            return ok("focus", w.name);
                        }
                    }
                }
                let Some(app) = app else {
                    return fail(action_type, "App not found in recent history.");
                };
                if app.exe_path.is_empty() || !Path::new(&app.exe_path).exists() {
                    return fail(action_type, "App could not be found on disk.");
                }
                if launch_exe(&app.exe_path) {
                    {
                        let mut st = self.inner.lock().unwrap();
                        if let Some(entry) = st.recent.get_mut(&app.id.to_lowercase()) {
                            entry.last_used = now_ms();
                        }
                        self.save_recent_locked(&mut st, true);
                    }
                    self.mark_dirty();
                    ok("launch", app.name)
                } else {
                    fail(action_type, "Could not launch application.")
                }
            }
            "desktop" => {
                let mut st = self.inner.lock().unwrap();
                if !st.minimized_by_desktop.is_empty() {
                    let restore_list = std::mem::take(&mut st.minimized_by_desktop);
                    let count = restore_list.len();
                    drop(st);
                    for &h in restore_list.iter().rev() {
                        let hwnd = HWND(h as *mut c_void);
                        unsafe {
                            if IsWindow(Some(hwnd)).as_bool() && IsIconic(hwnd).as_bool() {
                                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                            }
                        }
                    }
                    if let Some(&first) = restore_list.first() {
                        let hwnd = HWND(first as *mut c_void);
                        if unsafe { IsWindow(Some(hwnd)).as_bool() } {
                            force_foreground(hwnd);
                        }
                    }
                    self.mark_dirty();
                    ok("restore-all", format!("{count} windows"))
                } else {
                    let open: Vec<isize> = st
                        .state
                        .windows
                        .iter()
                        .filter(|w| !w.minimized)
                        .filter_map(|w| w.hwnd.parse::<isize>().ok())
                        .collect();
                    let count = open.len();
                    for &h in &open {
                        let hwnd = HWND(h as *mut c_void);
                        unsafe {
                            if IsWindow(Some(hwnd)).as_bool() {
                                let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
                                st.minimized_by_desktop.push(h);
                            }
                        }
                    }
                    st.active_hwnd = 0;
                    drop(st);
                    self.mark_dirty();
                    ok("minimize-all", format!("{count} windows"))
                }
            }
            "snap" => {
                let Some(hwnd) = self.resolve_target_hwnd(hwnd_str) else {
                    return fail(action_type, "No target window selected.");
                };
                let preset = preset.unwrap_or("center");
                let label = self.label_for_hwnd(hwnd);
                if snap_window(hwnd, preset, monitor) {
                    self.focus_window(hwnd);
                    self.mark_dirty();
                    let scr = monitor.map(|m| format!(" (SCR {})", m + 1)).unwrap_or_default();
                    ok("snap", format!("{label} \u{2192} {}{scr}", preset_label(preset)))
                } else {
                    fail(action_type, "Could not snap that window.")
                }
            }
            "move-monitor" => {
                let Some(hwnd) = self.resolve_target_hwnd(hwnd_str) else {
                    return fail(action_type, "No target window selected.");
                };
                let label = self.label_for_hwnd(hwnd);
                let target_idx = monitor.unwrap_or(0);
                if move_to_monitor(hwnd, target_idx) {
                    self.focus_window(hwnd);
                    self.mark_dirty();
                    ok("move-monitor", format!("{label} \u{2192} SCR {}", target_idx + 1))
                } else {
                    fail(action_type, "Could not move to that screen.")
                }
            }
            "next-monitor" => {
                let Some(hwnd) = self.resolve_target_hwnd(hwnd_str) else {
                    return fail(action_type, "No target window selected.");
                };
                let label = self.label_for_hwnd(hwnd);
                if move_to_next_monitor(hwnd) {
                    self.focus_window(hwnd);
                    self.mark_dirty();
                    ok("next-monitor", format!("Moved {label}"))
                } else {
                    fail(action_type, "Only one desktop screen detected.")
                }
            }
            _ => fail(action_type, "Unknown action."),
        }
    }

    fn resolve_target_hwnd(&self, hwnd_str: Option<&str>) -> Option<HWND> {
        if let Some(h) = parse_hwnd(hwnd_str) {
            if unsafe { IsWindow(Some(h)).as_bool() } {
                return Some(h);
            }
        }
        let st = self.inner.lock().unwrap();
        if st.active_hwnd != 0 {
            let h = HWND(st.active_hwnd as *mut c_void);
            if unsafe { IsWindow(Some(h)).as_bool() } {
                return Some(h);
            }
        }
        st.state
            .windows
            .first()
            .and_then(|w| parse_hwnd(Some(&w.hwnd)))
            .filter(|&h| unsafe { IsWindow(Some(h)).as_bool() })
    }

    fn focus_window(&self, hwnd: HWND) {
        force_foreground(hwnd);
        let mut st = self.inner.lock().unwrap();
        let h = hwnd.0 as isize;
        st.active_hwnd = h;
        st.mru_hwnd.insert(h, now_ms());
        st.minimized_by_desktop.clear();
    }

    fn minimize_window(&self, hwnd: HWND) {
        unsafe {
            let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
            let _ = PostMessageW(
                Some(hwnd),
                WM_SYSCOMMAND,
                WPARAM(SC_MINIMIZE as usize),
                LPARAM(0),
            );
        }
        let mut st = self.inner.lock().unwrap();
        if st.active_hwnd == hwnd.0 as isize {
            st.active_hwnd = 0;
        }
    }

    fn label_for_hwnd(&self, hwnd: HWND) -> String {
        let key = (hwnd.0 as isize).to_string();
        if let Some(w) = self
            .inner
            .lock()
            .unwrap()
            .state
            .windows
            .iter()
            .find(|x| x.hwnd == key)
        {
            return w.name.clone();
        }
        get_window_text(hwnd)
    }

    fn refresh(&self, force_emit: bool) {
        let fg = unsafe { GetForegroundWindow() };
        let now = now_ms();

        let mut raw_hwnds: Vec<HWND> = Vec::new();
        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let vec = &mut *(lparam.0 as *mut Vec<HWND>);
            vec.push(hwnd);
            BOOL(1)
        }
        unsafe {
            let _ = EnumWindows(Some(enum_cb), LPARAM(&mut raw_hwnds as *mut _ as isize));
        }

        let mut discovered: Vec<(HWND, WindowInfo, bool, usize)> = Vec::new();
        for (z, hwnd) in raw_hwnds.into_iter().enumerate() {
            if let Some(info) = self.inspect_window(hwnd) {
                let minimized = unsafe { IsIconic(hwnd).as_bool() };
                discovered.push((hwnd, info, minimized, z));
            }
        }

        let emit_json: Option<String>;
        {
            let mut st = self.inner.lock().unwrap();

            if let Some((h, _, min, _)) = discovered.iter().find(|d| d.0 == fg) {
                if !*min {
                    let hi = h.0 as isize;
                    st.active_hwnd = hi;
                    st.mru_hwnd.insert(hi, now);
                }
            } else if st.active_hwnd != 0 {
                let still_open = discovered
                    .iter()
                    .any(|d| d.0 .0 as isize == st.active_hwnd && !d.2);
                if !still_open {
                    st.active_hwnd = discovered
                        .iter()
                        .find(|d| !d.2)
                        .map(|d| d.0 .0 as isize)
                        .unwrap_or(0);
                }
            }

            let desktop_monitors = list_desktop_monitors();
            let base_seed = now - 10_000;
            let mut live_hwnds = HashSet::new();
            let mut running_app_ids = HashSet::new();
            let mut items = Vec::with_capacity(discovered.len());

            for (hwnd, info, min, z) in discovered {
                let hi = hwnd.0 as isize;
                live_hwnds.insert(hi);
                if !st.slot_order.contains_key(&hi) {
                    st.next_slot += 1;
                    let slot = st.next_slot;
                    st.slot_order.insert(hi, slot);
                }
                let mru = *st
                    .mru_hwnd
                    .entry(hi)
                    .or_insert_with(|| base_seed - (z as i64) * 10);
                let app_id = IconCache::key_for_path(&info.exe_path);
                running_app_ids.insert(app_id.clone());
                let icon_key = self.icons.ensure_icon(&info.exe_path, hwnd);

                let prev_ts = st
                    .recent
                    .get(&app_id)
                    .map(|r| r.last_used)
                    .unwrap_or(0);
                record_recent_locked(
                    &mut st.recent,
                    &info.exe_path,
                    &info.name,
                    mru.max(prev_ts),
                    icon_key.clone(),
                );

                let subtitle = clean_subtitle(&info.title, &info.name);
                let mon_idx = window_monitor_index(hwnd, &desktop_monitors);
                items.push(WindowItem {
                    hwnd: hi.to_string(),
                    app_id,
                    name: info.name,
                    title: info.title,
                    subtitle,
                    icon: icon_key,
                    active: hi == st.active_hwnd && !min,
                    minimized: min,
                    monitor: mon_idx,
                    last_active: mru,
                });
            }

            st.mru_hwnd.retain(|k, _| live_hwnds.contains(k));
            st.slot_order.retain(|k, _| live_hwnds.contains(k));
            if !st.minimized_by_desktop.is_empty() {
                let all_restored = st.minimized_by_desktop.iter().all(|&h| {
                    let hwnd = HWND(h as *mut c_void);
                    unsafe { !IsWindow(Some(hwnd)).as_bool() || !IsIconic(hwnd).as_bool() }
                });
                if all_restored {
                    st.minimized_by_desktop.clear();
                }
            }

            // Keep every window locked in its original slot so tapping, focusing, or minimizing never shifts tiles under your finger.
            items.sort_by_key(|item| {
                item.hwnd
                    .parse::<isize>()
                    .ok()
                    .and_then(|h| st.slot_order.get(&h).copied())
                    .unwrap_or(u64::MAX)
            });

            let mut recent_list: Vec<RecentApp> = st
                .recent
                .values()
                .filter(|r| !r.exe_path.is_empty() && Path::new(&r.exe_path).exists())
                .cloned()
                .collect();
            recent_list.sort_by(|a, b| b.last_used.cmp(&a.last_used));
            recent_list.truncate(24);
            for r in &mut recent_list {
                r.running = running_app_ids.contains(&r.id);
            }

            let monitors: Vec<MonitorSummary> = desktop_monitors
                .iter()
                .enumerate()
                .map(|(i, m)| MonitorSummary {
                    index: i,
                    label: format!("SCR {}", i + 1),
                    res: format!(
                        "{}x{}",
                        m.bounds.right - m.bounds.left,
                        m.bounds.bottom - m.bounds.top
                    ),
                    primary: m.primary,
                })
                .collect();
            let monitor_count = monitors.len().max(1);
            let next_state = DockState {
                active_hwnd: if st.active_hwnd != 0 {
                    Some(st.active_hwnd.to_string())
                } else {
                    None
                },
                desktop_hidden: !st.minimized_by_desktop.is_empty(),
                monitor_count,
                monitors,
                windows: items,
                recent: recent_list,
                ts: now,
            };

            let sig = serde_json::to_string(&(
                &next_state.active_hwnd,
                next_state.desktop_hidden,
                next_state.monitor_count,
                &next_state.windows,
                &next_state.recent,
            ))
            .unwrap_or_default();
            let changed = force_emit || sig != st.last_sig;
            st.last_sig = sig;
            let json = serde_json::to_string(&next_state).unwrap_or_else(|_| "{}".to_string());
            st.state = next_state;
            st.last_json = json.clone();

            if now - st.last_saved_ms > 15_000 {
                self.save_recent_locked(&mut st, false);
            }

            emit_json = if changed { Some(json) } else { None };
        }

        if let Some(json) = emit_json {
            if let Some(cb) = self.on_change.lock().unwrap().as_ref() {
                cb(json);
            }
        }
    }

    fn inspect_window(&self, hwnd: HWND) -> Option<WindowInfo> {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return None;
            }
            if is_cloaked(hwnd) {
                return None;
            }
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOOLWINDOW.0) != 0 {
                return None;
            }
            if (ex & WS_EX_NOACTIVATE.0) != 0 && (ex & WS_EX_APPWINDOW.0) == 0 {
                return None;
            }
            if (ex & WS_EX_APPWINDOW.0) == 0 {
                if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
                    if !owner.0.is_null() {
                        return None;
                    }
                }
            }

            let title = get_window_text(hwnd);
            let title = title.trim();
            if title.is_empty() {
                return None;
            }

            let cls = get_class_name(hwnd);
            if is_ignored_class(&cls) {
                return None;
            }

            if !IsIconic(hwnd).as_bool() {
                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect).is_ok() {
                    if (rect.right - rect.left) < 40 || (rect.bottom - rect.top) < 40 {
                        return None;
                    }
                }
            }

            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 || pid == GetCurrentProcessId() {
                return None;
            }

            let mut exe_path = get_process_path(pid)?;
            let mut proc_name = file_stem(&exe_path);

            if proc_name.eq_ignore_ascii_case("ApplicationFrameHost") {
                let cpid = find_uwp_child_pid(hwnd, pid);
                if cpid == 0 {
                    return None;
                }
                exe_path = get_process_path(cpid)?;
            }

            exe_path = normalize_exe_path(&exe_path);
            proc_name = file_stem(&exe_path);

            if is_ignored_process(&proc_name) {
                return None;
            }
            if exe_path.to_lowercase().contains("corsair icue") {
                return None;
            }

            let name = self.resolve_friendly_name(&exe_path, &proc_name);
            Some(WindowInfo {
                exe_path,
                name,
                title: title.to_string(),
            })
        }
    }

    fn resolve_friendly_name(&self, exe_path: &str, proc_name: &str) -> String {
        if let Some(pretty) = pretty_name(proc_name) {
            return pretty.to_string();
        }
        {
            let st = self.inner.lock().unwrap();
            if let Some(cached) = st.friendly_cache.get(exe_path) {
                return cached.clone();
            }
        }
        let mut name = read_version_product_name(exe_path).unwrap_or_else(|| proc_name.to_string());
        for prefix in ["Microsoft ", "Google "] {
            if let Some(rest) = name.strip_prefix(prefix) {
                name = rest.to_string();
            }
        }
        if name.eq_ignore_ascii_case("Visual Studio Code") {
            name = "VS Code".to_string();
        }
        let name = name.trim();
        let name = if name.is_empty()
            || name.len() > 28
            || name.to_lowercase().contains("operating system")
            || name.to_lowercase().ends_with(".exe")
        {
            proc_name.to_string()
        } else {
            name.to_string()
        };
        let final_name: String = name.chars().take(20).collect::<String>().trim_end().to_string();
        self.inner
            .lock()
            .unwrap()
            .friendly_cache
            .insert(exe_path.to_string(), final_name.clone());
        final_name
    }

    fn load_recent(&self) {
        let Ok(raw) = fs::read_to_string(&self.recent_file) else {
            return;
        };
        let Ok(list) = serde_json::from_str::<Vec<RecentApp>>(&raw) else {
            return;
        };
        let mut st = self.inner.lock().unwrap();
        for mut item in list {
            if item.id.is_empty() || item.exe_path.is_empty() {
                continue;
            }
            if item.icon.is_none() && Path::new(&item.exe_path).exists() {
                item.icon = self.icons.ensure_icon(&item.exe_path, HWND::default());
            }
            st.recent.insert(item.id.to_lowercase(), item);
        }
    }

    fn seed_from_taskbar_pinned(&self) {
        if self.inner.lock().unwrap().recent.len() >= 6 {
            return;
        }
        let Ok(appdata) = std::env::var("APPDATA") else {
            return;
        };
        let pinned_dir = Path::new(&appdata)
            .join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
        let Ok(entries) = fs::read_dir(&pinned_dir) else {
            return;
        };

        let mut lnks: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            })
            .collect();
        lnks.sort_by_key(|p| {
            fs::metadata(p)
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH)
        });
        lnks.reverse();

        let mut seed_ts = now_ms() - 3_600_000;
        for lnk in lnks {
            let Some(target) = resolve_lnk_target(&lnk) else {
                continue;
            };
            let target = normalize_exe_path(&target);
            if !target.to_lowercase().ends_with(".exe") || !Path::new(&target).exists() {
                continue;
            }
            let proc_name = file_stem(&target);
            if is_ignored_process(&proc_name) {
                continue;
            }
            let name = self.resolve_friendly_name(&target, &proc_name);
            let id = IconCache::key_for_path(&target);
            let icon = self.icons.ensure_icon(&target, HWND::default());
            let mut st = self.inner.lock().unwrap();
            if !st.recent.contains_key(&id) {
                st.recent.insert(
                    id.clone(),
                    RecentApp {
                        id,
                        name,
                        exe_path: target,
                        icon,
                        last_used: seed_ts,
                        running: false,
                    },
                );
                seed_ts -= 60_000;
            }
        }
        let mut st = self.inner.lock().unwrap();
        self.save_recent_locked(&mut st, true);
    }

    pub fn save_recent_now(&self) {
        let mut st = self.inner.lock().unwrap();
        self.save_recent_locked(&mut st, true);
    }

    fn save_recent_locked(&self, st: &mut TrackerInner, force: bool) {
        let now = now_ms();
        if !force && now - st.last_saved_ms < 10_000 {
            return;
        }
        st.last_saved_ms = now;
        let mut top: Vec<RecentApp> = st.recent.values().cloned().collect();
        top.sort_by(|a, b| b.last_used.cmp(&a.last_used));
        top.truncate(32);
        if let Ok(json) = serde_json::to_string_pretty(&top) {
            let tmp = self.recent_file.with_extension("json.tmp");
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(&tmp, &self.recent_file);
            }
        }
    }
}

fn record_recent_locked(
    recent: &mut HashMap<String, RecentApp>,
    exe_path: &str,
    name: &str,
    ts: i64,
    icon: Option<String>,
) {
    let id = IconCache::key_for_path(exe_path);
    if let Some(existing) = recent.get_mut(&id) {
        existing.name = name.to_string();
        existing.exe_path = exe_path.to_string();
        if icon.is_some() {
            existing.icon = icon;
        }
        if ts > existing.last_used {
            existing.last_used = ts;
        }
    } else {
        recent.insert(
            id.clone(),
            RecentApp {
                id,
                name: name.to_string(),
                exe_path: exe_path.to_string(),
                icon,
                last_used: ts,
                running: true,
            },
        );
    }
}

fn normalize_exe_path(exe_path: &str) -> String {
    let lower = exe_path.to_lowercase();
    if lower.ends_with("\\steamwebhelper.exe") {
        // Resolve ...\Steam\bin\cef\cef.win64\steamwebhelper.exe -> ...\Steam\steam.exe
        let p = Path::new(exe_path);
        for anc in p.ancestors().skip(1) {
            let candidate = anc.join("steam.exe");
            if candidate.exists() {
                return candidate.to_string_lossy().into_owned();
            }
        }
    }
    exe_path.to_string()
}

fn resolve_lnk_target(lnk_path: &Path) -> Option<String> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = link.cast().ok()?;
        let wide: Vec<u16> = lnk_path
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        pf.Load(PCWSTR(wide.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]);
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

fn launch_exe(exe_path: &str) -> bool {
    let file_w: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
    let dir_w: Vec<u16> = Path::new(exe_path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let open_w: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let res = ShellExecuteW(
            None,
            PCWSTR(open_w.as_ptr()),
            PCWSTR(file_w.as_ptr()),
            PCWSTR::null(),
            if dir_w.len() > 1 {
                PCWSTR(dir_w.as_ptr())
            } else {
                PCWSTR::null()
            },
            SW_SHOWNORMAL,
        );
        (res.0 as isize) > 32
    }
}

pub fn force_foreground(hwnd: HWND) {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        let _ = AllowSetForegroundWindow(u32::MAX);
        let fg = GetForegroundWindow();
        let cur_thread = GetCurrentThreadId();
        let fg_thread = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let target_thread = GetWindowThreadProcessId(hwnd, None);

        // Zero-delta mouse input satisfies Windows' foreground activation rule from secondary touchscreens.
        let inp = [INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: MOUSEEVENTF_MOVE,
                    ..Default::default()
                },
            },
        }];
        SendInput(&inp, size_of::<INPUT>() as i32);

        let attached_fg = fg_thread != 0
            && fg_thread != cur_thread
            && AttachThreadInput(cur_thread, fg_thread, true).as_bool();
        let attached_target = target_thread != 0
            && target_thread != cur_thread
            && AttachThreadInput(cur_thread, target_thread, true).as_bool();

        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);

        if attached_target {
            let _ = AttachThreadInput(cur_thread, target_thread, false);
        }
        if attached_fg {
            let _ = AttachThreadInput(cur_thread, fg_thread, false);
        }
    }
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut c_void,
            size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
    }
}

fn get_window_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 2) as usize];
        let got = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..got.max(0) as usize])
    }
}

fn get_class_name(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 128];
        let got = GetClassNameW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..got.max(0) as usize])
    }
}

fn get_process_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(h);
        if ok && size > 0 {
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        } else {
            None
        }
    }
}

fn find_uwp_child_pid(parent: HWND, host_pid: u32) -> u32 {
    struct Ctx {
        host: u32,
        found: u32,
    }
    unsafe extern "system" fn child_cb(child: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(child, Some(&mut pid));
        if pid != 0 && pid != ctx.host {
            ctx.found = pid;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut ctx = Ctx {
        host: host_pid,
        found: 0,
    };
    unsafe {
        let _ = EnumChildWindows(
            Some(parent),
            Some(child_cb),
            LPARAM(&mut ctx as *mut _ as isize),
        );
    }
    ctx.found
}

fn read_version_product_name(exe_path: &str) -> Option<String> {
    let wide: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), Some(&mut handle));
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(wide.as_ptr()), Some(0), size, data.as_mut_ptr() as *mut c_void)
            .ok()?;

        let trans_q: Vec<u16> = "\\VarFileInfo\\Translation\0".encode_utf16().collect();
        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len: u32 = 0;
        let (lang, cp) = if VerQueryValueW(
            data.as_ptr() as *const c_void,
            PCWSTR(trans_q.as_ptr()),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            && len >= 4
            && !ptr.is_null()
        {
            let pair = std::slice::from_raw_parts(ptr as *const u16, 2);
            (pair[0], pair[1])
        } else {
            (0x0409, 0x04B0)
        };

        for field in ["ProductName", "FileDescription"] {
            let sub = format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\{field}\0");
            let sub_w: Vec<u16> = sub.encode_utf16().collect();
            let mut val_ptr: *mut c_void = std::ptr::null_mut();
            let mut val_len: u32 = 0;
            if VerQueryValueW(
                data.as_ptr() as *const c_void,
                PCWSTR(sub_w.as_ptr()),
                &mut val_ptr,
                &mut val_len,
            )
            .as_bool()
                && val_len > 1
                && !val_ptr.is_null()
            {
                let slice = std::slice::from_raw_parts(val_ptr as *const u16, val_len as usize);
                let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                let s = String::from_utf16_lossy(&slice[..end]).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }
}

fn clean_subtitle(title: &str, app_name: &str) -> String {
    let mut t = title.trim().to_string();
    if t.is_empty() || t.eq_ignore_ascii_case(app_name) {
        return String::new();
    }
    let app_lo = app_name.to_lowercase();
    for sep in [" - ", " \u{2014} ", " \u{2013} ", " | "] {
        if let Some(idx) = t.rfind(sep) {
            let tail = t[idx + sep.len()..].trim().to_lowercase();
            if tail == app_lo || tail.contains(&app_lo) || app_lo.contains(&tail) {
                t = t[..idx].trim().to_string();
            }
        }
    }
    if t.eq_ignore_ascii_case(app_name) {
        String::new()
    } else {
        t
    }
}

fn file_stem(exe_path: &str) -> String {
    Path::new(exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string()
}

fn parse_hwnd(s: Option<&str>) -> Option<HWND> {
    let v = s?.parse::<isize>().ok()?;
    if v == 0 {
        None
    } else {
        Some(HWND(v as *mut c_void))
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn ok(action: &str, label: String) -> ActionResult {
    ActionResult {
        ok: true,
        action: action.to_string(),
        label,
        error: None,
    }
}

fn fail(action: &str, err: &str) -> ActionResult {
    ActionResult {
        ok: false,
        action: action.to_string(),
        label: String::new(),
        error: Some(err.to_string()),
    }
}

fn is_ignored_process(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "icue"
            | "icueupdateservice"
            | "icuedevicepluginhost"
            | "textinputhost"
            | "searchhost"
            | "startmenuexperiencehost"
            | "shellexperiencehost"
            | "lockapp"
            | "applicationframehost"
            | "systemsettingsbroker"
            | "shellhost"
            | "nvidia overlay"
            | "nvidia share"
            | "nvcontainer"
            | "gamebar"
            | "edge-touch-fix"
            | "app-dock-helper"
            | "ai-chat-helper"
            | "audiodeckhelper"
            | "discord-helper"
            | "msedgewebview2"
            | "widgets"
            | "widgetservice"
            | "crossdeviceresume"
            | "phoneexperiencehost"
    )
}

fn is_ignored_class(cls: &str) -> bool {
    matches!(
        cls,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "ForegroundStaging"
            | "EdgeUiInputTopWndClass"
            | "MultitaskingViewFrame"
            | "TaskListThumbnailWnd"
            | "NotifyIconOverflowWindow"
    )
}

fn pretty_name(proc_name: &str) -> Option<&'static str> {
    Some(match proc_name.to_lowercase().as_str() {
        "code" => "VS Code",
        "cursor" => "Cursor",
        "antigravity" => "Antigravity",
        "chrome" => "Chrome",
        "msedge" => "Edge",
        "opera" => "Opera GX",
        "zen" => "Zen",
        "firefox" => "Firefox",
        "brave" => "Brave",
        "discord" => "Discord",
        "spotify" => "Spotify",
        "spotifast" => "Spotifast",
        "explorer" => "Explorer",
        "windowsterminal" => "Terminal",
        "powershell" | "pwsh" => "PowerShell",
        "cmd" => "Command",
        "claude" => "Claude",
        "steam" | "steamwebhelper" => "Steam",
        "obs64" => "OBS Studio",
        "notepad" => "Notepad",
        "notepad++" => "Notepad++",
        "figma" => "Figma",
        "canva" => "Canva",
        "notion" => "Notion",
        "slack" => "Slack",
        "vlc" => "VLC",
        "photoshop" => "Photoshop",
        "illustrator" => "Illustrator",
        "afterfx" => "After Effects",
        "blender" => "Blender",
        "unity" => "Unity",
        "godot" => "Godot",
        "taskmgr" => "Task Mgr",
        "snippingtool" => "Snipping",
        "calc" | "calculatorapp" => "Calculator",
        "systemsettings" => "Settings",
        "mspaint" => "Paint",
        "whatsapp" => "WhatsApp",
        "telegram" => "Telegram",
        "winword" => "Word",
        "excel" => "Excel",
        "powerpnt" => "PowerPoint",
        "obsidian" => "Obsidian",
        "t3code" => "T3 Code",
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct MonitorRect {
    handle: isize,
    work: RECT,
    bounds: RECT,
    primary: bool,
}

fn list_all_monitors() -> Vec<MonitorRect> {
    let mut out: Vec<MonitorRect> = Vec::new();
    unsafe extern "system" fn mon_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let vec = &mut *(lparam.0 as *mut Vec<MonitorRect>);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            vec.push(MonitorRect {
                handle: hmon.0 as isize,
                work: mi.rcWork,
                bounds: mi.rcMonitor,
                primary: (mi.dwFlags & 1) != 0,
            });
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(mon_cb),
            LPARAM(&mut out as *mut _ as isize),
        );
    }
    out
}

/// Returns desktop monitors excluding ultra-wide touch strips (like the 2560x720 Xeneon Edge)
/// whenever at least one normal desktop monitor is present.
fn list_desktop_monitors() -> Vec<MonitorRect> {
    let all = list_all_monitors();
    let desktop: Vec<MonitorRect> = all
        .iter()
        .copied()
        .filter(|m| {
            let w = (m.bounds.right - m.bounds.left).max(1) as f32;
            let h = (m.bounds.bottom - m.bounds.top).max(1) as f32;
            !(w / h > 3.1 && h <= 800.0)
        })
        .collect();
    let mut list = if desktop.is_empty() { all } else { desktop };
    list.sort_by(|a, b| {
        b.primary
            .cmp(&a.primary)
            .then_with(|| a.bounds.left.cmp(&b.bounds.left))
            .then_with(|| a.bounds.top.cmp(&b.bounds.top))
    });
    list
}

fn monitor_work_for(hwnd: HWND) -> Option<RECT> {
    monitor_work(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
}

pub fn monitor_work(hmon: HMONITOR) -> Option<RECT> {
    unsafe {
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            // If a window happens to be on the Xeneon Edge strip, snap it onto the primary desktop monitor instead.
            let w = (mi.rcMonitor.right - mi.rcMonitor.left).max(1) as f32;
            let h = (mi.rcMonitor.bottom - mi.rcMonitor.top).max(1) as f32;
            if w / h > 3.1 && h <= 800.0 {
                if let Some(primary) = list_desktop_monitors().first() {
                    return Some(primary.work);
                }
            }
            return Some(mi.rcWork);
        }
    }
    list_desktop_monitors().first().map(|m| m.work)
}

fn dwm_border_margins(hwnd: HWND) -> (i32, i32, i32, i32) {
    unsafe {
        let mut win = RECT::default();
        let mut ext = RECT::default();
        if GetWindowRect(hwnd, &mut win).is_ok()
            && DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut ext as *mut _ as *mut c_void,
                size_of::<RECT>() as u32,
            )
            .is_ok()
        {
            let l = (ext.left - win.left).clamp(0, 24);
            let t = (ext.top - win.top).clamp(0, 24);
            let r = (win.right - ext.right).clamp(0, 24);
            let b = (win.bottom - ext.bottom).clamp(0, 24);
            return (l, t, r, b);
        }
    }
    (0, 0, 0, 0)
}

fn set_window_bounds_compensated(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) -> bool {
    let (pl, pt, pr, pb) = dwm_border_margins(hwnd);
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            x - pl,
            y - pt,
            (w + pl + pr).max(200),
            (h + pt + pb).max(160),
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .is_ok()
    }
}

fn window_monitor_index(hwnd: HWND, monitors: &[MonitorRect]) -> usize {
    let cur = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST).0 as isize };
    monitors.iter().position(|m| m.handle == cur).unwrap_or(0)
}

fn snap_window(hwnd: HWND, preset: &str, target_monitor: Option<usize>) -> bool {
    let monitors = list_desktop_monitors();
    let work = target_monitor
        .and_then(|idx| monitors.get(idx).map(|m| m.work))
        .or_else(|| monitor_work_for(hwnd));
    let Some(work) = work else {
        return false;
    };
    let wx = work.left;
    let wy = work.top;
    let ww = (work.right - work.left).max(400);
    let wh = (work.bottom - work.top).max(300);

    unsafe {
        if preset == "max" {
            if IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            // Place inside the chosen monitor first so SW_MAXIMIZE always maximizes on the right monitor (main OR tablet).
            let _ = set_window_bounds_compensated(
                hwnd,
                wx + ww / 8,
                wy + wh / 8,
                (ww * 3) / 4,
                (wh * 3) / 4,
            );
            let _ = ShowWindowAsync(hwnd, SW_MAXIMIZE);
            return true;
        }
        if IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }

    let (x, y, w, h) = match preset {
        "left" => (wx, wy, ww / 2, wh),
        "right" => (wx + ww / 2, wy, ww - ww / 2, wh),
        "top" => (wx, wy, ww, wh / 2),
        "bottom" => (wx, wy + wh / 2, ww, wh - wh / 2),
        "top-left" => (wx, wy, ww / 2, wh / 2),
        "top-right" => (wx + ww / 2, wy, ww - ww / 2, wh / 2),
        "bot-left" => (wx, wy + wh / 2, ww / 2, wh - wh / 2),
        "bot-right" => (wx + ww / 2, wy + wh / 2, ww - ww / 2, wh - wh / 2),
        "center" => {
            let cw = (ww * 78) / 100;
            let ch = (wh * 84) / 100;
            (wx + (ww - cw) / 2, wy + (wh - ch) / 2, cw, ch)
        }
        _ => return false,
    };

    // Call twice when crossing DPI-different monitors (e.g. 1440p -> 1080p tablet) so Windows recalculates per-monitor DPI frame bounds cleanly.
    let ok = set_window_bounds_compensated(hwnd, x, y, w, h);
    let _ = set_window_bounds_compensated(hwnd, x, y, w, h);
    ok
}

fn move_to_monitor(hwnd: HWND, target_idx: usize) -> bool {
    let monitors = list_desktop_monitors();
    let Some(&next) = monitors.get(target_idx) else {
        return false;
    };
    let cur = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST).0 as isize };
    let src_idx = monitors.iter().position(|m| m.handle == cur).unwrap_or(0);
    let src = monitors[src_idx];

    let was_max = unsafe { IsZoomed(hwnd).as_bool() };
    unsafe {
        if IsIconic(hwnd).as_bool() || was_max {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }

    let nw = (next.work.right - next.work.left).max(400);
    let nh = (next.work.bottom - next.work.top).max(300);

    if was_max {
        let _ = set_window_bounds_compensated(
            hwnd,
            next.work.left + nw / 8,
            next.work.top + nh / 8,
            (nw * 3) / 4,
            (nh * 3) / 4,
        );
        unsafe {
            let _ = ShowWindowAsync(hwnd, SW_MAXIMIZE);
        }
        return true;
    }

    let mut cur_rect = RECT::default();
    let ok = unsafe { GetWindowRect(hwnd, &mut cur_rect).is_ok() };
    let (tx, ty, tw, th) = if ok {
        let sw = (src.work.right - src.work.left).max(400) as f32;
        let sh = (src.work.bottom - src.work.top).max(300) as f32;
        let rx = ((cur_rect.left - src.work.left) as f32 / sw).clamp(0.0, 0.85);
        let ry = ((cur_rect.top - src.work.top) as f32 / sh).clamp(0.0, 0.85);
        let rw = ((cur_rect.right - cur_rect.left) as f32 / sw).clamp(0.25, 1.0);
        let rh = ((cur_rect.bottom - cur_rect.top) as f32 / sh).clamp(0.25, 1.0);
        let tw = (rw * nw as f32).round() as i32;
        let th = (rh * nh as f32).round() as i32;
        let tx = next.work.left + ((rx * nw as f32).round() as i32).min((nw - tw).max(0));
        let ty = next.work.top + ((ry * nh as f32).round() as i32).min((nh - th).max(0));
        (tx, ty, tw, th)
    } else {
        let cw = (nw * 78) / 100;
        let ch = (nh * 84) / 100;
        (
            next.work.left + (nw - cw) / 2,
            next.work.top + (nh - ch) / 2,
            cw,
            ch,
        )
    };

    let ok = set_window_bounds_compensated(hwnd, tx, ty, tw, th);
    let _ = set_window_bounds_compensated(hwnd, tx, ty, tw, th);
    ok
}

fn move_to_next_monitor(hwnd: HWND) -> bool {
    let monitors = list_desktop_monitors();
    if monitors.len() < 2 {
        return false;
    }
    let idx = window_monitor_index(hwnd, &monitors);
    move_to_monitor(hwnd, (idx + 1) % monitors.len())
}

fn preset_label(preset: &str) -> &'static str {
    match preset {
        "left" => "Left Half",
        "right" => "Right Half",
        "max" => "Maximize",
        "center" => "Center",
        "top" => "Top Half",
        "bottom" => "Bottom Half",
        "top-left" => "Top Left",
        "top-right" => "Top Right",
        "bot-left" => "Bottom Left",
        "bot-right" => "Bottom Right",
        _ => "Snapped",
    }
}
