//! App and website search: a hotkey opens a search bar on the screen in use. The running helper only holds the hotkey.
//! The search itself is this same program started with `--search`; it ends when the search closes, so
//! Windows takes back everything it used (its app list code would otherwise leave memory behind).
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows::core::{w, Interface, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, COLORREF, HWND, LPARAM, LRESULT, POINT, PROPERTYKEY, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Controls::{EM_SETMARGINS, EM_SETSEL};
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::icons::IconCache;
use crate::tracker::{self, RecentApp, WindowItem};

const CLASS: PCWSTR = w!("AppDockSearch");
pub const DEFAULT_HOTKEY: &str = "win+alt+space";
/// Sent to the helper's message window to switch hotkeys. wparam: place in `HOTKEYS`, or its length for none.
pub const WM_SET_HOTKEY: u32 = WM_APP + 1;
const WM_DISMISS: u32 = WM_APP + 2; // lparam 1: go back to the previous window
const WM_CHANGED: u32 = WM_APP + 3;
const WM_NEWS: u32 = WM_APP + 4;
const WM_PICK: u32 = WM_APP + 5; // wparam: row, lparam 1: open it

const HOTKEY_ID: i32 = 1;
const HOTKEYS: [(&str, u32); 5] = [
    ("win+alt+space", MOD_WIN.0 | MOD_ALT.0),
    ("alt+space", MOD_ALT.0),
    ("ctrl+space", MOD_CONTROL.0),
    ("ctrl+shift+space", MOD_CONTROL.0 | MOD_SHIFT.0),
    ("alt+shift+space", MOD_ALT.0 | MOD_SHIFT.0),
];

const ROWS: usize = 8;
const BAR: i32 = 70; // height of the typing line, at normal screen scale
const SIDE: i32 = 150; // room at its right for the count
const DAY_MS: f64 = 86_400_000.0;

// The dock's colours, as 0xBBGGRR
const PANEL: COLORREF = COLORREF(0x030310);
const LINE: COLORREF = COLORREF(0x191c68);
const EDGE: COLORREF = COLORREF(0x2e35a2);
const RED: COLORREF = COLORREF(0x303bff);
const READ: COLORREF = COLORREF(0xe3e9ff);
const DIM: COLORREF = COLORREF(0x99a4f3);
const MUTE: COLORREF = COLORREF(0x7c86dc);
const INK: COLORREF = COLORREF(0x01010a);

const PKEY_LINK_TARGET: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
    pid: 2,
};
const PKEY_LINK_ARGS: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x436f2667_14e2_4feb_b30a_146c53b5b674),
    pid: 100,
};
const PKEY_WINDOW_APP: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};

/* ---------- what is kept on disk ---------- */

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct App {
    /// Windows' own id for the app, the same for desktop and Store apps
    id: String,
    name: String,
    /// Dock id of the program behind it. None when its shortcut passes arguments: then it is not just that program.
    exe_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Default)]
struct Opens {
    n: f64,
    at: i64,
}

fn load<T: for<'a> Deserialize<'a>>(file: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

fn save(file: &Path, value: &impl Serialize) {
    if let Ok(json) = serde_json::to_vec(value) {
        let tmp = file.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, file);
        }
    }
}

/// What the search process works with
struct Home {
    port: u16,
    opens_file: PathBuf,
    apps_file: PathBuf,
    opens: HashMap<String, Opens>,
    recent: HashSet<String>,
}

#[derive(Deserialize)]
struct Dock {
    windows: Vec<WindowItem>,
    recent: Vec<RecentApp>,
}

impl Home {
    /// The running helper already keeps track of windows, so ask it.
    fn dock(&self) -> Option<Dock> {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).ok()?;
        s.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
        s.write_all(format!("GET /api/state HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", self.port).as_bytes()).ok()?;
        let mut all = String::new();
        s.read_to_string(&mut all).ok()?;
        serde_json::from_str(all.split_once("\r\n\r\n")?.1).ok()
    }

    fn count_open(&self, id: &str) {
        let now = tracker::now_ms();
        let mut opens = self.opens.clone();
        let n = faded(opens.get(id).copied().unwrap_or_default(), now) + 1.0;
        opens.insert(id.to_string(), Opens { n, at: now });
        opens.retain(|_, o| faded(*o, now) > 0.05);
        save(&self.opens_file, &opens);
    }
}

/// An app's open count loses half its weight every 30 days.
fn faded(o: Opens, now: i64) -> f64 {
    o.n * 0.5f64.powf((now - o.at).max(0) as f64 / (30.0 * DAY_MS))
}

/* ---------- hotkey, in the running helper ---------- */

struct Hotkey {
    file: PathBuf,
    owner: isize,
    now: Mutex<String>,
}

static HOTKEY: OnceLock<Hotkey> = OnceLock::new();

/// Call on the thread that owns `owner`; its message loop gets the hotkey.
pub fn init(data_dir: &Path, owner: HWND) {
    let file = data_dir.join("search-hotkey.json");
    let id: String = load(&file).unwrap_or_else(|| DEFAULT_HOTKEY.to_string());
    let slot = slot_of(&id);
    let _ = HOTKEY.set(Hotkey { file, owner: owner.0 as isize, now: Mutex::new(id) });
    if let Some(slot) = slot {
        apply_hotkey(owner, slot);
    }
}

fn slot_of(id: &str) -> Option<usize> {
    if id == "off" {
        return Some(HOTKEYS.len());
    }
    HOTKEYS.iter().position(|h| h.0 == id)
}

/// Only works on the thread that owns `owner`.
pub fn apply_hotkey(owner: HWND, slot: usize) -> bool {
    unsafe {
        let _ = UnregisterHotKey(Some(owner), HOTKEY_ID);
        match HOTKEYS.get(slot) {
            Some((_, mods)) => RegisterHotKey(
                Some(owner),
                HOTKEY_ID,
                HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT.0),
                VK_SPACE.0 as u32,
            )
            .is_ok(),
            None => true,
        }
    }
}

