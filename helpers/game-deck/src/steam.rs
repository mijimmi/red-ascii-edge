use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
    REG_SZ,
};

/// Steamworks redistributables and Linux compatibility tools that are never playable games.
const ALWAYS_EXCLUDED: &[u32] = &[
    228980,  // Steamworks Common Redistributables
    1070560, // Steam Linux Runtime
    1391110, // Steam Linux Runtime - Soldier
    1628350, // Steam Linux Runtime - Sniper
    1493710, // Proton Experimental
    1887720, // Proton 7.0
    2348590, // Proton 8.0
    2805730, // Proton 9.0
];

/// Common Steam desktop utilities/overlays that stay open in the background or aren't games.
const DEFAULT_UTILITIES: &[u32] = &[
    431960,  // Wallpaper Engine
    993090,  // Lossless Scaling
    250820,  // SteamVR
    719950,  // Windows Mixed Reality for SteamVR
    431730,  // Aseprite
    3613770, // ShaderGlass
    388080,  // Borderless Gaming
    1326470, // (kept clean)
];

#[derive(Clone, Debug, Serialize)]
pub struct SteamGame {
    pub appid: u32,
    pub name: String,
    pub source: String,
    pub install_dir: String,
    pub install_path: String,
    pub size_bytes: u64,
    pub last_played: u64,
    pub playtime_mins: u64,
    pub utility: bool,
    pub has_header: bool,
    pub has_hero: bool,
    pub has_capsule: bool,
    pub has_logo: bool,
    pub has_icon: bool,
}

#[derive(Clone, Debug)]
pub struct SteamLibrary {
    pub steam_path: Option<PathBuf>,
    pub games: Vec<SteamGame>,
    /// Lowercased normalized install directory paths mapped to appid for live process matching.
    pub dir_map: Vec<(String, u32)>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn read_reg_string(subkey: &str, value_name: &str) -> Option<String> {
    unsafe {
        let mut hkey = HKEY::default();
        let sk = wide(subkey);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), Some(0), KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let vn = wide(value_name);
        let mut typ = REG_SZ;
        let mut size: u32 = 0;
        let ok = RegQueryValueExW(hkey, PCWSTR(vn.as_ptr()), None, Some(&mut typ), None, Some(&mut size)).is_ok();
        if !ok || size == 0 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf: Vec<u16> = vec![0; (size as usize / 2) + 1];
        let ok2 = RegQueryValueExW(
            hkey,
            PCWSTR(vn.as_ptr()),
            None,
            Some(&mut typ),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok2 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

pub fn read_reg_dword(subkey: &str, value_name: &str) -> Option<u32> {
    unsafe {
        let mut hkey = HKEY::default();
        let sk = wide(subkey);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), Some(0), KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let vn = wide(value_name);
        let mut typ = REG_DWORD;
        let mut val: u32 = 0;
        let mut size: u32 = 4;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(vn.as_ptr()),
            None,
            Some(&mut typ),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if ok { Some(val) } else { None }
    }
}

pub fn detect_steam_path() -> Option<PathBuf> {
    if let Some(p) = read_reg_string("Software\\Valve\\Steam", "SteamPath") {
        let pb = PathBuf::from(p.replace('/', "\\"));
        if pb.is_dir() {
            return Some(pb);
        }
    }
    let fallback = PathBuf::from(r"C:\Program Files (x86)\Steam");
    if fallback.is_dir() {
        return Some(fallback);
    }
    None
}

pub fn read_steam_running_appid() -> u32 {
    read_reg_dword("Software\\Valve\\Steam", "RunningAppID").unwrap_or(0)
}

/// Extract quoted key-value pairs from a Valve VDF/ACF text file.
fn parse_vdf_kv_lines(content: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in content.lines() {
        let mut tokens = Vec::new();
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'"' {
                i += 1;
                let mut tok = String::new();
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        tok.push(bytes[i] as char);
                    } else {
                        tok.push(bytes[i] as char);
                    }
                    i += 1;
                }
                tokens.push(tok);
            }
            i += 1;
        }
        if tokens.len() >= 2 {
            out.push((tokens[0].clone(), tokens[1].clone()));
        }
    }
    out
}

/// Parse steamapps/libraryfolders.vdf to find all Steam library roots.
fn find_library_roots(steam_path: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = vec![steam_path.to_path_buf()];
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(normalize_path_key(steam_path));

    let vdf = steam_path.join("steamapps").join("libraryfolders.vdf");
    if let Ok(text) = fs::read_to_string(&vdf) {
        for (k, v) in parse_vdf_kv_lines(&text) {
            if k.eq_ignore_ascii_case("path") && !v.is_empty() {
                let pb = PathBuf::from(v.replace("\\\\", "\\").replace('/', "\\"));
                let key = normalize_path_key(&pb);
                if pb.is_dir() && seen.insert(key) {
                    roots.push(pb);
                }
            }
        }
    }
    roots
}

