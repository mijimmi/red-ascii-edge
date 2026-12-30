use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::steam::{normalize_path_key, SteamGame};

pub const ID_VALORANT: u32 = 3_000_000_001;
pub const ID_LEAGUE: u32 = 3_000_000_002;
pub const ID_MINECRAFT: u32 = 3_000_000_003;
pub const ID_FORTNITE: u32 = 3_000_000_004;
pub const ID_ROBLOX: u32 = 3_000_000_005;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomGameSpec {
    pub name: String,
    #[serde(default = "default_source")]
    pub source: String,
    /// Full path to .exe / .lnk, or URI (e.g. "com.epicgames.launcher://..." or "shell:AppsFolder\\...")
    pub launch: String,
    #[serde(default)]
    pub args: String,
    /// Executable filenames (lowercase, e.g. ["mygame.exe"]) to detect when running.
    #[serde(default)]
    pub process_names: Vec<String>,
    /// Optional window title substring required when matching a shared runtime (e.g. "minecraft" for javaw.exe).
    #[serde(default)]
    pub window_hint: String,
    /// Optional install folder for size display & process path matching.
    #[serde(default)]
    pub install_dir: String,
    /// Optional custom folder containing hero.jpg / capsule.jpg / logo.png.
    #[serde(default)]
    pub art_dir: String,
}

fn default_source() -> String {
    "custom".to_string()
}

#[derive(Clone, Debug)]
pub struct ExternalEntry {
    pub game: SteamGame,
    pub launch_target: String,
    pub launch_args: String,
    pub process_names: Vec<String>,
    pub window_hint: String,
    pub art_dir: Option<PathBuf>,
}

fn fnv1a_custom_id(seed: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in seed.to_ascii_lowercase().bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    3_100_000_000 + (h % 800_000_000)
}