/// Switches to another hotkey and keeps it. The old one comes back if Windows refuses the new one.
pub fn set_hotkey(id: &str) -> Result<(), &'static str> {
    let (Some(hotkey), Some(slot)) = (HOTKEY.get(), slot_of(id)) else {
        return Err("Unknown search shortcut.");
    };
    let owner = HWND(hotkey.owner as *mut c_void);
    let ask = |slot: usize| unsafe {
        SendMessageW(owner, WM_SET_HOTKEY, Some(WPARAM(slot)), Some(LPARAM(0))).0 != 0
    };
    let mut now = hotkey.now.lock().unwrap();
    if !ask(slot) {
        if let Some(old) = slot_of(&now).filter(|&old| old != slot) {
            ask(old);
        }
        return Err("Another app uses that search shortcut.");
    }
    if *now != id {
        *now = id.to_string();
        save(&hotkey.file, &*now);
    }
    Ok(())
}

/// The hotkey was pressed: open the search, or close it when it is open.
pub fn toggle() {
    unsafe {
        if let Ok(open) = FindWindowW(CLASS, None) {
            let _ = PostMessageW(Some(open), WM_CLOSE, WPARAM(0), LPARAM(0));
            return;
        }
        // Only the program that got the hotkey may take the keyboard, so pass that on.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--search").spawn();
    }
}

/// The whole life of the search process
pub fn main(data_dir: &Path, port: u16) {
    let opens_file = data_dir.join("search-opens.json");
    let home = Home {
        port,
        opens: load(&opens_file).unwrap_or_default(),
        opens_file,
        apps_file: data_dir.join("search-apps.json"),
        recent: HashSet::new(),
    };
    with_com(|| unsafe { run(home) });
}

fn with_com(work: impl FnOnce()) {
    unsafe {
        let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        work();
        if ready {
            CoUninitialize();
        }
    }
}

/* ---------- websites ---------- */

/// Name, address without "https://", other names people type
const SITES: &[(&str, &str, &str)] = &[
    ("Amazon", "www.amazon.com", ""),
    ("Bing", "www.bing.com", ""),
    ("Canva", "www.canva.com", ""),
    ("ChatGPT", "chatgpt.com", "gpt"),
    ("Claude", "claude.ai", ""),
    ("Discord", "discord.com/app", "dc"),
    ("eBay", "www.ebay.com", ""),
    ("Facebook", "www.facebook.com", "fb"),
    ("Figma", "www.figma.com", ""),
    ("Gemini", "gemini.google.com", ""),
    ("GitHub", "github.com", ""),
    ("Gmail", "mail.google.com", "email"),
    ("Google", "www.google.com", ""),
    ("Google Calendar", "calendar.google.com", ""),
    ("Google Docs", "docs.google.com", ""),
    ("Google Drive", "drive.google.com", ""),
    ("Google Keep", "keep.google.com", ""),
    ("Google Maps", "www.google.com/maps", ""),
    ("Google Meet", "meet.google.com", ""),
    ("Google Photos", "photos.google.com", ""),
    ("Google Sheets", "sheets.google.com", ""),
    ("Google Slides", "slides.google.com", ""),
    ("Google Translate", "translate.google.com", ""),
    ("Instagram", "www.instagram.com", "ig"),
    ("Lazada", "www.lazada.com.ph", ""),
    ("LinkedIn", "www.linkedin.com", ""),
    ("Messenger", "www.facebook.com/messages", ""),
    ("Netflix", "www.netflix.com", ""),
    ("Notion", "www.notion.so", ""),
    ("Outlook", "outlook.live.com", "hotmail"),
    ("PayPal", "www.paypal.com", ""),
    ("Pinterest", "www.pinterest.com", ""),
    ("Reddit", "www.reddit.com", ""),
    ("Roblox", "www.roblox.com", ""),
    ("Shopee", "shopee.ph", ""),
    ("Spotify", "open.spotify.com", ""),
    ("Stack Overflow", "stackoverflow.com", ""),
    ("Steam Store", "store.steampowered.com", ""),
    ("TikTok", "www.tiktok.com", ""),
    ("Twitch", "www.twitch.tv", ""),
    ("WhatsApp", "web.whatsapp.com", ""),
    ("Wikipedia", "www.wikipedia.org", "wiki"),
    ("X", "x.com", "twitter"),
    ("Yahoo", "www.yahoo.com", ""),
    ("YouTube", "www.youtube.com", "yt"),
    ("YouTube Music", "music.youtube.com", ""),
];

/// A website is kept like an app; its id is its full address.
fn is_site(id: &str) -> bool {
    id.starts_with("https://") || id.starts_with("http://")
}

/// Its address as people write it
fn plain(id: &str) -> &str {
    let s = id.split_once("://").map_or(id, |p| p.1);
    s.strip_prefix("www.").unwrap_or(s).trim_end_matches('/')
}

/// The known websites, and any other the user has opened from here before
fn add_sites(apps: &mut Vec<App>, opens: &HashMap<String, Opens>) {
    let site = |name: &str, id: String| App { id, name: name.to_string(), exe_id: None };
    apps.extend(SITES.iter().map(|s| site(s.0, format!("https://{}", s.1))));
    let mut own: Vec<&String> = opens.keys().filter(|id| is_site(id)).collect();
    own.sort();
    for id in own {
        if !apps.iter().any(|a| &a.id == id) {
            apps.push(site(plain(id), id.clone()));
        }
    }
}