/// Parse userdata/*/config/localconfig.vdf to gather Playtime (minutes) and LastPlayed per appid.
fn load_localconfig_stats(steam_path: &Path) -> HashMap<u32, (u64, u64)> {
    let mut stats: HashMap<u32, (u64, u64)> = HashMap::new();
    let userdata = steam_path.join("userdata");
    let Ok(entries) = fs::read_dir(&userdata) else {
        return stats;
    };

    let mut configs: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for e in entries.flatten() {
        let cfg = e.path().join("config").join("localconfig.vdf");
        if let Ok(meta) = fs::metadata(&cfg) {
            if let Ok(mt) = meta.modified() {
                configs.push((mt, cfg));
            }
        }
    }
    // Sort oldest to newest so newest account wins if overlapping.
    configs.sort_by_key(|(t, _)| *t);

    for (_, cfg_path) in configs {
        let Ok(text) = fs::read_to_string(&cfg_path) else {
            continue;
        };
        // Locate the "apps" block under Software -> Valve -> Steam -> apps
        let mut stack: Vec<String> = Vec::new();
        let mut pending_key: Option<String> = None;
        let mut cur_appid: Option<u32> = None;
        let mut cur_depth: usize = 0;

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if line == "{" {
                let name = pending_key.take().unwrap_or_default();
                let in_apps = stack.last().map(|s| s.eq_ignore_ascii_case("apps")).unwrap_or(false);
                if in_apps {
                    if let Ok(id) = name.parse::<u32>() {
                        cur_appid = Some(id);
                        cur_depth = stack.len() + 1;
                    }
                }
                stack.push(name);
                continue;
            }
            if line == "}" {
                if cur_appid.is_some() && stack.len() == cur_depth {
                    cur_appid = None;
                }
                stack.pop();
                pending_key = None;
                continue;
            }

            let kvs = parse_vdf_kv_lines(line);
            if let Some((k, v)) = kvs.first() {
                if let Some(appid) = cur_appid {
                    if stack.len() == cur_depth {
                        let entry = stats.entry(appid).or_insert((0, 0));
                        if k.eq_ignore_ascii_case("Playtime") {
                            if let Ok(mins) = v.parse::<u64>() {
                                entry.0 = entry.0.max(mins);
                            }
                        } else if k.eq_ignore_ascii_case("LastPlayed") {
                            if let Ok(ts) = v.parse::<u64>() {
                                entry.1 = entry.1.max(ts);
                            }
                        }
                    }
                }
                pending_key = None;
            } else if line.starts_with('"') && line.ends_with('"') && line.len() >= 2 {
                pending_key = Some(line[1..line.len() - 1].to_string());
            }
        }
    }
    stats
}

pub fn normalize_path_key(p: &Path) -> String {
    let mut s = p.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    while s.ends_with('\\') {
        s.pop();
    }
    s
}

