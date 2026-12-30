use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, EnumWindows, GetForegroundWindow,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, SetForegroundWindow, ShowWindow, ASFW_ANY, SW_RESTORE, SW_SHOW,
};

use crate::art_input::{parse_combo, release_all_vks, send_vk, tap_combo, vk_for_hold_name};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct CustomOverrides {
    #[serde(default)]
    keys: HashMap<String, HashMap<String, String>>,
}

#[derive(Clone, Debug, Serialize)]
struct AppStatus {
    installed: bool,
    running: bool,
    path: String,
}

#[derive(Clone, Debug, Serialize)]
struct SentEvent {
    combo: String,
    target: String,
    at: u64,
}

#[derive(Clone, Debug, Serialize)]
struct ArtState {
    detected_preset: Option<String>,
    active_app: String,
    target_app: String,
    csp: AppStatus,
    moko: AppStatus,
    held_keys: Vec<String>,
    overrides: HashMap<String, HashMap<String, String>>,
    last_sent: Option<SentEvent>,
}

#[derive(Deserialize)]
pub struct ArtActionBody {
    #[serde(rename = "type")]
    pub action_type: Option<String>,
    pub combo: Option<String>,
    pub repeat: Option<u32>,
    pub preset: Option<String>,
    pub key: Option<String>,
    pub down: Option<bool>,
    pub app: Option<String>,
    pub action_id: Option<String>,
}

struct Inner {
    csp_path: Option<PathBuf>,
    moko_path: Option<PathBuf>,
    last_csp_hwnd: Option<isize>,
    last_moko_hwnd: Option<isize>,
    last_any_hwnd: Option<isize>,
    last_any_name: String,
    detected_preset: Option<String>,
    active_app: String,
    held_vks: HashSet<u16>,
    held_names: Vec<String>,
    overrides: CustomOverrides,
    overrides_path: PathBuf,
    last_sent: Option<SentEvent>,
    last_json: String,
    on_change: Option<Box<dyn Fn(String) + Send + Sync>>,
}

pub struct ArtController {
    inner: Mutex<Inner>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn detect_csp_path() -> Option<PathBuf> {
    let candidates = [
        r"C:\Program Files\CELSYS\CLIP STUDIO 1.5\CLIP STUDIO PAINT\CLIPStudioPaint.exe",
        r"C:\Program Files\CELSYS\CLIP STUDIO 2.0\CLIP STUDIO PAINT\CLIPStudioPaint.exe",
        r"C:\Program Files\CELSYS\CLIP STUDIO 3.0\CLIP STUDIO PAINT\CLIPStudioPaint.exe",
        r"C:\Program Files\CELSYS\CLIP STUDIO\CLIP STUDIO PAINT\CLIPStudioPaint.exe",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn detect_moko_path() -> Option<PathBuf> {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(&local).join("Programs").join("Moko").join("Moko.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    let fallback = PathBuf::from(r"C:\Program Files\Moko\Moko.exe");
    if fallback.is_file() {
        return Some(fallback);
    }
    None
}

fn process_name_for_pid(pid: u32) -> Option<String> {
    if pid <= 4 {
        return None;
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return None;
        };
        let mut buf: Vec<u16> = vec![0; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
            .is_ok();
        let _ = CloseHandle(h);
        if !ok || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&full)
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
    }
}

fn is_icue_or_shell(proc_name: &str) -> bool {
    let lo = proc_name.to_ascii_lowercase();
    lo.contains("icue")
        || lo.contains("cue")
        || lo == "app-dock-helper.exe"
        || lo == "explorer.exe"
        || lo == "shellexperiencehost.exe"
        || lo == "searchhost.exe"
        || lo == "applicationframehost.exe"
}

fn is_csp_proc(name: &str) -> bool {
    name.to_ascii_lowercase().contains("clipstudiopaint")
}

fn is_moko_proc(name: &str) -> bool {
    let lo = name.to_ascii_lowercase();
    lo == "moko.exe" || lo == "mokobrush.exe"
}

struct WinHit {
    hwnd: HWND,
    proc_name: String,
}

unsafe extern "system" fn enum_art_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<WinHit>);
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    if GetWindowTextLengthW(hwnd) <= 0 {
        return BOOL(1);
    }
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if let Some(pname) = process_name_for_pid(pid) {
        if is_csp_proc(&pname) || is_moko_proc(&pname) {
            let mut buf: Vec<u16> = vec![0; 64];
            if GetWindowTextW(hwnd, &mut buf) > 0 {
                list.push(WinHit {
                    hwnd,
                    proc_name: pname,
                });
            }
        }
    }
    BOOL(1)
}

fn find_art_windows() -> (Option<isize>, Option<isize>) {
    let mut hits: Vec<WinHit> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_art_cb), LPARAM(&mut hits as *mut _ as isize));
    }
    let mut csp = None;
    let mut moko = None;
    for h in hits {
        if csp.is_none() && is_csp_proc(&h.proc_name) {
            csp = Some(h.hwnd.0 as isize);
        } else if moko.is_none() && is_moko_proc(&h.proc_name) {
            moko = Some(h.hwnd.0 as isize);
        }
    }
    (csp, moko)
}