/// The website, when what was typed is an address: "example.com", "https://example.com/page"
fn address(query: &str) -> Option<App> {
    let q = query.trim();
    let lower = q.to_ascii_lowercase();
    let start = ["https://", "http://"].into_iter().find(|s| lower.starts_with(s));
    let rest = &q[start.map_or(0, str::len)..];
    if q.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\' || c == '"') {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    let (host, port) = host.split_once(':').map_or((host.as_str(), None), |(h, p)| (h, Some(p)));
    if port.is_some_and(|p| p.parse::<u16>().is_err()) {
        return None;
    }
    let named = host == "localhost" && (port.is_some() || start.is_some());
    let parts: Vec<&str> = host.split('.').collect();
    let end = parts[parts.len() - 1];
    let dotted = parts.len() > 1
        && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '-'))
        && end.chars().count() > 1
        && end.chars().all(char::is_alphabetic)
        && !matches!(end, "exe" | "lnk" | "msi" | "bat");
    if !named && !dotted {
        return None;
    }
    let id = format!("{}{rest}", start.unwrap_or(if named { "http://" } else { "https://" }));
    Some(App { name: plain(&id).to_string(), id, exe_id: None })
}

/// Two letters for the icon box
fn initials(name: &str) -> String {
    let l = letters(name);
    let starts: Vec<char> = l.iter().filter(|l| l.1).map(|l| l.0).collect();
    let two: String = if starts.len() > 1 { starts[..2].iter().collect() } else { l.iter().take(2).map(|l| l.0).collect() };
    two.to_uppercase()
}

/// Everything to show for what was typed
fn find(query: &str, apps: &[App], opens: &HashMap<String, Opens>, recent: &HashSet<String>, now: i64) -> Vec<App> {
    let mut hits: Vec<App> = best(query, apps, opens, recent, now).into_iter().map(|i| apps[i].clone()).collect();
    if let Some(typed) = address(query) {
        let same = |a: &App| is_site(&a.id) && plain(&a.id).eq_ignore_ascii_case(plain(&typed.id));
        let known = apps.iter().find(|a| same(a)).cloned();
        hits.retain(|a| !same(a));
        // "paint.net" is an app as well as an address
        let at = hits.first().is_some_and(|a| !is_site(&a.id) && a.name.eq_ignore_ascii_case(query.trim())) as usize;
        hits.insert(at, known.unwrap_or(typed));
        hits.truncate(ROWS);
    }
    hits
}

/* ---------- matching ---------- */

/// Lowercase letters and digits only, each with a flag for "starts a word".
fn letters(s: &str) -> Vec<(char, bool)> {
    let mut out = Vec::with_capacity(s.len());
    let mut prev = ' ';
    for c in s.chars() {
        if c.is_alphanumeric() {
            let start = !prev.is_alphanumeric()
                || (c.is_uppercase() && prev.is_lowercase())
                || (c.is_numeric() != prev.is_numeric());
            for (i, l) in c.to_lowercase().enumerate() {
                out.push((l, start && i == 0));
            }
        }
        prev = c;
    }
    out
}

/// Every letter carries on in its word or starts a later one: "vsc", "viscode" and "vs code" all find Visual Studio Code.
fn word_match(q: &[char], name: &[(char, bool)]) -> bool {
    let mut at = vec![false; name.len()];
    for (i, &c) in q.iter().enumerate() {
        let mut next = vec![false; name.len()];
        let mut before = i == 0;
        for (j, &(l, start)) in name.iter().enumerate() {
            let on = i > 0 && j > 0 && at[j - 1];
            next[j] = l == c && (on || (start && before));
            before |= at[j];
        }
        at = next;
    }
    at.contains(&true)
}

fn score(query: &str, name: &str) -> Option<f64> {
    let q: Vec<char> = letters(query).into_iter().map(|l| l.0).collect();
    let n = letters(name);
    if q.is_empty() || n.is_empty() {
        return None;
    }
    let found = |from: usize| n.len() >= from + q.len() && q.iter().zip(&n[from..]).all(|(a, b)| *a == b.0);
    let places: Vec<usize> = (0..n.len()).filter(|&i| found(i)).collect();
    let base = if places.first() == Some(&0) {
        if n.len() == q.len() { 1200.0 } else { 900.0 }
    } else if places.iter().any(|&i| n[i].1) {
        800.0
    } else if word_match(&q, &n) {
        700.0
    } else if query.split_whitespace().count() > 1
        && query.split_whitespace().all(|w| {
            let w: Vec<char> = letters(w).into_iter().map(|l| l.0).collect();
            word_match(&w, &n)
        })
    {
        600.0
    } else if q.len() > 1 && !places.is_empty() {
        500.0
    } else if q.len() > 2 {
        // Letters missing here and there: "phtoshop", "spotfy"
        let mut rest = n.iter().skip_while(|l| !(l.1 && l.0 == q[0]));
        if !q.iter().all(|c| rest.any(|l| l.0 == *c)) {
            return None;
        }
        300.0
    } else {
        return None;
    };
    let mut s = base - (n.len() - q.len().min(n.len())).min(50) as f64;
    if name.to_lowercase().starts_with("uninstall") {
        s -= 400.0;
    }
    Some(s)
}

/// Best first. Opening an app often lifts it above slightly better matches.
fn best(query: &str, apps: &[App], opens: &HashMap<String, Opens>, recent: &HashSet<String>, now: i64) -> Vec<usize> {
    let mut hits: Vec<(f64, usize)> = apps
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let mut s = if is_site(&a.id) {
                let nick = SITES.iter().find(|s| s.2.eq_ignore_ascii_case(query.trim()));
                if nick.is_some_and(|s| s.0 == a.name) {
                    1000.0
                } else {
                    // Between equals, what is on this PC comes first
                    score(query, &a.name)? - 60.0
                }
            } else {
                score(query, &a.name)?
            };
            if let Some(o) = opens.get(&a.id) {
                s += (90.0 * (1.0 + faded(*o, now)).ln()).min(250.0);
            }
            if a.exe_id.as_ref().is_some_and(|e| recent.contains(e)) {
                s += 40.0;
            }
            Some((s, i))
        })
        .collect();
    hits.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| apps[a.1].name.cmp(&apps[b.1].name)));
    hits.truncate(ROWS);
    hits.into_iter().map(|h| h.1).collect()
}

