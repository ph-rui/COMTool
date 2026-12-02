//! 按键 → xterm 字节序列映射（纯函数，表驱动，覆盖 vim/htop/top 日常操作）。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Delete,
    Insert,
    Tab,
    Esc,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),      // 1..=12
    Ctrl(char), // 'a'..='z'
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

/// xterm 修饰键编码：1 + shift*1 + alt*2 + ctrl*4；无修饰 = None。
fn mod_code(m: Modifiers) -> Option<u8> {
    let code = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl);
    (code != 1).then_some(code)
}

fn csi_arrow(code: char, m: Modifiers) -> Vec<u8> {
    match mod_code(m) {
        Some(c) => format!("\x1b[1;{c}{code}").into_bytes(),
        None => vec![0x1b, b'[', code as u8],
    }
}

fn csi_param(suffix: &str, m: Modifiers) -> Vec<u8> {
    match mod_code(m) {
        Some(c) => format!("\x1b[1;{c}{suffix}").into_bytes(),
        None => format!("\x1b[{suffix}").into_bytes(),
    }
}

pub fn key_to_bytes(key: Key, mods: Modifiers) -> Vec<u8> {
    let mut out = Vec::with_capacity(8);
    match key {
        Key::Char(c) => {
            if mods.ctrl {
                match c.to_ascii_lowercase() {
                    'a'..='z' => return vec![c.to_ascii_lowercase() as u8 & 0x1f],
                    ' ' => return vec![0x00],
                    '[' => return vec![0x1b],
                    '\\' => return vec![0x1c],
                    ']' => return vec![0x1d],
                    '^' => return vec![0x1e],
                    '_' => return vec![0x1f],
                    _ => {}
                }
            }
            if mods.alt {
                out.push(0x1b);
            }
            out.extend_from_slice(c.to_string().as_bytes());
        }
        Key::Ctrl(c) => {
            if let 'a'..='z' = c.to_ascii_lowercase() {
                out.push(c.to_ascii_lowercase() as u8 & 0x1f);
            }
        }
        Key::Enter => {
            if mods.alt {
                out.push(0x1b);
            }
            out.push(0x0d);
        }
        Key::Backspace => out.push(0x7f),
        Key::Delete => out.extend_from_slice(b"\x1b[3~"),
        Key::Insert => out.extend_from_slice(b"\x1b[2~"),
        Key::Tab => out.push(0x09),
        Key::Esc => out.push(0x1b),
        Key::Home => out.extend_from_slice(&csi_param("H", mods)),
        Key::End => out.extend_from_slice(&csi_param("F", mods)),
        Key::PageUp => out.extend_from_slice(&csi_param("5~", mods)),
        Key::PageDown => out.extend_from_slice(&csi_param("6~", mods)),
        Key::Left => out.extend_from_slice(&csi_arrow('D', mods)),
        Key::Right => out.extend_from_slice(&csi_arrow('C', mods)),
        Key::Up => out.extend_from_slice(&csi_arrow('A', mods)),
        Key::Down => out.extend_from_slice(&csi_arrow('B', mods)),
        Key::F(n) => match n {
            1..=4 => out.extend_from_slice(&[0x1b, b'O', b'P' + (n - 1)]),
            5 => out.extend_from_slice(b"\x1b[15~"),
            6 => out.extend_from_slice(b"\x1b[17~"),
            7 => out.extend_from_slice(b"\x1b[18~"),
            8 => out.extend_from_slice(b"\x1b[19~"),
            9 => out.extend_from_slice(b"\x1b[20~"),
            10 => out.extend_from_slice(b"\x1b[21~"),
            11 => out.extend_from_slice(b"\x1b[23~"),
            12 => out.extend_from_slice(b"\x1b[24~"),
            _ => {}
        },
    }
    out
}