fn focus_hwnd(hwnd: HWND) {
    unsafe {
        if hwnd.0.is_null() || !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        let fg = GetForegroundWindow();
        if fg == hwnd {
            return;
        }
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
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
    thread::sleep(Duration::from_millis(24));
}

fn load_overrides(path: &Path) -> CustomOverrides {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_overrides(path: &Path, ov: &CustomOverrides) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(ov) {
        let _ = fs::write(path, json);
    }
}

impl ArtController {
    pub fn new(art_data_dir: &Path) -> Arc<Self> {
        let overrides_path = art_data_dir.join("presets.json");
        let overrides = load_overrides(&overrides_path);
        let ctrl = Arc::new(Self {
            inner: Mutex::new(Inner {
                csp_path: detect_csp_path(),
                moko_path: detect_moko_path(),
                last_csp_hwnd: None,
                last_moko_hwnd: None,
                last_any_hwnd: None,
                last_any_name: String::new(),
                detected_preset: None,
                active_app: String::new(),
                held_vks: HashSet::new(),
                held_names: Vec::new(),
                overrides,
                overrides_path,
                last_sent: None,
                last_json: String::new(),
                on_change: None,
            }),
        });
        ctrl.refresh();
        ctrl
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
            inner.last_json.clone()
        } else {
            "{}".to_string()
        }
    }

    pub fn refresh(&self) {
        let (csp_win, moko_win) = find_art_windows();
        let csp_running = csp_win.is_some();
        let moko_running = moko_win.is_some();

        let fg = unsafe { GetForegroundWindow() };
        let mut fg_pid: u32 = 0;
        if !fg.0.is_null() {
            unsafe { GetWindowThreadProcessId(fg, Some(&mut fg_pid)) };
        }
        let fg_name = process_name_for_pid(fg_pid).unwrap_or_default();

        let notify = {
            let mut inner = self.inner.lock().unwrap();
            inner.last_csp_hwnd = csp_win;
            inner.last_moko_hwnd = moko_win;

            if !fg_name.is_empty() && !is_icue_or_shell(&fg_name) {
                inner.active_app = fg_name.clone();
                inner.last_any_hwnd = Some(fg.0 as isize);
                inner.last_any_name = fg_name.clone();
                if is_csp_proc(&fg_name) {
                    inner.detected_preset = Some("csp".to_string());
                } else if is_moko_proc(&fg_name) {
                    inner.detected_preset = Some("moko".to_string());
                }
            } else if inner.detected_preset.is_none() {
                if csp_running && !moko_running {
                    inner.detected_preset = Some("csp".to_string());
                } else if moko_running && !csp_running {
                    inner.detected_preset = Some("moko".to_string());
                }
            }

            let target_app = if inner.detected_preset.as_deref() == Some("csp") && csp_running {
                "CLIPStudioPaint.exe".to_string()
            } else if inner.detected_preset.as_deref() == Some("moko") && moko_running {
                "Moko.exe".to_string()
            } else if !inner.last_any_name.is_empty() {
                inner.last_any_name.clone()
            } else {
                "No target".to_string()
            };

            let state = ArtState {
                detected_preset: inner.detected_preset.clone(),
                active_app: inner.active_app.clone(),
                target_app,
                csp: AppStatus {
                    installed: inner.csp_path.is_some(),
                    running: csp_running,
                    path: inner
                        .csp_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default(),
                },
                moko: AppStatus {
                    installed: inner.moko_path.is_some(),
                    running: moko_running,
                    path: inner
                        .moko_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default(),
                },
                held_keys: inner.held_names.clone(),
                overrides: inner.overrides.keys.clone(),
                last_sent: inner.last_sent.clone(),
            };

            let json = serde_json::to_string(&state).unwrap_or_else(|_| "{}".to_string());
            if json != inner.last_json {
                inner.last_json = json.clone();
                Some(json)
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

    fn pick_target(&self, preferred_preset: Option<&str>) -> (Option<HWND>, String) {
        let inner = self.inner.lock().unwrap();
        let pref = preferred_preset.or(inner.detected_preset.as_deref());
        if pref == Some("csp") {
            if let Some(raw) = inner.last_csp_hwnd {
                return (Some(HWND(raw as *mut _)), "CLIPStudioPaint.exe".to_string());
            }
        } else if pref == Some("moko") {
            if let Some(raw) = inner.last_moko_hwnd {
                return (Some(HWND(raw as *mut _)), "Moko.exe".to_string());
            }
        }
        if let Some(raw) = inner.last_csp_hwnd {
            return (Some(HWND(raw as *mut _)), "CLIPStudioPaint.exe".to_string());
        }
        if let Some(raw) = inner.last_moko_hwnd {
            return (Some(HWND(raw as *mut _)), "Moko.exe".to_string());
        }
        if let Some(raw) = inner.last_any_hwnd {
            return (Some(HWND(raw as *mut _)), inner.last_any_name.clone());
        }
        (None, "Active Window".to_string())
    }

    pub fn dispatch(&self, act: ArtActionBody) -> String {
        match act.action_type.as_deref().unwrap_or("") {
            "tap" => match act.combo.as_deref() {
                Some(combo) => match self.send_tap(combo, act.repeat.unwrap_or(1), act.preset.as_deref()) {
                    Ok(target) => serde_json::json!({ "ok": true, "target": target }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                },
                None => r#"{"ok":false,"error":"Missing combo"}"#.to_string(),
            },
            "hold" => match act.key.as_deref() {
                Some(k) => match self.hold_key(k, act.down.unwrap_or(false), act.preset.as_deref()) {
                    Ok(()) => r#"{"ok":true}"#.to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                },
                None => r#"{"ok":false,"error":"Missing key"}"#.to_string(),
            },
            "release_all" => {
                self.release_all();
                r#"{"ok":true}"#.to_string()
            }
            "launch" => match act.app.as_deref() {
                Some(app) => match self.launch_or_focus(app) {
                    Ok(msg) => serde_json::json!({ "ok": true, "msg": msg }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                },
                None => r#"{"ok":false,"error":"Missing app"}"#.to_string(),
            },
            "rebind" => match (act.preset.as_deref(), act.action_id.as_deref(), act.combo.as_deref()) {
                (Some(p), Some(id), Some(c)) => match self.set_override(p, id, c) {
                    Ok(()) => r#"{"ok":true}"#.to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                },
                _ => r#"{"ok":false,"error":"Missing preset/action_id/combo"}"#.to_string(),
            },
            _ => r#"{"ok":false,"error":"Unknown action"}"#.to_string(),
        }
    }

    fn send_tap(&self, combo: &str, repeat: u32, preset: Option<&str>) -> Result<String, String> {
        let (target_hwnd, target_name) = self.pick_target(preset);
        if let Some(hwnd) = target_hwnd {
            focus_hwnd(hwnd);
        }
        tap_combo(combo, repeat)?;
        {
            let mut inner = self.inner.lock().unwrap();
            inner.last_sent = Some(SentEvent {
                combo: combo.to_uppercase(),
                target: target_name.clone(),
                at: now_ms(),
            });
        }
        self.refresh();
        Ok(target_name)
    }

    fn hold_key(&self, key_name: &str, down: bool, preset: Option<&str>) -> Result<(), String> {
        let vk = vk_for_hold_name(key_name)?;
        let norm = key_name.trim().to_ascii_uppercase();
        if down {
            let (target_hwnd, _) = self.pick_target(preset);
            if let Some(hwnd) = target_hwnd {
                focus_hwnd(hwnd);
            }
            let mut inner = self.inner.lock().unwrap();
            if inner.held_vks.insert(vk) {
                send_vk(vk, false);
                if !inner.held_names.contains(&norm) {
                    inner.held_names.push(norm);
                }
            }
        } else {
            let mut inner = self.inner.lock().unwrap();
            if inner.held_vks.remove(&vk) {
                send_vk(vk, true);
            }
            inner.held_names.retain(|n| n != &norm);
        }
        self.refresh();
        Ok(())
    }

    pub fn release_all(&self) {
        {
            let mut inner = self.inner.lock().unwrap();
            release_all_vks(&mut inner.held_vks);
            inner.held_names.clear();
        }
        self.refresh();
    }

    fn launch_or_focus(&self, app: &str) -> Result<String, String> {
        let (existing_hwnd, exe_path, label) = {
            let inner = self.inner.lock().unwrap();
            match app {
                "csp" => (inner.last_csp_hwnd, inner.csp_path.clone(), "Clip Studio Paint".to_string()),
                "moko" => (inner.last_moko_hwnd, inner.moko_path.clone(), "Moko Paint".to_string()),
                _ => return Err("Unknown app".to_string()),
            }
        };

        if let Some(raw) = existing_hwnd {
            let hwnd = HWND(raw as *mut _);
            if unsafe { IsWindow(Some(hwnd)).as_bool() } {
                focus_hwnd(hwnd);
                self.refresh();
                return Ok(format!("Focused {label}"));
            }
        }

        let path = exe_path.ok_or_else(|| format!("{label} was not found on this PC."))?;
        let op = wide("open");
        let file = wide(&path.to_string_lossy());
        let dir = path
            .parent()
            .map(|p| wide(&p.to_string_lossy()))
            .unwrap_or_else(|| vec![0]);
        unsafe {
            let res = ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR(dir.as_ptr()),
                SW_SHOW,
            );
            if (res.0 as isize) <= 32 {
                return Err(format!("Could not launch {label}"));
            }
        }
        self.refresh();
        Ok(format!("Launching {label}..."))
    }

    fn set_override(&self, preset: &str, action_id: &str, combo: &str) -> Result<(), String> {
        let cleaned = combo.trim();
        if !cleaned.is_empty() {
            parse_combo(cleaned)?;
        }
        {
            let mut inner = self.inner.lock().unwrap();
            let entry = inner.overrides.keys.entry(preset.to_string()).or_default();
            if cleaned.is_empty() {
                entry.remove(action_id);
            } else {
                entry.insert(action_id.to_string(), cleaned.to_string());
            }
            save_overrides(&inner.overrides_path, &inner.overrides);
        }
        self.refresh();
        Ok(())
    }
}
