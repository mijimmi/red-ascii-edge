//! Lets the user pick files in the normal Windows window, on the main screen. Pictures go the way pasted ones do.
//! Other files are copied to data/files/<id>/<name>, so the agent only gets to see what was picked.
use crate::agents::{command, output};
use crate::{images, sessions::is_id};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const MAX_BYTES: u64 = 50 * 1024 * 1024;
const MAX_STORED: usize = 100;
pub fn dir() -> PathBuf { crate::data().join("files") }

/// The file kept under this id: its name and where it is.
fn stored(id: &str) -> Option<(String, PathBuf)> {
    if !is_id(id) { return None; }
    let e = std::fs::read_dir(dir().join(id)).ok()?.flatten().next()?;
    Some((e.file_name().to_string_lossy().into_owned(), e.path()))
}
/// How a file is named inside a message. The widget turns this back into a label.
pub fn mark(path: &Path) -> String { format!("[Attached file: {}]", path.display()) }

/// The files a request names, as { id, name } and where they are.
pub fn resolve(b: &Value) -> Result<Vec<(Value, PathBuf)>, (u16, String)> {
    b["files"].as_array().into_iter().flatten().take(images::MAX_PER_MSG).map(|id| {
        let id = id.as_str().unwrap_or("");
        let (name, path) = stored(id).ok_or((404, "An attached file is no longer available. Add it again.".to_string()))?;
        Ok((json!({ "id": id, "name": name }), path))
    }).collect()
}
/// Folders of every file sent in a chat, so a later question can still look at them.
pub fn folders(messages: &[Value]) -> Vec<PathBuf> {
    messages.iter().filter_map(|m| m["files"].as_array()).flatten().filter_map(|f| stored(f["id"].as_str()?)).filter_map(|(_, p)| p.parent().map(Path::to_path_buf)).collect()
}

fn keep(from: &Path) -> Result<Value, String> {
    // Square brackets would end the mark in the message early.
    let name = from.file_name().unwrap_or_default().to_string_lossy().replace('[', "(").replace(']', ")");
    let size = std::fs::metadata(from).map_err(|_| format!("{name} could not be opened."))?.len();
    if size <= images::MAX_BYTES as u64 {
        let bytes = std::fs::read(from).map_err(|_| format!("{name} could not be opened. Close it in other apps and try again."))?;
        if images::detect_kind(&bytes).is_some() { return images::save(&bytes).map_err(|e| e.1); }
    }
    if size > MAX_BYTES { return Err(format!("{name} is too large (max 50 MB).")); }
    let id = common::uuid();
    let folder = dir().join(&id);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    if std::fs::copy(from, folder.join(&name)).is_err() { let _ = std::fs::remove_dir_all(&folder); return Err(format!("{name} could not be copied.")); }
    prune();
    Ok(json!({ "id": id, "name": name }))
}
fn prune() {
    let mut all: Vec<_> = std::fs::read_dir(dir()).into_iter().flatten().flatten()
        .filter(|e| is_id(&e.file_name().to_string_lossy())).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    all.sort();
    for (_, p) in &all[..all.len().saturating_sub(MAX_STORED)] { let _ = std::fs::remove_dir_all(p); }
}

// A see-through window in the middle of the main screen owns the picker: Windows opens it there, and in front.
const PICK_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class AiChatPick {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
}
"@
[void][AiChatPick]::SetProcessDpiAwarenessContext([IntPtr](-4))
$a = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
$f = New-Object System.Windows.Forms.Form
$f.Text = 'AI Chat'; $f.FormBorderStyle = 'None'; $f.ShowInTaskbar = $false; $f.TopMost = $true; $f.Opacity = 0; $f.StartPosition = 'Manual'
$f.SetBounds($a.X + [int]($a.Width * 0.2), $a.Y + [int]($a.Height * 0.15), [int]($a.Width * 0.6), [int]($a.Height * 0.7))
$d = New-Object System.Windows.Forms.OpenFileDialog
$d.Title = 'Add files to AI Chat'; $d.Multiselect = $true; $d.Filter = 'All files|*.*'; $d.CheckFileExists = $true
$f.Show(); $f.Activate(); [void][AiChatPick]::SetForegroundWindow($f.Handle)
$r = $d.ShowDialog($f)
if ($r -eq 'OK') { [System.IO.File]::WriteAllLines($env:AICHAT_PICK_OUT, $d.FileNames) }
$f.Dispose()
Write-Output 'OK'
"#;

static OPEN: Mutex<()> = Mutex::new(());
pub fn pick() -> Result<Value, (u16, String)> {
    let Ok(_one) = OPEN.try_lock() else { return Err((409, "The file window is already open on your main screen.".into())) };
    let list = std::env::temp_dir().join(format!("aichat-pick-{}.txt", common::uuid()));
    let mut c = command(Path::new("powershell.exe"));
    c.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", PICK_SCRIPT]).env("AICHAT_PICK_OUT", &list);
    let r = output(c, Duration::from_secs(280)); // web views give up on a request after five minutes
    let picked = std::fs::read_to_string(&list).unwrap_or_default();
    let _ = std::fs::remove_file(&list);
    let (ok, _, err) = r.map_err(|e| (500, format!("Could not open the file window: {e}")))?;
    if !ok {
        if err.trim().is_empty() { return Err((408, "The file window was open too long and closed. Tap File to open it again.".into())); }
        crate::log(&format!("file window failed: {}", err.trim()));
        return Err((500, "Could not open the file window.".into()));
    }
    let (mut files, mut errors, all) = (vec![], vec![], picked.lines().filter(|l| !l.is_empty()).collect::<Vec<_>>());
    for p in all.iter().take(images::MAX_PER_MSG) { match keep(Path::new(p)) { Ok(f) => files.push(f), Err(e) => errors.push(e) } }
    if all.len() > images::MAX_PER_MSG { errors.push(format!("Only the first {} files were added.", images::MAX_PER_MSG)); }
    Ok(json!({ "files": files, "problem": errors.join(" ") }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_kept_files() {
        assert!(resolve(&json!({})).unwrap().is_empty());
        for bad in ["..", "", "C:\\Windows\\win.ini", "00000000-0000-0000-0000-000000000000"] { assert_eq!(resolve(&json!({ "files": [bad] })).unwrap_err().0, 404); }
        assert_eq!(mark(Path::new(r"C:\a\b.txt")), r"[Attached file: C:\a\b.txt]");
    }
}
