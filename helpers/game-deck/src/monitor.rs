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
    AttachThreadInput, GetCurrentProcess, GetCurrentThreadId, OpenProcess,
    QueryFullProcessImageNameW, SetPriorityClass, TerminateProcess, BELOW_NORMAL_PRIORITY_CLASS,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, EnumWindows, GetForegroundWindow,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    PostMessageW, SetForegroundWindow, ShowWindow, ASFW_ANY, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
    WM_CLOSE,
};

use crate::external::{
    external_dir_entries, find_external_art, scan_external_games, ExternalEntry,
};
use crate::steam::{
    find_art_file, read_steam_running_appid, scan_steam_library, SteamGame, SteamLibrary,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LocalStat {
    #[serde(default)]
    pub playtime_mins: u64,
    #[serde(default)]
    pub last_played: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(default)]
    pub favorites: Vec<u32>,
    #[serde(default)]
    pub hidden: Vec<u32>,
    #[serde(default)]
    pub stats: HashMap<u32, LocalStat>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RunningGame {
    pub appid: u32,
    pub name: String,
    pub source: String,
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
    pub source: String,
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
    externals: Vec<ExternalEntry>,
    all_games: Vec<SteamGame>,
    dir_map: Vec<(String, u32)>,
    data_dir: PathBuf,
    prefs: Prefs,
    prefs_path: PathBuf,
    running_appid: Option<u32>,
    running_since: HashMap<u32, u64>,
    last_credit_sec: u64,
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

/// Ultra-lightweight process matcher:
/// 1) Queries image paths ONLY for the ~10-15 unique PIDs owning a visible window (instead of all ~250 OS processes!).
/// 2) Matches external games by fast in-memory `szExeFile` comparison (zero `OpenProcess` syscalls!).
fn scan_game_processes_light(
    dir_map: &[(String, u32)],
    externals: &[ExternalEntry],
    windows: &[WinInfo],
    full_path_scan: bool,
) -> HashMap<u32, Vec<u32>> {
    let mut found: HashMap<u32, Vec<u32>> = HashMap::new();

    // 1) Check visible window PIDs against install dir prefixes (covers Steam + Epic + custom games with minimal syscalls)
    if !dir_map.is_empty() {
        let mut checked_pids: HashSet<u32> = HashSet::new();
        for w in windows {
            if w.pid <= 4 || !checked_pids.insert(w.pid) {
                continue;
            }
            if let Some(img) = query_process_image(w.pid) {
                let lower = img.replace('/', "\\").to_ascii_lowercase();
                for (prefix, appid) in dir_map {
                    if lower.starts_with(prefix) {
                        found.entry(*appid).or_default().push(w.pid);
                        break;
                    }
                }
            }
        }
    }

    // Build fast exe-name -> (appid, window_hint) lookup for non-Steam games
    let mut exe_map: HashMap<String, Vec<(u32, String)>> = HashMap::new();
    for e in externals {
        for pname in &e.process_names {
            exe_map
                .entry(pname.clone())
                .or_default()
                .push((e.game.appid, e.window_hint.clone()));
        }
    }

    if exe_map.is_empty() && !full_path_scan {
        return found;
    }

    // Map PID -> lowercased window titles for disambiguating shared runtimes like javaw.exe (Minecraft)
    let mut win_titles: HashMap<u32, Vec<String>> = HashMap::new();
    for w in windows {
        win_titles
            .entry(w.pid)
            .or_default()
            .push(w.title.to_ascii_lowercase());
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
                    let end = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let exe_lower = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();

                    if let Some(matches) = exe_map.get(&exe_lower) {
                        for (appid, hint) in matches {
                            let ok = if hint.is_empty() {
                                true
                            } else {
                                win_titles
                                    .get(&pid)
                                    .is_some_and(|ts| ts.iter().any(|t| t.contains(hint.as_str())))
                            };
                            if ok {
                                let list = found.entry(*appid).or_default();
                                if !list.contains(&pid) {
                                    list.push(pid);
                                }
                            }
                        }
                    } else if full_path_scan && !dir_map.is_empty() {
                        if let Some(img) = query_process_image(pid) {
                            let lower = img.replace('/', "\\").to_ascii_lowercase();
                            for (prefix, appid) in dir_map {
                                if lower.starts_with(prefix) {
                                    let list = found.entry(*appid).or_default();
                                    if !list.contains(&pid) {
                                        list.push(pid);
                                    }
                                    break;
                                }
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

fn find_game_window(windows: &[WinInfo], pids: &[u32], game_name: &str) -> Option<WinInfo> {
    let pid_set: HashSet<u32> = pids.iter().copied().collect();
    if !pid_set.is_empty() {
        if let Some(w) = windows.iter().find(|w| pid_set.contains(&w.pid)) {
            return Some(w.clone());
        }
    }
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

fn shell_open(target: &str, args: &str) -> Result<(), String> {
    let op = wide("open");
    let t = wide(target);
    let a = if args.is_empty() { None } else { Some(wide(args)) };
    unsafe {
        let res = ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(t.as_ptr()),
            a.as_ref().map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr())),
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

fn merge_games(
    lib: &SteamLibrary,
    externals: &[ExternalEntry],
    prefs: &Prefs,
) -> (Vec<SteamGame>, Vec<(String, u32)>) {
    let mut all: Vec<SteamGame> = lib.games.clone();
    for ext in externals {
        let mut g = ext.game.clone();
        if let Some(st) = prefs.stats.get(&g.appid) {
            g.playtime_mins = g.playtime_mins.max(st.playtime_mins);
            g.last_played = g.last_played.max(st.last_played);
        }
        all.push(g);
    }
    all.sort_by(|a, b| {
        b.last_played
            .cmp(&a.last_played)
            .then_with(|| b.playtime_mins.cmp(&a.playtime_mins))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    let mut dir_map = lib.dir_map.clone();
    dir_map.extend(external_dir_entries(externals));
    dir_map.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    (all, dir_map)
}

impl GameMonitor {
    pub fn new(data_dir: &Path) -> Arc<Self> {
        unsafe {
            let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
        }
        let prefs_path = data_dir.join("prefs.json");
        let prefs = load_prefs(&prefs_path);
        let lib = scan_steam_library();
        let externals = scan_external_games(data_dir);
        let (all_games, dir_map) = merge_games(&lib, &externals, &prefs);
        let now = now_sec();

        let mon = Arc::new(Self {
            inner: Mutex::new(Inner {
                lib,
                externals,
                all_games,
                dir_map,
                data_dir: data_dir.to_path_buf(),
                prefs,
                prefs_path,
                running_appid: None,
                running_since: HashMap::new(),
                last_credit_sec: now,
                launching: None,
                last_json: String::new(),
                last_scan_sec: now,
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
        let art_root = inner.data_dir.join("art");
        if let Some(ext) = inner.externals.iter().find(|e| e.game.appid == appid) {
            return find_external_art(&art_root, ext.art_dir.as_deref(), appid, kind);
        }
        if let Some(p) = find_external_art(&art_root, None, appid, kind) {
            return Some(p);
        }
        let steam_path = inner.lib.steam_path.as_ref()?;
        find_art_file(steam_path, appid, kind)
    }

    pub fn poll(&self, force_rescan: bool) {
        let now = now_sec();
        let (dir_map, externals, data_dir, should_rescan, want_full_scan) = {
            let inner = self.inner.lock().unwrap();
            let due = force_rescan || now.saturating_sub(inner.last_scan_sec) >= 90;
            let full = inner.launching.is_some();
            (
                inner.dir_map.clone(),
                inner.externals.clone(),
                inner.data_dir.clone(),
                due,
                full,
            )
        };

        let fresh = if should_rescan {
            Some((scan_steam_library(), scan_external_games(&data_dir)))
        } else {
            None
        };

        let active_exts = fresh
            .as_ref()
            .map(|(_, e)| e.as_slice())
            .unwrap_or(&externals);
        let reg_appid = read_steam_running_appid();
        let windows = list_visible_windows();
        let proc_map = scan_game_processes_light(
            &dir_map,
            active_exts,
            &windows,
            want_full_scan || reg_appid != 0,
        );
        let fg_hwnd = unsafe { GetForegroundWindow() };

        let notify = {
            let mut inner = self.inner.lock().unwrap();
            if let Some((lib, exts)) = fresh {
                inner.lib = lib;
                inner.externals = exts;
                let (merged, merged_dirs) = merge_games(&inner.lib, &inner.externals, &inner.prefs);
                inner.all_games = merged;
                inner.dir_map = merged_dirs;
                inner.last_scan_sec = now;
            }

            let mut active_id: Option<u32> = None;
            if reg_appid != 0 {
                let is_util = inner
                    .all_games
                    .iter()
                    .find(|g| g.appid == reg_appid)
                    .map(|g| g.utility)
                    .unwrap_or(false);
                if !is_util {
                    active_id = Some(reg_appid);
                }
            }
            if active_id.is_none() {
                if let Some(prev) = inner.running_appid {
                    if proc_map.contains_key(&prev) {
                        active_id = Some(prev);
                    }
                }
                if active_id.is_none() {
                    active_id = proc_map.keys().copied().next();
                }
            }

            // Track local playtime & last_played for non-Steam games
            if let Some(aid) = active_id {
                let is_new_session = !inner.running_since.contains_key(&aid);
                inner.running_since.entry(aid).or_insert(now);
                if inner.launching.as_ref().map(|l| l.appid) == Some(aid) {
                    inner.launching = None;
                }
                let is_ext = inner.externals.iter().any(|e| e.game.appid == aid);
                if is_ext {
                    let credit_due = now.saturating_sub(inner.last_credit_sec) >= 60;
                    let mut dirty = false;
                    let (new_mins, new_last) = {
                        let st = inner.prefs.stats.entry(aid).or_default();
                        if is_new_session || now.saturating_sub(st.last_played) >= 60 {
                            st.last_played = now;
                            dirty = true;
                        }
                        if credit_due {
                            st.playtime_mins += 1;
                            dirty = true;
                        }
                        (st.playtime_mins, st.last_played)
                    };
                    if credit_due {
                        inner.last_credit_sec = now;
                    }
                    if dirty {
                        save_prefs(&inner.prefs_path, &inner.prefs);
                        if let Some(g) = inner.all_games.iter_mut().find(|x| x.appid == aid) {
                            g.playtime_mins = new_mins;
                            g.last_played = new_last;
                        }
                    }
                }
            } else {
                inner.last_credit_sec = now;
            }
            inner.running_since.retain(|k, _| Some(*k) == active_id);
            inner.running_appid = active_id;

            if let Some(ref l) = inner.launching {
                if now.saturating_sub(l.started_at) > 45 {
                    inner.launching = None;
                }
            }

            let running_game = active_id.map(|aid| {
                let g: Option<&SteamGame> = inner.all_games.iter().find(|x| x.appid == aid);
                let name = g
                    .map(|x| x.name.clone())
                    .unwrap_or_else(|| format!("App {aid}"));
                let source = g
                    .map(|x| x.source.clone())
                    .unwrap_or_else(|| "steam".to_string());
                let pids = proc_map.get(&aid).cloned().unwrap_or_default();
                let win = find_game_window(&windows, &pids, &name);
                let hwnd_val = win.as_ref().map(|w| w.hwnd.0 as usize as u64).unwrap_or(0);
                let focused = win.as_ref().map(|w| w.hwnd == fg_hwnd).unwrap_or(false);
                let minimized = win.as_ref().map(|w| w.minimized).unwrap_or(false);
                let started_at = *inner.running_since.get(&aid).unwrap_or(&now);

                RunningGame {
                    appid: aid,
                    name,
                    source,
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
                .all_games
                .iter()
                .map(|g| GameItem {
                    appid: g.appid,
                    name: g.name.clone(),
                    source: g.source.clone(),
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
            let state = DeckState {
                steam_found: inner.lib.steam_path.is_some() || !inner.externals.is_empty(),
                running: running_game,
                launching: inner.launching.clone(),
                games,
                total_games,
                updated_at: inner.last_scan_sec,
            };

            let json = serde_json::to_string(&state).unwrap_or_else(|_| "{}".to_string());
            if json != inner.last_json {
                inner.last_json = json.clone();
                if inner.on_change.is_some() {
                    Some(json)
                } else {
                    None
                }
            } else {
                None
            }
        };

        if let Some(json) = notify {
            let inner = self.inner.lock().unwrap();
            if let Some(ref cb) = inner.on_change {
                cb(json);
            }
        }
    }

    pub fn launch_game(&self, appid: u32) -> Result<String, String> {
        let (name, ext_launch) = {
            let mut inner = self.inner.lock().unwrap();
            let name = inner
                .all_games
                .iter()
                .find(|g| g.appid == appid)
                .map(|g| g.name.clone())
                .unwrap_or_else(|| format!("App {appid}"));
            let ext = inner
                .externals
                .iter()
                .find(|e| e.game.appid == appid)
                .map(|e| (e.launch_target.clone(), e.launch_args.clone()));
            inner.launching = Some(LaunchingGame {
                appid,
                name: name.clone(),
                started_at: now_sec(),
            });
            if ext.is_some() {
                let ts = now_sec();
                {
                    let st = inner.prefs.stats.entry(appid).or_default();
                    st.last_played = ts;
                }
                save_prefs(&inner.prefs_path, &inner.prefs);
                if let Some(g) = inner.all_games.iter_mut().find(|x| x.appid == appid) {
                    g.last_played = ts;
                }
            }
            (name, ext)
        };
        if let Some((target, args)) = ext_launch {
            shell_open(&target, &args)?;
        } else {
            shell_open(&format!("steam://rungameid/{appid}"), "")?;
        }
        self.poll(false);
        Ok(name)
    }

    pub fn focus_running(&self) -> Result<(), String> {
        let (aid, dir_map, exts, name) = {
            let inner = self.inner.lock().unwrap();
            let aid = inner.running_appid.ok_or("No game is running.")?;
            let name = inner
                .all_games
                .iter()
                .find(|g| g.appid == aid)
                .map(|g| g.name.clone())
                .unwrap_or_default();
            (aid, inner.dir_map.clone(), inner.externals.clone(), name)
        };
        let windows = list_visible_windows();
        let proc_map = scan_game_processes_light(&dir_map, &exts, &windows, true);
        let pids = proc_map.get(&aid).cloned().unwrap_or_default();
        let win = find_game_window(&windows, &pids, &name).ok_or("Could not find the game window.")?;
        focus_hwnd(win.hwnd);
        self.poll(false);
        Ok(())
    }

    pub fn minimize_running(&self) -> Result<(), String> {
        let (aid, dir_map, exts, name) = {
            let inner = self.inner.lock().unwrap();
            let aid = inner.running_appid.ok_or("No game is running.")?;
            let name = inner
                .all_games
                .iter()
                .find(|g| g.appid == aid)
                .map(|g| g.name.clone())
                .unwrap_or_default();
            (aid, inner.dir_map.clone(), inner.externals.clone(), name)
        };
        let windows = list_visible_windows();
        let proc_map = scan_game_processes_light(&dir_map, &exts, &windows, true);
        let pids = proc_map.get(&aid).cloned().unwrap_or_default();
        let win = find_game_window(&windows, &pids, &name).ok_or("Could not find the game window.")?;
        unsafe {
            let _ = ShowWindow(win.hwnd, SW_MINIMIZE);
        }
        self.poll(false);
        Ok(())
    }

    pub fn close_running(&self, force: bool) -> Result<(), String> {
        let (aid, dir_map, exts, name) = {
            let inner = self.inner.lock().unwrap();
            let aid = inner.running_appid.ok_or("No game is running.")?;
            let name = inner
                .all_games
                .iter()
                .find(|g| g.appid == aid)
                .map(|g| g.name.clone())
                .unwrap_or_default();
            (aid, inner.dir_map.clone(), inner.externals.clone(), name)
        };

        let windows = list_visible_windows();
        let proc_map = scan_game_processes_light(&dir_map, &exts, &windows, true);
        let mut pids = proc_map.get(&aid).cloned().unwrap_or_default();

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
        if target == Some("details") {
            if let Some(id) = appid {
                let ext_dir = {
                    let inner = self.inner.lock().unwrap();
                    inner
                        .externals
                        .iter()
                        .find(|e| e.game.appid == id)
                        .map(|e| e.game.install_path.clone())
                };
                if let Some(dir) = ext_dir {
                    if !dir.is_empty() && Path::new(&dir).exists() {
                        return shell_open("explorer.exe", &dir);
                    }
                    return shell_open("explorer.exe", &self.inner.lock().unwrap().data_dir.to_string_lossy());
                }
            }
        }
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
        shell_open(&uri, "")
    }
}
