//! 宏热键的解析、格式、保留规则与占用检查（C# `Services/MacroHotkey.cs` 对等）。
//!
//! 可用范围照 C# 下拉：`<none>`、`F5`–`F12`、`Ctrl+Shift+A`–`Z`、`Ctrl+Alt+A`–`Z`。
//! 热键是应用窗口级（egui 事件），不是系统全局热键（spec §7 偏离 6）。

use std::fmt;

use comtool_core::macros::Macro;

/// 一条热键：归一化键名 + 三个修饰键。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hotkey {
    /// 归一化键名：`A`–`Z`、`0`–`9`、`F1`–`F12`、`SPACE`、`ENTER`、`ESCAPE` 等。
    pub key: String,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// 其他键名的归一化（大写后的别名 → 规范名）。
fn normalize_key_name(s: &str) -> Option<&'static str> {
    match s {
        "SPACE" | "SPC" => Some("SPACE"),
        "ENTER" | "RET" | "RETURN" => Some("ENTER"),
        "ESCAPE" | "ESC" => Some("ESCAPE"),
        "BACKSPACE" => Some("BACKSPACE"),
        "TAB" => Some("TAB"),
        "DELETE" | "DEL" => Some("DELETE"),
        "INSERT" | "INS" => Some("INSERT"),
        "HOME" => Some("HOME"),
        "END" => Some("END"),
        "PAGEUP" => Some("PAGEUP"),
        "PAGEDOWN" => Some("PAGEDOWN"),
        "LEFT" => Some("LEFT"),
        "RIGHT" => Some("RIGHT"),
        "UP" => Some("UP"),
        "DOWN" => Some("DOWN"),
        _ => None,
    }
}

impl Hotkey {
    /// 解析 `Ctrl+Shift+A`、`F5`、`a` 这类写法；`<none>`/空串返回 `None`。
    pub fn parse(s: &str) -> Option<Hotkey> {
        let s = s.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("<none>") {
            return None;
        }
        let parts: Vec<&str> = s
            .split('+')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        if parts.is_empty() || parts.len() > 3 {
            return None;
        }
        let mut h = Hotkey {
            key: String::new(),
            ctrl: false,
            shift: false,
            alt: false,
        };
        for p in &parts[..parts.len() - 1] {
            match p.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => h.ctrl = true,
                "shift" => h.shift = true,
                "alt" => h.alt = true,
                _ => return None,
            }
        }
        let last = parts.last().unwrap().to_ascii_uppercase();
        if let Some(rest) = last.strip_prefix('F')
            && !rest.is_empty()
        {
            let ok = rest
                .parse::<u8>()
                .map(|n| (1..=12).contains(&n))
                .unwrap_or(false);
            if ok {
                h.key = last;
                return Some(h);
            }
            return None;
        }
        if last.len() == 1 {
            let c = last.chars().next().unwrap();
            if c.is_ascii_alphabetic() || c.is_ascii_digit() {
                h.key = last;
                return Some(h);
            }
            return None;
        }
        h.key = normalize_key_name(&last)?.to_string();
        Some(h)
    }
}

impl fmt::Display for Hotkey {
    /// C# `Format` 顺序：Ctrl、Shift、Alt + 键名。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format())
    }
}

impl Hotkey {
    /// C# `Format` 顺序：Ctrl、Shift、Alt + 键名。
    pub fn format(&self) -> String {
        let mut mods = String::new();
        if self.ctrl {
            mods.push_str("Ctrl+");
        }
        if self.shift {
            mods.push_str("Shift+");
        }
        if self.alt {
            mods.push_str("Alt+");
        }
        mods.push_str(&self.key);
        mods
    }

    /// 下拉选项，顺序与 C# 一致：`<none>`、`F5`..`F12`、
    /// 每个字母先 `Ctrl+Shift+X` 再 `Ctrl+Alt+X`。
    pub fn options() -> Vec<String> {
        let mut v = vec!["<none>".to_string()];
        for i in 5..=12 {
            v.push(format!("F{i}"));
        }
        for c in b'A'..=b'Z' {
            v.push(format!("Ctrl+Shift+{}", c as char));
            v.push(format!("Ctrl+Alt+{}", c as char));
        }
        v
    }

    /// C# `IsReserved`：`Ctrl+Space`、无修饰 `F11`、`Ctrl+W/T/N/S`。
    pub fn is_reserved(&self) -> bool {
        let mods_only_ctrl = self.ctrl && !self.shift && !self.alt;
        if self.key.eq_ignore_ascii_case("SPACE") && mods_only_ctrl {
            return true;
        }
        if self.key == "F11" && !self.ctrl && !self.shift && !self.alt {
            return true;
        }
        if mods_only_ctrl {
            return matches!(self.key.as_str(), "W" | "T" | "N" | "S");
        }
        false
    }

    /// 与 egui 按键事件比较（回放/热键触发用）。
    pub fn matches_egui(&self, key: egui::Key, mods: &egui::Modifiers) -> bool {
        self.key.eq_ignore_ascii_case(&egui_key_name(key))
            && self.ctrl == mods.ctrl
            && self.shift == mods.shift
            && self.alt == mods.alt
    }
}

/// egui 键 → 归一化名（与 `parse` 的键名空间一致）。
fn egui_key_name(key: egui::Key) -> String {
    match key {
        egui::Key::Num0 => "0".into(),
        egui::Key::Num1 => "1".into(),
        egui::Key::Num2 => "2".into(),
        egui::Key::Num3 => "3".into(),
        egui::Key::Num4 => "4".into(),
        egui::Key::Num5 => "5".into(),
        egui::Key::Num6 => "6".into(),
        egui::Key::Num7 => "7".into(),
        egui::Key::Num8 => "8".into(),
        egui::Key::Num9 => "9".into(),
        egui::Key::Space => "SPACE".into(),
        egui::Key::Enter => "ENTER".into(),
        egui::Key::Escape => "ESCAPE".into(),
        egui::Key::ArrowLeft => "LEFT".into(),
        egui::Key::ArrowRight => "RIGHT".into(),
        egui::Key::ArrowUp => "UP".into(),
        egui::Key::ArrowDown => "DOWN".into(),
        other => other.name().to_uppercase(),
    }
}

/// C# `IsTaken`：候选键是否已被 `except` 之外的宏占用；解析失败视为未占用。
pub fn is_taken(macros: &[Macro], candidate: &str, except: Option<usize>) -> bool {
    let Some(h) = Hotkey::parse(candidate) else {
        return false;
    };
    macros.iter().enumerate().any(|(i, m)| {
        if Some(i) == except {
            return false;
        }
        match m.hotkey.as_deref().and_then(Hotkey::parse) {
            Some(k) => {
                k.key.eq_ignore_ascii_case(&h.key)
                    && k.ctrl == h.ctrl
                    && k.shift == h.shift
                    && k.alt == h.alt
            }
            None => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tolerates_case_and_synonyms() {
        assert_eq!(
            Hotkey::parse("CONTROL+SHIFT+z").unwrap(),
            Hotkey::parse("Ctrl+Shift+Z").unwrap()
        );
        assert_eq!(Hotkey::parse("space").unwrap().key, "SPACE");
        assert_eq!(Hotkey::parse("Escape").unwrap().key, "ESCAPE");
        assert_eq!(Hotkey::parse("F13"), None, "F13 不在选项里也拒收");
        assert_eq!(Hotkey::parse("Ctrl+Shift+A+B"), None, "最多一个修饰对 + 一个键");
    }
}