/* ---------- Windows' app list ---------- */

unsafe fn take_string(p: PWSTR) -> String {
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as *const c_void));
    s
}

/// Everything in the Start menu's "All apps": desktop programs, Store apps and games.
unsafe fn read_apps() -> windows::core::Result<Vec<App>> {
    let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
    let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
    let mut out = Vec::new();
    loop {
        let mut slot = [None];
        let mut got = 0u32;
        if list.Next(&mut slot, Some(&mut got)).is_err() || got == 0 {
            break;
        }
        let Some(item) = slot[0].take() else { break };
        let (Ok(id), Ok(name)) = (
            item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING),
            item.GetDisplayName(SIGDN_NORMALDISPLAY),
        ) else {
            continue;
        };
        let (id, name) = (take_string(id), take_string(name));
        let (mut target, mut args) = (String::new(), String::new());
        if let Ok(item) = item.cast::<IShellItem2>() {
            target = item.GetString(&PKEY_LINK_TARGET).map(|p| take_string(p)).unwrap_or_default();
            args = item.GetString(&PKEY_LINK_ARGS).map(|p| take_string(p)).unwrap_or_default();
        }
        if is_document(&id) || is_document(&target) {
            continue;
        }
        let exe_id = (args.trim().is_empty() && target.to_lowercase().ends_with(".exe"))
            .then(|| IconCache::key_for_path(&target));
        out.push(App { id, name, exe_id });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

/// Manuals and web links that installers put next to their apps
fn is_document(path: &str) -> bool {
    let p = path.to_lowercase();
    p.starts_with("http:")
        || p.starts_with("https:")
        || [".chm", ".txt", ".pdf", ".htm", ".html", ".rtf", ".hlp", ".url"].iter().any(|e| p.ends_with(e))
}

struct Bitmap(isize);

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.0 as *mut c_void));
        }
    }
}

unsafe fn read_icon(id: &str, px: i32) -> Option<Bitmap> {
    let id = wide(id);
    let item: IShellItemImageFactory =
        SHCreateItemInKnownFolder(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, PCWSTR(id.as_ptr())).ok()?;
    let bmp = item.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY).ok()?;
    Some(Bitmap(bmp.0 as isize))
}

enum News {
    Apps(Vec<App>),
    Icon(String, Option<Bitmap>),
}

fn tell(tx: &Sender<News>, hwnd: isize, news: News) -> bool {
    tx.send(news).is_ok()
        && unsafe { PostMessageW(Some(HWND(hwnd as *mut c_void)), WM_NEWS, WPARAM(0), LPARAM(0)).is_ok() }
}

/* ---------- opening an app ---------- */

/// The app a window says it belongs to, if it says so
unsafe fn window_app_id(hwnd: HWND) -> Option<String> {
    if let Ok(store) = SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd) {
        if let Ok(value) = store.GetValue(&PKEY_WINDOW_APP) {
            if let Ok(p) = PropVariantToStringAlloc(&value) {
                let id = take_string(p);
                if !id.is_empty() {
                    return Some(id);
                }
            }
        }
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    let done = GetApplicationUserModelId(process, &mut len, Some(PWSTR(buf.as_mut_ptr())));
    let _ = CloseHandle(process);
    (done.0 == 0 && len > 1).then(|| String::from_utf16_lossy(&buf[..len as usize - 1]))
}

/// Its most recently used window, when it is running
unsafe fn find_window(home: &Home, app: &App, apps: &[App]) -> Option<HWND> {
    let mut windows = home.dock()?.windows;
    windows.sort_by_key(|w| std::cmp::Reverse(w.last_active));
    let windows: Vec<(HWND, String, Option<String>)> = windows
        .into_iter()
        .filter_map(|w| Some((HWND(w.hwnd.parse::<isize>().ok()? as *mut c_void), w.app_id)))
        .map(|(h, exe_id)| (h, exe_id, window_app_id(h)))
        .collect();
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    if let Some(w) = windows.iter().find(|w| w.2.as_deref().is_some_and(|id| same(id, &app.id))) {
        return Some(w.0);
    }
    let exe_id = app.exe_id.as_ref()?;
    // A web app runs in the browser's program but is an app of its own, so its window is not the browser's.
    windows
        .iter()
        .find(|w| &w.1 == exe_id && !w.2.as_deref().is_some_and(|id| apps.iter().any(|a| same(&a.id, id))))
        .map(|w| w.0)
}

unsafe fn open_app(home: &Home, app: &App, apps: &[App]) -> bool {
    // Windows gives an address to the main browser
    let file = if is_site(&app.id) {
        wide(&app.id)
    } else {
        if let Some(hwnd) = find_window(home, app, apps) {
            tracker::force_foreground(hwnd);
            return true;
        }
        wide(&format!("shell:AppsFolder\\{}", app.id))
    };
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    let _ = AllowSetForegroundWindow(ASFW_ANY);
    ShellExecuteExW(&mut info).is_ok()
}

