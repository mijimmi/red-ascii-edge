use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    TerminateProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, EnumWindows, GetForegroundWindow,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    PostMessageW, SetForegroundWindow, ShowWindow, ASFW_ANY, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
    WM_CLOSE,
};

use crate::steam::{find_art_file, read_steam_running_appid, scan_steam_library, SteamGame, SteamLibrary};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(default)]
    pub favorites: Vec<u32>,
    #[serde(default)]
    pub hidden: Vec<u32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RunningGame {
    pub appid: u32,
    pub name: String,
    pub pids: Vec<u32>,
    pub hwnd: u64,
    pub focused: bool,
    pub minimized: bool,
    pub started_at: u64,
    pub playtime_mins: u64,
    pub has_header: bool,
    pub has_hero: bool,
    pub has_capsule: bool,
    pub has_logo: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct LaunchingGame {
    pub appid: u32,
    pub name: String,
    pub started_at: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct GameItem {
    pub appid: u32,
    pub name: String,
    pub size_bytes: u64,
    pub last_played: u64,
    pub playtime_mins: u64,
    pub utility: bool,
    pub favorite: bool,
    pub running: bool,
    pub has_header: bool,
    pub has_hero: bool,
    pub has_capsule: bool,
    pub has_logo: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct DeckState {
    pub steam_found: bool,
    pub running: Option<RunningGame>,
    pub launching: Option<LaunchingGame>,
    pub games: Vec<GameItem>,
    pub total_games: usize,
    pub updated_at: u64,
}

struct Inner {
    lib: SteamLibrary,
    prefs: Prefs,
    prefs_path: PathBuf,
    running_appid: Option<u32>,
    running_since: HashMap<u32, u64>,
    launching: Option<LaunchingGame>,
    last_json: String,
    last_scan_sec: u64,
    on_change: Option<Box<dyn Fn(String) + Send + Sync>>,
}

pub struct GameMonitor {
    inner: Mutex<Inner>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn now_sec() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn load_prefs(path: &Path) -> Prefs {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_prefs(path: &Path, prefs: &Prefs) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(prefs) {
        let _ = fs::write(path, json);
    }
}

fn query_process_image(pid: u32) -> Option<String> {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return None;
        };
        let mut buf: Vec<u16> = vec![0; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && size > 0 {
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        } else {
            None
        }
    }
}

/// Find running processes whose exe path lives inside an installed Steam game's folder.
fn scan_game_processes(dir_map: &[(String, u32)]) -> HashMap<u32, Vec<u32>> {
    let mut found: HashMap<u32, Vec<u32>> = HashMap::new();
    if dir_map.is_empty() {
        return found;
    }
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                if pid > 4 {
                    if let Some(img) = query_process_image(pid) {
                        let lower = img.replace('/', "\\").to_ascii_lowercase();
                        for (prefix, appid) in dir_map {
                            if lower.starts_with(prefix) {
                                found.entry(*appid).or_default().push(pid);
                                break;
                            }
                        }
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    found
}

#[derive(Clone, Debug)]
struct WinInfo {
    hwnd: HWND,
    pid: u32,
    title: String,
    minimized: bool,
}

unsafe extern "system" fn enum_windows_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<WinInfo>);
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return BOOL(1);
    }
    let mut buf: Vec<u16> = vec![0; (len as usize) + 1];
    let got = GetWindowTextW(hwnd, &mut buf);
    if got <= 0 {
        return BOOL(1);
    }
    let title = String::from_utf16_lossy(&buf[..got as usize]);
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid != 0 {
        list.push(WinInfo {
            hwnd,
            pid,
            title,
            minimized: IsIconic(hwnd).as_bool(),
        });
    }
    BOOL(1)
}

fn list_visible_windows() -> Vec<WinInfo> {
    let mut list = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_windows_cb), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

fn find_game_window(
    windows: &[WinInfo],
    pids: &[u32],
    game_name: &str,
) -> Option<WinInfo> {
    let pid_set: HashSet<u32> = pids.iter().copied().collect();
    if !pid_set.is_empty() {
        if let Some(w) = windows.iter().find(|w| pid_set.contains(&w.pid)) {
            return Some(w.clone());
        }
    }
    // Fallback for anti-cheat protected processes: match visible window title cleanly
    let needle = game_name.trim().to_ascii_lowercase();
    if needle.len() >= 3 {
        if let Some(w) = windows.iter().find(|w| {
            let t = w.title.to_ascii_lowercase();
            t == needle || t.contains(&needle)
        }) {
            return Some(w.clone());
        }
    }
    None
}

fn shell_open_uri(uri: &str) -> Result<(), String> {
    let op = wide("open");
    let target = wide(uri);
    unsafe {
        let res = ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOW,
        );
        if (res.0 as isize) <= 32 {
            Err(format!("ShellExecute failed ({})", res.0 as isize))
        } else {
            Ok(())
        }
    }
}

fn focus_hwnd(hwnd: HWND) {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let fg = GetForegroundWindow();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let cur_tid = GetCurrentThreadId();
        let tgt_tid = GetWindowThreadProcessId(hwnd, None);
        if fg_tid != 0 && fg_tid != cur_tid {
            let _ = AttachThreadInput(cur_tid, fg_tid, true);
        }
        if tgt_tid != 0 && tgt_tid != cur_tid {
            let _ = AttachThreadInput(cur_tid, tgt_tid, true);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if tgt_tid != 0 && tgt_tid != cur_tid {
            let _ = AttachThreadInput(cur_tid, tgt_tid, false);
        }
        if fg_tid != 0 && fg_tid != cur_tid {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
    }
}

impl GameMonitor {
    pub fn new(data_dir: &Path) -> Arc<Self> {
        let prefs_path = data_dir.join("prefs.json");
        let prefs = load_prefs(&prefs_path);
        let lib = scan_steam_library();
        let mon = Arc::new(Self {
            inner: Mutex::new(Inner {
                lib,
                prefs,
                prefs_path,
                running_appid: None,
                running_since: HashMap::new(),
                launching: None,
                last_json: String::new(),
                last_scan_sec: now_sec(),
                on_change: None,
            }),
        });
        mon.poll(false);
        mon
    }

    pub fn set_on_change<F>(&self, cb: F)
    where
        F: Fn(String) + Send + Sync + 'static,
    {
        let mut inner = self.inner.lock().unwrap();
        inner.on_change = Some(Box::new(cb));
    }

    pub fn snapshot_json(&self) -> String {
        let inner = self.inner.lock().unwrap();
        if !inner.last_json.is_empty() {
            return inner.last_json.clone();
        }
        "{}".to_string()
    }

    pub fn resolve_art(&self, appid: u32, kind: &str) -> Option<PathBuf> {
        let inner = self.inner.lock().unwrap();
        let steam_path = inner.lib.steam_path.as_ref()?;
        find_art_file(steam_path, appid, kind)
    }

    pub fn poll(&self, force_rescan: bool) {
        let now = now_sec();
        let (dir_map, should_rescan) = {
            let inner = self.inner.lock().unwrap();
            let due = force_rescan || now.saturating_sub(inner.last_scan_sec) >= 60;
            (inner.lib.dir_map.clone(), due)
        };

        let fresh_lib = if should_rescan {
            Some(scan_steam_library())
        } else {
            None
        };

        let active_dir_map = fresh_lib
            .as_ref()
            .map(|l| l.dir_map.as_slice())
            .unwrap_or(&dir_map);
        let reg_appid = read_steam_running_appid();
        let proc_map = scan_game_processes(active_dir_map);
        let windows = list_visible_windows();
        let fg_hwnd = unsafe { GetForegroundWindow() };

        let notify = {
            let mut inner = self.inner.lock().unwrap();
            if let Some(lib) = fresh_lib {
                inner.lib = lib;
                inner.last_scan_sec = now;
            }

            // Pick active running game: prefer Steam registry RunningAppID (if non-utility),
            // otherwise any running game process inside a Steam install directory.
            let mut active_id: Option<u32> = None;
            if reg_appid != 0 {
                let is_util = inner
                    .lib
                    .games
                    .iter()
                    .find(|g| g.appid == reg_appid)
                    .map(|g| g.utility)
                    .unwrap_or(false);
                if !is_util {
                    active_id = Some(reg_appid);
                }
            }
            if active_id.is_none() {
                // If multiple non-utility game processes exist, prefer the previously active one or the one with a visible window.
                if let Some(prev) = inner.running_appid {
                    if proc_map.contains_key(&prev) {
                        active_id = Some(prev);
                    }
                }
                if active_id.is_none() {
                    active_id = proc_map.keys().copied().next();
                }
            }

            // Track session start timestamps
            if let Some(aid) = active_id {
                inner.running_since.entry(aid).or_insert(now);
                // Clear launching banner once game is confirmed running
                if inner.launching.as_ref().map(|l| l.appid) == Some(aid) {
                    inner.launching = None;
                }
            }
            inner.running_since.retain(|k, _| Some(*k) == active_id);
            inner.running_appid = active_id;

            // Expire stale launching banner after 45s
            if let Some(ref l) = inner.launching {
                if now.saturating_sub(l.started_at) > 45 {
                    inner.launching = None;
                }
            }

            let running_game = active_id.map(|aid| {
                let g: Option<&SteamGame> = inner.lib.games.iter().find(|x| x.appid == aid);
                let name = g
                    .map(|x| x.name.clone())
                    .unwrap_or_else(|| format!("Steam App {aid}"));
                let pids = proc_map.get(&aid).cloned().unwrap_or_default();
                let win = find_game_window(&windows, &pids, &name);
                let hwnd_val = win.as_ref().map(|w| w.hwnd.0 as usize as u64).unwrap_or(0);
                let focused = win
                    .as_ref()
                    .map(|w| w.hwnd == fg_hwnd)
                    .unwrap_or(false);
                let minimized = win.as_ref().map(|w| w.minimized).unwrap_or(false);
                let started_at = *inner.running_since.get(&aid).unwrap_or(&now);

                RunningGame {
                    appid: aid,
                    name,
                    pids,
                    hwnd: hwnd_val,
                    focused,
                    minimized,
                    started_at,
                    playtime_mins: g.map(|x| x.playtime_mins).unwrap_or(0),
                    has_header: g.map(|x| x.has_header).unwrap_or(false),
                    has_hero: g.map(|x| x.has_hero).unwrap_or(false),
                    has_capsule: g.map(|x| x.has_capsule).unwrap_or(false),
                    has_logo: g.map(|x| x.has_logo).unwrap_or(false),
                }
            });

            let fav_set: HashSet<u32> = inner.prefs.favorites.iter().copied().collect();
            let games: Vec<GameItem> = inner
                .lib
                .games
                .iter()
                .map(|g| GameItem {
                    appid: g.appid,
                    name: g.name.clone(),
                    size_bytes: g.size_bytes,
                    last_played: g.last_played,
                    playtime_mins: g.playtime_mins,
                    utility: g.utility,
                    favorite: fav_set.contains(&g.appid),
                    running: active_id == Some(g.appid),
                    has_header: g.has_header,
                    has_hero: g.has_hero,
                    has_capsule: g.has_capsule,
                    has_logo: g.has_logo,
                })
                .collect();

            let total_games = games.iter().filter(|g| !g.utility).count();

            // Build comparable payload without updated_at churn so we only push when meaningful state changes
            let state = DeckState {
                steam_found: inner.lib.steam_path.is_some(),
                running: running_game,
                launching: inner.launching.clone(),
                games,
                total_games,
                updated_at: inner.last_scan_sec,
            };

            let json = serde_json::to_string(&state).unwrap_or_else(|_| "{}".to_string());
            if json != inner.last_json {
                inner.last_json = json.clone();
                if let Some(ref cb) = inner.on_change {
                    Some((json, cb as *const _ as usize))
                } else {
                    None
                }
            } else {
                None
            }
        };

        if let Some((json, _)) = notify {
            let inner = self.inner.lock().unwrap();
            if let Some(ref cb) = inner.on_change {
                cb(json);
            }
        }
    }

    pub fn launch_game(&self, appid: u32) -> Result<String, String> {
        let name = {
            let mut inner = self.inner.lock().unwrap();
            let name = inner
                .lib
                .games
                .iter()
                .find(|g| g.appid == appid)
                .map(|g| g.name.clone())
                .unwrap_or_else(|| format!("App {appid}"));
            inner.launching = Some(LaunchingGame {
                appid,
                name: name.clone(),
                started_at: now_sec(),
            });
            name
        };
        shell_open_uri(&format!("steam://rungameid/{appid}"))?;
        self.poll(false);
        Ok(name)
    }

    pub fn focus_running(&self) -> Result<(), String> {
        let (aid, dir_map, name) = {
            let inner = self.inner.lock().unwrap();
            let aid = inner.running_appid.ok_or("No game is running.")?;
            let name = inner
                .lib
                .games
                .iter()
                .find(|g| g.appid == aid)
                .map(|g| g.name.clone())
                .unwrap_or_default();
            (aid, inner.lib.dir_map.clone(), name)
        };
        let proc_map = scan_game_processes(&dir_map);
        let pids = proc_map.get(&aid).cloned().unwrap_or_default();
        let windows = list_visible_windows();
        let win = find_game_window(&windows, &pids, &name).ok_or("Could not find the game window.")?;
        focus_hwnd(win.hwnd);
        self.poll(false);
        Ok(())
    }

    pub fn minimize_running(&self) -> Result<(), String> {
        let (aid, dir_map, name) = {
            let inner = self.inner.lock().unwrap();
            let aid = inner.running_appid.ok_or("No game is running.")?;
            let name = inner
                .lib
                .games
                .iter()
                .find(|g| g.appid == aid)
                .map(|g| g.name.clone())
                .unwrap_or_default();
            (aid, inner.lib.dir_map.clone(), name)
        };
        let proc_map = scan_game_processes(&dir_map);
        let pids = proc_map.get(&aid).cloned().unwrap_or_default();
        let windows = list_visible_windows();
        let win = find_game_window(&windows, &pids, &name).ok_or("Could not find the game window.")?;
        unsafe {
            let _ = ShowWindow(win.hwnd, SW_MINIMIZE);
        }
        self.poll(false);
        Ok(())
    }

    pub fn close_running(&self, force: bool) -> Result<(), String> {
        let (aid, dir_map, name) = {
            let inner = self.inner.lock().unwrap();
            let aid = inner.running_appid.ok_or("No game is running.")?;
            let name = inner
                .lib
                .games
                .iter()
                .find(|g| g.appid == aid)
                .map(|g| g.name.clone())
                .unwrap_or_default();
            (aid, inner.lib.dir_map.clone(), name)
        };

        let proc_map = scan_game_processes(&dir_map);
        let mut pids = proc_map.get(&aid).cloned().unwrap_or_default();
        let windows = list_visible_windows();

        if let Some(win) = find_game_window(&windows, &pids, &name) {
            if !pids.contains(&win.pid) {
                pids.push(win.pid);
            }
        }

        if !force {
            let pid_set: HashSet<u32> = pids.iter().copied().collect();
            let mut sent = false;
            for w in &windows {
                if pid_set.contains(&w.pid) {
                    unsafe {
                        let _ = PostMessageW(Some(w.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    sent = true;
                }
            }
            if sent {
                return Ok(());
            }
            // No visible window found to send WM_CLOSE — fall through to terminate if we have PIDs
            if pids.is_empty() {
                return Err("Could not find a running process for this game.".to_string());
            }
        }

        if pids.is_empty() {
            return Err("Could not find a running process to terminate.".to_string());
        }

        let mut killed_any = false;
        for pid in &pids {
            unsafe {
                if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, *pid) {
                    if TerminateProcess(h, 1).is_ok() {
                        killed_any = true;
                    }
                    let _ = CloseHandle(h);
                }
            }
            // Also sweep child processes quietly (CREATE_NO_WINDOW = 0x08000000)
            if let Ok(out) = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .creation_flags(0x0800_0000)
                .output()
            {
                if out.status.success() {
                    killed_any = true;
                }
            }
        }

        if killed_any {
            self.poll(false);
            Ok(())
        } else {
            Err("Game could not be closed (may require administrator rights).".to_string())
        }
    }

    pub fn toggle_favorite(&self, appid: u32) -> bool {
        let now_fav = {
            let mut inner = self.inner.lock().unwrap();
            if let Some(pos) = inner.prefs.favorites.iter().position(|&id| id == appid) {
                inner.prefs.favorites.remove(pos);
                save_prefs(&inner.prefs_path, &inner.prefs);
                false
            } else {
                inner.prefs.favorites.push(appid);
                save_prefs(&inner.prefs_path, &inner.prefs);
                true
            }
        };
        self.poll(false);
        now_fav
    }

    pub fn open_steam(&self, target: Option<&str>, appid: Option<u32>) -> Result<(), String> {
        let uri = match target {
            Some("bigpicture") => "steam://open/bigpicture".to_string(),
            Some("downloads") => "steam://open/downloads".to_string(),
            Some("details") => {
                if let Some(id) = appid {
                    format!("steam://nav/games/details/{id}")
                } else {
                    "steam://open/games".to_string()
                }
            }
            _ => "steam://open/games".to_string(),
        };
        shell_open_uri(&uri)
    }
}
