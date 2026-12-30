use std::collections::HashSet;
use std::mem::size_of;
use std::thread;
use std::time::Duration;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY, VK_ADD, VK_BACK,
    VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_F12, VK_F2,
    VK_F3, VK_F4, VK_F5, VK_F6, VK_F7, VK_F8, VK_F9, VK_HOME, VK_LEFT, VK_LMENU, VK_LSHIFT,
    VK_MENU, VK_NEXT, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7,
    VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_PRIOR, VK_RETURN, VK_RIGHT,
    VK_SHIFT, VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP,
};

#[derive(Clone, Debug)]
pub struct ParsedCombo {
    pub mods: Vec<u16>,
    pub key: u16,
}

fn token_to_vk(tok: &str) -> Option<u16> {
    let up = tok.trim().to_ascii_uppercase();
    if up.len() == 1 {
        let b = up.as_bytes()[0];
        if b.is_ascii_uppercase() || b.is_ascii_digit() {
            return Some(b as u16);
        }
    }
    match up.as_str() {
        "CTRL" | "CONTROL" => Some(VK_CONTROL.0),
        "SHIFT" => Some(VK_SHIFT.0),
        "LSHIFT" => Some(VK_LSHIFT.0),
        "ALT" | "MENU" => Some(VK_MENU.0),
        "LALT" => Some(VK_LMENU.0),
        "SPACE" | "SPACEBAR" => Some(VK_SPACE.0),
        "TAB" => Some(VK_TAB.0),
        "ENTER" | "RETURN" => Some(VK_RETURN.0),
        "ESC" | "ESCAPE" => Some(VK_ESCAPE.0),
        "BACKSPACE" | "BS" => Some(VK_BACK.0),
        "DEL" | "DELETE" => Some(VK_DELETE.0),
        "LEFT" => Some(VK_LEFT.0),
        "RIGHT" => Some(VK_RIGHT.0),
        "UP" => Some(VK_UP.0),
        "DOWN" => Some(VK_DOWN.0),
        "HOME" => Some(VK_HOME.0),
        "END" => Some(VK_END.0),
        "PGUP" | "PAGEUP" => Some(VK_PRIOR.0),
        "PGDN" | "PAGEDOWN" => Some(VK_NEXT.0),
        "[" | "LBRACKET" | "BRACKETLEFT" => Some(VK_OEM_4.0),
        "]" | "RBRACKET" | "BRACKETRIGHT" => Some(VK_OEM_6.0),
        "-" | "MINUS" => Some(VK_OEM_MINUS.0),
        "=" | "+" | "PLUS" | "EQUAL" => Some(VK_OEM_PLUS.0),
        "NUMADD" => Some(VK_ADD.0),
        "NUMSUB" => Some(VK_SUBTRACT.0),
        "," | "COMMA" => Some(VK_OEM_COMMA.0),
        "." | "PERIOD" => Some(VK_OEM_PERIOD.0),
        "/" | "SLASH" => Some(VK_OEM_2.0),
        "\\" | "BACKSLASH" => Some(VK_OEM_5.0),
        ";" | "SEMICOLON" => Some(VK_OEM_1.0),
        "'" | "QUOTE" => Some(VK_OEM_7.0),
        "`" | "TILDE" | "BACKQUOTE" => Some(VK_OEM_3.0),
        "F1" => Some(VK_F1.0),
        "F2" => Some(VK_F2.0),
        "F3" => Some(VK_F3.0),
        "F4" => Some(VK_F4.0),
        "F5" => Some(VK_F5.0),
        "F6" => Some(VK_F6.0),
        "F7" => Some(VK_F7.0),
        "F8" => Some(VK_F8.0),
        "F9" => Some(VK_F9.0),
        "F10" => Some(VK_F10.0),
        "F11" => Some(VK_F11.0),
        "F12" => Some(VK_F12.0),
        _ => None,
    }
}

pub fn parse_combo(combo: &str) -> Result<ParsedCombo, String> {
    let trimmed = combo.trim();
    if trimmed.is_empty() {
        return Err("Empty shortcut".to_string());
    }
    let parts: Vec<String> = if trimmed == "+" {
        vec!["+".to_string()]
    } else if let Some(prefix) = trimmed.strip_suffix("++") {
        let mut v: Vec<String> = prefix
            .split('+')
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .collect();
        v.push("+".to_string());
        v
    } else {
        trimmed
            .split('+')
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .collect()
    };

    if parts.is_empty() {
        return Err(format!("Invalid shortcut: {combo}"));
    }

    let mut mods = Vec::new();
    let mut main_key = None;

    for (i, p) in parts.iter().enumerate() {
        let vk = token_to_vk(p).ok_or_else(|| format!("Unknown key token '{p}'"))?;
        let is_last = i + 1 == parts.len();
        if !is_last && (vk == VK_CONTROL.0 || vk == VK_SHIFT.0 || vk == VK_MENU.0 || vk == VK_SPACE.0)
        {
            mods.push(vk);
        } else {
            main_key = Some(vk);
        }
    }

    let key = main_key.ok_or_else(|| format!("No key in shortcut: {combo}"))?;
    Ok(ParsedCombo { mods, key })
}

fn is_extended(vk: u16) -> bool {
    matches!(
        vk,
        x if x == VK_DELETE.0
            || x == VK_LEFT.0
            || x == VK_RIGHT.0
            || x == VK_UP.0
            || x == VK_DOWN.0
            || x == VK_HOME.0
            || x == VK_END.0
            || x == VK_PRIOR.0
            || x == VK_NEXT.0
    )
}

fn make_key_input(vk: u16, up: bool) -> INPUT {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 };
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if is_extended(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

pub fn send_vk(vk: u16, up: bool) {
    let inp = make_key_input(vk, up);
    unsafe {
        let _ = SendInput(&[inp], size_of::<INPUT>() as i32);
    }
}

pub fn tap_combo(combo: &str, repeat: u32) -> Result<(), String> {
    let parsed = parse_combo(combo)?;
    let count = repeat.clamp(1, 20);
    for r in 0..count {
        let mut seq: Vec<INPUT> = Vec::with_capacity(parsed.mods.len() * 2 + 2);
        for &m in &parsed.mods {
            seq.push(make_key_input(m, false));
        }
        seq.push(make_key_input(parsed.key, false));
        seq.push(make_key_input(parsed.key, true));
        for &m in parsed.mods.iter().rev() {
            seq.push(make_key_input(m, true));
        }
        unsafe {
            let _ = SendInput(&seq, size_of::<INPUT>() as i32);
        }
        if r + 1 < count {
            thread::sleep(Duration::from_millis(18));
        }
    }
    Ok(())
}

pub fn vk_for_hold_name(name: &str) -> Result<u16, String> {
    token_to_vk(name).ok_or_else(|| format!("Unknown hold key '{name}'"))
}

pub fn release_all_vks(held: &mut HashSet<u16>) {
    let list: Vec<u16> = held.drain().collect();
    for vk in list {
        send_vk(vk, true);
    }
}