/* ---------- the window ---------- */

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Ui {
    dpi: i32,
    width: i32,
    big: HFONT,
    small: HFONT,
    bold: HFONT,
    panel: HBRUSH,
    apps: Arc<Vec<App>>,
    loaded: bool,
    query: String,
    hits: Vec<App>,
    sel: usize,
    note: Option<String>,
    icons: HashMap<String, Option<Bitmap>>,
    mouse: POINT,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

/// Never call into Windows from `f`: it may call straight back into `wnd_proc`.
fn with_ui<T>(f: impl FnOnce(&mut Ui) -> T) -> Option<T> {
    UI.with(|u| u.try_borrow_mut().ok().and_then(|mut u| u.as_mut().map(f)))
}

impl Ui {
    fn px(&self, v: i32) -> i32 {
        v * self.dpi / 96
    }
    fn bar(&self) -> i32 {
        self.px(BAR)
    }
    fn row(&self) -> i32 {
        self.px(50)
    }
    fn lines(&self) -> usize {
        if self.query.trim().is_empty() && self.note.is_none() { 0 } else { self.hits.len().max(1) }
    }
    fn height(&self) -> i32 {
        match self.lines() {
            0 => self.bar(),
            n => self.bar() + self.row() * n as i32 + self.px(8 + 14),
        }
    }
    fn row_at(&self, y: i32) -> Option<usize> {
        let y = y - self.bar() - self.px(8);
        (y >= 0).then(|| (y / self.row()) as usize).filter(|&r| r < self.hits.len())
    }
}

unsafe fn paint(ui: &Ui, dc: HDC, area: RECT) {
    let fill = |r: RECT, c: COLORREF| {
        SetDCBrushColor(dc, c);
        FillRect(dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
    };
    let frame = |inset: i32, thick: i32, c: COLORREF| {
        for i in inset..inset + thick {
            let r = RECT { left: i, top: i, right: area.right - i, bottom: area.bottom - i };
            SetDCBrushColor(dc, c);
            FrameRect(dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
        }
    };
    let text = |s: &str, mut r: RECT, font: HFONT, c: COLORREF, how: DRAW_TEXT_FORMAT| {
        SelectObject(dc, HGDIOBJ(font.0));
        SetTextColor(dc, c);
        let mut s: Vec<u16> = s.encode_utf16().collect();
        DrawTextW(dc, &mut s, &mut r, how | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
    };
    SetBkMode(dc, TRANSPARENT);
    fill(area, PANEL);
    // The double red edge the dock puts around the app in use
    let thick = ui.px(2).max(1);
    frame(0, thick, RED);
    frame(thick * 2, thick, EDGE);

    let end = area.right - ui.px(24);
    text(">", RECT { left: ui.px(24), top: 0, right: ui.px(48), bottom: ui.bar() }, ui.big, RED, DT_LEFT);
    let shade = RECT { left: end - ui.px(SIDE), top: 0, right: end, bottom: ui.bar() };
    text("\u{2593}\u{2592}\u{2591}", shade, ui.small, EDGE, DT_RIGHT);
    if !ui.hits.is_empty() {
        let count = format!("{}/{}", ui.sel + 1, ui.hits.len());
        text(&count, RECT { right: end - ui.px(46), ..shade }, ui.bold, DIM, DT_RIGHT);
    }

    if ui.lines() > 0 {
        let mut x = ui.px(24);
        while x < end {
            fill(RECT { left: x, top: ui.bar() - 1, right: (x + ui.px(6)).min(end), bottom: ui.bar() }, EDGE);
            x += ui.px(10);
        }
        let first = ui.bar() + ui.px(8);
        let line = |i: usize| RECT {
            left: ui.px(14),
            top: first + ui.row() * i as i32,
            right: area.right - ui.px(14),
            bottom: first + ui.row() * (i as i32 + 1),
        };
        if ui.hits.is_empty() {
            let say = match &ui.note {
                Some(n) => n.as_str(),
                None if ui.loaded => "Nothing found",
                None => "Reading your apps...",
            };
            text(say, RECT { left: ui.px(24), right: end, ..line(0) }, ui.bold, DIM, DT_LEFT);
        }
        for (i, app) in ui.hits.iter().enumerate() {
            let r = line(i);
            let on = i == ui.sel;
            let failed = on && ui.note.is_some();
            let mut end = end;
            if on {
                fill(r, RED);
                // A long name matters more than the hint
                let mut wide = SIZE::default();
                SelectObject(dc, HGDIOBJ(ui.bold.0));
                let _ = GetTextExtentPoint32W(dc, &app.name.encode_utf16().collect::<Vec<u16>>(), &mut wide);
                if !failed && ui.px(74) + wide.cx < end - ui.px(96) {
                    text("[ENTER]", RECT { right: end, ..r }, ui.bold, INK, DT_RIGHT);
                    end -= ui.px(96);
                }
            }
            let site = is_site(&app.id);
            if site && !on && plain(&app.id) != app.name {
                text(plain(&app.id), RECT { left: r.right - ui.px(330), right: end, ..r }, ui.small, MUTE, DT_RIGHT);
                end -= ui.px(330);
            }
            // The icon in its box
            let (size, side) = (ui.px(32), ui.px(40));
            let top = r.top + (ui.row() - side) / 2;
            let cell = RECT { left: ui.px(20), top, right: ui.px(20) + side, bottom: top + side };
            fill(cell, if on { INK } else { LINE });
            fill(RECT { left: cell.left + 1, top: cell.top + 1, right: cell.right - 1, bottom: cell.bottom - 1 }, PANEL);
            if site {
                text(&initials(&app.name), cell, ui.bold, RED, DT_CENTER);
            } else if let Some(Some(b)) = ui.icons.get(&app.id) {
                let mem = CreateCompatibleDC(Some(dc));
                let bmp = HGDIOBJ(b.0 as *mut c_void);
                let mut info = BITMAP::default();
                GetObjectW(bmp, size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut c_void));
                let old = SelectObject(mem, bmp);
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                    ..Default::default()
                };
                let (x, y) = (cell.left + (side - size) / 2, cell.top + (side - size) / 2);
                let _ = AlphaBlend(dc, x, y, size, size, mem, 0, 0, info.bmWidth, info.bmHeight, blend);
                SelectObject(mem, old);
                let _ = DeleteDC(mem);
            }
            let name = if failed { ui.note.as_deref().unwrap_or("") } else { app.name.as_str() };
            let label = RECT { left: cell.right + ui.px(14), right: end, ..r };
            let (font, color) = if on { (ui.bold, INK) } else { (ui.small, READ) };
            text(name, label, font, color, DT_LEFT);
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let post = |m: u32, w: usize, l: isize| {
        let _ = PostMessageW(Some(hwnd), m, WPARAM(w), LPARAM(l));
    };
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut area = RECT::default();
            let _ = GetClientRect(hwnd, &mut area);
            let mem = CreateCompatibleDC(Some(dc));
            let bmp = CreateCompatibleBitmap(dc, area.right, area.bottom);
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            let font = GetCurrentObject(mem, OBJ_FONT);
            with_ui(|ui| paint(ui, mem, area));
            let _ = BitBlt(dc, 0, 0, area.right, area.bottom, Some(mem), 0, 0, SRCCOPY);
            SelectObject(mem, font);
            SelectObject(mem, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(mem);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLOREDIT => {
            let dc = HDC(wp.0 as *mut c_void);
            SetTextColor(dc, READ);
            SetBkColor(dc, PANEL);
            LRESULT(with_ui(|ui| ui.panel.0 as isize).unwrap_or(0))
        }
        WM_COMMAND if (wp.0 >> 16) as u32 == EN_CHANGE => {
            post(WM_CHANGED, 0, 0);
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xffff) as u32 == WA_INACTIVE => {
            post(WM_DISMISS, 0, 0);
            LRESULT(0)
        }
        // Letting go of the hotkey's Alt must not open a menu
        WM_SYSCOMMAND if (wp.0 & 0xfff0) as u32 == SC_KEYMENU => LRESULT(0),
        WM_CLOSE => {
            post(WM_DISMISS, 0, 1);
            LRESULT(0)
        }
        WM_MOUSEMOVE | WM_LBUTTONUP => {
            let at = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
            let click = msg == WM_LBUTTONUP;
            // Windows also sends a move when a window opens or grows under a mouse at rest
            let row = with_ui(|ui| {
                let moved = ui.mouse.x != i32::MIN && (ui.mouse.x, ui.mouse.y) != (at.x, at.y);
                ui.mouse = at;
                if moved || click { ui.row_at(at.y) } else { None }
            });
            if let Some(Some(row)) = row {
                post(WM_PICK, row, click as isize);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Where to open: the screen of the window in use, or of the mouse when that is the desktop
unsafe fn place(front: HWND) -> (RECT, i32) {
    let mut cls = [0u16; 64];
    let n = if front.0.is_null() { 0 } else { GetClassNameW(front, &mut cls) };
    let cls = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
    let screen = if n == 0 || matches!(cls.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST)
    } else {
        MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST)
    };
    let work = tracker::monitor_work(screen).unwrap_or(RECT { left: 0, top: 0, right: 1280, bottom: 720 });
    let (mut dx, mut dy) = (96u32, 96u32);
    let _ = GetDpiForMonitor(MonitorFromRect(&work, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    (work, dx as i32)
}

unsafe fn run(mut home: Home) {
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let front = GetForegroundWindow();
    let (work, dpi) = place(front);
    let px = |v: i32| v * dpi / 96;
    let width = px(740).min(work.right - work.left - px(32));
    let x = work.left + (work.right - work.left - width) / 2;
    let y = work.top + (work.bottom - work.top) / 4;

    let Ok(module) = GetModuleHandleW(None) else { return };
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: module.into(),
        style: CS_DROPSHADOW,
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        lpszClassName: CLASS,
        ..Default::default()
    });
    let Ok(hwnd) = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        CLASS,
        w!("App search"),
        WS_POPUP | WS_CLIPCHILDREN,
        x, y, width, px(BAR),
        None, None, Some(module.into()), None,
    ) else {
        return;
    };
    let font = |size: i32, weight: i32| {
        CreateFontW(
            -px(size), 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY, FIXED_PITCH.0 as u32 | FF_MODERN.0 as u32, w!("Cascadia Mono"),
        )
    };
    let (big, small, bold) = (font(24, 700), font(20, 500), font(20, 700));
    let line = px(30);
    let Ok(edit) = CreateWindowExW(
        Default::default(),
        w!("EDIT"),
        w!(""),
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        px(50), (px(BAR) - line) / 2 - px(2), width - px(50 + 24 + SIDE), line,
        Some(hwnd), None, Some(module.into()), None,
    ) else {
        let _ = DestroyWindow(hwnd);
        return;
    };
    SendMessageW(edit, WM_SETFONT, Some(WPARAM(big.0 as usize)), Some(LPARAM(0)));
    SendMessageW(edit, EM_SETMARGINS, Some(WPARAM(EC_LEFTMARGIN as usize)), Some(LPARAM(0)));

    let mut apps: Vec<App> = load(&home.apps_file).unwrap_or_default();
    let loaded = !apps.is_empty();
    add_sites(&mut apps, &home.opens);
    UI.with(|u| {
        *u.borrow_mut() = Some(Ui {
            dpi,
            width,
            big,
            small,
            bold,
            panel: CreateSolidBrush(PANEL),
            loaded,
            apps: Arc::new(apps),
            query: String::new(),
            hits: Vec::new(),
            sel: 0,
            note: None,
            icons: HashMap::new(),
            mouse: POINT { x: i32::MIN, y: 0 },
        })
    });
    let raw = hwnd.0 as isize;

    let _ = ShowWindow(hwnd, SW_SHOW);
    if !SetForegroundWindow(hwnd).as_bool() || GetForegroundWindow() != hwnd {
        tracker::force_foreground(hwnd);
    }
    let _ = SetFocus(Some(edit));
    block_caret(edit, px(13), line);

    home.recent = home.dock().map(|d| d.recent.into_iter().map(|r| r.id).collect()).unwrap_or_default();

    // Both threads end with the process.
    let (tx, news) = channel::<News>();
    let (want, wanted) = channel::<String>();
    let tx_icons = tx.clone();
    let icon_px = px(32);
    thread::spawn(move || {
        with_com(|| {
            if let Ok(apps) = read_apps() {
                tell(&tx, raw, News::Apps(apps));
            }
        })
    });
    thread::spawn(move || with_com(|| serve_icons(&wanted, &tx_icons, raw, icon_px)));

    let back = pump(&home, hwnd, edit, &news, &want);
    if back && !front.0.is_null() && IsWindow(Some(front)).as_bool() && !IsIconic(front).as_bool() {
        let _ = SetForegroundWindow(front);
    }
    let _ = DestroyWindow(hwnd);
}

/// Newest wish first: while someone types, earlier rows may be gone already.
unsafe fn serve_icons(wanted: &Receiver<String>, tx: &Sender<News>, hwnd: isize, px: i32) {
    let mut todo: Vec<String> = Vec::new();
    loop {
        if todo.is_empty() {
            match wanted.recv() {
                Ok(id) => todo.push(id),
                Err(_) => return,
            }
        }
        todo.extend(wanted.try_iter());
        if let Some(id) = todo.pop() {
            let icon = read_icon(&id, px);
            if !tell(tx, hwnd, News::Icon(id, icon)) {
                return;
            }
        }
    }
}

/// Runs until the search closes. True: go back to the window that was in front.
unsafe fn pump(
    home: &Home,
    hwnd: HWND,
    edit: HWND,
    news: &Receiver<News>,
    want: &Sender<String>,
) -> bool {
    let mut asked: HashSet<String> = HashSet::new();
    let mut refresh = |keep: Option<String>| {
        let size = with_ui(|ui| {
            ui.note = None;
            ui.hits = find(&ui.query, &ui.apps, &home.opens, &home.recent, tracker::now_ms());
            ui.sel = keep
                .and_then(|id| ui.hits.iter().position(|a| a.id == id))
                .unwrap_or(0);
            // Last wish is served first, so ask from the bottom up
            for App { id, .. } in ui.hits.iter().rev().filter(|a| !is_site(&a.id)) {
                if asked.insert(id.clone()) {
                    let _ = want.send(id.clone());
                }
            }
            (ui.width, ui.height())
        });
        if let Some((w, h)) = size {
            let _ = SetWindowPos(hwnd, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    };
    let open_selected = || -> bool {
        let Some(Some((app, apps))) =
            with_ui(|ui| ui.hits.get(ui.sel).map(|a| (a.clone(), Arc::clone(&ui.apps))))
        else {
            return false;
        };
        if open_app(home, &app, &apps) {
            home.count_open(&app.id);
            return true;
        }
        with_ui(|ui| ui.note = Some(format!("Could not open {}", app.name)));
        let _ = InvalidateRect(Some(hwnd), None, false);
        false
    };

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        match msg.message {
            WM_DISMISS if msg.hwnd == hwnd => return msg.lParam.0 == 1,
            WM_CHANGED => {
                let mut buf = [0u16; 256];
                let n = GetWindowTextW(edit, &mut buf).max(0) as usize;
                let text = String::from_utf16_lossy(&buf[..n]);
                with_ui(|ui| ui.query = text);
                refresh(None);
                continue;
            }
            WM_NEWS => {
                for item in news.try_iter() {
                    match item {
                        News::Apps(list) => {
                            let mut all = list.clone();
                            add_sites(&mut all, &home.opens);
                            let keep = with_ui(|ui| {
                                let keep = ui.hits.get(ui.sel).map(|a| a.id.clone());
                                ui.loaded = true;
                                let same = *ui.apps == all;
                                if !same {
                                    ui.hits.clear();
                                    save(&home.apps_file, &list);
                                    ui.apps = Arc::new(all);
                                }
                                (!same).then_some(keep)
                            });
                            if let Some(Some(keep)) = keep {
                                refresh(keep);
                            }
                        }
                        News::Icon(id, icon) => {
                            with_ui(|ui| ui.icons.insert(id, icon));
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                }
                continue;
            }
            WM_PICK => {
                with_ui(|ui| {
                    if msg.wParam.0 < ui.hits.len() {
                        ui.sel = msg.wParam.0;
                    }
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
                if msg.lParam.0 == 1 && open_selected() {
                    return false;
                }
                continue;
            }
            WM_KEYDOWN => {
                let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                match VIRTUAL_KEY(msg.wParam.0 as u16) {
                    VK_ESCAPE => return true,
                    VK_RETURN => {
                        if open_selected() {
                            return false;
                        }
                        continue;
                    }
                    key @ (VK_UP | VK_DOWN) => {
                        with_ui(|ui| {
                            let n = ui.hits.len();
                            if n > 0 {
                                ui.note = None;
                                ui.sel = (ui.sel + if key == VK_DOWN { 1 } else { n - 1 }) % n;
                            }
                        });
                        let _ = InvalidateRect(Some(hwnd), None, false);
                        continue;
                    }
                    VK_A if ctrl => {
                        SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                        continue;
                    }
                    VK_BACK if ctrl => {
                        // The plain Windows text box has no "delete the last word"
                        let left = with_ui(|ui| {
                            let q = ui.query.trim_end();
                            q[..q.rfind(' ').map_or(0, |i| i + 1)].to_string()
                        })
                        .unwrap_or_default();
                        let text = wide(&left);
                        let _ = SetWindowTextW(edit, PCWSTR(text.as_ptr()));
                        let end = text.len() - 1;
                        SendMessageW(edit, EM_SETSEL, Some(WPARAM(end)), Some(LPARAM(end as isize)));
                        // Setting the text of a one-line box sends EN_CHANGE too, so the list follows
                        continue;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
        if msg.hwnd == edit && msg.message == WM_PAINT {
            hint(edit);
        }
    }
    true
}

/// A terminal's solid red cursor. Windows flips the screen's bits with it, so it holds what turns the panel red.
unsafe fn block_caret(edit: HWND, w: i32, h: i32) {
    let dc = GetDC(Some(edit));
    let bmp = CreateCompatibleBitmap(dc, w, h);
    let mem = CreateCompatibleDC(Some(dc));
    let old = SelectObject(mem, HGDIOBJ(bmp.0));
    // Black flips nothing. The letters have empty space above them, so the red starts lower.
    let _ = PatBlt(mem, 0, 0, w, h, BLACKNESS);
    SetDCBrushColor(mem, COLORREF(PANEL.0 ^ RED.0));
    FillRect(mem, &RECT { left: 0, top: h / 5, right: w, bottom: h }, HBRUSH(GetStockObject(DC_BRUSH).0));
    SelectObject(mem, old);
    let _ = DeleteDC(mem);
    ReleaseDC(Some(edit), dc);
    // The bitmap has to live as long as the cursor: until the process ends
    if CreateCaret(edit, Some(bmp), w, h).is_ok() {
        let _ = ShowCaret(Some(edit));
    }
}

/// Greyed-out text in the empty box
unsafe fn hint(edit: HWND) {
    if GetWindowTextLengthW(edit) > 0 {
        return;
    }
    let Some((font, left)) = with_ui(|ui| (ui.big, ui.px(20))) else { return };
    let _ = HideCaret(Some(edit));
    let dc = GetDC(Some(edit));
    let old = SelectObject(dc, HGDIOBJ(font.0));
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, MUTE);
    let _ = TextOutW(dc, left, 0, &"Search apps and websites".encode_utf16().collect::<Vec<u16>>());
    SelectObject(dc, old);
    ReleaseDC(Some(edit), dc);
    let _ = ShowCaret(Some(edit));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> App {
        App { id: name.to_string(), name: name.to_string(), exe_id: None }
    }

    fn find_names(query: &str, names: &[&str], opens: &[(&str, f64)]) -> Vec<String> {
        let apps: Vec<App> = names.iter().map(|n| app(n)).collect();
        let opens = opens.iter().map(|(id, n)| (id.to_string(), Opens { n: *n, at: 0 })).collect();
        best(query, &apps, &opens, &HashSet::new(), 0).into_iter().map(|i| apps[i].name.clone()).collect()
    }

    #[test]
    fn partial_words_and_initials() {
        let names = ["Visual Studio Code", "Adobe Photoshop 2026", "OBS Studio", "Notepad++", "GitHub Desktop"];
        for q in ["vsc", "vscode", "vs code", "vis stu", "code", "studio code", "code visual", "VISUAL"] {
            assert_eq!(find_names(q, &names, &[])[0], "Visual Studio Code", "{q}");
        }
        assert_eq!(find_names("photo", &names, &[]), ["Adobe Photoshop 2026"]);
        assert_eq!(find_names("phtoshop", &names, &[]), ["Adobe Photoshop 2026"]);
        assert_eq!(find_names("ps26", &names, &[]), ["Adobe Photoshop 2026"]);
        assert_eq!(find_names("gd", &names, &[]), ["GitHub Desktop"]);
        assert_eq!(find_names("notepad++", &names, &[]), ["Notepad++"]);
        assert!(find_names("zzz", &names, &[]).is_empty());
        assert!(find_names("  ", &names, &[]).is_empty());
    }

    #[test]
    fn best_match_first_and_habits_count() {
        let names = ["Google Chrome", "Chess", "Uninstall Chess"];
        assert_eq!(find_names("ch", &names, &[]), ["Chess", "Google Chrome", "Uninstall Chess"]);
        assert_eq!(find_names("ch", &names, &[("Google Chrome", 4.0)])[0], "Google Chrome");
        assert_eq!(find_names("chess", &names, &[("Google Chrome", 99.0)])[0], "Chess");
    }

    #[test]
    fn old_habits_fade() {
        let o = Opens { n: 8.0, at: 0 };
        assert!((faded(o, (30.0 * DAY_MS) as i64) - 4.0).abs() < 1e-6);
        assert_eq!(faded(o, -5), 8.0);
    }

    #[test]
    fn websites() {
        let mut apps = vec![app("Google Chrome"), app("paint.net"), app("Discord")];
        let used = [("Google Chrome", 9.0), ("https://news.example.org", 1.0)];
        let opens = used.iter().map(|(id, n)| (id.to_string(), Opens { n: *n, at: 0 })).collect();
        add_sites(&mut apps, &opens);
        let top = |q: &str| find(q, &apps, &opens, &HashSet::new(), 0).first().map(|a| a.id.clone()).unwrap_or_default();
        for (q, id) in [
            ("google", "https://www.google.com"),
            ("youtube", "https://www.youtube.com"),
            ("youtube.com", "https://www.youtube.com"),
            ("yt", "https://www.youtube.com"),
            ("fb", "https://www.facebook.com"),
            ("face", "https://www.facebook.com"),
            ("gmail", "https://mail.google.com"),
            ("discord", "Discord"),
            ("paint.net", "paint.net"),
            ("example.com/A?b=1", "https://example.com/A?b=1"),
            ("http://example.com", "http://example.com"),
            ("localhost:3000", "http://localhost:3000"),
            ("news", "https://news.example.org"),
        ] {
            assert_eq!(top(q), id, "{q}");
        }
        assert_eq!(find("paint.net", &apps, &opens, &HashSet::new(), 0)[1].id, "https://paint.net");
        for q in ["file://c/a.b", "javascript:a.b", "notepad.exe", "v2.0", "a b.com", "c:\\a.com", "ftp://a.com"] {
            assert!(address(q).is_none(), "{q}");
        }
        assert_eq!((initials("YouTube"), initials("Gmail")), ("YT".into(), "GM".into()));
    }

    #[test]
    fn manuals_are_not_apps() {
        assert!(is_document("https://example.com") && is_document("C:\\a\\Help.CHM"));
        assert!(!is_document("steam://rungameid/1") && !is_document("C:\\a\\a.exe"));
    }

    #[test]
    fn default_hotkey_is_known() {
        assert_eq!(slot_of(DEFAULT_HOTKEY), Some(0));
        assert_eq!(slot_of("off"), Some(HOTKEYS.len()));
        assert_eq!(slot_of("ctrl+alt+delete"), None);
    }
}