pub fn find_external_art(art_root: &Path, custom_dir: Option<&Path>, appid: u32, kind: &str) -> Option<PathBuf> {
    let candidates: &[&str] = match kind {
        "hero" => &["hero.jpg", "hero.png", "hero.webp", "header.jpg", "header.png", "capsule.jpg", "capsule.png"],
        "header" => &["header.jpg", "header.png", "hero.jpg", "hero.png", "capsule.jpg", "capsule.png"],
        "capsule" => &["capsule.jpg", "capsule.png", "capsule.webp", "cover.jpg", "cover.png", "hero.jpg", "hero.png"],
        "logo" => &["logo.png", "logo.webp"],
        "icon" => &["icon.png", "icon.jpg", "capsule.jpg"],
        _ => &["capsule.jpg", "hero.jpg"],
    };

    let dirs: Vec<PathBuf> = [
        custom_dir.map(|p| p.to_path_buf()),
        Some(art_root.join(appid.to_string())),
    ]
    .into_iter()
    .flatten()
    .collect();

    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        for name in candidates {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn build_game(
    appid: u32,
    name: String,
    source: &str,
    install_path: String,
    size_bytes: u64,
    art_root: &Path,
    custom_art_dir: Option<&Path>,
) -> SteamGame {
    let has_header = find_external_art(art_root, custom_art_dir, appid, "header").is_some();
    let has_hero = find_external_art(art_root, custom_art_dir, appid, "hero").is_some();
    let has_capsule = find_external_art(art_root, custom_art_dir, appid, "capsule").is_some();
    let has_logo = find_external_art(art_root, custom_art_dir, appid, "logo").is_some();
    let has_icon = find_external_art(art_root, custom_art_dir, appid, "icon").is_some();
    SteamGame {
        appid,
        name,
        source: source.to_string(),
        install_dir: Path::new(&install_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string(),
        install_path,
        size_bytes,
        last_played: 0,
        playtime_mins: 0,
        utility: false,
        has_header,
        has_hero,
        has_capsule,
        has_logo,
        has_icon,
    }
}

fn detect_riot_client() -> Option<(String, Value)> {
    let p = Path::new(r"C:\ProgramData\Riot Games\RiotClientInstalls.json");
    let text = fs::read_to_string(p).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let rc = v
        .get("rc_live")
        .or_else(|| v.get("rc_default"))
        .and_then(Value::as_str)
        .map(|s| s.replace('/', "\\"))
        .filter(|s| Path::new(s).is_file())?;
    Some((rc, v))
}

fn detect_riot_games(art_root: &Path, out: &mut Vec<ExternalEntry>) {
    let Some((rc_exe, installs)) = detect_riot_client() else {
        return;
    };
    let assoc = installs.get("associated_client").and_then(Value::as_object);

    // VALORANT
    let val_meta = Path::new(r"C:\ProgramData\Riot Games\Metadata\valorant.live\valorant.live.ok");
    let val_lnk = Path::new(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Riot Games\VALORANT.lnk");
    let val_dir = assoc
        .and_then(|m| {
            m.keys()
                .find(|k| k.to_ascii_lowercase().contains("valorant"))
                .map(|k| k.replace('/', "\\"))
        })
        .unwrap_or_default();
    if val_meta.is_file() || val_lnk.is_file() || (!val_dir.is_empty() && Path::new(&val_dir).is_dir()) {
        out.push(ExternalEntry {
            game: build_game(ID_VALORANT, "VALORANT".into(), "riot", val_dir, 0, art_root, None),
            launch_target: rc_exe.clone(),
            launch_args: "--launch-product=valorant --launch-patchline=live".into(),
            process_names: vec![
                "valorant-win64-shipping.exe".into(),
                "valorant.exe".into(),
            ],
            window_hint: String::new(),
            art_dir: None,
        });
    }

    // League of Legends
    let lol_meta = Path::new(r"C:\ProgramData\Riot Games\Metadata\league_of_legends.live\league_of_legends.live.ok");
    let lol_lnk = Path::new(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Riot Games\League of Legends.lnk");
    let lol_dir = assoc
        .and_then(|m| {
            m.keys()
                .find(|k| k.to_ascii_lowercase().contains("league of legends"))
                .map(|k| k.replace('/', "\\"))
        })
        .unwrap_or_default();
    if lol_meta.is_file() || lol_lnk.is_file() || (!lol_dir.is_empty() && Path::new(&lol_dir).is_dir()) {
        out.push(ExternalEntry {
            game: build_game(ID_LEAGUE, "League of Legends".into(), "riot", lol_dir, 0, art_root, None),
            launch_target: rc_exe,
            launch_args: "--launch-product=league_of_legends --launch-patchline=live".into(),
            process_names: vec![
                "league of legends.exe".into(),
                "leagueclientux.exe".into(),
                "leagueclient.exe".into(),
            ],
            window_hint: String::new(),
            art_dir: None,
        });
    }
}

fn detect_minecraft(art_root: &Path, out: &mut Vec<ExternalEntry>) {
    let xbox_launcher = Path::new(r"C:\XboxGames\Minecraft Launcher");
    let store_pkg = std::env::var("LOCALAPPDATA")
        .ok()
        .map(|p| PathBuf::from(p).join(r"Packages\Microsoft.4297127D64EC6_8wekyb3d8bbwe"));
    let legacy_exe = Path::new(r"C:\Program Files (x86)\Minecraft Launcher\MinecraftLauncher.exe");

    let (launch_target, launch_args, install_path) = if xbox_launcher.is_dir()
        || store_pkg.as_ref().is_some_and(|p| p.is_dir())
    {
        (
            "explorer.exe".to_string(),
            r"shell:AppsFolder\Microsoft.4297127D64EC6_8wekyb3d8bbwe!Minecraft".to_string(),
            xbox_launcher.to_string_lossy().to_string(),
        )
    } else if legacy_exe.is_file() {
        (
            legacy_exe.to_string_lossy().to_string(),
            String::new(),
            r"C:\Program Files (x86)\Minecraft Launcher".to_string(),
        )
    } else {
        return;
    };

    out.push(ExternalEntry {
        game: build_game(ID_MINECRAFT, "Minecraft".into(), "minecraft", install_path, 0, art_root, None),
        launch_target,
        launch_args,
        process_names: vec![
            "minecraft.windows.exe".into(),
            "javaw.exe".into(),
            "minecraft.exe".into(),
        ],
        window_hint: "minecraft".into(),
        art_dir: None,
    });
}

fn detect_epic_games(art_root: &Path, out: &mut Vec<ExternalEntry>) {
    let manifests = Path::new(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests");
    let Ok(entries) = fs::read_dir(manifests) else {
        return;
    };
    let mut seen = HashSet::new();

    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()) != Some("item") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&p) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let ns = v.get("CatalogNamespace").and_then(Value::as_str).unwrap_or("");
        let item_id = v.get("CatalogItemId").and_then(Value::as_str).unwrap_or("");
        let app_name = v.get("AppName").and_then(Value::as_str).unwrap_or("");
        let display = v.get("DisplayName").and_then(Value::as_str).unwrap_or("").trim();
        let install_loc = v.get("InstallLocation").and_then(Value::as_str).unwrap_or("").replace('/', "\\");
        let launch_exe = v.get("LaunchExecutable").and_then(Value::as_str).unwrap_or("");
        let size_bytes = v.get("InstallSize").and_then(Value::as_u64).unwrap_or(0);
        let is_incomplete = v.get("bIsIncompleteInstall").and_then(Value::as_bool).unwrap_or(false);

        // Skip Unreal Engine, plugins, DLC content packs, and incomplete installs
        if is_incomplete || display.is_empty() || ns.eq_ignore_ascii_case("ue") || launch_exe.is_empty() {
            continue;
        }
        if !seen.insert(app_name.to_ascii_lowercase()) {
            continue;
        }

        let appid = if app_name.eq_ignore_ascii_case("Fortnite") {
            ID_FORTNITE
        } else {
            fnv1a_custom_id(&format!("epic:{app_name}"))
        };

        let uri = format!(
            "com.epicgames.launcher://apps/{ns}%3A{item_id}%3A{app_name}?action=launch&silent=true"
        );
        let mut procs = Vec::new();
        if let Some(fname) = Path::new(launch_exe).file_name().and_then(|s| s.to_str()) {
            procs.push(fname.to_ascii_lowercase());
        }
        if appid == ID_FORTNITE {
            procs.push("fortniteclient-win64-shipping.exe".into());
        }

        out.push(ExternalEntry {
            game: build_game(appid, display.to_string(), "epic", install_loc, size_bytes, art_root, None),
            launch_target: uri,
            launch_args: String::new(),
            process_names: procs,
            window_hint: String::new(),
            art_dir: None,
        });
    }
}

fn detect_roblox(art_root: &Path, out: &mut Vec<ExternalEntry>) {
    let Ok(local) = std::env::var("LOCALAPPDATA") else {
        return;
    };
    let versions = PathBuf::from(&local).join(r"Roblox\Versions");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = fs::read_dir(&versions) {
        for e in entries.flatten() {
            let exe = e.path().join("RobloxPlayerBeta.exe");
            if let Ok(meta) = fs::metadata(&exe) {
                if let Ok(mt) = meta.modified() {
                    if best.as_ref().is_none_or(|(t, _)| mt > *t) {
                        best = Some((mt, exe));
                    }
                }
            }
        }
    }
    let Some((_, exe)) = best else {
        return;
    };
    let install_path = exe
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    out.push(ExternalEntry {
        game: build_game(ID_ROBLOX, "Roblox".into(), "roblox", install_path, 0, art_root, None),
        launch_target: exe.to_string_lossy().to_string(),
        launch_args: String::new(),
        process_names: vec!["robloxplayerbeta.exe".into()],
        window_hint: String::new(),
        art_dir: None,
    });
}

fn load_custom_games(data_dir: &Path, art_root: &Path, out: &mut Vec<ExternalEntry>) {
    let cfg = data_dir.join("custom_games.json");
    if !cfg.exists() {
        if let Some(p) = cfg.parent() {
            let _ = fs::create_dir_all(p);
        }
        let _ = fs::write(&cfg, "[]\n");
        return;
    }
    let Ok(text) = fs::read_to_string(&cfg) else {
        return;
    };
    let Ok(specs) = serde_json::from_str::<Vec<CustomGameSpec>>(&text) else {
        return;
    };
    for spec in specs {
        let name = spec.name.trim();
        let launch = spec.launch.trim();
        if name.is_empty() || launch.is_empty() {
            continue;
        }
        let appid = fnv1a_custom_id(&format!("custom:{name}:{launch}"));
        let art_dir = if !spec.art_dir.trim().is_empty() {
            Some(PathBuf::from(spec.art_dir.trim()))
        } else {
            None
        };
        let mut procs: Vec<String> = spec
            .process_names
            .iter()
            .map(|p| p.trim().to_ascii_lowercase())
            .filter(|p| !p.is_empty())
            .collect();
        if procs.is_empty() {
            if let Some(fname) = Path::new(launch).file_name().and_then(|s| s.to_str()) {
                if fname.to_ascii_lowercase().ends_with(".exe") {
                    procs.push(fname.to_ascii_lowercase());
                }
            }
        }
        let install_path = if !spec.install_dir.trim().is_empty() {
            spec.install_dir.trim().to_string()
        } else {
            Path::new(launch)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default()
        };

        out.push(ExternalEntry {
            game: build_game(
                appid,
                name.to_string(),
                if spec.source.trim().is_empty() { "custom" } else { spec.source.trim() },
                install_path,
                0,
                art_root,
                art_dir.as_deref(),
            ),
            launch_target: launch.to_string(),
            launch_args: spec.args,
            process_names: procs,
            window_hint: spec.window_hint.trim().to_ascii_lowercase(),
            art_dir,
        });
    }
}

pub fn scan_external_games(data_dir: &Path) -> Vec<ExternalEntry> {
    let art_root = data_dir.join("art");
    let mut out = Vec::new();
    detect_riot_games(&art_root, &mut out);
    detect_minecraft(&art_root, &mut out);
    detect_epic_games(&art_root, &mut out);
    detect_roblox(&art_root, &mut out);
    load_custom_games(data_dir, &art_root, &mut out);
    out
}

pub fn external_dir_entries(entries: &[ExternalEntry]) -> Vec<(String, u32)> {
    let mut map = Vec::new();
    for e in entries {
        if !e.game.install_path.is_empty() {
            let p = Path::new(&e.game.install_path);
            if p.is_dir() {
                let mut key = normalize_path_key(p);
                key.push('\\');
                map.push((key, e.game.appid));
            }
        }
    }
    map
}