/// Find local Steam artwork file for an appid and kind ("header", "hero", "capsule", "icon").
pub fn find_art_file(steam_path: &Path, appid: u32, kind: &str) -> Option<PathBuf> {
    let cache = steam_path.join("appcache").join("librarycache");
    let app_dir = cache.join(appid.to_string());

    let candidates: &[&str] = match kind {
        "header" => &["header.jpg", "library_header.jpg", "header.png"],
        "hero" => &["library_hero.jpg", "library_hero.png", "header.jpg", "library_header.jpg"],
        "capsule" => &["library_600x900.jpg", "library_capsule.jpg", "header.jpg"],
        "logo" => &["logo.png", "logo_2x.png", "logo.webp"],
        "icon" => &["icon.jpg", "icon.png"],
        _ => &["header.jpg", "library_header.jpg"],
    };

    // 1) Direct files inside appcache/librarycache/<appid>/
    if app_dir.is_dir() {
        for name in candidates {
            let p = app_dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
        // 2) Modern Steam nested hash subdirs: appcache/librarycache/<appid>/<hash>/library_header.jpg
        if let Ok(entries) = fs::read_dir(&app_dir) {
            let mut subdirs = Vec::new();
            let mut hex_jpg: Option<PathBuf> = None;
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    subdirs.push(p);
                } else if kind == "icon" && p.is_file() {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        if stem.len() == 40 && stem.chars().all(|c| c.is_ascii_hexdigit()) {
                            hex_jpg = Some(p);
                        }
                    }
                }
            }
            if kind == "icon" {
                if let Some(p) = hex_jpg {
                    return Some(p);
                }
            }
            for name in candidates {
                for sd in &subdirs {
                    let p = sd.join(name);
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }

    // 3) Legacy flat layout: appcache/librarycache/<appid>_header.jpg
    let legacy_names: &[&str] = match kind {
        "header" => &["header.jpg", "library_header.jpg"],
        "hero" => &["library_hero.jpg", "header.jpg"],
        "capsule" => &["library_600x900.jpg", "header.jpg"],
        "logo" => &["logo.png"],
        "icon" => &["icon.jpg", "logo.png"],
        _ => &["header.jpg"],
    };
    for name in legacy_names {
        let p = cache.join(format!("{appid}_{name}"));
        if p.is_file() {
            return Some(p);
        }
    }

    None
}

fn clean_display_name(raw_name: &str, install_dir: &str) -> String {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() || trimmed.to_ascii_lowercase().starts_with("appid_") {
        let fallback = install_dir.trim();
        if !fallback.is_empty() {
            return fallback.to_string();
        }
    }
    trimmed.to_string()
}

pub fn scan_steam_library() -> SteamLibrary {
    let Some(steam_path) = detect_steam_path() else {
        return SteamLibrary {
            steam_path: None,
            games: Vec::new(),
            dir_map: Vec::new(),
        };
    };

    let roots = find_library_roots(&steam_path);
    let stats = load_localconfig_stats(&steam_path);
    let mut games_by_id: HashMap<u32, SteamGame> = HashMap::new();

    for root in roots {
        let steamapps = root.join("steamapps");
        let Ok(entries) = fs::read_dir(&steamapps) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let Some(fname) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !fname.starts_with("appmanifest_") || !fname.ends_with(".acf") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            let mut appid: u32 = 0;
            let mut raw_name = String::new();
            let mut install_dir = String::new();
            let mut last_played: u64 = 0;
            let mut size_bytes: u64 = 0;

            for (k, v) in parse_vdf_kv_lines(&text) {
                match k.to_ascii_lowercase().as_str() {
                    "appid" => {
                        if let Ok(id) = v.parse::<u32>() {
                            appid = id;
                        }
                    }
                    "name" => raw_name = v,
                    "installdir" => install_dir = v,
                    "lastplayed" => {
                        if let Ok(lp) = v.parse::<u64>() {
                            last_played = lp;
                        }
                    }
                    "sizeondisk" => {
                        if let Ok(sz) = v.parse::<u64>() {
                            size_bytes = sz;
                        }
                    }
                    _ => {}
                }
            }

            if appid == 0 || ALWAYS_EXCLUDED.contains(&appid) {
                continue;
            }

            let install_path_buf = steamapps.join("common").join(&install_dir);
            let name = clean_display_name(&raw_name, &install_dir);
            let (playtime_mins, cfg_last_played) = stats.get(&appid).copied().unwrap_or((0, 0));
            let merged_last = last_played.max(cfg_last_played);
            let utility = DEFAULT_UTILITIES.contains(&appid);

            let has_header = find_art_file(&steam_path, appid, "header").is_some();
            let has_hero = find_art_file(&steam_path, appid, "hero").is_some();
            let has_capsule = find_art_file(&steam_path, appid, "capsule").is_some();
            let has_logo = find_art_file(&steam_path, appid, "logo").is_some();
            let has_icon = find_art_file(&steam_path, appid, "icon").is_some();

            games_by_id.insert(
                appid,
                SteamGame {
                    appid,
                    name,
                    source: "steam".to_string(),
                    install_dir,
                    install_path: install_path_buf.to_string_lossy().to_string(),
                    size_bytes,
                    last_played: merged_last,
                    playtime_mins,
                    utility,
                    has_header,
                    has_hero,
                    has_capsule,
                    has_logo,
                    has_icon,
                },
            );
        }
    }

    let mut games: Vec<SteamGame> = games_by_id.into_values().collect();
    games.sort_by(|a, b| {
        b.last_played
            .cmp(&a.last_played)
            .then_with(|| b.playtime_mins.cmp(&a.playtime_mins))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    // Build directory prefix map sorted longest-first for accurate process matching
    let mut dir_map: Vec<(String, u32)> = games
        .iter()
        .filter(|g| !g.install_dir.is_empty() && !g.utility)
        .map(|g| {
            let mut key = normalize_path_key(Path::new(&g.install_path));
            key.push('\\');
            (key, g.appid)
        })
        .collect();
    dir_map.sort_by(|a, b| b.0.len().cmp(&a.0.len()));

    SteamLibrary {
        steam_path: Some(steam_path),
        games,
        dir_map,
    }
}
