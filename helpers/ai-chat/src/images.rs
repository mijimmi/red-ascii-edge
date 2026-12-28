//! Stores pasted images in data/images and reads images from the Windows clipboard.
use crate::agents::{command, output};
use crate::sessions::is_id;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

pub const MAX_BYTES: usize = 10 * 1024 * 1024; // 10 MB
pub const MAX_PER_MSG: usize = 4;
const MAX_STORED: usize = 100;

pub fn dir() -> PathBuf { crate::data().join("images") }

#[derive(Clone)]
pub struct Attached {
    pub id: String,
    pub media_type: &'static str,
    pub path: PathBuf,
}

pub fn detect_kind(b: &[u8]) -> Option<(&'static str, &'static str)> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") { return Some(("png", "image/png")); }
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) { return Some(("jpg", "image/jpeg")); }
    if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") { return Some(("gif", "image/gif")); }
    if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" { return Some(("webp", "image/webp")); }
    None
}

pub fn media_type(name: &str) -> Option<&'static str> {
    let (stem, ext) = name.split_once('.')?;
    if !is_id(stem) { return None; }
    match ext {
        "png" => Some("image/png"),
        "jpg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

#[cfg(test)]
pub fn is_image_id(name: &str) -> bool { media_type(name).is_some() }

fn prune() {
    let mut files: Vec<(u128, PathBuf)> = std::fs::read_dir(dir()).into_iter().flatten().flatten()
        .filter_map(|e| {
            let p = e.path();
            let t = e.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis();
            Some((t, p))
        }).collect();
    if files.len() <= MAX_STORED { return; }
    files.sort_by_key(|(t, _)| *t);
    for (_, p) in &files[..files.len() - MAX_STORED] { let _ = std::fs::remove_file(p); }
}

pub fn save(bytes: &[u8]) -> Result<Value, (u16, String)> {
    if bytes.is_empty() { return Err((400, "That image is empty.".into())); }
    if bytes.len() > MAX_BYTES { return Err((413, "Image is too large (max 10 MB).".into())); }
    let Some((ext, mime)) = detect_kind(bytes) else {
        return Err((400, "Only PNG, JPEG, WebP, and GIF images are supported.".into()));
    };
    let folder = dir();
    std::fs::create_dir_all(&folder).map_err(|e| (500, format!("Could not create images folder: {e}")))?;
    let id = format!("{}.{ext}", common::uuid());
    std::fs::write(folder.join(&id), bytes).map_err(|e| (500, format!("Could not save image: {e}")))?;
    prune();
    Ok(json!({ "id": id, "mediaType": mime }))
}

pub fn read(name: &str) -> Option<(&'static str, Vec<u8>)> {
    let mime = media_type(name)?;
    let bytes = std::fs::read(dir().join(name)).ok()?;
    Some((mime, bytes))
}

pub fn resolve_list(b: &Value) -> Result<Vec<Attached>, (u16, String)> {
    let Some(arr) = b["images"].as_array() else { return Ok(vec![]); };
    let mut out = vec![];
    for item in arr.iter().take(MAX_PER_MSG) {
        let Some(id) = item.as_str() else { return Err((400, "Bad image reference.".into())); };
        let Some(mime) = media_type(id) else { return Err((400, "Bad image reference.".into())); };
        let path = dir().join(id);
        if !path.is_file() { return Err((404, "An attached image is no longer available. Paste it again.".into())); }
        out.push(Attached { id: id.into(), media_type: mime, path });
    }
    Ok(out)
}

/// Reads an image (bitmap or copied image file) from the Windows clipboard using PowerShell STA.
const CLIP_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$out = $env:AICHAT_CLIP_OUT
function Save-Bitmap($img) {
  $max = 1920
  if ($img.Width -gt $max -or $img.Height -gt $max) {
    $scale = [Math]::Min($max / $img.Width, $max / $img.Height)
    $nw = [Math]::Max(1, [int][Math]::Round($img.Width * $scale))
    $nh = [Math]::Max(1, [int][Math]::Round($img.Height * $scale))
    $bmp = New-Object System.Drawing.Bitmap($nw, $nh)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.DrawImage($img, 0, 0, $nw, $nh)
    $g.Dispose()
    $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
  } else {
    $img.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
  }
}
if ([System.Windows.Forms.Clipboard]::ContainsImage()) {
  $img = [System.Windows.Forms.Clipboard]::GetImage()
  if ($null -ne $img) {
    try { Save-Bitmap $img; Write-Output 'OK'; exit 0 } finally { $img.Dispose() }
  }
}
if ([System.Windows.Forms.Clipboard]::ContainsFileDropList()) {
  foreach ($f in [System.Windows.Forms.Clipboard]::GetFileDropList()) {
    if (-not (Test-Path -LiteralPath $f -PathType Leaf)) { continue }
    $ext = [System.IO.Path]::GetExtension($f).ToLowerInvariant()
    if ($ext -in '.png', '.jpg', '.jpeg', '.webp', '.gif') {
      [System.IO.File]::Copy($f, $out, $true)
      Write-Output 'OK'; exit 0
    }
    if ($ext -eq '.bmp') {
      $img = [System.Drawing.Image]::FromFile($f)
      try { Save-Bitmap $img; Write-Output 'OK'; exit 0 } finally { $img.Dispose() }
    }
  }
}
Write-Output 'EMPTY'
"#;

pub fn from_clipboard() -> Result<Value, (u16, String)> {
    let tmp = std::env::temp_dir().join(format!("aichat-clip-{}.bin", common::uuid()));
    let mut c = command(std::path::Path::new("powershell.exe"));
    c.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", CLIP_SCRIPT])
        .env("AICHAT_CLIP_OUT", &tmp);
    let res = output(c, Duration::from_secs(10));
    let bytes = std::fs::read(&tmp).ok();
    let _ = std::fs::remove_file(&tmp);
    let (ok, stdout, stderr) = res.map_err(|e| (500, format!("Could not read clipboard: {e}")))?;
    if !ok {
        crate::log(&format!("clipboard read failed: {}", stderr.trim()));
        return Err((500, "Could not read the clipboard.".into()));
    }
    if stdout.trim() != "OK" { return Ok(json!({ "empty": true })); }
    let Some(bytes) = bytes else { return Ok(json!({ "empty": true })); };
    save(&bytes)
}

/// Captures the primary monitor at full DPI-aware resolution (downscaled to max 1920px) and saves it as PNG.
const SNAP_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class AiChatDpi {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
}
"@
[void][AiChatDpi]::SetProcessDpiAwarenessContext([IntPtr](-4))
$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$raw = New-Object System.Drawing.Bitmap($b.Width, $b.Height)
try {
  $g = [System.Drawing.Graphics]::FromImage($raw)
  try { $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size) } finally { $g.Dispose() }
  $max = 1920
  if ($raw.Width -gt $max -or $raw.Height -gt $max) {
    $scale = [Math]::Min($max / $raw.Width, $max / $raw.Height)
    $nw = [Math]::Max(1, [int][Math]::Round($raw.Width * $scale))
    $nh = [Math]::Max(1, [int][Math]::Round($raw.Height * $scale))
    $bmp = New-Object System.Drawing.Bitmap($nw, $nh)
    try {
      $g2 = [System.Drawing.Graphics]::FromImage($bmp)
      try {
        $g2.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g2.DrawImage($raw, 0, 0, $nw, $nh)
      } finally { $g2.Dispose() }
      $bmp.Save($env:AICHAT_CLIP_OUT, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally { $bmp.Dispose() }
  } else {
    $raw.Save($env:AICHAT_CLIP_OUT, [System.Drawing.Imaging.ImageFormat]::Png)
  }
} finally { $raw.Dispose() }
Write-Output 'OK'
"#;

pub fn snap_screen() -> Result<Value, (u16, String)> {
    let tmp = std::env::temp_dir().join(format!("aichat-snap-{}.png", common::uuid()));
    let mut c = command(std::path::Path::new("powershell.exe"));
    c.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", SNAP_SCRIPT])
        .env("AICHAT_CLIP_OUT", &tmp);
    let res = output(c, Duration::from_secs(10));
    let bytes = std::fs::read(&tmp).ok();
    let _ = std::fs::remove_file(&tmp);
    let (ok, stdout, stderr) = res.map_err(|e| (500, format!("Could not capture screen: {e}")))?;
    if !ok || stdout.trim() != "OK" {
        crate::log(&format!("screen snap failed: {}", stderr.trim()));
        return Err((500, "Could not capture the screen.".into()));
    }
    let Some(bytes) = bytes else { return Err((500, "Screen capture was empty.".into())); };
    save(&bytes)
}

const COPY_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
$t = [System.IO.File]::ReadAllText($env:AICHAT_CLIP_IN, [System.Text.Encoding]::UTF8)
[System.Windows.Forms.Clipboard]::SetText($t)
Write-Output 'OK'
"#;

pub fn copy_text(text: &str) -> Result<Value, (u16, String)> {
    if text.is_empty() { return Err((400, "Nothing to copy.".into())); }
    let tmp = std::env::temp_dir().join(format!("aichat-copy-{}.txt", common::uuid()));
    std::fs::write(&tmp, text.as_bytes()).map_err(|e| (500, format!("Could not prepare clipboard text: {e}")))?;
    let mut c = command(std::path::Path::new("powershell.exe"));
    c.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", COPY_SCRIPT])
        .env("AICHAT_CLIP_IN", &tmp);
    let res = output(c, Duration::from_secs(10));
    let _ = std::fs::remove_file(&tmp);
    let (ok, stdout, stderr) = res.map_err(|e| (500, format!("Could not copy to clipboard: {e}")))?;
    if !ok || stdout.trim() != "OK" {
        crate::log(&format!("clipboard copy failed: {}", stderr.trim()));
        return Err((500, "Could not copy to clipboard.".into()));
    }
    Ok(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kinds() {
        assert_eq!(detect_kind(b"\x89PNG\r\n\x1a\nxxxx"), Some(("png", "image/png")));
        assert_eq!(detect_kind(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(("jpg", "image/jpeg")));
        assert_eq!(detect_kind(b"GIF89a..."), Some(("gif", "image/gif")));
        assert_eq!(detect_kind(b"RIFF1234WEBP"), Some(("webp", "image/webp")));
        assert_eq!(detect_kind(b"hello world"), None);
    }
    #[test]
    fn ids() {
        let id = format!("{}.png", common::uuid());
        assert!(is_image_id(&id));
        assert_eq!(media_type(&id), Some("image/png"));
        assert!(!is_image_id("../secret.png"));
        assert!(!is_image_id("not-a-uuid.png"));
        assert!(!is_image_id(&format!("{}.exe", common::uuid())));
    }
}
